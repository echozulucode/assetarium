//! DTOs (camelCase), shared by `--json` and MCP. Owner: WP-16. Contract: implementation-plan §7, §8, §9, §10.
//!
//! Every DTO serializes to camelCase and is exactly what the matching MCP tool returns and what
//! `--json` prints. Paths inside hits and details are pack-relative; absolute paths appear only in
//! [`ResolvedFiles`] and in the machine-local fields of [`DoctorReport`] (§7, I2).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

fn is_false(b: &bool) -> bool {
    !*b
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

/// Which field matched and a short excerpt (<= 120 characters).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct MatchDto {
    pub field: String,
    pub snippet: String,
}

/// Asset-level hit (§7).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct AssetHit {
    pub id: String,
    pub handle: String,
    pub name: String,
    pub kind: String,
    pub media: String,
    pub pack: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subpack: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    pub tags: Vec<String>,
    pub formats: Vec<String>,
    pub status: String,
    #[serde(default, rename = "match", skip_serializing_if = "Option::is_none")]
    pub matched: Option<MatchDto>,
}

/// File-level hit (§7): `path` is pack-relative.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct FileHit {
    pub pack: String,
    pub path: String,
    pub hash: String,
    pub size: u64,
    pub media: String,
    /// Bit set: 1 representation, 2 companion, 4 standalone.
    pub roles: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset_id: Option<String>,
    #[serde(default, rename = "match", skip_serializing_if = "Option::is_none")]
    pub matched: Option<MatchDto>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(untagged)]
pub enum Hit {
    Asset(AssetHit),
    File(FileHit),
}

/// `search_assets` output (§10).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct SearchResponse {
    pub total: usize,
    pub returned: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<String>,
    pub hits: Vec<Hit>,
    pub warnings: Vec<String>,
    /// The formats hidden on this machine that this search applied (contract v5 §19.25.6);
    /// omitted when none were applied.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hidden_formats: Vec<String>,
    /// Matching assets left out because every representation format is hidden (§19.25.6);
    /// omitted when 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub hidden_excluded: u64,
}

/// One representation of an asset.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct RepDto {
    pub format: String,
    pub path: String,
    /// Absent for a tombstoned asset (its last files come from the ledger, which has no sizes).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    pub hash: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct CompanionDto {
    pub path: String,
    pub via: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct TagDto {
    pub tag: String,
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confidence: Option<f64>,
    pub provisional: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct KitMembership {
    pub kit: String,
    pub role: String,
}

/// `get_asset` output (§10). No absolute paths.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct AssetDetail {
    pub id: String,
    pub handle: String,
    /// The old handle the caller used, when it was an old one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub redirected_from: Option<String>,
    pub name: String,
    pub kind: String,
    pub media: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    pub pack: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subpack: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    pub status: String,
    pub first_seen: String,
    pub last_seen: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changed_in: Option<String>,
    pub reps: Vec<RepDto>,
    pub companions: BTreeMap<String, Vec<CompanionDto>>,
    /// True when some format has more than 200 companions and the list above is cut at 200.
    #[serde(default, skip_serializing_if = "is_false")]
    pub companions_truncated: bool,
    pub tags: Vec<TagDto>,
    pub facets: BTreeMap<String, Vec<String>>,
    pub kits: Vec<KitMembership>,
    /// `get_asset include_analysis` / `show --analysis` (contract v5 §19.2.9); absent otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub analysis: Option<crate::analysis::AssetAnalysis>,
    /// The rig and its matches (contract v5 §19.24.2): filled by MCP `get_asset`, CLI `show` and
    /// the app's `get_asset_view` through `CatalogReader::asset_rig`; absent for assets without
    /// a rig signature and for internal callers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rig: Option<RigSummary>,
}

/// The rig of an asset and the rigs it can share animations with (contract v5 §19.24.2).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct RigSummary {
    /// `rig:<hex>` (§19.2.5).
    pub signature: String,
    /// Joints in the normalized joint set `J(signature)`.
    pub joints: u32,
    /// `complete(signature)`: analysis status `ok` and the raw list shorter than `max_names`.
    pub complete: bool,
    /// `exact` first, then `compatible` (§19.24.2 order); at most 20.
    pub matches: Vec<RigMatch>,
    pub matches_truncated: bool,
}

/// One rig signature related to an asset's rig (contract v5 §19.24.2). `incompatible` rigs are
/// never listed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct RigMatch {
    pub signature: String,
    /// `exact` | `compatible`
    pub relation: String,
    pub joints: u32,
    /// Active assets with this signature, excluding the asset itself.
    pub assets: u32,
    /// Of those, kind `animation`.
    pub animations: u32,
    /// Joints the other rig has and this asset lacks (their tracks are dropped); sorted by
    /// normalized name, at most 64. Display names are untrusted data.
    pub missing_here: Vec<String>,
    /// Joints this asset has and the other rig lacks (they stay in bind pose); at most 64.
    pub missing_there: Vec<String>,
    /// One of the two lists was cut at 64.
    #[serde(default, skip_serializing_if = "is_false")]
    pub missing_truncated: bool,
}

/// One file of a resolved asset.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct ResolvedFile {
    /// `representation` or `companion`.
    pub role: String,
    /// Pack-relative path.
    pub rel: String,
    /// Absolute path on this machine, display form (no `\\?\` prefix when short enough).
    pub abs: String,
    /// Size recorded in the committed manifest.
    pub size: u64,
    pub exists: bool,
    /// Present only with `verify`: the file's BLAKE3 equals the catalog's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hash_ok: Option<bool>,
}

/// `resolve_asset_files` output (§10).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct ResolvedFiles {
    /// True when the asset has more than 200 companions in this format and `files` is cut.
    #[serde(default, skip_serializing_if = "is_false")]
    pub truncated: bool,
    pub id: String,
    pub handle: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub redirected_from: Option<String>,
    pub pack: String,
    pub release: String,
    pub format: String,
    pub root: String,
    pub files: Vec<ResolvedFile>,
}

/// `list_packs` entry (§10).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct PackDto {
    pub pack: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub publisher: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    pub commit_to_repo: bool,
    pub release: String,
    /// Active assets.
    pub assets: usize,
    /// This machine has the pack folder.
    pub available: bool,
    /// The developer made this pack; it needs no licence (§19.27.2).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub own: bool,
    /// Date the licence was recorded by detection (§19.27.3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license_detected: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct PacksResponse {
    pub packs: Vec<PackDto>,
}

/// `pack add` output (§9).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct PackAddResult {
    pub pack: String,
    pub release: String,
    pub files: usize,
    pub assets: usize,
    pub ignored: usize,
    /// Entries skipped because they cannot be a `RelPath` (or are not regular files).
    pub unindexable: usize,
    /// Always 0 on success: any unreadable file refuses the add.
    pub unreadable: usize,
    pub warnings: Vec<String>,
}

/// `pack locate` output (§9).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct PackLocateResult {
    pub pack: String,
    pub root: String,
    /// Number of files checked (size and hash) before the root was written.
    pub verified: usize,
}

/// Drift of one pack against its committed manifest.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct DriftDto {
    pub missing: usize,
    pub changed: usize,
    pub extra: usize,
    /// Up to 10 paths per class, pack-relative; omitted when empty.
    #[serde(default, skip_serializing_if = "DriftExamples::is_empty")]
    pub examples: DriftExamples,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct DriftExamples {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changed: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extra: Vec<String>,
}

impl DriftExamples {
    pub fn is_empty(&self) -> bool {
        self.missing.is_empty() && self.changed.is_empty() && self.extra.is_empty()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct ScanPack {
    pub pack: String,
    /// Files in the committed manifest.
    pub files: usize,
    /// The pack folder is on this machine; without it no drift can be checked.
    pub available: bool,
    /// `stat` or `hash` (`--verify`); absent when the pack is not available.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checked: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drift: Option<DriftDto>,
}

/// `scan` output (§9).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct ScanReport {
    pub packs: Vec<ScanPack>,
    pub generation: i64,
    /// The index was rebuilt from the catalog (`--rebuild`).
    #[serde(default, skip_serializing_if = "is_false")]
    pub rebuilt: bool,
    /// Index warnings and per-pack load failures from the sync or rebuild this scan ran.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct DoctorPack {
    pub pack: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root: Option<String>,
    pub available: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release: Option<String>,
    pub assets: usize,
    /// Manifests with a higher `seq` than the ledger header (written, not committed).
    pub pending: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct Problem {
    pub code: String,
    pub detail: String,
}

/// `doctor` output (§9). `catalog`, `index` and `roots` are machine-local paths.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct DoctorReport {
    pub catalog: String,
    pub index: String,
    pub roots: String,
    pub packs: Vec<DoctorPack>,
    pub problems: Vec<Problem>,
}

// ---------------------------------------------------------------------------------------------
// Phase 2 list DTOs (WP-21): `list_taxonomy`, `list_folders`, `list_kits`, `find_related`, `tags`.
// ---------------------------------------------------------------------------------------------

/// A taxonomy kind with active-asset counts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct KindDto {
    pub name: String,
    pub media: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// Active assets of exactly this kind.
    pub count: usize,
    /// Active assets of this kind or any kind below it.
    pub total: usize,
    /// Found in the index but not in the taxonomy.
    #[serde(default, skip_serializing_if = "is_false")]
    pub unlisted: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct CategoryDto {
    pub name: String,
    pub kinds: Vec<String>,
    pub count: usize,
    #[serde(default, skip_serializing_if = "is_false")]
    pub unlisted: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct FacetValueDto {
    pub value: String,
    pub count: usize,
    /// Listed in the taxonomy vocabulary.
    pub in_taxonomy: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct FacetDto {
    pub name: String,
    /// `enum`, `free`, `integer` or `bool` (as the taxonomy declares it).
    #[serde(rename = "type")]
    pub ty: String,
    pub values: Vec<FacetValueDto>,
    /// More values exist than are listed.
    #[serde(default, skip_serializing_if = "is_false")]
    pub truncated: bool,
}

/// `list_taxonomy` output (§10).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct TaxonomyResponse {
    pub version: String,
    /// The built-in taxonomy v1 is in use (the catalog has no readable `taxonomy.yaml`).
    pub built_in: bool,
    pub kinds: Vec<KindDto>,
    pub categories: Vec<CategoryDto>,
    pub facets: Vec<FacetDto>,
    /// Formats of active assets, sorted by lowercase form then bytes, with the formats hidden on
    /// this machine marked (contract v5 §19.25.6). `list_taxonomy` without `facet` and CLI
    /// `taxonomy` fill it; omitted when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub formats: Vec<FormatDto>,
}

/// One format of [`TaxonomyResponse::formats`] (contract v5 §19.25.6).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct FormatDto {
    pub name: String,
    /// Active assets with a representation in this format.
    pub count: usize,
    /// In this machine's hidden formats.
    pub hidden: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct SubfolderDto {
    pub name: String,
    /// Pack-relative path.
    pub path: String,
    /// Distinct active assets with a representation anywhere below it.
    pub assets: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct FolderPathDto {
    pub format: String,
    pub path: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct FolderAssetDto {
    pub id: String,
    pub handle: String,
    pub name: String,
    pub kind: String,
    pub media: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    pub formats: Vec<String>,
    pub paths: Vec<FolderPathDto>,
}

/// `list_folders` output (§10): subfolders and the assets directly in one folder.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct FolderListingDto {
    pub pack: String,
    /// Pack-relative folder; empty for the pack root.
    pub folder: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    pub subfolders: Vec<SubfolderDto>,
    pub subfolders_total: usize,
    #[serde(default, skip_serializing_if = "is_false")]
    pub subfolders_truncated: bool,
    pub assets: Vec<FolderAssetDto>,
    pub assets_total: usize,
    #[serde(default, skip_serializing_if = "is_false")]
    pub assets_truncated: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct KitDto {
    pub kit: String,
    pub pack: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub members: usize,
}

/// `list_kits` output (§10).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct KitsResponse {
    pub kits: Vec<KitDto>,
    pub total: usize,
    #[serde(default, skip_serializing_if = "is_false")]
    pub truncated: bool,
    pub warnings: Vec<String>,
}

/// A related asset: the asset hit plus why it is related.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct RelatedAsset {
    #[serde(flatten)]
    pub hit: AssetHit,
    /// `family`, `subpack`, `kit <name> (<role>)`, or for mode `rig`: `rig exact` |
    /// `rig compatible: missing here <names>` | `rig compatible: missing there <names>`.
    pub why: String,
    /// Mode `rig` only (contract v5 §19.24.2): the relation of this asset's rig to the queried one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rig: Option<RigMatch>,
}

/// `find_related` output (§10).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct RelatedResponse {
    pub id: String,
    pub mode: String,
    pub related: Vec<RelatedAsset>,
    /// Related assets before `limit`.
    pub total: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct TagCount {
    pub tag: String,
    /// Active assets carrying the tag.
    pub count: usize,
}

/// `tags` output (CLI only: no MCP tool in §10). Most used first, then by name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct TagsResponse {
    pub tags: Vec<TagCount>,
    /// Distinct tags before `limit`.
    pub total: usize,
    #[serde(default, skip_serializing_if = "is_false")]
    pub truncated: bool,
}

// ---------------------------------------------------------------------------------------------
// Licences (contract v5 §19.24.3, WP-71).
// ---------------------------------------------------------------------------------------------

/// `asset_catalog::license::detect`: licence files near a pack root (read-only, §19.24.3).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct LicenseDetection {
    /// Root first, then path order; at most 32.
    pub candidates: Vec<LicenseCandidate>,
    /// SPDX id, only when every suggesting candidate agrees.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggested: Option<String>,
    /// Pack-relative path of the file the suggestion comes from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggested_file: Option<String>,
    /// Candidates disagree (or one file matches two rules): nothing is suggested.
    pub ambiguous: bool,
    /// The walk looked at every candidate location (not cut at 32 candidates).
    pub complete: bool,
}

/// One licence file candidate (§19.24.3).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct LicenseCandidate {
    /// Pack-relative, `/` separators.
    pub path: String,
    pub bytes: u64,
    /// `license` | `readme` | `pdf`
    pub kind: String,
    /// SPDX id this file's text suggests.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggested: Option<String>,
    /// At most 160 characters around the match, control characters removed. Untrusted data.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence: Option<String>,
    /// Other files with the same licence text, represented by this one (§19.27.3).
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub duplicates: u32,
}

fn is_zero_u32(n: &u32) -> bool {
    *n == 0
}

/// `ingest::set_license` arguments (§19.24.3). `license` absent clears the pack's licence.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct SetLicenseRequest {
    pub pack: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<LicenseSpec>,
}

/// The licence to record (§19.24.3).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct LicenseSpec {
    /// SPDX id (`^[A-Za-z0-9][A-Za-z0-9.+-]{0,63}$`) or `LicenseRef-...`.
    pub id: String,
    /// Pack-relative path of a file in the current manifest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// `allowed` | `forbidden`; absent keeps the existing value (`forbidden` for a new licence).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit_to_repo: Option<String>,
}

/// `ingest::set_license` result (§19.24.3).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct SetLicenseResult {
    pub pack: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<LicenseInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<LicenseInfo>,
    pub changed: bool,
    /// Versions of this machine's staged updates of the pack: their `pack_yaml` input is stale.
    pub staged_updates: Vec<String>,
    pub warnings: Vec<String>,
}

/// A pack's recorded licence (`pack.yaml`, §19.24.3).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct LicenseInfo {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// `allowed` | `forbidden`
    pub commit_to_repo: String,
    /// Date the licence was recorded from the pack's licence file by detection (§19.27.3);
    /// absent for a licence the developer set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detected: Option<String>,
}

/// `pack license <PACK>` without `--set` / `--clear`, and the app's `get_pack_license`
/// (§19.24.3). `detection` only when the pack root is available on this machine.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct PackLicenseReport {
    pub pack: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current: Option<LicenseInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detection: Option<LicenseDetection>,
    /// The developer made this pack; it needs no licence (§19.27.2).
    #[serde(default)]
    pub own: bool,
}
