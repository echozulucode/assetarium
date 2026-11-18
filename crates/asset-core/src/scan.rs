//! Scanner: walk, stat, hash; unindexable/unreadable/skipped_link/nested_repo. Owner: WP-12. Contract: implementation-plan §5.1 (scan).
//!
//! Asset files are untrusted input: they are opened read-only, never followed through links, and
//! their names reach the index only through [`RelPath`].

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs::{self, File, Metadata};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::{Instant, UNIX_EPOCH};

use globset::{Glob, GlobSet, GlobSetBuilder};
use rayon::prelude::*;
use sha2::{Digest, Sha256};
use unicode_normalization::UnicodeNormalization;
use walkdir::WalkDir;

use crate::clock::Clock;
use crate::error::CoreError;
use crate::manifest::Manifest;
use crate::relpath::RelPath;
use crate::types::{BlobHash, Sha256Hash};

const READ_BUF: usize = 256 * 1024;

#[derive(Clone, Debug, Default)]
pub struct ScanOptions {
    /// Also compute SHA-256 (`pack.yaml` `hashes` contains `sha256`).
    pub sha256: bool,
    /// `pack.yaml` `ignore` globs on the pack-relative path, added to the built-in list.
    pub ignore: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScannedFile {
    pub path: RelPath,
    /// Bytes actually read.
    pub size: u64,
    /// Modification time from the stat taken before the read, ns since the epoch.
    pub mtime_ns: i64,
    pub blake3: BlobHash,
    pub sha256: Option<Sha256Hash>,
}

/// A skipped entry. `path` is the relative path with `/` separators, lossy for non-UTF-8 names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Skipped {
    pub path: String,
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyCollision {
    pub key: String,
    /// First in path order: owns the key.
    pub owner: RelPath,
    pub other: RelPath,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum WarningKind {
    NonNfcName,
}

impl WarningKind {
    pub fn as_str(self) -> &'static str {
        match self {
            WarningKind::NonNfcName => "non_nfc_name",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ScanWarning {
    /// For `non_nfc_name`: the shortest path prefix whose last segment is not NFC (one per prefix).
    pub path: String,
    pub kind: WarningKind,
}

#[derive(Clone, Debug, Default)]
pub struct ScanResult {
    /// Hashed files in path order (byte order of the stored path).
    pub files: Vec<ScannedFile>,
    /// Files matching a built-in or `pack.yaml` ignore: counted, not listed.
    pub ignored: usize,
    pub skipped_links: Vec<String>,
    pub nested_repos: Vec<String>,
    /// Entries (files, or a directory with its whole subtree) that cannot be a `RelPath` or are not regular files.
    pub unindexable: Vec<Skipped>,
    /// I/O errors. Any of these blocks `Manifest::write`.
    pub unreadable: Vec<Skipped>,
    pub key_collisions: Vec<KeyCollision>,
    pub warnings: Vec<ScanWarning>,
    pub scanned_at: String,
}

impl ScanResult {
    pub fn total_bytes(&self) -> u64 {
        self.files.iter().map(|f| f.size).sum()
    }
}

struct Candidate {
    rel: RelPath,
    abs: PathBuf,
    size: u64,
    mtime_ns: i64,
}

#[derive(Default)]
struct Walked {
    candidates: Vec<Candidate>,
    ignored: usize,
    skipped_links: Vec<String>,
    nested_repos: Vec<String>,
    unindexable: Vec<Skipped>,
    unreadable: Vec<Skipped>,
}

struct IgnoreSet {
    user: GlobSet,
}

impl IgnoreSet {
    fn new(globs: &[String]) -> Result<Self, CoreError> {
        let mut b = GlobSetBuilder::new();
        for g in globs {
            let glob = Glob::new(g)
                .map_err(|e| CoreError::Invalid(format!("bad ignore glob {g:?}: {e}")))?;
            b.add(glob);
        }
        let user = b
            .build()
            .map_err(|e| CoreError::Invalid(format!("bad ignore globs: {e}")))?;
        Ok(Self { user })
    }

    /// Built-ins (§4.2): `Thumbs.db`, `desktop.ini`, `.DS_Store`, `__MACOSX/**`, `*.tmp`, `~$*`, `.git/**`.
    /// `Thumbs.db` and `desktop.ini` match ASCII case-insensitively (Windows origin); the rest exactly.
    fn is_ignored(&self, rel: &RelPath) -> bool {
        let s = rel.as_str();
        let name = rel.file_name();
        let in_junk_dir = s
            .rsplit_once('/')
            .is_some_and(|(d, _)| d.split('/').any(|d| d == "__MACOSX" || d == ".git"));
        in_junk_dir
            || name.eq_ignore_ascii_case("Thumbs.db")
            || name.eq_ignore_ascii_case("desktop.ini")
            || name == ".DS_Store"
            || name.ends_with(".tmp")
            || name.starts_with("~$")
            || self.user.is_match(s)
    }
}

/// A file's identity on its volume where std exposes it (the inode on Unix; `None` elsewhere, as
/// the NTFS file index is not stable in std). Part of the hash-cache key (WP-33 M1): an extracted
/// archive that keeps size and mtime still gets new IDs.
pub fn file_id(md: &Metadata) -> Option<u64> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Some(md.ino())
    }
    #[cfg(not(unix))]
    {
        let _ = md;
        None
    }
}

/// A stat is "racily clean" when its mtime is zero (unknown) or not at least this long before the
/// moment the hash was recorded: a write in the same clock tick would leave size and mtime equal.
pub const RACY_WINDOW_NS: i64 = 2_000_000_000;

/// True when a hash recorded at `recorded_ns` for a file with `mtime_ns` must not be reused
/// (`recorded_ns` 0 = unknown).
pub fn racily_clean(mtime_ns: i64, recorded_ns: i64) -> bool {
    mtime_ns == 0 || recorded_ns == 0 || mtime_ns >= recorded_ns.saturating_sub(RACY_WINDOW_NS)
}

/// Now, ns since the epoch.
pub fn now_ns() -> i64 {
    std::time::SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .map_or(0, |d| i64::try_from(d.as_nanos()).unwrap_or(i64::MAX))
}

/// Same as [`file_id`] for a path (stat, links not followed).
pub fn file_id_of(abs: &Path) -> Option<u64> {
    fs::symlink_metadata(abs).ok().and_then(|m| file_id(&m))
}

/// Size, mtime and file ID from one stat.
pub fn stat_of(md: &Metadata) -> (u64, i64, Option<u64>) {
    (md.len(), mtime_ns(md), file_id(md))
}

fn mtime_ns(md: &Metadata) -> i64 {
    md.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| i64::try_from(d.as_nanos()).unwrap_or(i64::MAX))
}

/// Only what std reports as a symlink is a link: on Windows that is symlinks and junctions (the
/// name-surrogate reparse tags). Other reparse points (OneDrive and other cloud placeholders, WOF
/// compressed files, deduplicated files) are ordinary files that hydrate on read, so they stay.
fn is_link(ft: fs::FileType) -> bool {
    ft.is_symlink()
}

fn lossy_rel(root: &Path, abs: &Path) -> String {
    let rel = abs.strip_prefix(root).unwrap_or(abs);
    rel.components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

fn walk(root: &Path, ignore: &IgnoreSet) -> Result<Walked, CoreError> {
    match walk_step(root, ignore, None, Walked::default(), None)? {
        (w, None) => Ok(w),
        (_, Some(_)) => Err(CoreError::other("walk paused without a deadline")),
    }
}

fn rel_comps(root: &Path, p: &Path) -> Vec<String> {
    p.strip_prefix(root)
        .unwrap_or(p)
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect()
}

/// Entries between deadline checks (and the least progress a resumed walk makes per call).
const WALK_CHECK_EVERY: usize = 64;

/// The walk, optionally stopping at `deadline` and continuing a paused one. `resume` is the path
/// (components) of the first entry not yet handled: entries before it are skipped without being
/// handled again (a folder that sorts before it is not entered, an ancestor of it is entered but
/// not handled again). Returns the state so far and, when paused, the next entry's components.
fn walk_step(
    root: &Path,
    ignore: &IgnoreSet,
    deadline: Option<Instant>,
    mut w: Walked,
    mut resume: Option<Vec<String>>,
) -> Result<(Walked, Option<Vec<String>>), CoreError> {
    let mut handled = 0usize;
    let md = fs::metadata(root)?;
    if !md.is_dir() {
        return Err(CoreError::Invalid(format!(
            "scan root is not a directory: {}",
            root.display()
        )));
    }
    let mut it = WalkDir::new(root)
        .follow_links(false)
        .sort_by_file_name()
        .into_iter();
    while let Some(next) = it.next() {
        let entry = match next {
            Ok(e) => e,
            Err(e) => {
                if e.depth() == 0 {
                    return Err(CoreError::Io(io::Error::other(e.to_string())));
                }
                let path = e.path().map_or_else(String::new, |p| lossy_rel(root, p));
                w.unreadable.push(Skipped {
                    path,
                    reason: e.to_string(),
                });
                continue;
            }
        };
        if entry.depth() == 0 {
            continue;
        }
        if resume.is_some() || deadline.is_some() {
            let comps = rel_comps(root, entry.path());
            if let Some(r) = &resume {
                if comps.len() < r.len() && r[..comps.len()] == comps[..] {
                    continue; // an ancestor of the resume point: enter it, handled before
                }
                if comps < *r {
                    if entry.file_type().is_dir() {
                        it.skip_current_dir();
                    }
                    continue;
                }
                resume = None;
            }
            if let Some(d) = deadline {
                if handled >= WALK_CHECK_EVERY && Instant::now() >= d {
                    return Ok((w, Some(comps)));
                }
            }
        }
        handled += 1;
        let ft = entry.file_type();
        let md = entry.metadata().ok();
        if is_link(ft) {
            w.skipped_links.push(lossy_rel(root, entry.path()));
            continue;
        }
        let rel = match RelPath::from_fs(root, entry.path()) {
            Ok(r) => r,
            Err(e) => {
                w.unindexable.push(Skipped {
                    path: lossy_rel(root, entry.path()),
                    reason: e.to_string(),
                });
                if ft.is_dir() {
                    it.skip_current_dir();
                }
                continue;
            }
        };
        if ft.is_dir() {
            if entry.file_name() == ".git" {
                // The root's own repository metadata: ignored by the built-in list, counted, not descended.
                w.ignored += WalkDir::new(entry.path())
                    .follow_links(false)
                    .into_iter()
                    .filter_map(Result::ok)
                    .filter(|e| !e.file_type().is_dir())
                    .count();
                it.skip_current_dir();
            } else if fs::symlink_metadata(entry.path().join(".git")).is_ok() {
                w.nested_repos.push(rel.as_str().to_owned());
                it.skip_current_dir();
            }
            continue;
        }
        if !ft.is_file() {
            w.unindexable.push(Skipped {
                path: rel.as_str().to_owned(),
                reason: "not a regular file".to_owned(),
            });
            continue;
        }
        if ignore.is_ignored(&rel) {
            w.ignored += 1;
            continue;
        }
        match md {
            Some(md) => w.candidates.push(Candidate {
                abs: entry.path().to_owned(),
                size: md.len(),
                mtime_ns: mtime_ns(&md),
                rel,
            }),
            None => w.unreadable.push(Skipped {
                path: rel.as_str().to_owned(),
                reason: "cannot stat".to_owned(),
            }),
        }
    }
    Ok((w, None))
}

/// One read of the file feeds every enabled hash.
fn hash_file(
    path: &Path,
    sha: bool,
    buf: &mut [u8],
) -> io::Result<(BlobHash, Option<Sha256Hash>, u64)> {
    hash_file_keep(path, sha, buf, false).map(|(b, s, n, _)| (b, s, n))
}

/// [`hash_file`] that also keeps the first `extract_prefix_len()` bytes when `keep`.
fn hash_file_keep(
    path: &Path,
    sha: bool,
    buf: &mut [u8],
    keep: bool,
) -> io::Result<(BlobHash, Option<Sha256Hash>, u64, Vec<u8>)> {
    let cap = crate::refs::extract_prefix_len();
    let mut prefix: Vec<u8> = Vec::new();
    let mut f = File::open(path)?;
    let mut b3 = blake3::Hasher::new();
    let mut s256 = sha.then(Sha256::new);
    let mut total = 0u64;
    loop {
        let n = match f.read(buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        b3.update(&buf[..n]);
        if let Some(h) = s256.as_mut() {
            h.update(&buf[..n]);
        }
        if keep && prefix.len() < cap {
            let take = (cap - prefix.len()).min(n);
            prefix.extend_from_slice(&buf[..take]);
        }
        total += n as u64;
    }
    Ok((
        BlobHash::from_hasher(b3),
        s256.map(|h| Sha256Hash(h.finalize().into())),
        total,
        prefix,
    ))
}

fn non_nfc_prefixes(rel: &RelPath, out: &mut BTreeSet<String>) {
    let mut prefix = String::new();
    for seg in rel.as_str().split('/') {
        if !prefix.is_empty() {
            prefix.push('/');
        }
        prefix.push_str(seg);
        if !seg.nfc().eq(seg.chars()) {
            out.insert(prefix.clone());
            return;
        }
    }
}

/// Walk `root`, hash every indexable file in parallel, and report everything skipped.
pub fn scan(root: &Path, opts: &ScanOptions, clock: &dyn Clock) -> Result<ScanResult, CoreError> {
    let ignore = IgnoreSet::new(&opts.ignore)?;
    let w = walk(root, &ignore)?;

    let hashed: Vec<Result<ScannedFile, Skipped>> = w
        .candidates
        .par_iter()
        .map_init(
            || vec![0u8; READ_BUF],
            |buf, c| {
                hash_file(&c.abs, opts.sha256, buf)
                    .map(|(b3, s256, n)| ScannedFile {
                        path: c.rel.clone(),
                        size: n,
                        mtime_ns: c.mtime_ns,
                        blake3: b3,
                        sha256: s256,
                    })
                    .map_err(|e| Skipped {
                        path: c.rel.as_str().to_owned(),
                        reason: e.to_string(),
                    })
            },
        )
        .collect();

    let mut r = ScanResult {
        ignored: w.ignored,
        skipped_links: w.skipped_links,
        nested_repos: w.nested_repos,
        unindexable: w.unindexable,
        unreadable: w.unreadable,
        scanned_at: clock.now_utc(),
        ..ScanResult::default()
    };
    for h in hashed {
        match h {
            Ok(f) => r.files.push(f),
            Err(s) => r.unreadable.push(s),
        }
    }
    r.files
        .sort_by(|a, b| a.path.as_str().as_bytes().cmp(b.path.as_str().as_bytes()));
    r.skipped_links.sort();
    r.nested_repos.sort();
    r.unindexable.sort_by(|a, b| a.path.cmp(&b.path));
    r.unreadable.sort_by(|a, b| a.path.cmp(&b.path));

    let mut owners: HashMap<String, &RelPath> = HashMap::new();
    let mut nfc = BTreeSet::new();
    for f in &r.files {
        non_nfc_prefixes(&f.path, &mut nfc);
        let key = f.path.key();
        match owners.get(&key) {
            Some(owner) => r.key_collisions.push(KeyCollision {
                key,
                owner: (*owner).clone(),
                other: f.path.clone(),
            }),
            None => {
                owners.insert(key, &f.path);
            }
        }
    }
    r.warnings = nfc
        .into_iter()
        .map(|path| ScanWarning {
            path,
            kind: WarningKind::NonNfcName,
        })
        .collect();
    Ok(r)
}

// ---------------------------------------------------------------------------------------------
// Primitives for resumable hashing (contract v4 §18.6). Added by the lead in WP-30; `scan` is
// unchanged. Callers that hash in several runs (`pack update --from DIR --budget-secs N`) walk
// once, hash what their cache does not know, then assemble a `ScanResult` with `finish_scan`.
// ---------------------------------------------------------------------------------------------

/// One indexable file found by [`walk_tree`]: stat only, not opened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WalkEntry {
    pub path: RelPath,
    /// Absolute path on this machine. Never stored in a catalog file (I2).
    pub abs: PathBuf,
    pub size: u64,
    pub mtime_ns: i64,
}

/// What [`walk_tree`] found: every field of a [`ScanResult`] except hashes, key collisions and
/// warnings.
#[derive(Clone, Debug, Default)]
pub struct WalkResult {
    /// In path order (byte order of the stored path).
    pub entries: Vec<WalkEntry>,
    pub ignored: usize,
    pub skipped_links: Vec<String>,
    pub nested_repos: Vec<String>,
    pub unindexable: Vec<Skipped>,
    pub unreadable: Vec<Skipped>,
}

/// The walk of [`scan`] without hashing: same ignores, link and nested-repository rules.
pub fn walk_tree(root: &Path, opts: &ScanOptions) -> Result<WalkResult, CoreError> {
    let ignore = IgnoreSet::new(&opts.ignore)?;
    let w = walk(root, &ignore)?;
    let mut entries: Vec<WalkEntry> = w
        .candidates
        .into_iter()
        .map(|c| WalkEntry {
            path: c.rel,
            abs: c.abs,
            size: c.size,
            mtime_ns: c.mtime_ns,
        })
        .collect();
    entries.sort_by(|a, b| a.path.as_str().as_bytes().cmp(b.path.as_str().as_bytes()));
    Ok(WalkResult {
        entries,
        ignored: w.ignored,
        skipped_links: w.skipped_links,
        nested_repos: w.nested_repos,
        unindexable: w.unindexable,
        unreadable: w.unreadable,
    })
}

/// A walk stopped at its deadline: what was found so far (entries in walk order, not sorted) and
/// the components of the next entry to handle.
#[derive(Clone, Debug)]
pub struct WalkProgress {
    pub partial: WalkResult,
    pub cursor: Vec<String>,
}

/// Result of [`walk_tree_until`].
#[derive(Clone, Debug)]
pub enum WalkStep {
    Done(WalkResult),
    Paused(WalkProgress),
}

/// [`walk_tree`] that stops after `deadline` (checked every 64 entries, and only once at least 64
/// entries were handled in this call, so every call makes progress) and continues from a
/// [`WalkProgress`]. Continuing a walk gives the same entries as one uninterrupted walk of an
/// unchanged tree.
pub fn walk_tree_until(
    root: &Path,
    opts: &ScanOptions,
    deadline: Option<Instant>,
    resume: Option<WalkProgress>,
) -> Result<WalkStep, CoreError> {
    let ignore = IgnoreSet::new(&opts.ignore)?;
    let (start, cursor) = match resume {
        Some(p) => (
            Walked {
                candidates: p
                    .partial
                    .entries
                    .into_iter()
                    .map(|e| Candidate {
                        rel: e.path,
                        abs: e.abs,
                        size: e.size,
                        mtime_ns: e.mtime_ns,
                    })
                    .collect(),
                ignored: p.partial.ignored,
                skipped_links: p.partial.skipped_links,
                nested_repos: p.partial.nested_repos,
                unindexable: p.partial.unindexable,
                unreadable: p.partial.unreadable,
            },
            Some(p.cursor),
        ),
        None => (Walked::default(), None),
    };
    let (w, next) = walk_step(root, &ignore, deadline, start, cursor)?;
    let mut entries: Vec<WalkEntry> = w
        .candidates
        .into_iter()
        .map(|c| WalkEntry {
            path: c.rel,
            abs: c.abs,
            size: c.size,
            mtime_ns: c.mtime_ns,
        })
        .collect();
    let mut result = WalkResult {
        entries: Vec::new(),
        ignored: w.ignored,
        skipped_links: w.skipped_links,
        nested_repos: w.nested_repos,
        unindexable: w.unindexable,
        unreadable: w.unreadable,
    };
    match next {
        Some(cursor) => {
            result.entries = entries;
            Ok(WalkStep::Paused(WalkProgress {
                partial: result,
                cursor,
            }))
        }
        None => {
            entries.sort_by(|a, b| a.path.as_str().as_bytes().cmp(b.path.as_str().as_bytes()));
            result.entries = entries;
            Ok(WalkStep::Done(result))
        }
    }
}

/// The hashes of one file and, when asked and the file is reference-bearing, its parsed references.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HashedPath {
    /// Bytes actually hashed.
    pub size: u64,
    /// Modification time from the stat taken before the read, ns since the epoch.
    pub mtime_ns: i64,
    pub blake3: BlobHash,
    pub sha256: Option<Sha256Hash>,
    /// File ID from the stat taken before the read, where available.
    pub file_id: Option<u64>,
    /// `Some` only when `extract_refs` and the extension is `.gltf`, `.glb`, `.obj` or `.mtl`.
    pub refs: Option<crate::refs::RefsResult>,
}

/// Hash `abs` (one read feeds both hashers, as in [`scan`]) and, if `extract_refs`, parse its
/// references from a bounded second read (`refs::read_for_extract`). The file is stat'ed before
/// and after; a different size or mtime is an error (the file changed while being read).
pub fn hash_path(
    abs: &Path,
    rel: &RelPath,
    sha256: bool,
    extract_refs: bool,
) -> io::Result<HashedPath> {
    let before = fs::metadata(abs)?;
    let mut buf = vec![0u8; READ_BUF];
    // One read feeds the hashers and, for a reference-bearing file, a bounded copy of its first
    // bytes: the references are parsed from the very bytes the hashes cover (WP-33 H1).
    let keep = extract_refs
        && rel
            .ext_lower()
            .is_some_and(|e| crate::refs::is_ref_bearing_ext(&e));
    let (blake3, sha, size, prefix) = hash_file_keep(abs, sha256, &mut buf, keep)?;
    let refs = keep
        .then(|| crate::refs::extract(rel, crate::refs::extract_bytes_from_prefix(rel, &prefix)));
    let after = fs::metadata(abs)?;
    if before.len() != after.len() || mtime_ns(&before) != mtime_ns(&after) || size != after.len() {
        return Err(io::Error::other("file changed while it was being read"));
    }
    Ok(HashedPath {
        size,
        mtime_ns: mtime_ns(&before),
        blake3,
        sha256: sha,
        file_id: file_id(&before),
        refs,
    })
}

/// Assemble a [`ScanResult`] from a walk and the files hashed for it, exactly as [`scan`] does:
/// files sorted in path order, key collisions and `non_nfc_name` warnings computed. `unreadable`
/// adds read errors met while hashing to the walk's own.
pub fn finish_scan(
    walk: WalkResult,
    files: Vec<ScannedFile>,
    unreadable: Vec<Skipped>,
    clock: &dyn Clock,
) -> ScanResult {
    let mut r = ScanResult {
        files,
        ignored: walk.ignored,
        skipped_links: walk.skipped_links,
        nested_repos: walk.nested_repos,
        unindexable: walk.unindexable,
        unreadable: walk.unreadable,
        scanned_at: clock.now_utc(),
        ..ScanResult::default()
    };
    r.unreadable.extend(unreadable);
    r.files
        .sort_by(|a, b| a.path.as_str().as_bytes().cmp(b.path.as_str().as_bytes()));
    r.skipped_links.sort();
    r.nested_repos.sort();
    r.unindexable.sort_by(|a, b| a.path.cmp(&b.path));
    r.unreadable.sort_by(|a, b| a.path.cmp(&b.path));
    let mut owners: HashMap<String, &RelPath> = HashMap::new();
    let mut nfc = BTreeSet::new();
    for f in &r.files {
        non_nfc_prefixes(&f.path, &mut nfc);
        let key = f.path.key();
        match owners.get(&key) {
            Some(owner) => r.key_collisions.push(KeyCollision {
                key,
                owner: (*owner).clone(),
                other: f.path.clone(),
            }),
            None => {
                owners.insert(key, &f.path);
            }
        }
    }
    r.warnings = nfc
        .into_iter()
        .map(|path| ScanWarning {
            path,
            kind: WarningKind::NonNfcName,
        })
        .collect();
    r
}

/// Size and mtime remembered from an earlier scan, so a later check can be stat-only.
#[derive(Clone, Debug, Default)]
pub struct StatCache {
    entries: BTreeMap<RelPath, (u64, i64)>,
}

impl StatCache {
    pub fn from_scan(scan: &ScanResult) -> Self {
        Self {
            entries: scan
                .files
                .iter()
                .map(|f| (f.path.clone(), (f.size, f.mtime_ns)))
                .collect(),
        }
    }
    pub fn len(&self) -> usize {
        self.entries.len()
    }
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Drift {
    /// In the manifest, not on disk.
    pub missing: Vec<RelPath>,
    /// Size differs from the manifest, or size/mtime differs from the cache entry.
    pub changed: Vec<RelPath>,
    /// On disk (after ignores), not in the manifest.
    pub extra: Vec<RelPath>,
}

impl Drift {
    pub fn is_clean(&self) -> bool {
        self.missing.is_empty() && self.changed.is_empty() && self.extra.is_empty()
    }
}

/// Stat-only comparison of the tree against a manifest; no file is opened.
pub fn drift(
    root: &Path,
    manifest: &Manifest,
    cache: Option<&StatCache>,
    opts: &ScanOptions,
) -> Result<Drift, CoreError> {
    let ignore = IgnoreSet::new(&opts.ignore)?;
    let w = walk(root, &ignore)?;
    let on_disk: BTreeMap<&RelPath, &Candidate> =
        w.candidates.iter().map(|c| (&c.rel, c)).collect();
    let mut d = Drift::default();
    let mut listed: BTreeSet<&RelPath> = BTreeSet::new();
    for e in &manifest.entries {
        listed.insert(&e.path);
        match on_disk.get(&e.path) {
            None => d.missing.push(e.path.clone()),
            Some(c) => {
                let cache_differs = cache
                    .and_then(|k| k.entries.get(&e.path))
                    .is_some_and(|&(s, m)| s != c.size || m != c.mtime_ns);
                if c.size != e.size || cache_differs {
                    d.changed.push(e.path.clone());
                }
            }
        }
    }
    d.extra = on_disk
        .keys()
        .filter(|p| !listed.contains(*p))
        .map(|p| (*p).clone())
        .collect();
    Ok(d)
}
