//! `thumbs` command: warm the thumbnail cache. Owner: WP-43. Contract: §19.3, §19.6.

use std::process::ExitCode;
use std::time::Duration;

use asset_catalog::preview::{PreviewService, ThumbsRequest};
use asset_catalog::reader::CatalogReader;
use asset_catalog::CatalogError;

use super::analyze::{default_threads, throttled_progress};
use crate::{exit, support, Global};

#[derive(clap::Args, Debug)]
pub struct Args {
    /// Packs (default: every pack whose root is available)
    pub packs: Vec<String>,
    /// Sizes to render (default 128 and 256)
    #[arg(long = "size", value_name = "PX")]
    pub sizes: Vec<u32>,
    #[arg(long, value_name = "N")]
    pub budget_secs: Option<u64>,
    #[arg(long)]
    pub threads: Option<usize>,
    /// Try again the renders that failed before (remembered failures are forgotten)
    #[arg(long)]
    pub force: bool,
}

pub fn run(global: &Global, args: Args) -> ExitCode {
    support::run(global, |cfg| {
        if args.sizes.contains(&0) {
            return Err(CatalogError::Invalid("--size must be at least 1".into()));
        }
        let reader = CatalogReader::open(cfg)?;
        let svc = PreviewService::new(cfg)?;
        let req = ThumbsRequest {
            packs: args.packs,
            sizes: args.sizes,
            budget: args.budget_secs.map(Duration::from_secs),
            threads: args
                .threads
                .filter(|n| *n > 0)
                .unwrap_or_else(default_threads),
            force: args.force,
        };
        let progress = throttled_progress(global);
        let r = svc.warm(&reader, &req, &progress)?;
        if global.json {
            support::print_json(&r);
        } else {
            println!(
                "thumbs: {} assets: rendered {}, cached {}, placeholders {}, failed {}; render p50 {:.1} ms, p95 {:.1} ms; {} KB written in {} ms",
                r.assets,
                r.rendered,
                r.cached,
                r.placeholders,
                r.failed,
                r.p50_ms,
                r.p95_ms,
                r.bytes_written / 1024,
                r.elapsed_ms
            );
            if !r.complete {
                println!("stopped at the time budget; run the same command again to continue");
            }
        }
        Ok(if r.complete {
            exit::OK
        } else {
            exit::INCOMPLETE
        })
    })
}
