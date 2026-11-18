//! §19.2.7 evidence: for every FBX under a pack folder, compare the texture references parsed by
//! the `fbx` analyzer (resolved in the FBX's own folder by final component, case-insensitively)
//! with the `via: sibling` rule of §5.1 grouping (an image in the same folder as an FBX is a
//! companion of every FBX there).
//!
//! `cargo run --release -p asset-analyze --example fbx_vs_sibling -- <pack folder> [--list]`
//!
//! The folder is read in place and nothing is written. The sibling rule is recomputed from the
//! folder listing (all images next to the FBX); it does not read a catalog.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

const IMAGE_EXT: &[&str] = &["png", "jpg", "jpeg", "webp", "gif", "bmp", "tga"];

fn walk(dir: &Path, out: &mut Vec<PathBuf>, depth: usize) {
    if depth > 32 {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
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

fn ext_of(p: &Path) -> String {
    p.extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

fn main() {
    let mut args = std::env::args().skip(1);
    let Some(root) = args.next() else {
        eprintln!("usage: fbx_vs_sibling <pack folder> [--list]");
        std::process::exit(2);
    };
    let list = args.any(|a| a == "--list");
    let mut files = Vec::new();
    walk(Path::new(&root), &mut files, 0);

    let mut images_by_dir: BTreeMap<PathBuf, BTreeSet<String>> = BTreeMap::new();
    for f in &files {
        if IMAGE_EXT.contains(&ext_of(f).as_str()) {
            if let (Some(d), Some(n)) = (f.parent(), f.file_name()) {
                images_by_dir
                    .entry(d.to_path_buf())
                    .or_default()
                    .insert(n.to_string_lossy().into_owned());
            }
        }
    }

    let limits = asset_analyze::Limits::default();
    let (mut fbx_files, mut parsed_ok, mut failed, mut with_refs) = (0u32, 0u32, 0u32, 0u32);
    let (mut refs_total, mut refs_resolved, mut refs_unresolved) = (0u64, 0u64, 0u64);
    let (mut agree, mut sibling_only_pairs, mut parsed_only_pairs, mut disagree_files) =
        (0u32, 0u64, 0u64, 0u32);
    let mut examples: Vec<String> = Vec::new();

    for f in files.iter().filter(|f| ext_of(f) == "fbx") {
        fbx_files += 1;
        let Ok(bytes) = fs::read(f) else {
            failed += 1;
            continue;
        };
        let env = asset_analyze::fbx::analyze_fbx(&bytes, &limits);
        if env.status == asset_analyze::AnalysisStatus::Failed {
            failed += 1;
            continue;
        }
        parsed_ok += 1;
        let facts: asset_analyze::fbx::FbxFacts =
            serde_json::from_value(env.facts).unwrap_or_default();
        let dir = f.parent().unwrap_or(Path::new("."));
        let images = images_by_dir.get(dir).cloned().unwrap_or_default();
        let lower: BTreeMap<String, &String> =
            images.iter().map(|i| (i.to_lowercase(), i)).collect();

        let mut resolved: BTreeSet<String> = BTreeSet::new();
        let mut had = false;
        for t in &facts.textures {
            let last = t
                .lookup
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or("")
                .to_lowercase();
            if last.is_empty() {
                continue;
            }
            had = true;
            refs_total += 1;
            match lower.get(&last) {
                Some(real) => {
                    refs_resolved += 1;
                    resolved.insert((*real).clone());
                }
                None => refs_unresolved += 1,
            }
        }
        if had {
            with_refs += 1;
        }
        // sibling rule: every image in the folder
        let sibling: &BTreeSet<String> = &images;
        let only_sib = sibling.difference(&resolved).count() as u64;
        let only_parsed = resolved.difference(sibling).count() as u64;
        sibling_only_pairs += only_sib;
        parsed_only_pairs += only_parsed;
        if only_sib == 0 && only_parsed == 0 {
            agree += 1;
        } else {
            disagree_files += 1;
        }
        let name = f.file_name().unwrap_or_default().to_string_lossy();
        if list || name.eq_ignore_ascii_case("Knight.fbx") || (examples.len() < 5 && only_sib > 0) {
            examples.push(format!(
                "{name}: parsed {:?} -> resolved {:?}; sibling {:?}",
                facts
                    .textures
                    .iter()
                    .map(|t| t.lookup.clone())
                    .collect::<Vec<_>>(),
                resolved,
                sibling
            ));
        }
    }

    println!("folder: {root}");
    println!("fbx files: {fbx_files} (parsed {parsed_ok}, failed {failed}, with >= 1 parsed ref {with_refs})");
    println!("parsed refs: {refs_total} (resolved in the FBX folder {refs_resolved}, unresolved {refs_unresolved})");
    println!("FBX files whose parsed set equals the sibling set (agree): {agree}");
    println!("FBX files where they differ: {disagree_files}");
    println!("sibling-only pairs (image given by the sibling rule, not referenced): {sibling_only_pairs}");
    println!("parsed-only pairs (referenced and resolved, not a sibling): {parsed_only_pairs}");
    for e in examples {
        println!("  {e}");
    }
    println!(
        "{}",
        serde_json::json!({
            "fbx": fbx_files, "parsed": parsed_ok, "failed": failed, "withRefs": with_refs,
            "refs": refs_total, "resolved": refs_resolved, "unresolved": refs_unresolved,
            "agree": agree, "differ": disagree_files,
            "siblingOnly": sibling_only_pairs, "parsedOnly": parsed_only_pairs
        })
    );
}
