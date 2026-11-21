//! Thumbnails and contact sheets for the CLI, the MCP server and the app (§19.3). Owner: WP-43.
//! Only the lead adds or removes submodules here.

pub mod cache;
pub mod source;
mod swfbody;

use std::borrow::Cow;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use asset_analyze::Limits;
use asset_core::index::read::{AssetRecord, FileRecord};
use asset_core::paths::Roots;
use asset_core::search::catalog::{Filters, SearchRequest, MAX_LIMIT};
use asset_core::types::{PackId, Status};
use asset_render::sheet::{Background, SheetCell, SheetOptions};
use asset_render::{encode, font_sample, image2d, model, placeholder, snap_size, waveform};
use asset_render::{Raster, RENDERER_VERSION};
use serde::{Deserialize, Serialize};

use crate::analysis::{
    default_threads, on_big_stack, FileEntry, FolderMemo, GuidMemo, PackView, Progress, ReadFail,
    UriMode, UNITY_GUID,
};
use crate::config::Config;
use crate::dto::{AssetDetail, CompanionDto, Hit, RepDto};
use crate::reader::CatalogReader;
use crate::CatalogError;

/// A thumbnail ready to serve.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Thumb {
    pub bytes: Vec<u8>,
    pub mime: &'static str,
    /// Render key (§19.3.2), for `ETag` and `?v=`.
    pub key: String,
    /// Served from a placeholder (unsupported source or failed render).
    pub placeholder: bool,
    pub problem: Option<String>,
    /// The bytes are fixed by the render key (FE-7 M2): a render, or the `no_preview` placeholder
    /// of a source without a renderer. Only these may be cached for good under a URL that names
    /// the key. Any placeholder that marks a problem (`io_error`, `refused`, `unavailable`, a
    /// failed render, remembered or not, a tombstone) is not: it can turn into a picture under
    /// the same key (the lock goes away, `thumbs --force`, the asset comes back).
    pub cacheable: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum PreviewBackground {
    #[default]
    Checker,
    White,
    Dark,
    Transparent,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreviewOptions {
    /// 64..=256 (128 default); 512 allowed for a single cell.
    pub cell: u32,
    pub background: PreviewBackground,
    pub numbers: bool,
}

impl Default for PreviewOptions {
    fn default() -> Self {
        PreviewOptions {
            cell: 128,
            background: PreviewBackground::Checker,
            numbers: true,
        }
    }
}

/// One legend line (`preview_assets` structured output, `preview --json`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct LegendCell {
    pub cell: u32,
    pub id: String,
    pub handle: String,
    pub name: String,
    pub kind: String,
    pub pack: String,
    pub formats: Vec<String>,
    /// Representation the cell shows (`gltf`, `png`, ...); absent for placeholders.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shown: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct PreviewLegend {
    pub width: u32,
    pub height: u32,
    pub cell: u32,
    pub columns: u32,
    pub cells: Vec<LegendCell>,
    /// Requested IDs or handles that did not resolve (not drawn).
    pub missing: Vec<String>,
    pub warnings: Vec<String>,
}

/// A planned thumbnail job (contract v5 §19.24.1): the frozen ID list and sizes, the cursor and
/// the counts so far. Opaque; built by [`PreviewService::warm_plan`], advanced by
/// [`PreviewService::warm_step`].
#[derive(Debug)]
pub struct WarmJob {
    /// Active asset IDs: selection order, then search order.
    ids: Vec<String>,
    /// The pack of each ID, as an index into `packs`.
    pack_of: Vec<u32>,
    /// Selected pack slugs.
    packs: Vec<String>,
    /// Snapped, sorted, deduplicated.
    sizes: Vec<u32>,
    threads: usize,
    force: bool,
    /// Every index below `next` has been processed.
    next: usize,
    rendered: u64,
    cached: u64,
    placeholders: u64,
    failed: u64,
    skipped: u64,
    bytes_written: u64,
    /// Render milliseconds of the thumbnails drawn so far (for p50 / p95).
    times: Vec<f64>,
    started: Instant,
}

impl WarmJob {
    /// Plan items finished (the processed set is a prefix of the plan).
    pub fn done(&self) -> u64 {
        self.next as u64
    }

    /// Plan length.
    pub fn total(&self) -> u64 {
        self.ids.len() as u64
    }

    /// Every plan item has been processed.
    pub fn complete(&self) -> bool {
        self.next >= self.ids.len()
    }

    /// The job's report so far (`complete` as [`WarmJob::complete`]).
    pub fn report(&self) -> ThumbsReport {
        let mut t = self.times.clone();
        t.sort_by(|a, b| a.total_cmp(b));
        let pct = |q: f64| -> f64 {
            if t.is_empty() {
                0.0
            } else {
                t[((q * t.len() as f64).ceil() as usize).clamp(1, t.len()) - 1]
            }
        };
        ThumbsReport {
            complete: self.complete(),
            assets: self.done(),
            rendered: self.rendered,
            cached: self.cached,
            placeholders: self.placeholders,
            failed: self.failed,
            skipped: self.skipped,
            bytes_written: self.bytes_written,
            p50_ms: pct(0.50),
            p95_ms: pct(0.95),
            elapsed_ms: self.started.elapsed().as_millis() as u64,
        }
    }
}

/// How one asset of a thumbnail job came out (the first class it qualifies for, WP-34).
#[derive(Clone, Copy)]
enum AssetOutcome {
    Rendered,
    Cached,
    Placeholder,
    Failed,
    /// The ID no longer resolves (contract v5 §19.24.1).
    Skipped,
}

pub struct PreviewSheet {
    pub png: Vec<u8>,
    pub legend: PreviewLegend,
}

#[derive(Clone, Debug, Default)]
pub struct ThumbsRequest {
    pub packs: Vec<String>,
    /// Sizes to warm (default [128, 256]).
    pub sizes: Vec<u32>,
    pub budget: Option<std::time::Duration>,
    pub threads: usize,
    /// Retry renders that failed earlier: remembered failures are ignored and forgotten
    /// (`thumbs --force`, §19.3.3). Cached thumbnails are kept: they are keyed by content and
    /// renderer version, so re-drawing them would give the same pixels.
    pub force: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct ThumbsReport {
    pub complete: bool,
    /// Assets visited in this run. `rendered + cached + placeholders + failed` equals it: each
    /// asset is counted once, in the first of these it qualifies for (WP-34): `failed` when any
    /// size failed, could not be served, or the asset could not be read; else `rendered` when any
    /// size was drawn now; else `placeholders` when it only has placeholders; else `cached`
    /// (every size was already cached). Thumbnails (asset x size) are not counted separately.
    pub assets: u64,
    pub rendered: u64,
    pub cached: u64,
    pub placeholders: u64,
    pub failed: u64,
    /// Plan IDs that no longer resolve when a job step reaches them (contract v5 §19.24.1):
    /// rendered + cached + placeholders + failed + skipped = assets.
    #[serde(default)]
    pub skipped: u64,
    pub bytes_written: u64,
    /// p50 / p95 render milliseconds of this run (rendered ones only).
    pub p50_ms: f64,
    pub p95_ms: f64,
    pub elapsed_ms: u64,
}

impl Thumb {
    /// The thumbnail as PNG (cache entries are WebP; MCP clients and sheets want PNG).
    pub fn to_png(&self) -> Result<Vec<u8>, CatalogError> {
        if self.mime == "image/png" {
            return Ok(self.bytes.clone());
        }
        let raster = encode::decode_thumb(&self.bytes)
            .map_err(|e| CatalogError::Io(std::io::Error::other(e)))?;
        Ok(encode::encode_png(&raster))
    }
}

/// Shared by every surface; cheap to clone. Rendering runs on the caller's thread inside a
/// 16 MiB-stack scope (Iconarium `with_render_stack`) and under `catch_unwind`.
#[derive(Clone)]
pub struct PreviewService {
    /// `cache.sqlite3`
    cache: PathBuf,
    /// `<index dir>/thumbs`
    dir: PathBuf,
    limits: Limits,
}

/// View sizes of the `raster` viewer (contract v5 §19.25.3): rendered on demand as PNG.
pub use asset_render::VIEW_SIZES;

/// One pack release's hashed manifest files by `RelPath::key()`, with the `unity-guid:` memo
/// (contract v5 §19.25.4). Read once per (catalog, pack, release) and kept for the process: a
/// committed release never changes.
pub(crate) struct ManifestFiles {
    by_key: HashMap<String, FileEntry>,
    guids: std::sync::Arc<GuidMemo>,
    /// The DOS 8.3 folder map of `by_key`, built once per release (§19.25.9 item 3).
    folders: std::sync::Arc<FolderMemo>,
}

impl ManifestFiles {
    /// A view over the whole manifest that shares this release's memos.
    fn view<'a>(&'a self, roots: &'a Roots, pack: &'a PackId) -> PackView<'a> {
        PackView::shared(
            roots,
            pack,
            &self.by_key,
            self.guids.clone(),
            self.folders.clone(),
        )
    }
}

/// Releases kept in [`manifest_files`]' memo (the oldest are dropped all at once beyond it).
const MAX_MANIFESTS: usize = 16;

type ManifestKey = (PathBuf, String, String);

static MANIFESTS: Mutex<Option<HashMap<ManifestKey, std::sync::Arc<ManifestFiles>>>> =
    Mutex::new(None);

/// The current manifest of `pack` (release `release`) as [`ManifestFiles`]; `None` when it cannot
/// be read (the dependencies then resolve to nothing).
pub(crate) fn manifest_files(
    catalog: &std::path::Path,
    pack: &str,
    release: &str,
) -> Option<std::sync::Arc<ManifestFiles>> {
    let key: ManifestKey = (catalog.to_path_buf(), pack.to_owned(), release.to_owned());
    if let Ok(g) = MANIFESTS.lock() {
        if let Some(m) = g.as_ref().and_then(|m| m.get(&key)) {
            return Some(m.clone());
        }
    }
    let version: asset_core::types::ReleaseVersion = release.parse().ok()?;
    let slug: PackId = pack.parse().ok()?;
    let dir = asset_core::index::build::packs_dir(catalog).join(slug.as_str());
    let manifest = asset_core::manifest::Manifest::read(&asset_core::ledger::write::manifest_path(
        &dir, &version,
    ))
    .map_err(|e| tracing::debug!("manifest of {pack} {release}: {e}"))
    .ok()?;
    let by_key: HashMap<String, FileEntry> = manifest
        .entries
        .iter()
        .filter_map(|e| {
            e.blake3.map(|h| {
                (
                    e.path.key(),
                    FileEntry {
                        rel: e.path.clone(),
                        size: e.size,
                        hash: h,
                    },
                )
            })
        })
        .collect();
    let files = std::sync::Arc::new(ManifestFiles {
        by_key,
        guids: std::sync::Arc::default(),
        folders: std::sync::Arc::default(),
    });
    if let Ok(mut g) = MANIFESTS.lock() {
        let m = g.get_or_insert_with(HashMap::new);
        if m.len() >= MAX_MANIFESTS {
            m.clear();
        }
        m.insert(key, files.clone());
    }
    Some(files)
}

/// How many times this process built the DOS 8.3 folder map of a release's manifest (0 or 1, as
/// long as the release stays in the memo; §19.25.9 item 3). `None` when the release is not in the
/// memo. For tests and probes.
#[doc(hidden)]
pub fn manifest_folder_map_builds(
    catalog: &std::path::Path,
    pack: &str,
    release: &str,
) -> Option<usize> {
    let key: ManifestKey = (catalog.to_path_buf(), pack.to_owned(), release.to_owned());
    let g = MANIFESTS.lock().ok()?;
    g.as_ref()?.get(&key).map(|m| m.folders.builds())
}

/// What a current analysis row says of a source's dependencies (contract v5 §19.25.3).
#[derive(Clone, Debug, Default)]
pub(crate) struct DepRow {
    /// `facts.deps[].uri`, in order.
    uris: Vec<String>,
    /// `unity-guid:` URI -> (target key, `.meta` blob) recorded at analysis (FE-7 D3).
    guid_targets: HashMap<String, (String, String)>,
}

/// The analyzer of a dependency format and its current version.
fn dep_analyzer(ext: &str) -> Option<(&'static str, u32)> {
    asset_analyze::analyzer_for(ext)
}

/// [`DepRow`] of a row `(version, json)` of `analyzer` when it is of the analyzer's current
/// version. An `fbx` row names its textures in `facts.textures[].lookup` (contract v5 §19.26.2:
/// non-empty, first occurrence only, in fact order, as `asset_analyze::deps("fbx")` gives them);
/// every other dependency analyzer in `facts.deps[].uri`.
fn dep_row_of(row: Option<(i64, String)>, analyzer: &str, version: u32) -> Option<DepRow> {
    let (v, json) = row?;
    if v != i64::from(version) {
        return None;
    }
    let env = asset_core::facts::parse_envelope(&json)?;
    let mut out = DepRow::default();
    if analyzer == "fbx" {
        for l in env
            .facts
            .get("textures")
            .and_then(serde_json::Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|t| t.get("lookup").and_then(serde_json::Value::as_str))
        {
            if !l.is_empty() && !out.uris.iter().any(|u| u == l) {
                out.uris.push(l.to_owned());
            }
        }
        return Some(out);
    }
    for d in env
        .facts
        .get("deps")
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
    {
        let Some(uri) = d.get("uri").and_then(serde_json::Value::as_str) else {
            continue;
        };
        let field = |k: &str| d.get(k).and_then(serde_json::Value::as_str);
        if let (Some(t), Some(m)) = (
            field(crate::analysis::DEP_TARGET),
            field(crate::analysis::DEP_META),
        ) {
            out.guid_targets
                .insert(uri.to_owned(), (t.to_owned(), m.to_owned()));
        }
        out.uris.push(uri.to_owned());
    }
    Some(out)
}

/// The dependencies of a source blob from its current analysis row; `None` when there is no
/// current row.
fn analysis_deps(cache_db: &std::path::Path, blob: &str, ext: &str) -> Option<DepRow> {
    let (analyzer, version) = dep_analyzer(ext)?;
    let rows =
        cache::analysis_get_many(cache_db, &[(blob.to_owned(), analyzer.to_owned())]).ok()?;
    dep_row_of(rows.into_iter().next().flatten(), analyzer, version)
}

/// `target` relative to the folder of `base` (both URIs as written, `\\` read as `/`), `.` and
/// `..` folded where they can be: how a TSX's image is named from the TMX that uses the TSX
/// (as `asset_analyze` joins it). Resolution and its checks happen later, on the result.
fn join_uri(base: &str, target: &str) -> String {
    let base = base.replace('\\', "/");
    let target = target.trim().replace('\\', "/");
    let dir = base.rsplit_once('/').map_or("", |(d, _)| d);
    let mut parts: Vec<&str> = Vec::new();
    for seg in dir.split('/').chain(target.split('/')) {
        match seg {
            "" | "." => {}
            ".." => {
                if parts.last().is_some_and(|p| *p != "..") {
                    parts.pop();
                } else {
                    parts.push("..");
                }
            }
            s => parts.push(s),
        }
    }
    parts.join("/")
}

/// One dependency of a display-format source (contract v5 §19.25.4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DepFile {
    /// The URI as the analyzer or renderer asks for it.
    pub uri: String,
    /// The manifest file it resolves to (pack-relative), if any.
    pub rel: Option<String>,
    pub size: u64,
    /// `b3:` of that file (empty when unresolved).
    pub hash: String,
}

/// What the detail panel needs of a display-format asset (contract v5 §19.25.5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FormatView {
    /// Lowercase extension of the shown representation (`svg`, `stl`, `tsx`, ...).
    pub ext: String,
    /// Pack-relative path of that representation.
    pub path: String,
    /// The render key (§19.25.3).
    pub key: String,
    /// Shown by the `raster` viewer through the view sizes.
    pub raster: bool,
    /// Dependencies in request order (empty for formats without them).
    pub deps: Vec<DepFile>,
}

impl FormatView {
    /// `RasterViewDto.version` (contract v5 §19.25.5): 12 hex digits of BLAKE3 over the render key
    /// and the renderer version, so it changes whenever the pixels may.
    pub fn version(&self) -> String {
        key_version(&self.key)
    }
}

/// 12 hex digits of BLAKE3 over a render key and the renderer version: `RasterViewDto.version`,
/// a card's `thumbVersion` and the app's `thumb` URL token (contract v5 §19.25.5, §19.25.8
/// item 4 as narrowed by §19.25.9 item 1). It changes whenever the pixels may: the key covers the source, its companions and
/// dependencies; the renderer version covers the code.
pub fn key_version(key: &str) -> String {
    let h = blake3::hash(format!("{key}\nr{RENDERER_VERSION}").as_bytes());
    h.to_hex()[..12].to_owned()
}

/// [`key_version`] of an asset's thumbnail render key, from the catalog and the cache only (never
/// reads the pack folder; contract v5 §19.25.8 item 4 as narrowed by §19.25.9 item 1). `None`
/// when the key cannot be known without reading: a dependency format (3DS, TMX, TSX, MAT) without
/// a current analysis row, or `unity-guid:` references not resolved yet in this process. Such a
/// card's `thumbVersion` stays empty until its analysis row exists or its first thumbnail is
/// served; every other card has the version from the start.
pub fn thumb_version(reader: &CatalogReader, asset: &str) -> Result<Option<String>, CatalogError> {
    Ok(prepare_mode(reader, asset, false, &render_limits())?.map(|p| key_version(&p.key)))
}

/// What a snapshot row alone says of the asset's thumbnail version (FE-7 M4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SnapshotVersion {
    /// A single-file source (image, audio, TrueType/OpenType font, STL, SVG, SWF, DXF) or a
    /// placeholder: the key is the representation's blob (or the badge), all in the snapshot.
    Known(String),
    /// A model with companions, a BMFont, an OBJ or a dependency format: ask
    /// [`thumb_versions`] (index rows, analysis rows).
    NeedsIndex,
}

/// [`thumb_version`] from the in-memory snapshot when the source is a single file (FE-7 M4), so
/// most cards need no index or cache read at all. Gives the same value as [`thumb_version`].
pub fn snapshot_thumb_version(
    asset: &asset_core::search::catalog::AssetReps<'_>,
) -> SnapshotVersion {
    let rec = snapshot_record(asset);
    let detail = detail_of(&rec);
    let src = source::choose(&detail);
    let single = match &src {
        source::PreviewSource::Placeholder { .. }
        | source::PreviewSource::Image { .. }
        | source::PreviewSource::Audio { .. } => true,
        source::PreviewSource::Model { format, .. } => format == "stl",
        source::PreviewSource::Font { path } => rec
            .reps
            .iter()
            .find(|r| r.rel == *path)
            .is_some_and(|r| r.format != "fnt"),
        source::PreviewSource::Format { .. } => source::dep_ext(&src).is_none(),
    };
    if !single {
        return SnapshotVersion::NeedsIndex;
    }
    SnapshotVersion::Known(key_version(&source::render_key_with(
        &detail,
        &src,
        &|_| None,
    )))
}

/// The index record a snapshot row can stand for: ID, media, status and representations only.
fn snapshot_record(asset: &asset_core::search::catalog::AssetReps<'_>) -> AssetRecord {
    AssetRecord {
        id: asset.id.to_owned(),
        handle: String::new(),
        redirected_from: None,
        name: String::new(),
        kind: String::new(),
        media: asset.media.to_owned(),
        category: None,
        status: if asset.active {
            Status::Active
        } else {
            Status::Tombstoned
        },
        first_seen: String::new(),
        last_seen: String::new(),
        changed_in: None,
        pack: String::new(),
        subpack: None,
        license: None,
        release: String::new(),
        reps: asset
            .reps
            .iter()
            .map(|r| FileRecord {
                format: r.format.to_owned(),
                rel: r.path.to_owned(),
                size: r.size,
                hash: r.hash.to_owned(),
                via: String::new(),
            })
            .collect(),
        companions: Vec::new(),
        tags: Vec::new(),
        facets: Vec::new(),
        kits: Vec::new(),
    }
}

/// A card's thumbnail version as a [`VersionLookup`] sees it (contract v5 §19.26.9).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CardVersion {
    /// 12 hex digits (the [`key_version`] of the render key).
    Known(String),
    /// A dependency source (3DS, TMX, TSX, MAT, FBX) without a current analysis row, or
    /// `unity-guid:` references not resolved in this process.
    Pending,
    /// An error or an unknown ID.
    Unknown,
}

/// Card-version lookups that keep one index read connection and one cache connection open
/// across calls, with prepared statements cached (contract v5 §19.26.9). Reopened when (index
/// path, epoch) changes, or after an error. Opaque and `Send`.
///
/// The index session holds the index's shared read lock while it is open, so a rebuild (which
/// renames a new file over the index) waits until [`VersionLookup::release`]: an owner that keeps
/// a lookup between calls must release it before it syncs the index, and when it sits idle
/// ([`VersionLookup::release_if_idle`]; the app does both). A session older than [`MAX_HOLD`]
/// is reopened by the next call, so a rebuild waiting for the lock gets it then.
#[derive(Debug, Default)]
pub struct VersionLookup {
    index: Option<crate::reader::HeldIndex>,
    cache: Option<cache::HeldCache>,
    last_used: Option<Instant>,
}

/// Longest a [`VersionLookup`] reuses one index session before it opens a fresh one.
pub const MAX_HOLD: Duration = Duration::from_secs(2);

/// [`MAX_HOLD`] in milliseconds, unless a test set another value
/// ([`set_version_max_hold_for_tests`]).
static VERSION_MAX_HOLD_MS: AtomicU64 = AtomicU64::new(2000);

/// Index sessions opened by every [`VersionLookup`] of this process (tests and probes).
static VERSION_INDEX_SESSIONS: AtomicU64 = AtomicU64::new(0);

/// Change how long a [`VersionLookup`] reuses an index session (process-wide; tests only: a zero
/// hold makes every session check reopen, which shows how many checks a call makes).
#[doc(hidden)]
pub fn set_version_max_hold_for_tests(hold: Duration) {
    VERSION_MAX_HOLD_MS.store(hold.as_millis() as u64, Ordering::Relaxed);
}

/// Index sessions the card-version lookups of this process have opened so far.
#[doc(hidden)]
pub fn version_index_sessions() -> u64 {
    VERSION_INDEX_SESSIONS.load(Ordering::Relaxed)
}

/// Asset rows read from the index by every [`VersionLookup`] of this process (for tests and
/// probes: the `pending_memo` acceptance counts them).
static VERSION_INDEX_ROWS: AtomicU64 = AtomicU64::new(0);

/// Asset rows the card-version lookups of this process have read from the index so far.
#[doc(hidden)]
pub fn version_index_rows() -> u64 {
    VERSION_INDEX_ROWS.load(Ordering::Relaxed)
}

impl VersionLookup {
    /// Opens nothing; the first [`VersionLookup::versions`] call opens the connections.
    pub fn new() -> VersionLookup {
        VersionLookup {
            index: None,
            cache: None,
            last_used: None,
        }
    }

    /// [`VersionLookup::release`] when the index session has not been used for `idle`.
    pub fn release_if_idle(&mut self, idle: Duration) -> bool {
        let quiet = self.last_used.is_none_or(|t| t.elapsed() >= idle);
        if self.index.is_some() && quiet {
            self.release();
            return true;
        }
        false
    }

    /// Open the index session and the cache connection now (the app opens its card lookup when
    /// the session opens, so the first cards do not pay for it).
    pub fn open(&mut self, reader: &CatalogReader) -> Result<(), CatalogError> {
        self.index_for(reader).map_err(crate::reader::map_core)?;
        self.cache_for(reader).map_err(crate::reader::map_core)?;
        self.last_used = Some(Instant::now());
        Ok(())
    }

    /// Close both connections and release the index's read lock.
    pub fn release(&mut self) {
        self.index = None;
        self.cache = None;
    }

    /// The index session is open (it holds the read lock).
    pub fn is_open(&self) -> bool {
        self.index.is_some()
    }

    fn index_for(
        &mut self,
        reader: &CatalogReader,
    ) -> Result<&crate::reader::HeldIndex, asset_core::CoreError> {
        let path = &reader.config().index;
        let snap = reader.snapshot();
        let hold = Duration::from_millis(VERSION_MAX_HOLD_MS.load(Ordering::Relaxed));
        let fresh = self.index.as_ref().is_some_and(|h| {
            h.path == *path && h.epoch == snap.epoch() && h.opened.elapsed() < hold
        });
        if !fresh {
            // The old session (and its lock) goes before the new one is taken.
            self.index = None;
            self.index = Some(crate::reader::HeldIndex::open(path)?);
            VERSION_INDEX_SESSIONS.fetch_add(1, Ordering::Relaxed);
        }
        Ok(self.index.as_ref().expect("opened above"))
    }

    fn cache_for(
        &mut self,
        reader: &CatalogReader,
    ) -> Result<&cache::HeldCache, asset_core::CoreError> {
        let path = &reader.config().cache;
        if self.cache.as_ref().is_none_or(|c| c.path != *path) {
            self.cache = None;
            self.cache = Some(cache::HeldCache::open(path)?);
        }
        Ok(self.cache.as_ref().expect("opened above"))
    }

    /// One [`CardVersion`] per ID, in order (§19.26.9). Never reads asset files. An error closes
    /// both connections (the next call opens them again) and answers `Unknown`.
    pub fn versions(&mut self, reader: &CatalogReader, ids: &[&str]) -> Vec<CardVersion> {
        if ids.is_empty() {
            return Vec::new();
        }
        let r = self.try_versions(reader, ids);
        self.last_used = Some(Instant::now());
        match r {
            Ok(v) => v,
            Err(e) => {
                tracing::debug!("thumbnail versions: {e}");
                self.release();
                vec![CardVersion::Unknown; ids.len()]
            }
        }
    }

    /// [`VersionLookup::versions`] for rows of the snapshot `snap` (with their asset IDs), as
    /// `get_cards` asks: a dependency source whose current analysis row is missing is `Pending`
    /// from the snapshot's representations and one cache lookup, without reading the index
    /// (contract v5 §19.26.9; `prepare` answers the same without a row). Every other row (and a
    /// row whose ID is not the snapshot's) goes through [`VersionLookup::versions`].
    pub fn versions_rows(
        &mut self,
        reader: &CatalogReader,
        snap: &asset_core::search::catalog::Catalog,
        rows: &[(u32, &str)],
    ) -> Vec<CardVersion> {
        let mut out: Vec<Option<CardVersion>> = vec![None; rows.len()];
        let mut cand: Vec<(usize, (String, String), u32)> = Vec::new();
        for (i, (row, id)) in rows.iter().enumerate() {
            let Some(a) = snap.asset_reps(*row).filter(|a| a.id == *id) else {
                continue;
            };
            let rec = snapshot_record(&a);
            let detail = detail_of(&rec);
            let src = source::choose(&detail);
            let (Some(ext), Some(path)) = (source::dep_ext(&src), source::source_path(&src)) else {
                continue;
            };
            let Some(rep) = rec
                .reps
                .iter()
                .find(|r| r.rel == path)
                .filter(|r| entry_of(r).is_some())
            else {
                continue;
            };
            let Some((analyzer, version)) = dep_analyzer(ext) else {
                continue;
            };
            cand.push((i, (rep.hash.clone(), analyzer.to_owned()), version));
        }
        if !cand.is_empty() {
            let pairs: Vec<(String, String)> = cand.iter().map(|c| c.1.clone()).collect();
            match self
                .cache_for(reader)
                .and_then(|c| c.analysis_get_many(&pairs))
            {
                Ok(got) => {
                    for ((i, (_, analyzer), version), row) in cand.iter().zip(got) {
                        if dep_row_of(row, analyzer, *version).is_none() {
                            out[*i] = Some(CardVersion::Pending);
                        }
                    }
                }
                Err(e) => {
                    tracing::debug!("thumbnail versions: {e}");
                    self.cache = None;
                }
            }
        }
        let rest: Vec<usize> = (0..rows.len()).filter(|i| out[*i].is_none()).collect();
        if rest.is_empty() {
            self.last_used = Some(Instant::now());
        } else {
            let ids: Vec<&str> = rest.iter().map(|&i| rows[i].1).collect();
            for (i, v) in rest.into_iter().zip(self.versions(reader, &ids)) {
                out[i] = Some(v);
            }
        }
        out.into_iter()
            .map(|v| v.unwrap_or(CardVersion::Unknown))
            .collect()
    }

    /// One index session per call (FE-8 L5): the asset rows and the OBJ maps are read through the
    /// same session, so a reopen (after [`MAX_HOLD`]) can never put them on different index files.
    fn try_versions(
        &mut self,
        reader: &CatalogReader,
        ids: &[&str],
    ) -> Result<Vec<CardVersion>, asset_core::CoreError> {
        let index = self.index_for(reader)?;
        let recs = index.asset_rows_many(ids)?;
        VERSION_INDEX_ROWS.fetch_add(ids.len() as u64, Ordering::Relaxed);
        let limits = render_limits();
        // The analysis rows of the dependency sources, fetched together.
        let mut wanted: Vec<(String, String)> = Vec::new();
        let mut versions: Vec<u32> = Vec::new();
        let mut objs: Vec<&str> = Vec::new();
        for rec in recs.iter().flatten() {
            let detail = detail_of(rec);
            let src = source::choose(&detail);
            if matches!(&src, source::PreviewSource::Model { format, .. } if format == "obj") {
                objs.push(rec.id.as_str());
            }
            let (Some(ext), Some(path)) = (source::dep_ext(&src), source::source_path(&src)) else {
                continue;
            };
            let (Some(rep), Some((analyzer, version))) =
                (rec.reps.iter().find(|r| r.rel == path), dep_analyzer(ext))
            else {
                continue;
            };
            wanted.push((rep.hash.clone(), analyzer.to_owned()));
            versions.push(version);
        }
        let maps = if objs.is_empty() {
            HashMap::new()
        } else {
            index.unresolved_obj_maps(&objs)?
        };
        let rows: HashMap<(String, String), DepRow> = if wanted.is_empty() {
            HashMap::new()
        } else {
            let got = self.cache_for(reader)?.analysis_get_many(&wanted)?;
            wanted
                .into_iter()
                .zip(got)
                .zip(versions)
                .filter_map(|((k, row), v)| dep_row_of(row, &k.1, v).map(|d| (k, d)))
                .collect()
        };
        let obj_maps = |id: &str| maps.get(id).cloned().unwrap_or_default();
        let lookup = |blob: &str, ext: &str| -> Option<DepRow> {
            let (analyzer, _) = dep_analyzer(ext)?;
            rows.get(&(blob.to_owned(), analyzer.to_owned())).cloned()
        };
        Ok(recs
            .into_iter()
            .map(|rec| {
                let Some(rec) = rec else {
                    return CardVersion::Unknown;
                };
                match prepare_rec(reader, rec, false, &limits, &lookup, &obj_maps) {
                    Ok(Some(p)) => CardVersion::Known(key_version(&p.key)),
                    Ok(None) => CardVersion::Pending,
                    Err(e) => {
                        tracing::debug!("thumbnail version: {e}");
                        CardVersion::Unknown
                    }
                }
            })
            .collect())
    }
}

impl CardVersion {
    /// The version when it is known.
    pub fn known(self) -> Option<String> {
        match self {
            CardVersion::Known(v) => Some(v),
            CardVersion::Pending | CardVersion::Unknown => None,
        }
    }
}

/// The 8.3 alias pairs of an OBJ asset (contract v5 §19.26.8): `(joined key, resolved file)`,
/// the same list the thumbnail uses (`Prepared.aliases`). The joined key is the `RelPath::key()`
/// form `joined_key` gives (`/`-separated, lowercased). Empty for any other asset. Reads the
/// index and the manifest only, never the pack folder.
pub fn obj_aliases(
    reader: &CatalogReader,
    asset: &str,
) -> Result<Vec<(String, FileEntry)>, CatalogError> {
    Ok(prepare_mode(reader, asset, false, &render_limits())?
        .map(|p| p.aliases)
        .unwrap_or_default())
}

/// [`thumb_version`] of many assets by ID in one pass (FE-7 M4): a temporary [`VersionLookup`]
/// (one index read session for every asset's rows, and only when some asset is a dependency
/// format one cache connection). `None` where [`thumb_version`] gives `None` or an error
/// (unknown ID included).
pub fn thumb_versions(reader: &CatalogReader, ids: &[&str]) -> Vec<Option<String>> {
    VersionLookup::new()
        .versions(reader, ids)
        .into_iter()
        .map(CardVersion::known)
        .collect()
}

/// Dependencies of a prepared format source and how its key was made.
struct DepPlan {
    files: std::sync::Arc<ManifestFiles>,
    deps: Vec<DepFile>,
}

/// What an asset's thumbnail is made of: chosen once per call, from the index only.
struct Prepared {
    id: String,
    handle: String,
    name: String,
    kind: String,
    pack: String,
    media: String,
    formats: Vec<String>,
    source: source::PreviewSource,
    /// The asset is tombstoned (its placeholder says so).
    tombstoned: bool,
    /// Format of the representation the thumbnail shows.
    shown: Option<String>,
    key: String,
    pack_id: Option<PackId>,
    main: Option<FileEntry>,
    companions: Vec<FileEntry>,
    /// The whole manifest and resolved dependencies of a 3DS, TMX, TSX or MAT source
    /// (contract v5 §19.25.4); the renderer fetches through it.
    deps: Option<DepPlan>,
    /// Shown by the `raster` viewer (view sizes are served for it, §19.25.3).
    raster: bool,
    /// Extra keys of an OBJ's render view: the key an MTL map's 8.3 name joins to, and the file
    /// it resolves to (FE-7 D2). The render key covers them.
    aliases: Vec<(String, FileEntry)>,
}

/// How a thumbnail was obtained (counts of `thumbs`).
#[derive(Clone, Copy, Debug)]
enum Served {
    Cached,
    Rendered(f64),
    /// No renderer for the source, or its files are not available now.
    Placeholder,
    /// A render failed (now or earlier, remembered).
    Failed,
}

/// How [`PreviewService::serve`] may answer.
#[derive(Clone, Copy)]
struct Serve {
    /// Render when nothing is cached.
    render: bool,
    /// Return the cached bytes (false: only say that the file exists).
    bytes: bool,
    /// Forget a remembered failure and retry.
    force: bool,
}

impl Serve {
    const CACHE_ONLY: Serve = Serve {
        render: false,
        bytes: true,
        force: false,
    };
    const RENDER: Serve = Serve {
        render: true,
        bytes: true,
        force: false,
    };
}

enum Fail {
    Read(ReadFail),
    Render(String),
}

fn status_name(s: Status) -> &'static str {
    match s {
        Status::Active => "active",
        Status::Tombstoned => "tombstoned",
    }
}

/// The parts of `AssetDetail` that choosing a source needs, without the kit and tag lookups.
fn detail_of(rec: &AssetRecord) -> AssetDetail {
    let mut companions: std::collections::BTreeMap<String, Vec<CompanionDto>> = Default::default();
    for c in &rec.companions {
        companions
            .entry(c.format.clone())
            .or_default()
            .push(CompanionDto {
                path: c.rel.clone(),
                via: c.via.clone(),
            });
    }
    AssetDetail {
        id: rec.id.clone(),
        handle: rec.handle.clone(),
        redirected_from: None,
        name: rec.name.clone(),
        kind: rec.kind.clone(),
        media: rec.media.clone(),
        category: None,
        pack: rec.pack.clone(),
        subpack: None,
        license: None,
        status: status_name(rec.status).to_owned(),
        first_seen: String::new(),
        last_seen: String::new(),
        changed_in: None,
        reps: rec
            .reps
            .iter()
            .map(|r| RepDto {
                format: r.format.clone(),
                path: r.rel.clone(),
                size: Some(r.size),
                hash: r.hash.clone(),
            })
            .collect(),
        companions,
        companions_truncated: false,
        tags: Vec::new(),
        facets: Default::default(),
        kits: Vec::new(),
        analysis: None,
        rig: None,
    }
}

fn entry_of(f: &FileRecord) -> Option<FileEntry> {
    Some(FileEntry {
        rel: f.rel.parse().ok()?,
        size: f.size,
        hash: f.hash.parse().ok()?,
    })
}

fn prepare(reader: &CatalogReader, asset: &str) -> Result<Prepared, CatalogError> {
    prepare_mode(reader, asset, true, &render_limits())?
        .ok_or_else(|| CatalogError::Unavailable("no thumbnail".into()))
}

/// The limits thumbnails render under: 32 Mpx, not the analyzer's 64 (a decode of 64 Mpx peaks
/// near 1 GB per thread, FE-4 M4).
fn render_limits() -> Limits {
    Limits {
        max_pixels: 32 * 1024 * 1024,
        ..Limits::default()
    }
}

/// [`prepare`]; with `may_read == false` nothing in the pack folder is read, and `Ok(None)` says
/// that the render key cannot be known without reading (a dependency source without a current
/// analysis row, or `unity-guid:` references not resolved yet in this process).
fn prepare_mode(
    reader: &CatalogReader,
    asset: &str,
    may_read: bool,
    limits: &Limits,
) -> Result<Option<Prepared>, CatalogError> {
    let rec = reader.asset_rows(asset)?;
    let cache_db = reader.config().cache.clone();
    prepare_rec(
        reader,
        rec,
        may_read,
        limits,
        &|blob: &str, ext: &str| analysis_deps(&cache_db, blob, ext),
        &|id: &str| {
            reader
                .unresolved_obj_maps(&[id])
                .ok()
                .and_then(|mut m| m.remove(id))
                .unwrap_or_default()
        },
    )
}

/// [`prepare_mode`] for index rows already read; `dep_row(blob, ext)` is the current analysis
/// row of a dependency source.
fn prepare_rec(
    reader: &CatalogReader,
    rec: AssetRecord,
    may_read: bool,
    limits: &Limits,
    dep_row: &dyn Fn(&str, &str) -> Option<DepRow>,
    obj_maps: &dyn Fn(&str) -> Vec<(String, String)>,
) -> Result<Option<Prepared>, CatalogError> {
    let detail = detail_of(&rec);
    let src = source::choose(&detail);
    let hashes: HashMap<&str, &str> = rec
        .companions
        .iter()
        .map(|c| (c.rel.as_str(), c.hash.as_str()))
        .collect();
    let mut key =
        source::render_key_with(&detail, &src, &|p| hashes.get(p).map(|h| (*h).to_owned()));
    let rep_at = |path: &str| rec.reps.iter().find(|r| r.rel == path);
    let (main, companions, shown) = match &src {
        source::PreviewSource::Model { format, path }
            if matches!(format.as_str(), "stl" | "3ds") =>
        {
            (
                rep_at(path).and_then(entry_of),
                Vec::new(),
                Some(format.clone()),
            )
        }
        // FBX (contract v5 §19.26.2): its textures are dependencies, fetched from the whole
        // manifest; the legend names the representation's own format ID.
        source::PreviewSource::Model { format, path } if format == "fbx" => {
            let rep = rep_at(path);
            (
                rep.and_then(entry_of),
                Vec::new(),
                rep.map(|r| r.format.clone()),
            )
        }
        source::PreviewSource::Format { path, .. } => {
            let rep = rep_at(path);
            (
                rep.and_then(entry_of),
                Vec::new(),
                rep.map(|r| r.format.clone()),
            )
        }
        source::PreviewSource::Model { format, path } => (
            rep_at(path).and_then(entry_of),
            rec.companions
                .iter()
                .filter(|c| c.format == *format)
                .filter_map(entry_of)
                .collect(),
            Some(format.clone()),
        ),
        source::PreviewSource::Font { path } => {
            let rep = rep_at(path);
            let fmt = rep.map(|r| r.format.clone());
            let comps = fmt
                .as_ref()
                .map(|f| {
                    rec.companions
                        .iter()
                        .filter(|c| c.format == *f)
                        .filter_map(entry_of)
                        .collect()
                })
                .unwrap_or_default();
            (rep.and_then(entry_of), comps, fmt)
        }
        source::PreviewSource::Image { path } | source::PreviewSource::Audio { path } => {
            let rep = rep_at(path);
            (
                rep.and_then(entry_of),
                Vec::new(),
                rep.map(|r| r.format.clone()),
            )
        }
        source::PreviewSource::Placeholder { .. } => (None, Vec::new(), None),
    };
    // Dependencies (contract v5 §19.25.3, §19.25.4): the key covers the blobs of the files the
    // renderer will fetch, from the analysis row or (without one) the source bytes.
    let mut deps = None;
    if let (Some(ext), Some(m)) = (source::dep_ext(&src), main.as_ref()) {
        let blob = m.hash.to_string();
        let row = dep_row(&blob, ext);
        // Without a row the key needs a read: nothing more to look up (not even the manifest)
        // when reading is not allowed (contract v5 §19.26.9: a pending card).
        if row.is_none() && !may_read {
            return Ok(None);
        }
        let pack: Option<PackId> = rec.pack.parse().ok();
        let files = manifest_files(reader.catalog_dir(), &rec.pack, &rec.release);
        if let (Some(files), Some(pack)) = (files, pack) {
            let has_row = row.is_some();
            let guid_targets = row
                .as_ref()
                .map(|r| r.guid_targets.clone())
                .unwrap_or_default();
            let uris = match row {
                Some(r) => r.uris,
                None if !may_read => return Ok(None),
                None => {
                    let roots = reader.roots();
                    let view = PackView::new(&roots, &pack, std::iter::once(m.clone()));
                    match view.read(m, limits.max_file_bytes) {
                        // Parsers recurse and the bytes are untrusted: a 16 MiB stack, and a
                        // panic is no dependencies (the render then fails on its own).
                        Ok(bytes) => on_big_stack(|| asset_analyze::deps(ext, &bytes, limits))
                            .unwrap_or_default(),
                        Err(_) => Vec::new(),
                    }
                }
            };
            let roots = reader.roots();
            let view = files.view(&roots, &pack);
            // Without a row, a TMX's bytes name its external tilesets only; their images are
            // read from the TSX files here, as the analyzer and the renderer do, so the key is
            // the same before and after `analyze` (§19.25.3).
            let mut uris = uris;
            if may_read && ext == "tmx" && !has_row {
                let first = uris.clone();
                let none = std::cell::Cell::new(false);
                for u in first
                    .iter()
                    .filter(|u| u.to_ascii_lowercase().ends_with(".tsx"))
                {
                    let Ok(e) = view.resolve_dep(&m.rel, u, UriMode::AsIs, &none) else {
                        continue;
                    };
                    let Ok(tsx) = view.read(&e, limits.max_file_bytes) else {
                        continue;
                    };
                    let nested = on_big_stack(|| asset_analyze::deps("tsx", &tsx, limits))
                        .unwrap_or_default();
                    for img in nested {
                        let joined = join_uri(u, &img);
                        if !uris.contains(&joined) {
                            uris.push(joined);
                        }
                    }
                }
            }
            // `unity-guid:` references resolve through the `.meta` memo, which needs a read in a
            // fresh process; without one, the target the analysis row recorded is used when the
            // same `.meta` blob sits beside it in this manifest (FE-7 D3).
            let guid_ready = view.guid_ready(&m.rel);
            let recorded = |u: &str| -> Option<FileEntry> {
                let (target, meta) = guid_targets.get(u)?;
                let meta_entry = files.by_key.get(&format!("{target}.meta"))?;
                (meta_entry.hash.to_string() == *meta)
                    .then(|| files.by_key.get(target).cloned())
                    .flatten()
            };
            if !may_read
                && !guid_ready
                && uris
                    .iter()
                    .any(|u| u.starts_with(UNITY_GUID) && recorded(u).is_none())
            {
                return Ok(None);
            }
            let transient = std::cell::Cell::new(false);
            let mut out = Vec::with_capacity(uris.len());
            for u in uris.iter().take(crate::analysis::MAX_FETCH_CALLS as usize) {
                // Only without reading: a render scans the `.meta` files (as its fetcher does),
                // so its key always names what it draws.
                let pre = (!may_read && !guid_ready && u.starts_with(UNITY_GUID))
                    .then(|| recorded(u))
                    .flatten();
                out.push(
                    match pre.map_or_else(
                        || view.resolve_dep(&m.rel, u, UriMode::AsIs, &transient),
                        Ok,
                    ) {
                        Ok(e) => DepFile {
                            uri: u.clone(),
                            rel: Some(e.rel.as_str().to_owned()),
                            size: e.size,
                            hash: e.hash.to_string(),
                        },
                        Err(_) => DepFile {
                            uri: u.clone(),
                            rel: None,
                            size: 0,
                            hash: String::new(),
                        },
                    },
                );
            }
            // Each resolved dependency as its (uri, blob) pair (FE-7 L5): the renderer asks by
            // URI, so the key must say which bytes each URI gets.
            let pairs: Vec<(String, String)> = out
                .iter()
                .filter(|d| d.rel.is_some())
                .map(|d| (d.uri.clone(), d.hash.clone()))
                .collect();
            key = source::revise_key(ext, source::dep_key(ext, &blob, &pairs));
            drop(view);
            deps = Some(DepPlan { files, deps: out });
        }
    }
    // FE-7 D2: an OBJ whose MTL maps name a file by a DOS 8.3 alias (`WOODTE~1.PNG`): the
    // grouping left them unresolved, so they are not companions. They come from this pack's own
    // reference rows in the index (never from a content-addressed analysis row, which another
    // pack with the same OBJ bytes may have written), are resolved by the 8.3 rule over the
    // whole manifest, and the render sees exactly those files under the keys the MTL names.
    let mut aliases: Vec<(String, FileEntry)> = Vec::new();
    if let (source::PreviewSource::Model { format, .. }, Some(m), None) = (&src, &main, &deps) {
        let maps = if format == "obj" {
            obj_maps(&rec.id)
        } else {
            Vec::new()
        };
        if let (false, Some(pack)) = (maps.is_empty(), rec.pack.parse::<PackId>().ok()) {
            if let Some(files) = manifest_files(reader.catalog_dir(), &rec.pack, &rec.release) {
                let roots = reader.roots();
                let view = files.view(&roots, &pack);
                let transient = std::cell::Cell::new(false);
                let own: std::collections::HashSet<String> = companions
                    .iter()
                    .map(|c| c.rel.key())
                    .chain(std::iter::once(m.rel.key()))
                    .collect();
                let mut extra: Vec<(String, String)> = Vec::new();
                for (mtl, raw) in maps.iter().take(crate::analysis::MAX_FETCH_CALLS as usize) {
                    let Ok(mtl) = mtl.parse::<asset_core::RelPath>() else {
                        continue;
                    };
                    let Some(joined) = view.joined_key(&mtl, raw, UriMode::AsIs) else {
                        continue;
                    };
                    let Ok(e) = view.resolve_dep(&mtl, raw, UriMode::AsIs, &transient) else {
                        continue;
                    };
                    if own.contains(&e.rel.key()) || aliases.iter().any(|(k, _)| *k == joined) {
                        continue;
                    }
                    extra.push((joined.clone(), e.hash.to_string()));
                    aliases.push((joined, e));
                }
                if !extra.is_empty() {
                    key = source::extend_key(&key, &extra);
                }
            }
        }
    }
    let mut formats: Vec<String> = detail.reps.iter().map(|r| r.format.clone()).collect();
    asset_core::formats::sort_formats(&mut formats);
    formats.dedup();
    let raster = source::is_raster(&src);
    Ok(Some(Prepared {
        tombstoned: detail.status == "tombstoned",
        id: rec.id,
        handle: rec.handle,
        name: rec.name,
        kind: rec.kind,
        pack: rec.pack.clone(),
        media: rec.media,
        formats,
        source: src,
        shown,
        key,
        pack_id: rec.pack.parse().ok(),
        main,
        companions,
        deps,
        raster,
        aliases,
    }))
}

/// The display-format part of an asset's detail view (contract v5 §19.25.5): the shown
/// representation, its render key and resolved dependencies. `None` for assets without a
/// §19.25.1 representation (a `.blend` source has one too, §19.26.3; an FBX model does not: it
/// keeps the 3D viewer). May read the source (no analysis row) and `.meta` files.
pub fn format_view(
    reader: &CatalogReader,
    asset: &str,
) -> Result<Option<FormatView>, CatalogError> {
    let p = prepare(reader, asset)?;
    let (ext, path) = match &p.source {
        source::PreviewSource::Model { format, path }
            if matches!(format.as_str(), "stl" | "3ds") =>
        {
            (format.clone(), path.clone())
        }
        source::PreviewSource::Format { ext, path } => (ext.clone(), path.clone()),
        _ => return Ok(None),
    };
    Ok(Some(FormatView {
        ext,
        path,
        key: p.key.clone(),
        raster: p.raster,
        deps: p.deps.map(|d| d.deps).unwrap_or_default(),
    }))
}

/// The first `page ... file="x.png"` of a BMFont text descriptor.
fn fnt_page(bytes: &[u8]) -> Option<String> {
    let head = &bytes[..bytes.len().min(64 * 1024)];
    let text = String::from_utf8_lossy(head);
    for line in text.lines() {
        let line = line.trim_start();
        if !line.starts_with("page") {
            continue;
        }
        let at = line.find("file=\"")? + 6;
        let rest = &line[at..];
        return Some(rest[..rest.find('"')?].to_owned());
    }
    None
}

/// Render the source. The flag is true when a companion could not be read for a passing reason
/// (offline, locked, changed): whatever came out must not be stored under the content key and a
/// failure must not be remembered (FE-4 H2).
fn render_source(
    view: &PackView<'_>,
    p: &Prepared,
    main: &FileEntry,
    size: u32,
    limits: &Limits,
) -> (Result<Raster, Fail>, bool) {
    use source::PreviewSource as S;
    let bytes = match view.read(main, limits.max_file_bytes) {
        Ok(b) => b,
        Err(e) => return (Err(Fail::Read(e)), false),
    };
    let ext = main.rel.ext_lower().unwrap_or_default();
    let fetcher = view.fetcher(&main.rel, UriMode::AsIs, limits.max_fetch_bytes);
    let fetch = |u: &str| fetcher.call(u);
    let rendered = match &p.source {
        S::Model { format, .. } => {
            let opts = model::ModelOptions {
                size,
                max_elements: limits.max_elements,
                max_fetch_bytes: limits.max_fetch_bytes,
                source: Some(main.rel.as_str().to_owned()),
                ..Default::default()
            };
            match format.as_str() {
                "obj" => model::render_obj(&bytes, &fetch, &opts),
                // Contract v5 §19.25.3.
                "stl" => asset_render::mesh::render_stl(&bytes, &opts),
                "3ds" => asset_render::mesh::render_3ds(&bytes, &fetch, &opts),
                // Contract v5 §19.26.2: textures only through `fetch`, by their lookups.
                "fbx" => asset_render::fbx::render_fbx(&bytes, &fetch, &opts),
                _ => model::render_gltf(&bytes, &fetch, &opts),
            }
        }
        // Contract v5 §19.25.3: one renderer per display format; dependencies only through
        // `fetch` (the catalog fetcher over the current manifest, §19.25.4).
        S::Format { ext, .. } => match ext.as_str() {
            "svg" => asset_render::vector::render_svg(
                &bytes,
                size,
                &asset_render::vector::SvgFonts::system(),
            ),
            // FE-8 M1: a `ZWS` file is inflated once per blob (shared with its frames).
            "swf" => render_swf_bytes(&main.hash.to_string(), &bytes, 1, size),
            "dxf" => asset_render::drawing::render_dxf(&bytes, size),
            "blend" => asset_render::blend::render_blend(&bytes, size),
            "tmx" => asset_render::tilemap::render_tmx(&bytes, &fetch, size),
            "tsx" => asset_render::tilemap::render_tsx(&bytes, &fetch, size),
            "mat" => asset_render::material::render_unity_mat(&bytes, &fetch, size),
            other => Err(asset_render::RenderError::Unsupported(format!(
                "no renderer for {other}"
            ))),
        },
        S::Image { .. } => image2d::thumb_image(&bytes, &ext, size, limits.max_pixels),
        S::Audio { .. } => {
            return (
                asset_analyze::audio::peaks(&bytes, &ext, size.clamp(16, 4096), limits)
                    .map(|peaks| waveform::render_waveform(&peaks, size, (size / 2).max(1)))
                    .map_err(Fail::Render),
                false,
            )
        }
        S::Font { .. } if ext == "fnt" => match fnt_page(&bytes) {
            None => Err(asset_render::RenderError::Malformed(
                "fnt: no page image named".into(),
            )),
            Some(page) => match fetch(&page) {
                Err(e) => Err(asset_render::RenderError::Malformed(format!(
                    "fnt page: {e}"
                ))),
                Ok(img) => {
                    let page_ext = page
                        .rsplit('.')
                        .next()
                        .unwrap_or("png")
                        .to_ascii_lowercase();
                    image2d::thumb_image(&img, &page_ext, size, limits.max_pixels)
                }
            },
        },
        S::Font { .. } => font_sample::render_font_sample(&bytes, size),
        S::Placeholder { .. } => return (Err(Fail::Render("no renderer".into())), false),
    };
    let transient = fetcher.transient();
    let out = match rendered {
        Err(e) => Err(Fail::Render(e.to_string())),
        Ok(r) if r.width == 0 || r.height == 0 => {
            Err(Fail::Render("empty: nothing visible to render".into()))
        }
        Ok(r) => Ok(r),
    };
    (out, transient)
}

/// A fixed reason code for a render failure (FE-4 L6). Error text can carry file names and URI
/// fragments from the asset file, which must not reach the legend an agent reads or the
/// `thumb_failures` table; the full text goes to the log only.
fn reason_code(raw: &str) -> String {
    let fixed = !raw.is_empty()
        && raw.len() <= 64
        && raw
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b':');
    if fixed {
        return raw.to_owned();
    }
    tracing::debug!("thumbnail failure detail: {raw}");
    for class in ["limit", "malformed", "unsupported", "empty"] {
        if raw.starts_with(class) {
            return class.to_owned();
        }
    }
    if raw.contains("panic") {
        return "panic".to_owned();
    }
    "render_failed".to_owned()
}

/// Run `f` over `items` on up to `threads` threads; results keep the order of `items`.
///
/// `init` runs once on each worker thread and its result lives as long as that worker (the
/// cache connection, FE-4 L1).
fn par_map<T: Sync, R: Send, G>(
    items: &[T],
    threads: usize,
    init: impl Fn() -> G + Sync,
    f: impl Fn(&T) -> R + Sync,
) -> Vec<R> {
    let n = items.len();
    let slots: Mutex<Vec<Option<R>>> = Mutex::new((0..n).map(|_| None).collect());
    let next = AtomicUsize::new(0);
    let work = || {
        let _guard = init();
        loop {
            let i = next.fetch_add(1, Ordering::SeqCst);
            let Some(item) = items.get(i) else { break };
            let r = f(item);
            if let Ok(mut g) = slots.lock() {
                g[i] = Some(r);
            }
        }
    };
    let threads = threads.clamp(1, n.max(1));
    if threads <= 1 {
        work();
    } else {
        std::thread::scope(|s| {
            for _ in 1..threads {
                // 16 MiB: a render may run on these threads.
                let _ = std::thread::Builder::new()
                    .stack_size(16 * 1024 * 1024)
                    .spawn_scoped(s, work);
            }
            work();
        });
    }
    slots
        .into_inner()
        .unwrap_or_default()
        .into_iter()
        .map(|r| r.expect("every slot is filled"))
        .collect()
}

/// Suffix of the cache key of a DXF view size (1024, 2048) since lines are drawn wider there
/// (contract v5 §19.25.8 item 2): old 1-px views are never served again and are rendered anew.
/// Thumbnails (≤ 512, still 1 px) keep their keys and files.
pub const DXF_VIEW_SUFFIX: &str = "-w2";

/// The key a thumbnail or view of `p` is cached under (file name and `thumbs` row): the render
/// key, plus [`DXF_VIEW_SUFFIX`] for a DXF view size. The render key itself (`Thumb.key`, the
/// failure memory and every version derived from it) is unchanged.
fn view_cache_key(p: &Prepared, size: u32) -> Cow<'_, str> {
    let dxf = matches!(&p.source, source::PreviewSource::Format { ext, .. } if ext == "dxf");
    if dxf && VIEW_SIZES.contains(&size) {
        Cow::Owned(format!("{}{DXF_VIEW_SUFFIX}", p.key))
    } else {
        Cow::Borrowed(p.key.as_str())
    }
}

/// Throttled, monotone progress from many workers (FE-7 L6, §19.24.1 "`done` never decreases").
/// At most one emission per interval; the value is read and emitted while the lock is held, and
/// only when it grew, so emissions are in increasing order whatever the scheduling.
pub(crate) struct ProgressGate {
    every: Duration,
    /// Time of the last emission (`None`: none yet) and the value it carried.
    state: Mutex<(Option<Instant>, u64)>,
}

impl ProgressGate {
    pub(crate) fn new(every: Duration) -> ProgressGate {
        ProgressGate {
            every,
            state: Mutex::new((Some(Instant::now()), 0)),
        }
    }

    /// Emit `current()` through `emit` if the interval has passed and the value grew.
    pub(crate) fn offer(&self, current: impl FnOnce() -> u64, emit: impl FnOnce(u64)) {
        let Ok(mut g) = self.state.lock() else { return };
        if g.0.is_some_and(|t| t.elapsed() < self.every) {
            return;
        }
        let v = current();
        if v > g.1 {
            *g = (Some(Instant::now()), v);
            emit(v);
        }
    }
}

/// The `thumb_failures` key of a render at `size` (FE-7 L4). Thumbnail sizes (64-512) share the
/// render key's row, as before. A view size (1024, 2048) has a row of its own, so a failure that
/// only the larger output hits (a sample or pixel budget) never turns thumbnails into `ERR`.
/// An SWF's failures carry the revision [`source::SWF_FAILURE_REV`] (contract v5 §19.26.12:
/// failures remembered by the WP-72 renderer, such as every ZWS, are tried once more).
fn failure_key(p: &Prepared, size: u32) -> String {
    let rev = if is_swf(p) {
        source::SWF_FAILURE_REV
    } else {
        ""
    };
    if VIEW_SIZES.contains(&size) {
        format!("{}{rev}@{size}", view_cache_key(p, size))
    } else {
        format!("{}{rev}", p.key)
    }
}

/// The source is an SWF.
fn is_swf(p: &Prepared) -> bool {
    matches!(&p.source, source::PreviewSource::Format { ext, .. } if ext == "swf")
}

/// The `thumbs` row key of an SWF frame (contract v5 §19.26.5): `<render key>#f<frame>`.
fn frame_row_key(p: &Prepared, frame: u32) -> String {
    format!("{}#f{frame}", p.key)
}

/// The failure key of an SWF frame (contract v5 §19.26.5): `<render key>#swf2#f<frame>@<size>`.
fn frame_failure_key(p: &Prepared, size: u32, frame: u32) -> String {
    format!("{}{}#f{frame}@{size}", p.key, source::SWF_FAILURE_REV)
}

/// The timeline of an SWF source (contract v5 §19.26.5): from its current `swf` v2 row
/// (`shownFrames`, `frameRate`) when there is one, else (`may_read`) from the file. `None` when
/// neither says (no row and reading is not allowed, or the file cannot be read or parsed).
fn swf_timeline(
    reader: &CatalogReader,
    p: &Prepared,
    may_read: bool,
    limits: &Limits,
) -> Option<asset_render::swf::Timeline> {
    let main = p.main.as_ref()?;
    let (analyzer, version) = asset_analyze::analyzer_for("swf")?;
    let row = cache::analysis_get_many(
        &reader.config().cache,
        &[(main.hash.to_string(), analyzer.to_owned())],
    )
    .ok()
    .and_then(|mut v| v.pop().flatten())
    .filter(|(v, _)| *v == i64::from(version))
    .and_then(|(_, json)| asset_core::facts::parse_envelope(&json));
    if let Some(env) = row {
        let frames = env
            .facts
            .get("shownFrames")
            .and_then(serde_json::Value::as_u64)
            .and_then(|n| u32::try_from(n).ok());
        if let Some(n) = frames.filter(|n| (1..=65_535).contains(n)) {
            let rate = env
                .facts
                .get("frameRate")
                .and_then(serde_json::Value::as_f64)
                .map(|r| r as f32)
                .filter(|r| r.is_finite() && *r > 0.0)
                .unwrap_or(12.0)
                .clamp(1.0, 60.0);
            return Some(asset_render::swf::Timeline {
                frames: n,
                frame_rate: rate,
                sample: asset_render::swf::sample_frames(n),
            });
        }
    }
    if !may_read {
        return None;
    }
    let roots = reader.roots();
    let pack = p.pack_id.as_ref()?;
    let view = PackView::new(&roots, pack, std::iter::once(main.clone()));
    swf_input(&view, main, limits, true, false).ok()?.timeline()
}

/// What the timeline and the frames of an SWF blob are computed from (FE-8 M1).
struct SwfInput {
    /// The blob's [`swfbody::Entry`] (timeline; the decoded `FWS` file of a `ZWS`), when it was
    /// cached or had to be computed.
    entry: Option<std::sync::Arc<swfbody::Entry>>,
    /// The file's bytes, kept only when they are needed to draw and the entry has no body.
    file: Option<Vec<u8>>,
}

impl SwfInput {
    /// The bytes to draw from: the decoded body, else the file.
    fn bytes(&self) -> Option<&[u8]> {
        match (self.entry.as_ref().and_then(|e| e.fws.as_ref()), &self.file) {
            (Some(b), _) => Some(b.as_slice()),
            (None, Some(f)) => Some(f.as_slice()),
            (None, None) => None,
        }
    }

    fn timeline(&self) -> Option<asset_render::swf::Timeline> {
        self.entry.as_ref()?.timeline.clone().ok()
    }
}

/// The [`SwfInput`] of `main` for its `timeline` and/or to `draw` a frame: the cached entry when
/// it serves (to draw, it must hold a body), else the file read once and, for a `ZWS` or when the
/// timeline is wanted, its entry computed and kept (a `ZWS` is inflated once per blob). An
/// `FWS`/`CWS` read only to draw computes nothing more (the renderer inflates `CWS` itself).
fn swf_input(
    view: &PackView<'_>,
    main: &FileEntry,
    limits: &Limits,
    timeline: bool,
    draw: bool,
) -> Result<SwfInput, ReadFail> {
    let blob = main.hash.to_string();
    let cached = swfbody::cached(&blob);
    if let Some(entry) = &cached {
        if !draw || entry.fws.is_some() {
            return Ok(SwfInput {
                entry: cached,
                file: None,
            });
        }
    }
    let file = view.read(main, limits.max_file_bytes)?;
    let entry = if cached.is_some() {
        cached
    } else if timeline || swfbody::is_zws(&file) {
        Some(
            on_big_stack(|| swfbody::load(&blob, &file)).unwrap_or_else(|_| {
                std::sync::Arc::new(swfbody::Entry {
                    fws: None,
                    timeline: Err(asset_render::RenderError::Malformed(
                        "renderer panicked on this file".into(),
                    )),
                })
            }),
        )
    } else {
        None
    };
    let body = entry.as_ref().is_some_and(|e| e.fws.is_some());
    let file = (draw && !body).then_some(file);
    Ok(SwfInput { entry, file })
}

/// Frame `frame` of the SWF blob `blob` whose file is `bytes` (FE-8 M1): a `ZWS` file is drawn
/// from its decoded body, inflated once per blob; other files as they are.
fn render_swf_bytes(
    blob: &str,
    bytes: &[u8],
    frame: u32,
    size: u32,
) -> Result<Raster, asset_render::RenderError> {
    if swfbody::is_zws(bytes) {
        let entry = swfbody::load(blob, bytes);
        if let Some(fws) = &entry.fws {
            return asset_render::swf::render_swf_frame(fws, frame, size);
        }
        // A stream that did not decode fails the same way in the renderer: not again.
        if let Err(e) = &entry.timeline {
            return Err(e.clone());
        }
    }
    asset_render::swf::render_swf_frame(bytes, frame, size)
}

/// `ZWS` bodies the catalog has inflated in this process (FE-8 M1; tests and probes).
#[doc(hidden)]
pub fn swf_decodes() -> u64 {
    swfbody::decodes()
}

/// `NotFound` unless the timeline has at least 2 frames and `frame` is in its sample (contract
/// v5 §19.26.5).
fn check_frame(t: &asset_render::swf::Timeline, frame: u32) -> Result<(), CatalogError> {
    if t.frames >= 2 && t.sample.contains(&frame) {
        Ok(())
    } else {
        Err(CatalogError::NotFound(format!(
            "frame {frame} is not a sampled frame of this SWF"
        )))
    }
}

/// The timeline of an SWF asset's `raster` view (contract v5 §19.26.5): `Some` only for an SWF
/// with at least 2 frames. From the current `swf` v2 row, else from the file (may read it).
pub fn swf_view_timeline(
    reader: &CatalogReader,
    asset: &str,
) -> Result<Option<asset_render::swf::Timeline>, CatalogError> {
    let limits = render_limits();
    let Some(p) = prepare_mode(reader, asset, false, &limits)? else {
        return Ok(None);
    };
    if !is_swf(&p) {
        return Ok(None);
    }
    Ok(swf_timeline(reader, &p, true, &limits).filter(|t| t.frames >= 2))
}

impl PreviewService {
    pub fn new(cfg: &Config) -> Result<PreviewService, CatalogError> {
        Ok(PreviewService {
            cache: cfg.cache.clone(),
            dir: cache::thumbs_dir(&cfg.index),
            limits: render_limits(),
        })
    }

    /// The cache file of a thumbnail (WebP), or of a view size (PNG, `-s1024.png`, §19.25.3).
    fn file_of(&self, key: &str, size: u32) -> PathBuf {
        let ext = if VIEW_SIZES.contains(&size) {
            "png"
        } else {
            encode::THUMB_FORMAT.ext()
        };
        cache::thumb_path(&self.dir, key, RENDERER_VERSION, size, ext)
    }

    /// Thumbnails are WebP; view sizes PNG (§19.25.3).
    fn encode_for(size: u32, r: &Raster) -> (Vec<u8>, &'static str) {
        if VIEW_SIZES.contains(&size) {
            (encode::encode_png(r), "image/png")
        } else {
            (encode::encode_thumb(r), encode::THUMB_FORMAT.mime())
        }
    }

    /// Write the file and its `thumbs` row. The cache is expendable: a failure is logged only.
    fn store(&self, key: &str, size: u32, bytes: &[u8]) -> bool {
        let path = self.file_of(key, size);
        self.store_file(&path, key, size, bytes)
    }

    /// [`Self::store`] at `path`, recorded under the `thumbs` row key `key`.
    fn store_file(&self, path: &std::path::Path, key: &str, size: u32, bytes: &[u8]) -> bool {
        let path = path.to_path_buf();
        if let Err(e) = cache::write_atomic(&path, bytes) {
            tracing::warn!("thumbnail cache: cannot write {}: {e}", path.display());
            return false;
        }
        let rel = path
            .strip_prefix(&self.dir)
            .map(|r| r.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default();
        if let Err(e) = cache::thumb_put(&self.cache, key, RENDERER_VERSION, size, &rel) {
            tracing::warn!("thumbnail cache: cannot record {key}: {e}");
        }
        true
    }

    fn make_thumb(
        &self,
        p: &Prepared,
        bytes: Vec<u8>,
        placeholder: bool,
        problem: Option<String>,
        cacheable: bool,
    ) -> Thumb {
        let mime = if bytes.starts_with(b"\x89PNG") {
            "image/png"
        } else {
            encode::THUMB_FORMAT.mime()
        };
        Thumb {
            bytes,
            mime,
            key: p.key.clone(),
            placeholder,
            problem,
            cacheable,
        }
    }

    /// An `ERR` placeholder for a frame request: PNG, as frames are (§19.26.5).
    fn frame_err(&self, p: &Prepared, size: u32, problem: String) -> Thumb {
        let r = placeholder::placeholder(&p.media, "ERR", size);
        self.make_thumb(p, encode::encode_png(&r), true, Some(problem), false)
    }

    /// An `ERR` placeholder (not stored in the thumbnail cache, never cacheable).
    fn err_thumb(&self, p: &Prepared, size: u32, problem: String) -> Thumb {
        let r = placeholder::placeholder(&p.media, "ERR", size);
        self.make_thumb(p, Self::encode_for(size, &r).0, true, Some(problem), false)
    }

    /// The thumbnail of `p` at `size`: the cache file, a placeholder, a remembered failure, or
    /// (with `may_render` and `roots`) a fresh render. `Ok(None)`: nothing cached.
    ///
    /// `bytes == false` (`warm`) only checks that the cache file exists and returns no bytes.
    /// With `force`, a remembered failure is forgotten and the render is tried again.
    fn serve(
        &self,
        roots: Option<&Roots>,
        p: &Prepared,
        size: u32,
        how: Serve,
    ) -> Result<Option<(Thumb, Served)>, CatalogError> {
        // View sizes (1024, 2048) pass as they are (§19.25.3); thumbnails snap up.
        let size = if VIEW_SIZES.contains(&size) {
            size
        } else {
            snap_size(size)
        };
        let ph_badge = match &p.source {
            source::PreviewSource::Placeholder { badge, .. } => Some(badge.clone()),
            _ => None,
        };
        let ph_problem = ph_badge.as_ref().map(|b| {
            // A tombstoned asset has a fixed code (WP-34); a placeholder with no format badge
            // is plain `no_preview`.
            if p.tombstoned {
                "tombstoned".to_owned()
            } else if b == "?" || b.is_empty() {
                "no_preview".to_owned()
            } else {
                format!("no_preview:{}", b.to_ascii_lowercase())
            }
        });
        let ckey = view_cache_key(p, size);
        let path = self.file_of(&ckey, size);
        let hit = if how.bytes {
            match std::fs::read(&path) {
                Ok(b) if encode::thumb_intact(&b) => Some(b),
                Ok(_) => {
                    // A truncated or damaged cache file would be served forever: drop it and
                    // draw again (FE-4 L3).
                    let _ = std::fs::remove_file(&path);
                    let _ = cache::thumb_delete(&self.cache, &ckey, RENDERER_VERSION, size);
                    None
                }
                Err(_) => None,
            }
        } else {
            std::fs::metadata(&path)
                .is_ok_and(|m| m.is_file())
                .then(Vec::new)
        };
        if let Some(bytes) = hit {
            let served = if ph_badge.is_some() {
                Served::Placeholder
            } else {
                Served::Cached
            };
            return Ok(Some((
                // A cached render, or a stored `no_preview` placeholder; a tombstone's
                // placeholder is stored too but can change under the same key.
                self.make_thumb(
                    p,
                    bytes,
                    ph_badge.is_some(),
                    ph_problem,
                    ph_badge.is_none() || !p.tombstoned,
                ),
                served,
            )));
        }
        if let Some(badge) = &ph_badge {
            let r = placeholder::placeholder(&p.media, badge, size);
            let bytes = Self::encode_for(size, &r).0;
            self.store(&ckey, size, &bytes);
            return Ok(Some((
                self.make_thumb(p, bytes, true, ph_problem, !p.tombstoned),
                Served::Placeholder,
            )));
        }
        let fkey = failure_key(p, size);
        if how.force {
            if let Err(e) = cache::failure_delete(&self.cache, &fkey, RENDERER_VERSION) {
                tracing::warn!("thumbnail cache: cannot forget the failure of {fkey}: {e}");
            }
        } else if let Ok(Some(reason)) = cache::failure_get(&self.cache, &fkey, RENDERER_VERSION) {
            return Ok(Some((
                self.err_thumb(p, size, reason_code(&reason)),
                Served::Failed,
            )));
        }
        if !how.render {
            return Ok(None);
        }
        let (Some(roots), Some(pack), Some(main)) = (roots, p.pack_id.as_ref(), p.main.as_ref())
        else {
            let why = if p.main.is_none() {
                "no_hash"
            } else {
                "unavailable"
            };
            return Ok(Some((
                self.err_thumb(p, size, why.to_owned()),
                Served::Placeholder,
            )));
        };
        let started = Instant::now();
        // A dependency source fetches from the whole current manifest (§19.25.4); every other
        // source only from its own companions.
        let view = match &p.deps {
            Some(d) => d.files.view(roots, pack),
            None => PackView::with_aliases(
                roots,
                pack,
                p.companions.iter().cloned(),
                p.aliases.iter().cloned(),
            ),
        };
        let outcome = on_big_stack(|| render_source(&view, p, main, size, &self.limits));
        let (result, transient) = match outcome {
            Ok((r, t)) => (r, t),
            Err(reason) => (Err(Fail::Render(reason)), false),
        };
        let fail = match result {
            Ok(raster) => {
                let bytes = Self::encode_for(size, &raster).0;
                if transient {
                    // A companion (texture, buffer, font page) could not be read just now:
                    // this picture lacks it. Show it, but do not keep it under the full key,
                    // or the missing part never comes back (FE-4 H2).
                    return Ok(Some((
                        self.make_thumb(
                            p,
                            bytes,
                            false,
                            Some("unavailable:companion".into()),
                            false,
                        ),
                        Served::Placeholder,
                    )));
                }
                self.store(&ckey, size, &bytes);
                let ms = started.elapsed().as_secs_f64() * 1000.0;
                return Ok(Some((
                    self.make_thumb(p, bytes, false, None, true),
                    Served::Rendered(ms),
                )));
            }
            Err(f) => f,
        };
        // Deterministic failures are remembered; a missing or changed file may come back.
        let (reason, remember) = match fail {
            Fail::Render(r) => (reason_code(&r), !transient),
            Fail::Read(ReadFail::TooLarge) => ("limit:file_bytes".to_owned(), true),
            Fail::Read(ReadFail::Changed) => ("changed_on_disk".to_owned(), false),
            Fail::Read(ReadFail::Unavailable(_)) => ("unavailable".to_owned(), false),
            Fail::Read(ReadFail::Refused(_)) => ("refused".to_owned(), false),
            Fail::Read(ReadFail::Io(_)) => ("io_error".to_owned(), false),
        };
        if remember {
            if let Err(e) = cache::failure_put(&self.cache, &fkey, RENDERER_VERSION, &reason) {
                tracing::warn!("thumbnail cache: cannot record the failure of {fkey}: {e}");
            }
        }
        let served = if remember {
            Served::Failed
        } else {
            Served::Placeholder
        };
        Ok(Some((self.err_thumb(p, size, reason), served)))
    }

    /// Cached thumbnail only (never reads asset files). The app's fast path.
    pub fn cached(
        &self,
        reader: &CatalogReader,
        asset: &str,
        size: u32,
    ) -> Result<Option<Thumb>, CatalogError> {
        let Some(p) = prepare_mode(reader, asset, false, &self.limits)? else {
            return Ok(None);
        };
        let _db = cache::Session::open(&self.cache);
        // Thumbnails snap to 64-512; view sizes go through `cached_view` only.
        Ok(self
            .serve(None, &p, snap_size(size), Serve::CACHE_ONLY)?
            .map(|(t, _)| t))
    }

    /// A view size (1024 or 2048, PNG) of a `raster`-viewer asset from the cache only (contract
    /// v5 §19.25.3); never reads asset files. `NotFound` for any other asset or size.
    pub fn cached_view(
        &self,
        reader: &CatalogReader,
        asset: &str,
        size: u32,
    ) -> Result<Option<Thumb>, CatalogError> {
        if !VIEW_SIZES.contains(&size) {
            return Err(CatalogError::NotFound(format!("no view size {size}")));
        }
        let Some(p) = prepare_mode(reader, asset, false, &self.limits)? else {
            // The key needs a read; only a raster asset may go on to render.
            return Ok(None);
        };
        if !p.raster {
            return Err(CatalogError::NotFound(
                "only raster-viewer assets have view sizes".into(),
            ));
        }
        let _db = cache::Session::open(&self.cache);
        Ok(self
            .serve(None, &p, size, Serve::CACHE_ONLY)?
            .map(|(t, _)| t))
    }

    /// A view size of a `raster`-viewer asset, cached or rendered now (contract v5 §19.25.3:
    /// on demand only, never by `thumbs` jobs). `NotFound` for any other asset or size.
    pub fn view(
        &self,
        reader: &CatalogReader,
        asset: &str,
        size: u32,
    ) -> Result<Thumb, CatalogError> {
        if !VIEW_SIZES.contains(&size) {
            return Err(CatalogError::NotFound(format!("no view size {size}")));
        }
        let p = prepare(reader, asset)?;
        if !p.raster {
            return Err(CatalogError::NotFound(
                "only raster-viewer assets have view sizes".into(),
            ));
        }
        let roots = reader.roots();
        let _db = cache::Session::open(&self.cache);
        self.serve(Some(&roots), &p, size, Serve::RENDER)?
            .map(|(t, _)| t)
            .ok_or_else(|| CatalogError::Unavailable("no view".into()))
    }

    /// An SWF frame (`frame` in the timeline's `sample`, `size` in `asset_render::FRAME_SIZES`,
    /// PNG) from the cache only (contract v5 §19.26.5); never reads asset files. `NotFound` for
    /// any other asset, size or frame. `Ok(None)`: not cached (or, without a current `swf` row,
    /// the frame cannot be checked without reading: [`PreviewService::frame`] decides).
    pub fn cached_frame(
        &self,
        reader: &CatalogReader,
        asset: &str,
        size: u32,
        frame: u32,
    ) -> Result<Option<Thumb>, CatalogError> {
        let p = self.frame_source(reader, asset, size, false)?;
        match swf_timeline(reader, &p, false, &self.limits) {
            Some(t) => check_frame(&t, frame)?,
            None => return Ok(None),
        }
        let _db = cache::Session::open(&self.cache);
        Ok(self.frame_hit(&p, size, frame))
    }

    /// An SWF frame, cached or rendered now (contract v5 §19.26.5: on demand on the thumbnail
    /// pool, never by `thumbs` jobs). Cache file `{h}-r{rv}-s{size}-f{frame}.png`, `thumbs` row
    /// key `<render key>#f<frame>`, failure key `<render key>#swf2#f<frame>@<size>`. `NotFound`
    /// for any other asset, size or frame.
    pub fn frame(
        &self,
        reader: &CatalogReader,
        asset: &str,
        size: u32,
        frame: u32,
    ) -> Result<Thumb, CatalogError> {
        let p = self.frame_source(reader, asset, size, true)?;
        let not_found = || CatalogError::NotFound("the SWF's frames cannot be read".into());
        // FE-8 M1: without a current `swf` row the timeline comes from the blob's entry, and the
        // frame below is drawn from the same read and the same decode.
        let roots = reader.roots();
        let target = p.pack_id.as_ref().zip(p.main.as_ref());
        let view =
            target.map(|(pack, main)| PackView::new(&roots, pack, std::iter::once(main.clone())));
        let mut input: Option<Result<SwfInput, ReadFail>> = None;
        let t = match swf_timeline(reader, &p, false, &self.limits) {
            Some(t) => t,
            None => {
                let (Some(view), Some((_, main))) = (view.as_ref(), target) else {
                    return Err(not_found());
                };
                let got =
                    swf_input(view, main, &self.limits, true, true).map_err(|_| not_found())?;
                let t = got.timeline().ok_or_else(not_found)?;
                input = Some(Ok(got));
                t
            }
        };
        check_frame(&t, frame)?;
        let _db = cache::Session::open(&self.cache);
        if let Some(t) = self.frame_hit(&p, size, frame) {
            return Ok(t);
        }
        let (Some(view), Some((_, main))) = (view.as_ref(), target) else {
            return Ok(self.frame_err(&p, size, "no_hash".to_owned()));
        };
        let input = input.unwrap_or_else(|| swf_input(view, main, &self.limits, false, true));
        let (reason, remember) = match input {
            Ok(input) => {
                let drawn = on_big_stack(|| match input.bytes() {
                    Some(bytes) => asset_render::swf::render_swf_frame(bytes, frame, size)
                        .map_err(|e| e.to_string()),
                    None => Err("malformed: no SWF bytes".to_owned()),
                })
                .and_then(|r| r);
                match drawn {
                    Ok(r) if r.width > 0 && r.height > 0 => {
                        let bytes = encode::encode_png(&r);
                        let path =
                            cache::frame_path(&self.dir, &p.key, RENDERER_VERSION, size, frame);
                        self.store_file(&path, &frame_row_key(&p, frame), size, &bytes);
                        return Ok(self.make_thumb(&p, bytes, false, None, true));
                    }
                    Ok(_) => ("empty".to_owned(), true),
                    Err(e) => (reason_code(&e), true),
                }
            }
            Err(ReadFail::TooLarge) => ("limit:file_bytes".to_owned(), true),
            Err(ReadFail::Changed) => ("changed_on_disk".to_owned(), false),
            Err(ReadFail::Unavailable(_)) => ("unavailable".to_owned(), false),
            Err(ReadFail::Refused(_)) => ("refused".to_owned(), false),
            Err(ReadFail::Io(_)) => ("io_error".to_owned(), false),
        };
        if remember {
            let fkey = frame_failure_key(&p, size, frame);
            if let Err(e) = cache::failure_put(&self.cache, &fkey, RENDERER_VERSION, &reason) {
                tracing::warn!("thumbnail cache: cannot record the failure of {fkey}: {e}");
            }
        }
        Ok(self.frame_err(&p, size, reason))
    }

    /// The prepared SWF of a frame request; `NotFound` unless `size` is a frame size and the
    /// asset's viewer is `raster` with source `swf`.
    fn frame_source(
        &self,
        reader: &CatalogReader,
        asset: &str,
        size: u32,
        may_read: bool,
    ) -> Result<Prepared, CatalogError> {
        if !asset_render::FRAME_SIZES.contains(&size) {
            return Err(CatalogError::NotFound(format!("no frame size {size}")));
        }
        let p = prepare_mode(reader, asset, may_read, &self.limits)?
            .filter(|p| p.raster && is_swf(p) && !p.tombstoned);
        p.ok_or_else(|| CatalogError::NotFound("only SWF assets have frames".into()))
    }

    /// A cached frame file, or its remembered failure (`ERR`, never cacheable).
    fn frame_hit(&self, p: &Prepared, size: u32, frame: u32) -> Option<Thumb> {
        let path = cache::frame_path(&self.dir, &p.key, RENDERER_VERSION, size, frame);
        match std::fs::read(&path) {
            Ok(b) if encode::thumb_intact(&b) => {
                return Some(self.make_thumb(p, b, false, None, true));
            }
            Ok(_) => {
                let _ = std::fs::remove_file(&path);
                let _ = cache::thumb_delete(
                    &self.cache,
                    &frame_row_key(p, frame),
                    RENDERER_VERSION,
                    size,
                );
            }
            Err(_) => {}
        }
        let fkey = frame_failure_key(p, size, frame);
        match cache::failure_get(&self.cache, &fkey, RENDERER_VERSION) {
            Ok(Some(reason)) => Some(self.frame_err(p, size, reason_code(&reason))),
            _ => None,
        }
    }

    /// Cached, or rendered now and cached. A failed render is remembered in `thumb_failures` and
    /// served as an `ERR` placeholder until the renderer version changes.
    pub fn thumb(
        &self,
        reader: &CatalogReader,
        asset: &str,
        size: u32,
    ) -> Result<Thumb, CatalogError> {
        let p = prepare(reader, asset)?;
        let roots = reader.roots();
        let _db = cache::Session::open(&self.cache);
        // Thumbnails snap to 64-512; view sizes go through `view` only.
        self.serve(Some(&roots), &p, snap_size(size), Serve::RENDER)?
            .map(|(t, _)| t)
            .ok_or_else(|| CatalogError::Unavailable("no thumbnail".into()))
    }

    /// 1..=48 IDs or handles. 48 cached cells < 2 s (plan §8 Phase 4 exit; target 0.5 s).
    pub fn sheet(
        &self,
        reader: &CatalogReader,
        ids: &[String],
        opts: &PreviewOptions,
    ) -> Result<PreviewSheet, CatalogError> {
        if ids.is_empty() || ids.len() > asset_render::sheet::MAX_CELLS {
            return Err(CatalogError::Invalid(format!(
                "pass 1-{} asset IDs or handles; got {}",
                asset_render::sheet::MAX_CELLS,
                ids.len()
            )));
        }
        let mut missing = Vec::new();
        let mut prepared = Vec::new();
        for id in ids {
            match prepare(reader, id) {
                Ok(p) => prepared.push(p),
                Err(CatalogError::NotFound(_) | CatalogError::Invalid(_)) => {
                    missing.push(id.clone());
                }
                Err(e) => return Err(e),
            }
        }
        if prepared.is_empty() {
            let shown: Vec<&str> = missing.iter().take(5).map(String::as_str).collect();
            return Err(CatalogError::NotFound(format!(
                "none of the ids resolve to an asset: {}",
                shown.join(", ")
            )));
        }
        let mut warnings = Vec::new();
        let n = prepared.len();
        let max_cell = if n == 1 { 512 } else { 256 };
        let cell = opts.cell.clamp(64, max_cell);
        if cell != opts.cell {
            warnings.push(format!(
                "cell size {} is outside 64-{max_cell} for {n} asset(s); used {cell}",
                opts.cell
            ));
        }
        let thumb_size = snap_size(cell);
        let roots = reader.roots();
        let threads = default_threads().min(4);
        let served: Vec<Result<(Thumb, Served), String>> = par_map(
            &prepared,
            threads,
            || cache::Session::open(&self.cache),
            |p| match self.serve(Some(&roots), p, thumb_size, Serve::RENDER) {
                Ok(Some(t)) => Ok(t),
                Ok(None) => Err("no thumbnail".to_owned()),
                Err(e) => Err(e.to_string()),
            },
        );
        let mut cells = Vec::with_capacity(n);
        let mut legend = Vec::with_capacity(n);
        for (i, (p, s)) in prepared.iter().zip(served).enumerate() {
            let (image, problem) = match s {
                Ok((t, served)) => match encode::decode_thumb(&t.bytes) {
                    Ok(r) => (Ok(r), t.problem.clone()),
                    Err(_) if matches!(served, Served::Cached) => {
                        // A cached file that does not decode is dropped and drawn again
                        // (FE-4 L3).
                        let _ = std::fs::remove_file(self.file_of(&p.key, thumb_size));
                        let _db = cache::Session::open(&self.cache);
                        match self.serve(Some(&roots), p, thumb_size, Serve::RENDER) {
                            Ok(Some((t, _))) => match encode::decode_thumb(&t.bytes) {
                                Ok(r) => (Ok(r), t.problem.clone()),
                                Err(e) => (Err(e), Some("decode_failed".to_owned())),
                            },
                            _ => (Err("decode".to_owned()), Some("decode_failed".to_owned())),
                        }
                    }
                    Err(e) => (Err(e), Some("decode_failed".to_owned())),
                },
                Err(e) => (Err(e.clone()), Some(e)),
            };
            let drawn = image.is_ok() && problem.is_none();
            cells.push(SheetCell { image });
            legend.push(LegendCell {
                cell: i as u32 + 1,
                id: p.id.clone(),
                handle: p.handle.clone(),
                name: p.name.clone(),
                kind: p.kind.clone(),
                pack: p.pack.clone(),
                formats: p.formats.clone(),
                shown: if drawn { p.shown.clone() } else { None },
                problem,
            });
        }
        let sheet = asset_render::sheet::compose(
            &cells,
            &SheetOptions {
                cell,
                columns: None,
                background: match opts.background {
                    PreviewBackground::Checker => Background::Checker,
                    PreviewBackground::White => Background::White,
                    PreviewBackground::Dark => Background::Dark,
                    PreviewBackground::Transparent => Background::Transparent,
                },
                numbers: opts.numbers,
            },
        )
        .map_err(|e| CatalogError::Io(std::io::Error::other(e)))?;
        if sheet.cell != cell {
            warnings.push(format!(
                "cell size reduced to {} to keep the PNG under 2 MB",
                sheet.cell
            ));
        }
        Ok(PreviewSheet {
            png: sheet.png,
            legend: PreviewLegend {
                width: sheet.width,
                height: sheet.height,
                cell: sheet.cell,
                columns: sheet.columns,
                cells: legend,
                missing,
                warnings,
            },
        })
    }

    /// Plan a thumbnail job (contract v5 §19.24.1): runs the pack searches once and freezes the
    /// ID list (selection order, then search order, active only) and the snapped sizes.
    pub fn warm_plan(
        &self,
        reader: &CatalogReader,
        req: &ThumbsRequest,
    ) -> Result<WarmJob, CatalogError> {
        let started = Instant::now();
        let mut sizes: Vec<u32> = if req.sizes.is_empty() {
            vec![128, 256]
        } else {
            req.sizes.clone()
        };
        sizes = sizes.into_iter().map(snap_size).collect();
        sizes.sort_unstable();
        sizes.dedup();

        let packs = reader.packs()?;
        let selected: Vec<String> = if req.packs.is_empty() {
            packs
                .iter()
                .filter(|p| p.available)
                .map(|p| p.pack.clone())
                .collect()
        } else {
            let mut v = Vec::new();
            for want in &req.packs {
                let Some(p) = packs.iter().find(|p| &p.pack == want) else {
                    return Err(CatalogError::NotFound(format!(
                        "no pack {want} in the catalog"
                    )));
                };
                if !p.available {
                    tracing::warn!("thumbs: the folder of pack {want} is not on this machine");
                }
                if !v.contains(want) {
                    v.push(want.clone());
                }
            }
            v
        };
        let mut ids: Vec<String> = Vec::new();
        let mut pack_of: Vec<u32> = Vec::new();
        for (pi, slug) in selected.iter().enumerate() {
            let mut cursor = None;
            loop {
                crate::analysis::job_event("search");
                let page = reader.search(&SearchRequest {
                    filters: Filters {
                        packs: vec![slug.clone()],
                        ..Default::default()
                    },
                    limit: MAX_LIMIT,
                    cursor: cursor.take(),
                    ..Default::default()
                })?;
                for h in page.hits {
                    if let Hit::Asset(a) = h {
                        if a.status == "active" {
                            ids.push(a.id);
                            pack_of.push(pi as u32);
                        }
                    }
                }
                match page.next_cursor {
                    Some(c) => cursor = Some(c),
                    None => break,
                }
            }
        }
        let threads = if req.threads == 0 {
            default_threads()
        } else {
            req.threads
        };
        Ok(WarmJob {
            ids,
            pack_of,
            packs: selected,
            sizes,
            threads,
            force: req.force,
            next: 0,
            rendered: 0,
            cached: 0,
            placeholders: 0,
            failed: 0,
            skipped: 0,
            bytes_written: 0,
            times: Vec::new(),
            started,
        })
    }

    /// Warm one asset of a job at every size of the job: the outcome, the bytes written and the
    /// render milliseconds of the thumbnails drawn.
    fn warm_one(
        &self,
        reader: &CatalogReader,
        roots: &Roots,
        id: &str,
        sizes: &[u32],
        how: Serve,
    ) -> (AssetOutcome, u64, Vec<f64>) {
        let mut bytes = 0u64;
        let mut times = Vec::new();
        crate::analysis::job_event("prepare");
        let p = match prepare(reader, id) {
            Ok(p) => p,
            Err(CatalogError::NotFound(_)) => return (AssetOutcome::Skipped, 0, times),
            Err(e) => {
                tracing::warn!("thumbs: {id}: {e}");
                return (AssetOutcome::Failed, 0, times);
            }
        };
        let (mut any_failed, mut any_rendered, mut any_cached, mut any_ph) =
            (false, false, false, false);
        for &size in sizes {
            crate::analysis::job_event("thumb_lookup");
            match self.serve(Some(roots), &p, size, how) {
                Ok(Some((t, served))) => match served {
                    Served::Cached => any_cached = true,
                    Served::Rendered(ms) => {
                        bytes += t.bytes.len() as u64;
                        times.push(ms);
                        any_rendered = true;
                    }
                    Served::Placeholder => any_ph = true,
                    Served::Failed => any_failed = true,
                },
                Ok(None) => {}
                Err(e) => {
                    tracing::warn!("thumbs: {id}: {e}");
                    any_failed = true;
                }
            }
        }
        let outcome = if any_failed {
            AssetOutcome::Failed
        } else if any_rendered {
            AssetOutcome::Rendered
        } else if any_ph {
            AssetOutcome::Placeholder
        } else if any_cached {
            AssetOutcome::Cached
        } else {
            AssetOutcome::Failed
        };
        (outcome, bytes, times)
    }

    /// One budgeted step of a planned thumbnail job (contract v5 §19.24.1): resumes at the job's
    /// cursor; `Progress.done` / `total` are cumulative over the whole job. A step after
    /// completion is a no-op.
    ///
    /// Workers check the deadline before claiming the next plan index and always finish a
    /// claimed one, so after the step every index below the new cursor has been processed.
    pub fn warm_step(
        &self,
        reader: &CatalogReader,
        job: &mut WarmJob,
        budget: Option<Duration>,
        progress: &(dyn Fn(&crate::analysis::Progress) + Sync),
    ) -> Result<(), CatalogError> {
        let total = job.ids.len();
        if job.next >= total {
            return Ok(());
        }
        let deadline = budget.map(|b| Instant::now() + b);
        let roots = reader.roots();
        let base = job.next;
        let next = AtomicUsize::new(base);
        let finished = AtomicUsize::new(0);
        let (rendered, cached, placeholders, failed, skipped, bytes) = (
            AtomicU64::new(0),
            AtomicU64::new(0),
            AtomicU64::new(0),
            AtomicU64::new(0),
            AtomicU64::new(0),
            AtomicU64::new(0),
        );
        let times: Mutex<Vec<f64>> = Mutex::new(Vec::new());
        let gate = ProgressGate::new(Duration::from_millis(100));
        // Index of the last finished item (usize::MAX: none yet), for `Progress.pack`.
        let last_item = AtomicUsize::new(usize::MAX);
        let threads = job.threads.clamp(1, (total - base).max(1));
        let how = Serve {
            render: true,
            bytes: false,
            force: job.force,
        };
        let (ids, sizes) = (&job.ids, &job.sizes);
        let pack_name = |i: usize| -> Option<String> {
            let p = *job.pack_of.get(i)? as usize;
            job.packs.get(p).cloned()
        };
        let work = || {
            let _db = cache::Session::open(&self.cache);
            loop {
                if deadline.is_some_and(|d| Instant::now() >= d) {
                    break;
                }
                let i = next.fetch_add(1, Ordering::SeqCst);
                let Some(id) = ids.get(i) else { break };
                let (outcome, written, ms) = self.warm_one(reader, &roots, id, sizes, how);
                bytes.fetch_add(written, Ordering::Relaxed);
                if !ms.is_empty() {
                    if let Ok(mut g) = times.lock() {
                        g.extend(ms);
                    }
                }
                let slot = match outcome {
                    AssetOutcome::Rendered => &rendered,
                    AssetOutcome::Cached => &cached,
                    AssetOutcome::Placeholder => &placeholders,
                    AssetOutcome::Failed => &failed,
                    AssetOutcome::Skipped => &skipped,
                };
                slot.fetch_add(1, Ordering::Relaxed);
                last_item.store(i, Ordering::SeqCst);
                finished.fetch_add(1, Ordering::SeqCst);
                // FE-7 L6: `done` is read and emitted under the gate's lock, so a worker
                // pre-empted after finishing its item never emits a smaller `done` later.
                gate.offer(
                    || (base + finished.load(Ordering::SeqCst)) as u64,
                    |done| {
                        progress(&Progress {
                            job: "thumbs".into(),
                            stage: "render".into(),
                            pack: pack_name(i),
                            done,
                            total: total as u64,
                        })
                    },
                );
            }
        };
        std::thread::scope(|s| {
            for _ in 1..threads {
                let _ = std::thread::Builder::new()
                    .stack_size(16 * 1024 * 1024)
                    .spawn_scoped(s, work);
            }
            work();
        });
        // Every claimed index was finished, and claims are consecutive from `base`.
        job.next = next.load(Ordering::SeqCst).min(total);
        debug_assert_eq!(job.next - base, finished.load(Ordering::SeqCst));
        job.rendered += rendered.into_inner();
        job.cached += cached.into_inner();
        job.placeholders += placeholders.into_inner();
        job.failed += failed.into_inner();
        job.skipped += skipped.into_inner();
        job.bytes_written += bytes.into_inner();
        job.times.extend(times.into_inner().unwrap_or_default());
        let last = last_item.load(Ordering::SeqCst);
        progress(&Progress {
            job: "thumbs".into(),
            stage: "render".into(),
            pack: pack_name(last),
            done: job.next as u64,
            total: total as u64,
        });
        Ok(())
    }

    /// `thumbs`: warm the cache for whole packs (budgeted, resumable by construction).
    ///
    /// Counts are per (asset, size): `rendered` were drawn now, `cached` were already in the
    /// cache, `placeholders` have no renderer (or no files on this machine), `failed` could not
    /// be rendered (now, or remembered from an earlier run). `assets` is the number of assets
    /// visited.
    ///
    /// Contract v5 §19.24.1: [`PreviewService::warm_plan`], then one
    /// [`PreviewService::warm_step`] with `req.budget`.
    pub fn warm(
        &self,
        reader: &CatalogReader,
        req: &ThumbsRequest,
        progress: &(dyn Fn(&crate::analysis::Progress) + Sync),
    ) -> Result<ThumbsReport, CatalogError> {
        let mut job = self.warm_plan(reader, req)?;
        self.warm_step(reader, &mut job, req.budget, progress)?;
        Ok(job.report())
    }
}

#[cfg(test)]
mod gate_tests {
    use super::*;

    /// FE-7 L6: workers that finish items and offer progress concurrently (and may be pre-empted
    /// between the two) never make the emitted `done` go down.
    #[test]
    fn progress_gate_is_monotone_under_contention() {
        let gate = ProgressGate::new(Duration::ZERO);
        let finished = AtomicU64::new(0);
        let seen: Mutex<Vec<u64>> = Mutex::new(Vec::new());
        std::thread::scope(|s| {
            for t in 0..8u64 {
                let (gate, finished, seen) = (&gate, &finished, &seen);
                s.spawn(move || {
                    for k in 0..2_000u64 {
                        finished.fetch_add(1, Ordering::SeqCst);
                        if (k + t) % 7 == 0 {
                            std::thread::yield_now();
                        }
                        gate.offer(
                            || finished.load(Ordering::SeqCst),
                            |v| seen.lock().unwrap().push(v),
                        );
                    }
                });
            }
        });
        let seen = seen.into_inner().unwrap();
        assert!(!seen.is_empty());
        assert!(seen.windows(2).all(|w| w[0] < w[1]), "not monotone");
        assert!(*seen.last().unwrap() <= 16_000);
    }

    #[test]
    fn progress_gate_throttles() {
        let gate = ProgressGate::new(Duration::from_secs(3600));
        let mut n = 0;
        for v in 1..100 {
            gate.offer(|| v, |_| n += 1);
        }
        assert_eq!(n, 0, "nothing before the first interval");
    }
}
