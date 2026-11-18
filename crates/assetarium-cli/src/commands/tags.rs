//! `tags` command. Owner: WP-21. Contract: implementation-plan §9 (`tags`: no MCP tool in §10).
//! This file owns its own `Args`; `main.rs` only dispatches.

use std::process::ExitCode;

use asset_catalog::reader::CatalogReader;

use crate::support;
use crate::Global;

#[derive(clap::Args, Debug)]
pub struct Args {
    /// Pack slug (repeatable); default every pack
    #[arg(short = 'p', long = "pack")]
    pub packs: Vec<String>,
    /// Only tags starting with this
    #[arg(long)]
    pub prefix: Option<String>,
    /// Most tags listed (1-1000)
    #[arg(long, default_value_t = 100, value_parser = clap::value_parser!(u64).range(1..=1000))]
    pub limit: u64,
}

pub fn run(global: &Global, args: Args) -> ExitCode {
    support::run(global, |cfg| {
        let reader = CatalogReader::open(cfg)?;
        let r = reader.tags(
            &args.packs,
            args.prefix.as_deref(),
            usize::try_from(args.limit).unwrap_or(100),
        )?;
        if global.json {
            support::print_json(&r);
        } else {
            if r.total == 0 {
                eprintln!("no tags yet: tags are filled by classification (Phase 5)");
            }
            for t in &r.tags {
                println!("{:>6}  {}", t.count, t.tag);
            }
            if r.truncated {
                println!("{} of {} tags shown", r.tags.len(), r.total);
            }
        }
        Ok(if r.total == 0 {
            crate::exit::NOTHING_FOUND
        } else {
            crate::exit::OK
        })
    })
}
