//! App commands as plain functions (§19.5.4). Owner: WP-61. `src-tauri` wraps each in a
//! `#[tauri::command]` of the same name (snake_case) run on the blocking pool; the bridge maps
//! `POST /api/{name}` to [`dispatch`]. Arguments are camelCase JSON objects named as below.

use crate::dto::*;
use crate::AppCore;

pub fn get_app_state(core: &AppCore) -> Result<AppState, AppError> {
    let _ = core;
    todo!("WP-61")
}

/// Write `config.toml` `catalog = '<dir>'` (machine-local) and reopen. `dir` must exist and
/// contain `packs/` or be empty (a new catalog); refused when inside a pack root (I5).
pub fn set_catalog(core: &AppCore, dir: &str) -> Result<AppState, AppError> {
    let _ = (core, dir);
    todo!("WP-61")
}

pub fn update_settings(core: &AppCore, patch: &serde_json::Value) -> Result<Settings, AppError> {
    let _ = (core, patch);
    todo!("WP-61")
}

/// Ranked rows, encoded with [`encode_rows`]. Errors: `invalid` for a bad glob or regex.
pub fn search(core: &AppCore, q: &SearchQuery) -> Result<Vec<u8>, AppError> {
    let _ = (core, q);
    todo!("WP-61")
}

pub fn facet_counts(core: &AppCore, q: &SearchQuery) -> Result<FacetCountsDto, AppError> {
    let _ = (core, q);
    todo!("WP-61")
}

/// Cards for rows of `generation`; `stale` when the snapshot moved on (the UI searches again).
pub fn get_cards(
    core: &AppCore,
    generation: i64,
    rows: &[u32],
    query: Option<&str>,
) -> Result<CardsResponse, AppError> {
    let _ = (core, generation, rows, query);
    todo!("WP-61")
}

pub fn get_asset_view(core: &AppCore, id: &str) -> Result<AssetView, AppError> {
    let _ = (core, id);
    todo!("WP-61")
}

/// `mode`: `family` | `kit` | `subpack` | `rig`.
pub fn list_related(
    core: &AppCore,
    id: &str,
    mode: &str,
    limit: u32,
) -> Result<RelatedResponse, AppError> {
    let _ = (core, id, mode, limit);
    todo!("WP-61")
}

/// Clips whose rig signature equals the asset's (for the 3D viewer's clip picker).
pub fn compatible_clips(core: &AppCore, id: &str) -> Result<Vec<ClipSource>, AppError> {
    let _ = (core, id);
    todo!("WP-61")
}

pub fn list_taxonomy(core: &AppCore) -> Result<asset_catalog::dto::TaxonomyResponse, AppError> {
    let _ = core;
    todo!("WP-61")
}

pub fn list_kits(
    core: &AppCore,
    pack: Option<&str>,
) -> Result<asset_catalog::dto::KitsResponse, AppError> {
    let _ = (core, pack);
    todo!("WP-61")
}

pub fn list_folders(
    core: &AppCore,
    pack: &str,
    folder: Option<&str>,
) -> Result<asset_catalog::dto::FolderListingDto, AppError> {
    let _ = (core, pack, folder);
    todo!("WP-61")
}

/// Thumbnail priority: visible first, then nearby; everything else pending is dropped.
pub fn set_viewport(core: &AppCore, visible: &[String], nearby: &[String]) -> Result<(), AppError> {
    let _ = (core, visible, nearby);
    todo!("WP-61")
}

/// Absolute paths (display form) of the chosen representation and its companions, one per line,
/// for the clipboard. `format` default: settings `preferredFormat`, else §10's default order.
pub fn copy_paths(
    core: &AppCore,
    ids: &[String],
    format: Option<&str>,
) -> Result<String, AppError> {
    let _ = (core, ids, format);
    todo!("WP-61")
}

/// Files for a native drag-out (the shell starts the OS drag; §19.5.7). Representation first.
pub fn drag_files(
    core: &AppCore,
    ids: &[String],
    format: Option<&str>,
) -> Result<Vec<std::path::PathBuf>, AppError> {
    let _ = (core, ids, format);
    todo!("WP-61")
}

pub fn list_projects(core: &AppCore) -> Result<Vec<ProjectDto>, AppError> {
    let _ = core;
    todo!("WP-61")
}

/// Import into a registered project (`projects add`), through
/// `asset_catalog::project::sync::import_assets` with the registered projects as the allowed set.
pub fn import_into_project(
    core: &AppCore,
    project: &str,
    items: &[ImportItemDto],
) -> Result<asset_catalog::project::sync::SyncResult, AppError> {
    let _ = (core, project, items);
    todo!("WP-61")
}

/// Overlay tag edit from the detail panel (Phase 5 `tagging::tag`).
pub fn tag_assets(
    core: &AppCore,
    req: &asset_catalog::tagging::TagRequest,
) -> Result<asset_catalog::tagging::TagResult, AppError> {
    let _ = (core, req);
    todo!("WP-61")
}

/// `analyze` | `thumbs`
pub fn start_job(core: &AppCore, job: &str) -> Result<JobStatus, AppError> {
    let _ = (core, job);
    todo!("WP-61")
}

pub fn cancel_job(core: &AppCore, job: &str) -> Result<JobStatus, AppError> {
    let _ = (core, job);
    todo!("WP-61")
}

/// Reply of [`dispatch`]: JSON, or bytes with a MIME type (only `search`).
pub enum Reply {
    Json(serde_json::Value),
    Bytes(Vec<u8>, &'static str),
}

/// Name -> command for the bridge. Names and argument keys exactly as the Tauri commands
/// (`get_cards` takes `{generation, rows, query}`). Commands that need a window (`pick_catalog`,
/// `start_drag`, `reveal`) answer `unsupported`.
pub fn dispatch(core: &AppCore, name: &str, args: &serde_json::Value) -> Result<Reply, AppError> {
    let _ = (core, name, args);
    todo!("WP-61")
}
