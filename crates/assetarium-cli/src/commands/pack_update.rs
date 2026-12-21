//! `pack update` command. Owner: WP-32, WP-71S (the licence hint). Contract: implementation-plan
//! §5.7, §9, §18 (contract v4), §19.24.3.
//! This file owns its own `Args`; `main.rs` only dispatches.
//!
//! Modes (exactly one): `--from DIR` and `--from-manifest FILE` stage a release (exit 0 with the
//! report, 6 when `--budget-secs` ran out); `--apply REPORT` applies a staged report (exit 0, or 5
//! when refused: stale input, tombstone gate, guard, catalog lock).

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use asset_catalog::ingest::{clock_from_env, minter_from_env};
use asset_catalog::reader::map_core;
use asset_catalog::update::apply::{self, ApplyRequest};
use asset_catalog::update::report::ReportKind;
use asset_catalog::update::stage::{
    self, BorrowOutcome, ListingFormat, Progress, ReleaseInput, StageEnv, StageOutcome,
    StageRequest,
};
use asset_catalog::CatalogError;
use asset_core::types::{PackId, ReleaseVersion, SubpackId};

use crate::{exit, support, Global};

#[derive(clap::Args, Debug)]
#[command(group(
    clap::ArgGroup::new("mode")
        .required(true)
        .args(["from", "from_manifest", "apply"])
))]
pub struct Args {
    /// Pack ID
    pub pack: String,
    /// Folder of the new release (read only; hashed, resumable with --budget-secs)
    #[arg(long)]
    pub from: Option<PathBuf>,
    /// A listing of the new release instead of its files
    #[arg(long)]
    pub from_manifest: Option<PathBuf>,
    /// Listing format: assetarium, okf or hashlist
    #[arg(long, requires = "from_manifest")]
    pub format: Option<String>,
    /// Folder holding the same bytes, read for the listing's references (reference-bearing files only)
    #[arg(long, requires = "from_manifest")]
    pub refs_from: Option<PathBuf>,
    /// Stage even when reference-bearing files have no references (grouping will differ)
    #[arg(long, conflicts_with = "apply")]
    pub allow_missing_refs: bool,
    /// Release version label of the new release. Leave it out for a release that has no version
    /// (contract v5 §19.27.4); required with --from-manifest
    #[arg(long, conflicts_with = "apply")]
    pub version: Option<String>,
    /// Explicit release sequence number (needed for a version that sorts before the current one)
    #[arg(long, conflicts_with = "apply")]
    pub seq: Option<u64>,
    /// Stop hashing after this many seconds; progress is kept and the same command continues (exit 6)
    #[arg(long, conflicts_with = "apply")]
    pub budget_secs: Option<u64>,
    /// Forget the saved walk of the folder and walk it again
    #[arg(long, conflicts_with = "apply")]
    pub rescan: bool,
    /// Hash every file again, ignoring the hash cache. The cache is keyed on path, size, mtime
    /// and file ID, so a content change that keeps the size and restores the mtime is invisible
    /// to it; use this when that matters
    #[arg(long, conflicts_with = "apply")]
    pub no_cache: bool,
    /// Apply a staged report.json
    #[arg(long)]
    pub apply: Option<PathBuf>,
    /// Accept the blocking tombstone gate of these sub-pack slugs
    #[arg(long, requires = "apply", num_args = 1..)]
    pub accept_tombstones: Vec<String>,
    /// Also point roots.toml at the folder the release was staged from
    #[arg(long, requires = "apply")]
    pub relink: bool,
    /// After --apply, do not record the licence found in the pack's licence file (§19.27.3)
    #[arg(long, requires = "apply")]
    pub no_license_detect: bool,
}

/// Slug arguments of `--accept-tombstones`; a malformed one is a usage error.
pub(crate) fn parse_slugs(raw: &[String]) -> Result<Vec<SubpackId>, CatalogError> {
    raw.iter()
        .map(|s| s.parse::<SubpackId>().map_err(map_core))
        .collect()
}

/// Print the progress of an interrupted run (exit 6): the contract's JSON, or one line with the
/// same stage name. A stopped walk has no total yet (`total` 0).
pub(crate) fn print_incomplete(global: &Global, p: &Progress) {
    if global.json {
        support::print_json(p);
    } else if p.total == 0 {
        println!(
            "incomplete ({}): {} found so far; run the same command again to continue",
            p.stage, p.done
        );
    } else {
        println!(
            "incomplete ({}): {} of {} done; run the same command again to continue",
            p.stage, p.done, p.total
        );
    }
}

/// In text mode, print the progress of a long hashing run to stderr at most once every 5 s
/// (never with `--json`, which keeps stderr quiet).
pub(crate) fn install_progress(global: &Global) {
    if global.json {
        return;
    }
    let last = std::sync::Mutex::new(Instant::now());
    stage::set_progress_hook(Some(Box::new(move |p: &Progress| {
        let Ok(mut l) = last.lock() else { return };
        if l.elapsed() >= Duration::from_secs(5) {
            *l = Instant::now();
            if p.total == 0 {
                eprintln!("{}: {} found so far", p.stage, p.done);
            } else {
                eprintln!("{}: {} of {}", p.stage, p.done, p.total);
            }
        }
    })));
}

/// `assetarium-cli pack <cmd> <pack> --apply <report>`, with `--accept-tombstones <slug>…` when
/// the report holds a blocking tombstone gate.
pub(crate) fn apply_hint(cmd: &str, staged: &stage::Staged) -> String {
    let mut slugs: Vec<&str> = staged
        .report
        .attention
        .iter()
        .filter(|a| a.blocking)
        .filter_map(|a| a.subpack.as_deref())
        .collect();
    slugs.dedup();
    let mut h = format!(
        "assetarium-cli pack {cmd} {} --apply {}",
        staged.report.pack,
        staged.dir.join(stage::STAGED_REPORT).display()
    );
    if !slugs.is_empty() {
        h.push_str(" --accept-tombstones ");
        h.push_str(&slugs.join(" "));
    }
    h
}

pub fn run(global: &Global, args: Args) -> ExitCode {
    let Args {
        pack,
        from,
        from_manifest,
        format,
        refs_from,
        allow_missing_refs,
        version,
        seq,
        budget_secs,
        rescan,
        no_cache,
        apply,
        accept_tombstones,
        relink,
        no_license_detect,
    } = args;
    support::run(global, |cfg| {
        let pack: PackId = pack.parse().map_err(map_core)?;
        if apply.is_none() && (!accept_tombstones.is_empty() || relink) {
            return Err(CatalogError::Invalid(
                "--accept-tombstones and --relink belong to --apply".to_owned(),
            ));
        }
        if from_manifest.is_none() && (refs_from.is_some() || format.is_some()) {
            return Err(CatalogError::Invalid(
                "--format and --refs-from belong to --from-manifest".to_owned(),
            ));
        }
        if let Some(report) = apply {
            let req = ApplyRequest {
                pack,
                report,
                accept_tombstones: parse_slugs(&accept_tombstones)?,
                relink,
                kind: ReportKind::Update,
            };
            let r = apply::apply(cfg, &req)?;
            if global.json {
                support::print_json(&r);
            } else {
                if r.applied {
                    println!(
                        "applied {} release {} (seq {}); ledger {}",
                        r.pack, r.release, r.seq, r.ledger
                    );
                } else {
                    println!(
                        "nothing to apply: {} release {} is already committed unchanged",
                        r.pack, r.release
                    );
                }
                // The "nothing to apply" line above already says it (WP-34); JSON keeps the warning.
                for w in r
                    .warnings
                    .iter()
                    .filter(|w| !w.starts_with("nothing to apply"))
                {
                    eprintln!("warning: {w}");
                }
            }
            if r.applied && !no_license_detect {
                crate::commands::pack_license::record_after(global, cfg, &r.pack);
            }
            return Ok(exit::OK);
        }

        let clock = clock_from_env();
        if from_manifest.is_some() && version.as_deref().is_none_or(|v| v.trim().is_empty()) {
            return Err(CatalogError::Invalid(
                "--version is required with --from-manifest".to_owned(),
            ));
        }
        let (version, auto_seq): (ReleaseVersion, Option<u64>) =
            asset_catalog::packs::release_for(cfg, &pack, version.as_deref(), clock.as_ref())?;
        let seq = seq.or(auto_seq);
        install_progress(global);
        stage::set_no_cache(no_cache);
        let mut minter = minter_from_env()?;
        let budget = budget_secs.map(Duration::from_secs);
        let folder = from.clone();
        let input = if let Some(dir) = from {
            ReleaseInput::Folder {
                dir,
                budget,
                rescan,
            }
        } else if let Some(file) = from_manifest {
            let fmt: ListingFormat = format.as_deref().unwrap_or("assetarium").parse()?;
            let files = stage::read_listing(&file, fmt)?;
            let mut table = stage::RefsTable::new();
            if let Some(dir) = refs_from {
                let deadline = budget.map(|b| Instant::now() + b);
                match stage::borrow_refs(cfg, &dir, deadline, rescan, clock.as_ref())? {
                    BorrowOutcome::Incomplete(p) => {
                        print_incomplete(global, &p);
                        return Ok(exit::INCOMPLETE);
                    }
                    BorrowOutcome::Complete(t) => table = t,
                }
            }
            ReleaseInput::Listing {
                file,
                files,
                refs: table,
                allow_missing_refs,
            }
        } else {
            return Err(CatalogError::Invalid(
                "give --from DIR, --from-manifest FILE or --apply REPORT".to_owned(),
            ));
        };
        let outcome = stage::stage_update(
            cfg,
            StageRequest {
                pack,
                version,
                seq,
                input,
            },
            StageEnv {
                clock: clock.as_ref(),
                minter: &mut minter,
            },
        )?;
        match outcome {
            StageOutcome::Incomplete(p) => {
                print_incomplete(global, &p);
                Ok(exit::INCOMPLETE)
            }
            StageOutcome::Staged(staged) => {
                if let Some(dir) = &folder {
                    license_hint(global, cfg, &staged.report.pack, dir);
                }
                if global.json {
                    support::print_json(&staged.report);
                } else {
                    print!("{}", staged.report.render_text());
                    println!("staged in {}", staged.dir.display());
                    println!("apply with: {}", apply_hint("update", &staged));
                }
                Ok(exit::OK)
            }
        }
    })
}

/// The one hint line when a licence file in the staged folder suggests a licence other than the
/// recorded one (contract v5 §19.24.3). Printed on stderr; never sets anything. The licence file
/// can be recorded once the release is applied, because `--file` names a file of the current
/// release.
fn license_hint(
    global: &Global,
    cfg: &asset_catalog::config::Config,
    pack: &str,
    dir: &std::path::Path,
) {
    if global.quiet || !dir.is_dir() {
        return;
    }
    let d = asset_catalog::license::detect(dir);
    let Some(suggested) = d.suggested.as_deref() else {
        return;
    };
    let recorded = asset_catalog::ingest::license_report(cfg, pack)
        .ok()
        .and_then(|r| r.current)
        .map(|c| c.id);
    if recorded.as_deref() == Some(suggested) {
        return;
    }
    let how = format!(
        "record it after applying with 'assetarium-cli pack license {pack} --set {{id}} --file {{file}}'"
    );
    if let Some(line) = crate::commands::pack_license::hint_line(&d, &how) {
        eprintln!("{line}");
    }
}
