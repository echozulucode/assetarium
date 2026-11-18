//! `pack add` command. Owner: WP-16, then WP-32 from contract v4 (`--from-manifest`).
//! Contract: implementation-plan §9, §18.3.
//! This file owns its own `Args`; `main.rs` only dispatches.
//!
//! The environment variables `ASSETARIUM_TEST_SEED` and `ASSETARIUM_TEST_CLOCK` are test-only
//! (see `asset_catalog::ingest`): they make IDs and timestamps reproducible for golden tests.

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use asset_catalog::ingest::{self, PackAddListedRequest, PackAddRequest};
use asset_catalog::reader::map_core;
use asset_catalog::update::stage::{self, BorrowOutcome, ListingFormat, RefsTable};
use asset_catalog::CatalogError;
use asset_core::types::{PackId, ReleaseVersion};

use crate::commands::pack_update::print_incomplete;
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
    #[arg(long, requires = "from_manifest")]
    pub format: Option<String>,
    /// Folder holding the same bytes (for example a later release), read for the listing's references
    #[arg(long, requires = "from_manifest")]
    pub refs_from: Option<PathBuf>,
    /// Add even when reference-bearing files have no references (grouping will differ)
    #[arg(long, requires = "from_manifest")]
    pub allow_missing_refs: bool,
    /// Stop walking and hashing --from (or reading --refs-from) after this many seconds; progress
    /// is kept and the same command continues (exit 6)
    #[arg(long)]
    pub budget_secs: Option<u64>,
    /// Forget the saved walk and walk again
    #[arg(long)]
    pub rescan: bool,
    /// Hash every file again, ignoring the hash cache. The cache is keyed on path, size, mtime
    /// and file ID, so a content change that keeps the size and restores the mtime is invisible
    /// to it; use this when that matters
    #[arg(long)]
    pub no_cache: bool,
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
    if let Some(listing) = args.from_manifest.clone() {
        return run_listed(global, args, listing);
    }
    let Some(from) = args.from else {
        return support::fail(&CatalogError::Invalid(
            "give --from DIR or --from-manifest FILE".to_owned(),
        ));
    };
    support::run(global, |cfg| {
        if args.refs_from.is_some() || args.format.is_some() || args.allow_missing_refs {
            return Err(CatalogError::Invalid(
                "--refs-from, --format and --allow-missing-refs belong to --from-manifest"
                    .to_owned(),
            ));
        }
        let pack: PackId = args.pack.parse().map_err(map_core)?;
        let version: ReleaseVersion = args.version.parse().map_err(map_core)?;
        crate::commands::pack_update::install_progress(global);
        stage::set_no_cache(args.no_cache);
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
        let clock = ingest::clock_from_env();
        let mut minter = ingest::minter_from_env()?;
        let resume = ingest::AddResume {
            budget: args.budget_secs.map(Duration::from_secs),
            rescan: args.rescan,
        };
        let r = match ingest::pack_add_resumable(cfg, &req, resume, clock.as_ref(), &mut minter)? {
            ingest::PackAddOutcome::Added(r) => *r,
            ingest::PackAddOutcome::Incomplete(p) => {
                print_incomplete(global, &p);
                return Ok(crate::exit::INCOMPLETE);
            }
        };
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

/// `pack add <pack> --from-manifest FILE --format F --version V ...` (§18.3).
fn run_listed(global: &Global, args: Args, listing: PathBuf) -> ExitCode {
    support::run(global, |cfg| {
        if args.refs_from.is_none() && (args.budget_secs.is_some() || args.rescan) {
            return Err(CatalogError::Invalid(
                "--budget-secs and --rescan with --from-manifest need --refs-from".to_owned(),
            ));
        }
        crate::commands::pack_update::install_progress(global);
        stage::set_no_cache(args.no_cache);
        let pack: PackId = args.pack.parse().map_err(map_core)?;
        let version: ReleaseVersion = args.version.parse().map_err(map_core)?;
        let format: ListingFormat = args.format.as_deref().unwrap_or("assetarium").parse()?;
        let files = stage::read_listing(&listing, format)?;
        let mut refs = RefsTable::new();
        if let Some(dir) = &args.refs_from {
            let clock = ingest::clock_from_env();
            let deadline = args
                .budget_secs
                .map(|s| Instant::now() + Duration::from_secs(s));
            match stage::borrow_refs(cfg, dir, deadline, args.rescan, clock.as_ref())? {
                BorrowOutcome::Incomplete(p) => {
                    print_incomplete(global, &p);
                    return Ok(crate::exit::INCOMPLETE);
                }
                BorrowOutcome::Complete(t) => refs = t,
            }
        }
        let req = PackAddListedRequest {
            pack,
            version,
            title: args.title,
            publisher: args.publisher,
            license: args.license,
            rules: args.rules,
            sha256: args.sha256,
            ignore: args.ignore,
            listing,
            files,
            refs,
            allow_missing_refs: args.allow_missing_refs,
        };
        let r = ingest::pack_add_listed(cfg, &req)?;
        if global.json {
            support::print_json(&r);
        } else {
            println!(
                "added {} release {} from a listing: {} files, {} assets ({} ignored, {} unindexable); no folder is recorded",
                r.pack, r.release, r.files, r.assets, r.ignored, r.unindexable
            );
            for w in &r.warnings {
                eprintln!("warning: {w}");
            }
        }
        Ok(crate::exit::OK)
    })
}
