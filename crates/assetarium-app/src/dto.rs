//! App DTOs (camelCase). Mirrored exactly by `src/api/types.ts`; a change here is a contract
//! change (§19.5.3). Owner: WP-61 (bodies), frozen by WP-40.

use serde::{Deserialize, Serialize};

pub use asset_catalog::analysis::{AssetAnalysis, Progress};
pub use asset_catalog::dto::{
    AssetDetail, LicenseCandidate, LicenseDetection, LicenseInfo, LicenseSpec, PackDto,
    PackLicenseReport, RelatedResponse, RigMatch, RigSummary, SetLicenseRequest, SetLicenseResult,
};

/// Error crossing IPC: `{kind, message}` (Iconarium `CmdError`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[error("{kind}: {message}")]
pub struct AppError {
    /// `no_catalog` | `not_found` | `invalid` | `stale` | `denied` | `unavailable` |
    /// `unsupported` | `io` | `error`
    pub kind: String,
    pub message: String,
}

impl AppError {
    pub fn new(kind: &str, message: impl Into<String>) -> AppError {
        AppError {
            kind: kind.to_owned(),
            message: message.into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    /// Gallery cell size: 96..=256 (default 160); thumbnails requested at 128 or 256 (2x screens).
    pub cell_size: u32,
    /// Run `analyze` for packs with pending blobs after start.
    pub auto_analyze: bool,
    /// `checker` | `white` | `dark`
    pub background: String,
    /// Preferred format for copy-path, drag-out and import: `gltf` (default) | `glb` | `fbx` | `obj`.
    pub preferred_format: String,
    /// Viewer: grid and axes on.
    pub viewer_grid: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            cell_size: 160,
            auto_analyze: true,
            background: "checker".into(),
            preferred_format: "gltf".into(),
            viewer_grid: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogInfo {
    /// Display path of the catalog folder (machine-local; shown in the UI only).
    pub path: String,
    pub generation: i64,
    pub packs: Vec<PackDto>,
    pub assets: u64,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JobStatus {
    /// `analyze` | `thumbs`
    pub job: String,
    /// `idle` | `running` | `done` | `failed` | `canceled`
    pub state: String,
    pub done: u64,
    pub total: u64,
    pub pack: Option<String>,
    pub message: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppState {
    pub version: String,
    /// `windows` | `linux` | `macos` | `bridge`
    pub platform: String,
    pub catalog: Option<CatalogInfo>,
    /// No catalog configured, or it cannot be read: the UI shows the setup screen.
    pub setup_needed: bool,
    pub setup_problem: Option<String>,
    pub settings: Settings,
    pub jobs: Vec<JobStatus>,
    /// Formats hidden on this machine (`config.toml` `[search] hidden_formats`, default
    /// `["meta", "url", "xml"]`, §19.25.8 item 3), normalized (contract v5 §19.25.6).
    #[serde(default)]
    pub hidden_formats: Vec<String>,
}

/// Filters as the UI sends them (§7 `Filters`, asset level).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FilterSpec {
    pub packs: Vec<String>,
    pub subpacks: Vec<String>,
    pub kinds: Vec<String>,
    pub categories: Vec<String>,
    pub tags: Vec<String>,
    pub formats: Vec<String>,
    pub licenses: Vec<String>,
    pub rigged: Option<bool>,
    pub animated: Option<bool>,
    pub tile_size: Option<u32>,
    pub folder: Option<String>,
    /// `[name, value]` taxonomy facets (theme, style, colour, ...).
    pub facets: Vec<[String; 2]>,
    /// `active` (default) | `tombstoned` | `any`
    pub status: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SearchQuery {
    pub query: String,
    pub filters: FilterSpec,
}

/// `search` returns bytes, not JSON (§19.5.4): `b"ASR1"`, u32 LE count, i64 LE generation, then
/// `count` u32 LE row numbers in rank order. 250k rows = 1 MB.
pub const SEARCH_MAGIC: &[u8; 4] = b"ASR1";

pub fn encode_rows(generation: i64, rows: &[u32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(16 + rows.len() * 4);
    out.extend_from_slice(SEARCH_MAGIC);
    out.extend_from_slice(&(rows.len() as u32).to_le_bytes());
    out.extend_from_slice(&generation.to_le_bytes());
    for r in rows {
        out.extend_from_slice(&r.to_le_bytes());
    }
    out
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FacetValue {
    pub value: String,
    pub count: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FacetGroup {
    /// `pack` | `kind` | `category` | `format` | `tag` | `rigged` | `animated` | `tile_size` |
    /// `license` | `status` | taxonomy facet names
    pub name: String,
    pub values: Vec<FacetValue>,
    /// Count of values not listed (beyond 50).
    pub other: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FacetCountsDto {
    pub generation: i64,
    pub total: u64,
    pub groups: Vec<FacetGroup>,
    /// The hidden formats this count applied (hidden minus the selected formats; §19.25.6).
    #[serde(default)]
    pub hidden_formats: Vec<String>,
    /// Matching assets left out because every representation format is hidden (§19.25.6).
    #[serde(default)]
    pub hidden_excluded: u64,
}

/// One gallery cell.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetCard {
    pub row: u32,
    pub id: String,
    pub handle: String,
    pub name: String,
    pub kind: String,
    pub media: String,
    pub pack: String,
    pub subpack: Option<String>,
    pub category: Option<String>,
    /// First 6 effective tags.
    pub tags: Vec<String>,
    pub formats: Vec<String>,
    pub status: String,
    pub rigged: bool,
    pub animated: bool,
    /// Cache-busting token for the thumb URL (`thumb.localhost/{id}/{size}?v={thumbVersion}`):
    /// the render key's short hash plus the renderer version. Empty only for a dependency format
    /// (3DS, TMX, TSX, MAT) until its analysis row exists or its first thumbnail is served
    /// (contract v5 §19.25.9 item 1).
    pub thumb_version: String,
    pub match_field: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CardsResponse {
    pub generation: i64,
    pub cards: Vec<AssetCard>,
}

/// A file the viewer loads through the `pack` protocol. `packPath` = `{pack}/{rel}` with each
/// segment percent-encoded (the UI prefixes the protocol origin, §19.5.5).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackFile {
    pub rel: String,
    pub pack_path: String,
    pub size: u64,
    /// OBJ viewer only (contract v5 §19.26.8): the MTL reference's joined key (`RelPath::key()`
    /// form, `/`-separated, lowercased) that resolves to this file under the 8.3 rule; `rel`,
    /// `packPath` and `size` are the resolved file's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alias: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SheetGridDto {
    pub tile_w: u32,
    pub tile_h: u32,
    pub cols: u32,
    pub rows: u32,
    pub margin: u32,
    pub spacing: u32,
    pub confidence: f32,
    pub method: String,
    /// Named frames from an atlas sidecar (Kenney XML), if any: `[name, x, y, w, h]`.
    pub frames: Vec<(String, u32, u32, u32, u32)>,
}

/// Rasterizations the `raster` viewer requests on the `thumb` protocol (contract v5 §19.25.5).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RasterViewDto {
    /// View sizes (longest side, px): `asset_render::VIEW_SIZES` (`[1024, 2048]`).
    pub sizes: Vec<u32>,
    /// Hash of the render key (cache busting).
    pub version: String,
    /// Intrinsic px (SVG size, SWF stage, map px); absent for DXF.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    /// SWF with N >= 2 frames only (contract v5 §19.26.5): the scrubber's frames.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeline: Option<TimelineDto>,
}

/// An SWF's sampled frames for the raster viewer's scrubber (contract v5 §19.26.5). Frame URLs:
/// `thumb.localhost/{id}/{size}?f={frame}&v={RasterViewDto.version}`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimelineDto {
    /// N: top-level `ShowFrame` tags before `End`.
    pub frames: u32,
    /// Frames per second, clamped to [1, 60].
    pub frame_rate: f32,
    /// Sampled 1-based frame numbers (<= 120, strictly increasing, first 1, last N).
    pub sample: Vec<u32>,
    /// Frame sizes (longest side, px): `asset_render::FRAME_SIZES` (`[512, 1024]`).
    pub sizes: Vec<u32>,
}

/// What the detail panel's preview shows (§19.5.6, §19.25.5).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewerSource {
    /// `model` | `image` | `sheet` | `audio` | `font` | `raster` | `none`
    pub kind: String,
    /// Representation shown (`glb` > `gltf` > `fbx` > `obj` for models).
    pub format: Option<String>,
    pub main: Option<PackFile>,
    /// Companions of that representation (textures, `.bin`, `.mtl`).
    pub files: Vec<PackFile>,
    pub rig: Option<String>,
    pub clips: Vec<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub grid: Option<SheetGridDto>,
    pub duration_ms: Option<u64>,
    /// Why there is nothing to show (`pack root unavailable`, `tombstoned`, ...).
    pub problem: Option<String>,
    /// Kind `raster` only (svg, swf, tmx, dxf, mat; §19.25.5).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view: Option<RasterViewDto>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetView {
    pub detail: AssetDetail,
    pub analysis: Option<AssetAnalysis>,
    pub viewer: ViewerSource,
    /// Formats `copy_paths` / drag-out / import can use.
    pub formats: Vec<String>,
    pub available: bool,
}

/// Animation clips compatible with a rig (`find_related` mode `rig`), for the viewer's picker.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipSource {
    pub asset_id: String,
    pub name: String,
    pub format: String,
    pub main: PackFile,
    pub files: Vec<PackFile>,
    pub clips: Vec<String>,
    /// `exact` | `compatible` (contract v5 §19.24.2).
    #[serde(default)]
    pub relation: String,
    /// Joints the clip's rig has and the model lacks (`RigMatch.missingHere`): their tracks are
    /// dropped. Untrusted names.
    #[serde(default)]
    pub missing_on_model: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectDto {
    pub path: String,
    pub exists: bool,
    pub engine: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportItemDto {
    pub id: String,
    pub format: Option<String>,
    pub dest: Option<String>,
}

// ------------------------------------------------------------------ catalog management (WP-68)

/// One finding of [`PackPreflight`]. `blocking` findings refuse the add.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreflightNote {
    /// `inside_catalog` | `contains_catalog` | `already_registered` | `inside_pack_root` |
    /// `contains_pack_root` | `kenney_bundle_root` | `nested_repo` | `walk_truncated` | `empty`
    /// | `refused`
    pub code: String,
    pub blocking: bool,
    pub message: String,
    /// Pack-relative ignore glob the UI offers to add (`nested_repo`).
    pub ignore: Option<String>,
    /// Folders the note names (Kenney top folders to add one by one, nested repositories).
    pub folders: Vec<String>,
}

/// `preflight_pack`: a bounded, read-only look at a folder before `add_pack` (WP-68).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackPreflight {
    /// Canonical display path of the folder (machine-local).
    pub folder: String,
    /// The folder's own name.
    pub name: String,
    /// Suggested pack ID (a valid `PackId`, not yet in the catalog when possible).
    pub suggested_pack: String,
    pub suggested_title: String,
    /// A version found in the folder name or its parents (`v6.1` -> `6.1`).
    pub suggested_version: Option<String>,
    /// `default` | `kaykit` | `kenney` | `limezu`
    pub suggested_rules: String,
    /// Embedded rule packs, sorted.
    pub rule_packs: Vec<String>,
    /// Files seen by the bounded walk (`.git` folders and nested repositories excluded).
    pub files: u64,
    pub bytes: u64,
    /// The walk finished inside its time and entry caps (otherwise `files` is a lower bound).
    pub complete: bool,
    pub elapsed_ms: u64,
    /// First-level folders (at most 64, sorted).
    pub top_folders: Vec<String>,
    /// Pack-relative folders that hold their own `.git` (the scanner skips them).
    pub nested_repos: Vec<String>,
    pub notes: Vec<PreflightNote>,
    /// Some note is blocking.
    pub blocked: bool,
    /// Licence files found in the folder and the SPDX id they suggest (contract v5 §19.24.3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<LicenseDetection>,
}

/// `add_pack` arguments (WP-68): the flags of `pack add <pack> --from DIR`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AddPackRequest {
    pub dir: String,
    pub pack: String,
    pub version: String,
    pub title: Option<String>,
    pub license: Option<String>,
    pub rules: Option<String>,
    pub sha256: bool,
    pub ignore: Vec<String>,
    /// Then analyze, render thumbnails and classify (rules) the new pack.
    pub chain: bool,
    /// Pack-relative licence file, recorded with `license` (contract v5 §19.24.3).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub license_file: Option<String>,
    /// The developer made this pack: it needs no licence (contract v5 §19.27.2).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub own: bool,
    /// `false`: do not record the licence found in the pack's licence file (§19.27.3).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detect_license: Option<bool>,
}

/// `list_packs` row (WP-68).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackInfo {
    pub pack: String,
    pub title: String,
    pub release: String,
    pub assets: u64,
    pub license: Option<String>,
    /// Root folder on this machine as recorded in `roots.toml` (display path), if any.
    pub root: Option<String>,
    /// `available` | `missing` (recorded but not there) | `unset` (no root on this machine)
    pub root_status: String,
    /// Version of a staged update waiting for review (WP-69), newest first.
    #[serde(default)]
    pub staged: Option<String>,
    /// The developer made this pack; it needs no licence (contract v5 §19.27.2).
    #[serde(default)]
    pub own: bool,
    /// Date the licence was recorded from the pack's licence file (§19.27.3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license_detected: Option<String>,
}

/// `detect_git` (WP-68): whether `git` is on PATH, for the new-catalog dialog.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitInfo {
    pub found: bool,
    pub path: Option<String>,
}

/// `init_catalog` result (WP-68).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InitCatalogResult {
    /// Names created in the folder (`packs/`, `.gitignore`, `.gitattributes`, `.git/`).
    pub created: Vec<String>,
    /// `git init` ran and succeeded.
    pub git: bool,
    pub warnings: Vec<String>,
    pub state: AppState,
}

// ------------------------------------------------------------------ pack update, listings, CLI (WP-69)

/// `preflight_update`: a bounded, read-only look at a new release folder of `pack` (WP-69).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdatePreflight {
    pub pack: String,
    pub title: String,
    /// The committed release and its sequence number.
    pub current_release: String,
    pub current_seq: u64,
    /// The pack's folder on this machine (display path), if `roots.toml` has one.
    pub current_root: Option<String>,
    /// Canonical display path of the new release folder.
    pub folder: String,
    pub name: String,
    /// A version found in the folder name or its parents (`v6.1` -> `6.1`).
    pub suggested_version: Option<String>,
    /// The suggested version sorts after the current release (else an explicit sequence is needed).
    pub suggested_after_current: bool,
    pub files: u64,
    pub bytes: u64,
    pub complete: bool,
    pub elapsed_ms: u64,
    pub top_folders: Vec<String>,
    pub nested_repos: Vec<String>,
    /// `PreflightNote` codes of WP-68 plus `same_root` (the folder the pack already uses) and
    /// `license_changed` (non-blocking: the suggestion differs from the recorded id, §19.24.3).
    pub notes: Vec<PreflightNote>,
    pub blocked: bool,
    /// Licence files found in the new release folder (contract v5 §19.24.3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<LicenseDetection>,
}

/// `stage_update` arguments: `pack update <pack> --from DIR --version V [--seq N] [--rescan]`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StageUpdateRequest {
    pub pack: String,
    pub dir: String,
    pub version: String,
    /// Explicit sequence number (needed for a version that sorts before the current release).
    pub seq: Option<u64>,
    /// Forget the saved walk of the folder and walk it again.
    pub rescan: bool,
}

/// `report.files` of a staged update (camelCase of `asset_catalog::update::report::FileTally`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateFiles {
    pub unchanged: u64,
    pub moved_same_key: u64,
    pub moved_blob_only: u64,
    pub changed: u64,
    pub new: u64,
    pub removed: u64,
    pub ignored: u64,
    pub unindexable: u64,
    pub unreadable: u64,
    pub key_collision: u64,
    pub refs_missing: u64,
}

/// `report.assets` of a staged update.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateAssets {
    pub unchanged: u64,
    pub moved: u64,
    pub changed: u64,
    pub new: u64,
    pub tombstoned: u64,
    pub revived: u64,
}

/// One line of `report.subpacks` (one per previous slug and per new folder, slug order).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateSubpack {
    pub folder: Option<String>,
    pub slug: String,
    /// `blob:0.975` | `keys:0.950` | `new` | `root` | `gone`
    pub signal: String,
    pub tombstoned: u64,
    pub active_before: u64,
    /// The tombstone gate fires for this sub-pack (blocking until accepted).
    pub gate: bool,
}

/// One `report.attention` item.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateAttention {
    pub blocking: bool,
    /// `tombstone_gate` | `representation_lost` | `handle_changed` | `subpack_gone` |
    /// `subpack_new` | `refs_missing` | `project_unreadable`
    pub code: String,
    pub subpack: Option<String>,
    pub asset: Option<String>,
    pub reason: String,
    pub detail: Option<String>,
}

/// One `report.impact` line: a registered project's locked asset this release affects.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateImpact {
    pub project: String,
    pub asset: String,
    /// `moved` | `changed` | `revived` | `tombstoned`
    pub status: String,
    pub format: String,
}

/// A staged update waiting for Apply or Discard (`get_staged_update`, WP-69). The staged files live
/// in the machine-local data folder (`staging/<pack>/<version>/`); the catalog is unchanged.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StagedUpdate {
    pub pack: String,
    /// `from` -> `to` (the staged version).
    pub from: String,
    pub to: String,
    pub seq: u64,
    /// `folder` | `listing`
    pub source_kind: String,
    /// The folder or listing the release was staged from (machine-local display path).
    pub source_path: String,
    /// The staging folder (machine-local display path).
    pub staging_dir: String,
    /// The first input that changed since staging (`prev_ledger`, `pack_yaml`, ...): Apply would
    /// be refused; stage again.
    pub stale: Option<String>,
    pub files: UpdateFiles,
    pub assets: UpdateAssets,
    pub subpacks: Vec<UpdateSubpack>,
    /// Blocking items first; at most 200 (see `attention_total`).
    pub attention: Vec<UpdateAttention>,
    pub attention_total: u64,
    /// Slugs whose tombstone gate fires: each must be accepted for Apply.
    pub blocking_subpacks: Vec<String>,
    /// At most 200 (see `impact_total`).
    pub impact: Vec<UpdateImpact>,
    pub impact_total: u64,
    /// Registered projects with at least one impact line.
    pub impact_projects: u64,
    /// Assets queued for classification (new + changed + revived).
    pub reclassify: u64,
    /// The pack's folder on this machine now (display path), to compare with `source_path`.
    pub current_root: Option<String>,
}

/// `apply_update` arguments: `pack update <pack> --apply <staged report> [--accept-tombstones ...]
/// [--relink]`, then optionally analyze, thumbnails and classify the pack.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ApplyUpdateRequest {
    pub pack: String,
    /// The staged version (`StagedUpdate.to`).
    pub version: String,
    pub accept_tombstones: Vec<String>,
    /// Point the pack's folder at the folder the release was staged from.
    pub relink: bool,
    /// Then analyze, render thumbnails and classify the pack (only new and changed work is done).
    pub chain: bool,
}

/// `preflight_listing` arguments (WP-69): an older release from a hash listing.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ListingPreflightRequest {
    /// The listing file (absolute).
    pub file: String,
    /// `okf` | `assetarium` | `hashlist`
    pub format: String,
    /// Folder holding the same bytes (for example a later release), read for references.
    pub refs_from: Option<String>,
    /// Ignore globs that the add will use (they change what is listed and what needs references).
    pub ignore: Vec<String>,
}

/// `preflight_listing` (WP-69): the listing read and checked before the add starts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListingPreflight {
    /// Canonical display path of the listing.
    pub file: String,
    pub format: String,
    pub bytes: u64,
    /// Non-blank lines (including an `assetarium` header).
    pub lines: u64,
    /// Files the listing names (0 when it could not be read).
    pub listed: u64,
    /// Files kept after ignores, nested repositories and path checks.
    pub kept: u64,
    pub ignored: u64,
    pub unindexable: u64,
    pub key_collisions: u64,
    /// Hash algorithms every kept file carries (`blake3`, `sha256`).
    pub hashes: Vec<String>,
    /// The first format error, with its line number (the listing is not used while one exists).
    pub error: Option<ListingProblem>,
    /// Kept files that hold references (`.gltf`, `.glb`, `.obj`, `.mtl`).
    pub ref_bearing: u64,
    /// ... whose references are already in `cache.sqlite3`.
    pub refs_cached: u64,
    /// ... that need the references folder.
    pub refs_needed: u64,
    /// Canonical display path of the references folder, when given.
    pub refs_from: Option<String>,
    /// Of `refs_needed`: a file of the same size at the same path in the references folder (a
    /// quick look; the add matches by content, so moved files still count there).
    pub refs_same_path: Option<u64>,
    /// The same-path look finished inside its time cap.
    pub refs_checked_all: bool,
    pub suggested_pack: String,
    pub suggested_title: String,
    pub suggested_version: Option<String>,
    pub suggested_rules: String,
    pub rule_packs: Vec<String>,
    /// `listing_error` | `refs_needed` | `refs_unmatched` | `refs_folder` | `url_files` |
    /// `nested_repo` | `unindexable` | `too_large`
    pub notes: Vec<PreflightNote>,
    pub blocked: bool,
    /// Licence file candidates by name from the listing only; never a suggestion (§19.24.3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<LicenseDetection>,
}

/// A listing format error.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListingProblem {
    pub line: Option<u64>,
    pub message: String,
}

/// `add_pack_listing` arguments (WP-69): `pack add <pack> --from-manifest FILE --format F
/// --version V [--refs-from DIR] [--allow-missing-refs] ...`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AddListingRequest {
    pub listing: String,
    pub format: String,
    pub refs_from: Option<String>,
    pub allow_missing_refs: bool,
    pub pack: String,
    pub version: String,
    pub title: Option<String>,
    pub license: Option<String>,
    pub rules: Option<String>,
    pub sha256: bool,
    pub ignore: Vec<String>,
}

/// `cli_info` (WP-69): where `assetarium-cli` is, and the MCP registration commands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CliInfo {
    pub found: bool,
    /// Display path of the CLI executable, when found.
    pub path: Option<String>,
    /// Where it was looked for (display paths, in order).
    pub searched: Vec<String>,
    /// How to build it when it is missing (from the repository folder).
    pub build_command: String,
    /// `claude mcp add assetarium -- "<path>" mcp`, when found.
    pub mcp_command: Option<String>,
    /// The same with `--allow-import "<project>"`, one per registered project (existing ones).
    pub mcp_import_commands: Vec<CliProjectCommand>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CliProjectCommand {
    pub project: String,
    pub command: String,
}
