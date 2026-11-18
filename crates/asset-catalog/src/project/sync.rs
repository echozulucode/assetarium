//! Project import: `sync`, `sync --check` and the `import_assets` core. Owner: WP-22. Contract: implementation-plan §10 (import), §11.
//!
//! Write discipline (I2, I4, I7, §4.0):
//! * Every path written is a validated `RelPath` under the canonical project root, below
//!   `vendor_dir` or an explicit `dest`, never inside `.git` or `.godot`; a link on the way is
//!   refused, never followed.
//! * Copies stream through BLAKE3, are read back from a temp file in the target folder and only
//!   then renamed into place; a file that exists with other content is never replaced unless
//!   `overwrite` is set or it is the previous locked version of the same file.
//! * The managed `.gitignore` block is written before the first asset byte, so a binary is
//!   never in the project without being excluded; `assets.toml` and `assets.lock` hold IDs,
//!   handles, relative paths and hashes only.
//! * `sync` deletes only files it wrote: listed in the previous lock, still carrying the locked
//!   hash, and below `vendor_dir` or a current `dest`. Godot's `.import` sidecars and `.godot/`
//!   are never touched or reported.
//! * Asset names, paths and hashes come from third-party files: they are data; every one is
//!   re-validated as a `RelPath` before it becomes a path.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use asset_core::error::CoreError;
use asset_core::lock::hash_file;
use asset_core::paths::{self, Roots};
use asset_core::types::{BlobHash, PackId};
use asset_core::{PathError, RelPath};
use serde::{Deserialize, Serialize};

use crate::config::Config;
use crate::project::gitignore;
use crate::project::lock::FILE as LOCK_FILE;
use crate::project::lock::{LockAsset, LockFile, LockFileEntry, Role};
use crate::project::toml::{self as atoml, AssetsToml, Entry, FILE as TOML_FILE};
use crate::reader::{map_core, map_data, CatalogReader};
use crate::resolve::pick_format;
use crate::CatalogError;

/// `import_assets` handles at most this many files per call (§10).
pub const MAX_IMPORT_FILES: usize = 200;

/// Names `sync` never writes into the project root (the project's own files).
const RESERVED_ROOT_FILES: [&str; 4] = [TOML_FILE, LOCK_FILE, gitignore::FILE, "project.godot"];

// ---------------------------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------------------------

/// `OutOfDate` is the one failure that is neither a catalog error class nor a refusal: the lock
/// no longer matches the pack folder (CLI exit 4). Everything else is a [`CatalogError`].
#[derive(Debug, thiserror::Error)]
pub enum SyncError {
    #[error("{0}")]
    OutOfDate(String),
    #[error(transparent)]
    Catalog(#[from] CatalogError),
}

impl From<std::io::Error> for SyncError {
    fn from(e: std::io::Error) -> Self {
        SyncError::Catalog(e.into())
    }
}

impl From<SyncError> for CatalogError {
    fn from(e: SyncError) -> Self {
        match e {
            SyncError::OutOfDate(m) => CatalogError::Conflict(m),
            SyncError::Catalog(c) => c,
        }
    }
}

// ---------------------------------------------------------------------------------------------
// DTOs (camelCase, what `--json` and the MCP tool return)
// ---------------------------------------------------------------------------------------------

fn is_false(b: &bool) -> bool {
    !*b
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct WrittenFile {
    /// Project-relative.
    pub dest: String,
    /// `b3:` + hex.
    pub hash: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct SkippedAsset {
    pub id: String,
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct KeptFile {
    pub dest: String,
    pub reason: String,
}

/// `{written:[{dest, hash}], skipped:[{id, reason}], lockUpdated}` (§10) plus `removed` and
/// `kept` for `sync`'s deletions.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct SyncResult {
    pub written: Vec<WrittenFile>,
    pub skipped: Vec<SkippedAsset>,
    /// Files `sync` deleted because their asset left `assets.toml` (it wrote them, unchanged).
    pub removed: Vec<String>,
    /// Files `sync` left in place and why (edited by hand, or outside its folders).
    pub kept: Vec<KeptFile>,
    pub lock_updated: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub dry_run: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StaleEntry {
    pub selector: String,
    pub reason: String,
}

/// `{ok, unlocked[], stale[], missing[], modified[], gitignore}` (§11). `gitignore` is one of
/// `ok`, `missing`, `mismatch`, `unexpected`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncCheck {
    pub ok: bool,
    pub unlocked: Vec<String>,
    pub stale: Vec<StaleEntry>,
    pub missing: Vec<String>,
    pub modified: Vec<String>,
    pub gitignore: String,
}

/// One asset of an `import_assets` call (`id` may also be a handle).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ImportItem {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dest: Option<String>,
}

/// `import_assets` input (snake_case, §10): `project` is the project folder as the caller named it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ImportRequest {
    pub project: String,
    pub assets: Vec<ImportItem>,
    #[serde(default)]
    pub overwrite: bool,
}

#[derive(Clone, Debug, Default)]
pub struct SyncOptions {
    pub project: PathBuf,
    /// `None`: no `--update`. `Some(empty)`: update everything. `Some(ids)`: only those.
    pub update: Option<Vec<String>>,
    pub dry_run: bool,
    /// Replace a file that exists with other content (otherwise refused).
    pub overwrite: bool,
}

// ---------------------------------------------------------------------------------------------
// The catalog and the packs, as sync sees them
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct SrcFile {
    pub role: Role,
    /// Pack-relative.
    pub src: RelPath,
    pub h: BlobHash,
    pub size: u64,
}

#[derive(Clone, Debug)]
pub struct ResolvedAsset {
    pub id: String,
    pub pack: String,
    pub release: String,
    pub format: String,
    pub files: Vec<SrcFile>,
}

/// What `sync` needs from the catalog (to resolve selectors) and from this machine (to find pack
/// files). `sync` of an up-to-date lock only calls [`Source::locate`].
pub trait Source {
    /// An asset ID or handle to its files in one format. Tombstoned assets are `NotFound`.
    fn resolve_asset(
        &self,
        selector: &str,
        format: Option<&str>,
    ) -> Result<ResolvedAsset, CatalogError>;
    /// Whether the pack's `pack.yaml` allows its files in a git repository.
    fn commit_allowed(&self, pack: &str) -> Result<bool, CatalogError>;
    /// The file on this machine, canonical and inside the pack root; `None` when it is not there.
    fn locate(&self, pack: &str, src: &RelPath) -> Result<Option<PathBuf>, CatalogError>;
}

fn locate_in(roots: &Roots, pack: &str, src: &RelPath) -> Result<Option<PathBuf>, CatalogError> {
    let id =
        PackId::from_str(pack).map_err(|e| CatalogError::Invalid(format!("pack {pack:?}: {e}")))?;
    match paths::resolve(roots, &id, src) {
        Ok(r) => Ok(r.exists.then_some(r.path)),
        Err(e @ (PathError::UnknownPack(_) | PathError::RootMissing(_))) => {
            Err(CatalogError::Unavailable(format!(
                "{e}; run `assetarium-cli pack locate {pack} DIR` on this machine"
            )))
        }
        Err(e) => Err(CatalogError::Denied(format!(
            "pack file {} is not inside the pack folder: {e}",
            src.as_str()
        ))),
    }
}

impl Source for CatalogReader {
    fn resolve_asset(
        &self,
        selector: &str,
        format: Option<&str>,
    ) -> Result<ResolvedAsset, CatalogError> {
        let rows = self.asset_rows(selector)?;
        if rows.status != asset_core::types::Status::Active {
            return Err(CatalogError::NotFound(format!(
                "asset {} is tombstoned: it has no files in the current release",
                rows.id
            )));
        }
        let formats: Vec<String> = rows.reps.iter().map(|r| r.format.clone()).collect();
        let format = pick_format(&formats, format)?;
        let mut files = Vec::new();
        let entries = rows
            .reps
            .iter()
            .filter(|r| r.format == format)
            .map(|r| (Role::Rep, r))
            .chain(
                rows.companions
                    .iter()
                    .filter(|c| c.format == format)
                    .map(|c| (Role::Companion, c)),
            );
        for (role, f) in entries {
            let src = RelPath::parse(&f.rel).map_err(|e| map_core(CoreError::Path(e)))?;
            let h = BlobHash::from_str(&f.hash).map_err(|_| {
                CatalogError::Unavailable(format!(
                    "{} has no BLAKE3 hash in the catalog (its release was imported from a SHA-256 manifest); \
                     it cannot be imported until the pack is added from its files",
                    f.rel
                ))
            })?;
            files.push(SrcFile {
                role,
                src,
                h,
                size: f.size,
            });
        }
        Ok(ResolvedAsset {
            id: rows.id,
            pack: rows.pack,
            release: rows.release,
            format,
            files,
        })
    }

    fn commit_allowed(&self, pack: &str) -> Result<bool, CatalogError> {
        self.packs()?
            .into_iter()
            .find(|p| p.pack == pack)
            .map(|p| p.commit_to_repo)
            .ok_or_else(|| CatalogError::NotFound(format!("no pack {pack}")))
    }

    fn locate(&self, pack: &str, src: &RelPath) -> Result<Option<PathBuf>, CatalogError> {
        locate_in(&self.roots(), pack, src)
    }
}

/// A [`Source`] that opens the catalog only when something needs it: restoring an up-to-date
/// lock reads `roots.toml` and the pack folders and nothing else.
pub struct LazySource<'a> {
    cfg: &'a Config,
    roots: Roots,
    reader: parking_lot::Mutex<Option<Arc<CatalogReader>>>,
}

impl<'a> LazySource<'a> {
    pub fn new(cfg: &'a Config) -> Result<Self, CatalogError> {
        let roots = Roots::load(&cfg.roots).map_err(map_data)?;
        Ok(Self {
            cfg,
            roots,
            reader: parking_lot::Mutex::new(None),
        })
    }

    fn reader(&self) -> Result<Arc<CatalogReader>, CatalogError> {
        let mut g = self.reader.lock();
        if let Some(r) = g.as_ref() {
            return Ok(Arc::clone(r));
        }
        let r = Arc::new(CatalogReader::open(self.cfg)?);
        *g = Some(Arc::clone(&r));
        Ok(r)
    }
}

impl Source for LazySource<'_> {
    fn resolve_asset(
        &self,
        selector: &str,
        format: Option<&str>,
    ) -> Result<ResolvedAsset, CatalogError> {
        self.reader()?.resolve_asset(selector, format)
    }
    fn commit_allowed(&self, pack: &str) -> Result<bool, CatalogError> {
        self.reader()?.commit_allowed(pack)
    }
    fn locate(&self, pack: &str, src: &RelPath) -> Result<Option<PathBuf>, CatalogError> {
        locate_in(&self.roots, pack, src)
    }
}

// ---------------------------------------------------------------------------------------------
// Project root, paths, layout
// ---------------------------------------------------------------------------------------------

/// The project folder: `explicit` as given, else the nearest folder from `start` upwards that
/// holds `assets.toml`. Canonical.
pub fn find_project_root(explicit: Option<&Path>, start: &Path) -> Result<PathBuf, CatalogError> {
    if let Some(p) = explicit {
        return canonical_dir(p);
    }
    let start = canonical_dir(start)?;
    let mut cur: &Path = &start;
    loop {
        if cur.join(TOML_FILE).is_file() {
            return Ok(cur.to_path_buf());
        }
        match cur.parent() {
            Some(p) => cur = p,
            None => {
                return Err(CatalogError::NotFound(format!(
                    "no {TOML_FILE} in this folder or above; run `assetarium-cli init` or pass --project DIR"
                )))
            }
        }
    }
}

fn canonical_dir(p: &Path) -> Result<PathBuf, CatalogError> {
    let c = p.canonicalize().map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => {
            CatalogError::NotFound(format!("project folder {} does not exist", p.display()))
        }
        _ => CatalogError::Io(e),
    })?;
    if !c.is_dir() {
        return Err(CatalogError::Invalid(format!(
            "{} is not a folder",
            p.display()
        )));
    }
    Ok(c)
}

/// Walk `rel` below the canonical `root`, refusing links and non-folders on the way; with
/// `create`, make missing folders. Returns the path (which may not exist when `create` is false).
fn walk_dir(root: &Path, rel: &RelPath, create: bool) -> Result<PathBuf, CatalogError> {
    let mut cur = root.to_path_buf();
    let mut missing = false;
    for seg in rel.as_str().split('/') {
        cur.push(seg);
        if missing {
            continue;
        }
        match fs::symlink_metadata(&cur) {
            Ok(m) if m.file_type().is_symlink() => {
                return Err(CatalogError::Denied(format!(
                    "{} passes through a link; assets are never written through links",
                    rel.as_str()
                )))
            }
            Ok(m) if m.is_dir() => {}
            Ok(_) => {
                return Err(CatalogError::Denied(format!(
                    "{} exists and is not a folder",
                    cur.strip_prefix(root).unwrap_or(&cur).display()
                )))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                if create {
                    if let Err(e) = fs::create_dir(&cur) {
                        if !cur.is_dir() {
                            return Err(e.into());
                        }
                    }
                } else {
                    missing = true;
                }
            }
            Err(e) => return Err(e.into()),
        }
    }
    if !missing {
        let canon = cur.canonicalize()?;
        if !canon.starts_with(root) {
            return Err(CatalogError::Denied(format!(
                "{} resolves outside the project",
                rel.as_str()
            )));
        }
    }
    Ok(cur)
}

/// The file path for project-relative `dest`: its folder is walked (and created with `create`)
/// safely; the file itself must not be a link or a folder.
fn file_target(root: &Path, dest: &RelPath, create: bool) -> Result<PathBuf, CatalogError> {
    let (dir, name) = match dest.as_str().rsplit_once('/') {
        Some((d, n)) => (Some(d), n),
        None => (None, dest.as_str()),
    };
    let base = match dir {
        Some(d) => {
            let rel = RelPath::parse(d).map_err(|e| map_core(CoreError::Path(e)))?;
            walk_dir(root, &rel, create)?
        }
        None => root.to_path_buf(),
    };
    let target = base.join(name);
    if let Ok(m) = fs::symlink_metadata(&target) {
        if m.file_type().is_symlink() || !m.is_file() {
            return Err(CatalogError::Denied(format!(
                "{} is a link or a folder, not a file; it is never replaced",
                dest.as_str()
            )));
        }
    }
    Ok(target)
}

fn under(dir: &RelPath, file: &RelPath) -> bool {
    let d = dir.key();
    let f = file.key();
    f.len() > d.len() && f.starts_with(&d) && f.as_bytes()[d.len()] == b'/'
}

fn denied_layout(e: PathError, what: &str) -> CatalogError {
    CatalogError::Denied(format!("{what} is not a usable project path: {e:?}"))
}

/// The project-relative destination of each file. Without `dest`, files mirror their pack path
/// under `<vendor_dir>/<pack>/`. With `dest`, each file keeps its path relative to the
/// representation's folder, under `dest/`; a file outside that folder is `companion_outside_dest`.
fn layout(
    vendor: &RelPath,
    dest: Option<&RelPath>,
    pack: &str,
    files: &[(Role, &RelPath)],
) -> Result<Vec<RelPath>, CatalogError> {
    let mut out = Vec::with_capacity(files.len());
    match dest {
        None => {
            for (_, src) in files {
                let s = format!("{}/{pack}/{}", vendor.as_str(), src.as_str());
                out.push(RelPath::parse(&s).map_err(|e| denied_layout(e, &s))?);
            }
        }
        Some(d) => {
            let rep = files
                .iter()
                .find(|(r, _)| *r == Role::Rep)
                .map(|(_, s)| *s)
                .ok_or_else(|| CatalogError::Invalid("the asset has no representation".into()))?;
            let folder = match rep.as_str().rsplit_once('/') {
                Some((f, _)) => format!("{f}/"),
                None => String::new(),
            };
            for (_, src) in files {
                let Some(rel) = src.as_str().strip_prefix(&folder) else {
                    return Err(CatalogError::Denied(format!(
                        "companion_outside_dest: {} lies outside the representation's folder, so it cannot be placed under dest {}; \
                         import without dest to keep the pack layout",
                        src.as_str(),
                        d.as_str()
                    )));
                };
                let s = format!("{}/{rel}", d.as_str());
                out.push(RelPath::parse(&s).map_err(|e| denied_layout(e, &s))?);
            }
        }
    }
    Ok(out)
}

/// Why the lock entry no longer matches the `assets.toml` entry, if it does not. Offline: no
/// catalog, no packs.
fn stale_reason(cfg: &AssetsToml, entry: &Entry, la: &LockAsset) -> Option<String> {
    if let Some(f) = &entry.format {
        if *f != la.format {
            return Some(format!(
                "format is {f} in assets.toml but {} in the lock",
                la.format
            ));
        }
    }
    if la.rep().is_none() {
        return Some("the lock entry has no representation file".into());
    }
    let srcs: Vec<(Role, &RelPath)> = la.files.iter().map(|f| (f.role, &f.src)).collect();
    match layout(
        &cfg.project.vendor_dir,
        entry.dest.as_ref(),
        &la.pack,
        &srcs,
    ) {
        Ok(d) if d.iter().zip(&la.files).all(|(d, f)| *d == f.dest) => None,
        Ok(_) => Some("destinations differ (vendor_dir or dest changed since the lock)".into()),
        Err(e) => Some(e.to_string()),
    }
}

/// The `.gitignore` lines the lock requires; `None` when no block is wanted.
fn required_gitignore(cfg: &AssetsToml, lock: &LockFile) -> Option<Vec<String>> {
    if cfg.project.commit_assets || lock.assets.is_empty() {
        return None;
    }
    Some(gitignore::expected_lines(
        &cfg.project.vendor_dir,
        lock.assets
            .iter()
            .flat_map(|a| a.files.iter().map(|f| &f.dest)),
    ))
}

// ---------------------------------------------------------------------------------------------
// Opening a project
// ---------------------------------------------------------------------------------------------

struct Ctx {
    root: PathBuf,
    config: AssetsToml,
    lock: LockFile,
    lock_hash: Option<BlobHash>,
}

fn open_ctx(root: &Path) -> Result<Ctx, CatalogError> {
    let root = canonical_dir(root)?;
    let config = atoml::read(&root.join(TOML_FILE))?;
    let (lock, lock_hash) = LockFile::read(&root.join(LOCK_FILE))?;
    // The configured folders are checked before anything else happens.
    walk_dir(&root, &config.project.vendor_dir, false)?;
    for e in &config.assets {
        if let Some(d) = &e.dest {
            walk_dir(&root, d, false)?;
        }
    }
    Ok(Ctx {
        root,
        config,
        lock,
        lock_hash,
    })
}

// ---------------------------------------------------------------------------------------------
// Planning: assets.toml + lock (+ catalog) -> the new lock
// ---------------------------------------------------------------------------------------------

struct Plan {
    lock: LockFile,
    /// IDs restored from the lock (not re-resolved through the catalog).
    restored: BTreeSet<String>,
    skipped: Vec<SkippedAsset>,
}

fn targeted(update: Option<&[String]>, entry: &Entry, locked: Option<&LockAsset>) -> bool {
    match update {
        None => false,
        Some([]) => true,
        Some(names) => names.iter().any(|n| {
            *n == entry.selector || locked.is_some_and(|l| *n == l.id || *n == l.selector)
        }),
    }
}

fn skippable(e: &CatalogError) -> bool {
    matches!(
        e,
        CatalogError::NotFound(_) | CatalogError::Unavailable(_) | CatalogError::Invalid(_)
    )
}

fn resolve_entry(
    source: &dyn Source,
    cfg: &AssetsToml,
    entry: &Entry,
    locked: Option<&LockAsset>,
) -> Result<LockAsset, CatalogError> {
    let r = source.resolve_asset(&entry.selector, entry.format.as_deref())?;
    if let Some(l) = locked {
        if l.id != r.id {
            return Err(CatalogError::Conflict(format!(
                "selector {} now names {} but {LOCK_FILE} locked {}: the asset behind it changed. \
                 Check it with `assetarium-cli show {}`, then either name the asset you want in {TOML_FILE} \
                 or delete the entry from {LOCK_FILE} to accept the change",
                entry.selector, r.id, l.id, entry.selector
            )));
        }
    }
    let srcs: Vec<(Role, &RelPath)> = r.files.iter().map(|f| (f.role, &f.src)).collect();
    let dests = layout(&cfg.project.vendor_dir, entry.dest.as_ref(), &r.pack, &srcs)?;
    let files = r
        .files
        .iter()
        .zip(dests)
        .map(|(f, dest)| LockFileEntry {
            role: f.role,
            src: f.src.clone(),
            dest,
            h: f.h,
            size: f.size,
        })
        .collect();
    Ok(LockAsset {
        selector: entry.selector.clone(),
        id: r.id,
        pack: r.pack,
        release: r.release,
        format: r.format,
        files,
    })
}

fn make_plan(
    source: &dyn Source,
    cfg: &AssetsToml,
    old: &LockFile,
    update: Option<&[String]>,
    lenient: &BTreeSet<String>,
) -> Result<Plan, SyncError> {
    if let Some(names) = update {
        for n in names {
            let known = cfg.assets.iter().any(|e| e.selector == *n)
                || old.assets.iter().any(|l| l.id == *n || l.selector == *n);
            if !known {
                return Err(CatalogError::NotFound(format!(
                    "--update names {n}, which is not in {TOML_FILE}"
                ))
                .into());
            }
        }
    }
    let mut lock = LockFile::default();
    let mut restored = BTreeSet::new();
    let mut skipped = Vec::new();
    let mut by_id: BTreeMap<String, String> = BTreeMap::new();
    for entry in &cfg.assets {
        let locked = old.by_selector(&entry.selector);
        let consistent = locked.filter(|l| stale_reason(cfg, entry, l).is_none());
        let la = match consistent {
            Some(l) if !targeted(update, entry, locked) => {
                restored.insert(l.id.clone());
                l.clone()
            }
            _ => match resolve_entry(source, cfg, entry, locked) {
                Ok(l) => l,
                Err(e) if lenient.contains(&entry.selector) && skippable(&e) => {
                    skipped.push(SkippedAsset {
                        id: entry.selector.clone(),
                        reason: e.to_string(),
                    });
                    // A previously locked asset stays as it was.
                    if let Some(l) = locked {
                        restored.insert(l.id.clone());
                        lock.assets.push(l.clone());
                        by_id.insert(l.id.clone(), entry.selector.clone());
                    }
                    continue;
                }
                Err(e) => return Err(e.into()),
            },
        };
        if let Some(prev) = by_id.insert(la.id.clone(), entry.selector.clone()) {
            return Err(CatalogError::Conflict(format!(
                "{TOML_FILE} lists {} twice: as {prev} and as {}",
                la.id, entry.selector
            ))
            .into());
        }
        lock.assets.push(la);
    }
    lock.normalize();

    // Destinations: no two files on one path (by key) unless the bytes and the spelling match.
    let mut seen: BTreeMap<String, (&LockFileEntry, &str)> = BTreeMap::new();
    for a in &lock.assets {
        for f in &a.files {
            let key = f.dest.key();
            if !f.dest.as_str().contains('/')
                && RESERVED_ROOT_FILES.iter().any(|r| r.to_lowercase() == key)
            {
                return Err(CatalogError::Denied(format!(
                    "{} is a project file; assets are never written there",
                    f.dest.as_str()
                ))
                .into());
            }
            if let Some((prev, who)) = seen.get(&key) {
                if prev.h != f.h || prev.dest != f.dest {
                    return Err(CatalogError::Conflict(format!(
                        "dest_collision: {} and {} (from {who} and {}) want the same destination with different {}",
                        prev.dest.as_str(),
                        f.dest.as_str(),
                        a.selector,
                        if prev.h != f.h { "bytes" } else { "spelling" }
                    ))
                    .into());
                }
            } else {
                seen.insert(key, (f, a.selector.as_str()));
            }
        }
    }

    // commit_assets = true is allowed only when every pack in use allows committing its files.
    if cfg.project.commit_assets {
        let packs: BTreeSet<&str> = lock.assets.iter().map(|a| a.pack.as_str()).collect();
        for p in packs {
            if !source.commit_allowed(p)? {
                return Err(CatalogError::Denied(format!(
                    "commit_assets = true, but pack {p} does not allow its files in a repository (commit_to_repo); \
                     set commit_assets = false"
                ))
                .into());
            }
        }
    }
    Ok(Plan {
        lock,
        restored,
        skipped,
    })
}

// ---------------------------------------------------------------------------------------------
// Applying
// ---------------------------------------------------------------------------------------------

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

fn rename_file(from: &Path, to: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        use asset_core::lock::{is_sharing_error, rename_with_retry};
        rename_with_retry(
            from,
            to,
            10,
            std::time::Duration::from_millis(50),
            &mut |a, b| fs::rename(a, b),
            &is_sharing_error,
            &mut std::thread::sleep,
        )
    }
    #[cfg(not(windows))]
    {
        fs::rename(from, to)
    }
}

enum Copied {
    Done,
    /// The pack file's bytes are not the ones the lock or the catalog names.
    SourceDiffers(BlobHash),
}

/// Stream `src` into a temp file beside `target` while hashing, read the temp file back, and
/// rename it over `target`, which must still be as it was (`prev`).
fn copy_verified(
    src: &Path,
    target: &Path,
    want: &BlobHash,
    prev: Option<&BlobHash>,
) -> Result<Copied, CatalogError> {
    let mut input = fs::File::open(src)?;
    if !input.metadata()?.is_file() {
        return Err(CatalogError::Denied(format!(
            "{} is not a regular file",
            src.display()
        )));
    }
    let name = target
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let dir = target.parent().unwrap_or_else(|| Path::new("."));
    let (mut out, tmp) = {
        let mut made = None;
        for _ in 0..100 {
            let n = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
            let tmp = dir.join(format!(".{name}.assetarium-{}-{n}.tmp", std::process::id()));
            match fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&tmp)
            {
                Ok(f) => {
                    made = Some((f, tmp));
                    break;
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e.into()),
            }
        }
        made.ok_or_else(|| {
            CatalogError::Io(std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                "no free temp file name",
            ))
        })?
    };
    let result = (|| -> Result<Copied, CatalogError> {
        let mut hasher = blake3::Hasher::new();
        let mut buf = vec![0u8; 1 << 16];
        loop {
            let n = input.read(&mut buf)?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
            out.write_all(&buf[..n])?;
        }
        let got = BlobHash::from_hasher(hasher);
        if got != *want {
            return Ok(Copied::SourceDiffers(got));
        }
        out.flush()?;
        out.sync_all()?;
        drop(out);
        // Verified after writing: the bytes on disk, not the bytes read.
        match hash_file(&tmp).map_err(map_core)? {
            Some(h) if h == *want => {}
            _ => {
                return Err(CatalogError::Core(CoreError::Other(format!(
                    "write verification failed for {name}: the copy does not hash to {want}"
                ))))
            }
        }
        let now = hash_file(target).map_err(map_core)?;
        if now.as_ref() != prev {
            return Err(CatalogError::Conflict(format!(
                "{name} changed while syncing; run the command again"
            )));
        }
        rename_file(&tmp, target)?;
        Ok(Copied::Done)
    })();
    if !matches!(result, Ok(Copied::Done)) {
        let _ = fs::remove_file(&tmp);
    }
    result
}

struct Job<'a> {
    file: &'a LockFileEntry,
    pack: &'a str,
    restored: bool,
    prev: Option<BlobHash>,
    write: bool,
}

fn apply(
    source: &dyn Source,
    ctx: &Ctx,
    plan: &Plan,
    dry_run: bool,
    overwrite: bool,
    after_files: &mut dyn FnMut() -> Result<(), CatalogError>,
) -> Result<SyncResult, SyncError> {
    let root = &ctx.root;
    let cfg = &ctx.config;
    let mut result = SyncResult {
        skipped: plan.skipped.clone(),
        dry_run,
        ..SyncResult::default()
    };

    // Pre-pass: nothing is written until every destination and source has been checked.
    let mut jobs: BTreeMap<String, Job> = BTreeMap::new();
    for a in &plan.lock.assets {
        for f in &a.files {
            jobs.entry(f.dest.key()).or_insert_with(|| Job {
                file: f,
                pack: &a.pack,
                restored: plan.restored.contains(&a.id),
                prev: None,
                write: false,
            });
        }
    }
    let old_by_key: BTreeMap<String, &BlobHash> = ctx
        .lock
        .assets
        .iter()
        .flat_map(|a| a.files.iter())
        .map(|f| (f.dest.key(), &f.h))
        .collect();
    for job in jobs.values_mut() {
        let target = file_target(root, &job.file.dest, false)?;
        job.prev = hash_file(&target).map_err(map_core)?;
        match &job.prev {
            Some(h) if *h == job.file.h => {}
            Some(h) => {
                let ours = old_by_key
                    .get(&job.file.dest.key())
                    .is_some_and(|o| *o == h);
                if !ours && !overwrite {
                    return Err(CatalogError::Conflict(format!(
                        "dest_exists: {} exists with different content that sync did not write; \
                         move it away or pass overwrite",
                        job.file.dest.as_str()
                    ))
                    .into());
                }
                job.write = true;
            }
            None => job.write = true,
        }
        if job.write {
            match source.locate(job.pack, &job.file.src)? {
                Some(p) if p.is_file() => {}
                _ => {
                    return Err(SyncError::OutOfDate(format!(
                        "pack file {} (pack {}) is not on this machine; the lock is out of date, run `assetarium-cli sync --update`",
                        job.file.src.as_str(),
                        job.pack
                    )))
                }
            }
        }
    }

    // The managed block first: no asset byte exists without being excluded.
    let required = required_gitignore(cfg, &plan.lock);
    if !dry_run {
        gitignore::update_file(root, required.as_deref())?;
    }

    // Copy.
    for job in jobs.values() {
        if !job.write {
            continue;
        }
        if !dry_run {
            let target = file_target(root, &job.file.dest, true)?;
            let src = source
                .locate(job.pack, &job.file.src)?
                .ok_or_else(|| CatalogError::NotFound(job.file.src.as_str().to_owned()))?;
            match copy_verified(&src, &target, &job.file.h, job.prev.as_ref())? {
                Copied::Done => {}
                Copied::SourceDiffers(got) => {
                    return Err(SyncError::OutOfDate(if job.restored {
                        format!(
                            "lock out of date: {} in pack {} is {got}, the lock says {}; run `assetarium-cli sync --update`",
                            job.file.src.as_str(),
                            job.pack,
                            job.file.h
                        )
                    } else {
                        format!(
                            "{} in pack {} is {got}, the catalog says {}; the pack folder changed since it was scanned (run `assetarium-cli scan --verify`)",
                            job.file.src.as_str(),
                            job.pack,
                            job.file.h
                        )
                    }))
                }
            }
        }
        result.written.push(WrittenFile {
            dest: job.file.dest.as_str().to_owned(),
            hash: job.file.h.to_string(),
        });
    }

    // assets.toml (import) and then the lock.
    if !dry_run {
        after_files()?;
    }
    let text = plan.lock.render();
    let changed = ctx.lock_hash != Some(BlobHash::of(text.as_bytes()));
    if changed && !dry_run {
        plan.lock.write(&root.join(LOCK_FILE), ctx.lock_hash)?;
    }
    result.lock_updated = changed;

    // Deletions: only files sync wrote, unchanged, below vendor_dir or a current dest.
    let keep: BTreeSet<String> = jobs.keys().cloned().collect();
    let mut roots: Vec<&RelPath> = vec![&cfg.project.vendor_dir];
    roots.extend(cfg.assets.iter().filter_map(|e| e.dest.as_ref()));
    let mut gone: BTreeMap<String, &LockFileEntry> = BTreeMap::new();
    for a in &ctx.lock.assets {
        for f in &a.files {
            let key = f.dest.key();
            if !keep.contains(&key) {
                gone.entry(key).or_insert(f);
            }
        }
    }
    for f in gone.values() {
        if !roots.iter().any(|r| under(r, &f.dest)) {
            result.kept.push(KeptFile {
                dest: f.dest.as_str().to_owned(),
                reason:
                    "outside vendor_dir and the current dest folders; sync only deletes inside them"
                        .into(),
            });
            continue;
        }
        let target = match file_target(root, &f.dest, false) {
            Ok(t) => t,
            Err(e) => {
                result.kept.push(KeptFile {
                    dest: f.dest.as_str().to_owned(),
                    reason: e.to_string(),
                });
                continue;
            }
        };
        match hash_file(&target).map_err(map_core)? {
            None => {}
            Some(h) if h == f.h => {
                if !dry_run {
                    fs::remove_file(&target)?;
                    prune_empty_dirs(root, &cfg.project.vendor_dir, &f.dest);
                }
                result.removed.push(f.dest.as_str().to_owned());
            }
            Some(_) => result.kept.push(KeptFile {
                dest: f.dest.as_str().to_owned(),
                reason: "edited since sync wrote it; left in place".into(),
            }),
        }
    }
    Ok(result)
}

/// Remove folders left empty below `vendor_dir` after a delete (never `vendor_dir` itself).
fn prune_empty_dirs(root: &Path, vendor: &RelPath, dest: &RelPath) {
    if !under(vendor, dest) {
        return;
    }
    let mut cur = dest.as_str();
    while let Some((parent, _)) = cur.rsplit_once('/') {
        let Ok(rel) = RelPath::parse(parent) else {
            return;
        };
        if rel.key() == vendor.key() || !under(vendor, &rel) {
            return;
        }
        let mut p = root.to_path_buf();
        for seg in parent.split('/') {
            p.push(seg);
        }
        if fs::remove_dir(&p).is_err() {
            return;
        }
        cur = parent;
    }
}

// ---------------------------------------------------------------------------------------------
// Public entry points
// ---------------------------------------------------------------------------------------------

/// `sync [--update [ID…]] [--dry-run]`. With an up-to-date lock this reads only the pack
/// folders; otherwise (and with `--update`) selectors are resolved through the catalog and the
/// lock is rewritten. A selector that now names another asset than the locked one is refused.
pub fn sync(source: &dyn Source, opts: &SyncOptions) -> Result<SyncResult, SyncError> {
    let ctx = open_ctx(&opts.project)?;
    let plan = make_plan(
        source,
        &ctx.config,
        &ctx.lock,
        opts.update.as_deref(),
        &BTreeSet::new(),
    )?;
    apply(
        source,
        &ctx,
        &plan,
        opts.dry_run,
        opts.overwrite,
        &mut || Ok(()),
    )
}

/// Whether `sync` can run without the catalog: the lock matches `assets.toml` and
/// `commit_assets` is false. Reads only the project files.
pub fn lock_is_current(project: &Path) -> Result<bool, CatalogError> {
    let ctx = open_ctx(project)?;
    if ctx.config.project.commit_assets {
        return Ok(false);
    }
    Ok(ctx.config.assets.iter().all(|e| {
        ctx.lock
            .by_selector(&e.selector)
            .is_some_and(|l| stale_reason(&ctx.config, e, l).is_none())
    }))
}

/// `sync --check [--files]`: `assets.toml` against the lock and the managed block, with neither
/// catalog nor packs. File hashes are checked with `files`, or always when `commit_assets` is
/// true (the files are then in the repository).
pub fn check(project: &Path, files: bool) -> Result<SyncCheck, CatalogError> {
    let ctx = open_ctx(project)?;
    let cfg = &ctx.config;
    let mut unlocked = Vec::new();
    let mut stale = Vec::new();
    for e in &cfg.assets {
        match ctx.lock.by_selector(&e.selector) {
            None => unlocked.push(e.selector.clone()),
            Some(l) => {
                if let Some(reason) = stale_reason(cfg, e, l) {
                    stale.push(StaleEntry {
                        selector: e.selector.clone(),
                        reason,
                    });
                }
            }
        }
    }
    for l in &ctx.lock.assets {
        if !cfg.assets.iter().any(|e| e.selector == l.selector) {
            stale.push(StaleEntry {
                selector: l.selector.clone(),
                reason: format!("locked but no longer in {TOML_FILE}; run `assetarium-cli sync`"),
            });
        }
    }
    let mut missing = Vec::new();
    let mut modified = Vec::new();
    if files || cfg.project.commit_assets {
        let mut seen = BTreeSet::new();
        for a in &ctx.lock.assets {
            for f in &a.files {
                if !seen.insert(f.dest.key()) {
                    continue;
                }
                let d = f.dest.as_str().to_owned();
                match file_target(&ctx.root, &f.dest, false) {
                    Err(_) => modified.push(d),
                    Ok(t) => match hash_file(&t).map_err(map_core)? {
                        None => missing.push(d),
                        Some(h) if h == f.h => {}
                        Some(_) => modified.push(d),
                    },
                }
            }
        }
    }
    let required = required_gitignore(cfg, &ctx.lock);
    let gi = gitignore::status(&ctx.root, required.as_deref())?;
    let ok = unlocked.is_empty()
        && stale.is_empty()
        && missing.is_empty()
        && modified.is_empty()
        && gi == gitignore::Status::Ok;
    Ok(SyncCheck {
        ok,
        unlocked,
        stale,
        missing,
        modified,
        gitignore: gi.as_str().to_owned(),
    })
}

fn import_impl(
    source: &dyn Source,
    scope: Option<&[PathBuf]>,
    max_files: Option<usize>,
    req: &ImportRequest,
) -> Result<SyncResult, SyncError> {
    let root = canonical_dir(Path::new(&req.project))?;
    if let Some(allowed) = scope {
        let inside = allowed
            .iter()
            .filter_map(|a| a.canonicalize().ok())
            .any(|a| root.starts_with(&a));
        if !inside {
            return Err(CatalogError::Denied(
                "the project is outside the folders this server may import into (--allow-import)"
                    .into(),
            )
            .into());
        }
    }
    if req.assets.is_empty() {
        return Err(CatalogError::Invalid("no assets to import".into()).into());
    }
    let mut entries: Vec<Entry> = Vec::new();
    for it in &req.assets {
        let selector = it.id.trim().to_owned();
        atoml::check_selector(&selector)?;
        let format = it.format.as_deref().map(atoml::check_format).transpose()?;
        let dest = it
            .dest
            .as_deref()
            .map(|d| atoml::parse_project_dir(d).map_err(CatalogError::Denied))
            .transpose()?;
        let e = Entry {
            selector,
            format,
            dest,
        };
        match entries.iter_mut().find(|x| x.selector == e.selector) {
            Some(x) => {
                if e.format.is_some() {
                    x.format = e.format;
                }
                if e.dest.is_some() {
                    x.dest = e.dest;
                }
            }
            None => entries.push(e),
        }
    }

    let ctx = open_ctx(&root)?;
    let mut merged = ctx.config.clone();
    merged.upsert(&entries);
    // Folders named by the new entries are checked before any resolution.
    for e in &entries {
        if let Some(d) = &e.dest {
            walk_dir(&root, d, false)?;
        }
    }
    let lenient: BTreeSet<String> = entries.iter().map(|e| e.selector.clone()).collect();
    let plan = make_plan(source, &merged, &ctx.lock, None, &lenient)?;

    let skipped: BTreeSet<&str> = plan.skipped.iter().map(|s| s.id.as_str()).collect();
    let accepted: Vec<Entry> = entries
        .iter()
        .filter(|e| !skipped.contains(e.selector.as_str()))
        .cloned()
        .collect();
    if let Some(max) = max_files {
        let n: usize = plan
            .lock
            .assets
            .iter()
            .filter(|a| accepted.iter().any(|e| e.selector == a.selector))
            .map(|a| a.files.len())
            .sum();
        if n > max {
            return Err(CatalogError::Invalid(format!(
                "this import would copy {n} files; at most {max} per call, import fewer assets at a time"
            ))
            .into());
        }
    }
    if accepted.is_empty() {
        return Ok(SyncResult {
            skipped: plan.skipped,
            ..SyncResult::default()
        });
    }
    let ctx = Ctx {
        config: merged,
        ..ctx
    };
    let toml_path = root.join(TOML_FILE);
    apply(source, &ctx, &plan, false, req.overwrite, &mut || {
        atoml::upsert(&toml_path, &accepted).map(|_| ())
    })
}

/// The `import_assets` tool core (§10): `req.project` must lie inside one of `allowed_dirs`
/// (canonicalized), at most [`MAX_IMPORT_FILES`] files per call. Adds the assets to
/// `assets.toml`, copies them, writes the managed `.gitignore` block in the same step (or, with
/// `commit_assets = true`, refuses a pack that forbids committing) and rewrites `assets.lock`.
/// Assets that cannot be resolved are returned under `skipped`; a refused destination fails the
/// whole call before anything is written.
pub fn import_assets(
    reader: &CatalogReader,
    allowed_dirs: &[PathBuf],
    req: &ImportRequest,
) -> Result<SyncResult, CatalogError> {
    import_impl(reader, Some(allowed_dirs), Some(MAX_IMPORT_FILES), req).map_err(Into::into)
}

/// The same import for the CLI: no allow-list and no per-call file cap.
pub fn import_local(source: &dyn Source, req: &ImportRequest) -> Result<SyncResult, SyncError> {
    import_impl(source, None, None, req)
}
