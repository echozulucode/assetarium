//! WP-51 S4 holdout parity: the 150 rows of `spikes/s4-rules/out/sample-holdout.csv` through
//! `Engine::classify` against S4's rule label. Units are rebuilt from the CSV's pack and unit key
//! (names and folders only: S4's glTF facts and dropped role folders are not in the CSV).

use std::path::PathBuf;

use asset_core::classify::engine::{Engine, Unit};
use asset_core::classify::schema::ClassRules;
use asset_core::search::lists::Taxonomy;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn csv_line(l: &str) -> Vec<String> {
    let (mut out, mut cur, mut q) = (Vec::new(), String::new(), false);
    let mut it = l.chars().peekable();
    while let Some(c) = it.next() {
        match (c, q) {
            ('"', true) if it.peek() == Some(&'"') => {
                cur.push('"');
                it.next();
            }
            ('"', _) => q = !q,
            (',', false) => out.push(std::mem::take(&mut cur)),
            (c, _) => cur.push(c),
        }
    }
    out.push(cur);
    out
}

struct Row {
    pack: String,
    key: String,
    kind: String,
    category: String,
    rule: String,
    conf: f32,
}

fn rows() -> Vec<Row> {
    let text =
        std::fs::read_to_string(root().join("spikes/s4-rules/out/sample-holdout.csv")).unwrap();
    text.lines()
        .skip(1)
        .map(csv_line)
        .map(|c| Row {
            pack: c[1].clone(),
            key: c[2].clone(),
            kind: c[3].clone(),
            category: c[4].clone(),
            rule: c[5].clone(),
            conf: c[6].parse().unwrap(),
        })
        .collect()
}

/// Name, sub-pack folder and folders of a unit key, per S4's key grammars.
fn split(r: &Row) -> (String, String, Vec<String>) {
    let key = r.key.split('#').next().unwrap().to_owned();
    match r.pack.as_str() {
        "kaykit" => {
            let mut p: Vec<String> = key.split('/').map(str::to_owned).collect();
            let name = p.pop().unwrap();
            let pack = p.remove(0);
            (name, pack, p)
        }
        "kenney" => {
            let k = key.trim_start_matches("kenney:");
            let mut p: Vec<String> = k.split('/').map(str::to_owned).collect();
            let name = p.pop().unwrap();
            let _group = p.remove(0);
            let pack = p.remove(0);
            (name, pack, p)
        }
        _ => {
            let k = key.trim_start_matches("limezu:");
            let (theme, name) = k.split_once('/').unwrap();
            (name.to_owned(), "limezu".to_owned(), vec![theme.to_owned()])
        }
    }
}

#[test]
fn s4_holdout_parity() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/wp51");
    let tax = Taxonomy::v1();
    let mut total = 0;
    let mut agree = 0;
    let mut diffs = Vec::new();
    for pack in ["kaykit", "kenney", "limezu"] {
        // WP51_EMBEDDED=1 measures the embedded rule packs (WP-52's) instead of the S4-derived fixtures.
        let rules_dir = std::env::var_os("WP51_EMBEDDED").is_none().then_some(&dir);
        let engine = Engine::new(
            &ClassRules::resolve(pack, rules_dir.map(PathBuf::as_path)).unwrap(),
            &tax,
        )
        .unwrap();
        let (mut n, mut ok, mut conf_ok) = (0, 0, 0);
        for r in rows().iter().filter(|r| r.pack == pack) {
            let (name, subpack, folders) = split(r);
            let media = match r.kind.as_str() {
                "model" | "animation" => "model",
                "audio" => "audio",
                _ => "image",
            };
            let u = Unit {
                asset: "ast_7k3f9q2m",
                name: &name,
                media,
                // S4's own kind decision is the Tier-0 input here; kind refinement is tested apart.
                tier0_kind: &r.kind,
                subpack_folder: &subpack,
                folders: folders.iter().map(String::as_str).collect(),
                ext: None,
                facts: None,
                blob: None,
            };
            let l = engine.classify(&u);
            n += 1;
            if (l.conf - r.conf).abs() < 0.001 {
                conf_ok += 1;
            }
            if l.category.as_deref() == Some(r.category.as_str()) {
                ok += 1;
            } else {
                diffs.push(format!(
                    "{pack}: {:?} S4 {} ({}) rust {:?} ({:?})",
                    r.key, r.category, r.rule, l.category, l.rule
                ));
            }
        }
        println!("parity {pack}: category {ok}/{n}, confidence {conf_ok}/{n}");
        total += n;
        agree += ok;
    }
    for d in &diffs {
        println!("DIFF {d}");
    }
    assert_eq!(total, 150);
    assert!(
        agree * 100 >= total * 98,
        "{agree}/{total} agree; differences:\n{}",
        diffs.join("\n")
    );
}
