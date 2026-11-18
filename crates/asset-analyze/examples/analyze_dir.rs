//! Run every analyzable file under a folder through `asset_analyze::analyze` (a QA tool: the
//! catalog's `analyze` command does the real work). Read-only; nothing is written.
//!
//! `cargo run --release -p asset-analyze --example analyze_dir -- <folder> [--budget-secs N] [--from INDEX]`
//!
//! Files are taken in sorted path order. After `--budget-secs` (default 150) the run stops and
//! prints `"complete": false` with the `next` index to pass as `--from`. Prints counts per
//! analyzer and status, the number of panics, and the rig signatures shared by models.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};

fn walk(dir: &Path, out: &mut Vec<PathBuf>, depth: usize) {
    if depth > 32 {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_symlink() {
            continue;
        }
        if ft.is_dir() {
            walk(&e.path(), out, depth + 1);
        } else if ft.is_file() {
            out.push(e.path());
        }
    }
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let (Some(h), Some(l)) = (
                (b[i + 1] as char).to_digit(16),
                (b[i + 2] as char).to_digit(16),
            ) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Same rules as the catalog's fetch: relative to the source folder, never above the root.
fn fetch_in(root: &Path, dir: &Path, uri: &str) -> Result<Vec<u8>, String> {
    let cut = uri.find(['?', '#']).unwrap_or(uri.len());
    let t = percent_decode(&uri[..cut]).replace('\\', "/");
    if t.starts_with('/') || t.contains(':') {
        return Err("absolute or scheme".into());
    }
    let mut p = dir.to_path_buf();
    for c in Path::new(&t).components() {
        match c {
            Component::Normal(x) => p.push(x),
            Component::CurDir => {}
            Component::ParentDir => {
                p.pop();
                if !p.starts_with(root) {
                    return Err("escapes".into());
                }
            }
            _ => return Err("invalid".into()),
        }
    }
    if !p.starts_with(root) {
        return Err("escapes".into());
    }
    let md = fs::metadata(&p).map_err(|e| e.to_string())?;
    if !md.is_file() || md.len() > 256 * 1024 * 1024 {
        return Err("not a file / too large".into());
    }
    fs::read(&p).map_err(|e| e.to_string())
}

fn main() {
    let mut args = std::env::args().skip(1);
    let Some(root) = args.next() else {
        eprintln!("usage: analyze_dir <folder> [--budget-secs N] [--from INDEX]");
        std::process::exit(2);
    };
    let (mut budget, mut from) = (150u64, 0usize);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--budget-secs" => budget = args.next().and_then(|v| v.parse().ok()).unwrap_or(150),
            "--from" => from = args.next().and_then(|v| v.parse().ok()).unwrap_or(0),
            _ => {}
        }
    }
    let root = PathBuf::from(&root);
    let mut files = Vec::new();
    walk(&root, &mut files, 0);
    files.sort();
    let limits = asset_analyze::Limits::default();
    let started = Instant::now();
    let mut by: BTreeMap<String, BTreeMap<String, u32>> = BTreeMap::new();
    let mut reasons: BTreeMap<String, u32> = BTreeMap::new();
    let mut panics = 0u32;
    let mut rigs: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut next = from;
    let mut analyzed = 0u32;
    let mut complete = true;
    for (i, f) in files.iter().enumerate().skip(from) {
        if started.elapsed() > Duration::from_secs(budget) {
            complete = false;
            break;
        }
        next = i + 1;
        let ext = f
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        if asset_analyze::analyzer_for(&ext).is_none() {
            continue;
        }
        let Ok(bytes) = fs::read(f) else { continue };
        let dir = f.parent().unwrap_or(&root).to_path_buf();
        let fetch = |u: &str| fetch_in(&root, &dir, u);
        let stem = f
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let Some(env) = asset_analyze::analyze(&ext, &stem, &bytes, &fetch, &limits) else {
            continue;
        };
        analyzed += 1;
        let st = format!("{:?}", env.status).to_lowercase();
        *by.entry(env.analyzer.clone())
            .or_default()
            .entry(st)
            .or_default() += 1;
        if env.reason.as_deref() == Some("panic") {
            panics += 1;
        }
        if let Some(r) = &env.reason {
            *reasons.entry(format!("{}:{r}", env.analyzer)).or_default() += 1;
        }
        if let Some(rig) = &env.index.rig {
            let rel = f
                .strip_prefix(&root)
                .unwrap_or(f)
                .to_string_lossy()
                .into_owned();
            rigs.entry(rig.clone()).or_default().push(rel);
        }
    }
    println!("folder: {}", root.display());
    println!(
        "files listed: {}, analyzed this run: {analyzed}, next index: {next}",
        files.len()
    );
    for (a, m) in &by {
        println!("  {a}: {m:?}");
    }
    println!("reasons: {reasons:?}");
    println!("panics: {panics}");
    for (sig, list) in &rigs {
        let shown: Vec<_> = list.iter().take(4).collect();
        println!("  {sig}: {} files, e.g. {shown:?}", list.len());
    }
    println!(
        "{}",
        serde_json::json!({
            "complete": complete && next >= files.len(), "next": next, "analyzed": analyzed,
            "panics": panics, "byAnalyzer": by, "rigSignatures": rigs.len(),
        })
    );
}
