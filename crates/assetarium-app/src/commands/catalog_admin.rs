//! Catalog management from the GUI (WP-68): a new catalog, a preflight look at a pack folder,
//! `pack add` as a cancellable, resumable job (then analyze, thumbnails and rule classification of
//! the new pack), the pack list with root status, and `pack locate`.
//!
//! Invariants kept here: pack folders are only read (I5). Every path from the UI is canonicalised
//! here and checked with the core's own refusals (`ingest::check_add_folder`,
//! `ingest::check_new_catalog`) before use; the add job hashes and commits through
//! `ingest::pack_add_resumable`, exactly what `pack add --from DIR --budget-secs` runs, in chunks
//! so a cancel lands between chunks and a later add of the same pack and version resumes.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use asset_catalog::analysis::Progress;
use asset_catalog::ingest::{self, AddResume, PackAddOutcome, PackAddRequest};
use asset_core::paths::{display_path, Roots};
use asset_core::rules::RulePacks;
use asset_core::types::{PackId, ReleaseVersion};

use super::{cat_err, guarded, launch_job, need_open, JOB_CHUNK};
use crate::dto::*;
use crate::jobs::{JobCtx, JobRunner, PACK_JOB};
use crate::{AppCore, AppError};

/// Wall-time cap of the preflight walk.
pub const PREFLIGHT_TIME_CAP: Duration = Duration::from_millis(1500);
/// Entry cap of the preflight walk.
pub const PREFLIGHT_MAX_ENTRIES: u64 = 500_000;
/// Listed top folders and nested repositories.
const MAX_LISTED: usize = 64;
/// The Kenney all-in-one bundle's top folders whose sub-pack names the `kenney` rule pack matches
/// (QA-5: add each as its own pack).
const KENNEY_TOP: [&str; 4] = ["3d assets", "2d assets", "ui assets", "audio"];

pub(super) fn invalid(msg: impl Into<String>) -> AppError {
    AppError::new("invalid", msg)
}

pub(super) fn clip(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

/// An absolute, existing folder from the UI, canonicalised.
pub(super) fn existing_dir(dir: &str, what: &str) -> Result<PathBuf, AppError> {
    let dir = dir.trim();
    if dir.is_empty() {
        return Err(invalid(format!("choose the {what}")));
    }
    let p = PathBuf::from(dir);
    if !p.is_absolute() {
        return Err(invalid(format!(
            "the {what} must be an absolute path: {}",
            clip(dir, 200)
        )));
    }
    if !p.is_dir() {
        return Err(AppError::new(
            "not_found",
            format!("{} is not a folder", clip(dir, 200)),
        ));
    }
    p.canonicalize()
        .map_err(|e| AppError::new("io", format!("{}: {e}", clip(dir, 200))))
}

pub(super) fn canonical_or(p: &Path) -> PathBuf {
    p.canonicalize().unwrap_or_else(|_| p.to_path_buf())
}

/// Embedded rule-pack names, sorted (`default`, `kaykit`, `kenney`, `limezu`).
pub fn rule_pack_names() -> Vec<String> {
    let rp = RulePacks::embedded();
    let mut v: Vec<String> = ["default", "kaykit", "kenney", "limezu"]
        .into_iter()
        .filter(|n| *n == "default" || rp.get(n).is_some())
        .map(str::to_owned)
        .collect();
    v.sort();
    v
}

// ------------------------------------------------------------------------------- suggestions

/// The publisher a folder name points at: (rule pack, display name).
pub(super) fn publisher_of(name: &str) -> Option<(&'static str, &'static str)> {
    let n = name.to_ascii_lowercase().replace([' ', '_', '-'], "");
    if n.contains("kaykit") {
        Some(("kaykit", "KayKit"))
    } else if n.contains("kenney") {
        Some(("kenney", "Kenney"))
    } else if n.contains("limezu") || n.contains("modernexteriors") || n.contains("moderninteriors")
    {
        Some(("limezu", "LimeZu"))
    } else {
        None
    }
}

fn tokens(name: &str) -> impl Iterator<Item = &str> {
    name.split(|c: char| c.is_whitespace() || matches!(c, '-' | '_' | '(' | ')' | '[' | ']'))
        .filter(|t| !t.is_empty())
}

/// `v6.1` / `6.1` / `3.5.0` / `41.4` -> the version; plain integers only as a fallback.
fn version_token(t: &str) -> Option<(String, bool)> {
    let (v, prefixed) = match t.strip_prefix(['v', 'V']) {
        Some(r) => (r, true),
        None => (t, false),
    };
    let ok = !v.is_empty()
        && v.split('.')
            .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()));
    ok.then(|| (v.to_owned(), prefixed || v.contains('.')))
}

/// A version in `name`: the last strong token (dotted or `v`-prefixed), else none.
pub(super) fn version_in(name: &str) -> Option<String> {
    tokens(name)
        .filter_map(version_token)
        .filter(|(_, strong)| *strong)
        .map(|(v, _)| v)
        .last()
        .filter(|v| v.parse::<ReleaseVersion>().is_ok())
}

/// Lower-case `[a-z0-9-]` slug without version tokens and filler words.
fn slugify(name: &str) -> String {
    let mut words: Vec<String> = Vec::new();
    for t in tokens(name) {
        if version_token(t).is_some_and(|(_, strong)| strong) {
            continue;
        }
        let w: String = t
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() {
                    c.to_ascii_lowercase()
                } else {
                    '-'
                }
            })
            .collect();
        for part in w.split('-').filter(|p| !p.is_empty()) {
            if matches!(part, "the" | "win" | "of" | "and") {
                continue;
            }
            words.push(part.to_owned());
        }
    }
    let mut s = words.join("-");
    if s.len() > 48 {
        s.truncate(48);
        while s.ends_with('-') {
            s.pop();
        }
    }
    s
}

pub(super) struct Suggestion {
    pub(super) pack: String,
    pub(super) title: String,
    pub(super) version: Option<String>,
    pub(super) rules: String,
}

/// Suggestions from the folder name and up to three parents (nearest first).
pub(super) fn suggest(folder: &Path, taken: &[String]) -> Suggestion {
    let names: Vec<String> = folder
        .ancestors()
        .take(4)
        .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .collect();
    let name = names.first().cloned().unwrap_or_default();
    let publisher = names.iter().find_map(|n| publisher_of(n));
    let version = names.iter().find_map(|n| version_in(n));
    let mut slug = slugify(&name);
    let mut title = name.trim().to_owned();
    if let Some((rules, display)) = publisher {
        let key = rules.to_owned();
        if !slug.replace('-', "").contains(&key) {
            slug = format!("{key}-{slug}");
            if !title.to_ascii_lowercase().contains(&key) {
                title = format!("{display} {title}");
            }
        }
    }
    if slug.len() > 48 {
        slug.truncate(48);
    }
    while slug.ends_with('-') {
        slug.pop();
    }
    if slug.parse::<PackId>().is_err() {
        slug = "pack".to_owned();
    }
    let mut pack = slug.clone();
    let mut n = 2;
    while taken.contains(&pack) {
        let suffix = format!("-{n}");
        let mut base = slug.clone();
        base.truncate(48 - suffix.len());
        pack = format!("{}{suffix}", base.trim_end_matches('-'));
        n += 1;
    }
    Suggestion {
        pack,
        title,
        version,
        rules: publisher.map_or("default", |p| p.0).to_owned(),
    }
}

// ------------------------------------------------------------------------------- preflight

pub(super) struct Walk {
    pub(super) files: u64,
    pub(super) bytes: u64,
    pub(super) complete: bool,
    pub(super) top: Vec<String>,
    pub(super) nested: Vec<String>,
}

/// Bounded, read-only walk: no links followed, `.git` folders not entered, folders holding their
/// own `.git` recorded and not entered (as the scanner does).
pub(super) fn walk(root: &Path, cap: Duration) -> Walk {
    let start = Instant::now();
    let mut w = Walk {
        files: 0,
        bytes: 0,
        complete: true,
        top: Vec::new(),
        nested: Vec::new(),
    };
    let mut stack: Vec<(PathBuf, String)> = vec![(root.to_path_buf(), String::new())];
    let mut entries = 0u64;
    while let Some((dir, rel)) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for e in rd.flatten() {
            entries += 1;
            if entries.is_multiple_of(256)
                && (start.elapsed() >= cap || entries >= PREFLIGHT_MAX_ENTRIES)
            {
                w.complete = false;
                return w;
            }
            let Ok(ft) = e.file_type() else { continue };
            let name = e.file_name().to_string_lossy().into_owned();
            if ft.is_symlink() {
                continue;
            }
            if ft.is_dir() {
                if name == ".git" {
                    continue;
                }
                let child_rel = if rel.is_empty() {
                    name.clone()
                } else {
                    format!("{rel}/{name}")
                };
                if rel.is_empty() && w.top.len() < MAX_LISTED * 4 {
                    w.top.push(name.clone());
                }
                if std::fs::symlink_metadata(e.path().join(".git")).is_ok() {
                    if w.nested.len() < MAX_LISTED {
                        w.nested.push(child_rel);
                    }
                    continue;
                }
                stack.push((e.path(), child_rel));
            } else if ft.is_file() {
                w.files += 1;
                w.bytes += e.metadata().map(|m| m.len()).unwrap_or(0);
            }
        }
        if start.elapsed() >= cap {
            w.complete = stack.is_empty();
            if !w.complete {
                return w;
            }
        }
    }
    w
}

pub(super) fn note(code: &str, blocking: bool, message: impl Into<String>) -> PreflightNote {
    PreflightNote {
        code: code.to_owned(),
        blocking,
        message: message.into(),
        ignore: None,
        folders: Vec::new(),
    }
}

/// Where `folder` stands against the catalog and the recorded pack roots. Blocking: inside the
/// catalog, holding the catalog, already a pack's root, inside a pack's root. Warning: holding
/// another pack's root.
fn location_notes(core: &AppCore, folder: &Path) -> Vec<PreflightNote> {
    location_notes_for(core, folder, None)
}

/// [`location_notes`] for a new release of `updating` (WP-69): its own current folder is a
/// warning (`same_root`: files replaced in place), not a refusal.
pub(super) fn location_notes_for(
    core: &AppCore,
    folder: &Path,
    updating: Option<&str>,
) -> Vec<PreflightNote> {
    let mut notes = Vec::new();
    let Some(s) = core.inner.session() else {
        return notes;
    };
    let catalog = canonical_or(s.reader.catalog_dir());
    if folder.starts_with(&catalog) {
        notes.push(note(
            "inside_catalog",
            true,
            "This folder is inside the catalog. Pack folders live outside the catalog.",
        ));
    } else if catalog.starts_with(folder) {
        notes.push(note(
            "contains_catalog",
            true,
            "The catalog is inside this folder. A catalog never lives in an asset folder.",
        ));
    }
    let roots = Roots::load(&s.cfg.roots).unwrap_or_else(|_| Roots::from_map([]));
    let mut contains = Vec::new();
    for p in roots.packs() {
        let Some(r) = roots.configured(p) else {
            continue;
        };
        let r = canonical_or(r);
        if r == folder && updating == Some(p.as_str()) {
            notes.push(note(
                "same_root",
                false,
                format!("This is the folder pack {p} already uses. Staging compares the files in it now with the committed release; that is right when the new release replaced the files in place."),
            ));
        } else if r == folder {
            notes.push(note(
                "already_registered",
                true,
                format!("This folder is already the folder of pack {p}. For a new release of it use Update pack."),
            ));
        } else if folder.starts_with(&r) {
            notes.push(note(
                "inside_pack_root",
                true,
                format!("This folder is inside the folder of pack {p}; its files are already in the catalog."),
            ));
        } else if r.starts_with(folder) {
            contains.push(p.to_string());
        }
    }
    if !contains.is_empty() {
        let mut n = note(
            "contains_pack_root",
            false,
            format!(
                "This folder holds the folder of {} {}; those files would be cataloged twice.",
                if contains.len() == 1 { "pack" } else { "packs" },
                contains.join(", ")
            ),
        );
        n.folders = contains;
        notes.push(n);
    }
    notes
}

/// `preflight_pack`: a bounded, read-only look at `dir` before adding it as a pack.
pub fn preflight_pack(core: &AppCore, dir: &str) -> Result<PackPreflight, AppError> {
    let s = need_open(core)?;
    let folder = existing_dir(dir, "pack folder")?;
    let mut notes = location_notes(core, &folder);
    if !notes.iter().any(|n| n.blocking) {
        if let Err(e) = guarded("preflight", || {
            ingest::check_add_folder(&s.cfg, &folder).map_err(cat_err)
        }) {
            notes.push(note("refused", true, e.message));
        }
    }
    let cap = core.inner.hooks.preflight_cap.unwrap_or(PREFLIGHT_TIME_CAP);
    let started = Instant::now();
    let w = walk(&folder, cap);
    let elapsed_ms = started.elapsed().as_millis() as u64;
    let name = folder
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| display_path(&folder));

    // Kenney all-in-one bundle root: suggest each top folder as its own pack (QA-5, §19.18).
    let mut kenney: Vec<String> = w
        .top
        .iter()
        .filter(|t| KENNEY_TOP.contains(&t.to_ascii_lowercase().as_str()))
        .cloned()
        .collect();
    kenney.sort();
    if kenney.len() >= 2 && publisher_of(&name).is_some_and(|p| p.0 == "kenney") {
        let mut n = note(
            "kenney_bundle_root",
            false,
            format!(
                "This looks like the Kenney all-in-one bundle. The kenney rule pack matches sub-pack names, so add each top folder ({}) as its own pack instead.",
                kenney.join(", ")
            ),
        );
        n.folders = kenney;
        notes.push(n);
    }
    for r in &w.nested {
        let mut n = note(
            "nested_repo",
            false,
            format!("{r}/ holds its own git repository. The scanner skips it either way (the add lists it as a warning); ignoring it records that in pack.yaml."),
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
                "Counted for {:.1} s and stopped: the folder holds at least {} files. Adding it takes a while; it runs in the background.",
                cap.as_secs_f64(),
                w.files
            ),
        ));
    } else if w.files == 0 {
        notes.push(note("empty", true, "This folder holds no files to add."));
    }

    let taken: Vec<String> = s
        .reader
        .packs()
        .map(|v| v.into_iter().map(|p| p.pack).collect())
        .unwrap_or_default();
    let sug = suggest(&folder, &taken);
    let mut top = w.top;
    top.sort();
    top.truncate(MAX_LISTED);
    let mut nested = w.nested;
    nested.sort();
    let blocked = notes.iter().any(|n| n.blocking);
    Ok(PackPreflight {
        folder: display_path(&folder),
        name,
        suggested_pack: sug.pack,
        suggested_title: sug.title,
        suggested_version: sug.version,
        suggested_rules: sug.rules,
        rule_packs: rule_pack_names(),
        files: w.files,
        bytes: w.bytes,
        complete: w.complete,
        elapsed_ms,
        top_folders: top,
        nested_repos: nested,
        notes,
        blocked,
        // Licence files in the folder and the id they suggest (contract v5 §19.24.3); never set.
        license: Some(asset_catalog::license::detect(&folder)),
    })
}

// ------------------------------------------------------------------------------- add

/// The validated request the job runs.
struct AddPlan {
    req: PackAddRequest,
    chain: bool,
    /// `AddPackRequest.licenseFile` (contract v5 §19.24.3): recorded with the licence once the
    /// release is committed (`ingest::set_license` checks it is a file of that release).
    license_file: Option<String>,
    /// `AddPackRequest.own` (§19.27.2).
    own: bool,
    /// Record the licence found in the pack's licence file (§19.27.3).
    detect_license: bool,
}

fn plan(core: &AppCore, r: &AddPackRequest) -> Result<AddPlan, AppError> {
    let s = need_open(core)?;
    let pack: PackId = r.pack.trim().parse().map_err(|_| {
        invalid(format!(
            "pack ID {:?}: use 2-48 characters a-z, 0-9 and -, starting with a letter or digit",
            clip(r.pack.trim(), 64)
        ))
    })?;
    // An empty version is valid (contract v5 §19.27.4): the release gets a key `0+YYYYMMDD`.
    let version: ReleaseVersion = if r.version.trim().is_empty() {
        let clock = ingest::clock_from_env();
        guarded("pack add", || {
            asset_catalog::packs::release_for(&s.cfg, &pack, None, clock.as_ref()).map_err(cat_err)
        })?
        .0
    } else {
        let v: ReleaseVersion = r.version.trim().parse().map_err(|_| {
            invalid(format!(
                "version {:?}: use up to 32 characters a-z, 0-9 and . + _ -, starting with a letter or digit",
                clip(r.version.trim(), 64)
            ))
        })?;
        if v.is_unversioned() {
            return Err(invalid(
                "that version form is reserved for packs without a version; leave the version empty instead",
            ));
        }
        v
    };
    if asset_core::index::build::pack_removed(s.reader.catalog_dir(), pack.as_str()) {
        return Err(AppError::new(
            "denied",
            asset_catalog::packs::removed_message(pack.as_str(), None),
        ));
    }
    let rules = r
        .rules
        .as_deref()
        .map(str::trim)
        .filter(|x| !x.is_empty())
        .map(str::to_owned);
    if let Some(x) = &rules {
        if !rule_pack_names().contains(x) {
            return Err(invalid(format!(
                "unknown rule pack {:?} (built in: {})",
                clip(x, 32),
                rule_pack_names().join(", ")
            )));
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
    let license_file = opt(&r.license_file, 1024);
    if let Some(f) = &license_file {
        if license.is_none() {
            return Err(invalid(
                "a licence file is recorded with a licence id: fill in the licence too",
            ));
        }
        if asset_core::RelPath::parse(f).is_err() {
            return Err(invalid(format!(
                "licence file {:?}: use a path inside the pack folder with / between folders",
                clip(f, 64)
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
    let folder = existing_dir(&r.dir, "pack folder")?;
    if let Some(n) = location_notes(core, &folder)
        .into_iter()
        .find(|n| n.blocking)
    {
        return Err(AppError::new("denied", n.message));
    }
    let folder = guarded("pack add", || {
        ingest::check_add_folder(&s.cfg, &folder).map_err(cat_err)
    })?;
    Ok(AddPlan {
        req: PackAddRequest {
            pack,
            from: folder,
            version,
            title: opt(&r.title, 200),
            publisher: None,
            license,
            rules,
            sha256: r.sha256,
            ignore,
        },
        chain: r.chain,
        license_file,
        own: r.own,
        detect_license: r.detect_license.unwrap_or(true),
    })
}

/// `add_pack`: validate, then run `pack add` as the `pack` job (progress events; cancel between
/// chunks; a later add of the same pack and version resumes the hashing).
pub fn add_pack(core: &AppCore, r: &AddPackRequest) -> Result<JobStatus, AppError> {
    catalog_job_idle(core)?;
    let plan = plan(core, r)?;
    let w = core.inner.me.clone();
    let chunk = core.inner.hooks.pack_chunk.unwrap_or(JOB_CHUNK);
    let plan = std::sync::Arc::new(plan);
    let runner: JobRunner = std::sync::Arc::new(move |_job: &str, ctx: &JobCtx| {
        let core = w
            .upgrade()
            .ok_or_else(|| AppError::new("unavailable", "shutting down"))?;
        run_add(&core, &plan, chunk, ctx)
    });
    launch_job(core, PACK_JOB, runner)
}

/// One catalog-changing job at a time: adding a pack (`pack`) or updating one (`update`, WP-69).
pub(super) fn catalog_job_idle(core: &AppCore) -> Result<(), AppError> {
    if core.inner.jobs.get(PACK_JOB)?.state == "running" {
        return Err(AppError::new(
            "unavailable",
            "a pack is being added; wait for it or cancel it first",
        ));
    }
    if core.inner.jobs.get(crate::jobs::UPDATE_JOB)?.state == "running" {
        return Err(AppError::new(
            "unavailable",
            "a pack update is running; wait for it or cancel it first",
        ));
    }
    Ok(())
}

pub(super) fn progress(ctx: &JobCtx, pack: &str, stage: &str, done: u64, total: u64) {
    ctx.progress(&Progress {
        job: PACK_JOB.to_owned(),
        stage: stage.to_owned(),
        pack: Some(pack.to_owned()),
        done,
        total,
    });
}

/// Sync the reader (twice when `roots.toml` changed, so availability follows) and tell the UI.
pub(super) fn refresh_reader(core: &AppCore) {
    let Some(s) = core.inner.session() else {
        return;
    };
    // The card lookups release the index's read lock while it syncs (§19.26.9).
    match s.with_lookups_released(|| s.reader.refresh_now()) {
        Ok(rep) if rep.roots_reloaded => {
            let _ = s.with_lookups_released(|| s.reader.refresh_now());
        }
        Ok(_) => {}
        Err(e) => tracing::warn!("refresh after pack change failed: {e}"),
    }
    core.inner.check_generation(&s);
}

fn run_add(
    core: &AppCore,
    plan: &AddPlan,
    chunk: Duration,
    ctx: &JobCtx,
) -> Result<Option<String>, AppError> {
    let s = need_open(core)?;
    let pack = plan.req.pack.to_string();
    let clock = ingest::clock_from_env();
    let mut minter = guarded("pack add", || ingest::minter_from_env().map_err(cat_err))?;
    progress(ctx, &pack, "walk", 0, 0);
    let added = loop {
        if ctx.canceled() {
            return Ok(Some(format!(
                "canceled; adding {pack} {} again resumes where it stopped",
                plan.req.version
            )));
        }
        let resume = AddResume {
            budget: Some(chunk),
            rescan: false,
        };
        let out = guarded("pack add", || {
            ingest::pack_add_resumable(&s.cfg, &plan.req, resume, clock.as_ref(), &mut minter)
                .map_err(cat_err)
        })?;
        match out {
            PackAddOutcome::Added(r) => break *r,
            PackAddOutcome::Incomplete(p) => {
                progress(ctx, &pack, &p.stage, p.done as u64, p.total as u64);
            }
        }
    };
    for w in &added.warnings {
        tracing::warn!("pack add {pack}: {w}");
    }
    let mut msg = format!(
        "added {pack} {}: {} files, {} assets",
        added.release, added.files, added.assets
    );
    if !added.warnings.is_empty() {
        msg.push_str(&format!(
            " ({} warning{}: {})",
            added.warnings.len(),
            if added.warnings.len() == 1 { "" } else { "s" },
            clip(&added.warnings[0], 160)
        ));
    }
    // The licence file goes into pack.yaml with the licence (contract v5 §19.24.3).
    if let (Some(file), Some(id)) = (&plan.license_file, &plan.req.license) {
        let set = guarded("licence", || {
            ingest::set_license(
                &s.cfg,
                &asset_catalog::dto::SetLicenseRequest {
                    pack: pack.clone(),
                    license: Some(asset_catalog::dto::LicenseSpec {
                        id: id.clone(),
                        file: Some(file.clone()),
                        commit_to_repo: None,
                    }),
                },
            )
            .map_err(cat_err)
        });
        if let Err(e) = set {
            msg.push_str(&format!(
                "; licence file not recorded: {}",
                clip(&e.message, 160)
            ));
        }
    }
    if plan.own {
        let req = asset_catalog::packs::EditPackRequest {
            pack: pack.clone(),
            own: Some(true),
            ..Default::default()
        };
        if let Err(e) = asset_catalog::packs::edit_pack(&s.cfg, &req) {
            msg.push_str(&format!(
                "; not marked as your own: {}",
                clip(&e.to_string(), 160)
            ));
        }
    } else if plan.req.license.is_none() && plan.detect_license {
        msg.push_str(&license_note(&s.cfg, &pack));
    }
    // The pack appears in the gallery now (one refresh), before the slower steps.
    refresh_reader(core);
    if !plan.chain {
        return Ok(Some(msg));
    }
    Ok(Some(run_chain(core, &s, &pack, ctx, msg)))
}

/// After a pack was added or updated: analyze, render thumbnails and classify (rules) that pack.
/// Analysis and thumbnails each plan once and step in chunks ([`super::job_chunk`]) with a cancel
/// check between them (contract v5 §19.24.1). All three skip finished work (analysis and
/// thumbnails are keyed by content), so after an update only new and changed assets cost time.
/// Returns the job message, `msg` extended with each step's outcome.
pub(super) fn run_chain(
    core: &AppCore,
    s: &super::Session,
    pack: &str,
    ctx: &JobCtx,
    mut msg: String,
) -> String {
    let chunk = super::job_chunk(core);
    let packs = vec![pack.to_owned()];
    let canceled = || ctx.canceled();
    if canceled() {
        return format!("{msg}; analysis canceled");
    }
    // Analyze (one plan, chunked steps, cancellable; the index syncs once at its end).
    let analyzed = super::analysis_job(s, packs.clone(), chunk, &canceled, &|p: &Progress| {
        progress(ctx, pack, "analyze", p.done, p.total)
    });
    match analyzed {
        Ok(r) if !r.complete => return format!("{msg}; analysis canceled"),
        Ok(r) => msg.push_str(&format!(
            "; {} analyzed",
            r.packs.iter().map(|p| p.analyzed).sum::<u64>()
        )),
        Err(e) => {
            msg.push_str(&format!("; analysis failed: {}", clip(&e.message, 160)));
        }
    }
    // No refresh here: the job's end refreshes once (WP-65: few generation moves while a job runs).

    // Thumbnails (one plan, chunked steps, cancellable).
    if canceled() {
        return format!("{msg}; thumbnails canceled");
    }
    let thumbs = super::thumbs_job(core, s, packs.clone(), chunk, &canceled, &|p: &Progress| {
        progress(ctx, pack, "thumbs", p.done, p.total)
    });
    match thumbs {
        Ok(r) if !r.complete => return format!("{msg}; thumbnails canceled"),
        Ok(r) => msg.push_str(&format!("; {} thumbnails", r.rendered + r.cached)),
        Err(e) => msg.push_str(&format!("; thumbnails failed: {}", clip(&e.message, 160))),
    }

    // Rule classification (one call; holds the catalog lock briefly).
    if ctx.canceled() {
        return format!("{msg}; classification canceled");
    }
    progress(ctx, pack, "classify", 0, 0);
    let classified = guarded("classification", || {
        asset_catalog::classify::rules_run::run_rules(
            &s.cfg,
            &asset_catalog::classify::rules_run::RulesRunRequest {
                packs: packs.clone(),
                rules_dir: None,
                dry_run: false,
            },
        )
        .map_err(cat_err)
    });
    match classified {
        Ok(r) => {
            let n: u64 = r.packs.iter().map(|p| p.final_labels + p.classified).sum();
            msg.push_str(&format!("; {n} classified"));
        }
        Err(e) => msg.push_str(&format!(
            "; classification failed: {}",
            clip(&e.message, 160)
        )),
    }
    msg
}

// ------------------------------------------------------------------------------- packs, locate

/// `list_packs`: every pack with its release, asset count and the root on this machine.
pub fn list_packs(core: &AppCore) -> Result<Vec<PackInfo>, AppError> {
    let s = need_open(core)?;
    let packs = s.reader.packs().map_err(cat_err)?;
    let roots = Roots::load(&s.cfg.roots).map_err(|e| AppError::new("error", e.to_string()))?;
    Ok(packs
        .into_iter()
        .map(|p| {
            let id: Option<PackId> = p.pack.parse().ok();
            let configured = id.as_ref().and_then(|id| roots.configured(id));
            let root_status = match configured {
                None => "unset",
                Some(r) if r.is_dir() => "available",
                Some(_) => "missing",
            };
            PackInfo {
                root: configured.map(display_path),
                root_status: root_status.to_owned(),
                staged: id
                    .as_ref()
                    .and_then(|id| super::pack_update::staged_version(&s.cfg, id)),
                pack: p.pack,
                title: p.title,
                release: p.release,
                assets: p.assets as u64,
                license: p.license,
                own: p.own,
                license_detected: p.license_detected,
            }
        })
        .collect())
}

/// `locate_pack`: `pack locate <pack> DIR` (sample check by size and hash, then `roots.toml`).
pub fn locate_pack(
    core: &AppCore,
    pack: &str,
    dir: &str,
) -> Result<asset_catalog::dto::PackLocateResult, AppError> {
    let s = need_open(core)?;
    let id: PackId = pack
        .trim()
        .parse()
        .map_err(|_| invalid(format!("unknown pack {:?}", clip(pack, 64))))?;
    let folder = existing_dir(dir, "pack folder")?;
    let r = guarded("pack locate", || {
        ingest::pack_locate(&s.cfg, &id, &folder).map_err(cat_err)
    })?;
    refresh_reader(core);
    Ok(r)
}

// ------------------------------------------------------------------------------- new catalog

/// `git` on PATH (`PATH` read through the core's environment seam).
pub fn detect_git(core: &AppCore) -> GitInfo {
    let path = (core.inner.env)("PATH").unwrap_or_default();
    let names: &[&str] = if cfg!(windows) {
        &["git.exe"]
    } else {
        &["git"]
    };
    for dir in std::env::split_paths(&path) {
        if !dir.is_absolute() {
            continue; // never the working directory
        }
        for n in names {
            let p = dir.join(n);
            if p.is_file() {
                return GitInfo {
                    found: true,
                    path: Some(display_path(&p)),
                };
            }
        }
    }
    GitInfo {
        found: false,
        path: None,
    }
}

fn git_init(git: &Path, dir: &Path) -> Result<(), String> {
    let mut cmd = std::process::Command::new(git);
    cmd.arg("init")
        .arg("--quiet")
        .arg(dir)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let out = cmd.output().map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        Err(clip(String::from_utf8_lossy(&out.stderr).trim(), 300))
    }
}

/// `init_catalog`: make `dir` (an empty or new folder; its parent must exist) a catalog the way
/// the first `pack add` does, optionally `git init` it (no commit), then open it.
pub fn init_catalog(core: &AppCore, dir: &str, git: bool) -> Result<InitCatalogResult, AppError> {
    let raw = dir.trim();
    if raw.is_empty() {
        return Err(invalid("choose a folder for the new catalog"));
    }
    let path = PathBuf::from(raw);
    if !path.is_absolute() {
        return Err(invalid(format!(
            "the catalog folder must be an absolute path: {}",
            clip(raw, 200)
        )));
    }
    let mut created = Vec::new();
    let target = if path.exists() {
        if !path.is_dir() {
            return Err(invalid(format!("{} is not a folder", clip(raw, 200))));
        }
        let canon = path
            .canonicalize()
            .map_err(|e| AppError::new("io", format!("{}: {e}", clip(raw, 200))))?;
        if canon.join("packs").is_dir() {
            return Err(invalid(format!(
                "{} is already a catalog: open it instead",
                display_path(&canon)
            )));
        }
        let empty = std::fs::read_dir(&canon)
            .map_err(|e| AppError::new("io", format!("{}: {e}", clip(raw, 200))))?
            .next()
            .is_none();
        if !empty {
            return Err(invalid(format!(
                "{} is not empty: choose an empty folder or a new one",
                display_path(&canon)
            )));
        }
        canon
    } else {
        let (Some(parent), Some(leaf)) = (path.parent(), path.file_name()) else {
            return Err(invalid("choose a folder for the new catalog"));
        };
        if !parent.is_dir() {
            return Err(AppError::new(
                "not_found",
                format!("{} does not exist", parent.display()),
            ));
        }
        let parent = parent
            .canonicalize()
            .map_err(|e| AppError::new("io", format!("{}: {e}", parent.display())))?;
        parent.join(leaf)
    };
    let cfg = core.inner.config()?;
    guarded("new catalog", || {
        ingest::check_new_catalog(&cfg, &target).map_err(cat_err)
    })?;
    if !target.exists() {
        std::fs::create_dir(&target)
            .map_err(|e| AppError::new("io", format!("{}: {e}", target.display())))?;
    }
    created.extend(guarded("new catalog", || {
        ingest::init_catalog_layout(&target).map_err(cat_err)
    })?);
    let mut warnings = Vec::new();
    let mut git_done = false;
    if git {
        match detect_git(core).path {
            Some(g) => match git_init(Path::new(&g), &target) {
                Ok(()) => {
                    git_done = true;
                    created.push(".git/".to_owned());
                }
                Err(e) => warnings.push(format!("git init failed: {e}")),
            },
            None => warnings.push(
                "git was not found on PATH; the catalog is not a git repository yet".to_owned(),
            ),
        }
    }
    let state = super::set_catalog(core, &display_path(&target))?;
    Ok(InitCatalogResult {
        created,
        git: git_done,
        warnings,
        state,
    })
}

/// Record a clear licence after a pack was added or updated (contract v5 §19.27.3) and say what
/// happened, for the job message: `""` when nothing worth saying happened.
pub(super) fn license_note(cfg: &asset_catalog::config::Config, pack: &str) -> String {
    let Ok(id) = pack.parse::<PackId>() else {
        return String::new();
    };
    let clock = ingest::clock_from_env();
    let o = asset_catalog::license::record_detected(cfg, &id, true, clock.as_ref());
    match o.status.as_str() {
        "recorded" => format!(
            "; licence {} recorded from {}",
            o.license.as_deref().unwrap_or("?"),
            o.file.as_deref().unwrap_or("its licence file")
        ),
        "ambiguous" => "; licence files disagree, none recorded (Packs → Licence…)".to_owned(),
        "unidentified" => format!(
            "; licence file {} not identified (Packs → Licence…)",
            o.file.as_deref().unwrap_or("?")
        ),
        _ => String::new(),
    }
}

// ------------------------------------------------------------------------------- manage (WP-78)

/// `remove_pack {req}` (contract v5 §19.27.1): hide the pack from viewing and indexing and forget
/// its folder; nothing is deleted. `dryRun` reports only. Write command for the bridge.
pub fn remove_pack(
    core: &AppCore,
    req: &asset_catalog::packs::RemovePackRequest,
) -> Result<asset_catalog::packs::RemovePackReport, AppError> {
    let s = need_open(core)?;
    if !req.dry_run {
        catalog_job_idle(core)?;
        let busy = crate::jobs::JOB_NAMES
            .into_iter()
            .find(|j| core.inner.jobs.get(j).is_ok_and(|st| st.state == "running"));
        if let Some(j) = busy {
            return Err(AppError::new(
                "unavailable",
                format!("the {j} job is running; wait for it or cancel it first"),
            ));
        }
    }
    let clock = ingest::clock_from_env();
    let r = guarded("pack remove", || {
        asset_catalog::packs::remove_pack(&s.cfg, req, clock.as_ref()).map_err(cat_err)
    })?;
    if r.removed {
        refresh_reader(core);
    }
    Ok(r)
}

/// `restore_pack {req}` (§19.27.1). Write command for the bridge.
pub fn restore_pack(
    core: &AppCore,
    req: &asset_catalog::packs::RestorePackRequest,
) -> Result<asset_catalog::packs::RestorePackResult, AppError> {
    let s = need_open(core)?;
    catalog_job_idle(core)?;
    let r = guarded("pack restore", || {
        asset_catalog::packs::restore_pack(&s.cfg, req).map_err(cat_err)
    })?;
    refresh_reader(core);
    Ok(r)
}

/// `edit_pack {req}` (§19.27.1, §19.27.2). Write command for the bridge.
pub fn edit_pack(
    core: &AppCore,
    req: &asset_catalog::packs::EditPackRequest,
) -> Result<asset_catalog::packs::EditPackResult, AppError> {
    let s = need_open(core)?;
    catalog_job_idle(core)?;
    let r = guarded("pack edit", || {
        asset_catalog::packs::edit_pack(&s.cfg, req).map_err(cat_err)
    })?;
    if r.changed {
        refresh_reader(core);
    }
    Ok(r)
}

/// `list_removed_packs` (§19.27.1): removed packs, newest first. Read command.
pub fn list_removed_packs(
    core: &AppCore,
) -> Result<Vec<asset_catalog::packs::RemovedPack>, AppError> {
    let s = need_open(core)?;
    guarded("removed packs", || {
        asset_catalog::packs::list_removed(&s.cfg).map_err(cat_err)
    })
}

/// `detect_licenses {apply, missingOnly}` (§19.27.3): detect every active pack's licence; with
/// `apply`, record the clear ones. Write command for the bridge (it writes `pack.yaml`).
pub fn detect_licenses(
    core: &AppCore,
    apply: bool,
    missing_only: bool,
) -> Result<Vec<asset_catalog::license::DetectOutcome>, AppError> {
    let s = need_open(core)?;
    if apply {
        catalog_job_idle(core)?;
    }
    let clock = ingest::clock_from_env();
    let out = guarded("licence check", || {
        asset_catalog::license::detect_all(&s.cfg, apply, missing_only, clock.as_ref())
            .map_err(cat_err)
    })?;
    if apply && out.iter().any(|o| o.status == "recorded") {
        refresh_reader(core);
    }
    Ok(out)
}

/// `refresh_pack {pack}` (§19.27.5 pack menu "Run"): analyze, render thumbnails and classify one
/// pack as the `pack` job; finished work is skipped. Write command for the bridge.
pub fn refresh_pack(core: &AppCore, pack: &str) -> Result<JobStatus, AppError> {
    catalog_job_idle(core)?;
    let s = need_open(core)?;
    let id: PackId = pack
        .trim()
        .parse()
        .map_err(|_| invalid(format!("unknown pack {:?}", clip(pack, 64))))?;
    if !s
        .reader
        .packs()
        .map_err(cat_err)?
        .iter()
        .any(|p| p.pack == id.as_str())
    {
        return Err(AppError::new(
            "not_found",
            format!("no pack {id} in the catalog"),
        ));
    }
    let w = core.inner.me.clone();
    let pack = id.to_string();
    let runner: JobRunner = std::sync::Arc::new(move |_job: &str, ctx: &JobCtx| {
        let core = w
            .upgrade()
            .ok_or_else(|| AppError::new("unavailable", "shutting down"))?;
        let s = need_open(&core)?;
        Ok(Some(run_chain(&core, &s, &pack, ctx, pack.clone())))
    });
    launch_job(core, PACK_JOB, runner)
}

/// The folder `folder` (pack-relative, `""` = the pack root) of `pack` on this machine, checked to
/// lie inside the pack's canonical root (contract v5 §19.27.5, pack and folder menus). Used by
/// `folder_path` (Copy folder path) and the window-only `reveal_folder`.
pub fn pack_folder(core: &AppCore, pack: &str, folder: &str) -> Result<PathBuf, AppError> {
    let s = need_open(core)?;
    let id: PackId = pack
        .trim()
        .parse()
        .map_err(|_| invalid(format!("unknown pack {:?}", clip(pack, 64))))?;
    let roots = Roots::load(&s.cfg.roots).map_err(|e| AppError::new("error", e.to_string()))?;
    let root = roots
        .root(&id)
        .map_err(|_| {
            AppError::new(
                "not_found",
                format!("the folder of pack {id} is not on this machine"),
            )
        })?
        .to_path_buf();
    let rel = folder.trim().trim_matches('/');
    if rel.is_empty() {
        return if root.is_dir() {
            Ok(root)
        } else {
            Err(AppError::new(
                "not_found",
                format!("the folder of pack {id} is missing"),
            ))
        };
    }
    let rel = asset_core::RelPath::parse(rel).map_err(|_| {
        invalid(format!(
            "folder {:?}: not a pack-relative path",
            clip(rel, 64)
        ))
    })?;
    let r = asset_core::paths::resolve(&roots, &id, &rel)
        .map_err(|e| AppError::new("denied", e.to_string()))?;
    if !r.exists || !r.path.is_dir() {
        return Err(AppError::new(
            "not_found",
            format!("{rel} is not a folder of pack {id} on this machine"),
        ));
    }
    Ok(r.path)
}

/// `folder_path {pack, folder}`: the display path of [`pack_folder`]. Read command.
pub fn folder_path(core: &AppCore, pack: &str, folder: &str) -> Result<String, AppError> {
    pack_folder(core, pack, folder).map(|p| display_path(&p))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_from_names() {
        assert_eq!(
            version_in("The Complete KayKit Collection v6.1").as_deref(),
            Some("6.1")
        );
        assert_eq!(
            version_in("moderninteriors-win-41.4").as_deref(),
            Some("41.4")
        );
        assert_eq!(
            version_in("Kenney Game Assets All-in-1 3.5.0").as_deref(),
            Some("3.5.0")
        );
        assert_eq!(version_in("modernexteriors-win"), None);
        assert_eq!(version_in("3D assets"), None);
    }

    #[test]
    fn slugs_and_publishers() {
        let s = suggest(
            Path::new("/ga/Kenney Game Assets All-in-1 3.5.0/3D assets"),
            &[],
        );
        assert_eq!(s.pack, "kenney-3d-assets");
        assert_eq!(s.title, "Kenney 3D assets");
        assert_eq!(s.rules, "kenney");
        assert_eq!(s.version.as_deref(), Some("3.5.0"));
        let s = suggest(Path::new("/ga/The Complete KayKit Collection v6.1"), &[]);
        assert_eq!(s.pack, "complete-kaykit-collection");
        assert_eq!(s.rules, "kaykit");
        let s = suggest(
            Path::new("/ga/modernexteriors-win"),
            &["limezu-modernexteriors".into()],
        );
        assert_eq!(s.pack, "limezu-modernexteriors-2");
        assert_eq!(s.rules, "limezu");
        assert_eq!(s.version, None);
        let s = suggest(Path::new("/ga/__"), &[]);
        assert_eq!(s.pack, "pack");
        assert!(suggest(Path::new(&format!("/ga/{}", "x".repeat(80))), &[])
            .pack
            .parse::<PackId>()
            .is_ok());
    }
}
