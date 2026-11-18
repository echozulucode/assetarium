//! Audits (§19.4.6): a deterministic sample, human verdicts, an accuracy report and acceptance of
//! an LLM run. Files (all under `packs/<p>/audits/`, committed): `<id>.sample.ndjson` (generated),
//! `<id>.verdicts.yaml` (authored: the curator's judgement), `<id>.report.json` (generated).
//! Contact sheets go to `<data>/audits/<id>/` (machine-local). Owner: WP-53.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use asset_core::classify::tagfile::{self, Acceptance, TagFile};
use asset_core::classify::Label;
use asset_core::index::build;
use asset_core::ledger::Ledger;
use asset_core::paths::Roots;
use asset_core::yamlio;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::rules_run::lock_catalog;
use crate::config::Config;
use crate::preview::{PreviewOptions, PreviewService};
use crate::reader::{map_core, map_data, sync_index, CatalogReader};
use crate::CatalogError;

const SHEET_CELLS: usize = 24;
const MAX_SAMPLE: usize = 5000;
/// `audit accept` needs this many judged items, or the whole sample when it is smaller.
pub const DEFAULT_MIN_JUDGED: usize = 50;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum AuditSource {
    Rules,
    Llm,
}

#[derive(Clone, Debug)]
pub struct AuditSampleRequest {
    pub pack: String,
    pub source: AuditSource,
    /// Default 200 (plan §5).
    pub n: usize,
    /// Sampling seed (default: BLAKE3 of the source file bytes, so the same run gives the same
    /// sample).
    pub seed: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct AuditSample {
    pub audit: String,
    pub pack: String,
    pub source: AuditSource,
    pub items: u32,
    pub sample_file: String,
    pub verdicts_file: String,
    pub sheets: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct AuditReport {
    pub audit: String,
    pub judged: u32,
    pub correct: u32,
    pub accuracy: f32,
    /// Per field (`kind`, `category`): accuracy.
    pub by_field: Vec<(String, f32)>,
    pub disagreements: Vec<AuditDisagreement>,
    /// Verdict IDs that are not in the sample (ignored in the counts).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unknown_verdicts: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct AuditDisagreement {
    pub id: String,
    pub name: String,
    pub field: String,
    pub labelled: Option<String>,
    pub verdict: Option<String>,
    pub rule: Option<String>,
}

impl AuditSource {
    fn file(self) -> &'static str {
        match self {
            AuditSource::Rules => tagfile::RULES_FILE,
            AuditSource::Llm => tagfile::LLM_FILE,
        }
    }
    fn name(self) -> &'static str {
        match self {
            AuditSource::Rules => "rules",
            AuditSource::Llm => "llm",
        }
    }
}

/// A line of `<id>.sample.ndjson` after its header.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct SampleItem {
    a: String,
    name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    category: Option<String>,
    conf: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    rule: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    family: Option<String>,
    /// 1-based sheet number and cell as drawn in `<data>/audits/<id>/sheet-NNN.png` (from the
    /// legend of the sheet; 0 when the asset could not be drawn).
    sheet: u32,
    cell: u32,
}

fn pack_dir(catalog: &Path, pack: &str) -> Result<PathBuf, CatalogError> {
    let dir = build::packs_dir(catalog).join(pack);
    if pack.is_empty() || pack.contains(['/', '\\']) || !dir.is_dir() {
        return Err(CatalogError::NotFound(format!(
            "no pack {:?}",
            pack.chars().take(64).collect::<String>()
        )));
    }
    Ok(dir)
}

fn check_audit_id(id: &str) -> Result<(), CatalogError> {
    if id.is_empty()
        || id.len() > 64
        || !id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
    {
        return Err(CatalogError::Invalid(format!(
            "not an audit id: {:?}",
            id.chars().take(40).collect::<String>()
        )));
    }
    Ok(())
}

fn hash_of_lines(text: &str) -> String {
    let rest = text.split_once('\n').map_or("", |(_, r)| r);
    blake3::hash(rest.as_bytes()).to_hex().to_string()
}

fn key_hash(seed: u64, id: &str) -> [u8; 8] {
    let mut h = blake3::Hasher::new();
    h.update(&seed.to_le_bytes());
    h.update(id.as_bytes());
    let mut out = [0u8; 8];
    out.copy_from_slice(&h.finalize().as_bytes()[..8]);
    out
}

pub fn sample(cfg: &Config, req: &AuditSampleRequest) -> Result<AuditSample, CatalogError> {
    let catalog = cfg.catalog()?.to_path_buf();
    let dir = pack_dir(&catalog, &req.pack)?;
    if req.n == 0 || req.n > MAX_SAMPLE {
        return Err(CatalogError::Invalid(format!(
            "--n must be 1..={MAX_SAMPLE}"
        )));
    }
    let src = dir.join(req.source.file());
    let bytes = std::fs::read(&src).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            CatalogError::NotFound(format!(
                "{} has no {}; run `classify` first",
                req.pack,
                req.source.file()
            ))
        } else {
            CatalogError::Io(e)
        }
    })?;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    let tf = tagfile::read(&src).map_err(map_data)?.ok_or_else(|| {
        CatalogError::NotFound(format!("{} has no {}", req.pack, req.source.file()))
    })?;
    let seed = req.seed.unwrap_or_else(|| {
        let h = blake3::hash(&bytes);
        let mut b = [0u8; 8];
        b.copy_from_slice(&h.as_bytes()[..8]);
        u64::from_le_bytes(b)
    });
    let mut cands: Vec<&Label> = tf.lines.iter().filter(|l| l.category.is_some()).collect();
    cands.sort_by_key(|l| (key_hash(seed, &l.a), l.a.clone()));
    cands.truncate(req.n);

    let names: HashMap<String, String> = {
        let lp = dir.join(build::LEDGER_NAME);
        let t = std::fs::read_to_string(&lp)?;
        let ledger = Ledger::parse(&t, &lp.display().to_string()).map_err(map_data)?;
        ledger
            .entries
            .into_iter()
            .map(|e| (e.id.to_string(), e.name))
            .collect()
    };

    let id_hash = {
        let mut h = blake3::Hasher::new();
        h.update(&bytes);
        h.update(&seed.to_le_bytes());
        h.update(&(req.n as u64).to_le_bytes());
        h.finalize().to_hex().to_string()
    };
    let audit = format!("{}-{}", req.source.name(), &id_hash[..8]);
    let clock = crate::ingest::clock_from_env();
    let items: Vec<SampleItem> = cands
        .iter()
        .map(|l| SampleItem {
            a: l.a.clone(),
            name: names.get(&l.a).cloned().unwrap_or_default(),
            kind: l.kind.clone(),
            category: l.category.clone(),
            conf: l.conf,
            rule: l.rule.clone(),
            family: l.family.clone(),
            // Filled from the drawn sheets' legends below (0 = not on any sheet).
            sheet: 0,
            cell: 0,
        })
        .collect();

    // Machine-local sheets for the reviewer. A cell's sheet and number come from the legend of the
    // sheet that was drawn, never from the position in the sample: an ID that does not resolve
    // drops out of its sheet and shifts the cells after it (WP-55 L4).
    let mut items = items;
    let mut sheets = Vec::new();
    if !items.is_empty() {
        let sdir = cfg.data_dir.join("audits").join(&audit);
        std::fs::create_dir_all(&sdir)?;
        let reader = CatalogReader::open(cfg)?;
        let svc = PreviewService::new(cfg)?;
        let opts = PreviewOptions::default();
        for (si, chunk) in items.chunks_mut(SHEET_CELLS).enumerate() {
            let ids: Vec<String> = chunk.iter().map(|i| i.a.clone()).collect();
            match svc.sheet(&reader, &ids, &opts) {
                Ok(sh) => {
                    let p = sdir.join(format!("sheet-{:03}.png", si + 1));
                    std::fs::write(&p, &sh.png)?;
                    sheets.push(p.display().to_string());
                    let at: HashMap<&str, u32> = sh
                        .legend
                        .cells
                        .iter()
                        .map(|c| (c.id.as_str(), c.cell))
                        .collect();
                    for it in chunk.iter_mut() {
                        if let Some(c) = at.get(it.a.as_str()) {
                            it.sheet = si as u32 + 1;
                            it.cell = *c;
                        }
                    }
                }
                Err(e) => tracing::warn!("audit {audit}: sheet {} not drawn: {e}", si + 1),
            }
        }
    }

    let audits = dir.join("audits");
    let sample_path = audits.join(format!("{audit}.sample.ndjson"));
    let verdicts_path = audits.join(format!("{audit}.verdicts.yaml"));
    {
        let _lock = lock_catalog(&catalog)?;
        std::fs::create_dir_all(&audits)?;
        let header = json!({
            "$audit": 1, "id": audit, "pack": req.pack, "source": req.source.name(),
            "seed": seed, "n": req.n, "lines": hash_of_lines(&text),
            "created": clock.now_utc(),
        });
        let mut out =
            serde_json::to_string(&header).map_err(|e| CatalogError::Invalid(e.to_string()))?;
        out.push('\n');
        for it in &items {
            out.push_str(
                &serde_json::to_string(it).map_err(|e| CatalogError::Invalid(e.to_string()))?,
            );
            out.push('\n');
        }
        asset_core::lock::atomic_write(&sample_path, out.as_bytes()).map_err(map_core)?;
        if !verdicts_path.exists() {
            // Authored: created once, empty, never overwritten.
            yamlio::create_yaml(&verdicts_path, &json!({ "assetarium": 1, "verdicts": {} }))
                .map_err(map_core)?;
        }
    }
    Ok(AuditSample {
        audit,
        pack: req.pack.clone(),
        source: req.source,
        items: items.len() as u32,
        sample_file: format!(
            "packs/{}/audits/{}.sample.ndjson",
            req.pack,
            sample_path_stem(&sample_path)
        ),
        verdicts_file: format!(
            "packs/{}/audits/{}.verdicts.yaml",
            req.pack,
            sample_path_stem(&verdicts_path)
        ),
        sheets,
    })
}

fn sample_path_stem(p: &Path) -> String {
    // `<id>.sample.ndjson` / `<id>.verdicts.yaml` -> `<id>`
    p.file_name()
        .and_then(|n| n.to_str())
        .and_then(|n| n.split('.').next())
        .unwrap_or("")
        .to_owned()
}

struct Loaded {
    source: String,
    lines_hash: String,
    items: Vec<SampleItem>,
}

fn load_sample(dir: &Path, audit: &str) -> Result<Loaded, CatalogError> {
    check_audit_id(audit)?;
    let p = dir.join("audits").join(format!("{audit}.sample.ndjson"));
    let text = std::fs::read_to_string(&p).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            CatalogError::NotFound(format!("no audit {audit:?}; run `audit sample` first"))
        } else {
            CatalogError::Io(e)
        }
    })?;
    let mut lines = text.lines().filter(|l| !l.trim().is_empty());
    let head: Value = serde_json::from_str(lines.next().unwrap_or("{}"))
        .map_err(|e| CatalogError::Invalid(format!("{}: {e}", p.display())))?;
    let source = head["source"].as_str().unwrap_or("").to_owned();
    let lines_hash = head["lines"].as_str().unwrap_or("").to_owned();
    let mut items = Vec::new();
    for l in lines {
        items.push(
            serde_json::from_str::<SampleItem>(l)
                .map_err(|e| CatalogError::Invalid(format!("{}: {e}", p.display())))?,
        );
    }
    Ok(Loaded {
        source,
        lines_hash,
        items,
    })
}

#[derive(Deserialize, Default)]
struct VerdictsFile {
    #[serde(default)]
    verdicts: BTreeMap<String, Verdict>,
}

#[derive(Deserialize, Default)]
struct Verdict {
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    category: Option<String>,
    #[serde(default)]
    ok: bool,
    #[serde(default)]
    #[allow(dead_code)]
    note: Option<String>,
}

fn round4(x: f32) -> f32 {
    (x * 10_000.0).round() / 10_000.0
}

fn build_report(audit: &str, l: &Loaded, v: &VerdictsFile) -> AuditReport {
    let mut judged = 0u32;
    let mut correct = 0u32;
    let (mut kind_n, mut kind_ok, mut cat_n, mut cat_ok) = (0u32, 0u32, 0u32, 0u32);
    let mut dis = Vec::new();
    for it in &l.items {
        let Some(vd) = v.verdicts.get(&it.a) else {
            continue;
        };
        judged += 1;
        // `ok: true` confirms the labelled kind and category. `ok: false` marks the field(s)
        // the verdict names (a differing kind and/or category); with neither named, the
        // category is the wrong field.
        let named = vd.kind.is_some() || vd.category.is_some();
        let kind_wrong = !vd.ok
            && vd
                .kind
                .as_ref()
                .is_some_and(|k| Some(k) != it.kind.as_ref());
        let cat_wrong = !vd.ok
            && (vd
                .category
                .as_ref()
                .is_some_and(|c| Some(c) != it.category.as_ref())
                || !named);
        if it.kind.is_some() {
            kind_n += 1;
            kind_ok += u32::from(!kind_wrong);
        }
        cat_n += 1;
        cat_ok += u32::from(!cat_wrong);
        if vd.ok {
            correct += 1;
        }
        for (field, wrong, labelled, said) in [
            ("kind", kind_wrong, &it.kind, &vd.kind),
            ("category", cat_wrong, &it.category, &vd.category),
        ] {
            if wrong {
                dis.push(AuditDisagreement {
                    id: it.a.clone(),
                    name: it.name.clone(),
                    field: field.to_owned(),
                    labelled: labelled.clone(),
                    verdict: said.clone(),
                    rule: it.rule.clone(),
                });
            }
        }
        if !vd.ok && !kind_wrong && !cat_wrong {
            // named values that equal the labels but `ok: false`: still a disagreement
            dis.push(AuditDisagreement {
                id: it.a.clone(),
                name: it.name.clone(),
                field: "category".to_owned(),
                labelled: it.category.clone(),
                verdict: vd.category.clone(),
                rule: it.rule.clone(),
            });
        }
    }
    let ratio = |a: u32, b: u32| {
        if b == 0 {
            0.0
        } else {
            round4(a as f32 / b as f32)
        }
    };
    // A dimension with no verdicts is left out rather than reported as 0.0000.
    let mut by_field = Vec::new();
    if kind_n > 0 {
        by_field.push(("kind".to_owned(), ratio(kind_ok, kind_n)));
    }
    if cat_n > 0 {
        by_field.push(("category".to_owned(), ratio(cat_ok, cat_n)));
    }
    let in_sample: std::collections::BTreeSet<&str> =
        l.items.iter().map(|i| i.a.as_str()).collect();
    let unknown_verdicts: Vec<String> = v
        .verdicts
        .keys()
        .filter(|k| !in_sample.contains(k.as_str()))
        .cloned()
        .collect();
    AuditReport {
        audit: audit.to_owned(),
        judged,
        correct,
        accuracy: ratio(correct, judged),
        by_field,
        disagreements: dis,
        unknown_verdicts,
    }
}

fn read_verdicts(dir: &Path, audit: &str) -> Result<VerdictsFile, CatalogError> {
    let p = dir.join("audits").join(format!("{audit}.verdicts.yaml"));
    if !p.is_file() {
        return Ok(VerdictsFile::default());
    }
    yamlio::load_yaml(&p).map_err(map_data)
}

/// Accuracy of the judged sample items; writes `<id>.report.json`.
pub fn report(cfg: &Config, pack: &str, audit: &str) -> Result<AuditReport, CatalogError> {
    let catalog = cfg.catalog()?.to_path_buf();
    let dir = pack_dir(&catalog, pack)?;
    let l = load_sample(&dir, audit)?;
    let v = read_verdicts(&dir, audit)?;
    let r = build_report(audit, &l, &v);
    let mut out =
        serde_json::to_string_pretty(&r).map_err(|e| CatalogError::Invalid(e.to_string()))?;
    out.push('\n');
    let _lock = lock_catalog(&catalog)?;
    asset_core::lock::atomic_write(
        &dir.join("audits").join(format!("{audit}.report.json")),
        out.as_bytes(),
    )
    .map_err(map_core)?;
    Ok(r)
}

/// LLM audits only: when accuracy >= `min_accuracy` (default 0.9), set `accepted` in the
/// `tags.llm.ndjson` header; the index then stops marking those labels provisional.
/// Below the threshold nothing is written and the report is returned (the caller compares
/// `accuracy` with the threshold; the CLI exits 4). An audit of a tag file that has changed
/// since the sample is refused (`Conflict`). Fewer judged items than `min_judged` (default
/// `min(sample size, 50)`) is refused too (`Denied`, nothing written): one verdict is not an
/// audit (WP-55 M4).
pub fn accept(
    cfg: &Config,
    pack: &str,
    audit: &str,
    min_accuracy: f32,
    min_judged: Option<u32>,
) -> Result<AuditReport, CatalogError> {
    let catalog = cfg.catalog()?.to_path_buf();
    let dir = pack_dir(&catalog, pack)?;
    let l = load_sample(&dir, audit)?;
    if l.source != "llm" {
        return Err(CatalogError::Invalid(
            "audit accept applies to LLM audits only".into(),
        ));
    }
    let v = read_verdicts(&dir, audit)?;
    let r = build_report(audit, &l, &v);
    let need = min_judged
        .unwrap_or_else(|| u32::try_from(l.items.len().min(DEFAULT_MIN_JUDGED)).unwrap_or(0))
        .max(1);
    if r.judged == 0 {
        return Err(CatalogError::Denied(format!(
            "audit {audit} has no verdicts; fill in audits/{audit}.verdicts.yaml and try again"
        )));
    }
    if r.judged < need {
        return Err(CatalogError::Denied(format!(
            "audit {audit} has {} judged item(s); at least {need} are needed to accept \
(--min-judged changes this)",
            r.judged
        )));
    }
    if r.accuracy < min_accuracy {
        return Ok(r);
    }
    let path = dir.join(tagfile::LLM_FILE);
    let clock = crate::ingest::clock_from_env();
    {
        let _lock = lock_catalog(&catalog)?;
        let text = std::fs::read_to_string(&path)?;
        if hash_of_lines(&text) != l.lines_hash {
            return Err(CatalogError::Conflict(format!(
                "{} changed since audit {audit} was sampled; sample again",
                tagfile::LLM_FILE
            )));
        }
        let mut tf: TagFile = tagfile::read(&path)
            .map_err(map_data)?
            .ok_or_else(|| CatalogError::NotFound(format!("{} is gone", tagfile::LLM_FILE)))?;
        tf.header.accepted = Some(Acceptance {
            audit: audit.to_owned(),
            accuracy: r.accuracy,
            sample: r.judged,
        });
        tagfile::write(&path, &tf, clock.as_ref()).map_err(map_core)?;
    }
    let roots = Roots::load(&cfg.roots).unwrap_or_default();
    if let Err(e) = sync_index(&catalog, cfg, roots) {
        tracing::warn!("index not synced after accept: {e}");
    }
    Ok(r)
}
