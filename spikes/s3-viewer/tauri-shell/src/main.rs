// WP-S3 tauri-shell (UNRUN). Registers the `pack` scheme with pack-proto inside spawn_blocking and
// shows the same viewer/ with the same CSP. `?selftest=1` runs every check except the drag and
// calls `write_results`, which writes s3-windows.json to the working directory.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
use pack_proto::PackRoots;
use serde::Deserialize;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Deserialize)]
struct LocalConfig {
    /// Optional override of the page origin used for Access-Control-Allow-Origin.
    origin: Option<String>,
    /// pack id -> absolute directory (machine-local, git-ignored packs.local.toml)
    packs: HashMap<String, String>,
}

#[tauri::command]
fn write_results(json: String) -> Result<(), String> {
    std::fs::write("s3-windows.json", json).map_err(|e| e.to_string())
}

fn main() {
    let text = std::fs::read_to_string("packs.local.toml")
        .expect("packs.local.toml not found in the working directory (copy packs.local.toml.example)");
    let cfg: LocalConfig = toml::from_str(&text).expect("packs.local.toml is not valid");
    // Tauri 2 page origin: Windows http://tauri.localhost, Linux/macOS tauri://localhost
    let default_origin = if cfg!(windows) { "http://tauri.localhost" } else { "tauri://localhost" };
    let origin = cfg.origin.unwrap_or_else(|| default_origin.to_string());
    let roots = Arc::new(
        PackRoots::new(cfg.packs.into_iter().map(|(k, v)| (k, PathBuf::from(v))), &origin).expect("pack root does not exist"),
    );

    tauri::Builder::default()
        .register_asynchronous_uri_scheme_protocol("pack", move |_ctx, request, responder| {
            let roots = roots.clone();
            tauri::async_runtime::spawn_blocking(move || {
                responder.respond(roots.serve(request));
            });
        })
        .invoke_handler(tauri::generate_handler![write_results])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
