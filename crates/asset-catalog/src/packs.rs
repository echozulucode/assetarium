//! Managing packs: remove, restore, edit, the developer's own packs, and release keys for
//! releases without a version. Owner: WP-78 (lead). Contract: implementation-plan §19.27.1,
//! §19.27.2, §19.27.4.
//!
//! Removing a pack deletes nothing (Eric, D1): `pack.yaml` records `status: removed`, the pack's
//! `roots.toml` entry is cleared and the index drops its rows. The ledger stays, so the pack's IDs
//! and handles stay reserved, and restoring is clearing the status again.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use asset_core::clock::Clock;
use asset_core::index::build::{self, LEDGER_NAME, MANIFEST_SUFFIX};
use asset_core::ledger::Ledger;
use asset_core::lock::CatalogLock;
use asset_core::pack::{PackStatus, PackYaml};
use asset_core::paths::{self, Roots};
use asset_core::types::{release_label, PackId, ReleaseVersion};
use serde::{Deserialize, Serialize};

use crate::config::Config;
use crate::project::lock::{LockFile, FILE as LOCK_FILE};
use crate::reader::{map_core, map_data};
use crate::update::impact::{projects_path, ProjectsToml};
use crate::CatalogError;

// ------------------------------------------------------------------------------------ DTOs

/// `remove_pack` arguments (§19.27.1).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct RemovePackRequest {
    pub pack: String,
    /// Report only; change nothing.
    #[serde(default)]
    pub dry_run: bool,
    /// The developer confirmed removing a pack that registered projects lock assets of.
    #[serde(default)]
    pub confirm_projects: bool,
}

/// A registered project that locks assets of the pack.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct ProjectUse {
    pub path: String,
    pub assets: usize,
}

/// Another pack's `kits.yaml` or `tags.yaml` that names assets of the pack.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct PackReference {
    pub pack: String,
    pub file: String,
    pub ids: usize,
}

/// `remove_pack` result (§19.27.1).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct RemovePackReport {
    pub pack: String,
    pub title: String,
    pub release: String,
    /// Active assets.
    pub assets: usize,
    pub tombstoned: usize,
    /// The pack folder recorded on this machine, if any (forgotten on removal).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root: Option<String>,
    pub projects: Vec<ProjectUse>,
    pub references: Vec<PackReference>,
    /// Staged updates of the pack (kept; they cannot be applied while it is removed).
    pub staged: Vec<String>,
    /// The removal was applied.
    pub removed: bool,
    pub warnings: Vec<String>,
}

/// `restore_pack` arguments (§19.27.1).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct RestorePackRequest {
    pub pack: String,
    /// Folder to check and record, as `pack locate` does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct RestorePackResult {
    pub pack: String,
    /// The folder was checked and recorded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root: Option<String>,
    pub warnings: Vec<String>,
}

/// `edit_pack` arguments (§19.27.1, §19.27.2). `Some("")` clears a text field.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct EditPackRequest {
    pub pack: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub publisher: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub homepage: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rules: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub own: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct EditPackResult {
    pub pack: String,
    pub changed: bool,
    pub warnings: Vec<String>,
}

/// A removed pack, for the Packs dialog's "Removed packs" section.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct RemovedPack {
    pub pack: String,
    pub title: String,
    /// `YYYY-MM-DD`
    pub removed: String,
    pub release: String,
    pub assets: usize,
}

// ------------------------------------------------------------------------------- helpers

fn pack_id(pack: &str) -> Result<PackId, CatalogError> {
    pack.trim().parse().map_err(|_| {
        CatalogError::Invalid(format!(
            "pack {:?}: use 2-48 characters of a-z, 0-9 and -",
            pack.chars().take(64).collect::<String>()
        ))
    })
}

fn pack_dir(catalog: &Path, pack: &PackId) -> PathBuf {
    build::packs_dir(catalog).join(pack.as_str())
}

/// The pack's `pack.yaml`, or `NotFound` when the catalog has no such pack.
fn load_yaml(catalog: &Path, pack: &PackId) -> Result<(PathBuf, PackYaml), CatalogError> {
    let path = PackYaml::path_in(catalog, pack);
    if !path.is_file() {
        return Err(CatalogError::NotFound(format!(
            "no pack {pack} in the catalog"
        )));
    }
    let y = PackYaml::load(&path).map_err(map_data)?;
    Ok((path, y))
}

fn today(clock: &dyn Clock) -> String {
    clock.now_utc().chars().take(10).collect()
}

fn ledger_of(catalog: &Path, pack: &PackId) -> Result<Option<Ledger>, CatalogError> {
    let path = pack_dir(catalog, pack).join(LEDGER_NAME);
    Ok(Ledger::read_snapshot_opt(&path)
        .map_err(map_data)?
        .map(|s| s.ledger))
}

fn sync(catalog: &Path, cfg: &Config, warnings: &mut Vec<String>) {
    let roots = Roots::load(&cfg.roots).unwrap_or_else(|_| Roots::from_map([]));
    if let Err(e) = crate::reader::sync_index(catalog, cfg, roots) {
        warnings.push(format!(
            "the index sync failed: {e}; run 'assetarium-cli scan'"
        ));
    }
}

fn uncommitted(pack: &PackId) -> String {
    format!("the catalog has an uncommitted change (packs/{pack}/pack.yaml); commit it with git")
}

/// The message for a pack that was removed (§19.27.1).
pub fn removed_message(pack: &str, date: Option<&str>) -> String {
    format!(
        "pack {pack} was removed{}; restore it with 'assetarium-cli pack restore {pack}' or choose another pack ID",
        date.map(|d| format!(" on {d}")).unwrap_or_default()
    )
}

/// Refuse to work on a removed pack (`pack add` of its slug, `pack update`, licence changes).
pub fn refuse_removed(cfg: &Config, pack: &PackId) -> Result<(), CatalogError> {
    let catalog = cfg.catalog()?;
    let path = PackYaml::path_in(catalog, pack);
    if !path.is_file() {
        return Ok(());
    }
    match PackYaml::load(&path) {
        Ok(y) if y.is_removed() => Err(CatalogError::Invalid(removed_message(
            pack.as_str(),
            y.removed.as_deref(),
        ))),
        _ => Ok(()),
    }
}

// ------------------------------------------------------------------------------- remove

/// Remove a pack from viewing and indexing and forget its folder; delete nothing (§19.27.1).
pub fn remove_pack(
    cfg: &Config,
    req: &RemovePackRequest,
    clock: &dyn Clock,
) -> Result<RemovePackReport, CatalogError> {
    let catalog = cfg.catalog()?.to_path_buf();
    let pack = pack_id(&req.pack)?;
    let (yaml_path, y) = load_yaml(&catalog, &pack)?;
    if y.is_removed() {
        return Err(CatalogError::Invalid(format!(
            "pack {pack} is already removed{}",
            y.removed
                .as_deref()
                .map(|d| format!(" (on {d})"))
                .unwrap_or_default()
        )));
    }
    let ledger = ledger_of(&catalog, &pack)?;
    let ids: Vec<String> = ledger
        .as_ref()
        .map(|l| l.entries.iter().map(|e| e.id.to_string()).collect())
        .unwrap_or_default();
    let roots = Roots::load(&cfg.roots).unwrap_or_else(|_| Roots::from_map([]));
    let mut report = RemovePackReport {
        pack: pack.to_string(),
        title: y.title.clone().unwrap_or_else(|| pack.to_string()),
        release: ledger
            .as_ref()
            .map(|l| l.header.release.to_string())
            .unwrap_or_default(),
        assets: ledger.as_ref().map_or(0, |l| l.header.active),
        tombstoned: ledger.as_ref().map_or(0, |l| l.header.tombstoned),
        root: roots.configured(&pack).map(paths::display_path),
        projects: project_uses(cfg, &pack),
        references: references_from_other_packs(&catalog, &pack, &ids),
        staged: staged_versions(cfg, &pack),
        removed: false,
        warnings: Vec::new(),
    };
    if !report.staged.is_empty() {
        report.warnings.push(format!(
            "staged update(s) {} are kept but cannot be applied while the pack is removed",
            report.staged.join(", ")
        ));
    }
    if req.dry_run {
        return Ok(report);
    }
    if !report.projects.is_empty() && !req.confirm_projects {
        let names: Vec<&str> = report.projects.iter().map(|p| p.path.as_str()).collect();
        return Err(CatalogError::Invalid(format!(
            "registered project(s) lock assets of pack {pack}: {}; confirm the removal to go on (their assets will be reported as belonging to a removed pack)",
            names.join(", ")
        )));
    }

    let lock = CatalogLock::acquire_default(&catalog).map_err(map_core)?;
    let date = today(clock);
    let d = date.clone();
    PackYaml::update(&yaml_path, move |p| {
        p.status = Some(PackStatus::Removed);
        p.removed = Some(d);
    })
    .map_err(map_core)?;
    drop(lock);
    // Machine-local: forget the folder (Eric: "forgets about that folder").
    if let Err(e) = paths::clear_root(&cfg.roots, &pack) {
        report.warnings.push(format!(
            "the pack's folder could not be forgotten in roots.toml: {e}"
        ));
    }
    sync(&catalog, cfg, &mut report.warnings);
    report.removed = true;
    report.warnings.push(uncommitted(&pack));
    Ok(report)
}

/// Registered projects whose `assets.lock` names assets of `pack`.
fn project_uses(cfg: &Config, pack: &PackId) -> Vec<ProjectUse> {
    let Ok(projects) = ProjectsToml::load(&projects_path(cfg)) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for p in &projects.projects {
        let dir = Path::new(&p.path);
        let Ok((lock, _)) = LockFile::read(&dir.join(LOCK_FILE)) else {
            continue;
        };
        let n = lock
            .assets
            .iter()
            .filter(|a| a.pack == pack.as_str())
            .count();
        if n > 0 {
            out.push(ProjectUse {
                path: p.path.clone(),
                assets: n,
            });
        }
    }
    out
}

/// Other packs' `kits.yaml` and `tags.yaml` that name any of `ids` (a text scan: IDs are unique
/// tokens, so a mention is a reference).
fn references_from_other_packs(
    catalog: &Path,
    pack: &PackId,
    ids: &[String],
) -> Vec<PackReference> {
    if ids.is_empty() {
        return Vec::new();
    }
    let set: std::collections::HashSet<&str> = ids.iter().map(String::as_str).collect();
    let mut out = Vec::new();
    let Ok(slugs) = build::list_all_pack_slugs(catalog) else {
        return out;
    };
    for slug in slugs.iter().filter(|s| s.as_str() != pack.as_str()) {
        for file in ["kits.yaml", "tags.yaml"] {
            let path = build::packs_dir(catalog).join(slug).join(file);
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            let n = text
                .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .filter(|w| set.contains(w))
                .collect::<std::collections::BTreeSet<_>>()
                .len();
            if n > 0 {
                out.push(PackReference {
                    pack: slug.clone(),
                    file: file.to_owned(),
                    ids: n,
                });
            }
        }
    }
    out
}

fn staged_versions(cfg: &Config, pack: &PackId) -> Vec<String> {
    let dir = crate::update::stage::staging_root(cfg).join(pack.as_str());
    let Ok(rd) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut v: Vec<String> = rd
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_str()?.to_owned();
            name.parse::<ReleaseVersion>().ok()?;
            e.path()
                .join(crate::update::stage::STAGED_REPORT)
                .is_file()
                .then_some(name)
        })
        .collect();
    v.sort();
    v
}

// ------------------------------------------------------------------------------- restore

/// Clear the removal and, with a folder, check and record it like `pack locate` (§19.27.1).
pub fn restore_pack(
    cfg: &Config,
    req: &RestorePackRequest,
) -> Result<RestorePackResult, CatalogError> {
    let catalog = cfg.catalog()?.to_path_buf();
    let pack = pack_id(&req.pack)?;
    let (yaml_path, y) = load_yaml(&catalog, &pack)?;
    if !y.is_removed() {
        return Err(CatalogError::Invalid(format!("pack {pack} is not removed")));
    }
    let lock = CatalogLock::acquire_default(&catalog).map_err(map_core)?;
    PackYaml::update(&yaml_path, |p| {
        p.status = None;
        p.removed = None;
    })
    .map_err(map_core)?;
    drop(lock);
    let mut out = RestorePackResult {
        pack: pack.to_string(),
        root: None,
        warnings: Vec::new(),
    };
    match req.root.as_deref().map(str::trim).filter(|r| !r.is_empty()) {
        Some(dir) => match crate::ingest::pack_locate(cfg, &pack, Path::new(dir)) {
            Ok(r) => out.root = Some(r.root),
            Err(e) => {
                out.warnings.push(format!(
                    "the pack is restored without a folder: {e}; point it at its folder with 'assetarium-cli pack locate {pack} <DIR>'"
                ));
                sync(&catalog, cfg, &mut out.warnings);
            }
        },
        None => sync(&catalog, cfg, &mut out.warnings),
    }
    out.warnings.push(uncommitted(&pack));
    Ok(out)
}

/// Removed packs, newest removal first (§19.27.1).
pub fn list_removed(cfg: &Config) -> Result<Vec<RemovedPack>, CatalogError> {
    let catalog = cfg.catalog()?.to_path_buf();
    let mut out = Vec::new();
    for slug in build::list_all_pack_slugs(&catalog).map_err(map_data)? {
        let Ok(pack) = slug.parse::<PackId>() else {
            continue;
        };
        let Ok((_, y)) = load_yaml(&catalog, &pack) else {
            continue;
        };
        if !y.is_removed() {
            continue;
        }
        let ledger = ledger_of(&catalog, &pack).ok().flatten();
        out.push(RemovedPack {
            title: y.title.clone().unwrap_or_else(|| slug.clone()),
            removed: y.removed.clone().unwrap_or_default(),
            release: ledger
                .as_ref()
                .map(|l| l.header.release.to_string())
                .unwrap_or_default(),
            assets: ledger.as_ref().map_or(0, |l| l.header.active),
            pack: slug,
        });
    }
    out.sort_by(|a, b| b.removed.cmp(&a.removed).then_with(|| a.pack.cmp(&b.pack)));
    Ok(out)
}

/// The removed pack whose ledger holds `id`, with the removal date (§19.27.1 lookups).
pub fn removed_pack_of(catalog: &Path, id: &str) -> Option<(String, Option<String>)> {
    let slugs = build::list_all_pack_slugs(catalog).ok()?;
    for slug in slugs {
        let pack: PackId = slug.parse().ok()?;
        let Ok((_, y)) = load_yaml(catalog, &pack) else {
            continue;
        };
        if !y.is_removed() {
            continue;
        }
        let Ok(Some(l)) = ledger_of(catalog, &pack) else {
            continue;
        };
        if l.entries.iter().any(|e| e.id.as_str() == id) {
            return Some((slug, y.removed.clone()));
        }
    }
    None
}

/// `NotFound` text for an asset of a removed pack (§19.27.1).
pub fn removed_asset_message(id: &str, pack: &str, date: Option<&str>) -> String {
    format!(
        "asset {id} belongs to pack {pack}, removed{}; restore the pack with 'assetarium-cli pack restore {pack}'",
        date.map(|d| format!(" on {d}")).unwrap_or_default()
    )
}

// ------------------------------------------------------------------------------- edit

/// Change a pack's description, rules or own flag (§19.27.1, §19.27.2).
pub fn edit_pack(cfg: &Config, req: &EditPackRequest) -> Result<EditPackResult, CatalogError> {
    let catalog = cfg.catalog()?.to_path_buf();
    let pack = pack_id(&req.pack)?;
    let (yaml_path, y) = load_yaml(&catalog, &pack)?;
    let text = |v: &Option<String>,
                max: usize,
                what: &str|
     -> Result<Option<Option<String>>, CatalogError> {
        match v {
            None => Ok(None),
            Some(s) => {
                let t = s.trim();
                if t.chars().count() > max || t.chars().any(char::is_control) {
                    return Err(CatalogError::Invalid(format!(
                        "{what}: at most {max} characters, no control characters"
                    )));
                }
                Ok(Some((!t.is_empty()).then(|| t.to_owned())))
            }
        }
    };
    let title = text(&req.title, 200, "title")?;
    let publisher = text(&req.publisher, 200, "publisher")?;
    let homepage = text(&req.homepage, 500, "homepage")?;
    if let Some(Some(h)) = &homepage {
        if !(h.starts_with("https://") || h.starts_with("http://")) {
            return Err(CatalogError::Invalid(
                "homepage: use an http:// or https:// address".to_owned(),
            ));
        }
    }
    let rules = text(&req.rules, 64, "rules")?;
    if let Some(Some(r)) = &rules {
        if asset_core::rules::RulePacks::embedded().get(r).is_none() {
            return Err(CatalogError::Invalid(format!(
                "unknown rule pack {r:?} (built in: default, kaykit, kenney, limezu)"
            )));
        }
    }
    let mut warnings = Vec::new();
    let rules_changed = rules.as_ref().is_some_and(|r| *r != y.rules);
    let lock = CatalogLock::acquire_default(&catalog).map_err(map_core)?;
    let own = req.own;
    let changed = PackYaml::update(&yaml_path, move |p| {
        if let Some(v) = title {
            p.title = v;
        }
        if let Some(v) = publisher {
            p.publisher = v;
        }
        if let Some(v) = homepage {
            p.homepage = v;
        }
        if let Some(v) = rules {
            p.rules = v;
        }
        if let Some(v) = own {
            p.own = v;
        }
    })
    .map_err(map_core)?;
    drop(lock);
    let changed = changed.is_changed();
    if changed {
        sync(&catalog, cfg, &mut warnings);
        if rules_changed {
            warnings.push(format!(
                "grouping changes only when you run 'assetarium-cli pack regroup {pack}'"
            ));
        }
        warnings.push(uncommitted(&pack));
    }
    Ok(EditPackResult {
        pack: pack.to_string(),
        changed,
        warnings,
    })
}

// ------------------------------------------------------------------------------- releases

/// The release to add or stage (§19.27.4): the typed version, or the key of a release without a
/// version (`0+YYYYMMDD[.N]`). Returns the explicit `seq` the key needs when it does not sort
/// after the committed release (a key after a real version).
pub fn release_for(
    cfg: &Config,
    pack: &PackId,
    typed: Option<&str>,
    clock: &dyn Clock,
) -> Result<(ReleaseVersion, Option<u64>), CatalogError> {
    if let Some(t) = typed.map(str::trim).filter(|t| !t.is_empty()) {
        let v: ReleaseVersion = t.parse().map_err(map_core)?;
        if v.is_unversioned() {
            return Err(CatalogError::Invalid(format!(
                "version {t:?} has the form reserved for releases without a version; leave the version empty instead"
            )));
        }
        return Ok((v, None));
    }
    let catalog = cfg.catalog()?.to_path_buf();
    let dir = pack_dir(&catalog, pack);
    let ledger = ledger_of(&catalog, pack)?;
    let manifests: BTreeMap<String, ()> = std::fs::read_dir(dir.join("releases"))
        .map(|rd| {
            rd.flatten()
                .filter_map(|e| {
                    let n = e.file_name().to_str()?.to_owned();
                    Some((n.strip_suffix(MANIFEST_SUFFIX)?.to_owned(), ()))
                })
                .collect()
        })
        .unwrap_or_default();
    // An interrupted first add (no ledger yet) resumes under the key it started with.
    if ledger.is_none() {
        if let Some(k) = manifests
            .keys()
            .filter(|k| asset_core::types::is_unversioned_key(k))
            .max_by(|a, b| crate::update::stage::compare_versions(a, b))
        {
            return Ok((k.parse().map_err(map_core)?, None));
        }
    }
    let staged = staged_versions(cfg, pack);
    let key = ReleaseVersion::unversioned(&clock.now_utc(), |k| {
        manifests.contains_key(k) || staged.iter().any(|s| s == k)
    })
    .map_err(map_core)?;
    let seq = match &ledger {
        Some(l)
            if crate::update::stage::compare_versions(key.as_str(), l.header.release.as_str())
                != std::cmp::Ordering::Greater =>
        {
            Some(u64::from(l.header.seq) + 1)
        }
        _ => None,
    };
    Ok((key, seq))
}

/// How a release is shown (§19.27.4); re-exported for the surfaces.
pub fn label(release: &str) -> String {
    release_label(release)
}
