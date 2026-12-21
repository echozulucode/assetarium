//! Managing packs: remove, re-add, edit, the developer's own packs, and release keys for
//! releases without a version. Owner: WP-78 (lead). Contract: implementation-plan §19.27.1,
//! §19.27.2, §19.27.4.
//!
//! Removing a pack deletes nothing (Eric, D1): `pack.yaml` records `status: removed`, the pack's
//! `roots.toml` entry is cleared and the index drops its rows. There is no restore step (Eric,
//! 2026-12-21 13:45): adding the pack's folder again under the same pack ID brings it back. The
//! ledger stays hidden in the catalog, so its IDs and handles stay reserved and a re-added pack
//! keeps them.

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
use crate::reader::{map_core, map_data};
use crate::CatalogError;

// ------------------------------------------------------------------------------------ DTOs

/// `remove_pack` arguments (§19.27.1).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct RemovePackRequest {
    pub pack: String,
}

/// `remove_pack` result (§19.27.1).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct RemovePackResult {
    pub pack: String,
    pub title: String,
    /// Active assets hidden by the removal.
    pub assets: usize,
    pub warnings: Vec<String>,
}

/// [`readd_pack`] result (§19.27.1): a removed pack brought back by adding it again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct ReaddPackResult {
    pub pack: String,
    pub title: String,
    pub assets: usize,
    /// The folder was checked against the pack's last release and recorded.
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

/// The message for a pack that was removed (§19.27.1).
pub fn removed_message(pack: &str, date: Option<&str>) -> String {
    format!(
        "pack {pack} was removed{}; add its folder again to bring it back ('assetarium-cli pack add {pack} --from <DIR>')",
        date.map(|d| format!(" on {d}")).unwrap_or_default()
    )
}

/// Whether the catalog holds `pack` as a removed pack (adding it again re-adds it).
pub fn is_removed(cfg: &Config, pack: &PackId) -> Result<bool, CatalogError> {
    let catalog = cfg.catalog()?;
    Ok(build::pack_removed(catalog, pack.as_str()))
}

/// Refuse to work on a removed pack (`pack update`, licence changes; `pack add` re-adds instead).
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

fn uncommitted(pack: &PackId) -> String {
    format!("the catalog has an uncommitted change (packs/{pack}/pack.yaml); commit it with git")
}

/// Staged updates of `pack` (their versions), so a new release key never takes one's name.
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

// ------------------------------------------------------------------------------- remove

/// Remove a pack from viewing and indexing and forget its folder; delete nothing (§19.27.1).
pub fn remove_pack(
    cfg: &Config,
    req: &RemovePackRequest,
    clock: &dyn Clock,
) -> Result<RemovePackResult, CatalogError> {
    let catalog = cfg.catalog()?.to_path_buf();
    let pack = pack_id(&req.pack)?;
    let (yaml_path, y) = load_yaml(&catalog, &pack)?;
    if y.is_removed() {
        return Err(CatalogError::Invalid(format!(
            "pack {pack} is already removed"
        )));
    }
    let ledger = ledger_of(&catalog, &pack)?;
    let mut out = RemovePackResult {
        pack: pack.to_string(),
        title: y.title.clone().unwrap_or_else(|| pack.to_string()),
        assets: ledger.as_ref().map_or(0, |l| l.header.active),
        warnings: Vec::new(),
    };
    let lock = CatalogLock::acquire_default(&catalog).map_err(map_core)?;
    let date = today(clock);
    PackYaml::update(&yaml_path, move |p| {
        p.status = Some(PackStatus::Removed);
        p.removed = Some(date);
    })
    .map_err(map_core)?;
    drop(lock);
    // Machine-local: forget the folder (Eric: "forgets about that folder").
    if let Err(e) = paths::clear_root(&cfg.roots, &pack) {
        out.warnings.push(format!(
            "the pack's folder could not be forgotten in roots.toml: {e}"
        ));
    }
    sync(&catalog, cfg, &mut out.warnings);
    Ok(out)
}

// ------------------------------------------------------------------------------- re-add

/// Bring a removed pack back (`pack add` of its pack ID, §19.27.1): clear the removal and, with a
/// folder, check it against the pack's last release and record it, as `pack locate` does. The
/// pack keeps its asset IDs, handles, tags and licence. A folder that does not match the last
/// release is not recorded: the pack comes back without a folder and a warning says to update it
/// from that folder.
pub fn readd_pack(
    cfg: &Config,
    pack: &PackId,
    from: Option<&Path>,
) -> Result<ReaddPackResult, CatalogError> {
    let catalog = cfg.catalog()?.to_path_buf();
    let (yaml_path, y) = load_yaml(&catalog, pack)?;
    if !y.is_removed() {
        return Err(CatalogError::Invalid(format!(
            "pack {pack} is already in this catalog; choose another pack ID or update it"
        )));
    }
    let lock = CatalogLock::acquire_default(&catalog).map_err(map_core)?;
    PackYaml::update(&yaml_path, |p| {
        p.status = None;
        p.removed = None;
    })
    .map_err(map_core)?;
    drop(lock);
    let ledger = ledger_of(&catalog, pack)?;
    let mut out = ReaddPackResult {
        pack: pack.to_string(),
        title: y.title.clone().unwrap_or_else(|| pack.to_string()),
        assets: ledger.as_ref().map_or(0, |l| l.header.active),
        root: None,
        warnings: Vec::new(),
    };
    match from {
        Some(dir) => match crate::ingest::pack_locate(cfg, pack, dir) {
            Ok(r) => out.root = Some(r.root),
            Err(e) => {
                out.warnings.push(format!(
                    "the folder does not match the pack's last release ({e}), so it was not recorded; bring in its files with 'assetarium-cli pack update {pack} --from <DIR>' (Packs → Update…)"
                ));
                sync(&catalog, cfg, &mut out.warnings);
            }
        },
        None => {
            out.warnings.push(format!(
                "it is back without a folder; point it at its folder with 'assetarium-cli pack locate {pack} <DIR>'"
            ));
            sync(&catalog, cfg, &mut out.warnings);
        }
    }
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
        "asset {id} belongs to pack {pack}, removed{}; add the pack's folder again to bring it back",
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
