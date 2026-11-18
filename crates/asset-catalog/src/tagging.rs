//! Overlay edits for CLI `tag`, MCP `tag_assets` and the app (§19.4.5). Owner: WP-53.

use serde::{Deserialize, Serialize};

use crate::config::Config;
use crate::CatalogError;

/// `tag_assets` input (snake_case, as every MCP input).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct TagRequest {
    /// Asset IDs or handles, 1..=500.
    pub ids: Vec<String>,
    #[serde(default)]
    pub add: Vec<String>,
    #[serde(default)]
    pub remove: Vec<String>,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub kind: Option<String>,
    /// `name=value`; `name=` removes the override.
    #[serde(default)]
    pub facets: Vec<String>,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub reviewed: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct TaggedAsset {
    pub id: String,
    /// Effective tags after the edit.
    pub tags: Vec<String>,
    pub category: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct TagResult {
    pub updated: Vec<TaggedAsset>,
    /// Catalog-relative files written (`packs/<p>/tags.yaml`).
    pub files: Vec<String>,
    pub not_found: Vec<String>,
}

/// Validates every value against the taxonomy before writing anything (all or nothing), groups
/// by pack, `overlay::apply_edits` per pack, then `index::sync`.
pub fn tag(cfg: &Config, req: &TagRequest) -> Result<TagResult, CatalogError> {
    let _ = (cfg, req);
    todo!("WP-53")
}
