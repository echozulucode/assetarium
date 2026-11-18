//! `migrate asset-index`: the retiring index's `curated/*.yaml` and `annotations/*.yaml` become
//! kits in `packs/<p>/kits.yaml` (§19.4.7). Owner: WP-53. Read-only on the source folder.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use asset_core::classify::overlay::{self, KitDefFile, KitMemberDef};
use asset_core::index::build;
use asset_core::paths::Roots;
use asset_core::relpath::RelPath;
use asset_core::search::lists::load_pack_kits;
use asset_core::yamlio;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::classify::rules_run::lock_catalog;
use crate::config::Config;
use crate::reader::{map_core, map_data, sync_index};
use crate::CatalogError;

/// Largest asset-index YAML file read (these are hand-maintained and small).
const MAX_FILE_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Clone, Debug)]
pub struct MigrateRequest {
    /// The `asset-index` folder (reads `curated/` and `annotations/` only).
    pub dir: PathBuf,
    /// Target pack; its root is the asset-index collection's `source_root`.
    pub pack: String,
    /// asset-index `collection` slug to take (files for other collections are skipped).
    pub collection: String,
    pub apply: bool,
    pub replace: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct MigratedKit {
    pub kit: String,
    pub source: String,
    pub members: u32,
    pub tiles: u32,
    pub unmatched: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct MigrateReport {
    pub pack: String,
    pub kits: Vec<MigratedKit>,
    pub skipped_files: Vec<String>,
    pub written: bool,
}

/// Keys of a `kits.yaml` member that the migration owns: asset-index extras never replace them
/// (WP-55 L6). `relative_path` is the source's spelling of `id`.
const RESERVED_MEMBER_KEYS: [&str; 6] = ["id", "role", "order", "tile", "note", "relative_path"];

/// Active files of the pack by path key and by folder, for glob and exact matching.
struct PackFiles {
    by_key: HashMap<String, String>,
    /// folder key -> (stem key, ext, path key, asset id), sorted by path key
    by_dir: HashMap<String, Vec<(String, String, String, String)>>,
}

fn load_files(catalog: &Path, pack: &str) -> Result<PackFiles, CatalogError> {
    let rows = build::load_pack(catalog, pack, "", None)
        .map_err(map_data)?
        .ok_or_else(|| CatalogError::NotFound(format!("pack {pack} has no ledger yet")))?;
    let mut by_key = HashMap::new();
    let mut by_dir: HashMap<String, Vec<(String, String, String, String)>> = HashMap::new();
    for f in &rows.files {
        let Some(ai) = f.asset else { continue };
        let a = &rows.assets[ai];
        if !a.active {
            continue;
        }
        by_key
            .entry(f.path_key.clone())
            .or_insert_with(|| a.id.clone());
        let (dir, file) = f.path_key.rsplit_once('/').unwrap_or(("", &f.path_key));
        let (stem, ext) = file.rsplit_once('.').unwrap_or((file, ""));
        by_dir.entry(dir.to_owned()).or_default().push((
            stem.to_owned(),
            ext.to_owned(),
            f.path_key.clone(),
            a.id.clone(),
        ));
    }
    for v in by_dir.values_mut() {
        v.sort_by(|a, b| a.2.cmp(&b.2));
    }
    Ok(PackFiles { by_key, by_dir })
}

fn key_of(path: &str) -> Option<String> {
    let p = path.trim().replace('\\', "/");
    RelPath::parse(p.trim_end_matches('/'))
        .ok()
        .map(|r| r.key())
}

fn kebab(s: &str) -> String {
    s.trim().to_lowercase().replace(['_', ' '], "-")
}

/// `floors` -> `floor`, `caps` -> `cap`, `ies` -> `y`; `residential` stays.
fn singular(s: &str) -> String {
    let s = kebab(s);
    if let Some(b) = s.strip_suffix("ies") {
        return format!("{b}y");
    }
    match s.strip_suffix('s') {
        Some(b) if !b.ends_with('s') && b.len() > 2 => b.to_owned(),
        _ => s,
    }
}

struct Built {
    key: String,
    def: KitDefFile,
    /// Unknown member keys to keep, aligned with `def.members`.
    extras: Vec<Map<String, Value>>,
    report: MigratedKit,
}

fn str_of(v: &Value, k: &str) -> Option<String> {
    v.get(k)
        .and_then(Value::as_str)
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
}

fn new_built(key: &str, source: String) -> Built {
    Built {
        key: key.to_owned(),
        def: KitDefFile {
            source: Some(source.clone()),
            ..KitDefFile::default()
        },
        extras: Vec::new(),
        report: MigratedKit {
            kit: key.to_owned(),
            source,
            members: 0,
            tiles: 0,
            unmatched: Vec::new(),
        },
    }
}

fn push_member(b: &mut Built, m: KitMemberDef, extra: Map<String, Value>) {
    if b.def
        .members
        .iter()
        .any(|x| x.id == m.id && x.role == m.role && x.tile == m.tile)
    {
        return;
    }
    let mut m = m;
    m.order = Some(b.def.members.len() as u32);
    if m.tile.is_some() {
        b.report.tiles += 1;
    }
    b.def.members.push(m);
    b.extras.push(extra);
    b.report.members += 1;
}

fn glob_names(
    files: &PackFiles,
    base_key: &str,
    prefix: &str,
    name: &str,
    family: bool,
) -> Vec<String> {
    let target = format!("{prefix}{name}").to_lowercase();
    let Some(list) = files.by_dir.get(base_key) else {
        return Vec::new();
    };
    let mut out: Vec<(u64, String, String)> = Vec::new();
    for (stem, ext, path_key, id) in list {
        if ext != "png" {
            continue;
        }
        if stem == &target {
            out.push((0, path_key.clone(), id.clone()));
        } else if let Some(rest) = stem.strip_prefix(&format!("{target}_")) {
            if family {
                if let Ok(n) = rest.parse::<u64>() {
                    out.push((n, path_key.clone(), id.clone()));
                }
            } else {
                out.push((0, path_key.clone(), id.clone()));
            }
        }
    }
    out.sort();
    out.into_iter().map(|(_, _, id)| id).collect()
}

fn curated_group(key: &str, g: &Value, files: &PackFiles, source: String) -> Built {
    let mut b = new_built(key, source);
    b.def.kind = str_of(g, "kind");
    b.def.tile_size = g.get("tile_size").and_then(Value::as_u64).map(|n| n as u32);
    b.def.assembly = str_of(g, "assembly");
    b.def.notes = str_of(g, "notes");
    if let (Some(sheet), Some(tiles)) = (
        str_of(g, "sheet"),
        g.get("tiles").and_then(Value::as_object),
    ) {
        match key_of(&sheet).and_then(|k| files.by_key.get(&k)) {
            None => b.report.unmatched.push(sheet),
            Some(id) => {
                for (role, cells) in tiles {
                    for c in cells.as_array().into_iter().flatten() {
                        let col = c.get(0).and_then(Value::as_u64);
                        let row = c.get(1).and_then(Value::as_u64);
                        if let (Some(col), Some(row)) = (col, row) {
                            push_member(
                                &mut b,
                                KitMemberDef {
                                    id: id.clone(),
                                    role: kebab(role),
                                    tile: Some([col as u32, row as u32]),
                                    ..KitMemberDef::default()
                                },
                                Map::new(),
                            );
                        }
                    }
                }
            }
        }
    }
    if let Some(parts) = g.get("parts").and_then(Value::as_object) {
        let (Some(base), Some(prefix)) = (str_of(g, "base_dir"), str_of(g, "file_prefix")) else {
            b.report
                .unmatched
                .push("parts need base_dir and file_prefix".to_owned());
            return b;
        };
        let base_key = key_of(&base).unwrap_or_default();
        let member_role = |b: &mut Built, names: &[String], family: bool, role: String| {
            for n in names {
                let ids = glob_names(files, &base_key, &prefix, n, family);
                if ids.is_empty() {
                    b.report.unmatched.push(format!(
                        "{base}/{prefix}{n}{}.png",
                        if family { "_<n>" } else { "{,_*}" }
                    ));
                }
                for id in ids {
                    push_member(
                        b,
                        KitMemberDef {
                            id,
                            role: role.clone(),
                            ..KitMemberDef::default()
                        },
                        Map::new(),
                    );
                }
            }
        };
        let names_of = |v: &Value| -> Vec<String> {
            v.as_array()
                .into_iter()
                .flatten()
                .filter_map(|x| x.as_str().map(str::to_owned))
                .collect()
        };
        for (part, v) in parts {
            let ps = singular(part);
            match v {
                Value::Array(_) => member_role(&mut b, &names_of(v), false, ps.clone()),
                Value::Object(m) => {
                    for (lk, lv) in m {
                        if lk == "family" {
                            if let Some(f) = lv.as_str() {
                                member_role(&mut b, &[f.to_owned()], true, ps.clone());
                            }
                        } else if lv.is_array() {
                            member_role(
                                &mut b,
                                &names_of(lv),
                                false,
                                format!("{ps}-{}", singular(lk)),
                            );
                        }
                    }
                }
                _ => {}
            }
        }
    }
    b
}

fn annotation_set(key: &str, set: &Value, files: &PackFiles, source: String) -> Built {
    let mut b = new_built(key, source);
    b.def.kind = str_of(set, "kind");
    b.def.notes = str_of(set, "description");
    for m in set
        .get("members")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let Some(path) = str_of(m, "relative_path") else {
            continue;
        };
        let Some(id) = key_of(&path).and_then(|k| files.by_key.get(&k)) else {
            b.report.unmatched.push(path);
            continue;
        };
        let mut extra = Map::new();
        if let Some(o) = m.as_object() {
            for (k, v) in o {
                if !RESERVED_MEMBER_KEYS.contains(&k.as_str()) {
                    extra.insert(k.clone(), v.clone());
                }
            }
        }
        push_member(
            &mut b,
            KitMemberDef {
                id: id.clone(),
                role: str_of(m, "role").map(|r| kebab(&r)).unwrap_or_default(),
                ..KitMemberDef::default()
            },
            extra,
        );
    }
    b
}

fn annotation_tiles(key: &str, tiles: &[Value], files: &PackFiles, source: String) -> Built {
    let mut b = new_built(key, source);
    for t in tiles {
        let Some(path) = str_of(t, "relative_path") else {
            continue;
        };
        let Some(id) = key_of(&path).and_then(|k| files.by_key.get(&k)) else {
            b.report.unmatched.push(path);
            continue;
        };
        push_member(
            &mut b,
            KitMemberDef {
                id: id.clone(),
                role: str_of(t, "terrain_role")
                    .map(|r| kebab(&r))
                    .unwrap_or_default(),
                note: str_of(t, "notes"),
                ..KitMemberDef::default()
            },
            Map::new(),
        );
    }
    b
}

/// `*.yaml` / `*.yml` regular files directly inside `dir/sub`, by name.
fn list_yaml(dir: &Path, sub: &str) -> Vec<(String, PathBuf)> {
    let Ok(rd) = std::fs::read_dir(dir.join(sub)) else {
        return Vec::new();
    };
    let mut out: Vec<(String, PathBuf)> = rd
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter_map(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            let l = n.to_lowercase();
            (l.ends_with(".yaml") || l.ends_with(".yml")).then(|| (format!("{sub}/{n}"), e.path()))
        })
        .collect();
    out.sort();
    out
}

pub fn asset_index(cfg: &Config, req: &MigrateRequest) -> Result<MigrateReport, CatalogError> {
    let catalog = cfg.catalog()?.to_path_buf();
    let pack_dir = build::packs_dir(&catalog).join(&req.pack);
    if !pack_dir.is_dir() {
        return Err(CatalogError::NotFound(format!("no pack {:?}", req.pack)));
    }
    if !req.dir.is_dir() {
        return Err(CatalogError::NotFound(format!(
            "{} is not a folder",
            req.dir.display()
        )));
    }
    let files = load_files(&catalog, &req.pack)?;
    let mut built: Vec<Built> = Vec::new();
    let mut skipped: Vec<String> = Vec::new();
    let mut taken: HashSet<String> = HashSet::new();
    let mut add = |b: Built, skipped: &mut Vec<String>, built: &mut Vec<Built>| {
        if taken.insert(b.key.clone()) {
            built.push(b);
        } else {
            skipped.push(format!(
                "kit {} from {} duplicates an earlier kit; kept the first",
                b.key, b.report.source
            ));
        }
    };

    // Only curated/ and annotations/ are read, never anything else in DIR.
    for sub in ["curated", "annotations"] {
        for (rel, path) in list_yaml(&req.dir, sub) {
            let len = std::fs::metadata(&path)?.len();
            if len > MAX_FILE_BYTES {
                skipped.push(format!("{rel} (larger than {MAX_FILE_BYTES} bytes)"));
                continue;
            }
            let v: Value = yamlio::load_yaml(&path).map_err(map_data)?;
            // the file's own `collection`, else (annotations) the file stem
            let stem = Path::new(&rel)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("");
            let coll = str_of(&v, "collection").unwrap_or_else(|| stem.to_owned());
            if coll != req.collection {
                skipped.push(rel);
                continue;
            }
            let at = |key: &str| format!("asset-index:{rel}#{key}");
            if let Some(groups) = v.get("groups").and_then(Value::as_object) {
                for (k, g) in groups {
                    add(curated_group(k, g, &files, at(k)), &mut skipped, &mut built);
                }
            }
            if let Some(sets) = v.get("sets").and_then(Value::as_object) {
                for (k, s) in sets {
                    add(
                        annotation_set(k, s, &files, at(k)),
                        &mut skipped,
                        &mut built,
                    );
                }
            }
            if let Some(tiles) = v.get("tiles").and_then(Value::as_array) {
                let base = req
                    .collection
                    .strip_suffix("-win")
                    .unwrap_or(&req.collection);
                let key = format!("{base}-terrain-roles");
                add(
                    annotation_tiles(&key, tiles, &files, at("tiles")),
                    &mut skipped,
                    &mut built,
                );
            }
        }
    }

    let mut written = false;
    if req.apply {
        let existing: HashSet<String> = load_pack_kits(&catalog, &req.pack)
            .map_err(map_data)?
            .into_iter()
            .map(|k| k.kit)
            .collect();
        let todo: Vec<&Built> = built
            .iter()
            .filter(|b| !b.def.members.is_empty() && (req.replace || !existing.contains(&b.key)))
            .collect();
        if !todo.is_empty() {
            let kits: BTreeMap<String, KitDefFile> = todo
                .iter()
                .map(|b| (b.key.clone(), b.def.clone()))
                .collect();
            let ch =
                overlay::merge_kits(&catalog, &req.pack, &kits, req.replace).map_err(map_core)?;
            written = ch.written;
            let extras: Vec<&Built> = todo
                .iter()
                .copied()
                .filter(|b| b.extras.iter().any(|m| !m.is_empty()))
                .collect();
            if !extras.is_empty() {
                let _lock = lock_catalog(&catalog)?;
                let path = pack_dir.join("kits.yaml");
                let ch = yamlio::update_yaml_value(&path, |root| {
                    let Some(all) = root.get_mut("kits").and_then(Value::as_object_mut) else {
                        return;
                    };
                    for b in &extras {
                        let Some(members) = all
                            .get_mut(&b.key)
                            .and_then(|k| k.get_mut("members"))
                            .and_then(Value::as_array_mut)
                        else {
                            continue;
                        };
                        for (m, ex) in members.iter_mut().zip(&b.extras) {
                            if let Some(o) = m.as_object_mut() {
                                for (k, v) in ex {
                                    if !RESERVED_MEMBER_KEYS.contains(&k.as_str()) {
                                        o.insert(k.clone(), v.clone());
                                    }
                                }
                            }
                        }
                    }
                })
                .map_err(map_core)?;
                written |= ch.written;
            }
        }
        if written {
            let roots = Roots::load(&cfg.roots).unwrap_or_default();
            if let Err(e) = sync_index(&catalog, cfg, roots) {
                tracing::warn!("index not synced after migrate: {e}");
            }
        }
    }
    Ok(MigrateReport {
        pack: req.pack.clone(),
        kits: built.into_iter().map(|b| b.report).collect(),
        skipped_files: skipped,
        written,
    })
}
