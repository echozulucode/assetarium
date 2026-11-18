//! `analyze`: run the analyzers over every file of the current releases and fill
//! `cache.sqlite3` `analysis` (§19.2.2). Owner: WP-43.
//!
//! Resumable and budgeted like `pack update --from` (§18.6): already-analyzed blobs (same analyzer
//! version) are skipped, so a re-run continues. Files are read only through
//! `asset_core::paths::resolve` with the size checked against the manifest first; a file whose
//! BLAKE3 differs from the manifest is not analyzed (`changed_on_disk`). Each file is analyzed once
//! per blob, whatever the number of copies. After any new row, `index::sync` runs so facts reach
//! the index (the pack signature includes the analysis count, §19.2.6).

use std::collections::BTreeMap;
use std::time::Duration;

use asset_analyze::Limits;
use serde::{Deserialize, Serialize};

use crate::config::Config;
use crate::reader::CatalogReader;
use crate::CatalogError;

#[derive(Clone, Debug)]
pub struct AnalyzeRequest {
    /// Empty = every pack with an available root.
    pub packs: Vec<String>,
    /// Stop starting new files after this long (`--budget-secs`); the report says `complete:false`.
    pub budget: Option<Duration>,
    /// Worker threads (default: available parallelism, at most 8).
    pub threads: usize,
    /// Re-analyze even when a current row exists.
    pub force: bool,
    pub limits: Limits,
}

/// Progress callback payload (CLI stderr line, app `job-progress` event).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub job: String,
    pub stage: String,
    pub pack: Option<String>,
    pub done: u64,
    pub total: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct AnalyzePack {
    pub pack: String,
    /// Files with an analyzer (by extension) in the current release.
    pub files: u64,
    /// Distinct blobs among them.
    pub blobs: u64,
    pub analyzed: u64,
    pub cached: u64,
    pub failed: u64,
    pub changed_on_disk: u64,
    pub missing: u64,
    /// analyzer -> blobs with a current row after this run
    pub by_analyzer: BTreeMap<String, u64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct AnalyzeReport {
    pub complete: bool,
    pub packs: Vec<AnalyzePack>,
    /// Packs skipped because their root is not available on this machine.
    pub unavailable: Vec<String>,
    pub elapsed_ms: u64,
    pub warnings: Vec<String>,
}

pub fn analyze(
    cfg: &Config,
    req: &AnalyzeRequest,
    progress: &(dyn Fn(&Progress) + Sync),
) -> Result<AnalyzeReport, CatalogError> {
    let _ = (cfg, req, progress);
    todo!("WP-43")
}

/// Blobs per pack still without a current analysis row (app status bar, `doctor`).
pub fn pending(cfg: &Config) -> Result<BTreeMap<String, u64>, CatalogError> {
    let _ = cfg;
    todo!("WP-43")
}

/// One representation's analysis for `get_asset include_analysis` and the app detail panel.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct RepAnalysis {
    pub format: String,
    pub path: String,
    pub analyzer: String,
    /// `ok` | `partial` | `failed` | `missing` (not analyzed yet).
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The envelope's `index` and `facts` objects (untrusted strings inside are data).
    pub facts: serde_json::Value,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct AssetAnalysis {
    pub reps: Vec<RepAnalysis>,
    /// Serialized size capped at 20 KB (§10): long lists are cut and this is set.
    pub truncated: bool,
}

/// Read from the cache only; never analyzes.
pub fn asset_analysis(reader: &CatalogReader, id: &str) -> Result<AssetAnalysis, CatalogError> {
    let _ = (reader, id);
    todo!("WP-43")
}
