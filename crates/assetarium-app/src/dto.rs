//! App DTOs (camelCase). Mirrored exactly by `src/api/types.ts`; a change here is a contract
//! change (§19.5.3). Owner: WP-61 (bodies), frozen by WP-40.

use serde::{Deserialize, Serialize};

pub use asset_catalog::analysis::{AssetAnalysis, Progress};
pub use asset_catalog::dto::{AssetDetail, PackDto, RelatedResponse};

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
    /// the render key's short hash plus the renderer version; empty when not known yet.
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

/// What the detail panel's preview shows (§19.5.6).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewerSource {
    /// `model` | `image` | `sheet` | `audio` | `font` | `none`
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
