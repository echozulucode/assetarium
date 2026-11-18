//! `classify` (rules mode, the default): tier 2 for every active asset of the selected packs,
//! written as `tags.rules.ndjson` per pack under the catalog lock, then `index::sync` (§19.4.3).
//! No network, no model. Owner: WP-53.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use asset_core::classify::engine::{Engine, Unit};
use asset_core::classify::schema::ClassRules;
use asset_core::classify::tagfile::{self, TagFile, TagFileHeader, TagSource};
use asset_core::classify::{Label, CONF_CLASSIFIED, CONF_FINAL};
use asset_core::index::build::{self, PackRows};
use asset_core::index::schema as ischema;
use asset_core::lock::{CatalogLock, DEFAULT_WAIT};
use asset_core::paths::Roots;
use asset_core::rules::RulePacks;
use asset_core::search::lists::Taxonomy;
use serde::{Deserialize, Serialize};

use crate::config::Config;
use crate::reader::{map_core, map_data, sync_index};
use crate::CatalogError;

/// Environment override of the catalog-lock wait in milliseconds (tests; default 10 s, §4.0).
pub const ENV_LOCK_WAIT_MS: &str = "ASSETARIUM_LOCK_WAIT_MS";

#[derive(Clone, Debug, Default)]
pub struct RulesRunRequest {
    pub packs: Vec<String>,
    /// Override the embedded rule packs (development).
    pub rules_dir: Option<std::path::PathBuf>,
    /// Report only; write nothing.
    pub dry_run: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct RulesPackReport {
    pub pack: String,
    pub rules_version: String,
    /// Active assets of the pack.
    pub assets: u64,
    /// Assets that get no category by design: rule-pack exclusions (`excluded_names`,
    /// `excluded_exts`) and kind-only kinds (sheet, texture, font, source, document, archive,
    /// other). `final + classified + residual = assets - excluded`.
    pub excluded: u64,
    /// conf >= 0.9
    pub final_labels: u64,
    /// 0.7 <= conf < 0.9
    pub classified: u64,
    pub provisional: u64,
    pub residual: u64,
    /// Residual families (one LLM decision each) and sheets of 24 they need.
    pub residual_families: u64,
    pub residual_sheets: u64,
    /// Lines whose effective value changed versus the previous file.
    pub changed: u64,
    pub written: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct RulesRunReport {
    pub packs: Vec<RulesPackReport>,
    pub warnings: Vec<String>,
}

/// The catalog lock, waiting `ASSETARIUM_LOCK_WAIT_MS` (default 10 s) before `Locked` (exit 5).
pub(crate) fn lock_catalog(catalog: &Path) -> Result<CatalogLock, CatalogError> {
    let wait = std::env::var(ENV_LOCK_WAIT_MS)
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .map_or(DEFAULT_WAIT, Duration::from_millis);
    CatalogLock::acquire(catalog, wait).map_err(map_core)
}

/// Removes the scratch catalog view when dropped.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

static SCRATCH_N: AtomicU64 = AtomicU64::new(0);

/// A fresh folder under the machine-local data folder (never inside the catalog or a pack).
pub(crate) fn scratch_dir(cfg: &Config, what: &str) -> Result<PathBuf, CatalogError> {
    let n = SCRATCH_N.fetch_add(1, Ordering::Relaxed);
    let dir = cfg
        .data_dir
        .join("tmp")
        .join(format!("{what}-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

fn link_or_copy(from: &Path, to: &Path) -> std::io::Result<()> {
    if std::fs::hard_link(from, to).is_ok() {
        return Ok(());
    }
    std::fs::copy(from, to).map(|_| ())
}

/// Rows of one pack with Tier-0 kinds and facts only: the index build run over a scratch view
/// of the pack folder that has the ledger, `pack.yaml` and manifests but no tag files, so the
/// kinds are not yet refined by an earlier run (a second run must give the same labels).
pub(crate) fn load_tier0(
    cfg: &Config,
    catalog: &Path,
    slug: &str,
) -> Result<Option<PackRows>, CatalogError> {
    let src = build::packs_dir(catalog).join(slug);
    let tmp = scratch_dir(cfg, "tier0")?;
    let _guard = Scratch(tmp.clone());
    let dst = tmp.join(build::PACKS_DIR).join(slug);
    std::fs::create_dir_all(&dst)?;
    for name in [build::LEDGER_NAME, "pack.yaml"] {
        let f = src.join(name);
        if f.is_file() {
            link_or_copy(&f, &dst.join(name))?;
        }
    }
    let rel = src.join("releases");
    if rel.is_dir() {
        std::fs::create_dir_all(dst.join("releases"))?;
        for e in std::fs::read_dir(&rel)? {
            let e = e?;
            if e.file_type()?.is_file() {
                link_or_copy(&e.path(), &dst.join("releases").join(e.file_name()))?;
            }
        }
    }
    let cache = if cfg.cache.is_file() {
        ischema::open_cache(&cfg.cache).ok()
    } else {
        None
    };
    let roots = Roots::load(&cfg.roots).ok();
    build::load_pack_with(&tmp, slug, "", cache.as_ref(), roots.as_ref()).map_err(map_data)
}

const KIND_ONLY_PREFIX: &str = "kind-only:";
/// Items of one residual sheet (S4, plan section 5).
const SHEET_CELLS: u64 = 24;

fn round2(x: f32) -> f32 {
    (x.clamp(0.0, 1.0) * 100.0).round() / 100.0
}

/// Folders between the sub-pack folder and the file, format folders removed.
fn unit_folders<'a>(
    rel: &'a str,
    subpack_folder: &str,
    rules: &asset_core::rules::RulePack,
) -> Vec<&'a str> {
    let mut segs: Vec<&str> = rel.split('/').collect();
    segs.pop();
    if !subpack_folder.is_empty() && segs.first().is_some_and(|s| *s == subpack_folder) {
        segs.remove(0);
    }
    segs.retain(|s| rules.format_dir(s).is_none());
    segs
}

struct Computed {
    lines: Vec<Label>,
    report: RulesPackReport,
    warnings: Vec<String>,
}

fn compute_pack(
    cfg: &Config,
    catalog: &Path,
    slug: &str,
    rows: &PackRows,
    packs: &RulePacks,
    rules_dir: Option<&Path>,
    taxonomy: &Taxonomy,
) -> Result<Computed, CatalogError> {
    let _ = cfg;
    let rules_name = rows
        .pack
        .as_ref()
        .and_then(|p| p.rules.clone())
        .unwrap_or_else(|| "default".to_owned());
    let class_rules = ClassRules::resolve(&rules_name, rules_dir).map_err(map_core)?;
    let engine = Engine::new(&class_rules, taxonomy).map_err(map_core)?;
    let grouping = packs.resolve(&rules_name).map_err(map_core)?;
    let _ = catalog;

    // primary representation (smallest path) per asset
    let mut primary: HashMap<usize, usize> = HashMap::new();
    for r in &rows.representations {
        let cand = &rows.files[r.file].rel_path;
        match primary.get(&r.asset) {
            Some(&cur) if rows.files[cur].rel_path <= *cand => {}
            _ => {
                primary.insert(r.asset, r.file);
            }
        }
    }

    let mut report = RulesPackReport {
        pack: slug.to_owned(),
        rules_version: class_rules.version.clone(),
        assets: 0,
        excluded: 0,
        final_labels: 0,
        classified: 0,
        provisional: 0,
        residual: 0,
        residual_families: 0,
        residual_sheets: 0,
        changed: 0,
        written: false,
    };
    let mut lines: Vec<Label> = Vec::new();
    let mut kind_only: Vec<bool> = Vec::new();
    let mut residual_fams: BTreeSet<String> = BTreeSet::new();
    for (ai, a) in rows.assets.iter().enumerate() {
        if !a.active {
            continue;
        }
        report.assets += 1;
        let file = primary.get(&ai).map(|&f| &rows.files[f]);
        let subpack_folder = a
            .subpack
            .and_then(|i| rows.subpacks.get(i))
            .map_or("", |s| s.folder.as_str());
        let folders = file
            .map(|f| unit_folders(&f.rel_path, subpack_folder, &grouping))
            .unwrap_or_default();
        let ext = file.and_then(|f| f.ext.as_deref());
        let blob = file
            .map(|f| f.hash.as_str())
            .filter(|h| h.starts_with("b3:"));
        let unit = Unit {
            asset: &a.id,
            name: &a.name,
            media: &a.media,
            tier0_kind: &a.kind,
            subpack_folder,
            folders,
            ext,
            facts: None,
            blob,
        };
        if engine.excluded(&unit) {
            report.excluded += 1;
            continue;
        }
        let mut label = engine.classify(&unit);
        label.conf = round2(label.conf);
        if label
            .rule
            .as_deref()
            .is_some_and(|r| r.starts_with(KIND_ONLY_PREFIX))
        {
            lines.push(label);
            kind_only.push(true);
            continue;
        }
        lines.push(label);
        kind_only.push(false);
    }
    let mut warnings = Vec::new();
    let dropped = tagfile::drop_out_of_taxonomy(&mut lines, taxonomy);
    if dropped.total() > 0 {
        warnings.push(format!(
            "{slug}: dropped {} value(s) outside the taxonomy (kinds {}, categories {}, facets {}); check the rule pack",
            dropped.total(),
            dropped.kinds,
            dropped.categories,
            dropped.facets
        ));
    }
    // Counted after the drops, so the report describes what the file holds (WP-55).
    for (label, kind_only) in lines.iter().zip(&kind_only) {
        if *kind_only {
            report.excluded += 1;
            continue;
        }
        let categorised = label.category.is_some();
        if categorised && label.conf >= CONF_FINAL {
            report.final_labels += 1;
        } else if categorised && label.conf >= CONF_CLASSIFIED {
            report.classified += 1;
        } else {
            report.residual += 1;
            if let Some(f) = &label.family {
                residual_fams.insert(f.clone());
            }
        }
        if categorised && label.provisional {
            report.provisional += 1;
        }
    }
    report.residual_families = residual_fams.len() as u64;
    report.residual_sheets = report.residual_families.div_ceil(SHEET_CELLS);
    lines.sort_by(|a, b| a.a.cmp(&b.a));
    Ok(Computed {
        lines,
        report,
        warnings,
    })
}

/// How many lines differ from the previous file (new, changed or removed IDs).
fn count_changed(prev: Option<&TagFile>, now: &[Label]) -> u64 {
    let Some(prev) = prev else {
        return now.len() as u64;
    };
    let old: BTreeMap<&str, &Label> = prev.lines.iter().map(|l| (l.a.as_str(), l)).collect();
    let mut n = 0u64;
    let mut seen = 0usize;
    for l in now {
        match old.get(l.a.as_str()) {
            Some(o) => {
                seen += 1;
                if *o != l {
                    n += 1;
                }
            }
            None => n += 1,
        }
    }
    n + (old.len() - seen) as u64
}

pub fn run_rules(cfg: &Config, req: &RulesRunRequest) -> Result<RulesRunReport, CatalogError> {
    let catalog = cfg.catalog()?.to_path_buf();
    let all = build::list_pack_slugs(&catalog).map_err(map_data)?;
    let targets: Vec<String> = if req.packs.is_empty() {
        all.clone()
    } else {
        for p in &req.packs {
            if !all.contains(p) {
                return Err(CatalogError::NotFound(format!("no pack {p:?}")));
            }
        }
        let mut t = req.packs.clone();
        t.dedup();
        t
    };
    let taxonomy = Taxonomy::load(&catalog);
    let mut packs = RulePacks::embedded();
    if let Some(dir) = &req.rules_dir {
        packs.load_dir(dir).map_err(map_core)?;
    }
    let clock = crate::ingest::clock_from_env();
    let mut report = RulesRunReport {
        packs: Vec::new(),
        warnings: Vec::new(),
    };
    let mut wrote_any = false;
    for slug in &targets {
        let Some(rows) = load_tier0(cfg, &catalog, slug)? else {
            report
                .warnings
                .push(format!("{slug}: no ledger yet; nothing to classify"));
            continue;
        };
        let c = compute_pack(
            cfg,
            &catalog,
            slug,
            &rows,
            &packs,
            req.rules_dir.as_deref(),
            &taxonomy,
        )?;
        report.warnings.extend(c.warnings);
        let mut pr = c.report;
        let path = build::packs_dir(&catalog)
            .join(slug)
            .join(tagfile::RULES_FILE);
        let header = TagFileHeader {
            format: tagfile::TAGS_FORMAT,
            pack: slug.clone(),
            source: TagSource::Rules,
            rules_version: Some(pr.rules_version.clone()),
            model: None,
            prompt: None,
            taxonomy: taxonomy.version.clone(),
            batches: Vec::new(),
            accepted: None,
            created: String::new(),
        };
        // Lock only for the compare and the write; the labels were computed without it.
        let lock = if req.dry_run {
            None
        } else {
            Some(lock_catalog(&catalog)?)
        };
        let prev = tagfile::read(&path).map_err(map_data)?;
        pr.changed = count_changed(prev.as_ref(), &c.lines);
        if !req.dry_run {
            let same = prev.as_ref().is_some_and(|p| {
                let mut h = header.clone();
                h.created = p.header.created.clone();
                p.header == h && p.lines == c.lines
            });
            if !same {
                let file = TagFile {
                    header,
                    lines: c.lines,
                };
                tagfile::write(&path, &file, clock.as_ref()).map_err(map_core)?;
                pr.written = true;
                wrote_any = true;
            }
        }
        drop(lock);
        report.packs.push(pr);
    }
    if wrote_any {
        let roots = Roots::load(&cfg.roots).unwrap_or_default();
        match sync_index(&catalog, cfg, roots) {
            Ok(rep) => {
                for (slug, msg) in rep.errors {
                    report
                        .warnings
                        .push(format!("index: pack {slug} could not be read: {msg}"));
                }
            }
            Err(e) => report.warnings.push(format!(
                "index_not_updated: the tag files are written but the index could not be synced ({e}); run `scan`"
            )),
        }
    }
    Ok(report)
}
