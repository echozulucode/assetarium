//! Overlay edits for CLI `tag`, MCP `tag_assets` and the app (§19.4.5). Owner: WP-53.

use std::collections::BTreeMap;

use asset_core::classify::overlay::{self, TagEdit};
use asset_core::index::{read as iread, schema as ischema};
use asset_core::paths::Roots;
use serde::{Deserialize, Serialize};

use crate::classify::rules_run::scratch_dir;
use crate::config::Config;
use crate::reader::{map_core, map_data, sync_index};
use crate::CatalogError;

/// Most assets one call may edit.
pub const MAX_IDS: usize = 500;

/// `tag_assets` input (snake_case, as every MCP input).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct TagRequest {
    /// Asset IDs or handles, 1..=500.
    pub ids: Vec<String>,
    #[serde(default)]
    pub add: Vec<String>,
    #[serde(default)]
    pub remove: Vec<String>,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub kind: Option<String>,
    /// `name=value`; `name=` removes the override.
    #[serde(default)]
    pub facets: Vec<String>,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub reviewed: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct TaggedAsset {
    pub id: String,
    /// Effective tags after the edit.
    pub tags: Vec<String>,
    pub category: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct TagResult {
    pub updated: Vec<TaggedAsset>,
    /// Catalog-relative files written (`packs/<p>/tags.yaml`).
    pub files: Vec<String>,
    pub not_found: Vec<String>,
}

/// Validates every value against the taxonomy before writing anything (all or nothing), groups
/// by pack, `overlay::apply_edits` per pack, then `index::sync`.
pub fn tag(cfg: &Config, req: &TagRequest) -> Result<TagResult, CatalogError> {
    if req.ids.is_empty() || req.ids.len() > MAX_IDS {
        return Err(CatalogError::Invalid(format!(
            "pass 1-{MAX_IDS} asset IDs or handles; got {}",
            req.ids.len()
        )));
    }
    let mut facets: Vec<(String, Option<String>)> = Vec::new();
    for f in &req.facets {
        let Some((n, v)) = f.split_once('=') else {
            return Err(CatalogError::Invalid(format!(
                "facet {:?} is not name=value",
                f.chars().take(60).collect::<String>()
            )));
        };
        let (n, v) = (n.trim(), v.trim());
        if n.is_empty() {
            return Err(CatalogError::Invalid("facet name is empty".into()));
        }
        facets.push((n.to_owned(), (!v.is_empty()).then(|| v.to_owned())));
    }
    if req.add.is_empty()
        && req.remove.is_empty()
        && req.category.is_none()
        && req.kind.is_none()
        && facets.is_empty()
        && req.note.is_none()
        && !req.reviewed
    {
        return Err(CatalogError::Invalid(
            "nothing to change: give a tag, category, kind, facet, note or reviewed".into(),
        ));
    }
    let catalog = cfg.catalog()?.to_path_buf();
    let clock = crate::ingest::clock_from_env();

    // Resolve IDs and handles through a current index.
    let roots = Roots::load(&cfg.roots).unwrap_or_default();
    sync_index(&catalog, cfg, roots).map_err(map_data)?;
    let mut by_pack: BTreeMap<String, Vec<TagEdit>> = BTreeMap::new();
    let mut not_found: Vec<String> = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    {
        let _lock = asset_core::index::build::lock_for_read(&cfg.index).map_err(map_data)?;
        let conn = ischema::open_reader(&cfg.index).map_err(map_data)?;
        for key in &req.ids {
            let resolved = match iread::resolve_key(&conn, key) {
                Ok(r) => r,
                Err(asset_core::CoreError::Invalid(_)) => None,
                Err(e) => return Err(map_data(e)),
            };
            let Some((id, _)) = resolved else {
                not_found.push(key.chars().take(120).collect());
                continue;
            };
            if !seen.insert(id.clone()) {
                continue;
            }
            let pack: String = conn
                .query_row(
                    "SELECT p.slug FROM assets a JOIN packs p ON p.id = a.pack_id WHERE a.id = ?1",
                    [&id],
                    |r| r.get(0),
                )
                .map_err(|e| map_data(e.into()))?;
            by_pack.entry(pack).or_default().push(TagEdit {
                asset: id,
                add: req.add.clone(),
                remove: req.remove.clone(),
                kind: req.kind.clone(),
                category: req.category.clone(),
                facets: facets.clone(),
                note: req.note.clone(),
                reviewed: req.reviewed,
            });
        }
    }

    // All or nothing: the same validation `apply_edits` runs, over every edit, in a scratch
    // catalog (same taxonomy file), before the first real write.
    if !by_pack.is_empty() {
        let scratch = scratch_dir(cfg, "tagcheck")?;
        let check = (|| -> Result<(), CatalogError> {
            if let Ok(t) = std::fs::read(catalog.join("taxonomy.yaml")) {
                std::fs::write(scratch.join("taxonomy.yaml"), t)?;
            }
            std::fs::create_dir_all(scratch.join("packs").join("check"))?;
            let all: Vec<TagEdit> = by_pack.values().flatten().cloned().collect();
            overlay::apply_edits(&scratch, "check", &all, clock.as_ref())
                .map(|_| ())
                .map_err(map_core)
        })();
        let _ = std::fs::remove_dir_all(&scratch);
        check?;
    }

    // One lock across every pack; a failure puts the files already written back (WP-55 L5).
    let mut files = Vec::new();
    let changed =
        overlay::apply_edits_multi(&catalog, &by_pack, clock.as_ref()).map_err(map_core)?;
    for (pack, ch) in &changed {
        if ch.written {
            files.push(format!("packs/{pack}/tags.yaml"));
        }
    }

    // Effective tags and category after the edit.
    let roots = Roots::load(&cfg.roots).unwrap_or_default();
    sync_index(&catalog, cfg, roots).map_err(map_data)?;
    let mut updated = Vec::new();
    {
        let _lock = asset_core::index::build::lock_for_read(&cfg.index).map_err(map_data)?;
        let conn = ischema::open_reader(&cfg.index).map_err(map_data)?;
        for e in by_pack.values().flatten() {
            let category: Option<String> = conn
                .query_row(
                    "SELECT category FROM assets WHERE id = ?1",
                    [&e.asset],
                    |r| r.get(0),
                )
                .map_err(|x| map_data(x.into()))?;
            let mut stmt = conn
                .prepare("SELECT DISTINCT tag FROM tags WHERE asset_id = ?1 ORDER BY tag")
                .map_err(|x| map_data(x.into()))?;
            let tags: Vec<String> = stmt
                .query_map([&e.asset], |r| r.get(0))
                .map_err(|x| map_data(x.into()))?
                .collect::<Result<_, _>>()
                .map_err(|x| map_data(x.into()))?;
            updated.push(TaggedAsset {
                id: e.asset.clone(),
                tags,
                category,
            });
        }
    }
    Ok(TagResult {
        updated,
        files,
        not_found,
    })
}
