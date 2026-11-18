//! Authored overlays: `tags.yaml` (§4.5) and `kits.yaml` (§4.6, extended in §19.4.7), written only
//! through `yamlio` under the catalog lock with compare-then-rename (§4.0, §4.9). Owner: WP-51.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::yamlio::Changed;
use crate::CoreError;

/// `tags.yaml` entry for one asset. Unknown keys are kept by the writer.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Override {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub facets: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "TagDelta::is_empty")]
    pub tags: TagDelta,
    /// `YYYY-MM-DD`
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reviewed: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TagDelta {
    pub add: Vec<String>,
    pub remove: Vec<String>,
}

impl TagDelta {
    pub fn is_empty(&self) -> bool {
        self.add.is_empty() && self.remove.is_empty()
    }
}

/// One requested edit (CLI `tag`, MCP `tag_assets`, the app). Tags are normalized (Iconarium
/// `normalize_tag`); kind, category and facet values must be taxonomy terms.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TagEdit {
    pub asset: String,
    pub add: Vec<String>,
    pub remove: Vec<String>,
    pub kind: Option<String>,
    pub category: Option<String>,
    /// `None` value removes the facet override.
    pub facets: Vec<(String, Option<String>)>,
    pub note: Option<String>,
    /// Sets `reviewed` to the clock's date.
    pub reviewed: bool,
}

/// Read `packs/<pack>/tags.yaml` (empty map when absent).
pub fn read_overrides(pack_dir: &Path) -> Result<BTreeMap<String, Override>, CoreError> {
    let _ = pack_dir;
    todo!("WP-51")
}

/// Apply edits to `packs/<pack>/tags.yaml`. Adding a tag that is in `remove` moves it to `add`
/// and vice versa; an entry that ends empty is dropped. Takes the catalog lock itself.
pub fn apply_edits(
    catalog: &Path,
    pack: &str,
    edits: &[TagEdit],
    clock: &dyn crate::clock::Clock,
) -> Result<Changed, CoreError> {
    let _ = (catalog, pack, edits, clock);
    todo!("WP-51")
}

/// `kits.yaml` member (§19.4.7): `tile` addresses a cell of a sheet asset without a region ID.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KitMemberDef {
    pub id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub role: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub order: Option<u32>,
    /// `[col, row]` in the parent sheet at the kit's `tile_size`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tile: Option<[u32; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KitDefFile {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tile_size: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub assembly: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    /// Where a migrated kit came from (`asset-index:curated/modern-exteriors-groups.yaml#city_road`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    pub members: Vec<KitMemberDef>,
}

/// Merge kits into `packs/<pack>/kits.yaml`: new kit keys are added; an existing key is left
/// unchanged unless `replace` (then its members are replaced, unknown keys kept).
pub fn merge_kits(
    catalog: &Path,
    pack: &str,
    kits: &BTreeMap<String, KitDefFile>,
    replace: bool,
) -> Result<Changed, CoreError> {
    let _ = (catalog, pack, kits, replace);
    todo!("WP-51")
}
