//! `pack add` command. Owner: WP-16, then WP-32 from contract v4 (`--from-manifest`), WP-71S
//! (`--license-file`, the licence hint). Contract: implementation-plan §9, §18.3, §19.24.3.
//! This file owns its own `Args`; `main.rs` only dispatches.
//!
//! The environment variables `ASSETARIUM_TEST_SEED` and `ASSETARIUM_TEST_CLOCK` are test-only
//! (see `asset_catalog::ingest`): they make IDs and timestamps reproducible for golden tests.

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use asset_catalog::config::Config;
use asset_catalog::dto::{LicenseSpec, SetLicenseRequest};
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
    /// Release version label, e.g. 1.0.0. Leave it out for a pack that has no version (a free
    /// or self-made pack); required with --from-manifest (contract v5 §19.27.4)
    #[arg(long)]
    pub version: Option<String>,
    /// The pack is your own work: it needs no licence (contract v5 §19.27.2)
    #[arg(long)]
    pub own: bool,
    /// Do not record the licence found in the pack's licence file (contract v5 §19.27.3)
    #[arg(long)]
    pub no_license_detect: bool,
    /// Display title
    #[arg(long)]
    pub title: Option<String>,
    /// Publisher
    #[arg(long)]
    pub publisher: Option<String>,
    /// SPDX license id, e.g. CC0-1.0
    #[arg(long)]
    pub license: Option<String>,
    /// Pack-relative path of the licence file, recorded with --license once the release is added
    #[arg(long, value_name = "REL", requires = "license")]
    pub license_file: Option<String>,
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
        // Adding a removed pack's ID again brings it back with its IDs (§19.27.1).
        if asset_catalog::packs::is_removed(cfg, &pack)? {
            let r = asset_catalog::packs::readd_pack(cfg, &pack, Some(&from))?;
            print_readd(global, &r);
            return Ok(crate::exit::OK);
        }
        let clock = ingest::clock_from_env();
        let (version, _) =
            asset_catalog::packs::release_for(cfg, &pack, args.version.as_deref(), clock.as_ref())?;
        crate::commands::pack_update::install_progress(global);
        stage::set_no_cache(args.no_cache);
        let (license, license_file) = (args.license.clone(), args.license_file);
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
        let mut minter = ingest::minter_from_env()?;
        let resume = ingest::AddResume {
            budget: args.budget_secs.map(Duration::from_secs),
            rescan: args.rescan,
        };
        let mut r =
            match ingest::pack_add_resumable(cfg, &req, resume, clock.as_ref(), &mut minter)? {
                ingest::PackAddOutcome::Added(r) => *r,
                ingest::PackAddOutcome::Incomplete(p) => {
                    print_incomplete(global, &p);
                    return Ok(crate::exit::INCOMPLETE);
                }
            };
        record_license_file(
            cfg,
            &r.pack,
            license.as_deref(),
            license_file,
            &mut r.warnings,
        );
        mark_own(cfg, &r.pack, args.own, &mut r.warnings);
        if license.is_none() && !args.own && !args.no_license_detect {
            crate::commands::pack_license::record_after(global, cfg, &r.pack);
        }
        if global.json {
            support::print_json(&r);
        } else {
            println!(
                "added {} release {}: {} files, {} assets ({} ignored, {} unindexable)",
                r.pack,
                asset_core::types::release_label(&r.release),
                r.files,
                r.assets,
                r.ignored,
                r.unindexable
            );
            for w in &r.warnings {
                eprintln!("warning: {w}");
            }
        }
        Ok(crate::exit::OK)
    })
}

fn print_readd(global: &Global, r: &asset_catalog::packs::ReaddPackResult) {
    if global.json {
        support::print_json(r);
        return;
    }
    match &r.root {
        Some(root) => println!(
            "re-added {} ({}, {} assets, same asset IDs) at {root}",
            r.pack, r.title, r.assets
        ),
        None => println!(
            "re-added {} ({}, {} assets, same asset IDs)",
            r.pack, r.title, r.assets
        ),
    }
    for w in &r.warnings {
        eprintln!("warning: {w}");
    }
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
        if asset_catalog::packs::is_removed(cfg, &pack)? {
            let r = asset_catalog::packs::readd_pack(cfg, &pack, None)?;
            print_readd(global, &r);
            return Ok(crate::exit::OK);
        }
        // A listing names a real release: its version is required (§19.27.4).
        let version: ReleaseVersion = args
            .version
            .as_deref()
            .ok_or_else(|| {
                CatalogError::Invalid("--version is required with --from-manifest".to_owned())
            })?
            .parse()
            .map_err(map_core)?;
        if version.is_unversioned() {
            return Err(CatalogError::Invalid(
                "that version form is reserved for releases without a version".to_owned(),
            ));
        }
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
        let (license, license_file) = (args.license.clone(), args.license_file);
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
        let mut r = ingest::pack_add_listed(cfg, &req)?;
        // A listing has names only: it never yields a suggestion, so there is no hint (§19.24.3).
        record_license_file(
            cfg,
            &r.pack,
            license.as_deref(),
            license_file,
            &mut r.warnings,
        );
        mark_own(cfg, &r.pack, args.own, &mut r.warnings);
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

/// `--license-file` (contract v5 §19.24.3): `PackAddRequest` has no file field, so the file is
/// recorded with the licence through `ingest::set_license` once the release is committed. A file
/// that is not in the release (or any other failure) is a warning: the pack is added either way.
fn record_license_file(
    cfg: &Config,
    pack: &str,
    license: Option<&str>,
    file: Option<String>,
    warnings: &mut Vec<String>,
) {
    let (Some(id), Some(file)) = (license, file) else {
        return;
    };
    let req = SetLicenseRequest {
        pack: pack.to_owned(),
        license: Some(LicenseSpec {
            id: id.to_owned(),
            file: Some(file.clone()),
            commit_to_repo: None,
        }),
    };
    match ingest::set_license(cfg, &req) {
        // The add itself leaves the catalog uncommitted; that warning says nothing new here.
        Ok(res) => warnings.extend(
            res.warnings
                .into_iter()
                .filter(|w| !w.starts_with("the catalog has an uncommitted change")),
        ),
        Err(e) => warnings.push(format!(
            "the licence file was not recorded ({e}); record it with 'assetarium-cli pack license {pack} --set {id} --file <REL>'"
        )),
    }
}

/// `--own` (contract v5 §19.27.2): mark the new pack as the developer's own. A failure is a warning.
fn mark_own(cfg: &Config, pack: &str, own: bool, warnings: &mut Vec<String>) {
    if !own {
        return;
    }
    let req = asset_catalog::packs::EditPackRequest {
        pack: pack.to_owned(),
        own: Some(true),
        ..Default::default()
    };
    match asset_catalog::packs::edit_pack(cfg, &req) {
        Ok(r) => warnings.extend(
            r.warnings
                .into_iter()
                .filter(|w| !w.starts_with("the catalog has an uncommitted change")),
        ),
        Err(e) => warnings.push(format!(
            "the pack was not marked as your own ({e}); run 'assetarium-cli pack edit {pack} --own'"
        )),
    }
}
