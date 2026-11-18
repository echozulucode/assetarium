//! Review queue (`classify queue`): assets whose effective category is missing, provisional or
//! below 0.9, family-collapsed, with contact sheets for `asset-classifier` (§19.4.6). Owner: WP-53.

use serde::{Deserialize, Serialize};

use crate::reader::CatalogReader;
use crate::CatalogError;

#[derive(Clone, Debug, Default)]
pub struct QueueRequest {
    pub packs: Vec<String>,
    pub limit: usize,
    /// Also write numbered contact sheets (24 per sheet) under `<data>/queue/` and list them.
    pub sheets: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct QueueItem {
    pub id: String,
    pub name: String,
    pub pack: String,
    pub family: String,
    /// Family size (the decision applies to all of them through `tag`).
    pub members: u32,
    pub category: Option<String>,
    pub conf: f32,
    pub reason: String,
    pub sheet: Option<String>,
    pub cell: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct QueueResponse {
    pub total: u64,
    pub items: Vec<QueueItem>,
    /// Absolute paths of the sheet PNGs (machine-local; never committed).
    pub sheets: Vec<String>,
}

pub fn queue(reader: &CatalogReader, req: &QueueRequest) -> Result<QueueResponse, CatalogError> {
    let _ = (reader, req);
    todo!("WP-53")
}
