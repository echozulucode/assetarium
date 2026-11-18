//! Thumbnails and contact sheets for the CLI, the MCP server and the app (§19.3). Owner: WP-43.
//! Only the lead adds or removes submodules here.

pub mod cache;
pub mod source;

use serde::{Deserialize, Serialize};

use crate::config::Config;
use crate::reader::CatalogReader;
use crate::CatalogError;

/// A thumbnail ready to serve.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Thumb {
    pub bytes: Vec<u8>,
    pub mime: &'static str,
    /// Render key (§19.3.2), for `ETag` and `?v=`.
    pub key: String,
    /// Served from a placeholder (unsupported source or failed render).
    pub placeholder: bool,
    pub problem: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum PreviewBackground {
    #[default]
    Checker,
    White,
    Dark,
    Transparent,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreviewOptions {
    /// 64..=256 (128 default); 512 allowed for a single cell.
    pub cell: u32,
    pub background: PreviewBackground,
    pub numbers: bool,
}

impl Default for PreviewOptions {
    fn default() -> Self {
        PreviewOptions {
            cell: 128,
            background: PreviewBackground::Checker,
            numbers: true,
        }
    }
}

/// One legend line (`preview_assets` structured output, `preview --json`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct LegendCell {
    pub cell: u32,
    pub id: String,
    pub handle: String,
    pub name: String,
    pub kind: String,
    pub pack: String,
    pub formats: Vec<String>,
    /// Representation the cell shows (`gltf`, `png`, ...); absent for placeholders.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shown: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct PreviewLegend {
    pub width: u32,
    pub height: u32,
    pub cell: u32,
    pub columns: u32,
    pub cells: Vec<LegendCell>,
    /// Requested IDs or handles that did not resolve (not drawn).
    pub missing: Vec<String>,
    pub warnings: Vec<String>,
}

pub struct PreviewSheet {
    pub png: Vec<u8>,
    pub legend: PreviewLegend,
}

#[derive(Clone, Debug, Default)]
pub struct ThumbsRequest {
    pub packs: Vec<String>,
    /// Sizes to warm (default [128, 256]).
    pub sizes: Vec<u32>,
    pub budget: Option<std::time::Duration>,
    pub threads: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct ThumbsReport {
    pub complete: bool,
    pub assets: u64,
    pub rendered: u64,
    pub cached: u64,
    pub placeholders: u64,
    pub failed: u64,
    pub bytes_written: u64,
    /// p50 / p95 render milliseconds of this run (rendered ones only).
    pub p50_ms: f64,
    pub p95_ms: f64,
    pub elapsed_ms: u64,
}

/// Shared by every surface; cheap to clone. Rendering runs on the caller's thread inside a
/// 16 MiB-stack scope (Iconarium `with_render_stack`) and under `catch_unwind`.
#[derive(Clone)]
pub struct PreviewService {
    _private: (),
}

impl PreviewService {
    pub fn new(cfg: &Config) -> Result<PreviewService, CatalogError> {
        let _ = cfg;
        todo!("WP-43")
    }

    /// Cached thumbnail only (never reads asset files). The app's fast path.
    pub fn cached(
        &self,
        reader: &CatalogReader,
        asset: &str,
        size: u32,
    ) -> Result<Option<Thumb>, CatalogError> {
        let _ = (reader, asset, size);
        todo!("WP-43")
    }

    /// Cached, or rendered now and cached. A failed render is remembered in `thumb_failures` and
    /// served as an `ERR` placeholder until the renderer version changes.
    pub fn thumb(
        &self,
        reader: &CatalogReader,
        asset: &str,
        size: u32,
    ) -> Result<Thumb, CatalogError> {
        let _ = (reader, asset, size);
        todo!("WP-43")
    }

    /// 1..=48 IDs or handles. 48 cached cells < 2 s (plan §8 Phase 4 exit; target 0.5 s).
    pub fn sheet(
        &self,
        reader: &CatalogReader,
        ids: &[String],
        opts: &PreviewOptions,
    ) -> Result<PreviewSheet, CatalogError> {
        let _ = (reader, ids, opts);
        todo!("WP-43")
    }

    /// `thumbs`: warm the cache for whole packs (budgeted, resumable by construction).
    pub fn warm(
        &self,
        reader: &CatalogReader,
        req: &ThumbsRequest,
        progress: &(dyn Fn(&crate::analysis::Progress) + Sync),
    ) -> Result<ThumbsReport, CatalogError> {
        let _ = (reader, req, progress);
        todo!("WP-43")
    }
}
