//! `pack update --apply` and `pack regroup --apply`. Owner: WP-32.
//! Contract: implementation-plan §5.7, §4.0, §4.4, as amended by §18.7 (contract v4).
//!
//! Order, all under the catalog lock: read the report and the staged files from the report's
//! folder; recompute every input digest and refuse `StaleReport { input }` on the first that
//! differs (in `ReportInputs` key order); recompute the tombstone gate from the previous and
//! staged ledgers (`reconcile::tombstone_tally`) and refuse `TombstonesNotAccepted` for any firing
//! slug not named by `--accept-tombstones`; check the staged ledger's new IDs and handles against
//! every other pack's ledger (`IdCollision`, `HandleReissued`); `commit_release` with the staged
//! manifest bytes and the staged ledger bytes exactly (manifest first, the ledger is the commit
//! point); then, outside the lock, `--relink` and `index::sync` (failures after the commit are
//! warnings, as in `pack add`).

use std::path::{Path, PathBuf};

use asset_core::types::{PackId, ReleaseVersion, SubpackId};
use serde::{Deserialize, Serialize};

use crate::config::Config;
use crate::update::report::{ReportInputs, ReportKind};
use crate::CatalogError;

/// `--apply REPORT [--accept-tombstones SLUG…] [--relink]`.
#[derive(Clone, Debug)]
pub struct ApplyRequest {
    /// The `pack` positional argument; must equal the report's `pack`.
    pub pack: PackId,
    /// `report.json` inside a staging folder; `manifest.ndjson` and `ledger.ndjson` sit beside it.
    pub report: PathBuf,
    /// Slugs whose blocking tombstone gate is accepted. Naming a slug whose gate does not fire is a
    /// usage error (exit 2), so a typo cannot pass silently.
    pub accept_tombstones: Vec<SubpackId>,
    /// Also point `roots.toml` at the report's `source` folder (folder sources only; usage error
    /// otherwise).
    pub relink: bool,
    /// Expected kind: `pack update --apply` refuses a regroup report and vice versa (usage error).
    pub kind: ReportKind,
}

/// `--apply --json` stdout (§9 `{applied, ledger}`, extended).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApplyResult {
    pub applied: bool,
    /// BLAKE3 of the committed `assets.ndjson` (`b3:` + hex).
    pub ledger: String,
    pub pack: String,
    pub kind: ReportKind,
    pub release: String,
    pub seq: u64,
    /// The new root, when `--relink` wrote one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relinked: Option<String>,
    pub warnings: Vec<String>,
}

/// Apply a staged report (see the module documentation for the order of checks).
pub fn apply(cfg: &Config, req: &ApplyRequest) -> Result<ApplyResult, CatalogError> {
    let _ = (cfg, req);
    todo!("WP-32")
}

/// The input digests as the catalog and staging folder are now (§18.7). Used by staging to fill
/// the report and by apply to compare. `from` is the committed release the report starts from
/// (the release itself for a regroup); `staging` holds `manifest.ndjson` and `ledger.ndjson`.
pub fn current_inputs(
    cfg: &Config,
    pack: &PackId,
    from: &ReleaseVersion,
    staging: &Path,
) -> Result<ReportInputs, CatalogError> {
    let _ = (cfg, pack, from, staging);
    todo!("WP-32")
}

/// The first input (in `ReportInputs` key order) whose digest differs, as the
/// `GuardError::StaleReport` input name: `prev_ledger`, `prev_manifest`, `manifest`, `ledger`,
/// `rules`, `pack_yaml`, `taxonomy` or `tool`.
pub fn first_stale(staged: &ReportInputs, now: &ReportInputs) -> Option<&'static str> {
    let _ = (staged, now);
    todo!("WP-32")
}
