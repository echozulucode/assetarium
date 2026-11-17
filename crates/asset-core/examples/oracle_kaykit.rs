//! Phase 1 acceptance (implementation-plan §5.6): `just oracle-kaykit ROOT OKF`. Owner: WP-13.
//!
//! cargo run --release -p asset-core --example oracle_kaykit -- ROOT OKF \
//!     [--files manifest.ndjson] [--state DIR] [--budget-secs N] [--chunk N]
//!
//! `--files` is an S1 manifest (`{"size":..,"sha256":..,"blake3":..,"path":..}` per line) so the
//! 28k files are not walked. Reference-bearing files are read and parsed until the budget is spent;
//! each result is appended to `DIR/refs.ndjson` and the next run resumes. When every file is done,
//! grouping runs and is compared with OKF. Exit 0 = all match, 1 = mismatch, 2 = incomplete.
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

use asset_core::group::{group_with_refs, GroupFile, GroupResult};
use asset_core::refs::{self, RefsResult};
use asset_core::relpath::RelPath;
use asset_core::rules::RulePacks;
use asset_core::types::{ContentHash, Media, Sha256Hash, SubpackId};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// Numbers from §5.6.
#[derive(Clone, Debug)]
pub struct Expected {
    pub model_assets: usize,
    pub refs_total: usize,
    pub gltf_buffer: usize,
    pub gltf_image: usize,
    pub obj_mtllib: usize,
    pub mtl_map: usize,
}

impl Expected {
    pub fn kaykit() -> Self {
        Self {
            model_assets: 4778,
            refs_total: 18219,
            gltf_buffer: 4324,
            gltf_image: 4437,
            obj_mtllib: 4659,
            mtl_map: 4799,
        }
    }
}

#[derive(Debug)]
pub enum Outcome {
    Match(Value),
    Mismatch(Value),
    Incomplete(Value),
}

impl Outcome {
    pub fn code(&self) -> i32 {
        match self {
            Outcome::Match(_) => 0,
            Outcome::Mismatch(_) => 1,
            Outcome::Incomplete(_) => 2,
        }
    }
    pub fn report(&self) -> &Value {
        match self {
            Outcome::Match(v) | Outcome::Mismatch(v) | Outcome::Incomplete(v) => v,
        }
    }
}

#[derive(Serialize, Deserialize)]
struct StateLine {
    path: String,
    size: u64,
    /// The manifest identity of the file when it was parsed; a changed value invalidates the line.
    id: String,
    result: RefsResult,
}

struct ManifestFile {
    file: GroupFile,
    id: String,
}

/// Python `str.casefold()` for the characters that differ from `to_lowercase()`.
pub fn casefold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\u{df}' | '\u{1e9e}' => out.push_str("ss"),
            '\u{3c2}' => out.push('\u{3c3}'),
            '\u{17f}' => out.push('s'),
            '\u{130}' => out.push_str("i\u{307}"),
            c => out.extend(c.to_lowercase()),
        }
    }
    out
}

fn parse_manifest(path: &Path) -> Result<(Vec<ManifestFile>, usize, usize), String> {
    let f = fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let (mut files, mut ignored, mut unindexable) = (Vec::new(), 0, 0);
    for line in BufReader::new(f).lines() {
        let line = line.map_err(|e| e.to_string())?;
        if line.trim().is_empty() {
            continue;
        }
        let v: Value = serde_json::from_str(&line).map_err(|e| format!("manifest line: {e}"))?;
        let p = v["path"].as_str().ok_or("manifest line without path")?;
        if p.to_lowercase().ends_with(".url") {
            ignored += 1;
            continue;
        }
        let Ok(rel) = RelPath::parse(p) else {
            unindexable += 1;
            continue;
        };
        let hash = v["blake3"]
            .as_str()
            .and_then(|h| format!("b3:{h}").parse::<ContentHash>().ok())
            .or_else(|| {
                v["sha256"]
                    .as_str()
                    .and_then(|h| Sha256Hash::from_hex(h).ok())
                    .map(ContentHash::Sha256)
            });
        let size = v["size"].as_u64().unwrap_or(0);
        let id = format!(
            "{size}:{}",
            v["blake3"].as_str().or(v["sha256"].as_str()).unwrap_or("")
        );
        files.push(ManifestFile {
            file: GroupFile {
                path: rel,
                size,
                hash,
            },
            id,
        });
    }
    Ok((files, ignored, unindexable))
}

fn walk_root(root: &Path) -> Result<Vec<ManifestFile>, String> {
    let mut out = Vec::new();
    for e in walkdir::WalkDir::new(root).follow_links(false) {
        let e = e.map_err(|e| e.to_string())?;
        if !e.file_type().is_file()
            || e.path()
                .extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("url"))
        {
            continue;
        }
        if let Ok(rel) = RelPath::from_fs(root, e.path()) {
            let size = e.metadata().map(|m| m.len()).unwrap_or(0);
            out.push(ManifestFile {
                file: GroupFile {
                    path: rel,
                    size,
                    hash: None,
                },
                id: size.to_string(),
            });
        }
    }
    Ok(out)
}

fn load_state(dir: &Path) -> HashMap<String, StateLine> {
    let mut m = HashMap::new();
    if let Ok(f) = fs::File::open(dir.join("refs.ndjson")) {
        for line in BufReader::new(f).lines().map_while(Result::ok) {
            if let Ok(s) = serde_json::from_str::<StateLine>(&line) {
                m.insert(s.path.clone(), s);
            }
        }
    }
    m
}

struct Okf {
    /// casefolded logical_key -> formats
    assets: BTreeMap<String, BTreeMap<String, u64>>,
    raw_keys: Vec<String>,
    edges: BTreeMap<String, usize>,
}

fn read_okf(dir: &Path) -> Result<Okf, String> {
    let p = dir.join("analysis/models/logical-assets.ndjson");
    let f = fs::File::open(&p).map_err(|e| format!("{}: {e}", p.display()))?;
    let mut o = Okf {
        assets: BTreeMap::new(),
        raw_keys: Vec::new(),
        edges: BTreeMap::new(),
    };
    for line in BufReader::new(f).lines() {
        let v: Value =
            serde_json::from_str(&line.map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        let key = v["logical_key"]
            .as_str()
            .ok_or("logical_key missing")?
            .to_owned();
        let mut formats = BTreeMap::new();
        for (k, n) in v["formats"].as_object().ok_or("formats missing")? {
            formats.insert(k.clone(), n.as_u64().unwrap_or(0));
        }
        o.assets.insert(casefold(&key), formats);
        o.raw_keys.push(key);
    }
    if let Ok(f) = fs::File::open(dir.join("analysis/models/file-edges.ndjson")) {
        for line in BufReader::new(f).lines().map_while(Result::ok) {
            if let Ok(v) = serde_json::from_str::<Value>(&line) {
                *o.edges
                    .entry(v["relationship"].as_str().unwrap_or("?").to_owned())
                    .or_default() += 1;
            }
        }
    }
    Ok(o)
}

fn first<T: Clone>(v: &[T], n: usize) -> Vec<T> {
    v.iter().take(n).cloned().collect()
}

fn compare(g: &GroupResult, okf: &Okf, exp: &Expected, ignored_url: usize) -> (bool, Value) {
    let model: Vec<_> = g
        .assets
        .iter()
        .filter(|a| a.media == Media::Model)
        .collect();
    // Logical key in OKF form: the sub-pack *folder* name in place of the slug.
    let mut ours: BTreeMap<String, BTreeMap<String, u64>> = BTreeMap::new();
    let mut case_diff = Vec::new();
    for a in &model {
        let p = &a.representations[0].file.path;
        let disp = match p.top() {
            Some(top) => format!("{top}/{}", a.logical),
            None => a.logical.clone(),
        };
        if casefold(&disp) != disp.to_lowercase() {
            case_diff.push(disp.clone());
        }
        let m = ours.entry(casefold(&disp)).or_default();
        for r in &a.representations {
            *m.entry(r.format.to_string()).or_default() += 1;
        }
    }
    let ours_keys: BTreeSet<_> = ours.keys().cloned().collect();
    let okf_keys: BTreeSet<_> = okf.assets.keys().cloned().collect();
    let missing: Vec<_> = okf_keys.difference(&ours_keys).cloned().collect();
    let extra: Vec<_> = ours_keys.difference(&okf_keys).cloned().collect();
    let mut fmt_diff = Vec::new();
    for (k, f) in &ours {
        if let Some(of) = okf.assets.get(k) {
            if f != of {
                fmt_diff.push(json!({"key": k, "ours": f, "okf": of}));
            }
        }
    }
    let r = &g.report;
    let n = |m: &BTreeMap<String, usize>, k: &str| m.get(k).copied().unwrap_or(0);
    let count = |k: &str| n(&r.resolved_by_rel, k) + n(&r.embedded_by_rel, k);
    let rel = [
        ("gltf_buffers", count("gltf-buffer"), exp.gltf_buffer),
        ("gltf_images", count("gltf-image"), exp.gltf_image),
        ("obj_mtllib", count("obj-mtllib"), exp.obj_mtllib),
        ("mtl_map", count("mtl-map"), exp.mtl_map),
    ];
    let resolved_total: usize = rel.iter().map(|x| x.1).sum();
    let unresolved: usize = r.unresolved_by_reason.values().sum();
    let mut checks = BTreeMap::new();
    checks.insert("model_assets", model.len() == exp.model_assets);
    checks.insert("keys_equal_okf", missing.is_empty() && extra.is_empty());
    checks.insert("formats_equal_okf", fmt_diff.is_empty());
    checks.insert("refs_total", resolved_total == exp.refs_total);
    checks.insert("refs_by_rel", rel.iter().all(|x| x.1 == x.2));
    checks.insert("unresolved_zero", unresolved == 0);
    checks.insert("no_format_collision", r.format_collision == 0);
    checks.insert(
        "no_read_errors_or_rejects",
        r.read_errors == 0 && r.refs_rejected.is_empty(),
    );
    let ok = checks.values().all(|v| *v);
    let rel_json: BTreeMap<_, _> = rel
        .iter()
        .map(|(k, got, want)| (k.to_string(), json!({"got": got, "expected": want})))
        .collect();
    let report = json!({
        "status": if ok { "match" } else { "mismatch" },
        "checks": checks,
        "files": r.files,
        "ignored_url": ignored_url,
        "model_assets": {"got": model.len(), "expected": exp.model_assets, "okf": okf.assets.len()},
        "logical_keys": {
            "missing_in_ours": missing.len(), "extra_in_ours": extra.len(),
            "missing_sample": first(&missing, 20), "extra_sample": first(&extra, 20),
            "casefold_differs_from_to_lowercase": case_diff.len(), "casefold_sample": first(&case_diff, 20),
        },
        "formats": {"mismatches": fmt_diff.len(), "sample": first(&fmt_diff, 20)},
        "file_refs": {
            "resolved_plus_embedded_total": {"got": resolved_total, "expected": exp.refs_total},
            "by_rel": rel_json, "embedded": r.embedded_by_rel, "unresolved": unresolved,
            "unresolved_by_reason": r.unresolved_by_reason, "refs_truncated": r.refs_truncated,
            "okf_edges_by_relationship": okf.edges,
        },
        "via_sibling": {"companion_rows": r.sibling_companions, "distinct_files": r.sibling_files},
        "via_rule": r.rule_companions,
        "format_collision": r.format_collision,
        "key_collision": r.key_collision,
        "refs_rejected": r.refs_rejected, "read_errors": r.read_errors,
        "orphan_companions": r.orphan_companions, "assets_total": r.assets,
    });
    (ok, report)
}

struct Args {
    root: PathBuf,
    okf: PathBuf,
    files: Option<PathBuf>,
    state: Option<PathBuf>,
    budget_secs: u64,
    chunk: usize,
}

fn parse_args(args: &[String]) -> Result<Args, String> {
    let (mut pos, mut files, mut state, mut budget, mut chunk) =
        (Vec::new(), None, None, u64::MAX, 256usize);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut val = |name: &str| it.next().cloned().ok_or(format!("{name} needs a value"));
        match a.as_str() {
            "--files" => files = Some(PathBuf::from(val("--files")?)),
            "--state" => state = Some(PathBuf::from(val("--state")?)),
            "--budget-secs" => {
                budget = val("--budget-secs")?
                    .parse()
                    .map_err(|_| "bad --budget-secs")?
            }
            "--chunk" => chunk = val("--chunk")?.parse().map_err(|_| "bad --chunk")?,
            s if s.starts_with("--") => return Err(format!("unknown option {s}")),
            _ => pos.push(a.clone()),
        }
    }
    if pos.len() != 2 {
        return Err("usage: oracle_kaykit ROOT OKF [--files manifest.ndjson] [--state DIR] [--budget-secs N]".into());
    }
    Ok(Args {
        root: PathBuf::from(&pos[0]),
        okf: PathBuf::from(&pos[1]),
        files,
        state,
        budget_secs: budget,
        chunk: chunk.max(1),
    })
}

pub fn run(args: &[String], exp: &Expected) -> Result<Outcome, String> {
    let a = parse_args(args)?;
    let started = Instant::now();
    let (mf, ignored, unindexable) = match &a.files {
        Some(p) => parse_manifest(p)?,
        None => (walk_root(&a.root)?, 0, 0),
    };
    let okf = read_okf(&a.okf)?;
    let state_dir = a
        .state
        .clone()
        .unwrap_or_else(|| std::env::temp_dir().join("oracle_kaykit_state"));
    fs::create_dir_all(&state_dir).map_err(|e| e.to_string())?;
    let mut done = load_state(&state_dir);
    // Drop stale lines (file changed since parsed).
    let ids: HashMap<&str, &str> = mf
        .iter()
        .map(|m| (m.file.path.as_str(), m.id.as_str()))
        .collect();
    done.retain(|p, s| ids.get(p.as_str()).is_some_and(|id| *id == s.id));

    let pending: Vec<&ManifestFile> = mf
        .iter()
        .filter(|m| {
            m.file
                .path
                .ext_lower()
                .as_deref()
                .is_some_and(refs::is_ref_bearing_ext)
                && !done.contains_key(m.file.path.as_str())
        })
        .collect();
    let total_bearing = pending.len() + done.len();
    let mut out = OpenOptions::new()
        .create(true)
        .append(true)
        .open(state_dir.join("refs.ndjson"))
        .map_err(|e| e.to_string())?;
    let mut processed = 0usize;
    for chunk in pending.chunks(a.chunk) {
        // At least one chunk per run, so every run makes progress.
        if processed > 0 && started.elapsed().as_secs() >= a.budget_secs {
            break;
        }
        let lines: Vec<StateLine> = chunk
            .par_iter()
            .map(|m| {
                let abs = a.root.join(m.file.path.as_str());
                let result = match fs::read(&abs) {
                    Ok(b) if b.len() as u64 > refs::MAX_BYTES as u64 => {
                        RefsResult::failed(refs::RefsError::TooLarge)
                    }
                    Ok(b) => refs::extract(&m.file.path, &b),
                    Err(_) => RefsResult::failed(refs::RefsError::Malformed),
                };
                StateLine {
                    path: m.file.path.as_str().to_owned(),
                    size: m.file.size,
                    id: m.id.clone(),
                    result,
                }
            })
            .collect();
        for l in lines {
            writeln!(
                out,
                "{}",
                serde_json::to_string(&l).map_err(|e| e.to_string())?
            )
            .map_err(|e| e.to_string())?;
            done.insert(l.path.clone(), l);
            processed += 1;
        }
        out.flush().map_err(|e| e.to_string())?;
    }
    let remaining = total_bearing - done.len();
    if remaining > 0 {
        return Ok(Outcome::Incomplete(json!({
            "status": "incomplete", "reference_files": total_bearing, "parsed": done.len(),
            "remaining": remaining, "parsed_this_run": processed,
            "elapsed_secs": started.elapsed().as_secs_f64(), "state": state_dir.display().to_string(),
            "hint": "run again with the same --state to resume",
        })));
    }

    // Grouping: each top-level folder is its own sub-pack; slug collisions get a numeric suffix.
    let mut slugs: BTreeMap<String, String> = BTreeMap::new();
    let mut used: BTreeSet<String> = BTreeSet::new();
    for m in &mf {
        let folder = m.file.path.top().unwrap_or("_root").to_owned();
        if slugs.contains_key(&folder) {
            continue;
        }
        let mut slug = if folder == "_root" {
            "_root".to_owned()
        } else {
            asset_core::slug::slugify(&folder)
        };
        if slug.is_empty() || (slug != "_root" && slug.parse::<SubpackId>().is_err()) {
            slug = "sp".into();
        }
        let base = slug.clone();
        let mut n = 2;
        while !used.insert(slug.clone()) {
            slug = format!("{base}-{n}");
            n += 1;
        }
        slugs.insert(folder, slug);
    }
    let subpacks = |p: &RelPath| -> SubpackId {
        let f = p.top().unwrap_or("_root");
        slugs[f].parse().expect("valid sub-pack id")
    };
    let rules = RulePacks::embedded()
        .resolve("kaykit")
        .map_err(|e| e.to_string())?;
    let files: Vec<GroupFile> = mf.iter().map(|m| m.file.clone()).collect();
    let g = group_with_refs(&files, &subpacks, &rules, &mut |f| {
        done.get(f.path.as_str())
            .map(|s| s.result.clone())
            .ok_or_else(|| std::io::Error::other("no state"))
    });
    let (ok, mut report) = compare(&g, &okf, exp, ignored);
    report["unindexable"] = json!(unindexable);
    report["elapsed_secs"] = json!(started.elapsed().as_secs_f64());
    let _ = fs::write(
        state_dir.join("report.json"),
        serde_json::to_string_pretty(&report).unwrap_or_default(),
    );
    Ok(if ok {
        Outcome::Match(report)
    } else {
        Outcome::Mismatch(report)
    })
}

#[allow(dead_code)]
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args, &Expected::kaykit()) {
        Ok(o) => {
            println!(
                "{}",
                serde_json::to_string_pretty(o.report()).unwrap_or_default()
            );
            std::process::exit(o.code());
        }
        Err(e) => {
            eprintln!("oracle_kaykit: {e}");
            std::process::exit(3);
        }
    }
}
