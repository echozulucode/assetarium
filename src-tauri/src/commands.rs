//! `#[tauri::command]` wrappers: one per `assetarium_app::commands` function, same name and
//! camelCase argument keys, run with `spawn_blocking`; plus the three window-bound commands
//! (`pick_catalog`, `start_drag`, `reveal`) and the two protocol handlers. Owner: WP-61.
//! Signatures below are the frozen IPC surface (§19.5.4); bodies are WP-61's.

use std::sync::Arc;

use assetarium_app::dto::*;
use assetarium_app::AppCore;
use tauri::ipc::Response;
use tauri::{State, UriSchemeContext, UriSchemeResponder};

type Core<'a> = State<'a, Arc<AppCore>>;
type R<T> = Result<T, AppError>;

#[tauri::command]
pub async fn get_app_state(core: Core<'_>) -> R<AppState> {
    let _ = core;
    todo!("WP-61")
}
#[tauri::command]
pub async fn set_catalog(core: Core<'_>, dir: String) -> R<AppState> {
    let _ = (core, dir);
    todo!("WP-61")
}
/// Native folder picker, then `set_catalog`; `None` when cancelled.
#[tauri::command]
pub async fn pick_catalog(app: tauri::AppHandle, core: Core<'_>) -> R<Option<AppState>> {
    let _ = (app, core);
    todo!("WP-61")
}
#[tauri::command]
pub async fn update_settings(core: Core<'_>, patch: serde_json::Value) -> R<Settings> {
    let _ = (core, patch);
    todo!("WP-61")
}
/// Binary response (`ASR1` rows).
#[tauri::command]
pub async fn search(core: Core<'_>, q: SearchQuery) -> R<Response> {
    let _ = (core, q);
    todo!("WP-61")
}
#[tauri::command]
pub async fn facet_counts(core: Core<'_>, q: SearchQuery) -> R<FacetCountsDto> {
    let _ = (core, q);
    todo!("WP-61")
}
#[tauri::command]
pub async fn get_cards(
    core: Core<'_>,
    generation: i64,
    rows: Vec<u32>,
    query: Option<String>,
) -> R<CardsResponse> {
    let _ = (core, generation, rows, query);
    todo!("WP-61")
}
#[tauri::command]
pub async fn get_asset_view(core: Core<'_>, id: String) -> R<AssetView> {
    let _ = (core, id);
    todo!("WP-61")
}
#[tauri::command]
pub async fn list_related(
    core: Core<'_>,
    id: String,
    mode: String,
    limit: Option<u32>,
) -> R<RelatedResponse> {
    let _ = (core, id, mode, limit);
    todo!("WP-61")
}
#[tauri::command]
pub async fn compatible_clips(core: Core<'_>, id: String) -> R<Vec<ClipSource>> {
    let _ = (core, id);
    todo!("WP-61")
}
#[tauri::command]
pub async fn list_taxonomy(core: Core<'_>) -> R<asset_catalog::dto::TaxonomyResponse> {
    let _ = core;
    todo!("WP-61")
}
#[tauri::command]
pub async fn list_kits(
    core: Core<'_>,
    pack: Option<String>,
) -> R<asset_catalog::dto::KitsResponse> {
    let _ = (core, pack);
    todo!("WP-61")
}
#[tauri::command]
pub async fn list_folders(
    core: Core<'_>,
    pack: String,
    folder: Option<String>,
) -> R<asset_catalog::dto::FolderListingDto> {
    let _ = (core, pack, folder);
    todo!("WP-61")
}
#[tauri::command]
pub async fn set_viewport(core: Core<'_>, visible: Vec<String>, nearby: Vec<String>) -> R<()> {
    let _ = (core, visible, nearby);
    todo!("WP-61")
}
#[tauri::command]
pub async fn copy_paths(core: Core<'_>, ids: Vec<String>, format: Option<String>) -> R<String> {
    let _ = (core, ids, format);
    todo!("WP-61")
}
/// OS drag of the resolved files (Iconarium `native/drag.rs` with the `drag` crate).
#[tauri::command]
pub async fn start_drag(
    window: tauri::Window,
    core: Core<'_>,
    ids: Vec<String>,
    format: Option<String>,
) -> R<()> {
    let _ = (window, core, ids, format);
    todo!("WP-61")
}
/// Reveal the representation in Explorer (opener plugin).
#[tauri::command]
pub async fn reveal(
    app: tauri::AppHandle,
    core: Core<'_>,
    id: String,
    format: Option<String>,
) -> R<()> {
    let _ = (app, core, id, format);
    todo!("WP-61")
}
#[tauri::command]
pub async fn list_projects(core: Core<'_>) -> R<Vec<ProjectDto>> {
    let _ = core;
    todo!("WP-61")
}
#[tauri::command]
pub async fn import_into_project(
    core: Core<'_>,
    project: String,
    items: Vec<ImportItemDto>,
) -> R<asset_catalog::project::sync::SyncResult> {
    let _ = (core, project, items);
    todo!("WP-61")
}
#[tauri::command]
pub async fn tag_assets(
    core: Core<'_>,
    req: asset_catalog::tagging::TagRequest,
) -> R<asset_catalog::tagging::TagResult> {
    let _ = (core, req);
    todo!("WP-61")
}
#[tauri::command]
pub async fn start_job(core: Core<'_>, job: String) -> R<JobStatus> {
    let _ = (core, job);
    todo!("WP-61")
}
#[tauri::command]
pub async fn cancel_job(core: Core<'_>, job: String) -> R<JobStatus> {
    let _ = (core, job);
    todo!("WP-61")
}

pub fn pack_protocol<R: tauri::Runtime>(
    ctx: UriSchemeContext<'_, R>,
    req: tauri::http::Request<Vec<u8>>,
    responder: UriSchemeResponder,
) {
    let _ = (ctx, req, responder);
    todo!("WP-61")
}

pub fn thumb_protocol<R: tauri::Runtime>(
    ctx: UriSchemeContext<'_, R>,
    req: tauri::http::Request<Vec<u8>>,
    responder: UriSchemeResponder,
) {
    let _ = (ctx, req, responder);
    todo!("WP-61")
}
