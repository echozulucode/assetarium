//! Staging for `pack update` and `pack regroup`; listings, borrowed references and resumable
//! hashing. Owner: WP-32. Contract: implementation-plan §5.7, as amended by §18 (contract v4).
//!
//! Staging reads the catalog without the catalog lock (readers never lock, §4.0) and writes only
//! machine-local files: `<staging>/<pack>/<version>/{manifest.ndjson, ledger.ndjson, report.json}`
//! (report last, so a report always names complete files), the per-folder hash cache, and parsed
//! references in `cache.sqlite3`. The catalog does not change until `--apply`.
//!
//! Asset files and listings are untrusted: paths go through `RelPath`, references through
//! `asset_core::refs` (bounded), and nothing read from them is an instruction.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::ErrorKind;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use asset_core::clock::Clock;
use asset_core::error::GuardError;
use asset_core::group::{self, GroupFile};
use asset_core::id::IdMinter;
use asset_core::index::build::{packs_dir, LEDGER_NAME};
use asset_core::index::schema;
use asset_core::ledger::reconcile::{
    reconcile, AssetStatus, HashAlgo, ReconcileInput, ReconcileOutput, SubpackTally,
};
use asset_core::ledger::write::{manifest_path, pending_manifests_lenient, LedgerSnapshot};
use asset_core::ledger::Ledger;
use asset_core::lock::{atomic_write, hash_file};
use asset_core::manifest::{kind_key, Manifest, ManifestEntry, ManifestHeader, MANIFEST_FORMAT};
use asset_core::pack::PackYaml;
use asset_core::paths::{self, Roots};
use asset_core::refs::{self, RefsResult};
use asset_core::rules::{RulePack, RulePacks};
use asset_core::scan::{
    self, ScanOptions, ScanResult, ScannedFile, Skipped, WalkEntry, WalkResult,
};
use asset_core::subpack::{self, IdentityInput};
use asset_core::types::{BlobHash, ContentHash, PackId, ReleaseVersion, Sha256Hash, SubpackId};
use asset_core::{CoreError, RelPath};
use globset::{Glob, GlobSet, GlobSetBuilder};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::config::Config;
use crate::ingest::{
    canonical_dir, canonical_lenient, issued_in_catalog, refuse_catalog_in_roots,
    refuse_local_in_catalog, WARN_CAP,
};
use crate::reader::{map_core, map_data};
use crate::update::apply::current_inputs_for;
use crate::update::impact::{self, ProjectsToml};
use crate::update::report::{
    guard, keep_guard, AttentionCode, AttentionItem, FileTally, ReportKind, ReportSource,
    SubpackAssets, SubpackLine, UpdateReport, REPORT_FORMAT,
};
use crate::CatalogError;

/// Folder under the index folder that holds staged updates: `<index dir>/staging/<pack>/<version>/`.
pub const STAGING_DIR: &str = "staging";
/// Folder under the index folder that holds per-folder hash caches (§18.6).
pub const HASHCACHE_DIR: &str = "hashcache";
pub const STAGED_MANIFEST: &str = "manifest.ndjson";
pub const STAGED_LEDGER: &str = "ledger.ndjson";
pub const STAGED_REPORT: &str = "report.json";
/// `$hashcache` value written and the highest one read.
pub const HASHCACHE_FORMAT: u32 = 1;
/// The hash cache is appended to at least every this many files, and at the deadline.
pub const HASHCACHE_FLUSH_EVERY: usize = 256;

/// Lines of a listing and bytes of one line (§18.3).
const MAX_LISTING_LINES: usize = 2_000_000;
const MAX_LISTING_LINE: usize = 64 * 1024;
/// `$walk` value of the saved walk file.
const WALK_FORMAT: u32 = 2;
/// A saved walk older than this is discarded (WP-33 H1): the folder may have changed arbitrarily.
const WALK_MAX_AGE_SECS: i64 = 24 * 3600;
/// Largest header line read from a committed manifest.
const MAX_HEADER_LINE: u64 = 16 * 1024 * 1024;

/// The folder that holds `index.sqlite3` (and so `cache.sqlite3`, `staging` and `hashcache`).
fn index_dir(cfg: &Config) -> PathBuf {
    match cfg.index.parent().filter(|p| !p.as_os_str().is_empty()) {
        Some(p) => p.to_path_buf(),
        None => PathBuf::from("."),
    }
}

/// `<index dir>/staging` (beside `index.sqlite3` and `cache.sqlite3`, so `--index` and
/// `ASSETARIUM_INDEX` move it too; by default it is the data folder's `staging\`, §4.7).
pub fn staging_root(cfg: &Config) -> PathBuf {
    index_dir(cfg).join(STAGING_DIR)
}

/// `<staging_root>/<pack>/<version>`.
pub fn staging_dir(cfg: &Config, pack: &PackId, version: &ReleaseVersion) -> PathBuf {
    staging_root(cfg).join(pack.as_str()).join(version.as_str())
}

/// `<index dir>/hashcache`.
pub fn hashcache_dir(cfg: &Config) -> PathBuf {
    index_dir(cfg).join(HASHCACHE_DIR)
}

/// The machine-local locations a staging run writes, for the check that none is in the catalog.
pub(crate) fn local_paths(cfg: &Config) -> Vec<(&'static str, PathBuf)> {
    vec![
        ("staging folder", staging_root(cfg)),
        ("hash cache folder", hashcache_dir(cfg)),
        ("projects registry", impact::projects_path(cfg)),
        ("index cache", cfg.cache.clone()),
    ]
}

/// First 16 hex of BLAKE3 of the folder's display path (the hash cache file stem, §18.6).
pub fn hashcache_id(canonical_folder: &Path) -> String {
    let h = BlobHash::of(paths::display_path(canonical_folder).as_bytes()).to_hex();
    h[..16].to_owned()
}

fn is_ref_bearing(p: &RelPath) -> bool {
    p.ext_lower().is_some_and(|e| refs::is_ref_bearing_ext(&e))
}

/// `root` joined with a pack-relative path, one segment at a time (a `\\?\` path does not accept
/// `/` inside a joined component).
fn join_rel(root: &Path, rel: &RelPath) -> PathBuf {
    let mut p = root.to_path_buf();
    for seg in rel.as_str().split('/') {
        p.push(seg);
    }
    p
}

fn manifest_err(file: &str, line: usize, msg: impl Into<String>) -> CatalogError {
    CatalogError::Core(CoreError::Manifest {
        file: file.to_owned(),
        line,
        msg: msg.into(),
    })
}

// ---------------------------------------------------------------------------------------------
// Listings (`--from-manifest FILE --format F`, §18.3)
// ---------------------------------------------------------------------------------------------

/// Format of a listing file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ListingFormat {
    /// An Assetarium `*.manifest.ndjson` (header line, then `p`, `s`, `h`, `sha256`). The header's
    /// version, seq and sub-pack map are ignored: the command's flags and identity rules decide.
    Assetarium,
    /// OKF `sources/path-index.ndjson`: `path`, `size_bytes`, `sha256`. Same reader as `hashlist`.
    Okf,
    /// One JSON object per line: `path`, `size` or `size_bytes`, and `blake3` and/or `sha256`
    /// (64 lowercase hex). Other keys are ignored (the S1 manifest is one).
    Hashlist,
}

impl FromStr for ListingFormat {
    type Err = CatalogError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "assetarium" => Ok(ListingFormat::Assetarium),
            "okf" => Ok(ListingFormat::Okf),
            "hashlist" => Ok(ListingFormat::Hashlist),
            _ => Err(CatalogError::Invalid(format!(
                "unknown listing format {s:?} (assetarium, okf or hashlist)"
            ))),
        }
    }
}

/// One listed file, before ignores and `RelPath` validation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListedFile {
    /// As written in the listing (`/` separators expected; anything else makes it unindexable).
    pub path: String,
    pub size: u64,
    pub blake3: Option<BlobHash>,
    pub sha256: Option<Sha256Hash>,
}

/// Read a listing. Lines over 64 KiB, malformed JSON, a missing `path`/size, a bad hex digest, or a
/// line with neither hash are errors with the line number (`CoreError::Manifest`, exit 1).
/// Duplicate paths are an error. Bounded: at most 2,000,000 lines.
pub fn read_listing(file: &Path, format: ListingFormat) -> Result<Vec<ListedFile>, CatalogError> {
    let name = file.display().to_string();
    let f = match File::open(file) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(CatalogError::Invalid(format!(
                "listing {name} does not exist"
            )))
        }
        Err(e) => return Err(e.into()),
    };
    let mut r = BufReader::new(f);
    let mut out: Vec<ListedFile> = Vec::new();
    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut buf: Vec<u8> = Vec::new();
    let mut lineno = 0usize;
    let mut header_done = format != ListingFormat::Assetarium;
    loop {
        buf.clear();
        let n = (&mut r)
            .take(MAX_LISTING_LINE as u64 + 1)
            .read_until(b'\n', &mut buf)?;
        if n == 0 {
            break;
        }
        lineno += 1;
        if lineno > MAX_LISTING_LINES {
            return Err(manifest_err(
                &name,
                lineno,
                format!("listing has more than {MAX_LISTING_LINES} lines"),
            ));
        }
        if buf.last() == Some(&b'\n') {
            buf.pop();
            if buf.last() == Some(&b'\r') {
                buf.pop();
            }
        }
        if buf.len() > MAX_LISTING_LINE {
            return Err(manifest_err(
                &name,
                lineno,
                format!("line is longer than {MAX_LISTING_LINE} bytes"),
            ));
        }
        if buf.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        let v: serde_json::Value = serde_json::from_slice(&buf)
            .map_err(|e| manifest_err(&name, lineno, format!("not JSON: {e}")))?;
        let obj = v
            .as_object()
            .ok_or_else(|| manifest_err(&name, lineno, "not a JSON object"))?;
        if !header_done {
            header_done = true;
            let found = obj
                .get("$manifest")
                .and_then(serde_json::Value::as_u64)
                .ok_or_else(|| {
                    manifest_err(&name, lineno, "first line is not a manifest header")
                })?;
            if found > u64::from(MANIFEST_FORMAT) {
                return Err(CatalogError::Core(
                    GuardError::NewerFormat {
                        file: name,
                        found: u32::try_from(found).unwrap_or(u32::MAX),
                        supported: MANIFEST_FORMAT,
                    }
                    .into(),
                ));
            }
            continue;
        }
        let (path_key, size_keys): (&str, &[&str]) = match format {
            ListingFormat::Assetarium => ("p", &["s"]),
            ListingFormat::Okf | ListingFormat::Hashlist => ("path", &["size", "size_bytes"]),
        };
        let path = obj
            .get(path_key)
            .and_then(serde_json::Value::as_str)
            .filter(|p| !p.is_empty())
            .ok_or_else(|| manifest_err(&name, lineno, format!("missing `{path_key}`")))?
            .to_owned();
        let size = size_keys
            .iter()
            .find_map(|k| obj.get(*k).and_then(serde_json::Value::as_u64))
            .ok_or_else(|| {
                manifest_err(
                    &name,
                    lineno,
                    format!("missing or invalid size (`{}`)", size_keys.join("` or `")),
                )
            })?;
        let (b3_val, sha_val) = match format {
            ListingFormat::Assetarium => (obj.get("h"), obj.get("sha256")),
            _ => (obj.get("blake3"), obj.get("sha256")),
        };
        let blake3 = match b3_val.filter(|v| !v.is_null()) {
            None => None,
            Some(v) => {
                let s = v
                    .as_str()
                    .ok_or_else(|| manifest_err(&name, lineno, "blake3 is not a string"))?;
                let parsed = if format == ListingFormat::Assetarium {
                    BlobHash::from_str(s)
                } else {
                    BlobHash::from_hex(s)
                };
                Some(parsed.map_err(|_| {
                    manifest_err(&name, lineno, "blake3 is not 64 lowercase hex characters")
                })?)
            }
        };
        let sha256 = match sha_val.filter(|v| !v.is_null()) {
            None => None,
            Some(v) => {
                let s = v
                    .as_str()
                    .ok_or_else(|| manifest_err(&name, lineno, "sha256 is not a string"))?;
                Some(Sha256Hash::from_hex(s).map_err(|_| {
                    manifest_err(&name, lineno, "sha256 is not 64 lowercase hex characters")
                })?)
            }
        };
        if blake3.is_none() && sha256.is_none() {
            return Err(manifest_err(&name, lineno, "no blake3 or sha256 digest"));
        }
        if let Some(first) = seen.insert(path.clone(), lineno) {
            return Err(manifest_err(
                &name,
                lineno,
                format!("duplicate path {path:?} (first on line {first})"),
            ));
        }
        out.push(ListedFile {
            path,
            size,
            blake3,
            sha256,
        });
    }
    if !header_done {
        return Err(manifest_err(&name, 1, "empty listing: no manifest header"));
    }
    Ok(out)
}

/// What a listing left out of its manifest.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ListingSkips {
    /// Built-in and `pack.yaml` ignores, as the scanner applies them.
    pub ignored: usize,
    /// Paths that are not a valid `RelPath`.
    pub unindexable: Vec<Skipped>,
    /// Paths whose `key()` equals an earlier path's (counted as the scanner does).
    pub key_collision: usize,
    /// Folders that hold a `.git` entry (other than the root): the scanner skips such a folder
    /// whole, so the listing's files below it are skipped too (WP-33 L4). Sorted, unique.
    pub nested_repos: Vec<String>,
}

/// The scanner's ignore rules (§4.2) applied to listing paths: built-ins plus `pack.yaml` globs.
struct ListingIgnore {
    user: GlobSet,
}

impl ListingIgnore {
    fn new(globs: &[String]) -> Result<Self, CatalogError> {
        let mut b = GlobSetBuilder::new();
        for g in globs {
            let glob = Glob::new(g)
                .map_err(|e| CatalogError::Invalid(format!("bad ignore glob {g:?}: {e}")))?;
            b.add(glob);
        }
        let user = b
            .build()
            .map_err(|e| CatalogError::Invalid(format!("bad ignore globs: {e}")))?;
        Ok(Self { user })
    }

    /// Mirrors `asset_core::scan` (private `IgnoreSet::is_ignored`); a parity test walks a real
    /// folder through both.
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

/// Build a release manifest from a listing: ignores applied, entries in path order, `source`
/// `import`, header `hashes` = the algorithms every kept entry carries (`blake3` first), header
/// `subpacks` empty (the caller sets them: `subpack::first_release` or `subpack::identify`).
pub fn manifest_from_listing(
    pack: &PackId,
    version: &ReleaseVersion,
    seq: u64,
    files: &[ListedFile],
    pack_yaml: &PackYaml,
) -> Result<(Manifest, ListingSkips), CatalogError> {
    let ignore = ListingIgnore::new(&pack_yaml.ignore)?;
    let mut skips = ListingSkips::default();
    let mut kept: Vec<(RelPath, &ListedFile)> = Vec::with_capacity(files.len());
    let mut parsed: Vec<(RelPath, &ListedFile)> = Vec::with_capacity(files.len());
    for f in files {
        match RelPath::parse(&f.path) {
            Ok(r) => parsed.push((r, f)),
            Err(e) => skips.unindexable.push(Skipped {
                path: f.path.clone(),
                reason: e.to_string(),
            }),
        }
    }
    // A folder below the root with a `.git` entry (file or folder) is a nested repository.
    let mut nested: BTreeSet<String> = BTreeSet::new();
    for (rel, _) in &parsed {
        let segs: Vec<&str> = rel.as_str().split('/').collect();
        for i in 1..segs.len() {
            if segs[i] == ".git" {
                nested.insert(segs[..i].join("/"));
            }
        }
    }
    for (rel, f) in parsed {
        if !nested.is_empty() {
            let s = rel.as_str();
            let under = s.match_indices('/').any(|(i, _)| nested.contains(&s[..i]));
            if under {
                continue;
            }
        }
        if ignore.is_ignored(&rel) {
            skips.ignored += 1;
            continue;
        }
        kept.push((rel, f));
    }
    skips.nested_repos = nested.into_iter().collect();
    kept.sort_by(|a, b| a.0.as_str().as_bytes().cmp(b.0.as_str().as_bytes()));
    if let Some(w) = kept.windows(2).find(|w| w[0].0 == w[1].0) {
        return Err(CatalogError::Invalid(format!(
            "duplicate path {} in the listing",
            w[0].0
        )));
    }
    if kept.is_empty() {
        return Err(CatalogError::Invalid(
            "the listing has no indexable files".to_owned(),
        ));
    }
    let mut owners: HashSet<String> = HashSet::with_capacity(kept.len());
    for (rel, _) in &kept {
        if !owners.insert(rel.key()) {
            skips.key_collision += 1;
        }
    }
    let all_b3 = kept.iter().all(|(_, f)| f.blake3.is_some());
    let all_sha = kept.iter().all(|(_, f)| f.sha256.is_some());
    let mut hashes = Vec::new();
    if all_b3 {
        hashes.push("blake3".to_owned());
    }
    if all_sha {
        hashes.push("sha256".to_owned());
    }
    if hashes.is_empty() {
        return Err(CatalogError::Invalid(
            "no hash algorithm is carried by every file of the listing".to_owned(),
        ));
    }
    let entries: Vec<ManifestEntry> = kept
        .into_iter()
        .map(|(path, f)| ManifestEntry {
            kind: kind_key(&path),
            path,
            size: f.size,
            blake3: f.blake3.filter(|_| all_b3),
            sha256: f.sha256.filter(|_| all_sha),
        })
        .collect();
    // Sizes come from an untrusted listing: a hostile sum must not wrap (WP-33 L4).
    let total_bytes = entries
        .iter()
        .try_fold(0u64, |acc, e| acc.checked_add(e.size))
        .ok_or_else(|| {
            CatalogError::Invalid(
                "the listing's file sizes add up to more than 2^64 bytes".to_owned(),
            )
        })?;
    let header = ManifestHeader {
        format: MANIFEST_FORMAT,
        pack: pack.clone(),
        version: version.clone(),
        seq,
        hashes,
        files: entries.len() as u64,
        bytes: total_bytes,
        ignored: skips.ignored as u64,
        source: "import".to_owned(),
        created: String::new(),
        subpacks: BTreeMap::new(),
        subpack_signals: BTreeMap::new(),
    };
    Ok((
        Manifest {
            header,
            entries,
            unreadable: 0,
        },
        skips,
    ))
}

// ---------------------------------------------------------------------------------------------
// Parsed references by content (§18.3)
// ---------------------------------------------------------------------------------------------

/// Parsed references keyed by content. References are a function of a file's bytes; their
/// targets are resolved later against the release being grouped, so references parsed from one
/// copy of the bytes serve every copy, in any release, at any path.
#[derive(Clone, Debug, Default)]
pub struct RefsTable {
    by_b3: HashMap<BlobHash, RefsResult>,
    by_sha256: HashMap<Sha256Hash, RefsResult>,
}

impl RefsTable {
    pub fn new() -> Self {
        Self::default()
    }
    /// Record references for bytes with these digests (either or both).
    pub fn insert(&mut self, b3: Option<BlobHash>, sha256: Option<Sha256Hash>, refs: RefsResult) {
        match (b3, sha256) {
            (Some(b), Some(s)) => {
                self.by_b3.insert(b, refs.clone());
                self.by_sha256.insert(s, refs);
            }
            (Some(b), None) => {
                self.by_b3.insert(b, refs);
            }
            (None, Some(s)) => {
                self.by_sha256.insert(s, refs);
            }
            (None, None) => {}
        }
    }
    /// By BLAKE3 when the entry has it, else by SHA-256 (also when the table only knows the
    /// entry's SHA-256).
    pub fn get_entry(&self, e: &ManifestEntry) -> Option<&RefsResult> {
        e.blake3
            .and_then(|b| self.by_b3.get(&b))
            .or_else(|| e.sha256.and_then(|s| self.by_sha256.get(&s)))
    }
    pub fn get(&self, h: &ContentHash) -> Option<&RefsResult> {
        match h {
            ContentHash::B3(b) => self.by_b3.get(b),
            ContentHash::Sha256(s) => self.by_sha256.get(s),
        }
    }
    /// Distinct contents known (by either digest). A content recorded under both digests counts
    /// once, so this is the larger of the two maps.
    pub fn len(&self) -> usize {
        self.by_b3.len().max(self.by_sha256.len())
    }
    pub fn is_empty(&self) -> bool {
        self.by_b3.is_empty() && self.by_sha256.is_empty()
    }

    /// Fold `other` in; what this table already knows wins.
    pub fn merge_missing(&mut self, other: RefsTable) {
        for (k, v) in other.by_b3 {
            self.by_b3.entry(k).or_insert(v);
        }
        for (k, v) in other.by_sha256 {
            self.by_sha256.entry(k).or_insert(v);
        }
    }
}

/// References already in `cache.sqlite3` (analyzer `refs`, keyed by BLAKE3) for the
/// reference-bearing entries that carry a BLAKE3.
pub fn refs_from_cache(cfg: &Config, entries: &[ManifestEntry]) -> Result<RefsTable, CatalogError> {
    let mut t = RefsTable::new();
    let wanted: Vec<(BlobHash, Option<Sha256Hash>, &RelPath)> = entries
        .iter()
        .filter(|e| is_ref_bearing(&e.path))
        .filter_map(|e| e.blake3.map(|b| (b, e.sha256, &e.path)))
        .collect();
    if wanted.is_empty() || !cfg.cache.exists() {
        return Ok(t);
    }
    let conn = schema::open_cache(&cfg.cache).map_err(map_data)?;
    for (b3, sha, path) in wanted {
        if t.by_b3.contains_key(&b3) {
            continue;
        }
        // Only a result extracted under this file's own extension class counts (WP-33 L3).
        if let Some(r) = schema::get_refs(&conn, &b3)
            .map_err(map_data)?
            .filter(|r| r.is_for(path))
        {
            t.insert(Some(b3), sha, r);
        }
    }
    Ok(t)
}

/// Reference-bearing entries (`.gltf`, `.glb`, `.obj`, `.mtl`) that `refs` has nothing for.
pub fn missing_refs<'a>(entries: &'a [ManifestEntry], refs: &RefsTable) -> Vec<&'a RelPath> {
    entries
        .iter()
        .filter(|e| is_ref_bearing(&e.path) && refs.get_entry(e).is_none())
        .map(|e| &e.path)
        .collect()
}

/// Write every reference of `entries` that `refs` knows and that has a BLAKE3 into
/// `cache.sqlite3`, so the index can build `file_refs` after `--apply` (§18.3).
pub(crate) fn store_refs_in_cache(
    cfg: &Config,
    entries: &[ManifestEntry],
    refs: &RefsTable,
) -> Result<(), CatalogError> {
    // Each result is stored under the extension class of the file it belongs to (WP-33 L3).
    let todo: Vec<(BlobHash, RefsResult)> = entries
        .iter()
        .filter(|e| is_ref_bearing(&e.path))
        .filter_map(|e| {
            let mut r = refs.get_entry(e)?.clone();
            r.class = refs::class_of(&e.path).map(str::to_owned);
            Some((e.blake3?, r))
        })
        .collect();
    if todo.is_empty() {
        return Ok(());
    }
    if let Some(dir) = cfg.cache.parent().filter(|d| !d.as_os_str().is_empty()) {
        fs::create_dir_all(dir)?;
    }
    let conn = schema::open_cache(&cfg.cache).map_err(map_data)?;
    conn.execute_batch("BEGIN")
        .map_err(|e| map_data(e.into()))?;
    let mut seen = HashSet::new();
    for (b3, r) in todo {
        if seen.insert(b3) {
            schema::put_refs(&conn, &b3, &r).map_err(map_data)?;
        }
    }
    conn.execute_batch("COMMIT")
        .map_err(|e| map_data(e.into()))?;
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Resumable hashing (§18.6)
// ---------------------------------------------------------------------------------------------

/// One remembered hash of a file in one folder.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HashCacheEntry {
    #[serde(rename = "p")]
    pub path: RelPath,
    #[serde(rename = "s")]
    pub size: u64,
    #[serde(rename = "m")]
    pub mtime_ns: i64,
    #[serde(rename = "h")]
    pub blake3: BlobHash,
    /// Ledger form (`sha256:` + hex) in this machine-local file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<Sha256Hash>,
    /// File ID (inode) at the time of hashing, where the platform gives one (WP-33 M1).
    #[serde(rename = "i", default, skip_serializing_if = "Option::is_none")]
    pub file_id: Option<u64>,
    /// When this line was recorded, ns since the epoch; 0 = unknown, never reused (WP-33 M1).
    #[serde(rename = "w", default)]
    pub recorded_ns: i64,
}

/// What one stat of a file says; the key of a hash-cache lookup.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileStat {
    pub size: u64,
    pub mtime_ns: i64,
    pub file_id: Option<u64>,
}

/// Append-only per-folder hash cache: `<hashcache>/<id>.ndjson`, `id` = the first 16 hex of
/// BLAKE3 of the canonical folder path's UTF-8 display form. No absolute path is stored in it. A
/// later line for the same path wins; a torn last line is ignored. Expendable: deleting it only
/// costs re-hashing.
pub struct HashCache {
    file: PathBuf,
    entries: HashMap<RelPath, HashCacheEntry>,
    pending: Vec<HashCacheEntry>,
    /// The file is absent, empty or unusable: the next flush starts it (header first).
    restart: bool,
    /// The file does not end with a newline (torn line): the next flush starts a fresh line.
    needs_newline: bool,
}

impl HashCache {
    /// Open (or start) the cache of `folder` (canonicalized here).
    pub fn open(cfg: &Config, folder: &Path) -> Result<HashCache, CatalogError> {
        let canon = canonical_dir(folder, "folder")?;
        let file = hashcache_dir(cfg).join(format!("{}.ndjson", hashcache_id(&canon)));
        let mut c = HashCache {
            file,
            entries: HashMap::new(),
            pending: Vec::new(),
            restart: true,
            needs_newline: false,
        };
        let bytes = match fs::read(&c.file) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(c),
            Err(e) => return Err(e.into()),
        };
        let mut lines = bytes.split(|b| *b == b'\n');
        let header: Option<serde_json::Value> =
            lines.next().and_then(|l| serde_json::from_slice(l).ok());
        let found = header
            .as_ref()
            .and_then(|h| h.get("$hashcache"))
            .and_then(serde_json::Value::as_u64);
        match found {
            Some(f) if f > u64::from(HASHCACHE_FORMAT) => {
                return Err(CatalogError::Core(
                    GuardError::NewerFormat {
                        file: c.file.display().to_string(),
                        found: u32::try_from(f).unwrap_or(u32::MAX),
                        supported: HASHCACHE_FORMAT,
                    }
                    .into(),
                ));
            }
            // No usable header: the file is not ours; it is rewritten at the first flush.
            None => return Ok(c),
            Some(_) => {}
        }
        c.restart = false;
        c.needs_newline = bytes.last().is_some_and(|b| *b != b'\n');
        for l in lines {
            if l.is_empty() {
                continue;
            }
            // A line that does not parse (a torn write) is skipped: the cache is expendable.
            if let Ok(e) = serde_json::from_slice::<HashCacheEntry>(l) {
                c.entries.insert(e.path.clone(), e);
            }
        }
        Ok(c)
    }
    /// A remembered hash valid for this stat: same size and mtime, the same file ID when both
    /// sides have one, SHA-256 present if needed, and not racily clean (WP-33 M1): a line with
    /// mtime 0, or an mtime within 2 s of the moment the line was written, is never reused,
    /// because a rewrite in the same clock tick would keep size and mtime.
    pub fn get(&self, path: &RelPath, st: &FileStat, need_sha256: bool) -> Option<&HashCacheEntry> {
        self.entries
            .get(path)
            .filter(|e| e.size == st.size && e.mtime_ns == st.mtime_ns)
            .filter(|e| match (e.file_id, st.file_id) {
                (Some(a), Some(b)) => a == b,
                _ => true,
            })
            .filter(|e| !scan::racily_clean(e.mtime_ns, e.recorded_ns))
            .filter(|e| !need_sha256 || e.sha256.is_some())
    }
    /// The newest line for `path`, whatever its stat.
    pub fn line(&self, path: &RelPath) -> Option<&HashCacheEntry> {
        self.entries.get(path)
    }
    /// Remember a hash (buffered; written by [`HashCache::flush`]).
    pub fn record(&mut self, e: HashCacheEntry) {
        self.entries.insert(e.path.clone(), e.clone());
        self.pending.push(e);
    }
    /// Append buffered lines and fsync.
    pub fn flush(&mut self) -> Result<(), CatalogError> {
        if self.pending.is_empty() && !self.restart {
            return Ok(());
        }
        if let Some(dir) = self.file.parent().filter(|d| !d.as_os_str().is_empty()) {
            fs::create_dir_all(dir)?;
        }
        let mut f = if self.restart {
            File::create(&self.file)?
        } else {
            OpenOptions::new()
                .append(true)
                .create(true)
                .open(&self.file)?
        };
        let mut text = String::new();
        if self.restart {
            text.push_str(&format!("{{\"$hashcache\":{HASHCACHE_FORMAT}}}\n"));
        } else if self.needs_newline {
            text.push('\n');
        }
        for e in &self.pending {
            text.push_str(&serde_json::to_string(e).map_err(|e| {
                CatalogError::Core(CoreError::other(format!("hash cache line: {e}")))
            })?);
            text.push('\n');
        }
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        self.pending.clear();
        self.restart = false;
        self.needs_newline = false;
        Ok(())
    }
}

/// Progress of an interrupted run (`--budget-secs`): printed with exit 6.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Progress {
    /// Always `false`.
    pub complete: bool,
    /// `walk`, `hash` or `refs`.
    pub stage: String,
    pub done: usize,
    pub total: usize,
}

impl Progress {
    fn new(stage: &str, done: usize, total: usize) -> Progress {
        Progress {
            complete: false,
            stage: stage.to_owned(),
            done,
            total,
        }
    }
}

/// Files per stat/hash chunk of the first (deadline-exempt) chunk of a round: enough to prove
/// progress, small enough not to overshoot a tight budget on a slow mount.
const FIRST_CHUNK: usize = 16;
/// Worker threads for stat and hash jobs (latency-bound on a network mount).
const STAT_THREADS: usize = 16;

static NO_CACHE: AtomicBool = AtomicBool::new(false);

/// `--no-cache` (WP-34 D11): hash every file regardless of the hash cache. Only lines recorded
/// since the saved walk was made (this staging) are reused, so resumed rounds still finish.
/// Process-wide, like the progress hook.
pub fn set_no_cache(on: bool) {
    NO_CACHE.store(on, Ordering::Relaxed);
}

type StatHook = std::sync::Arc<dyn Fn(&Path) + Send + Sync>;
static STAT_HOOK: std::sync::Mutex<Option<StatHook>> = std::sync::Mutex::new(None);

/// Install a function called before every cache-confirming stat (a test hook that simulates a
/// slow mount).
pub fn set_stat_hook(hook: Option<StatHook>) {
    if let Ok(mut g) = STAT_HOOK.lock() {
        *g = hook;
    }
}

fn call_stat_hook(p: &Path) {
    let hook = STAT_HOOK.lock().ok().and_then(|g| g.clone());
    if let Some(h) = hook {
        h(p);
    }
}

fn scanned_of(c: &HashCacheEntry, sha256: bool) -> ScannedFile {
    ScannedFile {
        path: c.path.clone(),
        size: c.size,
        mtime_ns: c.mtime_ns,
        blake3: c.blake3,
        sha256: c.sha256.filter(|_| sha256),
    }
}

type ProgressHook = Box<dyn Fn(&Progress) + Send + Sync>;
static PROGRESS_HOOK: std::sync::Mutex<Option<ProgressHook>> = std::sync::Mutex::new(None);

/// Install a function called with the progress of a long hashing run (after the walk is stopped
/// and after every flushed chunk of files); the CLI prints it to stderr in text mode. The hook
/// does its own throttling.
pub fn set_progress_hook(hook: Option<ProgressHook>) {
    if let Ok(mut g) = PROGRESS_HOOK.lock() {
        *g = hook;
    }
}

fn report_progress(p: &Progress) {
    if let Ok(g) = PROGRESS_HOOK.lock() {
        if let Some(h) = g.as_ref() {
            h(p);
        }
    }
}

/// What to hash in one folder.
pub struct HashRequest<'a> {
    pub dir: &'a Path,
    /// Ignores (`pack.yaml` plus built-ins).
    pub opts: &'a ScanOptions,
    /// Compute SHA-256 too (pack opts in, or the previous release has only SHA-256).
    pub sha256: bool,
    /// Hash only the files this accepts (`--refs-from`: reference-bearing files); `None` = all.
    pub only: Option<&'a dyn Fn(&RelPath) -> bool>,
    /// Stop starting new files after this instant; progress is kept.
    pub deadline: Option<Instant>,
    /// Stop after hashing this many files in this run (deterministic tests of resumption).
    pub max_files: Option<usize>,
    /// Forget the saved walk of this folder and walk again.
    pub rescan: bool,
    /// What the run is for (`update:<pack>:<version>`, `refs-from`, ...). A saved walk made for
    /// another scope, or another source folder, is discarded (WP-33 H1).
    pub scope: &'a str,
}

/// Result of [`hash_folder`].
#[derive(Debug)]
pub enum HashOutcome {
    /// Every selected file hashed; the scan is assembled with `scan::finish_scan`.
    Complete(ScanResult),
    Incomplete(Progress),
}

#[derive(Serialize, Deserialize)]
struct SkippedDto {
    path: String,
    reason: String,
}

#[derive(Serialize, Deserialize)]
struct WalkHeader {
    #[serde(rename = "$walk")]
    format: u32,
    /// Pack and version (or the borrowing command) the walk was made for.
    scope: String,
    /// The folder's display path (machine-local file, like the hash cache's name).
    source: String,
    /// Unix seconds.
    created: i64,
    /// Set when the walk itself was stopped by `--budget-secs`: the components of the next entry
    /// to handle. The lines are then what was found so far, and a resumed run continues the walk.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cursor: Option<Vec<String>>,
    /// Walk entries before this index were confirmed by a stat in an earlier deadline-cut round
    /// of this staging and are not stat'ed again (WP-34 D10).
    #[serde(default, skip_serializing_if = "is_zero")]
    verified: usize,
    ignore: Vec<String>,
    ignored: usize,
    skipped_links: Vec<String>,
    nested_repos: Vec<String>,
    unindexable: Vec<SkippedDto>,
    unreadable: Vec<SkippedDto>,
}

#[derive(Serialize, Deserialize)]
struct WalkLine {
    p: RelPath,
    s: u64,
    m: i64,
}

fn skipped_dto(s: &[Skipped]) -> Vec<SkippedDto> {
    s.iter()
        .map(|s| SkippedDto {
            path: s.path.clone(),
            reason: s.reason.clone(),
        })
        .collect()
}

fn dto_skipped(s: Vec<SkippedDto>) -> Vec<Skipped> {
    s.into_iter()
        .map(|s| Skipped {
            path: s.path,
            reason: s.reason,
        })
        .collect()
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

fn unix_secs() -> i64 {
    scan::now_ns() / 1_000_000_000
}

fn save_walk(
    file: &Path,
    w: &WalkResult,
    ignore: &[String],
    scope: &str,
    root: &Path,
    cursor: Option<&[String]>,
    keep: Option<(i64, usize)>,
) -> Result<(), CatalogError> {
    let header = WalkHeader {
        format: WALK_FORMAT,
        scope: scope.to_owned(),
        source: paths::display_path(root),
        created: keep.map_or_else(unix_secs, |k| k.0),
        cursor: cursor.map(<[String]>::to_vec),
        verified: keep.map_or(0, |k| k.1),
        ignore: ignore.to_vec(),
        ignored: w.ignored,
        skipped_links: w.skipped_links.clone(),
        nested_repos: w.nested_repos.clone(),
        unindexable: skipped_dto(&w.unindexable),
        unreadable: skipped_dto(&w.unreadable),
    };
    let mut text = serde_json::to_string(&header)
        .map_err(|e| CatalogError::Core(CoreError::other(e.to_string())))?;
    text.push('\n');
    for e in &w.entries {
        let line = WalkLine {
            p: e.path.clone(),
            s: e.size,
            m: e.mtime_ns,
        };
        text.push_str(
            &serde_json::to_string(&line)
                .map_err(|e| CatalogError::Core(CoreError::other(e.to_string())))?,
        );
        text.push('\n');
    }
    if let Some(dir) = file.parent().filter(|d| !d.as_os_str().is_empty()) {
        fs::create_dir_all(dir)?;
    }
    atomic_write(file, text.as_bytes()).map_err(map_data)
}

/// The saved walk, if it exists, is whole, was made with the same ignore globs, for the same
/// scope and source folder, and is not older than [`WALK_MAX_AGE_SECS`].
fn load_walk(file: &Path, root: &Path, ignore: &[String], scope: &str) -> Option<LoadedWalk> {
    let text = fs::read_to_string(file).ok()?;
    let mut lines = text.lines();
    let header: WalkHeader = serde_json::from_str(lines.next()?).ok()?;
    let age = unix_secs() - header.created;
    if header.format != WALK_FORMAT
        || header.ignore != ignore
        || header.scope != scope
        || header.source != paths::display_path(root)
        || !(0..=WALK_MAX_AGE_SECS).contains(&age)
    {
        return None;
    }
    let mut entries = Vec::new();
    for l in lines {
        let w: WalkLine = serde_json::from_str(l).ok()?;
        entries.push(WalkEntry {
            abs: join_rel(root, &w.p),
            path: w.p,
            size: w.s,
            mtime_ns: w.m,
        });
    }
    Some(LoadedWalk {
        walk: WalkResult {
            entries,
            ignored: header.ignored,
            skipped_links: header.skipped_links,
            nested_repos: header.nested_repos,
            unindexable: dto_skipped(header.unindexable),
            unreadable: dto_skipped(header.unreadable),
        },
        cursor: header.cursor,
        created: header.created,
        verified: header.verified,
    })
}

struct LoadedWalk {
    walk: WalkResult,
    cursor: Option<Vec<String>>,
    created: i64,
    verified: usize,
}

/// Walk (or reuse the saved walk `<hashcache>/<id>.walk.ndjson`), then hash every selected file
/// the cache does not know (`scan::hash_path`, in parallel), recording each in the hash cache and
/// the references of reference-bearing files in `cache.sqlite3`. Read errors are `unreadable` in
/// the result, as in `scan`.
///
/// A reused walk is only a list of paths: every entry is stat'ed again before the cache is
/// consulted and the cache is keyed on that current stat (size, mtime, file ID, never racily
/// clean), so a folder that changed between an incomplete run and its resume is re-hashed where
/// it changed; a file that vanished is dropped. The saved walk is deleted on every exit except an
/// incomplete run (exit 6) (WP-33 H1/M1). References are stored only under the hash computed from
/// the same bytes they were parsed from (`scan::hash_path` reads once).
///
/// Progress stages: `walk` when this run finished the walk and the deadline had already passed
/// (nothing was hashed yet; the walk is saved), `hash` otherwise.
pub fn hash_folder(
    cfg: &Config,
    req: &HashRequest<'_>,
    clock: &dyn Clock,
) -> Result<HashOutcome, CatalogError> {
    let canon = canonical_dir(req.dir, "folder")?;
    cfg.ensure_dirs()?;
    let dir = hashcache_dir(cfg);
    fs::create_dir_all(&dir)?;
    let walk_file = dir.join(format!("{}.walk.ndjson", hashcache_id(&canon)));
    let r = hash_folder_inner(cfg, req, clock, &canon, &walk_file);
    if !matches!(r, Ok(HashOutcome::Incomplete(_))) {
        let _ = fs::remove_file(&walk_file);
    }
    r
}

fn hash_folder_inner(
    cfg: &Config,
    req: &HashRequest<'_>,
    clock: &dyn Clock,
    canon: &Path,
    walk_file: &Path,
) -> Result<HashOutcome, CatalogError> {
    if req.rescan {
        let _ = fs::remove_file(walk_file);
    }
    let mut cache = HashCache::open(cfg, canon)?;
    let past_deadline = |d: Option<Instant>| d.is_some_and(|d| Instant::now() >= d);

    let mut walked_now = false;
    let mut reused_walk = true;
    let mut walk_created = unix_secs();
    let mut verified = 0usize;
    let resume = load_walk(walk_file, canon, &req.opts.ignore, req.scope);
    let mut walk = match resume {
        Some(LoadedWalk {
            walk,
            cursor: None,
            created,
            verified: v,
        }) => {
            walk_created = created;
            verified = v;
            walk
        }
        other => {
            let progress = other.map(|l| {
                walk_created = l.created;
                let cursor = l.cursor.unwrap_or_default();
                scan::WalkProgress {
                    partial: l.walk,
                    cursor,
                }
            });
            // A resumed (stopped) walk continues.
            reused_walk = progress.is_some();
            match scan::walk_tree_until(canon, req.opts, req.deadline, progress)
                .map_err(map_core)?
            {
                scan::WalkStep::Done(w) => {
                    save_walk(
                        walk_file,
                        &w,
                        &req.opts.ignore,
                        req.scope,
                        canon,
                        None,
                        None,
                    )?;
                    walk_created = unix_secs();
                    walked_now = true;
                    w
                }
                scan::WalkStep::Paused(p) => {
                    save_walk(
                        walk_file,
                        &p.partial,
                        &req.opts.ignore,
                        req.scope,
                        canon,
                        Some(&p.cursor),
                        walk_created_keep(walk_created, reused_walk),
                    )?;
                    report_progress(&Progress::new("walk", p.partial.entries.len(), 0));
                    return Ok(HashOutcome::Incomplete(Progress::new(
                        "walk",
                        p.partial.entries.len(),
                        0,
                    )));
                }
            }
        }
    };
    let hash_stage = if req.scope == "refs-from" {
        "refs"
    } else {
        "hash"
    };
    let entries = std::mem::take(&mut walk.entries);
    let selected_idx: Vec<usize> = entries
        .iter()
        .enumerate()
        .filter(|(_, e)| req.only.is_none_or(|f| f(&e.path)))
        .map(|(i, _)| i)
        .collect();
    let total = selected_idx.len();
    let no_cache = NO_CACHE.load(Ordering::Relaxed);
    // `--no-cache`: only lines recorded since this walk was made (this staging) are trusted, so
    // resumed rounds do not hash everything again.
    let since_ns = if no_cache {
        if walked_now {
            scan::now_ns()
        } else {
            walk_created.saturating_mul(1_000_000_000)
        }
    } else {
        0
    };

    let conn = schema::open_cache(&cfg.cache).map_err(map_data)?;
    // Jobs: files whose cache line a stat must confirm (WP-34 D10: one stat each, inside the
    // deadline-checked loop), then files with no usable line (hashed without any stat).
    let mut direct: Vec<usize> = Vec::new();
    let mut checks: Vec<usize> = Vec::new();
    let mut reused: HashMap<RelPath, ScannedFile> = HashMap::new();
    for &i in &selected_idx {
        let e = &entries[i];
        let line = cache.line(&e.path).filter(|c| {
            c.recorded_ns >= since_ns
                && !scan::racily_clean(c.mtime_ns, c.recorded_ns)
                && (!req.sha256 || c.sha256.is_some())
        });
        let usable = match line {
            Some(c) => {
                !is_ref_bearing(&e.path)
                    || schema::get_refs(&conn, &c.blake3)
                        .map_err(map_data)?
                        .is_some_and(|r| r.is_for(&e.path))
            }
            None => false,
        };
        match line {
            Some(c) if usable && i < verified => {
                // Confirmed by a stat in an earlier, deadline-cut round of this staging.
                reused.insert(e.path.clone(), scanned_of(c, req.sha256));
            }
            Some(_) if usable => checks.push(i),
            _ => direct.push(i),
        }
    }
    let jobs: Vec<usize> = checks.iter().chain(direct.iter()).copied().collect();
    let n_checks = checks.len();
    let unresolved_at_start = jobs.len();

    if !jobs.is_empty() && walked_now && past_deadline(req.deadline) {
        // Nothing starts after the deadline; the walk (if made now) is saved.
        return Ok(HashOutcome::Incomplete(Progress::new(
            "walk",
            total - unresolved_at_start,
            total,
        )));
    }

    enum Res {
        Hashed(scan::HashedPath),
        Failed(String),
        Reused(HashCacheEntry),
        Gone,
        Deferred,
    }
    let hash_cap = AtomicUsize::new(0);
    let max_hashes = req.max_files;
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(STAT_THREADS)
        .build()
        .map_err(|e| CatalogError::Core(CoreError::other(e.to_string())))?;
    let sha = req.sha256;

    let mut hashed: HashMap<RelPath, ScannedFile> = HashMap::new();
    let mut unreadable: Vec<Skipped> = Vec::new();
    // Per job position: resolved well (reused or hashed) so a stat prefix can be remembered.
    let mut ok_prefix_end: Option<usize> = None; // walk index of the first cand that is not ok
    let mut resolved = 0usize;
    let mut pos = 0usize;
    let mut first_chunk = true;
    let mut deferred = false;
    while pos < jobs.len() {
        if !first_chunk && past_deadline(req.deadline) {
            break;
        }
        // Each call resolves at least a few files, so a budget too small for anything still
        // makes progress and repeated calls finish.
        let size = if first_chunk {
            FIRST_CHUNK
        } else {
            HASHCACHE_FLUSH_EVERY
        };
        let chunk = &jobs[pos..jobs.len().min(pos + size)];
        let deadline = if first_chunk { None } else { req.deadline };
        first_chunk = false;
        let cache_ref = &cache;
        let results: Vec<(usize, Res)> = pool.install(|| {
            chunk
                .par_iter()
                .enumerate()
                .map(|(k, &i)| {
                    if deadline.is_some_and(|d| Instant::now() >= d) {
                        return (i, Res::Deferred);
                    }
                    let e = &entries[i];
                    let is_check = pos + k < n_checks;
                    if is_check {
                        call_stat_hook(&e.abs);
                        match fs::symlink_metadata(&e.abs) {
                            Ok(md) if md.is_file() => {
                                let (size, mtime_ns, file_id) = scan::stat_of(&md);
                                let st = FileStat {
                                    size,
                                    mtime_ns,
                                    file_id,
                                };
                                if let Some(c) = cache_ref.get(&e.path, &st, sha) {
                                    return (i, Res::Reused(c.clone()));
                                }
                            }
                            Ok(_) if reused_walk => return (i, Res::Gone),
                            Err(err) if reused_walk && err.kind() == ErrorKind::NotFound => {
                                return (i, Res::Gone)
                            }
                            Err(err) => return (i, Res::Failed(err.to_string())),
                            Ok(_) => {}
                        }
                    }
                    if max_hashes.is_some_and(|m| hash_cap.fetch_add(1, Ordering::Relaxed) >= m) {
                        return (i, Res::Deferred);
                    }
                    match scan::hash_path(&e.abs, &e.path, sha, true) {
                        Ok(h) => (i, Res::Hashed(h)),
                        Err(err) if reused_walk && err.kind() == ErrorKind::NotFound => {
                            (i, Res::Gone)
                        }
                        Err(err) => (i, Res::Failed(err.to_string())),
                    }
                })
                .collect()
        });
        conn.execute_batch("BEGIN")
            .map_err(|e| map_data(e.into()))?;
        for (k, (i, r)) in results.into_iter().enumerate() {
            let e = &entries[i];
            let is_check = pos + k < n_checks;
            let good = matches!(r, Res::Hashed(_) | Res::Reused(_));
            if is_check && !good && ok_prefix_end.is_none() {
                ok_prefix_end = Some(i);
            }
            match r {
                Res::Deferred => deferred = true,
                Res::Gone => resolved += 1,
                Res::Reused(c) => {
                    resolved += 1;
                    reused.insert(e.path.clone(), scanned_of(&c, sha));
                }
                Res::Hashed(h) => {
                    resolved += 1;
                    if let Some(r) = &h.refs {
                        schema::put_refs(&conn, &h.blake3, r).map_err(map_data)?;
                    }
                    cache.record(HashCacheEntry {
                        path: e.path.clone(),
                        size: h.size,
                        mtime_ns: h.mtime_ns,
                        blake3: h.blake3,
                        sha256: h.sha256,
                        file_id: h.file_id,
                        recorded_ns: scan::now_ns(),
                    });
                    hashed.insert(
                        e.path.clone(),
                        ScannedFile {
                            path: e.path.clone(),
                            size: h.size,
                            mtime_ns: h.mtime_ns,
                            blake3: h.blake3,
                            sha256: h.sha256.filter(|_| sha),
                        },
                    );
                }
                Res::Failed(reason) => {
                    resolved += 1;
                    unreadable.push(Skipped {
                        path: e.path.as_str().to_owned(),
                        reason,
                    });
                }
            }
        }
        conn.execute_batch("COMMIT")
            .map_err(|e| map_data(e.into()))?;
        cache.flush()?;
        pos += chunk.len();
        report_progress(&Progress::new(
            hash_stage,
            total - (unresolved_at_start - resolved),
            total,
        ));
        if deferred {
            break;
        }
    }
    cache.flush()?;

    if resolved < unresolved_at_start {
        // Remember how far the stat pass got, so a budget too small to confirm every cache
        // line still advances from round to round (the confirmed prefix is trusted for the
        // rest of this staging; `--rescan` starts over).
        let first_unchecked = checks.get(pos).copied();
        let new_verified = match (ok_prefix_end, first_unchecked) {
            (Some(a), Some(b)) => a.min(b),
            (Some(a), None) | (None, Some(a)) => a,
            (None, None) => entries.len(),
        };
        if n_checks > 0 && pos > 0 && new_verified > verified {
            let mut w = walk.clone();
            w.entries = entries.clone();
            save_walk(
                walk_file,
                &w,
                &req.opts.ignore,
                req.scope,
                canon,
                None,
                Some((walk_created, new_verified)),
            )?;
        }
        return Ok(HashOutcome::Incomplete(Progress::new(
            hash_stage,
            total - (unresolved_at_start - resolved),
            total,
        )));
    }

    // Complete: assemble the scan from this run's hashes and the reused cache lines.
    let failed: HashSet<&str> = unreadable.iter().map(|u| u.path.as_str()).collect();
    let mut files: Vec<ScannedFile> = Vec::with_capacity(total);
    for &i in &selected_idx {
        let e = &entries[i];
        if failed.contains(e.path.as_str()) {
            continue;
        }
        if let Some(f) = hashed.remove(&e.path).or_else(|| reused.remove(&e.path)) {
            files.push(f);
        }
    }
    let result = scan::finish_scan(walk, files, unreadable, clock);
    Ok(HashOutcome::Complete(result))
}

/// A paused walk that resumes keeps its creation time (so the 24 h expiry and `--no-cache` see
/// the staging's start); a fresh one starts now.
fn walk_created_keep(created: i64, resumed: bool) -> Option<(i64, usize)> {
    resumed.then_some((created, 0))
}

/// Result of [`borrow_refs`].
#[derive(Debug)]
pub enum BorrowOutcome {
    Complete(RefsTable),
    Incomplete(Progress),
}

/// `--refs-from DIR`: hash the reference-bearing files of `dir` with BLAKE3 and SHA-256 (through
/// [`hash_folder`], so the work is resumable and reused by a later `pack update --from DIR`) and
/// return their references keyed by both digests. Nothing else in `dir` is opened.
pub fn borrow_refs(
    cfg: &Config,
    dir: &Path,
    deadline: Option<Instant>,
    rescan: bool,
    clock: &dyn Clock,
) -> Result<BorrowOutcome, CatalogError> {
    if let Some(catalog) = cfg.catalog.as_deref() {
        refuse_local_in_catalog(catalog, &local_paths(cfg))?;
    }
    let opts = ScanOptions {
        sha256: true,
        ignore: Vec::new(),
    };
    let only = |p: &RelPath| is_ref_bearing(p);
    let req = HashRequest {
        dir,
        opts: &opts,
        sha256: true,
        only: Some(&only),
        deadline,
        max_files: None,
        rescan,
        scope: "refs-from",
    };
    let scanned = match hash_folder(cfg, &req, clock)? {
        HashOutcome::Incomplete(p) => {
            let stage = if p.stage == "hash" { "refs" } else { &p.stage };
            return Ok(BorrowOutcome::Incomplete(Progress::new(
                stage, p.done, p.total,
            )));
        }
        HashOutcome::Complete(s) => s,
    };
    if !scanned.unreadable.is_empty() {
        let list: Vec<String> = scanned
            .unreadable
            .iter()
            .take(WARN_CAP)
            .map(|s| format!("{} ({})", s.path, s.reason))
            .collect();
        return Err(CatalogError::Denied(format!(
            "{} reference-bearing file(s) in {} could not be read: {}",
            scanned.unreadable.len(),
            dir.display(),
            list.join("; ")
        )));
    }
    let conn = schema::open_cache(&cfg.cache).map_err(map_data)?;
    let mut table = RefsTable::new();
    for f in &scanned.files {
        if let Some(r) = schema::get_refs(&conn, &f.blake3)
            .map_err(map_data)?
            .filter(|r| r.is_for(&f.path))
        {
            table.insert(Some(f.blake3), f.sha256, r);
        }
    }
    Ok(BorrowOutcome::Complete(table))
}

// ---------------------------------------------------------------------------------------------
// Staging
// ---------------------------------------------------------------------------------------------

/// Where the new release comes from.
pub enum ReleaseInput {
    /// `--from DIR` (hashed, resumable).
    Folder {
        dir: PathBuf,
        /// `--budget-secs`.
        budget: Option<Duration>,
        rescan: bool,
    },
    /// `--from-manifest FILE` (no files read except through `--refs-from`).
    Listing {
        /// The listing file as given (recorded in the report `source`).
        file: PathBuf,
        files: Vec<ListedFile>,
        /// From `--refs-from` and `cache.sqlite3`.
        refs: RefsTable,
        allow_missing_refs: bool,
    },
}

/// `pack update <pack> (--from DIR | --from-manifest FILE) --version V [--seq N]`.
pub struct StageRequest {
    pub pack: PackId,
    pub version: ReleaseVersion,
    /// Explicit `--seq`; default = committed seq + 1.
    pub seq: Option<u64>,
    pub input: ReleaseInput,
}

/// Injected clock (manifest and ledger `created`) and minter (new IDs).
pub struct StageEnv<'a> {
    pub clock: &'a dyn Clock,
    pub minter: &'a mut IdMinter,
}

/// A staged update or regroup.
#[derive(Debug)]
pub struct Staged {
    /// The staging folder (machine-local).
    pub dir: PathBuf,
    pub report: UpdateReport,
}

/// Result of [`stage_update`].
#[derive(Debug)]
pub enum StageOutcome {
    Staged(Box<Staged>),
    /// `--budget-secs` ran out: exit 6, run the same command again.
    Incomplete(Progress),
}

/// What the catalog holds for the pack being staged.
struct PackState {
    catalog: PathBuf,
    pack_dir: PathBuf,
    snapshot: LedgerSnapshot,
    prev_manifest: Manifest,
    py: PackYaml,
    pack_yaml_hash: BlobHash,
    rules: RulePack,
}

fn load_pack(cfg: &Config, pack: &PackId) -> Result<PackState, CatalogError> {
    let catalog = cfg.catalog()?.to_path_buf();
    let pack_dir = packs_dir(&catalog).join(pack.as_str());
    let snapshot = Ledger::read_snapshot_opt(&pack_dir.join(LEDGER_NAME))
        .map_err(map_data)?
        .ok_or_else(|| {
            CatalogError::NotFound(format!(
                "pack {pack} has no committed release in this catalog (first ingest: `pack add`)"
            ))
        })?;
    let release = snapshot.ledger.header.release.clone();
    let prev_manifest = Manifest::read(&manifest_path(&pack_dir, &release)).map_err(map_data)?;
    let yaml_path = PackYaml::path_in(&catalog, pack);
    let yaml_bytes = match fs::read(&yaml_path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(CatalogError::NotFound(format!(
                "pack {pack} has no pack.yaml in the catalog"
            )))
        }
        Err(e) => return Err(e.into()),
    };
    let py = PackYaml::load(&yaml_path).map_err(map_data)?;
    let rules = RulePacks::embedded()
        .resolve(py.rules.as_deref().unwrap_or("default"))
        .map_err(map_core)?;
    Ok(PackState {
        catalog,
        pack_dir,
        snapshot,
        prev_manifest,
        py,
        pack_yaml_hash: BlobHash::of(&yaml_bytes),
        rules,
    })
}

/// Header of every committed manifest of a pack (`seq` not above the ledger's), unordered.
pub(crate) fn committed_headers(
    pack_dir: &Path,
    ledger_seq: u64,
) -> Result<Vec<ManifestHeader>, CatalogError> {
    let dir = pack_dir.join("releases");
    let rd = match fs::read_dir(&dir) {
        Ok(rd) => rd,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    };
    let mut out = Vec::new();
    for entry in rd {
        let path = entry?.path();
        let ok = path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.ends_with(".manifest.ndjson") && !n.starts_with('.'));
        if !ok {
            continue;
        }
        let f = File::open(&path)?;
        let mut line = String::new();
        BufReader::new(f.take(MAX_HEADER_LINE)).read_line(&mut line)?;
        let h: ManifestHeader = serde_json::from_str(line.trim_end_matches('\n'))
            .map_err(|e| manifest_err(&path.display().to_string(), 1, format!("header: {e}")))?;
        if h.seq <= ledger_seq {
            out.push(h);
        }
    }
    Ok(out)
}

/// Digit runs compare as numbers, everything else byte-wise (ASCII case folded). Used only for the
/// `OlderRelease` check (§4.3 [M4]), never for `seq`.
pub(crate) fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        if a[i].is_ascii_digit() && b[j].is_ascii_digit() {
            let si = i;
            while i < a.len() && a[i].is_ascii_digit() {
                i += 1;
            }
            let sj = j;
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            let (x, y) = (trim_zeros(&a[si..i]), trim_zeros(&b[sj..j]));
            let o = x.len().cmp(&y.len()).then_with(|| x.cmp(y));
            if o != Ordering::Equal {
                return o;
            }
        } else {
            let o = a[i].to_ascii_lowercase().cmp(&b[j].to_ascii_lowercase());
            if o != Ordering::Equal {
                return o;
            }
            i += 1;
            j += 1;
        }
    }
    (a.len() - i).cmp(&(b.len() - j))
}

/// The release order of the `OlderRelease` check (digit runs as numbers, ASCII case folded), for
/// callers that warn before staging (the desktop app's Update pack dialog, WP-69). `Less` means
/// `a` sorts before `b`, so staging `a` on top of `b` needs an explicit `--seq`.
pub fn compare_versions(a: &str, b: &str) -> std::cmp::Ordering {
    natural_cmp(a, b)
}

fn trim_zeros(s: &[u8]) -> &[u8] {
    let n = s.iter().take_while(|c| **c == b'0').count();
    &s[n..]
}

/// Version rules of §18.7: a committed version, a `--seq` not above the committed one, and an older
/// version without `--seq` are refused. Returns the seq to stage.
fn check_version_rules(
    pack: &PackId,
    st: &PackState,
    version: &ReleaseVersion,
    seq: Option<u64>,
) -> Result<u64, CatalogError> {
    let cur = &st.snapshot.ledger.header;
    let cur_seq = u64::from(cur.seq);
    let committed = committed_headers(&st.pack_dir, cur_seq)?;
    if committed.iter().any(|h| h.version == *version) {
        return Err(CatalogError::Denied(format!(
            "release {version} of pack {pack} is already committed; releases are immutable"
        )));
    }
    // A manifest above the committed seq that is not this version is left by a crashed apply
    // (the ledger never named it). Once any later release commits at that seq or above, it would
    // read as committed, so it is refused here (WP-33 M3); the remedy is to delete that file.
    for (v, s, path) in pending_manifests_lenient(&st.pack_dir, cur).map_err(map_data)? {
        if v != *version {
            return Err(CatalogError::Denied(format!(
                "pack {pack} has a pending manifest for release {v} (seq {s}) left by an \
                 interrupted apply: {}. Apply or discard that update first (delete the file if it \
                 is abandoned), then stage {version} again",
                path.display()
            )));
        }
    }
    match seq {
        Some(s) if s <= cur_seq => Err(CatalogError::Denied(format!(
            "--seq {s} is not above the committed seq {cur_seq} of pack {pack}"
        ))),
        Some(s) => Ok(s),
        None => {
            if natural_cmp(version.as_str(), cur.release.as_str()) == std::cmp::Ordering::Less {
                return Err(guard(GuardError::OlderRelease {
                    version: version.to_string(),
                }));
            }
            Ok(cur_seq + 1)
        }
    }
}

/// What the scan or listing skipped, for the report's `files`.
#[derive(Default)]
struct SkipCounts {
    ignored: usize,
    unindexable: usize,
    key_collision: usize,
}

/// Stage a new release (§5.7, §18): refuse an unknown pack, a version already committed, a
/// `--seq` not above the committed one, an older version without `--seq` (`OlderRelease`); build
/// the manifest (folder: `hash_folder`; listing: `manifest_from_listing`); SHA-256 is computed
/// when `pack.yaml` asks or the previous manifest lacks BLAKE3; `HashAlgo::common`;
/// `subpack::identify`; references (cache, folder reads, or the listing's table; missing ones
/// refuse unless `allow_missing_refs`); `group_with_refs`; `reconcile`; impact on registered
/// projects; write the three staged files. Overwrites an earlier staging of the same version.
pub fn stage_update(
    cfg: &Config,
    req: StageRequest,
    env: StageEnv<'_>,
) -> Result<StageOutcome, CatalogError> {
    let StageRequest {
        pack,
        version,
        seq,
        input,
    } = req;
    crate::packs::refuse_removed(cfg, &pack)?;
    let st = load_pack(cfg, &pack)?;
    refuse_local_in_catalog(&st.catalog, &local_paths(cfg))?;
    let seq = check_version_rules(&pack, &st, &version, seq)?;
    cfg.ensure_dirs()?;
    let prev_has_b3 = HashAlgo::declared(&st.prev_manifest.header).contains(&HashAlgo::Blake3);

    let (mut manifest, refs, allow_missing, source, skips) = match input {
        ReleaseInput::Folder {
            dir,
            budget,
            rescan,
        } => {
            let from = canonical_dir(&dir, "--from")?;
            refuse_catalog_in_roots(&st.catalog, Some(&from), &cfg.roots)?;
            if from.starts_with(canonical_lenient(&st.catalog)?) {
                return Err(CatalogError::Denied(format!(
                    "the pack folder {} is inside the catalog",
                    from.display()
                )));
            }
            let need_sha = st.py.wants_sha256() || !prev_has_b3;
            let opts = ScanOptions {
                sha256: need_sha,
                ignore: st.py.ignore.clone(),
            };
            let deadline = budget.map(|b| Instant::now() + b);
            let scanned = match hash_folder(
                cfg,
                &HashRequest {
                    dir: &from,
                    opts: &opts,
                    sha256: need_sha,
                    only: None,
                    deadline,
                    max_files: None,
                    rescan,
                    scope: &format!("update:{pack}:{version}"),
                },
                env.clock,
            )? {
                HashOutcome::Incomplete(p) => return Ok(StageOutcome::Incomplete(p)),
                HashOutcome::Complete(s) => s,
            };
            if !scanned.unreadable.is_empty() {
                let list: Vec<String> = scanned
                    .unreadable
                    .iter()
                    .take(WARN_CAP)
                    .map(|s| format!("{} ({})", s.path, s.reason))
                    .collect();
                return Err(CatalogError::Denied(format!(
                    "{} file(s) unreadable, so no complete manifest can be written: {}{}",
                    scanned.unreadable.len(),
                    list.join("; "),
                    if scanned.unreadable.len() > WARN_CAP {
                        "; ..."
                    } else {
                        ""
                    }
                )));
            }
            if scanned.files.is_empty() {
                return Err(CatalogError::Invalid(format!(
                    "no files found in {}",
                    from.display()
                )));
            }
            let manifest =
                Manifest::from_scan(pack.clone(), version.clone(), seq, &scanned, &opts, None);
            let refs = refs_from_cache(cfg, &manifest.entries)?;
            let skips = SkipCounts {
                ignored: scanned.ignored,
                unindexable: scanned.unindexable.len(),
                key_collision: scanned.key_collisions.len(),
            };
            let source = ReportSource {
                kind: "folder".to_owned(),
                path: paths::display_path(&from),
            };
            (manifest, refs, false, source, skips)
        }
        ReleaseInput::Listing {
            file,
            files,
            mut refs,
            allow_missing_refs,
        } => {
            let (manifest, lskips) = manifest_from_listing(&pack, &version, seq, &files, &st.py)?;
            if !missing_refs(&manifest.entries, &refs).is_empty() {
                refs.merge_missing(refs_from_cache(cfg, &manifest.entries)?);
            }
            let canon = file.canonicalize().unwrap_or_else(|_| file.clone());
            let skips = SkipCounts {
                ignored: lskips.ignored,
                unindexable: lskips.unindexable.len(),
                key_collision: lskips.key_collision,
            };
            let source = ReportSource {
                kind: "listing".to_owned(),
                path: paths::display_path(&canon),
            };
            (manifest, refs, allow_missing_refs, source, skips)
        }
    };

    let missing: Vec<RelPath> = missing_refs(&manifest.entries, &refs)
        .into_iter()
        .cloned()
        .collect();
    if !missing.is_empty() && !allow_missing {
        return Err(missing_refs_refusal(&missing));
    }

    let algo = HashAlgo::common(&st.prev_manifest.header, &manifest.header).map_err(keep_guard)?;
    let used = subpack::slugs_in_use(&st.pack_dir, &st.snapshot.ledger).map_err(keep_guard)?;
    let identity = subpack::identify(&IdentityInput {
        prev: &st.prev_manifest,
        next: &manifest.entries,
        algo,
        used: &used,
    })
    .map_err(keep_guard)?;
    identity.apply_to(&mut manifest.header);

    if matches!(source.kind.as_str(), "listing") {
        store_refs_in_cache(cfg, &manifest.entries, &refs)?;
    }
    let bytes = manifest.to_bytes(env.clock).map_err(keep_guard)?;
    let staged = finish_staging(
        cfg,
        &st,
        FinishInput {
            kind: ReportKind::Update,
            manifest,
            manifest_bytes: bytes,
            refs,
            missing,
            source,
            skips,
        },
        env,
    )?;
    Ok(StageOutcome::Staged(Box::new(staged)))
}

fn missing_refs_refusal(missing: &[RelPath]) -> CatalogError {
    let list: Vec<String> = missing
        .iter()
        .take(WARN_CAP)
        .map(ToString::to_string)
        .collect();
    CatalogError::Denied(format!(
        "{} reference-bearing file(s) have no references (a listing has no bytes), so the \
         grouping would differ from the one the files give: {}{}; pass --refs-from DIR with a \
         folder that holds the same bytes, or --allow-missing-refs to continue anyway",
        missing.len(),
        list.join(", "),
        if missing.len() > WARN_CAP {
            ", ..."
        } else {
            ""
        }
    ))
}

/// Stage `pack regroup <pack>`: the committed manifest against itself under the current rule
/// pack (§5.7). References from `cache.sqlite3`, else from the pack root when available; missing
/// ones refuse unless `allow_missing_refs`. The staged manifest bytes are the committed bytes.
pub fn stage_regroup(
    cfg: &Config,
    pack: &PackId,
    allow_missing_refs: bool,
    env: StageEnv<'_>,
) -> Result<Staged, CatalogError> {
    crate::packs::refuse_removed(cfg, pack)?;
    let st = load_pack(cfg, pack)?;
    refuse_local_in_catalog(&st.catalog, &local_paths(cfg))?;
    cfg.ensure_dirs()?;
    let release = st.snapshot.ledger.header.release.clone();
    let committed_path = manifest_path(&st.pack_dir, &release);
    let manifest_bytes = fs::read(&committed_path)?;
    let manifest = st.prev_manifest.clone();

    let mut refs = refs_from_cache(cfg, &manifest.entries)?;
    let mut missing: Vec<RelPath> = missing_refs(&manifest.entries, &refs)
        .into_iter()
        .cloned()
        .collect();
    if !missing.is_empty() {
        // The pack root, when this machine has one, holds the bytes: read them (bounded), check
        // them against the manifest, and remember the references.
        if let Ok(roots) = Roots::load(&cfg.roots) {
            if roots.configured(pack).is_some() {
                let mut found = RefsTable::new();
                for rel in &missing {
                    let Some(e) = manifest.get(rel) else { continue };
                    let Ok(res) = paths::resolve(&roots, pack, rel) else {
                        continue;
                    };
                    if !res.exists {
                        continue;
                    }
                    let Ok(bytes) = refs::read_for_extract(&res.path, rel) else {
                        continue;
                    };
                    // The file must be the one the manifest lists.
                    let same = match (e.blake3, e.sha256) {
                        (Some(want), _) => hash_file(&res.path).ok().flatten() == Some(want),
                        (None, Some(want)) => scan::hash_path(&res.path, rel, true, false)
                            .map(|h| h.sha256 == Some(want))
                            .unwrap_or(false),
                        (None, None) => false,
                    };
                    if same {
                        found.insert(e.blake3, e.sha256, refs::extract(rel, &bytes));
                    }
                }
                store_refs_in_cache(cfg, &manifest.entries, &found)?;
                refs.merge_missing(found);
                missing = missing_refs(&manifest.entries, &refs)
                    .into_iter()
                    .cloned()
                    .collect();
            }
        }
    }
    if !missing.is_empty() && !allow_missing_refs {
        return Err(missing_refs_refusal(&missing));
    }
    let ignored = usize::try_from(manifest.header.ignored).unwrap_or(usize::MAX);
    finish_staging(
        cfg,
        &st,
        FinishInput {
            kind: ReportKind::Regroup,
            manifest,
            manifest_bytes,
            refs,
            missing,
            source: ReportSource {
                kind: "catalog".to_owned(),
                path: String::new(),
            },
            skips: SkipCounts {
                ignored,
                ..SkipCounts::default()
            },
        },
        env,
    )
}

struct FinishInput {
    kind: ReportKind,
    manifest: Manifest,
    manifest_bytes: Vec<u8>,
    refs: RefsTable,
    missing: Vec<RelPath>,
    source: ReportSource,
    skips: SkipCounts,
}

/// Group, reconcile, write the three staged files and return the report.
fn finish_staging(
    cfg: &Config,
    st: &PackState,
    inp: FinishInput,
    env: StageEnv<'_>,
) -> Result<Staged, CatalogError> {
    let FinishInput {
        kind,
        manifest,
        manifest_bytes,
        refs,
        missing,
        source,
        skips,
    } = inp;
    let pack = st.snapshot.ledger.header.pack.clone();
    let files = group::group_files_from_manifest(&manifest);
    let lookup = group::subpack_lookup(&manifest);
    let groups = group::group_with_refs(&files, &lookup, &st.rules, &mut |f: &GroupFile| {
        Ok(manifest
            .get(&f.path)
            .and_then(|e| refs.get_entry(e))
            .cloned()
            .unwrap_or_default())
    });
    let (ids, handles) = issued_in_catalog(&st.catalog)?;
    let out = reconcile(ReconcileInput {
        prev: &st.snapshot,
        prev_manifest: &st.prev_manifest,
        next_manifest: &manifest,
        groups: &groups,
        pack_yaml: &st.py,
        clock: env.clock,
        minter: env.minter,
        id_taken: &|id| ids.contains(id.as_str()),
        handle_issued: &|h| handles.contains(h),
    })
    .map_err(keep_guard)?;

    let from = st.snapshot.ledger.header.release.clone();
    let to = manifest.header.version.clone();
    let dir = staging_dir(cfg, &pack, &to);
    fs::create_dir_all(&dir)?;
    // The report goes last, so a report always names complete files; drop a stale one first.
    match fs::remove_file(dir.join(STAGED_REPORT)) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    // The bytes written are the bytes digested (WP-33 M2): no second read of the staged files.
    let ledger_bytes = out.ledger.to_bytes();
    atomic_write(&dir.join(STAGED_MANIFEST), &manifest_bytes).map_err(map_data)?;
    atomic_write(&dir.join(STAGED_LEDGER), &ledger_bytes).map_err(map_data)?;
    let inputs = current_inputs_for(cfg, &pack, &from, &manifest_bytes, &ledger_bytes)?;
    if inputs.prev_ledger != st.snapshot.hash.to_string()
        || inputs.pack_yaml != st.pack_yaml_hash.to_string()
    {
        return Err(CatalogError::Conflict(
            "the catalog changed while the update was being staged; stage it again".to_owned(),
        ));
    }

    let projects = match ProjectsToml::load(&impact::projects_path(cfg)) {
        Ok(p) => (p, None),
        Err(e) => (
            ProjectsToml::default(),
            Some(AttentionItem {
                blocking: false,
                code: AttentionCode::ProjectUnreadable,
                subpack: None,
                asset: None,
                reason: "projects.toml cannot be read, so no impact was computed".to_owned(),
                detail: Some(e.to_string()),
            }),
        ),
    };
    let (impact_lines, mut project_attention) = impact::impact(&projects.0, &pack, &out.changes);
    project_attention.extend(projects.1);

    let report = build_report(
        kind,
        &pack,
        &from,
        &manifest,
        &st.prev_manifest,
        &out,
        inputs,
        source,
        &skips,
        &missing,
        impact_lines,
        project_attention,
    );
    atomic_write(&dir.join(STAGED_REPORT), &report.to_bytes()).map_err(map_data)?;
    Ok(Staged { dir, report })
}

#[allow(clippy::too_many_arguments)]
fn build_report(
    kind: ReportKind,
    pack: &PackId,
    from: &ReleaseVersion,
    manifest: &Manifest,
    prev_manifest: &Manifest,
    out: &ReconcileOutput,
    inputs: crate::update::report::ReportInputs,
    source: ReportSource,
    skips: &SkipCounts,
    missing: &[RelPath],
    impact: Vec<crate::update::report::ImpactLine>,
    project_attention: Vec<AttentionItem>,
) -> UpdateReport {
    let mut files = FileTally::from_classes(&out.files.counts);
    files.ignored = skips.ignored;
    files.unindexable = skips.unindexable;
    files.key_collision = skips.key_collision;
    files.refs_missing = missing.len();

    let subpacks = subpack_lines(prev_manifest, manifest, &out.subpacks);
    let mut attention: Vec<AttentionItem> = Vec::new();

    for t in &out.subpacks {
        if t.gate_fires() {
            attention.push(AttentionItem {
                blocking: true,
                code: AttentionCode::TombstoneGate,
                subpack: Some(t.slug.to_string()),
                asset: None,
                reason: format!(
                    "tombstones {:.1}% of active assets",
                    t.tombstoned as f64 * 100.0 / t.active_before.max(1) as f64
                ),
                detail: Some(format!("{} of {}", t.tombstoned, t.active_before)),
            });
        }
    }
    let new_slugs: BTreeSet<&SubpackId> = manifest.header.subpacks.values().collect();
    for t in &out.subpacks {
        if t.active_before > 0 && !new_slugs.contains(&t.slug) {
            attention.push(AttentionItem {
                blocking: false,
                code: AttentionCode::SubpackGone,
                subpack: Some(t.slug.to_string()),
                asset: None,
                reason: "sub-pack has no folder in the new release".to_owned(),
                detail: Some(format!("{} active asset(s) before", t.active_before)),
            });
        }
    }
    for (folder, slug) in &manifest.header.subpacks {
        let is_new = manifest
            .header
            .subpack_signals
            .get(folder)
            .is_some_and(|s| s == "new")
            && !prev_manifest.header.subpacks.values().any(|p| p == slug);
        if is_new && kind == ReportKind::Update {
            attention.push(AttentionItem {
                blocking: false,
                code: AttentionCode::SubpackNew,
                subpack: Some(slug.to_string()),
                asset: None,
                reason: "new sub-pack".to_owned(),
                detail: Some(folder.clone()),
            });
        }
    }
    for c in &out.changes {
        if c.status == AssetStatus::Tombstoned {
            continue;
        }
        if !c.formats_lost.is_empty() {
            attention.push(AttentionItem {
                blocking: false,
                code: AttentionCode::RepresentationLost,
                subpack: Some(c.subpack.to_string()),
                asset: Some(c.id.to_string()),
                reason: "representation lost".to_owned(),
                detail: Some(c.formats_lost.join(",")),
            });
        }
        if let Some(old) = &c.old_handle {
            attention.push(AttentionItem {
                blocking: false,
                code: AttentionCode::HandleChanged,
                subpack: Some(c.subpack.to_string()),
                asset: Some(c.id.to_string()),
                reason: "handle changed (the old handle stays with the asset)".to_owned(),
                detail: Some(format!("{old} -> {}", c.handle)),
            });
        }
    }
    if !missing.is_empty() {
        attention.push(AttentionItem {
            blocking: false,
            code: AttentionCode::RefsMissing,
            subpack: None,
            asset: None,
            reason: format!(
                "{} reference-bearing file(s) have no references; grouping may differ",
                missing.len()
            ),
            detail: Some(
                missing
                    .iter()
                    .take(WARN_CAP)
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(", "),
            ),
        });
    }
    attention.extend(project_attention);
    // Blocking first, then slug, then ID; stable, so equal keys keep their creation order.
    attention.sort_by(|a, b| {
        (
            !a.blocking,
            a.subpack.as_deref().unwrap_or(""),
            a.asset.as_deref().unwrap_or(""),
        )
            .cmp(&(
                !b.blocking,
                b.subpack.as_deref().unwrap_or(""),
                b.asset.as_deref().unwrap_or(""),
            ))
    });

    UpdateReport {
        report: REPORT_FORMAT,
        kind,
        pack: pack.to_string(),
        from: from.to_string(),
        to: manifest.header.version.to_string(),
        seq: manifest.header.seq,
        source,
        inputs,
        files,
        assets: out.counts,
        subpacks,
        reclassify: out.reclassify.iter().map(ToString::to_string).collect(),
        impact,
        attention,
    }
}

/// One line per previous slug and per new folder, in slug order (§18.7).
fn subpack_lines(prev: &Manifest, next: &Manifest, tallies: &[SubpackTally]) -> Vec<SubpackLine> {
    let folder_of: BTreeMap<&SubpackId, &String> =
        next.header.subpacks.iter().map(|(f, s)| (s, f)).collect();
    let mut slugs: BTreeSet<&SubpackId> = BTreeSet::new();
    slugs.extend(prev.header.subpacks.values());
    slugs.extend(next.header.subpacks.values());
    slugs.extend(tallies.iter().map(|t| &t.slug));
    let mut lines: Vec<SubpackLine> = slugs
        .into_iter()
        .map(|slug| {
            let tally = tallies.iter().find(|t| &t.slug == slug);
            let folder = folder_of.get(slug).map(|f| (*f).clone());
            let signal = match &folder {
                None => "gone".to_owned(),
                Some(f) => next
                    .header
                    .subpack_signals
                    .get(f)
                    .cloned()
                    .unwrap_or_else(|| {
                        if slug.as_str() == "_root" {
                            "root".to_owned()
                        } else {
                            "unknown".to_owned()
                        }
                    }),
            };
            SubpackLine {
                folder,
                slug: slug.to_string(),
                signal,
                assets: SubpackAssets {
                    tombstoned: tally.map_or(0, |t| t.tombstoned),
                    active_before: tally.map_or(0, |t| t.active_before),
                },
            }
        })
        .collect();
    lines.sort_by(|a, b| a.slug.cmp(&b.slug));
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cmp::Ordering;

    #[test]
    fn natural_order_compares_digit_runs_as_numbers() {
        assert_eq!(natural_cmp("1.10.0", "1.9.0"), Ordering::Greater);
        assert_eq!(natural_cmp("2.0", "10.0"), Ordering::Less);
        assert_eq!(natural_cmp("6.1.0", "5.0.0"), Ordering::Greater);
        assert_eq!(natural_cmp("1.01", "1.1"), Ordering::Equal);
        assert_eq!(natural_cmp("v2", "v2b"), Ordering::Less);
        assert_eq!(natural_cmp("a", "A"), Ordering::Equal);
    }

    #[test]
    fn listing_format_names() {
        assert_eq!("okf".parse::<ListingFormat>().unwrap(), ListingFormat::Okf);
        assert!("csv".parse::<ListingFormat>().is_err());
    }

    #[test]
    fn refs_table_counts_a_content_once() {
        let b = BlobHash::of(b"x");
        let s = Sha256Hash([7; 32]);
        let mut t = RefsTable::new();
        assert!(t.is_empty());
        t.insert(Some(b), Some(s), RefsResult::default());
        assert_eq!(t.len(), 1);
        assert!(t.get(&ContentHash::B3(b)).is_some());
        assert!(t.get(&ContentHash::Sha256(s)).is_some());
    }
}
