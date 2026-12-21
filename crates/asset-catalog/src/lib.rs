//! Assetarium read side for the CLI, the MCP server and (Phase 6) the app.
//! Contracts: `docs/implementation-plan.md`. Only the lead edits this file.

// WP-16
pub mod config;
pub mod dto;
pub mod ingest;
pub mod reader;
pub mod resolve;
// WP-22
pub mod project;
// WP-32
pub mod update;
// WP-43 (contract v5 §19.2, §19.3)
pub mod analysis;
pub mod preview;
// WP-53, WP-54 (contract v5 §19.4)
pub mod classify;
pub mod migrate;
pub mod tagging;
// WP-71 (contract v5 §19.24.2, §19.24.3)
pub mod license;
pub mod packs;
pub mod rig;

use asset_core::CoreError;

/// Iconarium `CatalogError` plus `Conflict` (implementation-plan §3).
#[derive(Debug, thiserror::Error)]
pub enum CatalogError {
    #[error(transparent)]
    Core(#[from] CoreError),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("invalid: {0}")]
    Invalid(String),
    #[error("denied: {0}")]
    Denied(String),
    #[error("results changed since this cursor was issued; run the search again")]
    StaleCursor,
    #[error("unavailable: {0}")]
    Unavailable(String),
    #[error("conflict: {0}")]
    Conflict(String),
}
