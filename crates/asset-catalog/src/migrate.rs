//! `migrate asset-index`: the retiring index's `curated/*.yaml` and `annotations/*.yaml` become
//! kits in `packs/<p>/kits.yaml` (§19.4.7). Owner: WP-53. Read-only on the source folder.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::config::Config;
use crate::CatalogError;

#[derive(Clone, Debug)]
pub struct MigrateRequest {
    /// The `asset-index` folder (reads `curated/` and `annotations/` only).
    pub dir: PathBuf,
    /// Target pack; its root is the asset-index collection's `source_root`.
    pub pack: String,
    /// asset-index `collection` slug to take (files for other collections are skipped).
    pub collection: String,
    pub apply: bool,
    pub replace: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct MigratedKit {
    pub kit: String,
    pub source: String,
    pub members: u32,
    pub tiles: u32,
    pub unmatched: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct MigrateReport {
    pub pack: String,
    pub kits: Vec<MigratedKit>,
    pub skipped_files: Vec<String>,
    pub written: bool,
}

pub fn asset_index(cfg: &Config, req: &MigrateRequest) -> Result<MigrateReport, CatalogError> {
    let _ = (cfg, req);
    todo!("WP-53")
}
