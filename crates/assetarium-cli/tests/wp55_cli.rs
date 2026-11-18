//! WP-55: `audit accept` needs enough verdicts (M4), audit sheet cells come from the drawn sheet
//! (L4), `migrate` extras cannot overwrite reserved member keys (L6).

#[path = "fixtures/wp53/env.rs"]
mod env;

use std::fs;

use env::Env;
use serde_json::Value;

fn make_llm_file(e: &Env) {
    let text = fs::read_to_string(e.catalog().join("packs/fixture/tags.rules.ndjson")).unwrap();
    let mut out = String::from(
        "{\"$tags\":1,\"pack\":\"fixture\",\"source\":\"llm\",\"model\":\"m\",\"prompt\":\"classify@1\",\"taxonomy\":\"1\",\"created\":\"2026-01-01T00:00:00Z\"}\n",
    );
    for l in text.lines().skip(1) {
        if l.contains("\"category\"") {
            out.push_str(l);
            out.push('\n');
        }
    }
    fs::write(e.catalog().join("packs/fixture/tags.llm.ndjson"), out).unwrap();
}

#[test]
fn accept_needs_enough_judged_items() {
    let e = Env::new();
    e.build();
    assert_eq!(e.run(&["classify"]).code, 0);
    make_llm_file(&e);
    let a = e.run(&[
        "audit", "sample", "fixture", "--source", "llm", "--n", "20", "--seed", "1", "--json",
    ]);
    assert_eq!(a.code, 0, "{} {}", a.stdout, a.stderr);
    let id = a.json()["audit"].as_str().unwrap().to_owned();
    let sample = fs::read_to_string(
        e.catalog()
            .join(format!("packs/fixture/audits/{id}.sample.ndjson")),
    )
    .unwrap();
    // L4: every item has a sheet and a cell from the drawn legend
    let items: Vec<Value> = sample
        .lines()
        .skip(1)
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(items.len(), 20);
    for it in &items {
        assert!(
            it["sheet"].as_u64().unwrap() >= 1 && it["cell"].as_u64().unwrap() >= 1,
            "{it}"
        );
    }
    // one verdict only
    let first: Value = items[0].clone();
    fs::write(
        e.catalog()
            .join(format!("packs/fixture/audits/{id}.verdicts.yaml")),
        format!(
            "assetarium: 1\nverdicts:\n  {}: {{ok: true}}\n",
            first["a"].as_str().unwrap()
        ),
    )
    .unwrap();
    let llm = e.catalog().join("packs/fixture/tags.llm.ndjson");
    let before = fs::read(&llm).unwrap();
    let o = e.run(&["audit", "accept", "fixture", &id]);
    assert_eq!(o.code, 5, "{} {}", o.stdout, o.stderr);
    assert!(o.stderr.contains("judged"), "{}", o.stderr);
    assert_eq!(fs::read(&llm).unwrap(), before, "nothing written");
    // the owner can lower the bar explicitly
    let o = e.run(&["audit", "accept", "fixture", &id, "--min-judged", "1"]);
    assert_eq!(o.code, 0, "{} {}", o.stdout, o.stderr);
    let head: Value =
        serde_json::from_str(fs::read_to_string(&llm).unwrap().lines().next().unwrap()).unwrap();
    assert_eq!(head["accepted"]["sample"], 1);
}

#[test]
fn migrate_extras_cannot_replace_reserved_member_keys() {
    let e = Env::new();
    e.build_with(&[
        ("Art/banner_a.png".to_owned(), env::synth::swatch(1)),
        ("Art/banner_b.png".to_owned(), env::synth::swatch(2)),
    ]);
    let idx = e.root.join("asset-index");
    fs::create_dir_all(idx.join("annotations")).unwrap();
    fs::write(
        idx.join("annotations/mini.yaml"),
        "sets:\n  flags:\n    members:\n      - { relative_path: Art/banner_a.png, role: left, id: ast_evil0000, order: 99, tile: [1, 2], note: hijack, width: 48 }\n      - { relative_path: Art/banner_b.png, role: right }\n",
    )
    .unwrap();
    let o = e.run(&[
        "migrate",
        "asset-index",
        idx.to_str().unwrap(),
        "--pack",
        "fixture",
        "--collection",
        "mini",
        "--apply",
        "--json",
    ]);
    assert_eq!(o.code, 0, "{} {}", o.stdout, o.stderr);
    let y = fs::read_to_string(e.catalog().join("packs/fixture/kits.yaml")).unwrap();
    assert!(y.contains("width: 48"), "{y}");
    assert!(!y.contains("ast_evil0000") && !y.contains("hijack"), "{y}");
    let kits = e.run(&["kits", "-p", "fixture", "--json"]).json();
    assert!(kits.to_string().contains("flags"), "{kits}");
}
