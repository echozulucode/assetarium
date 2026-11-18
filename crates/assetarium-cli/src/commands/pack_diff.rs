//! `pack diff` command. Owner: WP-32. Contract: implementation-plan §5.7 [M5], §9, §18.9.
//! This file owns its own `Args`; `main.rs` only dispatches.
//!
//! File level for any two committed releases (manifests only, no files, no lock, no index sync);
//! `--assets` adds the ledger-derived summary, only when `B` is the current release and `A` the one
//! before it (otherwise usage error, exit 2).

use std::process::ExitCode;

use asset_catalog::reader::map_core;
use asset_catalog::update::report;
use asset_core::types::{PackId, ReleaseVersion};

use crate::{exit, support, Global};

#[derive(clap::Args, Debug)]
pub struct Args {
    /// Pack ID
    pub pack: String,
    /// Older release version
    pub a: String,
    /// Newer release version
    pub b: String,
    /// Add the asset-level summary (current-1 -> current only)
    #[arg(long)]
    pub assets: bool,
}

pub fn run(global: &Global, args: Args) -> ExitCode {
    let Args { pack, a, b, assets } = args;
    support::run(global, |cfg| {
        let pack: PackId = pack.parse().map_err(map_core)?;
        let a: ReleaseVersion = a.parse().map_err(map_core)?;
        let b: ReleaseVersion = b.parse().map_err(map_core)?;
        let d = report::diff(cfg, &pack, &a, &b, assets)?;
        if global.json {
            support::print_json(&d);
        } else {
            print!("{}", d.render_text());
        }
        Ok(exit::OK)
    })
}
