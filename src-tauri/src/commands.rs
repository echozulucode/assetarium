//! `#[tauri::command]` wrappers: one per `assetarium_app::commands` function, same name and
//! camelCase argument keys, run with `spawn_blocking`; plus the window-bound commands
//! (`pick_catalog`, `pick_folder` (WP-68), `pick_file` (WP-69), `start_drag`, `reveal`) and the
//! two protocol handlers. Owner: WP-61; catalog-management wrappers WP-68; pack update, listing
//! and CLI wrappers WP-69.
//! Signatures below are the frozen IPC surface (§19.5.4); bodies are WP-61's.
//!
//! Also here, to keep the shell's module list as frozen: the log setup (Iconarium
//! `app/logging.rs`) and the native drag (Iconarium `native/drag.rs`).

use std::path::PathBuf;
use std::sync::Arc;

use assetarium_app::commands as cmd;
use assetarium_app::dto::*;
use assetarium_app::AppCore;
use tauri::ipc::Response;
use tauri::{Manager, State, UriSchemeContext, UriSchemeResponder};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;

type Core<'a> = State<'a, Arc<AppCore>>;
type R<T> = Result<T, AppError>;

/// Run blocking work off the IPC thread (Iconarium `commands::blocking`).
async fn blocking<T: Send + 'static>(
    core: &Core<'_>,
    f: impl FnOnce(&AppCore) -> R<T> + Send + 'static,
) -> R<T> {
    let core = core.inner().clone();
    tauri::async_runtime::spawn_blocking(move || f(&core))
        .await
        .map_err(|e| AppError::new("error", e.to_string()))?
}

#[tauri::command]
pub async fn get_app_state(core: Core<'_>) -> R<AppState> {
    blocking(&core, cmd::get_app_state).await
}
#[tauri::command]
pub async fn set_catalog(core: Core<'_>, dir: String) -> R<AppState> {
    blocking(&core, move |c| cmd::set_catalog(c, &dir)).await
}
/// Native folder picker, then `set_catalog`; `None` when cancelled.
#[tauri::command]
pub async fn pick_catalog(app: tauri::AppHandle, core: Core<'_>) -> R<Option<AppState>> {
    blocking(&core, move |c| {
        let start = cmd::get_app_state(c)
            .ok()
            .and_then(|s| s.catalog.map(|cat| cat.path));
        let mut dialog = app
            .dialog()
            .file()
            .set_title("Choose the Assetarium catalog folder");
        if let Some(dir) = start {
            dialog = dialog.set_directory(dir);
        }
        let Some(picked) = dialog.blocking_pick_folder() else {
            return Ok(None);
        };
        let path = picked
            .into_path()
            .map_err(|e| AppError::new("invalid", e.to_string()))?;
        cmd::set_catalog(c, &path.to_string_lossy()).map(Some)
    })
    .await
}
/// Native folder picker (WP-68): the chosen folder's path, or `None` when cancelled. Nothing is
/// opened or written; the commands that take the path canonicalise and check it themselves.
#[tauri::command]
pub async fn pick_folder(
    app: tauri::AppHandle,
    core: Core<'_>,
    title: Option<String>,
) -> R<Option<String>> {
    blocking(&core, move |_c| {
        let title: String = title
            .as_deref()
            .unwrap_or("Choose a folder")
            .chars()
            .take(120)
            .collect();
        let Some(picked) = app.dialog().file().set_title(title).blocking_pick_folder() else {
            return Ok(None);
        };
        let path = picked
            .into_path()
            .map_err(|e| AppError::new("invalid", e.to_string()))?;
        Ok(Some(path.to_string_lossy().into_owned()))
    })
    .await
}
/// Native file picker for a hash listing (WP-69): the chosen file's path, or `None` when
/// cancelled. Nothing is opened here; `preflight_listing` / `add_pack_listing` canonicalise and
/// check the path themselves.
#[tauri::command]
pub async fn pick_file(
    app: tauri::AppHandle,
    core: Core<'_>,
    title: Option<String>,
) -> R<Option<String>> {
    blocking(&core, move |_c| {
        let title: String = title
            .as_deref()
            .unwrap_or("Choose a file")
            .chars()
            .take(120)
            .collect();
        let Some(picked) = app
            .dialog()
            .file()
            .set_title(title)
            .add_filter("Listings", &["ndjson", "jsonl", "json", "txt"])
            .add_filter("All files", &["*"])
            .blocking_pick_file()
        else {
            return Ok(None);
        };
        let path = picked
            .into_path()
            .map_err(|e| AppError::new("invalid", e.to_string()))?;
        Ok(Some(path.to_string_lossy().into_owned()))
    })
    .await
}
#[tauri::command]
pub async fn update_settings(core: Core<'_>, patch: serde_json::Value) -> R<Settings> {
    blocking(&core, move |c| cmd::update_settings(c, &patch)).await
}
/// Binary response (`ASR1` rows).
#[tauri::command]
pub async fn search(core: Core<'_>, q: SearchQuery) -> R<Response> {
    blocking(&core, move |c| cmd::search(c, &q))
        .await
        .map(Response::new)
}
#[tauri::command]
pub async fn facet_counts(core: Core<'_>, q: SearchQuery) -> R<FacetCountsDto> {
    blocking(&core, move |c| cmd::facet_counts(c, &q)).await
}
#[tauri::command]
pub async fn get_cards(
    core: Core<'_>,
    generation: i64,
    rows: Vec<u32>,
    query: Option<String>,
) -> R<CardsResponse> {
    blocking(&core, move |c| {
        cmd::get_cards(c, generation, &rows, query.as_deref())
    })
    .await
}
#[tauri::command]
pub async fn get_asset_view(core: Core<'_>, id: String) -> R<AssetView> {
    blocking(&core, move |c| cmd::get_asset_view(c, &id)).await
}
#[tauri::command]
pub async fn list_related(
    core: Core<'_>,
    id: String,
    mode: String,
    limit: Option<u32>,
) -> R<RelatedResponse> {
    blocking(&core, move |c| {
        cmd::list_related(c, &id, &mode, limit.unwrap_or(50))
    })
    .await
}
#[tauri::command]
pub async fn compatible_clips(core: Core<'_>, id: String) -> R<Vec<ClipSource>> {
    blocking(&core, move |c| cmd::compatible_clips(c, &id)).await
}
#[tauri::command]
pub async fn list_taxonomy(core: Core<'_>) -> R<asset_catalog::dto::TaxonomyResponse> {
    blocking(&core, cmd::list_taxonomy).await
}
#[tauri::command]
pub async fn list_kits(
    core: Core<'_>,
    pack: Option<String>,
) -> R<asset_catalog::dto::KitsResponse> {
    blocking(&core, move |c| cmd::list_kits(c, pack.as_deref())).await
}
#[tauri::command]
pub async fn list_folders(
    core: Core<'_>,
    pack: String,
    folder: Option<String>,
) -> R<asset_catalog::dto::FolderListingDto> {
    blocking(&core, move |c| {
        cmd::list_folders(c, &pack, folder.as_deref())
    })
    .await
}
#[tauri::command]
pub async fn set_viewport(core: Core<'_>, visible: Vec<String>, nearby: Vec<String>) -> R<()> {
    // A queue update under one lock: cheap enough for the IPC thread.
    cmd::set_viewport(core.inner(), &visible, &nearby)
}
#[tauri::command]
pub async fn copy_paths(core: Core<'_>, ids: Vec<String>, format: Option<String>) -> R<String> {
    blocking(&core, move |c| cmd::copy_paths(c, &ids, format.as_deref())).await
}
/// OS drag of the resolved files (Iconarium `native/drag.rs` with the `drag` crate).
#[tauri::command]
pub async fn start_drag(
    window: tauri::Window,
    core: Core<'_>,
    ids: Vec<String>,
    format: Option<String>,
) -> R<()> {
    let files = blocking(&core, move |c| cmd::drag_files(c, &ids, format.as_deref())).await?;
    tauri::async_runtime::spawn_blocking(move || start_file_drag(window, files))
        .await
        .map_err(|e| AppError::new("error", e.to_string()))?
}
/// Reveal the representation in Explorer (opener plugin).
#[tauri::command]
pub async fn reveal(
    app: tauri::AppHandle,
    core: Core<'_>,
    id: String,
    format: Option<String>,
) -> R<()> {
    blocking(&core, move |c| {
        let files = cmd::drag_files(c, std::slice::from_ref(&id), format.as_deref())?;
        let first = files
            .into_iter()
            .next()
            .ok_or_else(|| AppError::new("not_found", "no file to show"))?;
        app.opener()
            .reveal_item_in_dir(first)
            .map_err(|e| AppError::new("error", e.to_string()))
    })
    .await
}
#[tauri::command]
pub async fn list_projects(core: Core<'_>) -> R<Vec<ProjectDto>> {
    blocking(&core, cmd::list_projects).await
}
#[tauri::command]
pub async fn import_into_project(
    core: Core<'_>,
    project: String,
    items: Vec<ImportItemDto>,
) -> R<asset_catalog::project::sync::SyncResult> {
    blocking(&core, move |c| {
        cmd::import_into_project(c, &project, &items)
    })
    .await
}
#[tauri::command]
pub async fn tag_assets(
    core: Core<'_>,
    req: asset_catalog::tagging::TagRequest,
) -> R<asset_catalog::tagging::TagResult> {
    blocking(&core, move |c| cmd::tag_assets(c, &req)).await
}
#[tauri::command]
pub async fn start_job(core: Core<'_>, job: String) -> R<JobStatus> {
    blocking(&core, move |c| cmd::start_job(c, &job)).await
}
#[tauri::command]
pub async fn cancel_job(core: Core<'_>, job: String) -> R<JobStatus> {
    blocking(&core, move |c| cmd::cancel_job(c, &job)).await
}

// ------------------------------------------------------------------------------- catalog (WP-68)

#[tauri::command]
pub async fn preflight_pack(core: Core<'_>, dir: String) -> R<PackPreflight> {
    blocking(&core, move |c| cmd::preflight_pack(c, &dir)).await
}
#[tauri::command]
pub async fn add_pack(core: Core<'_>, req: AddPackRequest) -> R<JobStatus> {
    blocking(&core, move |c| cmd::add_pack(c, &req)).await
}
#[tauri::command]
pub async fn list_packs(core: Core<'_>) -> R<Vec<PackInfo>> {
    blocking(&core, cmd::list_packs).await
}
#[tauri::command]
pub async fn locate_pack(
    core: Core<'_>,
    pack: String,
    dir: String,
) -> R<asset_catalog::dto::PackLocateResult> {
    blocking(&core, move |c| cmd::locate_pack(c, &pack, &dir)).await
}
#[tauri::command]
pub async fn detect_git(core: Core<'_>) -> R<GitInfo> {
    blocking(&core, |c| Ok(cmd::detect_git(c))).await
}
#[tauri::command]
pub async fn init_catalog(core: Core<'_>, dir: String, git: Option<bool>) -> R<InitCatalogResult> {
    blocking(&core, move |c| {
        cmd::init_catalog(c, &dir, git.unwrap_or(false))
    })
    .await
}

// ------------------------------------------------------------------------------- pack update (WP-69)

#[tauri::command]
pub async fn preflight_update(core: Core<'_>, pack: String, dir: String) -> R<UpdatePreflight> {
    blocking(&core, move |c| cmd::preflight_update(c, &pack, &dir)).await
}
#[tauri::command]
pub async fn stage_update(core: Core<'_>, req: StageUpdateRequest) -> R<JobStatus> {
    blocking(&core, move |c| cmd::stage_update(c, &req)).await
}
#[tauri::command]
pub async fn get_staged_update(core: Core<'_>, pack: String) -> R<Option<StagedUpdate>> {
    blocking(&core, move |c| cmd::get_staged_update(c, &pack)).await
}
#[tauri::command]
pub async fn apply_update(core: Core<'_>, req: ApplyUpdateRequest) -> R<JobStatus> {
    blocking(&core, move |c| cmd::apply_update(c, &req)).await
}
#[tauri::command]
pub async fn discard_update(core: Core<'_>, pack: String, version: String) -> R<bool> {
    blocking(&core, move |c| cmd::discard_update(c, &pack, &version)).await
}
#[tauri::command]
pub async fn preflight_listing(
    core: Core<'_>,
    req: ListingPreflightRequest,
) -> R<ListingPreflight> {
    blocking(&core, move |c| cmd::preflight_listing(c, &req)).await
}
#[tauri::command]
pub async fn add_pack_listing(core: Core<'_>, req: AddListingRequest) -> R<JobStatus> {
    blocking(&core, move |c| cmd::add_pack_listing(c, &req)).await
}
#[tauri::command]
pub async fn cli_info(core: Core<'_>) -> R<CliInfo> {
    blocking(&core, cmd::cli_info).await
}

// ------------------------------------------------------------------------------- licence, hidden formats (WP-71/72)

#[tauri::command]
pub async fn get_pack_license(core: Core<'_>, pack: String) -> R<PackLicenseReport> {
    blocking(&core, move |c| cmd::get_pack_license(c, &pack)).await
}
#[tauri::command]
pub async fn set_pack_license(core: Core<'_>, req: SetLicenseRequest) -> R<SetLicenseResult> {
    blocking(&core, move |c| cmd::set_pack_license(c, &req)).await
}
#[tauri::command]
pub async fn set_hidden_formats(core: Core<'_>, formats: Vec<String>) -> R<Vec<String>> {
    blocking(&core, move |c| cmd::set_hidden_formats(c, &formats)).await
}

// Pack management and licence detection (contract v5 §19.27, WP-78).
#[tauri::command]
pub async fn remove_pack(
    core: Core<'_>,
    req: asset_catalog::packs::RemovePackRequest,
) -> R<asset_catalog::packs::RemovePackReport> {
    blocking(&core, move |c| cmd::remove_pack(c, &req)).await
}
#[tauri::command]
pub async fn restore_pack(
    core: Core<'_>,
    req: asset_catalog::packs::RestorePackRequest,
) -> R<asset_catalog::packs::RestorePackResult> {
    blocking(&core, move |c| cmd::restore_pack(c, &req)).await
}
#[tauri::command]
pub async fn edit_pack(
    core: Core<'_>,
    req: asset_catalog::packs::EditPackRequest,
) -> R<asset_catalog::packs::EditPackResult> {
    blocking(&core, move |c| cmd::edit_pack(c, &req)).await
}
#[tauri::command]
pub async fn list_removed_packs(core: Core<'_>) -> R<Vec<asset_catalog::packs::RemovedPack>> {
    blocking(&core, cmd::list_removed_packs).await
}
#[tauri::command]
pub async fn detect_licenses(
    core: Core<'_>,
    apply: Option<bool>,
    missing_only: Option<bool>,
) -> R<Vec<asset_catalog::license::DetectOutcome>> {
    blocking(&core, move |c| {
        cmd::detect_licenses(c, apply.unwrap_or(false), missing_only.unwrap_or(false))
    })
    .await
}
#[tauri::command]
pub async fn refresh_pack(core: Core<'_>, pack: String) -> R<JobStatus> {
    blocking(&core, move |c| cmd::refresh_pack(c, &pack)).await
}
#[tauri::command]
pub async fn folder_path(core: Core<'_>, pack: String, folder: Option<String>) -> R<String> {
    blocking(&core, move |c| {
        cmd::folder_path(c, &pack, folder.as_deref().unwrap_or(""))
    })
    .await
}
/// Window-only: toggle the main window's full screen (F11 in the full-screen preview, §19.27.5).
/// A command rather than a window permission, so the capability stays `core:default`.
#[tauri::command]
pub async fn toggle_fullscreen(window: tauri::WebviewWindow) -> R<bool> {
    let on = !window
        .is_fullscreen()
        .map_err(|e| AppError::new("error", e.to_string()))?;
    window
        .set_fullscreen(on)
        .map_err(|e| AppError::new("error", e.to_string()))?;
    Ok(on)
}
/// Window-only: open a pack folder in the file manager (§19.27.5 pack and folder menus).
#[tauri::command]
pub async fn reveal_folder(
    app: tauri::AppHandle,
    core: Core<'_>,
    pack: String,
    folder: Option<String>,
) -> R<()> {
    blocking(&core, move |c| {
        let dir = cmd::pack_folder(c, &pack, folder.as_deref().unwrap_or(""))?;
        app.opener()
            .open_path(dir.to_string_lossy().into_owned(), None::<&str>)
            .map_err(|e| AppError::new("error", e.to_string()))
    })
    .await
}

// ------------------------------------------------------------------------------- protocols

fn core_of<R: tauri::Runtime>(ctx: &UriSchemeContext<'_, R>) -> Option<Arc<AppCore>> {
    ctx.app_handle()
        .try_state::<Arc<AppCore>>()
        .map(|s| s.inner().clone())
}

fn not_ready() -> tauri::http::Response<Vec<u8>> {
    tauri::http::Response::builder()
        .status(503)
        .header("Content-Type", "text/plain; charset=utf-8")
        .header("Retry-After", "1")
        .body(b"starting".to_vec())
        .expect("static response")
}

/// The page origin for `Access-Control-Allow-Origin`: the request's own `Origin` (only our
/// webview can reach a custom scheme), else Tauri's page origin on this platform (S3).
fn page_origin(req: &tauri::http::Request<Vec<u8>>) -> String {
    req.headers()
        .get(tauri::http::header::ORIGIN)
        .and_then(|v| v.to_str().ok())
        .filter(|o| !o.is_empty() && *o != "null")
        .map(str::to_owned)
        .unwrap_or_else(|| {
            if cfg!(windows) {
                "http://tauri.localhost".to_owned()
            } else {
                "tauri://localhost".to_owned()
            }
        })
}

pub fn pack_protocol<R: tauri::Runtime>(
    ctx: UriSchemeContext<'_, R>,
    req: tauri::http::Request<Vec<u8>>,
    responder: UriSchemeResponder,
) {
    let Some(core) = core_of(&ctx) else {
        responder.respond(not_ready());
        return;
    };
    tauri::async_runtime::spawn_blocking(move || {
        let origin = page_origin(&req);
        responder.respond(assetarium_app::protocol::serve_pack(&core, &origin, req));
    });
}

pub fn thumb_protocol<R: tauri::Runtime>(
    ctx: UriSchemeContext<'_, R>,
    req: tauri::http::Request<Vec<u8>>,
    responder: UriSchemeResponder,
) {
    let Some(core) = core_of(&ctx) else {
        responder.respond(not_ready());
        return;
    };
    // The cached path reads one small file; a miss returns at once and answers from the pool.
    tauri::async_runtime::spawn_blocking(move || {
        assetarium_app::protocol::serve_thumb(
            &core,
            req,
            Box::new(move |resp| responder.respond(resp)),
        );
    });
}

// ------------------------------------------------------------------------------- native drag

/// Native drag-out (Iconarium `native/drag.rs`): OLE DoDragDrop with a CF_HDROP file list on
/// Windows, always DROPEFFECT_COPY so sources are never moved (I5). Runs on the main thread.
fn start_file_drag(window: tauri::Window, files: Vec<PathBuf>) -> R<()> {
    if files.is_empty() {
        return Ok(());
    }
    let (tx, rx) = std::sync::mpsc::channel();
    let w = window.clone();
    window
        .run_on_main_thread(move || {
            #[cfg(target_os = "linux")]
            let raw_window = w.gtk_window();
            #[cfg(not(target_os = "linux"))]
            let raw_window = tauri::Result::Ok(w.clone());

            let result = match raw_window {
                Ok(win) => drag::start_drag(
                    &win,
                    drag::DragItem::Files(files),
                    // No preview bitmap: the cached thumbnail may be WebP, which the
                    // decoder may not take; the OS shows its default file cursor instead.
                    drag::Image::Raw(Vec::new()),
                    |result, _pos| tracing::debug!("drag finished: {result:?}"),
                    drag::Options {
                        skip_animatation_on_cancel_or_failure: false,
                        mode: drag::DragMode::Copy,
                    },
                )
                .map_err(|e| format!("drag failed: {e}")),
                Err(e) => Err(format!("drag failed: {e}")),
            };
            let _ = tx.send(result);
        })
        .map_err(|e| AppError::new("error", e.to_string()))?;
    rx.recv()
        .map_err(|e| AppError::new("error", e.to_string()))?
        .map_err(|e| AppError::new("error", e))
}

// ------------------------------------------------------------------------------- logging

/// Daily rolling log file in `Config::log_dir` (as the CLI) plus stderr; `ASSETARIUM_LOG` or
/// `RUST_LOG` override the filter (Iconarium `app/logging.rs`).
pub fn init_logging() -> Option<tracing_appender::non_blocking::WorkerGuard> {
    use tracing_subscriber::{fmt, prelude::*, EnvFilter};
    let cfg = asset_catalog::config::Config::resolve(&Default::default()).ok();
    let filter = cfg
        .as_ref()
        .and_then(|c| c.log_filter.clone())
        .and_then(|f| EnvFilter::try_new(f).ok())
        .or_else(|| EnvFilter::try_from_default_env().ok())
        .unwrap_or_else(|| EnvFilter::new("info,assetarium_lib=debug,assetarium_app=debug"));
    let file = cfg.and_then(|c| {
        tracing_appender::rolling::Builder::new()
            .rotation(tracing_appender::rolling::Rotation::DAILY)
            .filename_prefix("assetarium-app")
            .filename_suffix("log")
            .max_log_files(7)
            .build(&c.log_dir)
            .ok()
    });
    match file {
        Some(appender) => {
            let (nb, guard) = tracing_appender::non_blocking(appender);
            let _ = tracing_subscriber::registry()
                .with(filter)
                .with(fmt::layer().with_writer(std::io::stderr))
                .with(fmt::layer().with_ansi(false).with_writer(nb))
                .try_init();
            Some(guard)
        }
        None => {
            let _ = tracing_subscriber::registry()
                .with(filter)
                .with(fmt::layer().with_writer(std::io::stderr))
                .try_init();
            None
        }
    }
}
