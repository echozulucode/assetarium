//! Assetarium desktop app core (contract v5 §19.5). Owner: WP-61. Only the lead edits this file.
//!
//! Everything the app does except windowing lives here, as plain Rust that builds and tests on
//! Linux without WebKit: the command functions (`commands`), the `pack` and `thumb` protocol
//! handlers over `http` types (`protocol`), the thumbnail worker pool (`thumbs`), background jobs
//! (`jobs`) and the dev bridge (`bridge`) that serves the same commands to a browser. `src-tauri`
//! is a thin shell that registers these with Tauri.

pub mod bridge;
pub mod commands;
pub mod dto;
pub mod jobs;
pub mod protocol;
pub mod settings;
pub mod thumbs;

use std::sync::Arc;

use serde::Serialize;

pub use dto::AppError;

/// Events the core emits; the shell forwards them (Tauri `emit`, bridge long-poll).
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum AppEvent {
    /// The index generation changed (sync, analysis, classification, tag edit).
    #[serde(rename_all = "camelCase")]
    CatalogChanged { generation: i64 },
    /// A background job advanced or ended.
    JobProgress(dto::JobStatus),
}

pub trait EventSink: Send + Sync {
    fn emit(&self, event: &AppEvent);
}

/// Machine-local inputs for [`AppCore::start`]: the same flags and env overrides as the CLI
/// (`ASSETARIUM_CATALOG`, `ASSETARIUM_INDEX`, `ASSETARIUM_ROOTS`), so `just dev` opens Eric's real
/// catalog from `%LOCALAPPDATA%\com.echozed.assetarium\config.toml`.
#[derive(Clone, Debug, Default)]
pub struct StartOptions {
    pub flags: asset_catalog::config::Flags,
    /// Settings file (default `<data>/app-settings.json`).
    pub settings_file: Option<std::path::PathBuf>,
    /// Start background jobs per settings (off in tests).
    pub background_jobs: bool,
}

/// Shared app state. Cheap to clone through `Arc`.
pub struct AppCore {
    /// Everything behind the commands (WP-61; defined in `commands.rs`).
    pub(crate) inner: commands::Inner,
}

impl AppCore {
    /// Never fails on a missing or broken catalog: the app then starts in setup mode
    /// (`AppState::setup_needed`), as Iconarium starts without a library.
    pub fn start(opts: StartOptions, sink: Arc<dyn EventSink>) -> Result<Arc<AppCore>, AppError> {
        commands::start_with(opts, sink, commands::Hooks::default())
    }

    /// Stop workers and jobs; wait at most 2 s.
    pub fn shutdown(&self) {
        commands::shutdown(self)
    }
}
