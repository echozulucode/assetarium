//! Authored overlays: `tags.yaml` (§4.5) and `kits.yaml` (§4.6, extended in §19.4.7), written only
//! through `yamlio` under the catalog lock with compare-then-rename (§4.0, §4.9). Owner: WP-51.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::lock::{CatalogLock, DEFAULT_WAIT};
use crate::search::lists::{FacetType, Taxonomy};
use crate::types::AssetId;
use crate::yamlio::{self, Changed};
use crate::CoreError;
use serde_json::{json, Map, Value};

/// Environment override of the catalog-lock wait in milliseconds (tests; default 10 s, §4.0).
/// The same variable `asset_catalog` honours.
const ENV_LOCK_WAIT_MS: &str = "ASSETARIUM_LOCK_WAIT_MS";

/// The catalog lock, waiting `ASSETARIUM_LOCK_WAIT_MS` (default 10 s) before `Locked` (WP-55).
fn lock_catalog(catalog: &Path) -> Result<CatalogLock, CoreError> {
    let wait = std::env::var(ENV_LOCK_WAIT_MS)
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .map_or(DEFAULT_WAIT, std::time::Duration::from_millis);
    CatalogLock::acquire(catalog, wait)
}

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

const TAGS_FILE: &str = "tags.yaml";
const KITS_FILE: &str = "kits.yaml";
const MAX_TAG_LEN: usize = 64;

#[derive(Default, Deserialize)]
#[serde(default)]
struct RawOverrides {
    assets: BTreeMap<String, Override>,
}

/// Iconarium-style tag normalization: lower case, runs of anything but `a-z0-9` become one `-`,
/// no leading or trailing `-`, at most 64 characters. `None` when nothing is left.
pub(crate) fn normalize_tag(raw: &str) -> Option<String> {
    let mut out = String::new();
    let mut dash = false;
    for c in raw.trim().to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            if dash && !out.is_empty() {
                out.push('-');
            }
            dash = false;
            out.push(c);
        } else {
            dash = true;
        }
    }
    out.truncate(MAX_TAG_LEN);
    let out = out.trim_end_matches('-').to_owned();
    (!out.is_empty()).then_some(out)
}

/// A facet value is acceptable under the taxonomy (`colorN` stands for `color1`, ...).
pub(crate) fn facet_value_ok(t: &Taxonomy, name: &str, value: &str) -> bool {
    let Some(f) = t.facets.iter().find(|f| f.name == name) else {
        return false;
    };
    match f.ty {
        FacetType::Enum => super::schema::facet_value_in(&f.values, value),
        FacetType::Integer => value.parse::<u32>().is_ok(),
        FacetType::Bool => value == "true" || value == "false",
        FacetType::Free => !value.is_empty() && value.chars().count() <= 64,
    }
}

/// Read `packs/<pack>/tags.yaml` (empty map when absent).
pub fn read_overrides(pack_dir: &Path) -> Result<BTreeMap<String, Override>, CoreError> {
    let path = pack_dir.join(TAGS_FILE);
    if !path.is_file() {
        return Ok(BTreeMap::new());
    }
    let raw: RawOverrides = yamlio::load_yaml(&path)?;
    Ok(raw.assets)
}

fn validate_edits(taxonomy: &Taxonomy, edits: &[TagEdit]) -> Result<(), CoreError> {
    for e in edits {
        e.asset.parse::<AssetId>().map_err(|_| {
            CoreError::invalid(format!(
                "not an asset ID: {:?}",
                e.asset.chars().take(40).collect::<String>()
            ))
        })?;
        for t in e.add.iter().chain(&e.remove) {
            if normalize_tag(t).is_none() {
                return Err(CoreError::invalid(format!("empty or invalid tag {t:?}")));
            }
        }
        if let Some(k) = &e.kind {
            if !taxonomy.kinds.iter().any(|x| &x.name == k) {
                return Err(CoreError::invalid(format!("{k:?} is not a taxonomy kind")));
            }
        }
        if let Some(c) = &e.category {
            if !taxonomy.categories.iter().any(|x| &x.name == c) {
                return Err(CoreError::invalid(format!(
                    "{c:?} is not a taxonomy category"
                )));
            }
        }
        for (n, v) in &e.facets {
            if let Some(v) = v {
                if !facet_value_ok(taxonomy, n, v) {
                    return Err(CoreError::invalid(format!(
                        "facet {n}={v:?} is not in the taxonomy"
                    )));
                }
            } else if !taxonomy.facets.iter().any(|f| &f.name == n) {
                return Err(CoreError::invalid(format!("unknown facet {n:?}")));
            }
        }
        if e.note.as_ref().is_some_and(|n| n.chars().count() > 1000) {
            return Err(CoreError::invalid("note longer than 1000 characters"));
        }
    }
    Ok(())
}

fn str_list(v: Option<&Value>) -> Vec<String> {
    v.and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

fn set_list(obj: &mut Map<String, Value>, key: &str, mut list: Vec<String>) {
    list.sort();
    list.dedup();
    if list.is_empty() {
        obj.remove(key);
    } else {
        obj.insert(key.to_owned(), json!(list));
    }
}

fn apply_one(entry: &mut Map<String, Value>, e: &TagEdit, today: &str) {
    let mut tags = match entry.remove("tags") {
        Some(Value::Object(m)) => m,
        _ => Map::new(),
    };
    let mut add = str_list(tags.get("add"));
    let mut remove = str_list(tags.get("remove"));
    for t in e.add.iter().filter_map(|t| normalize_tag(t)) {
        remove.retain(|x| *x != t);
        add.push(t);
    }
    for t in e.remove.iter().filter_map(|t| normalize_tag(t)) {
        if add.contains(&t) {
            // The overlay itself added it: cancel the add instead of recording a removal.
            add.retain(|x| *x != t);
        } else if !remove.contains(&t) {
            remove.push(t);
        }
    }
    set_list(&mut tags, "add", add);
    set_list(&mut tags, "remove", remove);
    if !tags.is_empty() {
        entry.insert("tags".into(), Value::Object(tags));
    }
    if let Some(k) = &e.kind {
        entry.insert("kind".into(), json!(k));
    }
    if let Some(c) = &e.category {
        entry.insert("category".into(), json!(c));
    }
    if !e.facets.is_empty() {
        let mut f = match entry.remove("facets") {
            Some(Value::Object(m)) => m,
            _ => Map::new(),
        };
        for (n, v) in &e.facets {
            match v {
                Some(v) => {
                    f.insert(n.clone(), json!(v));
                }
                None => {
                    f.remove(n);
                }
            }
        }
        if !f.is_empty() {
            entry.insert("facets".into(), Value::Object(f));
        }
    }
    if let Some(n) = &e.note {
        if n.is_empty() {
            entry.remove("note");
        } else {
            entry.insert("note".into(), json!(n));
        }
    }
    if e.reviewed {
        entry.insert("reviewed".into(), json!(today));
    }
}

/// Create `{assetarium: 1, <key>: {}}` when the file is absent; `true` when it was created.
fn ensure_file(path: &Path, key: &str) -> Result<bool, CoreError> {
    if path.exists() {
        return Ok(false);
    }
    yamlio::create_yaml(path, &json!({ "assetarium": 1, key: {} }))?;
    Ok(true)
}

fn pack_dir_of(catalog: &Path, pack: &str) -> Result<std::path::PathBuf, CoreError> {
    let dir = catalog.join("packs").join(pack);
    if pack.is_empty() || pack.contains(['/', '\\']) || !dir.is_dir() {
        return Err(CoreError::invalid(format!(
            "no pack folder for {:?}",
            pack.chars().take(64).collect::<String>()
        )));
    }
    Ok(dir)
}

/// Apply edits to `packs/<pack>/tags.yaml`. Adding a tag that is in `remove` moves it to `add`
/// and vice versa; an entry that ends empty is dropped. Takes the catalog lock itself.
pub fn apply_edits(
    catalog: &Path,
    pack: &str,
    edits: &[TagEdit],
    clock: &dyn crate::clock::Clock,
) -> Result<Changed, CoreError> {
    apply_edits_hooked(catalog, pack, edits, clock, || {})
}

/// [`apply_edits`] with a hook that runs between the read and the compare-then-rename (tests
/// use it to simulate a concurrent editor).
pub(crate) fn apply_edits_hooked(
    catalog: &Path,
    pack: &str,
    edits: &[TagEdit],
    clock: &dyn crate::clock::Clock,
    between: impl FnOnce(),
) -> Result<Changed, CoreError> {
    let taxonomy = Taxonomy::load(catalog);
    validate_edits(&taxonomy, edits)?;
    let dir = pack_dir_of(catalog, pack)?;
    if edits.is_empty() {
        return Ok(Changed {
            written: false,
            backed_up: false,
        });
    }
    let _lock = lock_catalog(catalog)?;
    apply_locked(&dir, edits, clock, between)
}

/// Edits for several packs under ONE catalog lock, all or nothing (WP-55 L5): everything is
/// validated first; when a later pack fails, the `tags.yaml` files already written are put back
/// as they were. Returns the packs whose file was written.
pub fn apply_edits_multi(
    catalog: &Path,
    by_pack: &BTreeMap<String, Vec<TagEdit>>,
    clock: &dyn crate::clock::Clock,
) -> Result<BTreeMap<String, Changed>, CoreError> {
    let taxonomy = Taxonomy::load(catalog);
    let mut dirs = Vec::new();
    for (pack, edits) in by_pack {
        validate_edits(&taxonomy, edits)?;
        dirs.push((pack, pack_dir_of(catalog, pack)?, edits));
    }
    let _lock = lock_catalog(catalog)?;
    let mut undo: Vec<(std::path::PathBuf, Option<Vec<u8>>)> = Vec::new();
    let mut out = BTreeMap::new();
    for (pack, dir, edits) in dirs {
        if edits.is_empty() {
            continue;
        }
        let path = dir.join(TAGS_FILE);
        undo.push((path.clone(), std::fs::read(&path).ok()));
        match apply_locked(&dir, edits, clock, || {}) {
            Ok(ch) => {
                out.insert(pack.clone(), ch);
            }
            Err(e) => {
                for (path, old) in undo.iter().rev() {
                    let _ = match old {
                        Some(b) => crate::lock::atomic_write(path, b),
                        None => std::fs::remove_file(path).map_err(CoreError::from),
                    };
                }
                return Err(e);
            }
        }
    }
    Ok(out)
}

/// The write itself; the caller holds the catalog lock.
fn apply_locked(
    dir: &Path,
    edits: &[TagEdit],
    clock: &dyn crate::clock::Clock,
    between: impl FnOnce(),
) -> Result<Changed, CoreError> {
    let path = dir.join(TAGS_FILE);
    let created = ensure_file(&path, "assets")?;
    let now = clock.now_utc();
    let today = now.get(..10).unwrap_or(&now).to_owned();
    let mut between = Some(between);
    let ch = yamlio::update_yaml_value(&path, |v| {
        if let Some(b) = between.take() {
            b();
        }
        let Value::Object(root) = v else { return };
        let assets = match root
            .entry("assets")
            .or_insert_with(|| Value::Object(Map::new()))
        {
            Value::Object(m) => m,
            other => {
                *other = Value::Object(Map::new());
                match other {
                    Value::Object(m) => m,
                    _ => unreachable!(),
                }
            }
        };
        for e in edits {
            let mut entry = match assets.remove(&e.asset) {
                Some(Value::Object(m)) => m,
                _ => Map::new(),
            };
            apply_one(&mut entry, e, &today);
            if !entry.is_empty() {
                assets.insert(e.asset.clone(), Value::Object(entry));
            }
        }
    })?;
    Ok(Changed {
        written: ch.written || created,
        backed_up: ch.backed_up,
    })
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
    for (k, def) in kits {
        if k.trim().is_empty() || k.chars().count() > 128 {
            return Err(CoreError::invalid("kit key is empty or too long"));
        }
        if def.members.iter().any(|m| m.id.is_empty()) {
            return Err(CoreError::invalid(format!(
                "kit {k:?} has a member without an id"
            )));
        }
    }
    let dir = pack_dir_of(catalog, pack)?;
    if kits.is_empty() {
        return Ok(Changed {
            written: false,
            backed_up: false,
        });
    }
    let _lock = lock_catalog(catalog)?;
    let path = dir.join(KITS_FILE);
    let created = ensure_file(&path, "kits")?;
    let ch = yamlio::update_yaml_value(&path, |v| {
        let Value::Object(root) = v else { return };
        let Value::Object(all) = root
            .entry("kits")
            .or_insert_with(|| Value::Object(Map::new()))
        else {
            return;
        };
        for (key, def) in kits {
            let new = serde_json::to_value(def).unwrap_or(Value::Null);
            match all.get_mut(key) {
                None => {
                    all.insert(key.clone(), new);
                }
                Some(Value::Object(old)) if replace => {
                    if let Value::Object(n) = new {
                        for (k, val) in n {
                            old.insert(k, val);
                        }
                    }
                }
                Some(_) => {}
            }
        }
    })?;
    Ok(Changed {
        written: ch.written || created,
        backed_up: ch.backed_up,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::FixedClock;
    use crate::error::GuardError;
    use std::time::Duration;

    const A: &str = "ast_7k3f9q2m";

    fn catalog() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("packs/p")).unwrap();
        d
    }

    fn edit(add: &[&str], remove: &[&str]) -> TagEdit {
        TagEdit {
            asset: A.into(),
            add: add.iter().map(|s| s.to_string()).collect(),
            remove: remove.iter().map(|s| s.to_string()).collect(),
            ..TagEdit::default()
        }
    }

    #[test]
    fn overlay_edits_hold_the_lock_and_refuse_a_concurrent_edit() {
        let d = catalog();
        let clock = FixedClock("2026-11-20T10:00:00Z".into());
        apply_edits(d.path(), "p", &[edit(&["banner"], &[])], &clock).unwrap();
        let path = d.path().join("packs/p/tags.yaml");
        let before = std::fs::read_to_string(&path).unwrap();

        // The lock is held while the edit runs.
        let mut saw_locked = false;
        apply_edits_hooked(d.path(), "p", &[edit(&["flag"], &[])], &clock, || {
            saw_locked = matches!(
                CatalogLock::acquire(d.path(), Duration::from_millis(60)),
                Err(CoreError::Guard(GuardError::Locked))
            );
        })
        .unwrap();
        assert!(saw_locked, "catalog lock must be held during the edit");

        // Another editor changes the file between the read and the rename.
        let e = apply_edits_hooked(d.path(), "p", &[edit(&["torch"], &[])], &clock, || {
            std::fs::write(&path, "assetarium: 1\nassets: {}\n# edited elsewhere\n").unwrap();
        })
        .unwrap_err();
        assert!(
            matches!(e, CoreError::Guard(GuardError::FileChanged(_))),
            "{e:?}"
        );
        assert!(std::fs::read_to_string(&path)
            .unwrap()
            .contains("edited elsewhere"));
        assert_ne!(before, std::fs::read_to_string(&path).unwrap());
    }
}
