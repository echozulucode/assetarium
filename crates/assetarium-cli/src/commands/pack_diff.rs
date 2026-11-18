//! `pack diff` command. Owner: WP-32. Contract: implementation-plan §5.7 [M5], §9, §18.9.
//! This file owns its own `Args`; `main.rs` only dispatches.
//!
//! File level for any two committed releases (manifests only, no files, no lock, no index sync);
//! `--assets` adds the ledger-derived summary, only when `B` is the current release and `A` the one
//! before it (otherwise usage error, exit 2).

use std::process::ExitCode;

use crate::Global;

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
    let _ = (pack, a, b, assets);
    crate::not_yet(global, "pack diff", "WP-32")
}
