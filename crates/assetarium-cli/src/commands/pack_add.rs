//! `pack add` command. Owner: WP-16, then WP-32 from contract v4 (`--from-manifest`).
//! Contract: implementation-plan §9, §18.3.
//! This file owns its own `Args`; `main.rs` only dispatches.
//!
//! The environment variables `ASSETARIUM_TEST_SEED` and `ASSETARIUM_TEST_CLOCK` are test-only
//! (see `asset_catalog::ingest`): they make IDs and timestamps reproducible for golden tests.

use std::path::PathBuf;
use std::process::ExitCode;

use asset_catalog::ingest::{self, PackAddRequest};
use asset_catalog::reader::map_core;
use asset_core::types::{PackId, ReleaseVersion};

use crate::support;
use crate::Global;

#[derive(clap::Args, Debug)]
#[command(group(
    clap::ArgGroup::new("source")
        .required(true)
        .args(["from", "from_manifest"])
))]
pub struct Args {
    /// Pack ID, 2-48 characters of [a-z0-9-] (assigned by you, kept forever)
    pub pack: String,
    /// The pack folder to ingest (read only; nothing is written into it)
    #[arg(long)]
    pub from: Option<PathBuf>,
    /// Ingest a release whose files are gone, from a listing (no root is written)
    #[arg(long)]
    pub from_manifest: Option<PathBuf>,
    /// Listing format: assetarium, okf or hashlist
    #[arg(long, requires = "from_manifest", default_value = "assetarium")]
    pub format: String,
    /// Folder holding the same bytes (for example a later release), read for the listing's references
    #[arg(long, requires = "from_manifest")]
    pub refs_from: Option<PathBuf>,
    /// Add even when reference-bearing files have no references (grouping will differ)
    #[arg(long, requires = "from_manifest")]
    pub allow_missing_refs: bool,
    /// Stop reading --refs-from after this many seconds; the same command continues (exit 6)
    #[arg(long, requires = "refs_from")]
    pub budget_secs: Option<u64>,
    /// Forget the saved walk of --refs-from and walk it again
    #[arg(long, requires = "refs_from")]
    pub rescan: bool,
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
    if args.from_manifest.is_some() {
        // WP-32: listing form (`ingest::pack_add_listed_with`, `update::stage::borrow_refs`).
        let _ = (
            args.format,
            args.refs_from,
            args.allow_missing_refs,
            args.budget_secs,
            args.rescan,
        );
        return crate::not_yet(global, "pack add --from-manifest", "WP-32");
    }
    let Some(from) = args.from else {
        return crate::not_yet(global, "pack add", "WP-32");
    };
    support::run(global, |cfg| {
        let pack: PackId = args.pack.parse().map_err(map_core)?;
        let version: ReleaseVersion = args.version.parse().map_err(map_core)?;
        let req = PackAddRequest {
            pack,
            from,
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
