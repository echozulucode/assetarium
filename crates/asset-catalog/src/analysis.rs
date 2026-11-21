//! `analyze`: run the analyzers over every file of the current releases and fill
//! `cache.sqlite3` `analysis` (§19.2.2). Owner: WP-43.
//!
//! Resumable and budgeted like `pack update --from` (§18.6): already-analyzed blobs (same analyzer
//! version) are skipped, so a re-run continues. Files are read only through
//! `asset_core::paths::resolve` with the size checked against the manifest first; a file whose
//! BLAKE3 differs from the manifest is not analyzed (`changed_on_disk`). Each file is analyzed once
//! per blob, whatever the number of copies. After any new row, `index::sync` runs so facts reach
//! the index (the pack signature includes the analysis count, §19.2.6).
//!
//! WP-71 (contract v5 §19.24.1): a job is planned once ([`analyze_plan`]: `analysis_versions` and
//! each manifest read once), stepped at a cursor ([`analyze_step`], never syncs) and closed by
//! [`analyze_finish`] (one sync if any row was written). [`analyze`] is plan, one step, finish.

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Read;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use asset_analyze::{analyzer_for, Limits};
use asset_core::facts::{parse_envelope, AnalysisEnvelope, AnalysisStatus};
use asset_core::index::build::{self, LEDGER_NAME};
use asset_core::ledger::write::{committed_release, manifest_path};
use asset_core::manifest::Manifest;
use asset_core::paths::{self, Roots};
use asset_core::refs;
use asset_core::types::{BlobHash, PackId};
use asset_core::{PathError, RelPath};
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};

use crate::config::Config;
use crate::preview::cache;
use crate::reader::{map_core, map_data, CatalogReader};
use crate::CatalogError;

#[derive(Clone, Debug)]
pub struct AnalyzeRequest {
    /// Empty = every pack with an available root.
    pub packs: Vec<String>,
    /// Stop starting new files after this long (`--budget-secs`); the report says `complete:false`.
    pub budget: Option<Duration>,
    /// Worker threads (default: available parallelism, at most 8).
    pub threads: usize,
    /// Re-analyze even when a current row exists.
    pub force: bool,
    pub limits: Limits,
}

/// Progress callback payload (CLI stderr line, app `job-progress` event).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub job: String,
    pub stage: String,
    pub pack: Option<String>,
    pub done: u64,
    pub total: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct AnalyzePack {
    pub pack: String,
    /// Files with an analyzer (by extension) in the current release.
    pub files: u64,
    /// Distinct blobs among them.
    pub blobs: u64,
    pub analyzed: u64,
    pub cached: u64,
    pub failed: u64,
    pub changed_on_disk: u64,
    pub missing: u64,
    /// analyzer -> blobs with a current row after this run
    pub by_analyzer: BTreeMap<String, u64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct AnalyzeReport {
    pub complete: bool,
    pub packs: Vec<AnalyzePack>,
    /// Packs skipped because their root is not available on this machine.
    pub unavailable: Vec<String>,
    pub elapsed_ms: u64,
    pub warnings: Vec<String>,
}

// ------------------------------------------------------------------------------------------
// Reading pack files for analyzers and renderers (I4, I5)
// ------------------------------------------------------------------------------------------

/// A file of a committed manifest (or a companion of one asset) with the size and BLAKE3 the
/// catalog recorded. Nothing is read unless it is listed. Public since contract v5 §19.26.8
/// (`preview::obj_aliases` returns it).
#[derive(Clone, Debug)]
pub struct FileEntry {
    pub rel: RelPath,
    pub size: u64,
    pub hash: BlobHash,
}

#[derive(Debug)]
pub(crate) enum ReadFail {
    /// The pack root or the file is not on this machine (it may come back).
    Unavailable(String),
    /// Size or BLAKE3 differs from the manifest: the cache is keyed by content, so nothing from
    /// these bytes may be stored.
    Changed,
    /// `resolve` refused the path (outside the root).
    Refused(String),
    /// The manifest size is over the limit.
    TooLarge,
    Io(String),
}

impl ReadFail {
    /// May go away by itself (file back, pack mounted, write finished); not remembered.
    pub(crate) fn is_transient(&self) -> bool {
        matches!(
            self,
            ReadFail::Unavailable(_) | ReadFail::Changed | ReadFail::Io(_)
        )
    }
}

impl std::fmt::Display for ReadFail {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ReadFail::Unavailable(m) => write!(f, "unavailable: {m}"),
            ReadFail::Changed => f.write_str("changed_on_disk"),
            ReadFail::Refused(m) => write!(f, "refused: {m}"),
            ReadFail::TooLarge => f.write_str("limit:file_bytes"),
            ReadFail::Io(m) => write!(f, "io: {m}"),
        }
    }
}

type ReadHook = Arc<dyn Fn(&Path) + Send + Sync>;
static READ_HOOK: RwLock<Option<ReadHook>> = RwLock::new(None);

/// Test hook: called with the canonical path of every pack file this crate's analysis and
/// preview code is about to read. Not part of the contract; tests use it to prove that only
/// manifest files are read.
#[doc(hidden)]
pub fn set_read_hook(hook: Option<ReadHook>) {
    *READ_HOOK.write() = hook;
}

type JobHook = Arc<dyn Fn(&str) + Send + Sync>;
static JOB_HOOK: RwLock<Option<JobHook>> = RwLock::new(None);

/// Test hook: called with the name of each costly step a job takes (`analysis_versions`,
/// `manifest`, `sync_index` for analysis; `search`, `prepare`, `thumb_lookup` for thumbnails).
/// Not part of the contract; the WP-71 tests count these to prove that a job plans once and
/// resumes at its cursor (contract v5 §19.24.1).
#[doc(hidden)]
pub fn set_job_hook(hook: Option<JobHook>) {
    *JOB_HOOK.write() = hook;
}

/// Test hook (FE-7 L7): while set, `analyze_step` behaves as if no worker thread could start.
static FAIL_SPAWNS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Test hook: make every `analyze_step` worker spawn fail (as when the process thread limit is
/// reached). Not part of the contract.
#[doc(hidden)]
pub fn set_fail_worker_spawns(on: bool) {
    FAIL_SPAWNS.store(on, Ordering::SeqCst);
}

pub(crate) fn job_event(name: &str) {
    if let Some(h) = JOB_HOOK.read().clone() {
        h(name);
    }
}

/// Read one manifest file through `resolve`: the size is checked before the read, the BLAKE3
/// after it.
pub(crate) fn read_entry(
    roots: &Roots,
    pack: &PackId,
    e: &FileEntry,
    max: u64,
) -> Result<Vec<u8>, ReadFail> {
    if e.size > max {
        return Err(ReadFail::TooLarge);
    }
    let resolved = paths::resolve(roots, pack, &e.rel).map_err(|err| match err {
        PathError::UnknownPack(_) | PathError::RootMissing(_) => {
            ReadFail::Unavailable(err.to_string())
        }
        // A root that vanished makes every path "outside" it: that is unavailable, not hostile.
        _ if roots.root(pack).map_or(true, |r| !r.exists()) => {
            ReadFail::Unavailable("the pack folder is not there".into())
        }
        other => ReadFail::Refused(other.to_string()),
    })?;
    if !resolved.exists {
        return Err(ReadFail::Unavailable("file not found".into()));
    }
    if let Some(h) = READ_HOOK.read().clone() {
        h(&resolved.path);
    }
    // Before `open`: opening a FIFO swapped in after the scan would block this worker forever
    // (FE-4 L4). Not transient: a manifest file that is not a regular file will not become one.
    match std::fs::metadata(&resolved.path) {
        Ok(m) if m.is_file() => {}
        Ok(_) => return Err(ReadFail::Refused("not a regular file".into())),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Err(ReadFail::Unavailable("file not found".into()))
        }
        Err(err) => return Err(ReadFail::Io(err.to_string())),
    }
    let file = std::fs::File::open(&resolved.path).map_err(|err| match err.kind() {
        std::io::ErrorKind::NotFound => ReadFail::Unavailable("file not found".into()),
        _ => ReadFail::Io(err.to_string()),
    })?;
    let meta = file
        .metadata()
        .map_err(|err| ReadFail::Io(err.to_string()))?;
    if !meta.is_file() {
        return Err(ReadFail::Refused("not a regular file".into()));
    }
    if meta.len() != e.size {
        return Err(ReadFail::Changed);
    }
    let mut bytes = Vec::with_capacity(e.size as usize);
    file.take(e.size + 1)
        .read_to_end(&mut bytes)
        .map_err(|err| ReadFail::Io(err.to_string()))?;
    if bytes.len() as u64 != e.size || BlobHash::of(&bytes) != e.hash {
        return Err(ReadFail::Changed);
    }
    Ok(bytes)
}

/// How a reference handed to a fetch callback is spelled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UriMode {
    /// The URI exactly as written in a glTF: `?`/`#` cut, one percent-decode (§19.2.2 step 4).
    GltfRaw,
    /// Already a plain relative path (OBJ and MTL names, and everything the renderer asks for,
    /// which decodes before it calls).
    AsIs,
}

fn percent_decode_once(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            let h = (b[i + 1] as char).to_digit(16);
            let l = (b[i + 2] as char).to_digit(16);
            if let (Some(h), Some(l)) = (h, l) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8(out).ok()
}

fn normalize_uri(uri: &str, mode: UriMode) -> Result<String, String> {
    let text = match mode {
        UriMode::AsIs => uri.to_owned(),
        UriMode::GltfRaw => {
            if uri.len() >= 5 && uri[..5].eq_ignore_ascii_case("data:") {
                return Err("data URI".into());
            }
            let cut = uri.find(['?', '#']).unwrap_or(uri.len());
            percent_decode_once(&uri[..cut]).ok_or_else(|| "bad percent-encoding".to_owned())?
        }
    };
    if text.trim().is_empty() || text.len() > 2048 || text.contains('\0') {
        return Err("bad reference".into());
    }
    Ok(text)
}

/// The files an analyzer or renderer may fetch: a set of verified entries looked up by
/// `RelPath::key()`.
pub(crate) struct PackView<'a> {
    roots: &'a Roots,
    pack: &'a PackId,
    by_key: Cow<'a, HashMap<String, FileEntry>>,
    /// `unity-guid:` lookups per MAT folder (contract v5 §19.25.4), shared by every fetcher of
    /// this view (and, for the preview service, by every view of one manifest).
    guids: Arc<GuidMemo>,
    /// File keys per folder key, built on the first DOS 8.3 lookup (contract v5 §19.25.8 item 1);
    /// shared like `guids`, so the preview service builds it once per manifest (§19.25.9 item 3).
    folders: Arc<FolderMemo>,
}

/// URI prefix of a Unity texture reference in a `.mat` (contract v5 §19.25.2).
pub(crate) const UNITY_GUID: &str = "unity-guid:";
/// `.meta` files scanned per MAT folder for a GUID (§19.25.4).
pub(crate) const MAX_META_FILES: usize = 512;
/// Largest `.meta` file read (§19.25.4).
pub(crate) const MAX_META_BYTES: u64 = 64 * 1024;
/// Bytes of a `.meta` file searched for `guid:` (§19.25.4).
const META_SCAN_BYTES: usize = 4 * 1024;

/// GUID -> target file key per MAT folder key, built once from the `.meta` files (§19.25.4).
#[derive(Debug, Default)]
pub(crate) struct GuidMemo {
    by_dir: parking_lot::Mutex<HashMap<String, Arc<HashMap<String, String>>>>,
}

/// File keys per folder key of one view's files, for DOS 8.3 lookups (contract v5 §19.25.8
/// item 1). Built on the first lookup and kept with the view's memo: the preview service keeps
/// one per pack release beside the GUID memo, so it is built once per manifest, not once per
/// asset (§19.25.9 item 3, QA-8 N2).
#[derive(Debug, Default)]
pub(crate) struct FolderMemo {
    map: OnceLock<HashMap<String, Vec<String>>>,
    /// How many times the map was built (at most once; tests count it).
    builds: AtomicUsize,
}

impl FolderMemo {
    fn get_or_build<'k>(
        &self,
        keys: impl Iterator<Item = &'k String>,
    ) -> &HashMap<String, Vec<String>> {
        self.map.get_or_init(|| {
            self.builds.fetch_add(1, Ordering::Relaxed);
            let mut m: HashMap<String, Vec<String>> = HashMap::new();
            for k in keys {
                m.entry(folder_of(k).to_owned())
                    .or_default()
                    .push(k.clone());
            }
            m
        })
    }

    /// Times the folder map was built (0 or 1).
    pub(crate) fn builds(&self) -> usize {
        self.builds.load(Ordering::Relaxed)
    }
}

/// The folder part of a key or path (`""` at the pack root).
fn folder_of(p: &str) -> &str {
    p.rsplit_once('/').map_or("", |(d, _)| d)
}

/// The `guid:` value in the first [`META_SCAN_BYTES`] of a Unity `.meta` file: 32 hex digits,
/// lowercased.
fn meta_guid(bytes: &[u8]) -> Option<String> {
    let head = &bytes[..bytes.len().min(META_SCAN_BYTES)];
    let text = String::from_utf8_lossy(head);
    for line in text.lines() {
        let Some(rest) = line.trim_start().strip_prefix("guid:") else {
            continue;
        };
        let g = rest.trim();
        if g.len() == 32 && g.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Some(g.to_ascii_lowercase());
        }
    }
    None
}

/// A DOS 8.3 alias as the final segment of a reference (contract v5 §19.25.8 item 1):
/// `^([^~./\\]{1,6})~([1-9][0-9]?)(\.[^.]{0,3})?$`, case-insensitive. Prefix and extension are
/// kept uppercased, the extension without its dot.
#[derive(Debug, PartialEq, Eq)]
struct ShortName {
    prefix: String,
    n: usize,
    ext: String,
}

impl ShortName {
    fn parse(seg: &str) -> Option<ShortName> {
        let (prefix, rest) = seg.split_once('~')?;
        let plen = prefix.chars().count();
        if !(1..=6).contains(&plen) || prefix.contains(['.', '/', '\\']) {
            return None;
        }
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        let (num, tail) = rest.split_at(digits);
        if !(1..=2).contains(&digits) || num.starts_with('0') {
            return None;
        }
        let ext = match tail.strip_prefix('.') {
            None if tail.is_empty() => "",
            Some(e) if e.chars().count() <= 3 && !e.contains('.') => e,
            _ => return None,
        };
        Some(ShortName {
            prefix: prefix.to_uppercase(),
            n: num.parse().ok()?,
            ext: ext.to_uppercase(),
        })
    }

    /// The file name qualifies: its stem, uppercased without spaces and `.+,;=[]`, starts with
    /// the prefix, and its extension, uppercased, starts with the given one.
    fn matches(&self, name: &str) -> bool {
        let (stem, ext) = match name.rsplit_once('.') {
            Some((s, e)) if !s.is_empty() => (s, e),
            _ => (name, ""),
        };
        let clean: String = stem
            .to_uppercase()
            .chars()
            .filter(|c| !matches!(c, ' ' | '.' | '+' | ',' | ';' | '=' | '[' | ']'))
            .collect();
        clean.starts_with(&self.prefix) && ext.to_uppercase().starts_with(&self.ext)
    }
}

/// Entries by `RelPath::key()`, as a [`PackView`] looks them up.
fn by_key(entries: impl IntoIterator<Item = FileEntry>) -> HashMap<String, FileEntry> {
    entries.into_iter().map(|e| (e.rel.key(), e)).collect()
}

impl<'a> PackView<'a> {
    pub(crate) fn new(
        roots: &'a Roots,
        pack: &'a PackId,
        entries: impl IntoIterator<Item = FileEntry>,
    ) -> Self {
        PackView {
            roots,
            pack,
            by_key: Cow::Owned(by_key(entries)),
            guids: Arc::default(),
            folders: Arc::default(),
        }
    }

    /// [`Self::new`] plus `aliases`: extra keys that name one of the files (FE-7 D2: the key an
    /// MTL's DOS 8.3 map name joins to, naming the file the 8.3 rule resolved it to in the whole
    /// manifest). A request for an alias key finds that file and nothing else.
    pub(crate) fn with_aliases(
        roots: &'a Roots,
        pack: &'a PackId,
        entries: impl IntoIterator<Item = FileEntry>,
        aliases: impl IntoIterator<Item = (String, FileEntry)>,
    ) -> Self {
        let mut map = by_key(entries);
        for (k, e) in aliases {
            // The alias, and the file under its own key (resolution ends with that lookup).
            map.entry(e.rel.key()).or_insert_with(|| e.clone());
            map.entry(k).or_insert(e);
        }
        PackView {
            roots,
            pack,
            by_key: Cow::Owned(map),
            guids: Arc::default(),
            folders: Arc::default(),
        }
    }

    /// A view over entries a job keeps for all its steps (built once per job, not per step).
    fn borrowed(roots: &'a Roots, pack: &'a PackId, map: &'a HashMap<String, FileEntry>) -> Self {
        PackView {
            roots,
            pack,
            by_key: Cow::Borrowed(map),
            guids: Arc::default(),
            folders: Arc::default(),
        }
    }

    /// A view over a whole manifest that is kept between calls, with its GUID and 8.3 folder
    /// memos (the preview service keeps one of each per pack release, contract v5 §19.25.4 and
    /// §19.25.9 item 3). `folders` must have been built from `map` or not at all.
    pub(crate) fn shared(
        roots: &'a Roots,
        pack: &'a PackId,
        map: &'a HashMap<String, FileEntry>,
        guids: Arc<GuidMemo>,
        folders: Arc<FolderMemo>,
    ) -> Self {
        PackView {
            roots,
            pack,
            by_key: Cow::Borrowed(map),
            guids,
            folders,
        }
    }

    /// The manifest file a dependency URI of `source` names (contract v5 §19.25.4), without
    /// reading it: relative to the source file, `..` only while inside the pack, a file of this
    /// view by `RelPath::key()`. `unity-guid:<hex>` resolves for a `.mat` source only, through the
    /// `.meta` files of the MAT's folder, its parent and the parent's direct subfolders (which
    /// are read, bounded, once per folder). `Err` carries a fixed reason; `transient` is set when
    /// a `.meta` file could not be read for a passing reason (nothing is memoized then).
    pub(crate) fn resolve_dep(
        &self,
        source: &RelPath,
        uri: &str,
        mode: UriMode,
        transient: &Cell<bool>,
    ) -> Result<FileEntry, String> {
        if let Some(guid) = uri.strip_prefix(UNITY_GUID) {
            return self.resolve_guid(source, guid, transient);
        }
        let found = self.resolve_path(source, uri, mode);
        if found.is_ok() || source.ext_lower().as_deref() != Some("fbx") {
            return found;
        }
        // An FBX texture lookup (contract v5 §19.26.2): when it does not resolve joined to the
        // FBX's folder and it names folders (often the artist's, or a layout the pack does not
        // keep), its final component in the FBX's own folder, then the 8.3 rule there.
        let text = normalize_uri(uri, mode)?;
        let last = text.rsplit(['/', '\\']).next().unwrap_or("").trim();
        if last.is_empty() || last.len() == text.trim().len() || matches!(last, "." | "..") {
            return found;
        }
        self.resolve_path(source, last, UriMode::AsIs).or(found)
    }

    /// [`Self::resolve_dep`] for a path reference: joined to the source's folder, then the DOS
    /// 8.3 rule in the source's own folder.
    fn resolve_path(
        &self,
        source: &RelPath,
        uri: &str,
        mode: UriMode,
    ) -> Result<FileEntry, String> {
        let text = normalize_uri(uri, mode)?;
        // The key the reference joins to, kept for the 8.3 fallback (§19.25.8 item 1).
        let joined: RefCell<Option<String>> = RefCell::new(None);
        let find = |k: &str| {
            *joined.borrow_mut() = Some(k.to_owned());
            self.by_key.get(k).map(|e| e.rel.clone())
        };
        let rel = match refs::resolve_target(source, &text, &find) {
            Ok(rel) => rel,
            Err(refs::Unresolved::NotFound) => {
                let joined = joined.into_inner().unwrap_or_default();
                return self
                    .resolve_short_name(source, &joined, &text)
                    .ok_or_else(|| format!("unresolved:{}", refs::Unresolved::NotFound.as_str()));
            }
            Err(u) => return Err(format!("unresolved:{}", u.as_str())),
        };
        self.by_key
            .get(&rel.key())
            .cloned()
            .ok_or_else(|| "not in the manifest".to_owned())
    }

    /// The pack key a reference joins to (`refs::resolve_target`'s lookup), whether or not a
    /// file has it; `None` when the reference is refused before a lookup (absolute, a scheme,
    /// out of the pack).
    pub(crate) fn joined_key(&self, source: &RelPath, uri: &str, mode: UriMode) -> Option<String> {
        let text = normalize_uri(uri, mode).ok()?;
        let joined: RefCell<Option<String>> = RefCell::new(None);
        let find = |k: &str| {
            *joined.borrow_mut() = Some(k.to_owned());
            None
        };
        let _ = refs::resolve_target(source, &text, &find);
        joined.into_inner()
    }

    /// A DOS 8.3 short name (`BARREL~1.PNG`) that did not resolve by `key()` (contract v5
    /// §19.25.8 item 1): the `~N`-th file, in byte order of the original names, of the source's
    /// own folder whose cleaned, uppercased stem starts with the prefix and whose uppercased
    /// extension starts with the given one. Only that folder is considered: a reference that
    /// joins to any other folder (`sub/X~1.PNG`, `../o/X~1.PNG`) stays unresolved. `joined` is
    /// the key `refs::resolve_target` looked up (already inside the pack).
    fn resolve_short_name(&self, source: &RelPath, joined: &str, text: &str) -> Option<FileEntry> {
        let last = text.rsplit(['/', '\\']).next()?;
        let short = ShortName::parse(last)?;
        let dir = folder_of(joined);
        if dir != folder_of(&source.key()) {
            return None;
        }
        let folders = self.folders.get_or_build(self.by_key.keys());
        let mut hits: Vec<&FileEntry> = folders
            .get(dir)?
            .iter()
            .filter_map(|k| self.by_key.get(k))
            .filter(|e| short.matches(e.rel.file_name()))
            .collect();
        hits.sort_by(|a, b| a.rel.file_name().cmp(b.rel.file_name()));
        hits.get(short.n - 1).map(|e| (*e).clone())
    }

    /// `unity-guid:` references of `source` resolve without reading (its folder's `.meta`
    /// files were scanned already through this view's memo).
    pub(crate) fn guid_ready(&self, source: &RelPath) -> bool {
        let dir = folder_of(&source.key()).to_owned();
        self.guids.by_dir.lock().contains_key(&dir)
    }

    fn resolve_guid(
        &self,
        source: &RelPath,
        guid: &str,
        transient: &Cell<bool>,
    ) -> Result<FileEntry, String> {
        if source.ext_lower().as_deref() != Some("mat") {
            return Err("unresolved:unity_guid_outside_mat".into());
        }
        let guid = guid.trim().to_ascii_lowercase();
        if guid.len() != 32 || !guid.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("unresolved:bad_guid".into());
        }
        let dir = folder_of(&source.key()).to_owned();
        let memo = self.guids.by_dir.lock().get(&dir).cloned();
        let map = match memo {
            Some(m) => m,
            None => {
                let (m, passing) = self.scan_metas(&dir);
                let m = Arc::new(m);
                if passing {
                    transient.set(true);
                } else {
                    self.guids.by_dir.lock().insert(dir, m.clone());
                }
                m
            }
        };
        let target = map
            .get(&guid)
            .ok_or_else(|| "unresolved:guid_not_found".to_owned())?;
        self.by_key
            .get(target)
            .cloned()
            .ok_or_else(|| "not in the manifest".to_owned())
    }

    /// GUID -> target key from the `.meta` files around `dir` (§19.25.4): the folder itself
    /// first, then its parent, then the parent's other direct subfolders; at most
    /// [`MAX_META_FILES`] files of at most [`MAX_META_BYTES`]. The flag is true when a file could
    /// not be read for a passing reason.
    fn scan_metas(&self, dir: &str) -> (HashMap<String, String>, bool) {
        let parent = folder_of(dir);
        let rank = |k: &str| -> Option<u8> {
            let f = folder_of(k);
            if f == dir {
                Some(0)
            } else if f == parent {
                Some(1)
            } else if !f.is_empty() && folder_of(f) == parent {
                Some(2)
            } else {
                None
            }
        };
        let mut metas: Vec<(u8, &String, &FileEntry)> = self
            .by_key
            .iter()
            .filter(|(k, e)| k.ends_with(".meta") && e.size <= MAX_META_BYTES)
            .filter_map(|(k, e)| rank(k).map(|r| (r, k, e)))
            .collect();
        metas.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(b.1)));
        metas.truncate(MAX_META_FILES);
        let mut out: HashMap<String, String> = HashMap::new();
        let mut passing = false;
        for (_, k, e) in metas {
            match self.read(e, MAX_META_BYTES) {
                Ok(bytes) => {
                    if let Some(g) = meta_guid(&bytes) {
                        let target = k[..k.len() - ".meta".len()].to_owned();
                        out.entry(g).or_insert(target);
                    }
                }
                Err(err) => passing |= err.is_transient(),
            }
        }
        (out, passing)
    }

    pub(crate) fn read(&self, e: &FileEntry, max: u64) -> Result<Vec<u8>, ReadFail> {
        read_entry(self.roots, self.pack, e, max)
    }

    /// A fetcher for the file `source`: the reference is resolved exactly as
    /// `asset_core::refs` resolves references (joined to the source's folder, `..` only while
    /// inside the pack, no absolute paths or schemes), must name a file of this view, and is
    /// read with the size and hash check. At most `limit` bytes are served in total, counting a
    /// file once however often it is asked for (memoized by resolved key), and at most
    /// [`MAX_FETCH_CALLS`] calls are answered (FE-4 M3).
    pub(crate) fn fetcher<'s>(
        &'s self,
        source: &'s RelPath,
        mode: UriMode,
        limit: u64,
    ) -> Fetcher<'s> {
        Fetcher {
            view: self,
            source,
            mode,
            limit,
            used: Cell::new(0),
            calls: Cell::new(0),
            memo: RefCell::new(HashMap::new()),
            memo_bytes: Cell::new(0),
            transient: Cell::new(false),
        }
    }
}

/// Most fetch calls one fetcher answers (a glTF with a million buffers must not mean a million
/// opens).
pub(crate) const MAX_FETCH_CALLS: u32 = 4096;
/// Memoized bytes per fetcher (the byte limit still counts each file once).
const MEMO_BYTES: u64 = 64 * 1024 * 1024;

/// See [`PackView::fetcher`]. Not `Sync`: one per file being analyzed or rendered.
pub(crate) struct Fetcher<'s> {
    view: &'s PackView<'s>,
    source: &'s RelPath,
    mode: UriMode,
    limit: u64,
    used: Cell<u64>,
    calls: Cell<u32>,
    memo: RefCell<HashMap<String, Vec<u8>>>,
    memo_bytes: Cell<u64>,
    transient: Cell<bool>,
}

impl Fetcher<'_> {
    /// True when some companion could not be read for a reason that may go away (file missing
    /// or locked, pack offline, changed on disk): whatever was made from this fetch must not
    /// be cached under a content key (FE-4 H2, M5).
    pub(crate) fn transient(&self) -> bool {
        self.transient.get()
    }

    pub(crate) fn call(&self, uri: &str) -> Result<Vec<u8>, String> {
        let n = self.calls.get().saturating_add(1);
        self.calls.set(n);
        if n > MAX_FETCH_CALLS {
            return Err("limit:fetch_calls".into());
        }
        let entry = self
            .view
            .resolve_dep(self.source, uri, self.mode, &self.transient)?;
        let key = entry.rel.key();
        if let Some(b) = self.memo.borrow().get(&key) {
            return Ok(b.clone());
        }
        let before = self.used.get();
        if before.saturating_add(entry.size) > self.limit {
            return Err("limit:fetch_bytes".into());
        }
        self.used.set(before + entry.size);
        match self.view.read(&entry, self.limit) {
            Ok(bytes) => {
                if self.memo_bytes.get() + entry.size <= MEMO_BYTES {
                    self.memo_bytes.set(self.memo_bytes.get() + entry.size);
                    self.memo.borrow_mut().insert(key, bytes.clone());
                }
                Ok(bytes)
            }
            Err(e) => {
                if e.is_transient() {
                    self.transient.set(true);
                }
                Err(e.to_string())
            }
        }
    }
}

/// 16 MiB stack, as Iconarium's `with_render_stack`: parsers and rasterizers recurse. A panic
/// comes back as `Err("panic")`.
pub(crate) fn on_big_stack<T: Send>(f: impl FnOnce() -> T + Send) -> Result<T, String> {
    std::thread::scope(|s| {
        let handle = std::thread::Builder::new()
            .stack_size(16 * 1024 * 1024)
            .spawn_scoped(s, move || {
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(f))
            })
            .map_err(|e| format!("cannot start a worker thread: {e}"))?;
        match handle.join() {
            Ok(Ok(v)) => Ok(v),
            _ => Err("panic".to_owned()),
        }
    })
}

/// Default worker count: available parallelism, at most 8.
pub(crate) fn default_threads() -> usize {
    std::thread::available_parallelism()
        .map(|n| n.get().min(8))
        .unwrap_or(2)
}

// ------------------------------------------------------------------------------------------
// The analyze run
// ------------------------------------------------------------------------------------------

/// One analysis to do: a blob and the analyzer for it, with every manifest file that has these
/// bytes (the first one that reads and verifies is used).
struct Item {
    blob: BlobHash,
    analyzer: &'static str,
    version: u32,
    copies: Vec<FileEntry>,
}

struct PackPlan {
    slug: String,
    pack: PackId,
    /// Files with an analyzer in the current release.
    files: u64,
    /// Distinct (blob, analyzer) pairs among them.
    blobs: u64,
    cached: u64,
    by_analyzer: BTreeMap<String, u64>,
    /// Blobs without a current row.
    items: Vec<Item>,
    /// `(blob, analyzer)` pairs found current at plan time: finished items of the job, claimed by
    /// [`analyze_finish`] (§19.26.11).
    current: Vec<(BlobHash, &'static str)>,
    /// Every hashed file of the manifest: what a model may fetch.
    all: Vec<FileEntry>,
}

enum ItemResult {
    Row { json: String, failed: bool },
    Missing,
    Changed,
}

/// Packs with an available root, and the slugs of those without.
type Selected = (Vec<(String, PackId)>, Vec<String>);

/// Packs to run: the requested ones (every one must exist in the catalog), or all; split into
/// those whose root is available here and those that are not.
fn select_packs(
    catalog: &Path,
    roots: &Roots,
    requested: &[String],
) -> Result<Selected, CatalogError> {
    let all = build::list_pack_slugs(catalog).map_err(map_data)?;
    let wanted: Vec<String> = if requested.is_empty() {
        all
    } else {
        let mut v: Vec<String> = Vec::new();
        for p in requested {
            if !all.contains(p) {
                return Err(CatalogError::NotFound(format!(
                    "no pack {p} in the catalog"
                )));
            }
            if !v.contains(p) {
                v.push(p.clone());
            }
        }
        v
    };
    let (mut available, mut unavailable) = (Vec::new(), Vec::new());
    for slug in wanted {
        let pack: PackId = slug.parse().map_err(map_core)?;
        if roots.root(&pack).is_ok() {
            available.push((slug, pack));
        } else {
            unavailable.push(slug);
        }
    }
    Ok((available, unavailable))
}

/// Read the committed manifest of a pack and decide what is to be analyzed. Reads no asset file.
fn plan_pack(
    catalog: &Path,
    slug: &str,
    pack: &PackId,
    current: &HashMap<(String, String), i64>,
    force: bool,
) -> Result<Option<PackPlan>, CatalogError> {
    let dir = build::packs_dir(catalog).join(slug);
    let Some((version, _seq)) = committed_release(&dir.join(LEDGER_NAME)).map_err(map_data)? else {
        return Ok(None);
    };
    let manifest = Manifest::read(&manifest_path(&dir, &version)).map_err(map_data)?;
    let mut plan = PackPlan {
        slug: slug.to_owned(),
        pack: pack.clone(),
        files: 0,
        blobs: 0,
        cached: 0,
        by_analyzer: BTreeMap::new(),
        items: Vec::new(),
        current: Vec::new(),
        all: Vec::with_capacity(manifest.entries.len()),
    };
    let mut at: HashMap<(BlobHash, &'static str), usize> = HashMap::new();
    let mut seen_cached: HashSet<(BlobHash, &'static str)> = HashSet::new();
    for e in &manifest.entries {
        let Some(hash) = e.blake3 else { continue };
        let entry = FileEntry {
            rel: e.path.clone(),
            size: e.size,
            hash,
        };
        plan.all.push(entry.clone());
        let ext = e.path.ext_lower().unwrap_or_default();
        let Some((analyzer, ver)) = analyzer_for(&ext) else {
            continue;
        };
        plan.files += 1;
        let key = (hash, analyzer);
        if let Some(&i) = at.get(&key) {
            plan.items[i].copies.push(entry);
            continue;
        }
        if seen_cached.contains(&key) {
            continue;
        }
        plan.blobs += 1;
        let has_row = !force
            && current.get(&(hash.to_string(), analyzer.to_owned())) == Some(&i64::from(ver));
        if has_row {
            plan.cached += 1;
            *plan.by_analyzer.entry(analyzer.to_owned()).or_default() += 1;
            plan.current.push(key);
            seen_cached.insert(key);
        } else {
            at.insert(key, plan.items.len());
            plan.items.push(Item {
                blob: hash,
                analyzer,
                version: ver,
                copies: vec![entry],
            });
        }
    }
    Ok(Some(plan))
}

/// Analyze one blob: the first copy that reads and verifies.
fn process(view: &PackView<'_>, item: &Item, limits: &Limits) -> ItemResult {
    let mut changed = false;
    for e in &item.copies {
        match view.read(e, limits.max_file_bytes) {
            Ok(bytes) => {
                let ext = e.rel.ext_lower().unwrap_or_default();
                let mode = if matches!(ext.as_str(), "gltf" | "glb") {
                    UriMode::GltfRaw
                } else {
                    UriMode::AsIs
                };
                let fetcher = view.fetcher(&e.rel, mode, limits.max_fetch_bytes);
                let fetch = |u: &str| fetcher.call(u);
                let out = asset_analyze::analyze(&ext, e.rel.stem(), &bytes, &fetch, limits);
                // A companion that could not be read for a passing reason (offline, locked,
                // changed) must not leave a row behind: the row is keyed by this blob alone and
                // would hide the companion's facts for good (FE-4 M5). Counted as `missing`.
                if fetcher.transient() {
                    return ItemResult::Missing;
                }
                return match out {
                    Some(mut env) => {
                        if ext == "mat" {
                            record_guid_targets(view, &e.rel, &mut env);
                        }
                        row_of(&env)
                    }
                    None => ItemResult::Missing,
                };
            }
            Err(ReadFail::TooLarge) => {
                return row_of(&asset_analyze::failed(
                    item.analyzer,
                    item.version,
                    "limit:file_bytes",
                ));
            }
            Err(ReadFail::Changed) => changed = true,
            Err(e) => tracing::debug!("analyze: {}: {e}", item.copies[0].rel),
        }
    }
    if changed {
        ItemResult::Changed
    } else {
        ItemResult::Missing
    }
}

/// Field of a `unity-guid:` entry of `facts.deps` with the key of the file the GUID resolved to
/// in this pack, and the field with the BLAKE3 of the `.meta` file that named it (FE-7 D3).
pub(crate) const DEP_TARGET: &str = "target";
pub(crate) const DEP_META: &str = "meta";

/// FE-7 D3: write into a MAT row which file each `unity-guid:` dependency resolved to (and the
/// `.meta` blob that said so), so a later process computes the render key from the row without
/// scanning `.meta` files. The GUIDs were resolved by the analysis's own fetches, so this reads
/// nothing. A reader uses a target only if the same `.meta` blob sits beside it in its manifest.
fn record_guid_targets(view: &PackView<'_>, source: &RelPath, env: &mut AnalysisEnvelope) {
    let Some(deps) = env
        .facts
        .get_mut("deps")
        .and_then(serde_json::Value::as_array_mut)
    else {
        return;
    };
    let transient = Cell::new(false);
    for d in deps {
        let Some(uri) = d.get("uri").and_then(serde_json::Value::as_str) else {
            continue;
        };
        if !uri.starts_with(UNITY_GUID) || !view.guid_ready(source) {
            continue;
        }
        let Ok(e) = view.resolve_dep(source, uri, UriMode::AsIs, &transient) else {
            continue;
        };
        let key = e.rel.key();
        let Some(meta) = view.by_key.get(&format!("{key}.meta")) else {
            continue;
        };
        if let Some(o) = d.as_object_mut() {
            o.insert(DEP_TARGET.into(), serde_json::Value::String(key));
            o.insert(
                DEP_META.into(),
                serde_json::Value::String(meta.hash.to_string()),
            );
        }
    }
}

fn row_of(env: &AnalysisEnvelope) -> ItemResult {
    match serde_json::to_string(env) {
        Ok(json) => ItemResult::Row {
            json,
            failed: env.status == AnalysisStatus::Failed,
        },
        Err(_) => ItemResult::Missing,
    }
}

/// One pack of an analysis job: what its items may read.
struct JobPack {
    slug: String,
    pack: PackId,
    /// Every hashed file of the manifest, by key: what a model may fetch.
    files: HashMap<String, FileEntry>,
}

/// A planned analysis job (contract v5 §19.24.1): one flat item list (packs in selection order,
/// then manifest order, one item per (blob, analyzer)), the cursor and the counts so far. Opaque;
/// built by [`analyze_plan`], advanced by [`analyze_step`], closed by [`analyze_finish`].
pub struct AnalyzeJob {
    started: Instant,
    catalog: std::path::PathBuf,
    roots: Roots,
    packs: Vec<JobPack>,
    /// (index into `packs` and `report.packs`, item)
    items: Vec<(usize, Item)>,
    /// Every index below `next` has been processed.
    next: usize,
    /// Rows written so far (the index is synced once, at the end, when this is not 0).
    written: u64,
    /// `(blob, analyzer)` of the job's finished items (§19.26.11): found current at plan time,
    /// then each item whose row was written. Claimed by [`analyze_finish`].
    finished: HashSet<(BlobHash, &'static str)>,
    threads: usize,
    limits: Limits,
    report: AnalyzeReport,
}

impl std::fmt::Debug for AnalyzeJob {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AnalyzeJob")
            .field("packs", &self.packs.len())
            .field("done", &self.next)
            .field("total", &self.items.len())
            .field("written", &self.written)
            .finish()
    }
}

impl AnalyzeJob {
    /// Plan items finished (the processed set is a prefix of the plan).
    pub fn done(&self) -> u64 {
        self.next as u64
    }

    /// Plan length.
    pub fn total(&self) -> u64 {
        self.items.len() as u64
    }

    /// Every plan item has been processed.
    pub fn complete(&self) -> bool {
        self.next >= self.items.len()
    }
}

/// Plan an analysis job (contract v5 §19.24.1): loads `analysis_versions` once and reads each
/// selected pack's manifest once.
pub fn analyze_plan(cfg: &Config, req: &AnalyzeRequest) -> Result<AnalyzeJob, CatalogError> {
    let started = Instant::now();
    let catalog = cfg.catalog()?.to_path_buf();
    cfg.ensure_dirs()?;
    let roots = Roots::load(&cfg.roots).map_err(map_data)?;
    let (selected, unavailable) = select_packs(&catalog, &roots, &req.packs)?;
    let current = if req.force {
        HashMap::new()
    } else {
        job_event("analysis_versions");
        cache::analysis_versions(&cfg.cache).map_err(map_core)?
    };
    let mut report = AnalyzeReport {
        complete: true,
        packs: Vec::new(),
        unavailable,
        elapsed_ms: 0,
        warnings: Vec::new(),
    };
    let mut packs = Vec::new();
    let mut items = Vec::new();
    let mut finished = HashSet::new();
    for (slug, pack) in &selected {
        job_event("manifest");
        match plan_pack(&catalog, slug, pack, &current, req.force) {
            Ok(Some(mut plan)) => {
                let at = packs.len();
                report.packs.push(AnalyzePack {
                    pack: plan.slug.clone(),
                    files: plan.files,
                    blobs: plan.blobs,
                    analyzed: 0,
                    cached: plan.cached,
                    failed: 0,
                    changed_on_disk: 0,
                    missing: 0,
                    by_analyzer: std::mem::take(&mut plan.by_analyzer),
                });
                items.extend(plan.items.drain(..).map(|it| (at, it)));
                finished.extend(plan.current.drain(..));
                packs.push(JobPack {
                    slug: plan.slug,
                    pack: plan.pack,
                    files: by_key(plan.all),
                });
            }
            Ok(None) => {}
            Err(e) => report.warnings.push(format!("{slug}: not analyzed: {e}")),
        }
    }
    Ok(AnalyzeJob {
        started,
        catalog,
        roots,
        packs,
        items,
        next: 0,
        written: 0,
        finished,
        threads: req.threads.max(1),
        limits: req.limits.clone(),
        report,
    })
}

/// One budgeted step of a planned analysis job (contract v5 §19.24.1). Never syncs the index;
/// `Progress.done` / `total` are cumulative over the whole job.
///
/// Workers check the deadline before claiming the next plan index and always finish a claimed
/// one; rows are committed every 256 files and at the end of the step. A step after completion
/// is a no-op.
pub fn analyze_step(
    cfg: &Config,
    job: &mut AnalyzeJob,
    budget: Option<Duration>,
    progress: &(dyn Fn(&Progress) + Sync),
) -> Result<(), CatalogError> {
    let total = job.items.len();
    if job.next >= total {
        return Ok(());
    }
    let deadline = budget.map(|b| Instant::now() + b);
    let base = job.next;
    let next = AtomicUsize::new(base);
    let stop = std::sync::atomic::AtomicBool::new(false);
    let threads = job.threads.clamp(1, total - base);
    let (items, packs, limits) = (&job.items, &job.packs, &job.limits);
    let views: Vec<PackView<'_>> = packs
        .iter()
        .map(|p| PackView::borrowed(&job.roots, &p.pack, &p.files))
        .collect();
    let report = &mut job.report;
    let finished_rows = &mut job.finished;
    let mut written = 0u64;
    let (tx, rx) = mpsc::channel::<(usize, ItemResult)>();
    let mut finished = 0usize;
    let mut buffer: Vec<cache::AnalysisRow> = Vec::new();
    let mut write_error: Option<CatalogError> = None;
    let mut last_progress = Instant::now();
    let mut last_pack: Option<usize> = None;
    let emit = |done: usize, pack: Option<usize>| {
        progress(&Progress {
            job: "analyze".into(),
            stage: "files".into(),
            pack: pack.map(|p| packs[p].slug.clone()),
            done: done as u64,
            total: total as u64,
        });
    };
    let mut started = 0usize;
    let mut spawn_error: Option<std::io::Error> = None;
    std::thread::scope(|s| {
        for _ in 0..threads {
            let tx = tx.clone();
            let (views, next, stop) = (&views, &next, &stop);
            let builder = std::thread::Builder::new().stack_size(16 * 1024 * 1024);
            let spawned = if FAIL_SPAWNS.load(Ordering::SeqCst) {
                Err(std::io::Error::other(
                    "worker spawns disabled by the test hook",
                ))
            } else {
                builder.spawn_scoped(s, move || loop {
                    if stop.load(Ordering::Relaxed) || deadline.is_some_and(|d| Instant::now() >= d)
                    {
                        break;
                    }
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    let Some((p, item)) = items.get(i) else { break };
                    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        process(&views[*p], item, limits)
                    }))
                    .unwrap_or_else(|_| {
                        row_of(&asset_analyze::failed(item.analyzer, item.version, "panic"))
                    });
                    if tx.send((i, res)).is_err() {
                        break;
                    }
                })
            };
            match spawned {
                Ok(_) => started += 1,
                Err(e) => {
                    tracing::warn!("analyze: cannot start a worker: {e}");
                    spawn_error = Some(e);
                }
            }
        }
        drop(tx);
        for (i, res) in rx {
            finished += 1;
            let (p, item) = &items[i];
            last_pack = Some(*p);
            let out = &mut report.packs[*p];
            match res {
                ItemResult::Row { json, failed } => {
                    out.analyzed += 1;
                    written += 1;
                    if failed {
                        out.failed += 1;
                    }
                    *out.by_analyzer.entry(item.analyzer.to_owned()).or_default() += 1;
                    finished_rows.insert((item.blob, item.analyzer));
                    buffer.push((
                        item.blob.to_string(),
                        item.analyzer.to_owned(),
                        item.version,
                        json,
                    ));
                    if buffer.len() >= 256 {
                        if let Err(e) = cache::analysis_put_many(&cfg.cache, &buffer) {
                            write_error.get_or_insert(map_core(e));
                            stop.store(true, Ordering::Relaxed);
                        }
                        buffer.clear();
                    }
                }
                ItemResult::Missing => out.missing += 1,
                ItemResult::Changed => out.changed_on_disk += 1,
            }
            if last_progress.elapsed() >= Duration::from_millis(100) {
                last_progress = Instant::now();
                emit(base + finished, last_pack);
            }
        }
    });
    if let Err(e) = cache::analysis_put_many(&cfg.cache, &buffer) {
        write_error.get_or_insert(map_core(e));
    }
    // FE-7 L7: with no worker the step would return without progress and a caller that loops
    // until the job is complete would spin. The parsers need the 16 MiB stack a worker has, so
    // the calling thread does not stand in; the step fails instead and the job ends.
    if started == 0 {
        let why = spawn_error.map_or_else(|| "no worker".to_owned(), |e| e.to_string());
        return Err(CatalogError::Io(std::io::Error::other(format!(
            "analyze: cannot start any worker thread ({why})"
        ))));
    }
    // Every claimed index was finished, and claims are consecutive from `base`.
    let new_next = next.load(Ordering::SeqCst).min(total);
    debug_assert_eq!(new_next - base, finished);
    emit(new_next, last_pack);
    job.next = new_next;
    job.written += written;
    match write_error {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

/// Close an analysis job (contract v5 §19.24.1): runs `sync_index` once if any row was written
/// (a failure is a warning) and returns the job's report. Called on cancel too.
pub fn analyze_finish(cfg: &Config, job: AnalyzeJob) -> AnalyzeReport {
    let mut report = job.report;
    report.complete = job.next >= job.items.len();
    for p in &report.packs {
        if p.changed_on_disk > 0 {
            report.warnings.push(format!(
                "{}: {} file(s) differ from the manifest (changed on disk) and were not analyzed",
                p.pack, p.changed_on_disk
            ));
        }
    }
    // §19.26.11: before the sync, claim every finished item for each pack of the job whose
    // current manifest has the blob, with the row's (version, created_at). Only claimed rows move
    // a pack's signature, so the sync reloads the packs of this job and no other.
    let claimed = claim_finished(cfg, &job.packs, &job.finished);
    let claims_changed = match claimed {
        Ok(n) => n > 0,
        Err(e) => {
            report
                .warnings
                .push(format!("analysis claims were not recorded: {e}"));
            false
        }
    };
    if job.written > 0 || claims_changed {
        // Facts reach the index through the pack signature's analysis marker (§19.2.6).
        job_event("sync_index");
        if let Err(e) = crate::reader::sync_index(&job.catalog, cfg, job.roots) {
            report
                .warnings
                .push(format!("the index sync after analyze failed: {e}"));
        }
    }
    report.elapsed_ms = job.started.elapsed().as_millis() as u64;
    report
}

/// The claims of a job's finished items (§19.26.11), written in one transaction. Returns the
/// number of claims inserted or changed.
fn claim_finished(
    cfg: &Config,
    packs: &[JobPack],
    finished: &HashSet<(BlobHash, &'static str)>,
) -> Result<usize, CatalogError> {
    if finished.is_empty() {
        return Ok(0);
    }
    let mut claims: Vec<(String, String, String)> = Vec::new();
    for p in packs {
        let blobs: HashSet<BlobHash> = p.files.values().map(|e| e.hash).collect();
        for (blob, analyzer) in finished {
            if blobs.contains(blob) {
                claims.push((p.slug.clone(), blob.to_string(), (*analyzer).to_owned()));
            }
        }
    }
    claims.sort();
    let conn = asset_core::index::schema::open_cache(&cfg.cache).map_err(map_core)?;
    asset_core::index::schema::claim_analysis(&conn, &claims).map_err(map_core)
}

/// Analyze the files of the selected packs' current releases into `cache.sqlite3`.
///
/// `analyzed` counts the rows written by this run (a `failed` row is a row: `failed` says how many
/// of them), so `analyzed + cached + changed_on_disk + missing == blobs` for a complete run.
///
/// Contract v5 §19.24.1: [`analyze_plan`], one [`analyze_step`] with `req.budget`, then
/// [`analyze_finish`].
pub fn analyze(
    cfg: &Config,
    req: &AnalyzeRequest,
    progress: &(dyn Fn(&Progress) + Sync),
) -> Result<AnalyzeReport, CatalogError> {
    let mut job = analyze_plan(cfg, req)?;
    analyze_step(cfg, &mut job, req.budget, progress)?;
    Ok(analyze_finish(cfg, job))
}

/// Blobs per pack still without a current analysis row (app status bar, `doctor`). Only packs
/// whose root is available on this machine are listed.
pub fn pending(cfg: &Config) -> Result<BTreeMap<String, u64>, CatalogError> {
    let catalog = cfg.catalog()?.to_path_buf();
    cfg.ensure_dirs()?;
    let roots = Roots::load(&cfg.roots).map_err(map_data)?;
    let (selected, _) = select_packs(&catalog, &roots, &[])?;
    let current = cache::analysis_versions(&cfg.cache).map_err(map_core)?;
    let mut out = BTreeMap::new();
    for (slug, pack) in &selected {
        if let Ok(Some(p)) = plan_pack(&catalog, slug, pack, &current, false) {
            out.insert(slug.clone(), p.items.len() as u64);
        }
    }
    Ok(out)
}

/// One representation's analysis for `get_asset include_analysis` and the app detail panel.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct RepAnalysis {
    pub format: String,
    pub path: String,
    pub analyzer: String,
    /// `ok` | `partial` | `failed` | `missing` (not analyzed yet).
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The envelope's `index` and `facts` objects (untrusted strings inside are data).
    pub facts: serde_json::Value,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct AssetAnalysis {
    pub reps: Vec<RepAnalysis>,
    /// Serialized size capped at 20 KB (§10): long lists are cut and this is set.
    pub truncated: bool,
}

/// Cut size of the analysis block of `get_asset` / `show` (§10, §19.2.9).
pub const MAX_ANALYSIS_BYTES: usize = 20 * 1024;

/// Lists longer than this are cut first; the cap halves until the block fits.
const LIST_CAP: usize = 64;

fn cap_lists(v: &mut serde_json::Value, cap: usize) -> bool {
    use serde_json::Value;
    match v {
        Value::Array(a) => {
            let mut cut = a.len() > cap;
            a.truncate(cap);
            for x in a.iter_mut() {
                cut |= cap_lists(x, cap);
            }
            cut
        }
        Value::Object(m) => {
            let mut cut = false;
            for x in m.values_mut() {
                cut |= cap_lists(x, cap);
            }
            cut
        }
        _ => false,
    }
}

fn status_name(s: AnalysisStatus) -> &'static str {
    match s {
        AnalysisStatus::Ok => "ok",
        AnalysisStatus::Partial => "partial",
        AnalysisStatus::Failed => "failed",
    }
}

fn size_of(a: &AssetAnalysis) -> usize {
    serde_json::to_vec(a).map_or(usize::MAX, |v| v.len())
}

/// Read from the cache only; never analyzes.
pub fn asset_analysis(reader: &CatalogReader, id: &str) -> Result<AssetAnalysis, CatalogError> {
    let rec = reader.asset_rows(id)?;
    let mut wanted: Vec<(String, String, &'static str, u32, String)> = Vec::new();
    for r in &rec.reps {
        let ext = Path::new(&r.rel)
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        if let Some((analyzer, version)) = analyzer_for(&ext) {
            wanted.push((
                r.format.clone(),
                r.rel.clone(),
                analyzer,
                version,
                r.hash.clone(),
            ));
        }
    }
    let pairs: Vec<(String, String)> = wanted
        .iter()
        .map(|w| (w.4.clone(), w.2.to_owned()))
        .collect();
    // An unreadable cache is a miss (I6).
    let rows = cache::analysis_get_many(&reader.config().cache, &pairs)
        .unwrap_or_else(|_| vec![None; pairs.len()]);
    let mut reps = Vec::with_capacity(wanted.len());
    for ((format, path, analyzer, version, _), row) in wanted.into_iter().zip(rows) {
        let env = row
            .filter(|(v, _)| *v == i64::from(version))
            .and_then(|(_, json)| parse_envelope(&json));
        reps.push(match env {
            Some(env) => {
                // Facts are text read from the file: display-cleaned here, the one place for
                // every surface (FE-7 L10).
                let mut facts = serde_json::json!({
                    "index": serde_json::to_value(&env.index).unwrap_or_default(),
                    "facts": env.facts,
                });
                asset_core::facts::display_value(&mut facts);
                RepAnalysis {
                    format,
                    path,
                    analyzer: analyzer.to_owned(),
                    status: status_name(env.status).to_owned(),
                    reason: env
                        .reason
                        .map(|r| asset_core::facts::display_text(&r).into_owned()),
                    facts,
                }
            }
            None => RepAnalysis {
                format,
                path,
                analyzer: analyzer.to_owned(),
                status: "missing".to_owned(),
                reason: None,
                facts: serde_json::Value::Null,
            },
        });
    }
    let mut out = AssetAnalysis {
        reps,
        truncated: false,
    };
    // Lists are cut at LIST_CAP; then the cap halves until the block is <= 20 KB.
    let mut cap = LIST_CAP;
    loop {
        for r in &mut out.reps {
            out.truncated |= cap_lists(&mut r.facts, cap);
        }
        if size_of(&out) <= MAX_ANALYSIS_BYTES || cap <= 1 {
            break;
        }
        cap /= 2;
    }
    while size_of(&out) > MAX_ANALYSIS_BYTES && out.reps.len() > 1 {
        out.reps.pop();
        out.truncated = true;
    }
    if size_of(&out) > MAX_ANALYSIS_BYTES {
        if let Some(r) = out.reps.first_mut() {
            r.facts = serde_json::Value::Null;
            out.truncated = true;
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixture {
        _dir: tempfile::TempDir,
        root: std::path::PathBuf,
        roots: Roots,
        pack: PackId,
    }

    fn fixture(files: &[(&str, &[u8])]) -> (Fixture, Vec<FileEntry>) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let mut entries = Vec::new();
        for (rel, bytes) in files {
            if let Some(dir) = root.join(rel).parent() {
                std::fs::create_dir_all(dir).unwrap();
            }
            std::fs::write(root.join(rel), bytes).unwrap();
            entries.push(FileEntry {
                rel: RelPath::parse(rel).unwrap(),
                size: bytes.len() as u64,
                hash: BlobHash::of(bytes),
            });
        }
        let pack: PackId = "pk".parse().unwrap();
        let roots = Roots::from_map([(pack.clone(), root.clone())]);
        (
            Fixture {
                _dir: dir,
                root,
                roots,
                pack,
            },
            entries,
        )
    }

    #[test]
    fn fetcher_memoizes_counts_bytes_once_and_caps_calls() {
        let tex = vec![7u8; 1000];
        let (f, entries) = fixture(&[("m.gltf", b"{}"), ("t.png", &tex)]);
        let view = PackView::new(&f.roots, &f.pack, entries);
        let src = RelPath::parse("m.gltf").unwrap();
        // The byte limit admits the texture once, not twice.
        let fetcher = view.fetcher(&src, UriMode::AsIs, 1500);
        for spelling in ["t.png", "./t.png", "a/../t.png", "t.png"] {
            assert_eq!(fetcher.call(spelling).unwrap(), tex, "{spelling}");
        }
        assert!(!fetcher.transient());
        // 4096 calls in all; then a fixed refusal, whatever is asked.
        let mut last = Ok(Vec::new());
        for _ in 0..MAX_FETCH_CALLS {
            last = fetcher.call("t.png");
        }
        assert_eq!(last, Err("limit:fetch_calls".to_owned()));
    }

    #[test]
    fn missing_or_changed_companions_are_transient_unlisted_ones_are_not() {
        let (f, entries) = fixture(&[("m.gltf", b"{}"), ("a.bin", b"aaaa"), ("b.bin", b"bbbb")]);
        let view = PackView::new(&f.roots, &f.pack, entries);
        let src = RelPath::parse("m.gltf").unwrap();

        let fetcher = view.fetcher(&src, UriMode::AsIs, 1 << 20);
        assert!(fetcher.call("nope.bin").is_err());
        assert!(!fetcher.transient(), "not in the manifest: permanent");

        std::fs::remove_file(f.root.join("a.bin")).unwrap();
        let fetcher = view.fetcher(&src, UriMode::AsIs, 1 << 20);
        assert!(fetcher.call("a.bin").is_err());
        assert!(fetcher.transient(), "listed but gone: may come back");

        std::fs::write(f.root.join("b.bin"), b"BBBB").unwrap();
        let fetcher = view.fetcher(&src, UriMode::AsIs, 1 << 20);
        assert!(fetcher.call("b.bin").is_err());
        assert!(fetcher.transient(), "changed on disk");
    }

    /// Contract v5 §19.25.8 item 1: synthetic names only.
    #[test]
    fn dos_short_names_resolve_within_the_folder() {
        let (f, entries) = fixture(&[
            ("m/barrel.3ds", b"3ds"),
            ("m/barrel_diffuse.png", b"diffuse"),
            ("m/Barrel normal.png", b"normal"),
            ("m/barrel.txt", b"txt"),
            ("m/crate.png", b"crate"),
            ("other/stone_wall.png", b"outside"),
            ("m/sub/stone_floor.png", b"below"),
        ]);
        let view = PackView::new(&f.roots, &f.pack, entries);
        let src = RelPath::parse("m/barrel.3ds").unwrap();
        let fetcher = view.fetcher(&src, UriMode::AsIs, 1 << 20);
        // Sorted by byte order of the original names: "Barrel normal.png" < "barrel_diffuse.png".
        assert_eq!(fetcher.call("BARREL~1.PNG").unwrap(), b"normal");
        assert_eq!(fetcher.call("barrel~2.png").unwrap(), b"diffuse");
        // The extension narrows: only one `.TXT`.
        assert_eq!(fetcher.call("BARREL~1.TXT").unwrap(), b"txt");
        assert!(fetcher.call("BARREL~2.TXT").is_err());
        // No third PNG: unresolved, with the plain not-found reason.
        assert_eq!(
            fetcher.call("BARREL~3.PNG"),
            Err("unresolved:not_found".to_owned())
        );
        // Never outside the source's folder: not a sibling, the parent or a subfolder, even
        // where a file there would qualify.
        for uri in [
            "STONE~1.PNG",
            "../other/STONE~1.PNG",
            "../STONE~1.PNG",
            "sub/STONE~1.PNG",
            "sub\\STONE~1.PNG",
        ] {
            assert_eq!(
                fetcher.call(uri),
                Err("unresolved:not_found".to_owned()),
                "{uri}"
            );
        }
        // Spellings that join back to the source's folder are the same folder.
        assert_eq!(fetcher.call("./BARREL~2.PNG").unwrap(), b"diffuse");
        assert_eq!(fetcher.call("../m/BARREL~2.PNG").unwrap(), b"diffuse");
        // Escapes stay refused before any 8.3 lookup.
        assert_eq!(
            fetcher.call("../../BARREL~1.PNG"),
            Err("unresolved:escapes_pack".to_owned())
        );
        // An exact name still wins over the alias rules.
        assert_eq!(fetcher.call("CRATE.PNG").unwrap(), b"crate");
    }

    #[test]
    fn short_name_pattern() {
        let p = |s: &str| ShortName::parse(s).map(|n| (n.prefix, n.n, n.ext));
        assert_eq!(p("BARREL~1.PNG"), Some(("BARREL".into(), 1, "PNG".into())));
        assert_eq!(p("ab~12"), Some(("AB".into(), 12, String::new())));
        assert_eq!(p("ab~3."), Some(("AB".into(), 3, String::new())));
        for bad in [
            "BARRELS~1.PNG",
            "~1.PNG",
            "AB~0.PNG",
            "AB~01.PNG",
            "AB~123.PNG",
            "AB~1.PNGX",
            "AB~1.P.G",
            "A.B~1.PNG",
            "AB~1X.PNG",
            "AB~.PNG",
            "barrel_diffuse.png",
        ] {
            assert_eq!(p(bad), None, "{bad}");
        }
        let n = ShortName::parse("BAR~1.JP").unwrap();
        assert!(n.matches("bar.jpeg"));
        assert!(n.matches("B a.r+;=[]x.JPG"));
        assert!(!n.matches("bar.png"));
        assert!(!n.matches("ba.jpg"));
    }

    #[cfg(unix)]
    #[test]
    fn a_fifo_in_place_of_a_file_does_not_block() {
        let (f, entries) = fixture(&[("a.bin", b"aaaa")]);
        let path = f.root.join("a.bin");
        std::fs::remove_file(&path).unwrap();
        let made = std::process::Command::new("mkfifo").arg(&path).status();
        if !made.is_ok_and(|s| s.success()) {
            return; // no mkfifo here
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let (roots, pack, e) = (f.roots.clone(), f.pack.clone(), entries[0].clone());
        std::thread::spawn(move || {
            let _ = tx.send(read_entry(&roots, &pack, &e, 1 << 20).is_err());
        });
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(10)),
            Ok(true),
            "reading a FIFO must fail at once, not hang"
        );
    }
}
