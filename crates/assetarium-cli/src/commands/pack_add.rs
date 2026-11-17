//! `pack add` command. Owner: WP-16. Contract: implementation-plan §9.
//! This file owns its own `Args`; `main.rs` only dispatches.
//!
//! The environment variables `ASSETARIUM_TEST_SEED` and `ASSETARIUM_TEST_CLOCK` are test-only
//! (see `asset_catalog::ingest`): they make IDs and timestamps reproducible for golden tests.

use std::path::PathBuf;
use std::process::ExitCode;

use asset_catalog::ingest::{self, PackAddRequest};
use asset_catalog::reader::map_core;
use asset_core::types::{PackId, ReleaseVersion};

use super::doctor::support;
use crate::Global;

#[derive(clap::Args, Debug)]
pub struct Args {
    /// Pack ID, 2-48 characters of [a-z0-9-] (assigned by you, kept forever)
    pub pack: String,
    /// The pack folder to ingest (read only; nothing is written into it)
    #[arg(long)]
    pub from: PathBuf,
    /// Release version label, e.g. 1.0.0
    #[arg(long)]
    pub version: String,
    /// Display title
    #[arg(long)]
    pub title: Option<String>,
    /// Publisher
    #[arg(long)]
    pub publisher: Option<String>,
    /// SPDX license id, e.g. CC0-1.0
    #[arg(long)]
    pub license: Option<String>,
    /// Rule pack: default or kaykit
    #[arg(long)]
    pub rules: Option<String>,
    /// Also record SHA-256 for every file
    #[arg(long)]
    pub sha256: bool,
    /// Ignore glob on the pack-relative path (repeatable)
    #[arg(long)]
    pub ignore: Vec<String>,
}

pub fn run(global: &Global, args: Args) -> ExitCode {
    support::run(global, |cfg| {
        let pack: PackId = args.pack.parse().map_err(map_core)?;
        let version: ReleaseVersion = args.version.parse().map_err(map_core)?;
        let req = PackAddRequest {
            pack,
            from: args.from,
            version,
            title: args.title,
            publisher: args.publisher,
            license: args.license,
            rules: args.rules,
            sha256: args.sha256,
            ignore: args.ignore,
        };
        let r = ingest::pack_add(cfg, &req)?;
        if global.json {
            support::print_json(&r);
        } else {
            println!(
                "added {} release {}: {} files, {} assets ({} ignored, {} unindexable)",
                r.pack, r.release, r.files, r.assets, r.ignored, r.unindexable
            );
            for w in &r.warnings {
                eprintln!("warning: {w}");
            }
        }
        Ok(crate::exit::OK)
    })
}
