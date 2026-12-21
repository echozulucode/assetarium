//! Tauri shell (contract v5 §19.5.2). Owner: WP-61. Business logic lives in `assetarium-app`;
//! this crate only registers commands, protocols and plugins, forwards events and does what needs
//! a window (folder picker, drag-out, reveal). Compiles only where WebKitGTK/WebView2 exist: not
//! in the Linux container (`just ci-core` excludes it); Eric builds it on Windows.

mod commands;

use std::sync::Arc;

use assetarium_app::{AppCore, AppEvent, EventSink, StartOptions};
use tauri::{Emitter, Manager, RunEvent};

struct TauriSink(tauri::AppHandle);

/// Keeps the non-blocking log writer alive for the app's lifetime.
struct LogGuard(#[allow(dead_code)] Option<tracing_appender::non_blocking::WorkerGuard>);

impl EventSink for TauriSink {
    fn emit(&self, event: &AppEvent) {
        let name = match event {
            AppEvent::CatalogChanged { .. } => "catalog-changed",
            AppEvent::JobProgress(_) => "job-progress",
        };
        let _ = self.0.emit(name, event);
    }
}

pub fn run() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .register_asynchronous_uri_scheme_protocol("pack", commands::pack_protocol)
        .register_asynchronous_uri_scheme_protocol("thumb", commands::thumb_protocol)
        .setup(|app| {
            // Logs beside the CLI's (`Config::log_dir`); the writer lives as long as the app.
            app.manage(LogGuard(commands::init_logging()));
            tracing::info!("starting Assetarium {}", env!("CARGO_PKG_VERSION"));
            let sink = Arc::new(TauriSink(app.handle().clone()));
            let core = AppCore::start(
                StartOptions {
                    background_jobs: true,
                    ..StartOptions::default()
                },
                sink,
            )
            .map_err(|e| e.to_string())?;
            app.manage(core);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_app_state,
            commands::set_catalog,
            commands::pick_catalog,
            commands::update_settings,
            commands::search,
            commands::facet_counts,
            commands::get_cards,
            commands::get_asset_view,
            commands::list_related,
            commands::compatible_clips,
            commands::list_taxonomy,
            commands::list_kits,
            commands::list_folders,
            commands::set_viewport,
            commands::copy_paths,
            commands::start_drag,
            commands::reveal,
            commands::list_projects,
            commands::import_into_project,
            commands::tag_assets,
            commands::start_job,
            commands::cancel_job,
            // Catalog management (WP-68).
            commands::pick_folder,
            commands::preflight_pack,
            commands::add_pack,
            commands::list_packs,
            commands::locate_pack,
            commands::detect_git,
            commands::init_catalog,
            // Pack update, listings, CLI (WP-69).
            commands::pick_file,
            commands::preflight_update,
            commands::stage_update,
            commands::get_staged_update,
            commands::apply_update,
            commands::discard_update,
            commands::preflight_listing,
            commands::add_pack_listing,
            commands::cli_info,
            // Licence and hidden formats (contract v5 §19.24.3, §19.25.6).
            commands::get_pack_license,
            commands::set_pack_license,
            commands::set_hidden_formats,
            commands::remove_pack,
            commands::restore_pack,
            commands::edit_pack,
            commands::list_removed_packs,
            commands::detect_licenses,
            commands::refresh_pack,
            commands::folder_path,
            commands::reveal_folder,
            commands::toggle_fullscreen,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Assetarium");

    app.run(|handle, event| {
        if let RunEvent::Exit = event {
            if let Some(core) = handle.try_state::<Arc<AppCore>>() {
                core.shutdown();
            }
        }
    });
}
