//! Review queue (`classify queue`): assets whose effective category is missing, provisional or
//! below 0.9, family-collapsed, with contact sheets for `asset-classifier` (§19.4.6). Owner: WP-53.

use serde::{Deserialize, Serialize};

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use asset_core::classify::effective::{effective, Inputs};
use asset_core::classify::tagfile::{self, TagFile};
use asset_core::classify::{overlay, Label, CONF_FINAL};
use asset_core::index::{build, schema as ischema};
use asset_core::search::lists::Taxonomy;
use asset_core::search::related::family_key;

use crate::preview::{PreviewOptions, PreviewService};
use crate::reader::{map_data, CatalogReader};
use crate::CatalogError;

/// Kinds that have no category by design (they never enter the queue).
const KIND_ONLY: &[&str] = &[
    "sheet", "texture", "font", "source", "document", "archive", "other",
];
/// Items per contact sheet.
const SHEET_CELLS: usize = 24;

#[derive(Clone, Debug, Default)]
pub struct QueueRequest {
    pub packs: Vec<String>,
    pub limit: usize,
    /// Also write numbered contact sheets (24 per sheet) under `<data>/queue/` and list them.
    pub sheets: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct QueueItem {
    pub id: String,
    pub name: String,
    pub pack: String,
    pub family: String,
    /// Family size (the decision applies to all of them through `tag`).
    pub members: u32,
    pub category: Option<String>,
    pub conf: f32,
    pub reason: String,
    pub sheet: Option<String>,
    pub cell: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct QueueResponse {
    /// Items (families) in the queue before `limit` cut it.
    pub total: u64,
    pub items: Vec<QueueItem>,
    /// Absolute paths of the sheet PNGs (machine-local; never committed).
    pub sheets: Vec<String>,
}

struct PackFiles {
    rules: Option<TagFile>,
    llm: Option<TagFile>,
    overrides: BTreeMap<String, overlay::Override>,
}

/// One queued asset before family collapse.
struct Entry {
    id: String,
    name: String,
    category: Option<String>,
    conf: f32,
    reason: String,
}

fn reason_of(category: &Option<String>, conf: f32, provisional: bool) -> Option<String> {
    if category.is_none() {
        Some("no category".to_owned())
    } else if provisional {
        Some(format!("provisional (conf {conf:.2})"))
    } else if conf < CONF_FINAL {
        Some(format!("conf {conf:.2}"))
    } else {
        None
    }
}

pub fn queue(reader: &CatalogReader, req: &QueueRequest) -> Result<QueueResponse, CatalogError> {
    let cfg = reader.config();
    let catalog = reader.catalog_dir().to_path_buf();
    let slugs = build::list_pack_slugs(&catalog).map_err(map_data)?;
    let targets: Vec<String> = if req.packs.is_empty() {
        slugs
    } else {
        for p in &req.packs {
            if !slugs.contains(p) {
                return Err(CatalogError::NotFound(format!("no pack {p:?}")));
            }
        }
        req.packs.clone()
    };
    let taxonomy = Taxonomy::load(&catalog);
    let kind_media: BTreeMap<String, String> = taxonomy
        .kinds
        .iter()
        .map(|k| (k.name.clone(), k.media.clone()))
        .collect();

    // Active assets with their stored (effective) kind and category.
    let rows: Vec<(String, String, String, String, Option<String>)> = {
        let r = (|| -> Result<_, asset_core::CoreError> {
            let _lock = build::lock_for_read(&cfg.index)?;
            let conn = ischema::open_reader(&cfg.index)?;
            let mut out = Vec::new();
            let mut stmt = conn.prepare(
                "SELECT p.slug, a.id, a.name, a.kind, a.category FROM assets a \
                 JOIN packs p ON p.id = a.pack_id WHERE a.status = 'active' \
                 ORDER BY p.slug, a.id",
            )?;
            let it = stmt.query_map([], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })?;
            for row in it {
                out.push(row?);
            }
            Ok(out)
        })();
        r.map_err(map_data)?
    };

    let mut files: HashMap<String, PackFiles> = HashMap::new();
    let mut by_family: BTreeMap<(String, String), Vec<Entry>> = BTreeMap::new();
    for (pack, id, name, kind, stored_category) in rows {
        if !targets.contains(&pack) || KIND_ONLY.contains(&kind.as_str()) {
            continue;
        }
        if !files.contains_key(&pack) {
            let dir = build::packs_dir(&catalog).join(&pack);
            let pf = PackFiles {
                rules: tagfile::read(&dir.join(tagfile::RULES_FILE)).map_err(map_data)?,
                llm: tagfile::read(&dir.join(tagfile::LLM_FILE)).map_err(map_data)?,
                overrides: overlay::read_overrides(&dir).map_err(map_data)?,
            };
            files.insert(pack.clone(), pf);
        }
        let pf = &files[&pack];
        let rules_l: Option<&Label> = pf.rules.as_ref().and_then(|t| {
            t.lines
                .binary_search_by(|l| l.a.as_str().cmp(&id))
                .ok()
                .map(|i| &t.lines[i])
        });
        let llm_l: Option<&Label> = pf.llm.as_ref().and_then(|t| {
            t.lines
                .binary_search_by(|l| l.a.as_str().cmp(&id))
                .ok()
                .map(|i| &t.lines[i])
        });
        let eff = effective(&Inputs {
            tier0_kind: &kind,
            fact_facets: &[],
            rules: rules_l,
            llm: llm_l,
            llm_accepted: pf.llm.as_ref().is_some_and(|t| t.header.accepted.is_some()),
            overlay: pf.overrides.get(&id),
            kind_media: &kind_media,
        });
        let category = eff.category.or(stored_category);
        let Some(reason) = reason_of(&category, eff.conf, eff.provisional) else {
            continue;
        };
        let family = rules_l
            .and_then(|l| l.family.clone())
            .unwrap_or_else(|| family_key(&name, None));
        by_family
            .entry((pack.clone(), family))
            .or_default()
            .push(Entry {
                id,
                name,
                category,
                conf: eff.conf,
                reason,
            });
    }

    let mut items: Vec<QueueItem> = Vec::new();
    for ((pack, family), mut members) in by_family {
        members.sort_by(|a, b| a.id.cmp(&b.id));
        let conf = members.iter().map(|m| m.conf).fold(1.0f32, f32::min);
        let first = &members[0];
        items.push(QueueItem {
            id: first.id.clone(),
            name: first.name.clone(),
            pack,
            family,
            members: members.len() as u32,
            category: first.category.clone(),
            conf: (conf * 100.0).round() / 100.0,
            reason: first.reason.clone(),
            sheet: None,
            cell: None,
        });
    }
    let total = items.len() as u64;
    let limit = if req.limit == 0 { 100 } else { req.limit };
    items.truncate(limit);

    let mut sheets: Vec<String> = Vec::new();
    if req.sheets && !items.is_empty() {
        let dir: PathBuf = cfg.data_dir.join("queue");
        std::fs::create_dir_all(&dir)?;
        // Generated and machine-local: the previous run's sheets are replaced.
        for e in std::fs::read_dir(&dir)?.flatten() {
            let n = e.file_name();
            let n = n.to_string_lossy();
            if n.starts_with("queue-") && n.ends_with(".png") {
                let _ = std::fs::remove_file(e.path());
            }
        }
        let svc = PreviewService::new(cfg)?;
        let opts = PreviewOptions::default();
        for (si, chunk) in items.chunks_mut(SHEET_CELLS).enumerate() {
            let ids: Vec<String> = chunk.iter().map(|i| i.id.clone()).collect();
            let sheet = svc.sheet(reader, &ids, &opts)?;
            let name = format!("queue-{:03}.png", si + 1);
            let path = dir.join(&name);
            std::fs::write(&path, &sheet.png)?;
            sheets.push(path.display().to_string());
            for (ci, item) in chunk.iter_mut().enumerate() {
                item.sheet = Some(name.clone());
                item.cell = Some(ci as u32 + 1);
            }
        }
    }
    Ok(QueueResponse {
        total,
        items,
        sheets,
    })
}
