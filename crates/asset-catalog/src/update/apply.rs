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

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use asset_core::error::GuardError;
use asset_core::index::build::{list_pack_slugs, packs_dir, LEDGER_NAME};
use asset_core::index::sync;
use asset_core::ledger::guard;
use asset_core::ledger::reconcile::tombstone_tally;
use asset_core::ledger::write::{commit_release, manifest_path};
use asset_core::ledger::Ledger;
use asset_core::lock::{hash_file, CatalogLock};
use asset_core::manifest::ManifestHeader;
use asset_core::pack::PackYaml;
use asset_core::paths::{self, Roots};
use asset_core::rules::RulePacks;
use asset_core::types::{AssetId, BlobHash, PackId, ReleaseVersion, SubpackId};
use serde::{Deserialize, Serialize};

use crate::config::Config;
use crate::reader::{map_core, map_data};
use crate::update::report::{
    guard as guard_err, keep_guard, tool_string, ReportInputs, ReportKind, UpdateReport,
};
use crate::update::stage::{STAGED_LEDGER, STAGED_MANIFEST};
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
    let report = UpdateReport::read(&req.report)?;
    if report.pack != req.pack.as_str() {
        return Err(CatalogError::Invalid(format!(
            "the report is for pack {}, not {}",
            report.pack, req.pack
        )));
    }
    if report.kind != req.kind {
        let (have, want) = match report.kind {
            ReportKind::Update => ("pack update", "pack regroup"),
            ReportKind::Regroup => ("pack regroup", "pack update"),
        };
        return Err(CatalogError::Invalid(format!(
            "this report was staged by `{have}`; apply it with `{have} --apply`, not `{want}`"
        )));
    }
    if req.relink && report.source.kind != "folder" {
        return Err(CatalogError::Invalid(
            "--relink needs a report staged with --from DIR (this one has no folder)".to_owned(),
        ));
    }
    let staging = req
        .report
        .parent()
        .map(Path::to_path_buf)
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| PathBuf::from("."));
    let from: ReleaseVersion = report.from.parse().map_err(map_core)?;
    let catalog = cfg.catalog()?.to_path_buf();
    let pack_dir = packs_dir(&catalog).join(req.pack.as_str());
    cfg.ensure_dirs()?;

    // Everything below happens under the catalog lock (§4.0, I9).
    let lock = CatalogLock::acquire_default(&catalog).map_err(keep_guard)?;

    // 1. Every input digest, as the catalog and the staging folder are now.
    let now = current_inputs(cfg, &req.pack, &from, &staging)?;
    if let Some(input) = first_stale(&report.inputs, &now) {
        return Err(guard_err(GuardError::StaleReport { input }));
    }

    // 2. The staged files, parsed. The ledger is written back through `Ledger::to_bytes`, so it
    //    must be in that canonical form (staging writes it that way).
    let manifest_bytes = fs::read(staging.join(STAGED_MANIFEST))?;
    let ledger_bytes = fs::read(staging.join(STAGED_LEDGER))?;
    let ledger_text = std::str::from_utf8(&ledger_bytes)
        .map_err(|e| CatalogError::Invalid(format!("staged ledger is not UTF-8: {e}")))?;
    let staged = Ledger::parse(ledger_text, STAGED_LEDGER).map_err(map_data)?;
    if staged.to_bytes() != ledger_bytes {
        return Err(CatalogError::Invalid(
            "the staged ledger is not in canonical form; stage the update again".to_owned(),
        ));
    }
    let manifest_head = manifest_header_of(&manifest_bytes)?;
    if staged.header.pack != req.pack
        || staged.header.release.as_str() != report.to
        || u64::from(staged.header.seq) != report.seq
        || manifest_head.version != staged.header.release
        || manifest_head.seq != u64::from(staged.header.seq)
    {
        return Err(CatalogError::Invalid(
            "the staged manifest, ledger and report name different releases".to_owned(),
        ));
    }
    let prev = Ledger::read_snapshot_opt(&pack_dir.join(LEDGER_NAME))
        .map_err(map_data)?
        .ok_or_else(|| {
            CatalogError::NotFound(format!("pack {} is not in this catalog", req.pack))
        })?;

    // 3. The tombstone gate, recomputed from the ledgers (the report's text is never trusted).
    let tally = tombstone_tally(&prev.ledger, &staged);
    let firing: BTreeSet<String> = tally
        .iter()
        .filter(|t| t.gate_fires())
        .map(|t| t.slug.to_string())
        .collect();
    let accepted: BTreeSet<String> = req
        .accept_tombstones
        .iter()
        .map(ToString::to_string)
        .collect();
    if let Some(quiet) = accepted.iter().find(|s| !firing.contains(*s)) {
        return Err(CatalogError::Invalid(format!(
            "--accept-tombstones {quiet}: that sub-pack does not trip the tombstone gate in this \
             update (check the slug)"
        )));
    }
    let unaccepted: Vec<String> = firing.difference(&accepted).cloned().collect();
    if !unaccepted.is_empty() {
        return Err(guard_err(GuardError::TombstonesNotAccepted(unaccepted)));
    }

    // 4. New IDs and every handle against the catalog's other ledgers.
    let mut others: Vec<Ledger> = Vec::new();
    for slug in list_pack_slugs(&catalog).map_err(map_data)? {
        if slug == req.pack.as_str() {
            continue;
        }
        let path = packs_dir(&catalog).join(&slug).join(LEDGER_NAME);
        if let Some(l) = Ledger::read_snapshot_opt(&path).map_err(map_data)? {
            others.push(l.ledger);
        }
    }
    let other_refs: Vec<&Ledger> = others.iter().collect();
    let had: BTreeSet<&AssetId> = prev.ledger.entries.iter().map(|e| &e.id).collect();
    let minted: Vec<AssetId> = staged
        .entries
        .iter()
        .filter(|e| !had.contains(&e.id))
        .map(|e| e.id.clone())
        .collect();
    guard::check_minted_ids(&minted, &other_refs).map_err(keep_guard)?;
    guard::check_handles(&staged, &other_refs).map_err(keep_guard)?;

    // 5. Commit: the staged manifest bytes, then the ledger (the commit point).
    commit_release(&pack_dir, &manifest_bytes, Some(&prev), &staged, &lock).map_err(keep_guard)?;
    drop(lock);
    let ledger_hash = BlobHash::of(&ledger_bytes);

    // After the commit the release is committed: later problems are warnings (as in `pack add`).
    let mut warnings = Vec::new();
    let mut relinked = None;
    if req.relink {
        let shown = report.source.path.clone();
        match paths::set_root(&cfg.roots, &req.pack, Path::new(&shown)) {
            Ok(()) => relinked = Some(shown),
            Err(e) => warnings.push(format!(
                "root_not_recorded: the release is committed but roots.toml could not be updated \
                 ({e}); run `pack locate {} DIR`",
                req.pack
            )),
        }
    }
    let opts = sync::SyncOptions {
        roots: Roots::load(&cfg.roots).ok(),
        ..Default::default()
    };
    match sync::sync_with(&catalog, &cfg.index, &opts) {
        Ok(rep) => {
            warnings.extend(rep.warnings.iter().map(|w| format!("index: {w}")));
            if let Some((slug, msg)) = rep.errors.iter().find(|(s, _)| s == req.pack.as_str()) {
                warnings.push(format!(
                    "index_not_updated: pack {slug} is committed but the index could not read it \
                     ({msg}); run `scan {}`",
                    req.pack
                ));
            }
        }
        Err(e) => warnings.push(format!(
            "index_not_updated: pack {} is committed but the index could not be synced ({e}); \
             run `scan {}`",
            req.pack, req.pack
        )),
    }

    Ok(ApplyResult {
        applied: true,
        ledger: ledger_hash.to_string(),
        pack: req.pack.to_string(),
        kind: report.kind,
        release: report.to,
        seq: report.seq,
        relinked,
        warnings,
    })
}

fn manifest_header_of(bytes: &[u8]) -> Result<ManifestHeader, CatalogError> {
    let first = bytes.split(|b| *b == b'\n').next().unwrap_or(&[]);
    serde_json::from_slice(first).map_err(|e| {
        CatalogError::Invalid(format!("the staged manifest has no readable header: {e}"))
    })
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
    let catalog = cfg.catalog()?.to_path_buf();
    let pack_dir = packs_dir(&catalog).join(pack.as_str());
    let b3 = |p: &Path, what: &str| -> Result<String, CatalogError> {
        hash_file(p)
            .map_err(map_data)?
            .map(|h| h.to_string())
            .ok_or_else(|| CatalogError::NotFound(format!("{what} not found: {}", p.display())))
    };
    let yaml_path = PackYaml::path_in(&catalog, pack);
    let py = PackYaml::load(&yaml_path).map_err(map_data)?;
    let rules = RulePacks::embedded()
        .resolve(py.rules.as_deref().unwrap_or("default"))
        .map_err(map_core)?;
    let taxonomy = match hash_file(&catalog.join("taxonomy.yaml")).map_err(map_data)? {
        Some(h) => h.to_string(),
        None => "absent".to_owned(),
    };
    Ok(ReportInputs {
        prev_ledger: b3(&pack_dir.join(LEDGER_NAME), "ledger")?,
        prev_manifest: b3(&manifest_path(&pack_dir, from), "committed manifest")?,
        manifest: b3(&staging.join(STAGED_MANIFEST), "staged manifest")?,
        ledger: b3(&staging.join(STAGED_LEDGER), "staged ledger")?,
        rules: rules.digest().to_string(),
        pack_yaml: b3(&yaml_path, "pack.yaml")?,
        taxonomy,
        tool: tool_string(),
    })
}

/// The first input (in `ReportInputs` key order) whose digest differs, as the
/// `GuardError::StaleReport` input name: `prev_ledger`, `prev_manifest`, `manifest`, `ledger`,
/// `rules`, `pack_yaml`, `taxonomy` or `tool`.
pub fn first_stale(staged: &ReportInputs, now: &ReportInputs) -> Option<&'static str> {
    let pairs: [(&'static str, &str, &str); 8] = [
        ("prev_ledger", &staged.prev_ledger, &now.prev_ledger),
        ("prev_manifest", &staged.prev_manifest, &now.prev_manifest),
        ("manifest", &staged.manifest, &now.manifest),
        ("ledger", &staged.ledger, &now.ledger),
        ("rules", &staged.rules, &now.rules),
        ("pack_yaml", &staged.pack_yaml, &now.pack_yaml),
        ("taxonomy", &staged.taxonomy, &now.taxonomy),
        ("tool", &staged.tool, &now.tool),
    ];
    pairs
        .into_iter()
        .find(|(_, a, b)| a != b)
        .map(|(name, _, _)| name)
}
