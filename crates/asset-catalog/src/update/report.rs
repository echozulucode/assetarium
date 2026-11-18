//! `report.json` and the `pack diff` output: serde shapes and text rendering. Owner: WP-32.
//! Contract: implementation-plan §5.7, as amended by §18 (contract v4).
//!
//! Field declaration order is the serialized key order. The report is machine-local (it lives in
//! the staging folder and may name absolute project and source folders); it is never committed.
//! `--apply` trusts only the `inputs` digests and the staged bytes, never the counts or the
//! `attention` text (§18.7).

use std::path::Path;

use asset_core::ledger::reconcile::{AssetCounts, AssetStatus, FileClass, FileCounts, HashAlgo};
use serde::{Deserialize, Serialize};

use crate::CatalogError;

/// `report` value written and the highest one read.
pub const REPORT_FORMAT: u32 = 1;

/// `pack diff` output version (`diff` key).
pub const DIFF_FORMAT: u32 = 1;

/// The `tool` input: `assetarium-cli <crate version> contract <contract_version>`.
pub const CONTRACT_VERSION: u32 = 4;

/// `assetarium-cli 0.1.0 contract 4` for this build.
pub fn tool_string() -> String {
    format!(
        "assetarium-cli {} contract {CONTRACT_VERSION}",
        env!("CARGO_PKG_VERSION")
    )
}

/// What staged the report.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReportKind {
    /// `pack update`: a new release.
    Update,
    /// `pack regroup`: the current release under the current rules (`from` = `to`).
    Regroup,
}

/// Where the new release's files came from (machine-local; used by `--relink`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReportSource {
    /// `folder` (`--from DIR`), `listing` (`--from-manifest FILE`) or `catalog` (regroup).
    pub kind: String,
    /// Absolute folder or listing file as given, canonicalized; empty for `catalog`.
    pub path: String,
}

/// BLAKE3 digests (`b3:` + hex) the report was staged against (§5.7 `inputs`, §18.7). Each key
/// is the `input` named by `GuardError::StaleReport`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReportInputs {
    /// `packs/<p>/assets.ndjson` bytes.
    pub prev_ledger: String,
    /// The committed manifest named by `from`.
    pub prev_manifest: String,
    /// Staged `manifest.ndjson`.
    pub manifest: String,
    /// Staged `ledger.ndjson`.
    pub ledger: String,
    /// `RulePack::digest` of the effective rule pack.
    pub rules: String,
    /// `packs/<p>/pack.yaml` bytes.
    pub pack_yaml: String,
    /// `taxonomy.yaml` bytes, or the literal `absent`.
    pub taxonomy: String,
    /// [`tool_string`].
    pub tool: String,
}

/// §5.7 `files`: the file classes, then what the scan or listing skipped.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileTally {
    pub unchanged: usize,
    pub moved_same_key: usize,
    pub moved_blob_only: usize,
    pub changed: usize,
    pub new: usize,
    pub removed: usize,
    pub ignored: usize,
    pub unindexable: usize,
    pub unreadable: usize,
    pub key_collision: usize,
    /// Reference-bearing files whose references were not available (listing sources only; any
    /// non-zero value needed `--allow-missing-refs`). Contract v4.
    pub refs_missing: usize,
}

impl FileTally {
    /// The six class counts from reconcile; the caller fills the scan or listing counts.
    pub fn from_classes(classes: &FileCounts) -> Self {
        let _ = classes;
        todo!("WP-32")
    }
}

/// §5.7 `subpacks[].assets`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubpackAssets {
    pub tombstoned: usize,
    pub active_before: usize,
}

/// One line per previous sub-pack and per new folder, in slug order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubpackLine {
    /// Top folder in the new release; `null` when no folder carries the slug any more.
    pub folder: Option<String>,
    pub slug: String,
    /// `blob:0.975`, `keys:0.940`, `new`, `root`, or `gone` (slug not in the new release).
    pub signal: String,
    pub assets: SubpackAssets,
}

/// One registered project's locked asset that this release affects (§18.8).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImpactLine {
    /// Absolute project folder as registered (machine-local).
    pub project: String,
    pub asset: String,
    /// `moved`, `changed`, `tombstoned` (and `revived`, never for a locked ID in practice).
    pub status: AssetStatus,
    /// The locked format.
    pub format: String,
}

/// Machine-readable reason of an attention item (contract v4); `reason` is the human text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttentionCode {
    /// Blocking: more than 20% of a sub-pack's active assets tombstoned.
    TombstoneGate,
    /// A representation format disappeared from a carried asset.
    RepresentationLost,
    /// A carried asset's current handle changed (old one kept in `old_handles`).
    HandleChanged,
    /// A previous sub-pack has no folder in the new release.
    SubpackGone,
    /// A new sub-pack slug was minted.
    SubpackNew,
    /// Reference-bearing files without references (listing source, `--allow-missing-refs`).
    RefsMissing,
    /// A registered project folder or its `assets.lock` could not be read.
    ProjectUnreadable,
}

/// §5.7 `attention[]`. Blocking items first, then the rest; each group in slug, then ID order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttentionItem {
    pub blocking: bool,
    pub code: AttentionCode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subpack: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset: Option<String>,
    pub reason: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// `staging/<pack>/<version>/report.json` and `pack update --json` stdout (§5.7, §18.7).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateReport {
    pub report: u32,
    pub kind: ReportKind,
    pub pack: String,
    pub from: String,
    pub to: String,
    /// `seq` of the staged release (equal to the previous one for a regroup).
    pub seq: u64,
    pub source: ReportSource,
    pub inputs: ReportInputs,
    pub files: FileTally,
    pub assets: AssetCounts,
    pub subpacks: Vec<SubpackLine>,
    /// New, changed and revived IDs, sorted.
    pub reclassify: Vec<String>,
    pub impact: Vec<ImpactLine>,
    pub attention: Vec<AttentionItem>,
}

impl UpdateReport {
    /// Slugs of blocking `tombstone_gate` items (display only; `--apply` recomputes them).
    pub fn blocking_subpacks(&self) -> Vec<&str> {
        todo!("WP-32")
    }

    /// Parse `report.json`; refuses a higher `report` (`GuardError::NewerFormat`).
    pub fn read(path: &Path) -> Result<UpdateReport, CatalogError> {
        let _ = path;
        todo!("WP-32")
    }

    /// Canonical bytes: compact JSON, one line, LF. Deterministic for identical input.
    pub fn to_bytes(&self) -> Vec<u8> {
        todo!("WP-32")
    }

    /// Text output (§5.7): the counts table, then blocking items, then the rest.
    pub fn render_text(&self) -> String {
        todo!("WP-32")
    }
}

/// `pack diff --json` (§5.7 [M5], §18.9).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffReport {
    pub diff: u32,
    pub pack: String,
    pub from: String,
    pub to: String,
    /// The hash the two manifests were compared by.
    pub algo: HashAlgo,
    pub files: FileCounts,
    /// Every non-`unchanged` new file, then every removed old file, each in path order.
    pub changes: Vec<DiffLine>,
    /// Sub-pack slugs per folder in `to` (from its manifest header) and the slugs of `from` that
    /// `to` no longer has.
    pub subpacks: Vec<DiffSubpack>,
    /// Only with `--assets` and only for current-1 -> current (§5.7 [M5]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assets: Option<DiffAssets>,
}

/// One changed file. `class` is `removed` for an unclaimed old file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffLine {
    pub class: DiffClass,
    /// New path; `null` for `removed`.
    pub path: Option<String>,
    /// Claimed old path; `null` for `new`.
    pub old: Option<String>,
}

/// `FileClass` plus `removed`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiffClass {
    MovedSameKey,
    MovedBlobOnly,
    Changed,
    New,
    Removed,
}

impl DiffClass {
    /// `None` for `FileClass::Unchanged` (not listed).
    pub fn from_file_class(c: FileClass) -> Option<DiffClass> {
        match c {
            FileClass::Unchanged => None,
            FileClass::MovedSameKey => Some(DiffClass::MovedSameKey),
            FileClass::MovedBlobOnly => Some(DiffClass::MovedBlobOnly),
            FileClass::Changed => Some(DiffClass::Changed),
            FileClass::New => Some(DiffClass::New),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffSubpack {
    /// Folder in `to`; `null` for a slug of `from` that `to` does not have.
    pub folder: Option<String>,
    pub slug: String,
    /// The `to` header's `subpack_signals` value; `gone` for a dropped slug.
    pub signal: String,
}

/// Asset-level summary from ledger fields (`ledger_release_summary`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffAssets {
    pub new: usize,
    pub changed: usize,
    pub tombstoned: usize,
    /// Every other active asset (unchanged, moved, revived: the ledger alone cannot tell them apart).
    pub carried: usize,
}

impl DiffReport {
    /// Text output: counts table, then the change lines.
    pub fn render_text(&self) -> String {
        todo!("WP-32")
    }
}
