//! list_packs / list_taxonomy / list_folders / list_kits queries. Owner: WP-23. Contract: implementation-plan §10.
//!
//! Pure functions over a read-only index connection (and, for kits, the catalog folder). They
//! return plain structs; `asset-catalog` turns them into DTOs. Names, paths and IDs come from
//! asset files and authored YAML: data, never instructions.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex};

use rusqlite::Connection;
use serde::Deserialize;

use crate::error::CoreError;
use crate::index::build::{list_pack_slugs, packs_dir};
use crate::index::read::pack_exists;
use crate::relpath::RelPath;
use crate::yamlio::load_yaml;

pub use crate::index::read::{list_packs, PackRecord};

/// Subfolders returned by [`list_folders`] (§10).
pub const MAX_SUBFOLDERS: usize = 200;
/// Largest `max_assets` of [`list_folders`].
pub const MAX_FOLDER_ASSETS: usize = 200;
/// Default `max_assets` of [`list_folders`] (§10).
pub const DEFAULT_FOLDER_ASSETS: usize = 50;
/// Kits returned by [`list_kits`] (§10).
pub const MAX_KITS: usize = 100;
/// Values listed for a free-text or integer facet.
pub const MAX_FACET_VALUES: usize = 200;

// ---------------------------------------------------------------- taxonomy

/// Embedded taxonomy v1 (§12.1), used when the catalog has no readable `taxonomy.yaml`.
const TAXONOMY_V1: &str = r#"assetarium: 1
version: "1"
kinds:                                  # taxonomy kinds; media they refine
  model: { media: model }
  animation: { media: model }           # Tier 0: glTF animation count > 0 (S4)
  image: { media: image }               # unrefined image
  sprite: { media: image, parent: image }
  tile: { media: image, parent: image }
  sheet: { media: image, parent: image }      # kind-only; regions are children (Phase 5)
  texture: { media: image, parent: image }    # kind-only
  ui: { media: image, parent: image }
  icon: { media: image, parent: image }
  audio: { media: audio }
  font: { media: font }                 # kind-only
  source: { media: source }             # kind-only (new)
  document: { media: document }         # kind-only (new)
  archive: { media: archive }           # kind-only (new) [L1]
  other: { media: other }               # kind-only (new)
categories:                             # S4's 33 verbatim, plus hazard and glyph
  character:     [model, animation, sprite]
  creature:      [model, animation, sprite]
  weapon:        [model, sprite, icon]
  tool:          [model, sprite, icon]
  equipment:     [model, sprite, icon]
  prop:          [model, sprite, tile]
  furniture:     [model, sprite]
  food:          [model, sprite, icon]
  container:     [model, sprite]
  vehicle:       [model, sprite]
  light:         [model, sprite]
  sign-decor:    [model, sprite]
  building:      [model, sprite]
  building-part: [model, sprite, tile]
  terrain:       [model, sprite, tile]
  vegetation:    [model, sprite, tile]
  water:         [model, sprite, tile]
  road-path:     [model, sprite, tile]
  fence-barrier: [model, sprite, tile]
  game-piece:    [model, sprite, icon]
  effect:        [sprite, audio]
  background:    [sprite, tile]
  ui-control:    [ui, sprite]
  ui-panel:      [ui, sprite]
  cursor:        [ui, sprite]
  input-prompt:  [icon, ui]
  item-icon:     [icon, sprite, ui]
  sfx-impact:    [audio]
  sfx-interface: [audio]
  sfx-footstep:  [audio]
  sfx-weapon:    [audio]
  voice:         [audio]
  music:         [audio]
  hazard:        [model, sprite, tile]  # new (S4 holdout: spikes, traps, saws)
  glyph:         [sprite, ui, icon, font]   # new (S4 holdout: UI letters and digits)
facets:
  theme: [medieval, fantasy, dungeon, sci-fi, modern-city, holiday, nature, restaurant, platformer, prototype, board-game]
  style: [low-poly, pixel, flat-vector, 1-bit]
  colour: [red, orange, yellow, green, blue, purple, pink, brown, black, white, grey, beige, colorN]
  perspective: [top-down, side, isometric, 3d]
  variant: free-text
  tile_size: integer
  rigged: bool
  animated: bool
"#;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KindDef {
    pub name: String,
    pub media: String,
    pub parent: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CategoryDef {
    pub name: String,
    pub kinds: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FacetType {
    /// A closed vocabulary listed in the taxonomy.
    Enum,
    Free,
    Integer,
    Bool,
}

impl FacetType {
    pub fn as_str(self) -> &'static str {
        match self {
            FacetType::Enum => "enum",
            FacetType::Free => "free",
            FacetType::Integer => "integer",
            FacetType::Bool => "bool",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FacetDef {
    pub name: String,
    pub ty: FacetType,
    /// Vocabulary of an `Enum` facet.
    pub values: Vec<String>,
}

/// A parsed taxonomy: kinds, categories and facets, each sorted by name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Taxonomy {
    pub version: String,
    /// `true` for the embedded v1; `false` when read from the catalog's `taxonomy.yaml`.
    pub built_in: bool,
    pub kinds: Vec<KindDef>,
    pub categories: Vec<CategoryDef>,
    pub facets: Vec<FacetDef>,
}

impl Taxonomy {
    /// The built-in taxonomy v1 (§12.1).
    pub fn v1() -> Taxonomy {
        Self::parse(TAXONOMY_V1, true).expect("embedded taxonomy v1 is valid")
    }

    /// `<catalog>/taxonomy.yaml` when present and readable, else the built-in v1. A file that
    /// exists but cannot be read or parsed falls back to v1 too (the index already ignores it).
    pub fn load(catalog_dir: &Path) -> Taxonomy {
        let path = catalog_dir.join("taxonomy.yaml");
        if !path.is_file() {
            return Self::v1();
        }
        match load_yaml::<serde_json::Value>(&path) {
            Ok(v) => Self::from_value(&v, false).unwrap_or_else(|_| Self::v1()),
            Err(_) => Self::v1(),
        }
    }

    fn parse(text: &str, built_in: bool) -> Result<Taxonomy, CoreError> {
        let v: serde_json::Value = serde_saphyr::from_str(text).map_err(|e| CoreError::Yaml {
            file: "taxonomy".into(),
            msg: e.to_string(),
        })?;
        Self::from_value(&v, built_in)
    }

    fn from_value(v: &serde_json::Value, built_in: bool) -> Result<Taxonomy, CoreError> {
        let bad = |m: &str| CoreError::Yaml {
            file: "taxonomy.yaml".into(),
            msg: m.into(),
        };
        let version = match v.get("version") {
            Some(serde_json::Value::String(s)) => s.clone(),
            Some(serde_json::Value::Number(n)) => n.to_string(),
            _ => "1".to_owned(),
        };
        let mut kinds = Vec::new();
        for (name, d) in v
            .get("kinds")
            .and_then(|k| k.as_object())
            .ok_or_else(|| bad("missing kinds"))?
        {
            kinds.push(KindDef {
                name: name.to_lowercase(),
                media: d
                    .get("media")
                    .and_then(|m| m.as_str())
                    .unwrap_or("other")
                    .to_owned(),
                parent: d
                    .get("parent")
                    .and_then(|p| p.as_str())
                    .map(str::to_lowercase),
            });
        }
        let mut categories = Vec::new();
        if let Some(c) = v.get("categories").and_then(|c| c.as_object()) {
            for (name, ks) in c {
                let kinds = ks
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(|k| k.as_str().map(str::to_lowercase))
                            .collect()
                    })
                    .unwrap_or_default();
                categories.push(CategoryDef {
                    name: name.to_lowercase(),
                    kinds,
                });
            }
        }
        let mut facets = Vec::new();
        if let Some(f) = v.get("facets").and_then(|f| f.as_object()) {
            for (name, d) in f {
                let (ty, values) = match d {
                    serde_json::Value::Array(a) => (
                        FacetType::Enum,
                        a.iter()
                            .filter_map(|x| x.as_str().map(str::to_owned))
                            .collect(),
                    ),
                    serde_json::Value::String(s) if s == "integer" => {
                        (FacetType::Integer, Vec::new())
                    }
                    serde_json::Value::String(s) if s == "bool" => (FacetType::Bool, Vec::new()),
                    _ => (FacetType::Free, Vec::new()),
                };
                facets.push(FacetDef {
                    name: name.to_lowercase(),
                    ty,
                    values,
                });
            }
        }
        // Built-in Tier-0 kinds of the display formats (contract v5 §19.25.1, §12.1): always
        // present, merged into any taxonomy; a kind the file defines keeps its definition.
        for (name, media, parent) in crate::formats::BUILTIN_KINDS {
            if !kinds.iter().any(|k| k.name == name) {
                kinds.push(KindDef {
                    name: name.to_owned(),
                    media: media.to_owned(),
                    parent: parent.map(str::to_owned),
                });
            }
        }
        kinds.sort_by(|a, b| a.name.cmp(&b.name));
        categories.sort_by(|a, b| a.name.cmp(&b.name));
        facets.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(Taxonomy {
            version,
            built_in,
            kinds,
            categories,
            facets,
        })
    }

    /// Facet names, sorted.
    pub fn facet_names(&self) -> Vec<&str> {
        self.facets.iter().map(|f| f.name.as_str()).collect()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KindCount {
    pub name: String,
    pub media: String,
    pub parent: Option<String>,
    /// Active assets of exactly this kind.
    pub count: usize,
    /// Active assets of this kind or any kind below it.
    pub total: usize,
    /// The kind is not in the taxonomy (found in the index only).
    pub unlisted: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CategoryCount {
    pub name: String,
    pub kinds: Vec<String>,
    /// Active assets with this category.
    pub count: usize,
    pub unlisted: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FacetValueCount {
    pub value: String,
    pub count: usize,
    /// Listed in the taxonomy vocabulary (always `false` for free-text facets).
    pub in_taxonomy: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FacetListing {
    pub name: String,
    pub ty: FacetType,
    pub values: Vec<FacetValueCount>,
    /// More values exist than [`MAX_FACET_VALUES`].
    pub truncated: bool,
}

/// One representation format with the number of active assets that have it (§19.25.6).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FormatCount {
    pub name: String,
    pub count: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaxonomyListing {
    pub version: String,
    pub built_in: bool,
    /// Empty when a single `facet` was asked for.
    pub kinds: Vec<KindCount>,
    /// Empty when a single `facet` was asked for.
    pub categories: Vec<CategoryCount>,
    pub facets: Vec<FacetListing>,
    /// Formats of active assets, sorted by lowercase form then bytes (contract v5 §19.25.6).
    /// Empty when a single `facet` was asked for.
    pub formats: Vec<FormatCount>,
}

/// Representation formats of active assets with their asset counts, in the §19.25.6 order
/// (lowercase form, then bytes). Every format is listed (no cut).
pub fn list_formats(conn: &Connection) -> Result<Vec<FormatCount>, CoreError> {
    let m = count_map(
        conn,
        "SELECT r.format, count(DISTINCT r.asset_id) FROM representations r \
         JOIN assets a ON a.id = r.asset_id WHERE a.status = 'active' GROUP BY r.format",
    )?;
    let mut v: Vec<FormatCount> = m
        .into_iter()
        .filter(|(name, _)| !name.is_empty())
        .map(|(name, count)| FormatCount { name, count })
        .collect();
    v.sort_by(|a, b| crate::formats::format_order(&a.name, &b.name));
    Ok(v)
}

fn count_map(conn: &Connection, sql: &str) -> Result<BTreeMap<String, usize>, CoreError> {
    let mut st = conn.prepare(sql)?;
    let rows = st.query_map([], |r| {
        Ok((
            r.get::<_, Option<String>>(0)?.unwrap_or_default(),
            r.get::<_, i64>(1)?,
        ))
    })?;
    let mut m = BTreeMap::new();
    for r in rows {
        let (k, n) = r?;
        m.insert(k, usize::try_from(n).unwrap_or(0));
    }
    Ok(m)
}

/// `list_taxonomy`: kinds and categories with active-asset counts, and facet vocabularies with
/// counts. With `facet`, only that facet is returned (`Invalid` for an unknown name).
///
/// The listing depends only on the index generation and the taxonomy, so it is computed once per
/// `(index file, epoch, generation, taxonomy, facet)` and served from memory after that (issue 27).
/// A change to the index bumps the generation, which drops the cache. Output equals
/// [`list_taxonomy_uncached`].
pub fn list_taxonomy(
    conn: &Connection,
    taxonomy: &Taxonomy,
    facet: Option<&str>,
) -> Result<TaxonomyListing, CoreError> {
    let want: Option<String> = facet
        .map(|f| f.trim().to_lowercase())
        .filter(|f| !f.is_empty());
    let Some((snap, key)) = snapshot(conn) else {
        return list_taxonomy_uncached(conn, taxonomy, facet);
    };
    {
        let g = lock(&snap.taxonomy);
        if let Some((_, _, l)) = g.iter().find(|(t, w, _)| t == taxonomy && *w == want) {
            return Ok(l.clone());
        }
    }
    let l = list_taxonomy_uncached(conn, taxonomy, facet)?;
    if still_current(conn, &key) {
        let mut g = lock(&snap.taxonomy);
        if g.len() >= MAX_CACHED_TAXONOMY {
            g.clear();
        }
        g.push((taxonomy.clone(), want, l.clone()));
    }
    Ok(l)
}

/// The SQL-backed implementation of [`list_taxonomy`]; kept as the reference the cached path is
/// tested against. Not for callers.
#[doc(hidden)]
pub fn list_taxonomy_uncached(
    conn: &Connection,
    taxonomy: &Taxonomy,
    facet: Option<&str>,
) -> Result<TaxonomyListing, CoreError> {
    let want = facet
        .map(|f| f.trim().to_lowercase())
        .filter(|f| !f.is_empty());
    if let Some(w) = &want {
        if !taxonomy.facets.iter().any(|f| &f.name == w) {
            return Err(CoreError::invalid(format!(
                "unknown facet {:?}; known: {}",
                w.chars().take(64).collect::<String>(),
                taxonomy.facet_names().join(", ")
            )));
        }
    }
    let mut kinds = Vec::new();
    let mut categories = Vec::new();
    let mut formats = Vec::new();
    if want.is_none() {
        formats = list_formats(conn)?;
        let kc = count_map(
            conn,
            "SELECT kind, count(*) FROM assets WHERE status = 'active' GROUP BY kind",
        )?;
        let mut defs: Vec<KindDef> = taxonomy.kinds.clone();
        let known: HashSet<String> = defs.iter().map(|d| d.name.clone()).collect();
        for k in kc.keys() {
            if !known.contains(k) {
                let media: Option<String> = conn
                    .query_row(
                        "SELECT media FROM assets WHERE kind = ?1 LIMIT 1",
                        [k],
                        |r| r.get(0),
                    )
                    .ok();
                defs.push(KindDef {
                    name: k.clone(),
                    media: media.unwrap_or_default(),
                    parent: None,
                });
            }
        }
        defs.sort_by(|a, b| a.name.cmp(&b.name));
        let mut children: HashMap<&str, Vec<&str>> = HashMap::new();
        for d in &defs {
            if let Some(p) = &d.parent {
                children
                    .entry(p.as_str())
                    .or_default()
                    .push(d.name.as_str());
            }
        }
        for d in &defs {
            // Descendants, cycle-safe.
            let mut seen: BTreeSet<&str> = BTreeSet::new();
            let mut stack = vec![d.name.as_str()];
            while let Some(k) = stack.pop() {
                if seen.insert(k) {
                    if let Some(c) = children.get(k) {
                        stack.extend(c.iter().copied());
                    }
                }
            }
            let total = seen.iter().map(|k| kc.get(*k).copied().unwrap_or(0)).sum();
            kinds.push(KindCount {
                name: d.name.clone(),
                media: d.media.clone(),
                parent: d.parent.clone(),
                count: kc.get(&d.name).copied().unwrap_or(0),
                total,
                unlisted: !known.contains(&d.name),
            });
        }
        let cc = count_map(
            conn,
            "SELECT category, count(*) FROM assets WHERE status = 'active' AND category IS NOT NULL GROUP BY category",
        )?;
        let cknown: HashSet<&str> = taxonomy
            .categories
            .iter()
            .map(|c| c.name.as_str())
            .collect();
        for c in &taxonomy.categories {
            categories.push(CategoryCount {
                name: c.name.clone(),
                kinds: c.kinds.clone(),
                count: cc.get(&c.name).copied().unwrap_or(0),
                unlisted: false,
            });
        }
        for (name, n) in &cc {
            if !cknown.contains(name.as_str()) {
                categories.push(CategoryCount {
                    name: name.clone(),
                    kinds: Vec::new(),
                    count: *n,
                    unlisted: true,
                });
            }
        }
        categories.sort_by(|a, b| a.name.cmp(&b.name));
    }

    let mut facets = Vec::new();
    for def in &taxonomy.facets {
        if want.as_ref().is_some_and(|w| w != &def.name) {
            continue;
        }
        facets.push(facet_listing(conn, def)?);
    }
    Ok(TaxonomyListing {
        version: taxonomy.version.clone(),
        built_in: taxonomy.built_in,
        kinds,
        categories,
        facets,
        formats,
    })
}

fn facet_listing(conn: &Connection, def: &FacetDef) -> Result<FacetListing, CoreError> {
    // `rigged` and `animated` are derived from the asset row (as the search filters are).
    let seen: BTreeMap<String, usize> = match def.name.as_str() {
        "rigged" | "animated" => {
            let cond = if def.name == "rigged" {
                "(rig IS NOT NULL AND rig <> '')"
            } else {
                "kind = 'animation'"
            };
            count_map(
                conn,
                &format!(
                    "SELECT CASE WHEN {cond} THEN 'true' ELSE 'false' END, count(*) \
                     FROM assets WHERE status = 'active' GROUP BY 1"
                ),
            )?
        }
        _ => {
            let mut st = conn.prepare(
                "SELECT f.value, count(DISTINCT f.asset_id) FROM facets f \
                 JOIN assets a ON a.id = f.asset_id \
                 WHERE f.name = ?1 AND a.status = 'active' GROUP BY f.value",
            )?;
            let rows = st.query_map([def.name.as_str()], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
            })?;
            let mut m = BTreeMap::new();
            for r in rows {
                let (k, n) = r?;
                m.insert(k, usize::try_from(n).unwrap_or(0));
            }
            m
        }
    };
    let mut values: Vec<FacetValueCount> = Vec::new();
    match def.ty {
        FacetType::Enum => {
            for v in &def.values {
                values.push(FacetValueCount {
                    value: v.clone(),
                    count: seen.get(v).copied().unwrap_or(0),
                    in_taxonomy: true,
                });
            }
            let listed: HashSet<&str> = def.values.iter().map(String::as_str).collect();
            for (v, n) in &seen {
                // `colorN` in the taxonomy stands for `color1`, `color2`, ... (as the tag writer accepts).
                let pattern_ok = crate::classify::schema::facet_value_in(&def.values, v);
                if !listed.contains(v.as_str()) {
                    values.push(FacetValueCount {
                        value: v.clone(),
                        count: *n,
                        in_taxonomy: pattern_ok,
                    });
                }
            }
        }
        FacetType::Bool => {
            for v in ["true", "false"] {
                values.push(FacetValueCount {
                    value: v.to_owned(),
                    count: seen.get(v).copied().unwrap_or(0),
                    in_taxonomy: true,
                });
            }
        }
        FacetType::Free | FacetType::Integer => {
            for (v, n) in &seen {
                values.push(FacetValueCount {
                    value: v.clone(),
                    count: *n,
                    in_taxonomy: false,
                });
            }
            values.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.value.cmp(&b.value)));
        }
    }
    let truncated = values.len() > MAX_FACET_VALUES;
    values.truncate(MAX_FACET_VALUES);
    Ok(FacetListing {
        name: def.name.clone(),
        ty: def.ty,
        values,
        truncated,
    })
}

// ---------------------------------------------------------------- folders

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubfolderEntry {
    pub name: String,
    /// Pack-relative path of the subfolder.
    pub path: String,
    /// Distinct active assets with a representation anywhere below it.
    pub assets: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderPath {
    pub format: String,
    /// Pack-relative path of the representation.
    pub path: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderAsset {
    pub id: String,
    pub handle: String,
    pub name: String,
    pub kind: String,
    pub media: String,
    pub category: Option<String>,
    /// Representation formats that live directly in this folder, sorted.
    pub formats: Vec<String>,
    /// The representation files directly in this folder, by format.
    pub paths: Vec<FolderPath>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderListing {
    pub pack: String,
    /// Pack-relative folder; empty for the pack root.
    pub folder: String,
    /// Parent folder; `None` at the root.
    pub parent: Option<String>,
    /// At most [`MAX_SUBFOLDERS`], by name.
    pub subfolders: Vec<SubfolderEntry>,
    pub subfolders_total: usize,
    pub subfolders_truncated: bool,
    /// Assets with a representation directly in the folder (at most `max_assets`), by name.
    pub assets: Vec<FolderAsset>,
    pub assets_total: usize,
    pub assets_truncated: bool,
}

fn like_escape(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    for c in s.chars() {
        if matches!(c, '%' | '_' | '\\') {
            o.push('\\');
        }
        o.push(c);
    }
    o
}

/// `list_folders`: the subfolders (with asset counts) and the assets directly in `folder`,
/// judged by representation paths of active assets. `folder` is pack-relative (`None` or empty
/// for the root). `max_assets` must be 1..=[`MAX_FOLDER_ASSETS`]. Unknown pack or a folder with
/// no assets below it is `Invalid`.
///
/// Served from a per-pack folder index built once per index generation (issue 27); the first call
/// for a pack and generation pays one pass over the pack's representations. Output equals
/// [`list_folders_uncached`].
pub fn list_folders(
    conn: &Connection,
    pack: &str,
    folder: Option<&str>,
    max_assets: usize,
) -> Result<FolderListing, CoreError> {
    if max_assets == 0 || max_assets > MAX_FOLDER_ASSETS {
        return Err(CoreError::Limit(format!(
            "max_assets must be 1..={MAX_FOLDER_ASSETS}, got {max_assets}"
        )));
    }
    let pack = pack.trim();
    if !pack_exists(conn, pack)? {
        return Err(CoreError::invalid(format!(
            "unknown pack {:?}",
            pack.chars().take(64).collect::<String>()
        )));
    }
    let folder = folder.unwrap_or("").trim().trim_matches('/').to_owned();
    if !folder.is_empty() {
        RelPath::parse(&folder)?;
    }
    let Some((snap, key)) = snapshot(conn) else {
        return list_folders_uncached(conn, pack, Some(&folder), max_assets);
    };
    let cached = lock(&snap.folders).get(pack).cloned();
    let index = match cached {
        Some(i) => i,
        None => {
            let built = Arc::new(FolderIndex::build(conn, pack)?);
            if still_current(conn, &key) {
                lock(&snap.folders).insert(pack.to_owned(), Arc::clone(&built));
            }
            built
        }
    };
    index.list(pack, folder, max_assets)
}

/// The SQL-backed implementation of [`list_folders`]; kept as the reference the cached path is
/// tested against. Not for callers.
#[doc(hidden)]
pub fn list_folders_uncached(
    conn: &Connection,
    pack: &str,
    folder: Option<&str>,
    max_assets: usize,
) -> Result<FolderListing, CoreError> {
    if max_assets == 0 || max_assets > MAX_FOLDER_ASSETS {
        return Err(CoreError::Limit(format!(
            "max_assets must be 1..={MAX_FOLDER_ASSETS}, got {max_assets}"
        )));
    }
    let pack = pack.trim();
    if !pack_exists(conn, pack)? {
        return Err(CoreError::invalid(format!(
            "unknown pack {:?}",
            pack.chars().take(64).collect::<String>()
        )));
    }
    let folder = folder.unwrap_or("").trim().trim_matches('/').to_owned();
    if !folder.is_empty() {
        RelPath::parse(&folder)?;
    }
    let prefix = if folder.is_empty() {
        String::new()
    } else {
        format!("{folder}/")
    };

    struct Row {
        id: String,
        handle: String,
        name: String,
        kind: String,
        media: String,
        category: Option<String>,
        format: String,
        rel: String,
    }
    let sql = "SELECT a.id, a.handle, a.name, a.kind, a.media, a.category, r.format, f.rel_path \
               FROM representations r \
               JOIN files f ON f.id = r.file_id \
               JOIN assets a ON a.id = r.asset_id \
               JOIN packs p ON p.id = a.pack_id \
               WHERE p.slug = ?1 AND a.status = 'active' AND f.rel_path LIKE ?2 ESCAPE '\\'";
    let like = format!("{}%", like_escape(&prefix));
    let mut st = conn.prepare(sql)?;
    let rows = st.query_map([pack, like.as_str()], |r| {
        Ok(Row {
            id: r.get(0)?,
            handle: r.get(1)?,
            name: r.get(2)?,
            kind: r.get(3)?,
            media: r.get(4)?,
            category: r.get(5)?,
            format: r.get(6)?,
            rel: r.get(7)?,
        })
    })?;

    let mut sub: BTreeMap<String, HashSet<String>> = BTreeMap::new();
    let mut direct: BTreeMap<String, FolderAsset> = BTreeMap::new();
    let mut any = false;
    for r in rows {
        let r = r?;
        // LIKE is ASCII case-insensitive: re-check exactly.
        let Some(rest) = r.rel.strip_prefix(prefix.as_str()) else {
            continue;
        };
        any = true;
        match rest.split_once('/') {
            Some((first, _)) => {
                sub.entry(first.to_owned()).or_default().insert(r.id);
            }
            None => {
                let e = direct.entry(r.id.clone()).or_insert_with(|| FolderAsset {
                    id: r.id.clone(),
                    handle: r.handle,
                    name: r.name,
                    kind: r.kind,
                    media: r.media,
                    category: r.category,
                    formats: Vec::new(),
                    paths: Vec::new(),
                });
                e.formats.push(r.format.clone());
                e.paths.push(FolderPath {
                    format: r.format,
                    path: r.rel,
                });
            }
        }
    }
    if !any && !folder.is_empty() {
        return Err(CoreError::invalid(format!(
            "no folder {:?} in pack {pack}",
            folder.chars().take(200).collect::<String>()
        )));
    }

    let mut subfolders: Vec<SubfolderEntry> = sub
        .into_iter()
        .map(|(name, ids)| SubfolderEntry {
            path: format!("{prefix}{name}"),
            name,
            assets: ids.len(),
        })
        .collect();
    subfolders.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.name.cmp(&b.name))
    });
    let subfolders_total = subfolders.len();
    subfolders.truncate(MAX_SUBFOLDERS);

    let mut assets: Vec<FolderAsset> = direct.into_values().collect();
    for a in &mut assets {
        a.formats.sort();
        a.formats.dedup();
        a.paths
            .sort_by(|x, y| x.format.cmp(&y.format).then(x.path.cmp(&y.path)));
    }
    assets.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.name.cmp(&b.name))
            .then_with(|| a.id.cmp(&b.id))
    });
    let assets_total = assets.len();
    assets.truncate(max_assets);

    let parent = if folder.is_empty() {
        None
    } else {
        Some(
            folder
                .rsplit_once('/')
                .map(|(p, _)| p.to_owned())
                .unwrap_or_default(),
        )
    };
    Ok(FolderListing {
        pack: pack.to_owned(),
        folder,
        parent,
        subfolders_truncated: subfolders_total > subfolders.len(),
        subfolders,
        subfolders_total,
        assets_truncated: assets_total > assets.len(),
        assets,
        assets_total,
    })
}

// ---------------------------------------------------------------- per-generation cache (issue 27)

/// Distinct `(taxonomy, facet)` listings kept per snapshot.
const MAX_CACHED_TAXONOMY: usize = 64;
/// Index files with a cached snapshot (a server has one; tests open many).
const MAX_SNAPSHOTS: usize = 8;

type SnapshotKey = (std::path::PathBuf, String, i64);

/// What is derived from one `(index file, epoch, generation)`.
struct Snapshot {
    key: SnapshotKey,
    taxonomy: Mutex<Vec<(Taxonomy, Option<String>, TaxonomyListing)>>,
    folders: Mutex<HashMap<String, Arc<FolderIndex>>>,
}

static SNAPSHOTS: Mutex<Vec<Arc<Snapshot>>> = Mutex::new(Vec::new());

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn current_key(conn: &Connection) -> Option<SnapshotKey> {
    let path = std::path::PathBuf::from(conn.path().filter(|p| !p.is_empty())?);
    let (epoch, generation): (String, i64) = conn
        .query_row("SELECT epoch, generation FROM meta WHERE id = 1", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .ok()?;
    Some((path, epoch, generation))
}

/// The snapshot for the connection's index file at its current generation (replacing an older
/// one), or `None` for an in-memory or unreadable index, which is not cached.
fn snapshot(conn: &Connection) -> Option<(Arc<Snapshot>, SnapshotKey)> {
    let key = current_key(conn)?;
    let mut all = lock(&SNAPSHOTS);
    if let Some(s) = all.iter().find(|s| s.key == key) {
        return Some((Arc::clone(s), key));
    }
    all.retain(|s| s.key.0 != key.0);
    if all.len() >= MAX_SNAPSHOTS {
        all.remove(0);
    }
    let s = Arc::new(Snapshot {
        key: key.clone(),
        taxonomy: Mutex::new(Vec::new()),
        folders: Mutex::new(HashMap::new()),
    });
    all.push(Arc::clone(&s));
    Some((s, key))
}

/// The index is still at the generation a result was computed for (else it is not stored).
fn still_current(conn: &Connection, key: &SnapshotKey) -> bool {
    current_key(conn).as_ref() == Some(key)
}

/// Fill the cache for the connection's current generation: the full taxonomy listing and the
/// root listing of every pack, so the first request after a generation change is served from
/// memory. Run it off the request path (it takes as long as the first uncached call).
pub fn warm(conn: &Connection, taxonomy: &Taxonomy) -> Result<(), CoreError> {
    list_taxonomy(conn, taxonomy, None)?;
    for p in list_packs(conn, |_| true)? {
        list_folders(conn, &p.slug, None, 1)?;
    }
    Ok(())
}

/// Whether the cache holds the root folder index of `pack` and the full taxonomy listing for
/// `taxonomy` at the connection's current generation. For tests.
#[doc(hidden)]
pub fn is_warm(conn: &Connection, pack: &str, taxonomy: &Taxonomy) -> bool {
    let Some((snap, _)) = snapshot(conn) else {
        return false;
    };
    let folders = lock(&snap.folders).contains_key(pack);
    let tax = lock(&snap.taxonomy)
        .iter()
        .any(|(t, w, _)| t == taxonomy && w.is_none());
    folders && tax
}

struct AssetInfo {
    id: String,
    handle: String,
    name: String,
    kind: String,
    media: String,
    category: Option<String>,
}

struct DirectRep {
    asset: u32,
    format: String,
    rel: String,
}

#[derive(Default)]
struct FolderNode {
    /// Child folders `(name, node)`, sorted like the listing.
    children: Vec<(String, u32)>,
    /// Distinct active assets with a representation anywhere below this folder.
    below: usize,
    /// Representations directly in this folder, by (asset rank, format, path).
    direct: Vec<DirectRep>,
    /// Distinct assets among `direct`.
    direct_assets: usize,
}

/// Folder tree of one pack's active representations: node 0 is the pack root.
struct FolderIndex {
    nodes: Vec<FolderNode>,
    by_path: HashMap<String, u32>,
    assets: Vec<AssetInfo>,
}

impl FolderIndex {
    fn build(conn: &Connection, pack: &str) -> Result<FolderIndex, CoreError> {
        let sql =
            "SELECT a.id, a.handle, a.name, a.kind, a.media, a.category, r.format, f.rel_path \
                   FROM representations r \
                   JOIN files f ON f.id = r.file_id \
                   JOIN assets a ON a.id = r.asset_id \
                   JOIN packs p ON p.id = a.pack_id \
                   WHERE p.slug = ?1 AND a.status = 'active'";
        let mut st = conn.prepare(sql)?;
        let mut rows = st.query([pack])?;
        let mut nodes = vec![FolderNode::default()];
        let mut by_path: HashMap<String, u32> = HashMap::new();
        let mut asset_ix: HashMap<String, u32> = HashMap::new();
        let mut assets: Vec<AssetInfo> = Vec::new();
        let mut pairs: Vec<(u32, u32)> = Vec::new();
        while let Some(r) = rows.next()? {
            let id: String = r.get(0)?;
            let a = match asset_ix.get(&id) {
                Some(&a) => a,
                None => {
                    let a = assets.len() as u32;
                    assets.push(AssetInfo {
                        id: id.clone(),
                        handle: r.get(1)?,
                        name: r.get(2)?,
                        kind: r.get(3)?,
                        media: r.get(4)?,
                        category: r.get(5)?,
                    });
                    asset_ix.insert(id, a);
                    a
                }
            };
            let format: String = r.get(6)?;
            let rel: String = r.get(7)?;
            let mut node = 0u32;
            if let Some((dir, _)) = rel.rsplit_once('/') {
                let mut end = 0usize;
                loop {
                    let next = dir[end..].find('/').map_or(dir.len(), |i| end + i);
                    let path = &dir[..next];
                    node = match by_path.get(path) {
                        Some(&n) => n,
                        None => {
                            let n = nodes.len() as u32;
                            nodes.push(FolderNode::default());
                            let name = path.rsplit('/').next().unwrap_or(path).to_owned();
                            nodes[node as usize].children.push((name, n));
                            by_path.insert(path.to_owned(), n);
                            n
                        }
                    };
                    pairs.push((node, a));
                    if next >= dir.len() {
                        break;
                    }
                    end = next + 1;
                }
            }
            nodes[node as usize].direct.push(DirectRep {
                asset: a,
                format,
                rel,
            });
        }
        drop(rows);

        pairs.sort_unstable();
        pairs.dedup();
        for (n, _) in pairs {
            nodes[n as usize].below += 1;
        }
        // Asset order: name (case-insensitive), name, ID.
        let mut order: Vec<u32> = (0..assets.len() as u32).collect();
        order.sort_by_cached_key(|&i| {
            let a = &assets[i as usize];
            (a.name.to_lowercase(), a.name.clone(), a.id.clone())
        });
        let mut rank = vec![0u32; assets.len()];
        for (r, &i) in order.iter().enumerate() {
            rank[i as usize] = r as u32;
        }
        for n in &mut nodes {
            n.children.sort_by(|a, b| {
                a.0.to_lowercase()
                    .cmp(&b.0.to_lowercase())
                    .then_with(|| a.0.cmp(&b.0))
            });
            n.direct.sort_by(|x, y| {
                rank[x.asset as usize]
                    .cmp(&rank[y.asset as usize])
                    .then_with(|| x.format.cmp(&y.format))
                    .then_with(|| x.rel.cmp(&y.rel))
            });
            let mut last = None;
            n.direct_assets = 0;
            for d in &n.direct {
                if last != Some(d.asset) {
                    n.direct_assets += 1;
                    last = Some(d.asset);
                }
            }
        }
        Ok(FolderIndex {
            nodes,
            by_path,
            assets,
        })
    }

    fn list(
        &self,
        pack: &str,
        folder: String,
        max_assets: usize,
    ) -> Result<FolderListing, CoreError> {
        let node = if folder.is_empty() {
            Some(0u32)
        } else {
            self.by_path.get(&folder).copied()
        };
        let Some(node) = node else {
            return Err(CoreError::invalid(format!(
                "no folder {:?} in pack {pack}",
                folder.chars().take(200).collect::<String>()
            )));
        };
        let n = &self.nodes[node as usize];
        let prefix = if folder.is_empty() {
            String::new()
        } else {
            format!("{folder}/")
        };
        let subfolders_total = n.children.len();
        let subfolders: Vec<SubfolderEntry> = n
            .children
            .iter()
            .take(MAX_SUBFOLDERS)
            .map(|(name, c)| SubfolderEntry {
                path: format!("{prefix}{name}"),
                name: name.clone(),
                assets: self.nodes[*c as usize].below,
            })
            .collect();
        let mut assets: Vec<FolderAsset> = Vec::new();
        let mut i = 0;
        while i < n.direct.len() && assets.len() < max_assets {
            let a = n.direct[i].asset;
            let info = &self.assets[a as usize];
            let mut fa = FolderAsset {
                id: info.id.clone(),
                handle: info.handle.clone(),
                name: info.name.clone(),
                kind: info.kind.clone(),
                media: info.media.clone(),
                category: info.category.clone(),
                formats: Vec::new(),
                paths: Vec::new(),
            };
            while i < n.direct.len() && n.direct[i].asset == a {
                let d = &n.direct[i];
                fa.formats.push(d.format.clone());
                fa.paths.push(FolderPath {
                    format: d.format.clone(),
                    path: d.rel.clone(),
                });
                i += 1;
            }
            fa.formats.dedup();
            assets.push(fa);
        }
        let assets_total = n.direct_assets;
        let parent = if folder.is_empty() {
            None
        } else {
            Some(
                folder
                    .rsplit_once('/')
                    .map(|(p, _)| p.to_owned())
                    .unwrap_or_default(),
            )
        };
        Ok(FolderListing {
            pack: pack.to_owned(),
            folder,
            parent,
            subfolders_truncated: subfolders_total > subfolders.len(),
            subfolders,
            subfolders_total,
            assets_truncated: assets_total > assets.len(),
            assets,
            assets_total,
        })
    }
}

// ---------------------------------------------------------------- kits

#[derive(Clone, Debug, Default, Deserialize)]
struct RawKitMember {
    id: String,
    #[serde(default)]
    role: String,
    #[serde(default)]
    order: Option<u32>,
    #[serde(default)]
    tile: Option<[u32; 2]>,
    #[serde(default)]
    note: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
struct RawKit {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    members: Vec<RawKitMember>,
}

#[derive(Clone, Debug, Default, Deserialize)]
struct RawKits {
    #[serde(default)]
    kits: BTreeMap<String, RawKit>,
}

/// One member of a kit, in kit order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KitMember {
    pub id: String,
    pub role: String,
    /// `[col, row]` of a cell in a sheet asset (§19.4.7); `None` for a whole asset.
    pub tile: Option<[u32; 2]>,
    pub note: Option<String>,
}

/// A kit read from `packs/<pack>/kits.yaml`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KitDef {
    pub kit: String,
    pub pack: String,
    pub title: Option<String>,
    /// Ordered by `order` (when given), else file order.
    pub members: Vec<KitMember>,
}

/// The kits of one pack; empty when it has no `kits.yaml`.
pub fn load_pack_kits(catalog_dir: &Path, pack: &str) -> Result<Vec<KitDef>, CoreError> {
    let path = packs_dir(catalog_dir).join(pack).join("kits.yaml");
    if !path.is_file() {
        return Ok(Vec::new());
    }
    let raw: RawKits = load_yaml(&path)?;
    let mut out = Vec::new();
    for (kit, k) in raw.kits {
        let mut members: Vec<(u32, usize, RawKitMember)> = k
            .members
            .into_iter()
            .enumerate()
            .map(|(i, m)| (m.order.unwrap_or(u32::MAX), i, m))
            .collect();
        members.sort_by_key(|(o, i, _)| (*o, *i));
        out.push(KitDef {
            kit,
            pack: pack.to_owned(),
            title: k.title,
            members: members
                .into_iter()
                .map(|(_, _, m)| KitMember {
                    id: m.id,
                    role: m.role,
                    tile: m.tile,
                    note: m.note,
                })
                .collect(),
        });
    }
    Ok(out)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KitSummary {
    pub kit: String,
    pub pack: String,
    pub title: Option<String>,
    /// Members listed in the kit.
    pub members: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KitList {
    /// At most [`MAX_KITS`], by (pack, kit).
    pub kits: Vec<KitSummary>,
    pub total: usize,
    pub truncated: bool,
    /// Packs whose `kits.yaml` could not be read (skipped).
    pub warnings: Vec<String>,
}

/// `list_kits`: kits of one pack, or of every pack. A pack with no `kits.yaml` has none.
/// A named pack that has no folder in the catalog is `Invalid`; an unreadable `kits.yaml` is an
/// error for a named pack and a warning (skipped) when listing every pack.
pub fn list_kits(catalog_dir: &Path, pack: Option<&str>) -> Result<KitList, CoreError> {
    let slugs = list_pack_slugs(catalog_dir)?;
    let mut out = KitList::default();
    let mut all: Vec<KitSummary> = Vec::new();
    let targets: Vec<String> = match pack.map(str::trim).filter(|p| !p.is_empty()) {
        Some(p) => {
            if !slugs.iter().any(|s| s == p) {
                return Err(CoreError::invalid(format!(
                    "unknown pack {:?}",
                    p.chars().take(64).collect::<String>()
                )));
            }
            vec![p.to_owned()]
        }
        None => slugs,
    };
    let named = pack.is_some_and(|p| !p.trim().is_empty());
    for slug in targets {
        match load_pack_kits(catalog_dir, &slug) {
            Ok(kits) => all.extend(kits.into_iter().map(|k| KitSummary {
                kit: k.kit,
                pack: k.pack,
                title: k.title,
                members: k.members.len(),
            })),
            Err(e) if named => return Err(e),
            Err(e) => out.warnings.push(format!("{slug}: kits.yaml skipped: {e}")),
        }
    }
    all.sort_by(|a, b| a.pack.cmp(&b.pack).then_with(|| a.kit.cmp(&b.kit)));
    out.total = all.len();
    out.truncated = all.len() > MAX_KITS;
    all.truncate(MAX_KITS);
    out.kits = all;
    Ok(out)
}
