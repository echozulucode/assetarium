//! `related` command. Owner: WP-21. Contract: implementation-plan §9, §10 (`find_related`).
//! This file owns its own `Args`; `main.rs` only dispatches.

use std::process::ExitCode;

use asset_catalog::reader::CatalogReader;
use asset_core::search::related::{RelatedMode, DEFAULT_RELATED_LIMIT};

use crate::support;
use crate::Global;

#[derive(Clone, Copy, Debug, clap::ValueEnum)]
pub enum ModeArg {
    Family,
    Kit,
    Subpack,
    Rig,
}

#[derive(clap::Args, Debug)]
pub struct Args {
    /// Asset ID or handle
    pub id: String,
    /// family (default), kit, subpack or rig (not available before Phase 4)
    #[arg(long, value_enum, default_value = "family")]
    pub mode: ModeArg,
    /// Most related assets listed (1-50)
    #[arg(long, default_value_t = DEFAULT_RELATED_LIMIT as u64, value_parser = clap::value_parser!(u64).range(1..=50))]
    pub limit: u64,
}

pub fn run(global: &Global, args: Args) -> ExitCode {
    support::run(global, |cfg| {
        let reader = CatalogReader::open(cfg)?;
        let mode = match args.mode {
            ModeArg::Family => RelatedMode::Family,
            ModeArg::Kit => RelatedMode::Kit,
            ModeArg::Subpack => RelatedMode::Subpack,
            ModeArg::Rig => RelatedMode::Rig,
        };
        let r = reader.related(
            &args.id,
            mode,
            usize::try_from(args.limit).unwrap_or(DEFAULT_RELATED_LIMIT),
        )?;
        if global.json {
            support::print_json(&r);
        } else {
            for a in &r.related {
                println!(
                    "{}  {}  {}  [{}]  {}",
                    a.hit.handle,
                    a.hit.id,
                    a.hit.kind,
                    a.hit.formats.join(","),
                    a.why
                );
            }
            println!("{} of {}", r.related.len(), r.total);
        }
        Ok(if r.total == 0 {
            crate::exit::NOTHING_FOUND
        } else {
            crate::exit::OK
        })
    })
}
