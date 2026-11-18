//! Tier-0 facts that reach `index.sqlite3` (contract v5 §19.2.6). Owner: WP-44 (bodies);
//! types frozen by WP-40 (lead).
//!
//! Analyzers (`asset-analyze`) write one `cache.sqlite3` `analysis` row per (blob, analyzer). Its
//! JSON is an [`AnalysisEnvelope`]: format-specific facts under `facts` (opaque to the core) and
//! the small [`IndexFacts`] summary under `index`, which is the only part the index build reads.
//! The cache is expendable (I6): a missing or unreadable row is a miss, never an error.

use serde::{Deserialize, Serialize};

/// Analyzer names (the `analysis.analyzer` column). `refs` stays the Phase 1 reference analyzer.
pub const ANALYZERS: &[&str] = &[
    "gltf", "obj", "mtl", "fbx", "image", "atlas", "audio", "font",
];

/// Outcome of one analysis.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnalysisStatus {
    /// Parsed within limits.
    Ok,
    /// Parsed partly: a limit was reached (counts are lower bounds).
    Partial,
    /// Refused before or during parsing (limit, malformed, unsupported). `reason` says why.
    Failed,
}

/// The JSON stored in `cache.sqlite3` `analysis.json` for every analyzer except `refs`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AnalysisEnvelope {
    /// `$analysis: 1`
    #[serde(rename = "$analysis")]
    pub format: u32,
    pub analyzer: String,
    /// The analyzer's own version (also the `analysis.version` column).
    pub version: u32,
    pub status: AnalysisStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// What the index needs (always present; defaults when nothing is known).
    #[serde(default)]
    pub index: IndexFacts,
    /// Format-specific facts (`asset_analyze::*Facts`), opaque to the core.
    #[serde(default)]
    pub facts: serde_json::Value,
}

/// Summary the index build reads. Every field is optional; the build merges the facts of an
/// asset's representations in preference order (§19.2.6) and ignores companions.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct IndexFacts {
    /// Rig signature `rig:` + 16 hex (§19.2.5), when the file has a skin / skeleton.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rig: Option<String>,
    /// Animation clips with at least one channel / curve.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clips: Option<u32>,
    /// Triangles after triangulation (lower bound when `Partial`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub triangles: Option<u64>,
    /// Pixel size of an image, or of the first page of an atlas / font texture.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    /// Detected grid tile size when square (`tile_size` facet), from an atlas or grid detection
    /// with confidence >= 0.9.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tile_size: Option<u32>,
    /// Number of cells / sub-textures of a sheet (>= 2 makes the Tier-0 kind `sheet` a candidate).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cells: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channels: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub family: Option<String>,
}

/// Facts of one asset merged from its representations, as the index stores them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AssetFacts {
    /// `assets.rig`
    pub rig: Option<String>,
    /// `true` sets Tier-0 kind `animation` under the §19.2.6 rule.
    pub animated: bool,
    /// Facet rows with source `fact`: `rigged`, `animated`, `tile_size`.
    pub facets: Vec<(String, String)>,
}

/// One representation's input to [`merge_asset_facts`].
#[derive(Clone, Debug, PartialEq)]
pub struct RepFacts<'a> {
    pub format: &'a str,
    pub media: &'a str,
    pub facts: Option<&'a IndexFacts>,
}

/// Merge representation facts in preference order (glb, gltf, fbx, fbx-unity, obj, then the
/// rest by format name). §19.2.6 rules; WP-44.
pub fn merge_asset_facts(media: &str, reps: &[RepFacts<'_>]) -> AssetFacts {
    let _ = (media, reps);
    todo!("WP-44")
}

/// Parse an `analysis.json` value; `None` when it is not a current envelope (expendable cache).
pub fn parse_envelope(json: &str) -> Option<AnalysisEnvelope> {
    serde_json::from_str::<AnalysisEnvelope>(json)
        .ok()
        .filter(|e| e.format == 1)
}
