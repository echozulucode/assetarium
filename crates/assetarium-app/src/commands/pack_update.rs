//! Pack update, older releases from hash listings, and the CLI's location, from the GUI (WP-69).
//!
//! `pack update` in the app: a preflight of the new release folder, staging as the `update` job
//! (resumable hashing in 2 s chunks, cancel between chunks; the catalog does not change), the
//! staged report, then Apply (the staged files exactly, with the accepted tombstone gates and an
//! optional relink, then analyze, thumbnails and classify the pack) or Discard. `pack add
//! --from-manifest` in the app: a preflight of the listing, then the add as the `pack` job
//! (references borrowed from a folder in chunks). All through `asset_catalog::{update, ingest}`,
//! exactly what the CLI runs; no subprocess.
//!
//! Paths from the UI are canonicalised and checked here; staging folders and reports are found
//! from the pack ID and version only (`stage::staging_dir`), never from a path the UI sends. Pack
//! folders and listings are only read (I5); staged files live in the machine-local data folder.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use asset_catalog::ingest::{self, PackAddListedRequest};
use asset_catalog::update::apply::{self, ApplyRequest};
use asset_catalog::update::report::{ReportKind, UpdateReport};
use asset_catalog::update::stage::{
    self, BorrowOutcome, ListingFormat, RefsTable, ReleaseInput, StageEnv, StageOutcome,
    StageRequest,
};
use asset_core::ledger::Ledger;
use asset_core::pack::PackYaml;
use asset_core::paths::{display_path, Roots};
use asset_core::types::{PackId, ReleaseVersion, SubpackId};
use asset_core::RelPath;

use super::catalog_admin::{
    canonical_or, catalog_job_idle, clip, existing_dir, invalid, location_notes_for, note,
    progress, refresh_reader, rule_pack_names, run_chain, suggest, version_in, walk,
};
use super::{cat_err, guarded, launch_job, need_open, JOB_CHUNK};
use crate::dto::*;
use crate::jobs::{JobCtx, JobRunner, PACK_JOB, UPDATE_JOB};
use crate::{AppCore, AppError};

/// Largest listing file the app reads (the listing reader's own bound is 2,000,000 lines of at
/// most 64 KiB; KayKit's OKF path index is about 4 MB).
pub const LISTING_MAX_BYTES: u64 = 512 * 1024 * 1024;
/// Report lines sent to the UI per list (`attention`, `impact`); the totals say how many exist.
const MAX_REPORT_LINES: usize = 200;
/// Time cap of the same-path look in `preflight_listing`.
const REFS_LOOK_CAP: Duration = Duration::from_millis(1500);

fn pack_id(pack: &str) -> Result<PackId, AppError> {
    pack.trim()
        .parse()
        .map_err(|_| invalid(format!("unknown pack {:?}", clip(pack.trim(), 64))))
}

fn release_version(v: &str) -> Result<ReleaseVersion, AppError> {
    v.trim().parse().map_err(|_| {
        invalid(format!(
            "version {:?}: use up to 32 characters a-z, 0-9 and . + _ -, starting with a letter or digit",
            clip(v.trim(), 64)
        ))
    })
}

/// The pack's committed ledger header (release and seq), or `not_found`.
fn committed(s: &super::Session, pack: &PackId) -> Result<(String, u64), AppError> {
    let ledger = asset_core::index::build::packs_dir(s.reader.catalog_dir())
        .join(pack.as_str())
        .join(asset_core::index::build::LEDGER_NAME);
    let snap = Ledger::read_snapshot_opt(&ledger)
        .map_err(|e| AppError::new("error", e.to_string()))?
        .ok_or_else(|| {
            AppError::new(
                "not_found",
                format!("pack {pack} has no committed release in this catalog"),
            )
        })?;
    let h = snap.ledger.header;
    Ok((h.release.to_string(), u64::from(h.seq)))
}

fn pack_title(s: &super::Session, pack: &PackId) -> String {
    s.reader
        .packs()
        .ok()
        .and_then(|v| v.into_iter().find(|p| p.pack == pack.as_str()))
        .map(|p| p.title)
        .unwrap_or_else(|| pack.to_string())
}

fn configured_root(s: &super::Session, pack: &PackId) -> Option<PathBuf> {
    Roots::load(&s.cfg.roots)
        .ok()
        .and_then(|r| r.configured(pack).map(Path::to_path_buf))
}

// ------------------------------------------------------------------------------- preflight

/// `preflight_update`: a bounded, read-only look at the folder of a new release of `pack`.
pub fn preflight_update(
    core: &AppCore,
    pack: &str,
    dir: &str,
) -> Result<UpdatePreflight, AppError> {
    let s = need_open(core)?;
    let id = pack_id(pack)?;
    let (current_release, current_seq) = committed(&s, &id)?;
    let folder = existing_dir(dir, "release folder")?;
    let mut notes = location_notes_for(core, &folder, Some(id.as_str()));
    if !notes.iter().any(|n| n.blocking) {
        if let Err(e) = guarded("preflight", || {
            ingest::check_add_folder(&s.cfg, &folder).map_err(cat_err)
        }) {
            notes.push(note("refused", true, e.message));
        }
    }
    let cap = core
        .inner
        .hooks
        .preflight_cap
        .unwrap_or(super::PREFLIGHT_TIME_CAP);
    let started = Instant::now();
    let w = walk(&folder, cap);
    let elapsed_ms = started.elapsed().as_millis() as u64;
    let name = folder
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| display_path(&folder));
    for r in &w.nested {
        let mut n = note(
            "nested_repo",
            false,
            format!("{r}/ holds its own git repository. The scanner skips it; to record that, add {r}/** to the pack's ignore list in pack.yaml before staging."),
        );
        n.ignore = Some(format!("{r}/**"));
        n.folders = vec![r.clone()];
        notes.push(n);
    }
    if !w.complete {
        notes.push(note(
            "walk_truncated",
            false,
            format!(
                "Counted for {:.1} s and stopped: the folder holds at least {} files. Staging hashes them in the background and can be canceled and resumed.",
                cap.as_secs_f64(),
                w.files
            ),
        ));
    } else if w.files == 0 {
        notes.push(note("empty", true, "This folder holds no files."));
    }
    let suggested_version = folder
        .ancestors()
        .take(4)
        .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .find_map(|n| version_in(&n));
    let suggested_after_current = suggested_version.as_deref().is_some_and(|v| {
        stage::compare_versions(v, &current_release) == std::cmp::Ordering::Greater
    });
    // Licence files in the new release (contract v5 §19.24.3): a suggestion that differs from the
    // recorded id is a non-blocking note; nothing is ever set from here.
    let license = asset_catalog::license::detect(&folder);
    let recorded = s
        .reader
        .packs()
        .ok()
        .and_then(|v| v.into_iter().find(|p| p.pack == id.as_str()))
        .and_then(|p| p.license);
    if let (Some(sug), Some(rec)) = (&license.suggested, &recorded) {
        if sug != rec {
            notes.push(note(
                "license_changed",
                false,
                format!(
                    "The licence file {} looks like {sug}, but the pack records {rec}. Check it; Packs > Edit changes the recorded licence.",
                    license.suggested_file.as_deref().unwrap_or("?")
                ),
            ));
        }
    }
    let mut top = w.top;
    top.sort();
    top.truncate(64);
    let mut nested = w.nested;
    nested.sort();
    let blocked = notes.iter().any(|n| n.blocking);
    Ok(UpdatePreflight {
        title: pack_title(&s, &id),
        current_root: configured_root(&s, &id).map(|p| display_path(&p)),
        pack: id.to_string(),
        current_release,
        current_seq,
        folder: display_path(&folder),
        name,
        suggested_version,
        suggested_after_current,
        files: w.files,
        bytes: w.bytes,
        complete: w.complete,
        elapsed_ms,
        top_folders: top,
        nested_repos: nested,
        notes,
        blocked,
        license: Some(license),
    })
}

// ------------------------------------------------------------------------------- staging

struct StagePlan {
    pack: PackId,
    version: ReleaseVersion,
    seq: Option<u64>,
    dir: PathBuf,
    rescan: bool,
}

/// `stage_update`: validate, then stage the new release as the `update` job. Nothing in the
/// catalog changes; the staged files and report go to `staging/<pack>/<version>/` in the data
/// folder. A canceled staging resumes from the hash cache when started again.
pub fn stage_update(core: &AppCore, r: &StageUpdateRequest) -> Result<JobStatus, AppError> {
    catalog_job_idle(core)?;
    let s = need_open(core)?;
    let pack = pack_id(&r.pack)?;
    if asset_core::index::build::pack_removed(s.reader.catalog_dir(), pack.as_str()) {
        return Err(AppError::new(
            "denied",
            asset_catalog::packs::removed_message(pack.as_str(), None),
        ));
    }
    let (current, current_seq) = committed(&s, &pack)?;
    // An empty version is valid (contract v5 §19.27.4): the release gets a key `0+YYYYMMDD` and,
    // when that key does not sort after the current release, the next sequence number.
    let (version, auto_seq) = if r.version.trim().is_empty() {
        let clock = ingest::clock_from_env();
        guarded("pack update", || {
            asset_catalog::packs::release_for(&s.cfg, &pack, None, clock.as_ref()).map_err(cat_err)
        })?
    } else {
        let v = release_version(&r.version)?;
        if v.is_unversioned() {
            return Err(invalid(
                "that version form is reserved for releases without a version; leave the version empty instead",
            ));
        }
        (v, None)
    };
    let seq_given = r.seq.or(auto_seq);
    if let Some(seq) = seq_given {
        if seq <= current_seq {
            return Err(invalid(format!(
                "sequence {seq} is not above the committed sequence {current_seq} of pack {pack}"
            )));
        }
    } else if stage::compare_versions(version.as_str(), &current) != std::cmp::Ordering::Greater {
        return Err(invalid(format!(
            "version {version} does not sort after the current release {current}; give a sequence number above {current_seq} to stage it anyway"
        )));
    }
    let folder = existing_dir(&r.dir, "release folder")?;
    if let Some(n) = location_notes_for(core, &folder, Some(pack.as_str()))
        .into_iter()
        .find(|n| n.blocking)
    {
        return Err(AppError::new("denied", n.message));
    }
    let folder = guarded("pack update", || {
        ingest::check_add_folder(&s.cfg, &folder).map_err(cat_err)
    })?;
    let plan = Arc::new(StagePlan {
        pack,
        version,
        seq: seq_given,
        dir: folder,
        rescan: r.rescan,
    });
    let w = core.inner.me.clone();
    let chunk = core.inner.hooks.pack_chunk.unwrap_or(JOB_CHUNK);
    let runner: JobRunner = Arc::new(move |_job: &str, ctx: &JobCtx| {
        let core = w
            .upgrade()
            .ok_or_else(|| AppError::new("unavailable", "shutting down"))?;
        run_stage(&core, &plan, chunk, ctx)
    });
    launch_job(core, UPDATE_JOB, runner)
}

fn run_stage(
    core: &AppCore,
    plan: &StagePlan,
    chunk: Duration,
    ctx: &JobCtx,
) -> Result<Option<String>, AppError> {
    let s = need_open(core)?;
    let pack = plan.pack.to_string();
    let clock = ingest::clock_from_env();
    let mut minter = guarded("pack update", || ingest::minter_from_env().map_err(cat_err))?;
    progress(ctx, &pack, "walk", 0, 0);
    let mut first = true;
    let staged = loop {
        if ctx.canceled() {
            return Ok(Some(format!(
                "canceled; staging {pack} {} again resumes where it stopped",
                plan.version
            )));
        }
        let rescan = first && plan.rescan;
        first = false;
        let out = guarded("pack update", || {
            stage::stage_update(
                &s.cfg,
                StageRequest {
                    pack: plan.pack.clone(),
                    version: plan.version.clone(),
                    seq: plan.seq,
                    input: ReleaseInput::Folder {
                        dir: plan.dir.clone(),
                        budget: Some(chunk),
                        rescan,
                    },
                },
                StageEnv {
                    clock: clock.as_ref(),
                    minter: &mut minter,
                },
            )
            .map_err(cat_err)
        })?;
        match out {
            StageOutcome::Staged(st) => break st,
            StageOutcome::Incomplete(p) => {
                progress(ctx, &pack, &p.stage, p.done as u64, p.total as u64);
            }
        }
    };
    let a = &staged.report.assets;
    let gates = staged.report.blocking_subpacks().len();
    Ok(Some(format!(
        "staged {pack} {}: {} new, {} changed, {} moved, {} tombstoned{}; review the report, then apply or discard",
        staged.report.to,
        a.new,
        a.changed,
        a.moved,
        a.tombstoned,
        if gates > 0 {
            format!(" ({gates} sub-pack{} need{} accepting)", if gates == 1 { "" } else { "s" }, if gates == 1 { "s" } else { "" })
        } else {
            String::new()
        }
    )))
}

// ------------------------------------------------------------------------------- staged report

/// Staged versions of `pack` that have a report (version, report path, modified), newest first.
fn staged_reports(cfg: &asset_catalog::config::Config, pack: &PackId) -> Vec<(String, PathBuf)> {
    let dir = stage::staging_root(cfg).join(pack.as_str());
    let Ok(rd) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut v: Vec<(std::time::SystemTime, String, PathBuf)> = rd
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            name.parse::<ReleaseVersion>().ok()?;
            let report = e.path().join(stage::STAGED_REPORT);
            let m = std::fs::metadata(&report).ok()?.modified().ok()?;
            Some((m, name, report))
        })
        .collect();
    v.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    v.into_iter().map(|(_, n, p)| (n, p)).collect()
}

/// The newest staged version of `pack` waiting for review (`PackInfo.staged`).
pub(super) fn staged_version(cfg: &asset_catalog::config::Config, pack: &PackId) -> Option<String> {
    staged_reports(cfg, pack).into_iter().next().map(|(v, _)| v)
}

fn u(n: usize) -> u64 {
    n as u64
}

fn view(
    cfg: &asset_catalog::config::Config,
    pack: &PackId,
    report: UpdateReport,
    report_path: &Path,
    current_root: Option<String>,
) -> StagedUpdate {
    // Stale when any input moved since staging (what Apply checks first).
    let stale = (|| -> Option<String> {
        let from: ReleaseVersion = report.from.parse().ok()?;
        let dir = report_path.parent()?;
        match apply::current_inputs(cfg, pack, &from, dir) {
            Ok(now) => apply::first_stale(&report.inputs, &now).map(str::to_owned),
            Err(_) => Some("prev_manifest".to_owned()),
        }
    })();
    let blocking: Vec<String> = report
        .blocking_subpacks()
        .into_iter()
        .map(str::to_owned)
        .collect();
    let f = &report.files;
    let a = &report.assets;
    let mut projects: Vec<&str> = report.impact.iter().map(|i| i.project.as_str()).collect();
    projects.sort();
    projects.dedup();
    StagedUpdate {
        pack: report.pack.clone(),
        from: report.from.clone(),
        to: report.to.clone(),
        seq: report.seq,
        source_kind: report.source.kind.clone(),
        source_path: report.source.path.clone(),
        staging_dir: report_path.parent().map(display_path).unwrap_or_default(),
        stale,
        files: UpdateFiles {
            unchanged: u(f.unchanged),
            moved_same_key: u(f.moved_same_key),
            moved_blob_only: u(f.moved_blob_only),
            changed: u(f.changed),
            new: u(f.new),
            removed: u(f.removed),
            ignored: u(f.ignored),
            unindexable: u(f.unindexable),
            unreadable: u(f.unreadable),
            key_collision: u(f.key_collision),
            refs_missing: u(f.refs_missing),
        },
        assets: UpdateAssets {
            unchanged: u(a.unchanged),
            moved: u(a.moved),
            changed: u(a.changed),
            new: u(a.new),
            tombstoned: u(a.tombstoned),
            revived: u(a.revived),
        },
        subpacks: report
            .subpacks
            .iter()
            .map(|l| UpdateSubpack {
                folder: l.folder.clone(),
                slug: l.slug.clone(),
                signal: l.signal.clone(),
                tombstoned: u(l.assets.tombstoned),
                active_before: u(l.assets.active_before),
                gate: blocking.contains(&l.slug),
            })
            .collect(),
        attention: report
            .attention
            .iter()
            .take(MAX_REPORT_LINES)
            .map(|i| UpdateAttention {
                blocking: i.blocking,
                code: serde_json::to_value(i.code)
                    .ok()
                    .and_then(|v| v.as_str().map(str::to_owned))
                    .unwrap_or_default(),
                subpack: i.subpack.clone(),
                asset: i.asset.clone(),
                reason: i.reason.clone(),
                detail: i.detail.clone(),
            })
            .collect(),
        attention_total: u(report.attention.len()),
        blocking_subpacks: blocking,
        impact: report
            .impact
            .iter()
            .take(MAX_REPORT_LINES)
            .map(|i| UpdateImpact {
                project: i.project.clone(),
                asset: i.asset.clone(),
                status: i.status.as_str().to_owned(),
                format: i.format.clone(),
            })
            .collect(),
        impact_total: u(report.impact.len()),
        impact_projects: u(projects.len()),
        reclassify: u(report.reclassify.len()),
        current_root,
    }
}

/// `get_staged_update`: the newest staged update of `pack` with its report, or `None`.
pub fn get_staged_update(core: &AppCore, pack: &str) -> Result<Option<StagedUpdate>, AppError> {
    let s = need_open(core)?;
    let id = pack_id(pack)?;
    let Some((_, path)) = staged_reports(&s.cfg, &id).into_iter().next() else {
        return Ok(None);
    };
    let report = guarded("staged report", || {
        UpdateReport::read(&path).map_err(cat_err)
    })?;
    if report.pack != id.as_str() || report.kind != ReportKind::Update {
        return Err(invalid(format!(
            "the staged report in {} is not an update of pack {id}",
            display_path(path.parent().unwrap_or(&path))
        )));
    }
    let root = configured_root(&s, &id).map(|p| display_path(&p));
    Ok(Some(view(&s.cfg, &id, report, &path, root)))
}

/// `discard_update`: delete the staged files of `pack` `version` (machine-local; the catalog is
/// not touched). The hash cache is kept, so staging the same folder again is fast.
pub fn discard_update(core: &AppCore, pack: &str, version: &str) -> Result<bool, AppError> {
    let s = need_open(core)?;
    let id = pack_id(pack)?;
    let v = release_version(version)?;
    if core.inner.jobs.get(UPDATE_JOB)?.state == "running" {
        return Err(AppError::new(
            "unavailable",
            "a pack update is running; cancel it first",
        ));
    }
    let dir = stage::staging_dir(&s.cfg, &id, &v);
    // Only a folder below `staging/<pack>/` built from validated parts is removed.
    if !dir.starts_with(stage::staging_root(&s.cfg)) {
        return Err(invalid("not a staging folder"));
    }
    match std::fs::remove_dir_all(&dir) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(AppError::new("io", format!("{}: {e}", display_path(&dir)))),
    }
}

// ------------------------------------------------------------------------------- apply

struct ApplyPlan {
    pack: PackId,
    version: ReleaseVersion,
    report: PathBuf,
    accept: Vec<SubpackId>,
    relink: bool,
    chain: bool,
}

/// `apply_update`: apply the staged update of `pack` `version` as the `update` job (the core
/// re-checks every input and the tombstone gate under the catalog lock), then optionally analyze,
/// render thumbnails and classify the pack. The staging folder is removed after a commit.
pub fn apply_update(core: &AppCore, r: &ApplyUpdateRequest) -> Result<JobStatus, AppError> {
    catalog_job_idle(core)?;
    let s = need_open(core)?;
    let pack = pack_id(&r.pack)?;
    let version = release_version(&r.version)?;
    let report = stage::staging_dir(&s.cfg, &pack, &version).join(stage::STAGED_REPORT);
    if !report.is_file() {
        return Err(AppError::new(
            "not_found",
            format!("no staged update {version} of pack {pack}; stage it first"),
        ));
    }
    let mut accept = Vec::new();
    for slug in &r.accept_tombstones {
        accept.push(
            slug.trim()
                .parse::<SubpackId>()
                .map_err(|_| invalid(format!("sub-pack {:?}", clip(slug, 64))))?,
        );
    }
    let plan = Arc::new(ApplyPlan {
        pack,
        version,
        report,
        accept,
        relink: r.relink,
        chain: r.chain,
    });
    let w = core.inner.me.clone();
    let runner: JobRunner = Arc::new(move |_job: &str, ctx: &JobCtx| {
        let core = w
            .upgrade()
            .ok_or_else(|| AppError::new("unavailable", "shutting down"))?;
        run_apply(&core, &plan, ctx)
    });
    launch_job(core, UPDATE_JOB, runner)
}

fn run_apply(core: &AppCore, plan: &ApplyPlan, ctx: &JobCtx) -> Result<Option<String>, AppError> {
    let s = need_open(core)?;
    let pack = plan.pack.to_string();
    progress(ctx, &pack, "apply", 0, 0);
    let r = guarded("pack update --apply", || {
        apply::apply(
            &s.cfg,
            &ApplyRequest {
                pack: plan.pack.clone(),
                report: plan.report.clone(),
                accept_tombstones: plan.accept.clone(),
                relink: plan.relink,
                kind: ReportKind::Update,
            },
        )
        .map_err(cat_err)
    })?;
    // Committed (or already committed unchanged): the staged files have served their purpose.
    if let Some(dir) = plan.report.parent() {
        if dir.starts_with(stage::staging_root(&s.cfg)) {
            if let Err(e) = std::fs::remove_dir_all(dir) {
                tracing::warn!("staging folder {} not removed: {e}", dir.display());
            }
        }
    }
    let mut msg = if r.applied {
        format!("applied {pack} {} (seq {})", r.release, r.seq)
    } else {
        format!(
            "nothing to apply: {pack} {} is already committed unchanged",
            plan.version
        )
    };
    if let Some(root) = &r.relinked {
        msg.push_str(&format!("; folder set to {}", clip(root, 200)));
    }
    let warnings: Vec<&String> = r
        .warnings
        .iter()
        .filter(|w| !w.starts_with("nothing to apply"))
        .collect();
    for w in &warnings {
        tracing::warn!("pack update {pack}: {w}");
    }
    if let Some(w) = warnings.first() {
        msg.push_str(&format!(" (warning: {})", clip(w, 160)));
    }
    if r.applied {
        msg.push_str(&super::catalog_admin::license_note(&s.cfg, &pack));
    }
    // The new release shows in the gallery now (one refresh), before the slower steps (WP-65).
    refresh_reader(core);
    if !plan.chain || !r.applied {
        return Ok(Some(msg));
    }
    Ok(Some(run_chain(core, &s, &pack, ctx, msg)))
}

// ------------------------------------------------------------------------------- listings

fn listing_format(f: &str) -> Result<ListingFormat, AppError> {
    f.parse::<ListingFormat>().map_err(cat_err)
}

fn format_name(f: ListingFormat) -> &'static str {
    match f {
        ListingFormat::Okf => "okf",
        ListingFormat::Assetarium => "assetarium",
        ListingFormat::Hashlist => "hashlist",
    }
}

/// An absolute, existing regular file from the UI, canonicalised, at most [`LISTING_MAX_BYTES`].
fn existing_file(file: &str) -> Result<(PathBuf, u64), AppError> {
    let raw = file.trim();
    if raw.is_empty() {
        return Err(invalid("choose the listing file"));
    }
    let p = PathBuf::from(raw);
    if !p.is_absolute() {
        return Err(invalid(format!(
            "the listing must be an absolute path: {}",
            clip(raw, 200)
        )));
    }
    let md = std::fs::metadata(&p)
        .map_err(|_| AppError::new("not_found", format!("{} does not exist", clip(raw, 200))))?;
    if !md.is_file() {
        return Err(invalid(format!("{} is not a file", clip(raw, 200))));
    }
    if md.len() > LISTING_MAX_BYTES {
        return Err(invalid(format!(
            "{} is larger than {} MiB; that is not a listing",
            clip(raw, 200),
            LISTING_MAX_BYTES >> 20
        )));
    }
    let canon = p
        .canonicalize()
        .map_err(|e| AppError::new("io", format!("{}: {e}", clip(raw, 200))))?;
    Ok((canon, md.len()))
}

/// `name:123: message` -> (123, message) from the listing reader's errors.
fn split_line(msg: &str) -> ListingProblem {
    // CoreError::Manifest renders as "<file>:<line>: <msg>" (possibly behind a prefix).
    let mut best: Option<(u64, String)> = None;
    for (i, _) in msg.match_indices(':') {
        let tail = &msg[i + 1..];
        let digits: String = tail.chars().take_while(char::is_ascii_digit).collect();
        if !digits.is_empty() && tail[digits.len()..].starts_with(':') {
            if let Ok(n) = digits.parse() {
                best = Some((n, tail[digits.len() + 1..].trim().to_owned()));
            }
        }
    }
    match best {
        Some((line, m)) => ListingProblem {
            line: Some(line),
            message: clip(&m, 400),
        },
        None => ListingProblem {
            line: None,
            message: clip(msg, 400),
        },
    }
}

fn count_lines(path: &Path) -> u64 {
    use std::io::BufRead;
    let Ok(f) = std::fs::File::open(path) else {
        return 0;
    };
    let mut r = std::io::BufReader::new(f);
    let mut buf = Vec::new();
    let mut n = 0u64;
    loop {
        buf.clear();
        match r.read_until(b'\n', &mut buf) {
            Ok(0) | Err(_) => break,
            Ok(_) => {
                if !buf.iter().all(u8::is_ascii_whitespace) {
                    n += 1;
                }
            }
        }
    }
    n
}

/// `preflight_listing`: read and check a listing before `add_pack_listing` (format errors with
/// line numbers, what the ignores leave, which reference-bearing files still need references).
/// Reads the listing and stats files in the references folder; writes nothing.
pub fn preflight_listing(
    core: &AppCore,
    r: &ListingPreflightRequest,
) -> Result<ListingPreflight, AppError> {
    let s = need_open(core)?;
    let fmt = listing_format(&r.format)?;
    let (file, bytes) = existing_file(&r.file)?;
    let refs_dir = match r
        .refs_from
        .as_deref()
        .map(str::trim)
        .filter(|d| !d.is_empty())
    {
        Some(d) => Some(existing_dir(d, "references folder")?),
        None => None,
    };
    let mut notes = Vec::new();
    let lines = count_lines(&file);
    let taken: Vec<String> = s
        .reader
        .packs()
        .map(|v| v.into_iter().map(|p| p.pack).collect())
        .unwrap_or_default();
    // Names come from the references folder (a later release of the same pack), else the folder
    // holding the listing; never from the listing's own file name.
    let base = refs_dir
        .clone()
        .or_else(|| file.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| file.clone());
    let sug = suggest(&base, &taken);
    let stem = file
        .file_stem()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut out = ListingPreflight {
        file: display_path(&file),
        format: format_name(fmt).to_owned(),
        bytes,
        lines,
        listed: 0,
        kept: 0,
        ignored: 0,
        unindexable: 0,
        key_collisions: 0,
        hashes: Vec::new(),
        error: None,
        ref_bearing: 0,
        refs_cached: 0,
        refs_needed: 0,
        refs_from: refs_dir.as_deref().map(display_path),
        refs_same_path: None,
        refs_checked_all: true,
        suggested_pack: sug.pack,
        suggested_title: sug.title,
        // A version in the listing's own name only: the references folder is another release.
        suggested_version: version_in(&stem),
        suggested_rules: sug.rules,
        rule_packs: rule_pack_names(),
        notes: Vec::new(),
        blocked: false,
        license: None,
    };
    if let Some(d) = &refs_dir {
        let catalog = canonical_or(s.reader.catalog_dir());
        if d.starts_with(&catalog) {
            notes.push(note(
                "refs_folder",
                true,
                "The references folder is inside the catalog. Choose the folder of a release that holds the same files.",
            ));
        }
    }
    let files = match stage::read_listing(&file, fmt) {
        Ok(f) => f,
        Err(e) => {
            let p = split_line(&cat_err(e).message);
            notes.push(note(
                "listing_error",
                true,
                match p.line {
                    Some(l) => format!("Line {l}: {}", p.message),
                    None => p.message.clone(),
                },
            ));
            out.error = Some(p);
            out.blocked = true;
            out.notes = notes;
            return Ok(out);
        }
    };
    out.listed = files.len() as u64;
    let url_files = files
        .iter()
        .filter(|f| f.path.to_ascii_lowercase().ends_with(".url"))
        .count();
    let ignore: Vec<String> = r
        .ignore
        .iter()
        .map(|g| g.trim().to_owned())
        .filter(|g| !g.is_empty())
        .collect();
    if url_files > 0 && !ignore.iter().any(|g| g == "*.url") {
        let mut n = note(
            "url_files",
            false,
            format!("The listing names {url_files} .url shortcut file(s). The KayKit runbook ignores them (*.url) so the release matches the later folder."),
        );
        n.ignore = Some("*.url".to_owned());
        notes.push(n);
    }
    let pack: PackId = sug_pack_or_placeholder(&out.suggested_pack);
    let mut py = PackYaml::new(pack.clone());
    py.ignore = ignore;
    let version: ReleaseVersion = "0".parse().expect("valid version");
    let (manifest, skips) = match stage::manifest_from_listing(&pack, &version, 1, &files, &py) {
        Ok(m) => m,
        Err(e) => {
            let msg = cat_err(e).message;
            notes.push(note("listing_error", true, msg.clone()));
            out.error = Some(ListingProblem {
                line: None,
                message: clip(&msg, 400),
            });
            out.blocked = true;
            out.notes = notes;
            return Ok(out);
        }
    };
    out.kept = manifest.entries.len() as u64;
    // Licence files by name from the listing only; never a suggestion (contract v5 §19.24.3).
    out.license = Some(asset_catalog::license::detect_names(
        manifest.entries.iter().map(|e| (e.path.as_str(), e.size)),
    ));
    out.ignored = skips.ignored as u64;
    out.unindexable = skips.unindexable.len() as u64;
    out.key_collisions = skips.key_collision as u64;
    out.hashes = manifest.header.hashes.clone();
    for r in &skips.nested_repos {
        let mut n = note(
            "nested_repo",
            false,
            format!("The listing names files below {r}/, which holds its own git repository; they are skipped, as the scanner skips such a folder."),
        );
        n.folders = vec![r.clone()];
        notes.push(n);
    }
    if !skips.unindexable.is_empty() {
        notes.push(note(
            "unindexable",
            false,
            format!(
                "{} listed path(s) cannot be indexed and are skipped (first: {}).",
                skips.unindexable.len(),
                clip(&skips.unindexable[0].path, 120)
            ),
        ));
    }

    // References: what the cache already has, then what the references folder must supply.
    let bearing: Vec<&asset_core::manifest::ManifestEntry> = manifest
        .entries
        .iter()
        .filter(|e| {
            e.path
                .ext_lower()
                .is_some_and(|x| asset_core::refs::is_ref_bearing_ext(&x))
        })
        .collect();
    out.ref_bearing = bearing.len() as u64;
    let cached = guarded("references", || {
        stage::refs_from_cache(&s.cfg, &manifest.entries).map_err(cat_err)
    })
    .unwrap_or_else(|_| RefsTable::new());
    let needed: Vec<&RelPath> = stage::missing_refs(&manifest.entries, &cached);
    out.refs_needed = needed.len() as u64;
    out.refs_cached = out.ref_bearing - out.refs_needed;
    match (&refs_dir, needed.is_empty()) {
        (_, true) => {}
        (None, false) => notes.push(note(
            "refs_needed",
            true,
            format!(
                "{} reference-bearing file(s) (.gltf, .glb, .obj, .mtl) need their references, and a listing has no bytes. Choose a folder that holds the same files (for KayKit v5: the v6.1 folder), or allow missing references (the grouping then differs).",
                needed.len()
            ),
        )),
        (Some(d), false) => {
            let by_path: std::collections::HashMap<&str, u64> = manifest
                .entries
                .iter()
                .map(|e| (e.path.as_str(), e.size))
                .collect();
            let started = Instant::now();
            let mut same = 0u64;
            let mut looked = 0usize;
            for p in &needed {
                if started.elapsed() >= REFS_LOOK_CAP {
                    out.refs_checked_all = false;
                    break;
                }
                looked += 1;
                let mut full = d.clone();
                for seg in p.as_str().split('/') {
                    full.push(seg);
                }
                if let Ok(md) = std::fs::symlink_metadata(&full) {
                    if md.is_file() && by_path.get(p.as_str()) == Some(&md.len()) {
                        same += 1;
                    }
                }
            }
            out.refs_same_path = Some(same);
            let unmatched = looked as u64 - same;
            if unmatched > 0 {
                notes.push(note(
                    "refs_unmatched",
                    false,
                    format!(
                        "{unmatched} of {looked} file(s) checked have no file of the same size at the same path in the references folder. The add matches by content, so moved files still count; if any stay without references the add stops and says which{}.",
                        if out.refs_checked_all { "" } else { " (only part was checked in the time allowed)" }
                    ),
                ));
            }
        }
    }
    out.blocked = notes.iter().any(|n| n.blocking);
    out.notes = notes;
    Ok(out)
}

fn sug_pack_or_placeholder(p: &str) -> PackId {
    p.parse()
        .unwrap_or_else(|_| "pack".parse().expect("valid pack id"))
}

struct ListingPlan {
    req: PackAddListedRequest,
    refs_from: Option<PathBuf>,
}

/// `add_pack_listing`: validate, then add the pack from a listing as the `pack` job (references
/// borrowed from the references folder in chunks, cancel between chunks, resumable). No folder is
/// recorded for the pack: its assets are unavailable until a later release is added with Update
/// pack (and "point the pack at the new folder").
pub fn add_pack_listing(core: &AppCore, r: &AddListingRequest) -> Result<JobStatus, AppError> {
    catalog_job_idle(core)?;
    let s = need_open(core)?;
    let pack: PackId = r.pack.trim().parse().map_err(|_| {
        invalid(format!(
            "pack ID {:?}: use 2-48 characters a-z, 0-9 and -, starting with a letter or digit",
            clip(r.pack.trim(), 64)
        ))
    })?;
    let version = release_version(&r.version)?;
    let fmt = listing_format(&r.format)?;
    let (listing, _) = existing_file(&r.listing)?;
    let refs_from = match r
        .refs_from
        .as_deref()
        .map(str::trim)
        .filter(|d| !d.is_empty())
    {
        Some(d) => {
            let d = existing_dir(d, "references folder")?;
            if d.starts_with(canonical_or(s.reader.catalog_dir())) {
                return Err(AppError::new(
                    "denied",
                    "the references folder is inside the catalog",
                ));
            }
            Some(d)
        }
        None => None,
    };
    let rules = r
        .rules
        .as_deref()
        .map(str::trim)
        .filter(|x| !x.is_empty())
        .map(str::to_owned);
    if let Some(x) = &rules {
        if !rule_pack_names().contains(x) {
            return Err(invalid(format!("unknown rule pack {:?}", clip(x, 32))));
        }
    }
    let opt = |v: &Option<String>, n: usize| {
        v.as_deref()
            .map(str::trim)
            .filter(|x| !x.is_empty())
            .map(|x| clip(x, n))
    };
    let license = opt(&r.license, 64);
    if let Some(l) = &license {
        if !l
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '+' | ' ' | '(' | ')'))
        {
            return Err(invalid(format!(
                "license {l:?}: use an SPDX expression such as CC0-1.0"
            )));
        }
    }
    let mut ignore = Vec::new();
    for g in &r.ignore {
        let g = g.trim();
        if g.is_empty() {
            continue;
        }
        if g.len() > 256 || g.contains('\\') {
            return Err(invalid(format!(
                "ignore pattern {:?}: use / between folders, at most 256 characters",
                clip(g, 64)
            )));
        }
        ignore.push(g.to_owned());
    }
    let ledger = asset_core::index::build::packs_dir(s.reader.catalog_dir())
        .join(pack.as_str())
        .join(asset_core::index::build::LEDGER_NAME);
    if ledger.exists() {
        return Err(AppError::new(
            "denied",
            format!("pack {pack} is already in this catalog; choose another pack ID (or use Update pack for a new release)"),
        ));
    }
    let plan = Arc::new(ListingPlan {
        req: PackAddListedRequest {
            pack,
            version,
            title: opt(&r.title, 200),
            publisher: None,
            license,
            rules,
            sha256: r.sha256,
            ignore,
            listing,
            files: Vec::new(),
            refs: RefsTable::new(),
            allow_missing_refs: r.allow_missing_refs,
        },
        refs_from,
    });
    let fmt_name = format_name(fmt);
    let w = core.inner.me.clone();
    let chunk = core.inner.hooks.pack_chunk.unwrap_or(JOB_CHUNK);
    let runner: JobRunner = Arc::new(move |_job: &str, ctx: &JobCtx| {
        let core = w
            .upgrade()
            .ok_or_else(|| AppError::new("unavailable", "shutting down"))?;
        run_listing(&core, &plan, fmt_name, chunk, ctx)
    });
    launch_job(core, PACK_JOB, runner)
}

fn run_listing(
    core: &AppCore,
    plan: &ListingPlan,
    fmt: &str,
    chunk: Duration,
    ctx: &JobCtx,
) -> Result<Option<String>, AppError> {
    let s = need_open(core)?;
    let pack = plan.req.pack.to_string();
    let clock = ingest::clock_from_env();
    let mut refs = RefsTable::new();
    if let Some(dir) = &plan.refs_from {
        progress(ctx, &pack, "refs", 0, 0);
        refs = loop {
            if ctx.canceled() {
                return Ok(Some(format!(
                    "canceled; adding {pack} {} again resumes where it stopped",
                    plan.req.version
                )));
            }
            let deadline = Some(Instant::now() + chunk);
            let out = guarded("references", || {
                stage::borrow_refs(&s.cfg, dir, deadline, false, clock.as_ref()).map_err(cat_err)
            })?;
            match out {
                BorrowOutcome::Complete(t) => break t,
                BorrowOutcome::Incomplete(p) => {
                    progress(ctx, &pack, &p.stage, p.done as u64, p.total as u64);
                }
            }
        };
    }
    if ctx.canceled() {
        return Ok(Some(format!(
            "canceled; adding {pack} {} again resumes where it stopped",
            plan.req.version
        )));
    }
    progress(ctx, &pack, "listing", 0, 0);
    let fmt: ListingFormat = listing_format(fmt)?;
    let files = guarded("listing", || {
        stage::read_listing(&plan.req.listing, fmt).map_err(cat_err)
    })?;
    let req = PackAddListedRequest {
        pack: plan.req.pack.clone(),
        version: plan.req.version.clone(),
        title: plan.req.title.clone(),
        publisher: None,
        license: plan.req.license.clone(),
        rules: plan.req.rules.clone(),
        sha256: plan.req.sha256,
        ignore: plan.req.ignore.clone(),
        listing: plan.req.listing.clone(),
        files,
        refs,
        allow_missing_refs: plan.req.allow_missing_refs,
    };
    let mut minter = guarded("pack add", || ingest::minter_from_env().map_err(cat_err))?;
    let added = guarded("pack add", || {
        ingest::pack_add_listed_with(&s.cfg, &req, clock.as_ref(), &mut minter).map_err(cat_err)
    })?;
    for w in &added.warnings {
        tracing::warn!("pack add {pack} (listing): {w}");
    }
    let mut msg = format!(
        "added {pack} {} from a listing: {} files, {} assets; no folder is recorded (use Update pack with a newer release folder)",
        added.release, added.files, added.assets
    );
    if let Some(w) = added.warnings.first() {
        msg.push_str(&format!(
            " ({} warning{}: {})",
            added.warnings.len(),
            if added.warnings.len() == 1 { "" } else { "s" },
            clip(w, 160)
        ));
    }
    refresh_reader(core);
    Ok(Some(msg))
}

// ------------------------------------------------------------------------------- CLI and MCP

const CLI_NAME: &str = if cfg!(windows) {
    "assetarium-cli.exe"
} else {
    "assetarium-cli"
};

/// A path for a shell command line: double-quoted (Windows paths cannot contain `"`; elsewhere
/// `"`, `\`, `$` and `` ` `` are escaped).
fn quoted(p: &str) -> String {
    if cfg!(windows) {
        format!("\"{p}\"")
    } else {
        let mut s = String::from("\"");
        for c in p.chars() {
            if matches!(c, '"' | '\\' | '$' | '`') {
                s.push('\\');
            }
            s.push(c);
        }
        s.push('"');
        s
    }
}

/// `cli_info`: `assetarium-cli` beside the running executable (installed: next to
/// `Assetarium.exe`; dev: `target\debug`), else in the other Cargo profile folder of the same
/// target folder; plus the MCP registration commands.
pub fn cli_info(core: &AppCore) -> Result<CliInfo, AppError> {
    let exe = match &core.inner.hooks.exe_path {
        Some(p) => Some(p.clone()),
        None => std::env::current_exe().ok(),
    };
    let mut searched: Vec<PathBuf> = Vec::new();
    if let Some(dir) = exe.as_deref().and_then(Path::parent) {
        searched.push(dir.join(CLI_NAME));
        let profile = dir.file_name().map(|n| n.to_string_lossy().to_lowercase());
        if let (Some(profile), Some(target)) = (profile, dir.parent()) {
            for other in ["debug", "release"] {
                if profile != other && matches!(profile.as_str(), "debug" | "release") {
                    searched.push(target.join(other).join(CLI_NAME));
                }
            }
        }
    }
    let found = searched.iter().find(|p| p.is_file()).cloned();
    let path = found.as_deref().map(|p| display_path(&canonical_or(p)));
    let mcp_command = path
        .as_deref()
        .map(|p| format!("claude mcp add assetarium -- {} mcp", quoted(p)));
    let mut mcp_import_commands = Vec::new();
    if let Some(p) = path.as_deref() {
        if let Ok(projects) = super::list_projects(core) {
            for pr in projects.into_iter().filter(|p| p.exists) {
                mcp_import_commands.push(CliProjectCommand {
                    command: format!(
                        "claude mcp add assetarium -- {} mcp --allow-import {}",
                        quoted(p),
                        quoted(&pr.path)
                    ),
                    project: pr.path,
                });
            }
        }
    }
    Ok(CliInfo {
        found: found.is_some(),
        path,
        searched: searched.iter().map(|p| display_path(p)).collect(),
        build_command: "cargo build -p assetarium-cli".to_owned(),
        mcp_command,
        mcp_import_commands,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listing_errors_keep_their_line_number() {
        let p = split_line(
            r"error: C:\x\path-index.ndjson:17: sha256 is not 64 lowercase hex characters",
        );
        assert_eq!(p.line, Some(17));
        assert_eq!(p.message, "sha256 is not 64 lowercase hex characters");
        let p = split_line("listing C:\\x does not exist");
        assert_eq!(p.line, None);
    }

    #[test]
    fn quoting_for_the_shell() {
        if cfg!(windows) {
            assert_eq!(quoted(r"C:\A B\x.exe"), "\"C:\\A B\\x.exe\"");
        } else {
            assert_eq!(quoted("/a b/x"), "\"/a b/x\"");
            assert_eq!(quoted("/a\"$b"), "\"/a\\\"\\$b\"");
        }
    }
}
