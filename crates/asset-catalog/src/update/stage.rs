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

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::time::{Duration, Instant};

use asset_core::clock::Clock;
use asset_core::id::IdMinter;
use asset_core::manifest::{Manifest, ManifestEntry};
use asset_core::pack::PackYaml;
use asset_core::refs::RefsResult;
use asset_core::scan::{ScanOptions, ScanResult, Skipped};
use asset_core::types::{BlobHash, ContentHash, PackId, ReleaseVersion, Sha256Hash};
use asset_core::RelPath;
use serde::{Deserialize, Serialize};

use crate::config::Config;
use crate::update::report::UpdateReport;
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

/// `<index dir>/staging` (beside `index.sqlite3` and `cache.sqlite3`, so `--index` and
/// `ASSETARIUM_INDEX` move it too; by default it is the data folder's `staging\`, §4.7).
pub fn staging_root(cfg: &Config) -> PathBuf {
    let _ = cfg;
    todo!("WP-32")
}

/// `<staging_root>/<pack>/<version>`.
pub fn staging_dir(cfg: &Config, pack: &PackId, version: &ReleaseVersion) -> PathBuf {
    let _ = (cfg, pack, version);
    todo!("WP-32")
}

/// `<index dir>/hashcache`.
pub fn hashcache_dir(cfg: &Config) -> PathBuf {
    let _ = cfg;
    todo!("WP-32")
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
        let _ = s;
        todo!("WP-32")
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
    let _ = (file, format);
    todo!("WP-32")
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
    let _ = (pack, version, seq, files, pack_yaml);
    todo!("WP-32")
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
        let _ = (b3, sha256, refs);
        todo!("WP-32")
    }
    /// By BLAKE3 when the entry has it, else by SHA-256.
    pub fn get_entry(&self, e: &ManifestEntry) -> Option<&RefsResult> {
        let _ = e;
        todo!("WP-32")
    }
    pub fn get(&self, h: &ContentHash) -> Option<&RefsResult> {
        let _ = h;
        todo!("WP-32")
    }
    /// Distinct contents known (by either digest).
    pub fn len(&self) -> usize {
        let _ = (&self.by_b3, &self.by_sha256);
        todo!("WP-32")
    }
    pub fn is_empty(&self) -> bool {
        todo!("WP-32")
    }
}

/// References already in `cache.sqlite3` (analyzer `refs`, keyed by BLAKE3) for the
/// reference-bearing entries that carry a BLAKE3.
pub fn refs_from_cache(cfg: &Config, entries: &[ManifestEntry]) -> Result<RefsTable, CatalogError> {
    let _ = (cfg, entries);
    todo!("WP-32")
}

/// Reference-bearing entries (`.gltf`, `.glb`, `.obj`, `.mtl`) that `refs` has nothing for.
pub fn missing_refs<'a>(entries: &'a [ManifestEntry], refs: &RefsTable) -> Vec<&'a RelPath> {
    let _ = (entries, refs);
    todo!("WP-32")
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
}

/// Append-only per-folder hash cache: `<hashcache>/<id>.ndjson`, `id` = the first 16 hex of
/// BLAKE3 of the canonical folder path's UTF-8 display form. No absolute path is stored in it. A
/// later line for the same path wins; a torn last line is ignored. Expendable: deleting it only
/// costs re-hashing.
pub struct HashCache {
    file: PathBuf,
    entries: HashMap<RelPath, HashCacheEntry>,
    pending: Vec<HashCacheEntry>,
}

impl HashCache {
    /// Open (or start) the cache of `folder` (canonicalized here).
    pub fn open(cfg: &Config, folder: &Path) -> Result<HashCache, CatalogError> {
        let _ = (cfg, folder);
        todo!("WP-32")
    }
    /// A remembered hash valid for this stat: same size and mtime, and SHA-256 present if needed.
    pub fn get(
        &self,
        path: &RelPath,
        size: u64,
        mtime_ns: i64,
        need_sha256: bool,
    ) -> Option<&HashCacheEntry> {
        let _ = (path, size, mtime_ns, need_sha256);
        todo!("WP-32")
    }
    /// Remember a hash (buffered; written by [`HashCache::flush`]).
    pub fn record(&mut self, e: HashCacheEntry) {
        let _ = e;
        todo!("WP-32")
    }
    /// Append buffered lines and fsync.
    pub fn flush(&mut self) -> Result<(), CatalogError> {
        let _ = (&self.file, &self.entries, &self.pending);
        todo!("WP-32")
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
}

/// Result of [`hash_folder`].
#[derive(Debug)]
pub enum HashOutcome {
    /// Every selected file hashed; the scan is assembled with `scan::finish_scan`.
    Complete(ScanResult),
    Incomplete(Progress),
}

/// Walk (or reuse the saved walk `<hashcache>/<id>.walk.ndjson`), then hash every selected file
/// the cache does not know (`scan::hash_path`, in parallel), recording each in the hash cache and
/// the references of reference-bearing files in `cache.sqlite3`. The saved walk is deleted when a
/// run completes. Read errors are `unreadable` in the result, as in `scan`.
pub fn hash_folder(
    cfg: &Config,
    req: &HashRequest<'_>,
    clock: &dyn Clock,
) -> Result<HashOutcome, CatalogError> {
    let _ = (cfg, req, clock);
    todo!("WP-32")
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
    let _ = (cfg, dir, deadline, rescan, clock);
    todo!("WP-32")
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
    let _ = (cfg, req, env);
    todo!("WP-32")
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
    let _ = (cfg, pack, allow_missing_refs, env);
    todo!("WP-32")
}
