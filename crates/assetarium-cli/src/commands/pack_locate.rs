//! `pack locate` command. Owner: WP-16. Contract: implementation-plan §9.
//! This file owns its own `Args`; `main.rs` only dispatches.

use std::path::PathBuf;
use std::process::ExitCode;

use asset_catalog::ingest;
use asset_catalog::reader::map_core;
use asset_core::types::PackId;

use super::doctor::support;
use crate::Global;

#[derive(clap::Args, Debug)]
pub struct Args {
    /// Pack ID
    pub pack: String,
    /// The folder that holds this pack on this machine
    pub dir: PathBuf,
}

pub fn run(global: &Global, args: Args) -> ExitCode {
    support::run(global, |cfg| {
        let pack: PackId = args.pack.parse().map_err(map_core)?;
        let r = ingest::pack_locate(cfg, &pack, &args.dir)?;
        if global.json {
            support::print_json(&r);
        } else {
            println!(
                "{} is at {} ({} files verified)",
                r.pack, r.root, r.verified
            );
        }
        Ok(crate::exit::OK)
    })
}
