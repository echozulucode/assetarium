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

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs::{self, TryLockError};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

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

/// A path longer than this (project root included) is warned about (§14 #10, Godot on Windows).
const LONG_PATH_CHARS: usize = 200;

/// Pack files that are never copied into a project, wherever they would land (L2): they would
/// change how git, Godot or Assetarium itself treat the folder.
fn forbidden_name(dest: &RelPath) -> Option<String> {
    let name = dest.file_name().to_lowercase();
    let bad = matches!(
        name.as_str(),
        ".gitignore"
            | ".gitattributes"
            | ".gitmodules"
            | ".gdignore"
            | "project.godot"
            | ".git"
            | ".godot"
    ) || name.ends_with(".import");
    bad.then(|| {
        format!(
            "{} is a project or tool file (git, Godot or Assetarium read it); it is never copied from a pack",
            dest.file_name()
        )
    })
}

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
    /// Things worth knowing that did not stop the run (paths over 200 characters).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StaleEntry {
    pub selector: String,
    pub reason: String,
}

/// `{ok, unlocked[], stale[], missing[], modified[], gitignore, git, notIgnored[], tracked[]}`
/// (§11, §17). `gitignore` is one of `ok`, `missing`, `mismatch`, `unexpected`. `git` is
/// `checked` (git itself was asked), `unavailable` (no usable `git` on PATH), `not_a_repository`
/// or `not_applicable` (`commit_assets = true`); only `checked` fills `notIgnored` and `tracked`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncCheck {
    pub ok: bool,
    pub unlocked: Vec<String>,
    pub stale: Vec<StaleEntry>,
    pub missing: Vec<String>,
    pub modified: Vec<String>,
    pub gitignore: String,
    #[serde(default)]
    pub git: String,
    /// Locked files on disk that git does not ignore (a user rule after the block, a global
    /// negation, ...). Only with `git: "checked"`.
    #[serde(default)]
    pub not_ignored: Vec<String>,
    /// Locked files on disk that git tracks (e.g. `git add -f`). Only with `git: "checked"`.
    #[serde(default)]
    pub tracked: Vec<String>,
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
    /// Every path named by the pack's committed manifests (all releases), or `None` when the
    /// catalog cannot be read here. `sync` deletes a file only when its lock `src` is in this set.
    fn pack_sources(&self, _pack: &str) -> Result<Option<HashSet<String>>, CatalogError> {
        Ok(None)
    }
}

/// Paths of every `<catalog>/packs/<pack>/releases/*.manifest.ndjson`.
fn manifest_paths(catalog: &Path, pack: &str) -> Result<Option<HashSet<String>>, CatalogError> {
    let dir = catalog.join("packs").join(pack).join("releases");
    let rd = match fs::read_dir(&dir) {
        Ok(r) => r,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let mut out = HashSet::new();
    for e in rd {
        let p = e?.path();
        if p.to_string_lossy().ends_with(".manifest.ndjson") {
            let m = asset_core::manifest::Manifest::read(&p).map_err(map_data)?;
            out.extend(m.entries.iter().map(|e| e.path.as_str().to_owned()));
        }
    }
    Ok(Some(out))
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
    fn pack_sources(&self, pack: &str) -> Result<Option<HashSet<String>>, CatalogError> {
        manifest_paths(self.catalog_dir(), pack)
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
    fn pack_sources(&self, pack: &str) -> Result<Option<HashSet<String>>, CatalogError> {
        match self.cfg.catalog.as_deref() {
            Some(c) => manifest_paths(c, pack),
            None => Ok(None),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Project root, paths, layout
// ---------------------------------------------------------------------------------------------

/// [`hash_file`] whose I/O errors name the file.
fn hash_at(root: &Path, target: &Path) -> Result<Option<BlobHash>, CatalogError> {
    hash_file(target).map_err(|e| match e {
        CoreError::Io(io) => io_at(root, target, io),
        other => map_core(other),
    })
}

/// An I/O error that names the path it failed on (project-relative where possible), keeping its
/// kind: "Permission denied" alone does not say where.
fn io_at(root: &Path, path: &Path, e: std::io::Error) -> CatalogError {
    let shown = path
        .strip_prefix(root)
        .unwrap_or(path)
        .display()
        .to_string();
    let shown = if shown.is_empty() { ".".into() } else { shown };
    CatalogError::Io(std::io::Error::new(e.kind(), format!("{shown}: {e}")))
}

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
    walk_dir_t(root, rel, create, &mut Vec::new())
}

/// [`walk_dir`] that also records every folder it created, so a failed run can remove the ones
/// it left empty.
fn walk_dir_t(
    root: &Path,
    rel: &RelPath,
    create: bool,
    created: &mut Vec<PathBuf>,
) -> Result<PathBuf, CatalogError> {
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
                    match fs::create_dir(&cur) {
                        Ok(()) => created.push(cur.clone()),
                        Err(e) => {
                            if !cur.is_dir() {
                                return Err(io_at(root, &cur, e));
                            }
                        }
                    }
                } else {
                    missing = true;
                }
            }
            Err(e) => return Err(io_at(root, &cur, e)),
        }
    }
    if !missing {
        let canon = cur.canonicalize().map_err(|e| io_at(root, &cur, e))?;
        check_canonical(root, &canon, rel)?;
    }
    Ok(cur)
}

/// The canonical form of a folder must lie inside the project and have no `.git` or `.godot`
/// component below the root (M1): canonicalization resolves Windows 8.3 short names such as
/// `GIT~1`, so a differently spelled path to those folders is caught here.
fn check_canonical(root: &Path, canon: &Path, rel: &RelPath) -> Result<(), CatalogError> {
    let Ok(below) = canon.strip_prefix(root) else {
        return Err(CatalogError::Denied(format!(
            "{} resolves outside the project",
            rel.as_str()
        )));
    };
    for c in below.components() {
        if let std::path::Component::Normal(n) = c {
            let l = n.to_string_lossy().to_lowercase();
            if l == ".git" || l == ".godot" {
                return Err(CatalogError::Denied(format!(
                    "{} resolves into {l}: assets are never written into .git or .godot",
                    rel.as_str()
                )));
            }
        }
    }
    Ok(())
}

/// Exclusive lock on `<project>/.assetarium/lock`, held from planning to the last write (M3).
struct ProjectLock {
    _file: fs::File,
}

fn lock_project(root: &Path) -> Result<ProjectLock, CatalogError> {
    let state = RelPath::parse(".assetarium").expect("valid");
    let dir = walk_dir(root, &state, true)?;
    let file = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(dir.join("lock"))
        .map_err(|e| io_at(root, &dir.join("lock"), e))?;
    let deadline = Instant::now() + asset_core::lock::DEFAULT_WAIT;
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(ProjectLock { _file: file }),
            Err(TryLockError::WouldBlock) => {
                if Instant::now() >= deadline {
                    return Err(CatalogError::Denied(
                        "project is locked by another writer (a sync or import is running in this project); try again in a moment"
                            .into(),
                    ));
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(TryLockError::Error(e)) => return Err(io_at(root, &dir.join("lock"), e)),
        }
    }
}

/// The file path for project-relative `dest`: its folder is walked (and created with `create`)
/// safely; the file itself must not be a link or a folder.
fn file_target(root: &Path, dest: &RelPath, create: bool) -> Result<PathBuf, CatalogError> {
    file_target_t(root, dest, create, &mut Vec::new())
}

fn file_target_t(
    root: &Path,
    dest: &RelPath,
    create: bool,
    created: &mut Vec<PathBuf>,
) -> Result<PathBuf, CatalogError> {
    let (dir, name) = match dest.as_str().rsplit_once('/') {
        Some((d, n)) => (Some(d), n),
        None => (None, dest.as_str()),
    };
    let base = match dir {
        Some(d) => {
            let rel = RelPath::parse(d).map_err(|e| map_core(CoreError::Path(e)))?;
            walk_dir_t(root, &rel, create, created)?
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

/// The `.gitignore` lines the lock requires; `None` only with `commit_assets = true`. While
/// assets are not committed the block is always there (C1), even for an empty lock.
fn required_gitignore(cfg: &AssetsToml, lock: &LockFile) -> Option<Vec<String>> {
    if cfg.project.commit_assets {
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
    for d in &dests {
        if let Some(why) = forbidden_name(d) {
            return Err(CatalogError::Invalid(why));
        }
    }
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
            if let Some(why) = forbidden_name(&f.dest) {
                return Err(CatalogError::Denied(why).into());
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
    label: &str,
    want: &BlobHash,
    prev: Option<&BlobHash>,
) -> Result<Copied, CatalogError> {
    copy_verified_inner(src, target, want, prev).map_err(|e| match e {
        CatalogError::Io(io) => {
            CatalogError::Io(std::io::Error::new(io.kind(), format!("{label}: {io}")))
        }
        other => other,
    })
}

fn copy_verified_inner(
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
    selector: &'a str,
    restored: bool,
    prev: Option<BlobHash>,
    write: bool,
    /// Outside an import's scope: not checked, not copied.
    inert: bool,
}

/// Which existing files with other content may be replaced.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Overwrite {
    No,
    All,
    /// Only files of these selectors (an import replaces what it asked for, nothing else).
    Only(BTreeSet<String>),
}

impl Overwrite {
    fn allows(&self, selector: &str) -> bool {
        match self {
            Overwrite::No => false,
            Overwrite::All => true,
            Overwrite::Only(s) => s.contains(selector),
        }
    }
}

struct ApplyOpts {
    dry_run: bool,
    overwrite: Overwrite,
    /// Run the deletion pass (`sync` only; an import never deletes). A sync also restores
    /// everything else when one file was edited by hand, then reports it (exit 5); an import
    /// refuses before writing anything.
    deletions: bool,
    /// An import: only the assets asked for are written, replaced or deleted; every other entry
    /// is left exactly as it is on disk. `None` for `sync`.
    scope: Option<BTreeSet<String>>,
}

/// Add what a failed run did to the error text: written, rolled back, left alone.
fn annotate(e: SyncError, note: &str) -> SyncError {
    if note.is_empty() {
        return e;
    }
    match e {
        SyncError::OutOfDate(m) => SyncError::OutOfDate(format!("{m}{note}")),
        SyncError::Catalog(c) => SyncError::Catalog(match c {
            CatalogError::Denied(m) => CatalogError::Denied(format!("{m}{note}")),
            CatalogError::Conflict(m) => CatalogError::Conflict(format!("{m}{note}")),
            CatalogError::NotFound(m) => CatalogError::NotFound(format!("{m}{note}")),
            CatalogError::Invalid(m) => CatalogError::Invalid(format!("{m}{note}")),
            CatalogError::Unavailable(m) => CatalogError::Unavailable(format!("{m}{note}")),
            other => CatalogError::Core(CoreError::Other(format!("{other}{note}"))),
        }),
    }
}

/// Does `dir` (project-relative, a block line naming a folder) still hold any file that is not
/// about to be deleted? Bounded walk.
fn dir_has_files(root: &Path, rel: &str, exclude: &BTreeSet<String>) -> bool {
    let mut stack = vec![(root.join(rel), rel.to_owned())];
    let mut seen = 0usize;
    while let Some((p, r)) = stack.pop() {
        let Ok(rd) = fs::read_dir(&p) else { continue };
        for e in rd.flatten() {
            seen += 1;
            if seen > 20_000 {
                return true;
            }
            let name = e.file_name().to_string_lossy().into_owned();
            let rr = format!("{r}/{name}");
            match e.file_type() {
                Ok(t) if t.is_dir() => stack.push((e.path(), rr)),
                _ => {
                    if !exclude.contains(&rr) {
                        return true;
                    }
                }
            }
        }
    }
    false
}

/// Lines of the current block that are not required any more but still name something on disk
/// (a kept file, an old vendor folder with files in it): they stay, so nothing sync ever wrote
/// becomes visible to git (C1).
fn preserved_lines(
    root: &Path,
    required: &[String],
    exclude: &BTreeSet<String>,
) -> Result<Vec<String>, CatalogError> {
    let text = crate::project::toml::read_text(&root.join(gitignore::FILE))?.unwrap_or_default();
    let Some(have) = gitignore::find_block(&text)? else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for line in have {
        if required.contains(&line) {
            continue;
        }
        let Some((path, is_dir)) = gitignore::unescape_line(&line) else {
            continue;
        };
        if RelPath::parse(&path).is_err() {
            continue;
        }
        let alive = if is_dir {
            dir_has_files(root, &path, exclude)
        } else {
            !exclude.contains(&path) && fs::symlink_metadata(root.join(&path)).is_ok()
        };
        if alive {
            out.push(line);
        }
    }
    Ok(out)
}

fn apply(
    source: &dyn Source,
    ctx: &Ctx,
    plan: &Plan,
    o: &ApplyOpts,
    after_files: &mut dyn FnMut() -> Result<(), CatalogError>,
) -> Result<SyncResult, SyncError> {
    let root = &ctx.root;
    let cfg = &ctx.config;
    let dry_run = o.dry_run;
    let mut result = SyncResult {
        skipped: plan.skipped.clone(),
        dry_run,
        ..SyncResult::default()
    };

    // Pre-pass: nothing is written until every destination and source has been checked.
    let mut jobs: BTreeMap<String, Job> = BTreeMap::new();
    for a in &plan.lock.assets {
        let restored = plan.restored.contains(&a.id);
        let inert = o
            .scope
            .as_ref()
            .is_some_and(|s| restored && !s.contains(&a.selector));
        for f in &a.files {
            let job = Job {
                file: f,
                pack: &a.pack,
                selector: &a.selector,
                restored,
                prev: None,
                write: false,
                inert,
            };
            match jobs.entry(f.dest.key()) {
                std::collections::btree_map::Entry::Vacant(v) => {
                    v.insert(job);
                }
                // A file shared with an asset the import asked for belongs to the import.
                std::collections::btree_map::Entry::Occupied(mut v) => {
                    if v.get().inert && !inert {
                        v.insert(job);
                    }
                }
            }
        }
    }
    let old_by_key: BTreeMap<String, &BlobHash> = ctx
        .lock
        .assets
        .iter()
        .flat_map(|a| a.files.iter())
        .map(|f| (f.dest.key(), &f.h))
        .collect();
    let mut edited: Vec<String> = Vec::new();
    for job in jobs.values_mut() {
        if job.inert {
            continue;
        }
        let target = file_target(root, &job.file.dest, false)?;
        job.prev = hash_at(root, &target)?;
        match &job.prev {
            Some(h) if *h == job.file.h => {}
            Some(h) => {
                let ours = old_by_key
                    .get(&job.file.dest.key())
                    .is_some_and(|o| *o == h);
                if !ours && !o.overwrite.allows(job.selector) {
                    if !o.deletions {
                        let how = match &o.overwrite {
                            Overwrite::No => "move it away or pass overwrite (overwrite covers only the assets you import)".to_owned(),
                            _ => format!(
                                "overwrite covers only the assets you asked to import, and this file is part of {}; move it away",
                                job.selector
                            ),
                        };
                        return Err(CatalogError::Conflict(format!(
                            "dest_exists: {} exists with different content that Assetarium did not write; {how}",
                            job.file.dest.as_str()
                        ))
                        .into());
                    }
                    edited.push(job.file.dest.as_str().to_owned());
                    continue;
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

    // Files of the old lock that the new lock no longer names: delete the ones sync wrote and
    // can still prove (hash unchanged, source in the pack's manifests); keep the rest, ignored.
    let keep: BTreeSet<String> = jobs.keys().cloned().collect();
    let in_scope = |sel: &str| o.scope.as_ref().is_none_or(|s| s.contains(sel));
    // (file, pack, whether this run may delete it)
    let mut gone: BTreeMap<String, (&LockFileEntry, &str, bool)> = BTreeMap::new();
    for pass_scoped in [true, false] {
        for a in &ctx.lock.assets {
            if in_scope(&a.selector) != pass_scoped {
                continue;
            }
            for f in &a.files {
                let key = f.dest.key();
                if !keep.contains(&key) {
                    gone.entry(key).or_insert((f, a.pack.as_str(), pass_scoped));
                }
            }
        }
    }
    let mut manifests: HashMap<String, Option<HashSet<String>>> = HashMap::new();
    let mut to_delete: Vec<(PathBuf, &LockFileEntry)> = Vec::new();
    let mut kept_files: Vec<&RelPath> = Vec::new();
    for (f, pack, mine) in gone.values() {
        let kept = |result: &mut SyncResult, why: &str| {
            result.kept.push(KeptFile {
                dest: f.dest.as_str().to_owned(),
                reason: why.to_owned(),
            });
        };
        let target = match file_target(root, &f.dest, false) {
            Ok(t) => t,
            Err(e) => {
                kept(&mut result, &e.to_string());
                kept_files.push(&f.dest);
                continue;
            }
        };
        match hash_at(root, &target)? {
            None => {}
            Some(h) if h == f.h => {
                if !*mine {
                    kept(
                        &mut result,
                        "belonged to an entry this import was not asked about; an import only removes files of the assets it imports. Remove it by hand",
                    );
                    kept_files.push(&f.dest);
                } else if forbidden_name(&f.dest).is_some() {
                    kept(&mut result, "a project or tool file name; never deleted");
                    kept_files.push(&f.dest);
                } else {
                    if !manifests.contains_key(*pack) {
                        manifests.insert((*pack).to_owned(), source.pack_sources(pack)?);
                    }
                    match &manifests[*pack] {
                        Some(set) if set.contains(f.src.as_str()) => to_delete.push((target, f)),
                        Some(_) => {
                            kept(
                                &mut result,
                                "its source is not in the pack's manifests; left in place",
                            );
                            kept_files.push(&f.dest);
                        }
                        None => {
                            kept(&mut result, "cannot confirm its source in the pack (catalog not readable here); left in place");
                            kept_files.push(&f.dest);
                        }
                    }
                }
            }
            Some(_) => {
                kept(&mut result, "edited since sync wrote it; left in place");
                kept_files.push(&f.dest);
            }
        }
    }

    // The managed block first, so no asset byte exists without being excluded. It names the
    // vendor folder, every locked file, every kept file and what earlier runs left listed.
    let mut required = required_gitignore(cfg, &plan.lock);
    if let Some(lines) = required.as_mut() {
        let extra = gitignore::expected_lines(&cfg.project.vendor_dir, kept_files.iter().copied());
        let exclude: BTreeSet<String> = to_delete
            .iter()
            .map(|(_, f)| f.dest.as_str().to_owned())
            .collect();
        for l in extra {
            if !lines.contains(&l) {
                lines.push(l);
            }
        }
        let keepers = preserved_lines(root, lines, &exclude)?;
        lines.extend(keepers);
    }
    if !dry_run {
        gitignore::update_file(root, required.as_deref())?;
    }

    // Long paths (§14 #10).
    let root_len = root.display().to_string().chars().count();
    let long: Vec<&LockFileEntry> = plan
        .lock
        .assets
        .iter()
        .flat_map(|a| a.files.iter())
        .filter(|f| root_len + 1 + f.dest.as_str().chars().count() > LONG_PATH_CHARS)
        .collect();
    if let Some(worst) = long.iter().max_by_key(|f| f.dest.as_str().chars().count()) {
        result.warnings.push(format!(
            "{} file(s) have paths over {LONG_PATH_CHARS} characters (longest: {}); Godot and Windows tools may fail on them. Use `dest` for shorter paths",
            long.len(),
            worst.dest.as_str()
        ));
    }

    // Copy, then assets.toml (import) and the lock. A failure removes the files this run created.
    let mut created: Vec<PathBuf> = Vec::new();
    let mut created_dirs: Vec<PathBuf> = Vec::new();
    let mut replaced: Vec<String> = Vec::new();
    let copy = (|| -> Result<(), SyncError> {
        for job in jobs.values() {
            if !job.write {
                continue;
            }
            if !dry_run {
                let target = file_target_t(root, &job.file.dest, true, &mut created_dirs)?;
                let src = source
                    .locate(job.pack, &job.file.src)?
                    .ok_or_else(|| CatalogError::NotFound(job.file.src.as_str().to_owned()))?;
                match copy_verified(
                    &src,
                    &target,
                    job.file.dest.as_str(),
                    &job.file.h,
                    job.prev.as_ref(),
                )? {
                    Copied::Done => {
                        if job.prev.is_none() {
                            created.push(target);
                        } else {
                            replaced.push(job.file.dest.as_str().to_owned());
                        }
                    }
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
        if !dry_run {
            after_files()?;
        }
        let text = plan.lock.render();
        let changed = ctx.lock_hash != Some(BlobHash::of(text.as_bytes()));
        if changed && !dry_run {
            plan.lock.write(&root.join(LOCK_FILE), ctx.lock_hash)?;
        }
        result.lock_updated = changed;
        Ok(())
    })();
    if let Err(e) = copy {
        let mut removed = Vec::new();
        for p in &created {
            if fs::remove_file(p).is_ok() {
                removed.push(p.strip_prefix(root).unwrap_or(p).display().to_string());
            }
        }
        // Folders this run made and the rollback left empty go too (never any other folder).
        for d in created_dirs.iter().rev() {
            let _ = fs::remove_dir(d);
        }
        let mut note = String::new();
        if !result.written.is_empty() {
            note.push_str(&format!(
                "; this run had written: {}",
                result
                    .written
                    .iter()
                    .map(|w| w.dest.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        if !removed.is_empty() {
            note.push_str(&format!("; rolled back (removed): {}", removed.join(", ")));
        }
        if !replaced.is_empty() {
            note.push_str(&format!(
                "; replaced and left as the new version: {}",
                replaced.join(", ")
            ));
        }
        return Err(annotate(e, &note));
    }

    // Deletions.
    for (target, f) in &to_delete {
        if !dry_run {
            fs::remove_file(target).map_err(|e| io_at(root, target, e))?;
            prune_empty_dirs(root, &f.dest);
        }
        result.removed.push(f.dest.as_str().to_owned());
    }
    if !edited.is_empty() {
        // Everything else was restored; the edited files were left as they are.
        return Err(CatalogError::Conflict(format!(
            "dest_exists: {} exist(s) with content Assetarium did not write: {}. Everything else was restored ({} file(s) written). \
             Move the file(s) away, or run `assetarium-cli import <id> --overwrite` to replace them",
            edited.len(),
            edited.join(", "),
            result.written.len()
        ))
        .into());
    }
    Ok(result)
}

/// Remove folders left empty after a delete: climbs from the file's folder while it is empty,
/// never the project root and never `.assetarium`.
fn prune_empty_dirs(root: &Path, dest: &RelPath) {
    let mut cur = dest.as_str();
    while let Some((parent, _)) = cur.rsplit_once('/') {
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
    let root = canonical_dir(&opts.project)?;
    // Held from planning to the last write (M3); a dry run writes nothing and takes none.
    let _lock = if opts.dry_run {
        None
    } else {
        atoml::read(&root.join(TOML_FILE))?;
        Some(lock_project(&root)?)
    };
    let ctx = open_ctx(&root)?;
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
        &ApplyOpts {
            dry_run: opts.dry_run,
            overwrite: if opts.overwrite {
                Overwrite::All
            } else {
                Overwrite::No
            },
            deletions: true,
            scope: None,
        },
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
    let (git, not_ignored, tracked) = if required.is_none() {
        ("not_applicable".to_owned(), Vec::new(), Vec::new())
    } else {
        let mut on_disk: Vec<String> = Vec::new();
        let mut seen = BTreeSet::new();
        for a in &ctx.lock.assets {
            for f in &a.files {
                if seen.insert(f.dest.key())
                    && fs::symlink_metadata(ctx.root.join(f.dest.as_str())).is_ok()
                {
                    on_disk.push(f.dest.as_str().to_owned());
                }
            }
        }
        git_check(&ctx.root, &on_disk)
    };
    let ok = unlocked.is_empty()
        && stale.is_empty()
        && missing.is_empty()
        && modified.is_empty()
        && gi == gitignore::Status::Ok
        && not_ignored.is_empty()
        && tracked.is_empty();
    Ok(SyncCheck {
        ok,
        unlocked,
        stale,
        missing,
        modified,
        gitignore: gi.as_str().to_owned(),
        git,
        not_ignored,
        tracked,
    })
}

/// Run `git` (never through a shell) in `root` with `args`, feeding `input` on stdin. `None`
/// when git cannot be started.
fn run_git(root: &Path, args: &[&str], input: Option<Vec<u8>>) -> Option<std::process::Output> {
    use std::process::{Command, Stdio};
    let mut child = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .ok()?;
    // Feed stdin from a thread so a long list cannot deadlock against git's output.
    let writer = input.and_then(|bytes| {
        child.stdin.take().map(|mut si| {
            std::thread::spawn(move || {
                let _ = si.write_all(&bytes);
            })
        })
    });
    let out = child.wait_with_output().ok();
    if let Some(w) = writer {
        let _ = w.join();
    }
    out
}

/// What git itself says about the locked files that exist on disk: `(git, notIgnored, tracked)`.
/// One `git check-ignore -z --stdin` and one `git ls-files -z` cover every file. Without git on
/// PATH, or outside a work tree, the text check of the managed block is all there is.
fn git_check(root: &Path, files: &[String]) -> (String, Vec<String>, Vec<String>) {
    let none = |s: &str| (s.to_owned(), Vec::new(), Vec::new());
    let Some(probe) = run_git(root, &["rev-parse", "--is-inside-work-tree"], None) else {
        return none("unavailable");
    };
    if !probe.status.success() {
        let err = String::from_utf8_lossy(&probe.stderr).to_lowercase();
        return none(if err.contains("not a git repository") {
            "not_a_repository"
        } else {
            "unavailable"
        });
    }
    if String::from_utf8_lossy(&probe.stdout).trim() != "true" {
        return none("not_a_repository");
    }
    if files.is_empty() {
        return none("checked");
    }
    let mut input = Vec::new();
    for f in files {
        input.extend_from_slice(f.as_bytes());
        input.push(0);
    }
    let split = |b: &[u8]| -> BTreeSet<String> {
        b.split(|c| *c == 0)
            .filter(|p| !p.is_empty())
            .map(|p| String::from_utf8_lossy(p).into_owned())
            .collect()
    };
    // Exit 0: some ignored, 1: none ignored, anything else: git could not answer.
    let Some(ign) = run_git(root, &["check-ignore", "-z", "--stdin"], Some(input)) else {
        return none("unavailable");
    };
    if !matches!(ign.status.code(), Some(0 | 1)) {
        return none("unavailable");
    }
    let ignored = split(&ign.stdout);
    let Some(ls) = run_git(root, &["ls-files", "-z"], None) else {
        return none("unavailable");
    };
    if !ls.status.success() {
        return none("unavailable");
    }
    let listed = split(&ls.stdout);
    let tracked: Vec<String> = files
        .iter()
        .filter(|f| listed.contains(*f))
        .cloned()
        .collect();
    // A tracked file is reported once, as tracked: git does not apply ignore rules to it.
    let not_ignored: Vec<String> = files
        .iter()
        .filter(|f| !ignored.contains(*f) && !listed.contains(*f))
        .cloned()
        .collect();
    ("checked".to_owned(), not_ignored, tracked)
}

fn import_impl(
    source: &dyn Source,
    scope: Option<&[PathBuf]>,
    max_files: Option<usize>,
    req: &ImportRequest,
) -> Result<SyncResult, SyncError> {
    if !Path::new(&req.project).is_absolute() {
        return Err(CatalogError::Invalid(format!(
            "project must be an absolute path, got {:?}",
            req.project
        ))
        .into());
    }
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

    atoml::read(&root.join(TOML_FILE))?; // no assets.toml: refuse before creating anything
    let _lock = lock_project(&root)?;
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
        let per: Vec<(&str, usize)> = plan
            .lock
            .assets
            .iter()
            .filter(|a| accepted.iter().any(|e| e.selector == a.selector))
            .map(|a| (a.selector.as_str(), a.files.len()))
            .collect();
        if let Some((sel, n)) = per.iter().find(|(_, n)| *n > max) {
            return Err(CatalogError::Invalid(format!(
                "{sel} alone has {n} files; import_assets handles at most {max} files per call, so this asset cannot be imported through it (use `assetarium-cli import`)"
            ))
            .into());
        }
        let n: usize = per.iter().map(|(_, n)| n).sum();
        if n > max {
            return Err(CatalogError::Invalid(format!(
                "this call would copy {n} files in total; at most {max} per call, import fewer assets at a time"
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
    // `overwrite` covers only the assets asked for; an import never deletes.
    let overwrite = if req.overwrite {
        Overwrite::Only(accepted.iter().map(|e| e.selector.clone()).collect())
    } else {
        Overwrite::No
    };
    apply(
        source,
        &ctx,
        &plan,
        &ApplyOpts {
            dry_run: false,
            overwrite,
            deletions: false,
            scope: Some(accepted.iter().map(|e| e.selector.clone()).collect()),
        },
        &mut || atoml::upsert(&toml_path, &accepted).map(|_| ()),
    )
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
