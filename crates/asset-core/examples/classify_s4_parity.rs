//! S4 parity on the real packs (VM, QA-5): re-classify the units S4 wrote and compare coverage.
//!
//!   cargo run -p asset-core --example classify_s4_parity -- \
//!       --units-dir spikes/s4-rules/out [--rules-dir DIR] [--pack kaykit|kenney|limezu]...
//!
//! Reads `<units-dir>/<pack>.units.ndjson` (S4 output; names and folders only, no asset files)
//! and runs `Engine::classify` on the same units. Prints per pack: classifiable units, coverage
//! at T = 0.9 and 0.7 for S4 and for Rust, the delta in points, and category disagreements.
//! Exit code 1 when a coverage delta at T = 0.7 exceeds 0.5 points. `--rules-dir` defaults to the
//! embedded packs (use the S4-derived fixtures in `crates/asset-core/tests/fixtures/wp51` to
//! check the port itself).

use std::path::PathBuf;

use asset_core::classify::engine::{Engine, Unit};
use asset_core::classify::schema::ClassRules;
use asset_core::search::lists::Taxonomy;
use serde_json::Value;

const KIND_ONLY: &[&str] = &["sheet", "texture", "font"];

fn split(pack: &str, key: &str) -> (String, String, Vec<String>) {
    let key = key.split('#').next().unwrap_or(key);
    let mut p: Vec<String> = key.split('/').map(str::to_owned).collect();
    match pack {
        "kaykit" => {
            let name = p.pop().unwrap_or_default();
            let sub = if p.is_empty() {
                String::new()
            } else {
                p.remove(0)
            };
            (name, sub, p)
        }
        "kenney" => {
            p[0] = p[0].trim_start_matches("kenney:").to_owned();
            let name = p.pop().unwrap_or_default();
            if !p.is_empty() {
                p.remove(0);
            }
            let sub = if p.is_empty() {
                String::new()
            } else {
                p.remove(0)
            };
            (name, sub, p)
        }
        _ => {
            let k = key.trim_start_matches("limezu:");
            let (theme, name) = k.split_once('/').unwrap_or(("", k));
            (name.to_owned(), "limezu".to_owned(), vec![theme.to_owned()])
        }
    }
}

fn pct(n: usize, d: usize) -> f64 {
    if d == 0 {
        0.0
    } else {
        100.0 * n as f64 / d as f64
    }
}

fn main() {
    let mut units_dir = PathBuf::from("spikes/s4-rules/out");
    let mut rules_dir: Option<PathBuf> = None;
    let mut packs: Vec<String> = Vec::new();
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--units-dir" => units_dir = args.next().expect("--units-dir DIR").into(),
            "--rules-dir" => rules_dir = Some(args.next().expect("--rules-dir DIR").into()),
            "--pack" => packs.push(args.next().expect("--pack NAME")),
            other => panic!("unknown argument {other}"),
        }
    }
    if packs.is_empty() {
        packs = ["kaykit", "kenney", "limezu"].map(str::to_owned).to_vec();
    }
    let tax = Taxonomy::v1();
    let mut failed = false;
    println!("pack     units   T   S4 classified   Rust classified   delta(pts)");
    for pack in &packs {
        let rules = ClassRules::resolve(pack, rules_dir.as_deref()).expect("rules");
        let engine = Engine::new(&rules, &tax).expect("engine");
        let text = std::fs::read_to_string(units_dir.join(format!("{pack}.units.ndjson")))
            .expect("units file");
        let (mut n, mut s4_9, mut s4_7, mut rs_9, mut rs_7, mut differ) = (0, 0, 0, 0, 0, 0);
        for line in text.lines() {
            let v: Value = serde_json::from_str(line).expect("json");
            let kind = v["kind"].as_str().unwrap_or("");
            let kind_only =
                v["extra"]["kind_only"].as_bool().unwrap_or(false) || KIND_ONLY.contains(&kind);
            if kind_only {
                continue;
            }
            let (name, sub, folders) = split(pack, v["unit_key"].as_str().unwrap_or(""));
            let media = match kind {
                "model" | "animation" => "model",
                "audio" => "audio",
                _ => "image",
            };
            let u = Unit {
                asset: "ast_00000000",
                name: &name,
                media,
                tier0_kind: kind,
                subpack_folder: &sub,
                folders: folders.iter().map(String::as_str).collect(),
                ext: None,
                facts: None,
                blob: None,
            };
            let l = engine.classify(&u);
            n += 1;
            let s4c = v["category"].as_str().is_some();
            let conf = v["kind_conf"]
                .as_f64()
                .unwrap_or(0.0)
                .min(v["cat_conf"].as_f64().unwrap_or(0.0));
            s4_9 += usize::from(s4c && conf >= 0.9);
            s4_7 += usize::from(s4c && conf >= 0.7);
            let rc = l.category.is_some();
            rs_9 += usize::from(rc && l.conf >= 0.9);
            rs_7 += usize::from(rc && l.conf >= 0.7);
            if v["category"].as_str() != l.category.as_deref() {
                differ += 1;
            }
        }
        for (t, a, b) in [("0.9", s4_9, rs_9), ("0.7", s4_7, rs_7)] {
            let d = pct(b, n) - pct(a, n);
            println!(
                "{pack:<8} {n:<7} {t}  {:>6.2}%         {:>6.2}%           {d:+.2}",
                pct(a, n),
                pct(b, n)
            );
            if t == "0.7" && d.abs() > 0.5 {
                failed = true;
            }
        }
        println!("{pack}: {differ} units where the Rust category differs from S4's");
    }
    if failed {
        eprintln!("coverage differs from S4 by more than 0.5 points at T = 0.7");
        std::process::exit(1);
    }
}
