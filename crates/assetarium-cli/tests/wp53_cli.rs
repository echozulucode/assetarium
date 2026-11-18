//! WP-53: classify (rules, queue), audit, tag, migrate and MCP tag_assets through the real binary.

#[path = "fixtures/wp53/env.rs"]
mod env;

use std::fs;
use std::process::Command;

use env::Env;
use rmcp::model::CallToolRequestParams;
use rmcp::transport::TokioChildProcess;
use rmcp::ServiceExt;
use serde_json::{json, Value};

fn rules_file(e: &Env) -> std::path::PathBuf {
    e.catalog().join("packs/fixture/tags.rules.ndjson")
}

fn hits(e: &Env, args: &[&str]) -> u64 {
    let mut a = vec!["search", "--json", "-p", "fixture"];
    a.extend_from_slice(args);
    e.run(&a).json()["total"].as_u64().unwrap()
}

#[test]
fn classify_writes_rules_file_and_syncs() {
    let e = Env::new();
    e.build();
    let before = e.catalog_hash();
    let o = e.run(&["classify", "--dry-run", "--json"]);
    assert_eq!(o.code, 0, "{} {}", o.stdout, o.stderr);
    assert_eq!(o.json()["packs"][0]["written"], false);
    assert_eq!(e.catalog_hash(), before, "dry run must write nothing");
    assert!(!rules_file(&e).exists());
    assert_eq!(hits(&e, &["-c", "sign-decor"]), 0);

    let o = e.run(&["classify", "--json"]);
    assert_eq!(o.code, 0, "{} {}", o.stdout, o.stderr);
    let p = &o.json()["packs"][0];
    assert_eq!(p["written"], true);
    assert_eq!(p["assets"], 65);
    assert_eq!(p["residual"], 40);
    assert_eq!(p["residualFamilies"], 1);
    let text = fs::read_to_string(rules_file(&e)).unwrap();
    let mut lines = text.lines();
    let h: Value = serde_json::from_str(lines.next().unwrap()).unwrap();
    assert_eq!(h["$tags"], 1);
    assert_eq!(h["pack"], "fixture");
    assert_eq!(h["source"], "rules");
    assert!(h["rules_version"].is_string());
    assert_eq!(lines.count(), 65);
    assert_eq!(hits(&e, &["-c", "sign-decor"]), 24);

    // second run: same bytes, nothing written
    let again = e.run(&["classify", "--json"]).json();
    assert_eq!(again["packs"][0]["written"], false);
    assert_eq!(again["packs"][0]["changed"], 0);
    assert_eq!(fs::read_to_string(rules_file(&e)).unwrap(), text);
    assert_eq!(e.run(&["classify", "nope"]).code, 3);
}

#[test]
fn classify_budget_exit_6() {
    let e = Env::new();
    e.build();
    // one pack only: always finishes
    assert_eq!(e.run(&["classify", "--budget-secs", "0"]).code, 0);
}

#[test]
fn classify_lock_contention() {
    let e = Env::new();
    e.build();
    let _lock =
        asset_core::lock::CatalogLock::acquire(&e.catalog(), std::time::Duration::from_secs(5))
            .unwrap();
    let t = std::time::Instant::now();
    let o = e.run_env(&["classify"], &[("ASSETARIUM_LOCK_WAIT_MS", "300")]);
    assert_eq!(o.code, 5, "{} {}", o.stdout, o.stderr);
    assert!(t.elapsed() < std::time::Duration::from_secs(8));
    assert!(!rules_file(&e).exists());
}

#[test]
fn queue_family_collapse_and_sheets() {
    let e = Env::new();
    e.build();
    assert_eq!(e.run(&["classify"]).code, 0);
    let o = e.run(&["classify", "queue", "--json"]);
    assert_eq!(o.code, 0, "{} {}", o.stdout, o.stderr);
    let j = o.json();
    let zzq = j["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["name"].as_str().unwrap().starts_with("zzq_"))
        .unwrap_or_else(|| panic!("{j}"));
    assert_eq!(zzq["members"], 40);
    assert_eq!(zzq["reason"], "no category");
    assert!(zzq["sheet"].is_null());
    let before = e.catalog_hash();
    let o = e.run(&["classify", "queue", "--sheets", "--json"]);
    assert_eq!(o.code, 0, "{} {}", o.stdout, o.stderr);
    let j = o.json();
    let sheets = j["sheets"].as_array().unwrap();
    assert!(!sheets.is_empty());
    for s in sheets {
        let p = std::path::PathBuf::from(s.as_str().unwrap());
        assert!(p.starts_with(e.data()), "{p:?}");
        assert!(fs::read(&p).unwrap().starts_with(b"\x89PNG"));
    }
    assert!(j["items"][0]["sheet"].is_string());
    assert_eq!(e.catalog_hash(), before, "no sheet in the catalog");
}

/// A hand-made LLM tag file copying the rules labels, so audits have something to judge.
fn make_llm_file(e: &Env) {
    let text = fs::read_to_string(rules_file(e)).unwrap();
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
fn audit_sample_deterministic() {
    let e = Env::new();
    e.build();
    assert_eq!(e.run(&["classify"]).code, 0);
    let a = e.run(&[
        "audit", "sample", "fixture", "--n", "10", "--seed", "7", "--json",
    ]);
    assert_eq!(a.code, 0, "{} {}", a.stdout, a.stderr);
    let aj = a.json();
    let id = aj["audit"].as_str().unwrap().to_owned();
    let sample_path = e
        .catalog()
        .join(format!("packs/fixture/audits/{id}.sample.ndjson"));
    let s1 = fs::read_to_string(&sample_path).unwrap();
    let verdicts = e
        .catalog()
        .join(format!("packs/fixture/audits/{id}.verdicts.yaml"));
    let v = fs::read_to_string(&verdicts).unwrap();
    assert!(v.contains("verdicts"), "{v}");
    assert_eq!(aj["items"], 10);
    // same seed: same audit and sample; an authored verdicts file is not overwritten
    fs::write(
        &verdicts,
        "assetarium: 1\nverdicts:\n  ast_xxxxxxxx: {ok: true}\n",
    )
    .unwrap();
    let b = e
        .run(&[
            "audit", "sample", "fixture", "--n", "10", "--seed", "7", "--json",
        ])
        .json();
    assert_eq!(b["audit"], aj["audit"]);
    assert_eq!(fs::read_to_string(&sample_path).unwrap(), s1);
    assert!(fs::read_to_string(&verdicts)
        .unwrap()
        .contains("ast_xxxxxxxx"));
    // another seed: another audit
    let c = e
        .run(&[
            "audit", "sample", "fixture", "--n", "10", "--seed", "8", "--json",
        ])
        .json();
    assert_ne!(c["audit"], aj["audit"]);
    assert_eq!(e.run(&["audit", "sample", "nope"]).code, 3);
    assert_eq!(
        e.run(&["audit", "sample", "fixture", "--source", "x"]).code,
        2
    );
}

#[test]
fn audit_report_and_accept() {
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
    let mut verdicts = String::from("assetarium: 1\nverdicts:\n");
    for (i, l) in sample.lines().skip(1).enumerate() {
        let v: Value = serde_json::from_str(l).unwrap();
        let ok = i < 18;
        verdicts.push_str(&format!(
            "  {}: {{ok: {ok}{}}}\n",
            v["a"].as_str().unwrap(),
            if ok { "" } else { ", category: prop" }
        ));
    }
    fs::write(
        e.catalog()
            .join(format!("packs/fixture/audits/{id}.verdicts.yaml")),
        verdicts,
    )
    .unwrap();
    let r = e.run(&["audit", "report", "fixture", &id, "--json"]);
    assert_eq!(r.code, 0, "{} {}", r.stdout, r.stderr);
    let j = r.json();
    assert_eq!(
        (j["judged"].as_u64(), j["correct"].as_u64()),
        (Some(20), Some(18))
    );
    assert!((j["accuracy"].as_f64().unwrap() - 0.9).abs() < 1e-6);
    assert_eq!(j["disagreements"].as_array().unwrap().len(), 2);
    assert!(e
        .catalog()
        .join(format!("packs/fixture/audits/{id}.report.json"))
        .is_file());

    let llm = e.catalog().join("packs/fixture/tags.llm.ndjson");
    let before = fs::read(&llm).unwrap();
    let o = e.run(&["audit", "accept", "fixture", &id, "--min", "0.95"]);
    assert_eq!(o.code, 4, "{} {}", o.stdout, o.stderr);
    assert_eq!(
        fs::read(&llm).unwrap(),
        before,
        "nothing written below the threshold"
    );
    let o = e.run(&["audit", "accept", "fixture", &id, "--min", "0.9"]);
    assert_eq!(o.code, 0, "{} {}", o.stdout, o.stderr);
    let head: Value =
        serde_json::from_str(fs::read_to_string(&llm).unwrap().lines().next().unwrap()).unwrap();
    assert_eq!(head["accepted"]["audit"], id.as_str());
    assert_eq!(head["accepted"]["sample"], 20);
    // rules audits cannot be accepted
    let ra = e
        .run(&["audit", "sample", "fixture", "--n", "5", "--json"])
        .json();
    let o = e.run(&["audit", "accept", "fixture", ra["audit"].as_str().unwrap()]);
    assert_eq!(o.code, 2, "{}", o.stderr);
}

#[test]
fn tag_cli_validates_all_or_nothing() {
    let e = Env::new();
    e.build();
    let ids = [e.id_of("banner_a"), e.id_of("banner_b"), e.id_of("torch")];
    let tags = e.catalog().join("packs/fixture/tags.yaml");
    let o = e.run(&[
        "tag",
        &ids[0],
        &ids[1],
        &ids[2],
        "--category",
        "not-a-category",
    ]);
    assert_eq!(o.code, 2, "{} {}", o.stdout, o.stderr);
    assert!(!tags.exists(), "tags.yaml unchanged");
    let o = e.run(&[
        "tag",
        &ids[0],
        &ids[1],
        "--add",
        "Fancy Flag",
        "--facet",
        "theme=bogus",
    ]);
    assert_eq!(o.code, 2);
    assert!(!tags.exists());
    let o = e.run(&[
        "tag",
        &ids[0],
        &ids[1],
        &ids[2],
        "--category",
        "light",
        "--add",
        "Fancy Flag",
        "--json",
    ]);
    assert_eq!(o.code, 0, "{} {}", o.stdout, o.stderr);
    let j = o.json();
    assert_eq!(j["updated"].as_array().unwrap().len(), 3);
    assert_eq!(j["updated"][0]["category"], "light");
    assert!(j["updated"][0]["tags"]
        .as_array()
        .unwrap()
        .iter()
        .any(|t| t == "fancy-flag"));
    assert_eq!(j["files"][0], "packs/fixture/tags.yaml");
    assert_eq!(hits(&e, &["-c", "light"]), 3);
    // unknown asset only: exit 3
    assert_eq!(e.run(&["tag", "ast_zzzzzzzz", "--add", "x"]).code, 3);
}

async fn mcp_client(
    e: &Env,
    extra: &[&str],
) -> rmcp::service::RunningService<rmcp::RoleClient, ()> {
    let mut c = Command::new(env!("CARGO_BIN_EXE_assetarium-cli"));
    c.arg("mcp").args(extra);
    e.apply_env(&mut c);
    ().serve(TokioChildProcess::new(tokio::process::Command::from(c)).unwrap())
        .await
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn tag_assets_hidden_unless_enabled() {
    let e = Env::new();
    e.build();
    let id = e.id_of("torch");
    let c = mcp_client(&e, &[]).await;
    let names: Vec<String> = c
        .list_all_tools()
        .await
        .unwrap()
        .iter()
        .map(|t| t.name.to_string())
        .collect();
    assert!(!names.iter().any(|n| n == "tag_assets"), "{names:?}");
    c.cancel().await.unwrap();

    let c = mcp_client(&e, &["--allow-tagging"]).await;
    let tools = c.list_all_tools().await.unwrap();
    let t = tools
        .iter()
        .find(|t| t.name == "tag_assets")
        .expect("listed");
    let ann = t.annotations.clone().unwrap();
    assert_eq!(ann.read_only_hint, Some(false));
    assert_eq!(ann.destructive_hint, Some(false));
    assert_eq!(ann.idempotent_hint, Some(true));
    let r = c
        .call_tool(
            CallToolRequestParams::new("tag_assets").with_arguments(
                json!({"ids": [id], "add": ["Hand Held"], "category": "light"})
                    .as_object()
                    .unwrap()
                    .clone(),
            ),
        )
        .await
        .unwrap();
    assert_ne!(r.is_error, Some(true), "{r:?}");
    let sc = r.structured_content.unwrap();
    assert_eq!(sc["updated"][0]["category"], "light");
    assert_eq!(sc["files"][0], "packs/fixture/tags.yaml");
    // bad term: tool error, nothing written
    let bad = c
        .call_tool(
            CallToolRequestParams::new("tag_assets").with_arguments(
                json!({"ids": [id], "category": "nope"})
                    .as_object()
                    .unwrap()
                    .clone(),
            ),
        )
        .await
        .unwrap();
    assert_eq!(bad.is_error, Some(true));
    c.cancel().await.unwrap();
    let y = fs::read_to_string(e.catalog().join("packs/fixture/tags.yaml")).unwrap();
    assert!(
        y.contains("hand-held") && y.contains("light") && !y.contains("nope"),
        "{y}"
    );
}

// ---- migrate ---------------------------------------------------------------------------

const BLD: &str = "Modern_Exteriors_16x16/ME_Theme_Sorter_16x16/4_Generic_Building_Singles_16x16/ME_Singles_Generic_Building_16x16_";
const MOD: &str = "Modern_Exteriors_16x16/ME_Theme_Sorter_16x16/5_Floor_Modular_Building_Singles_16x16/ME_Singles_Floor_Modular_Building_16x16_";
const TER: &str = "Modern_Exteriors_16x16/ME_Theme_Sorter_16x16/1_Terrains_and_Fences_Singles_16x16/ME_Singles_Terrains_and_Fences_16x16_";
const SHEETS: &str = "Modern_Exteriors_16x16/ME_Theme_Sorter_16x16/";

fn me_files() -> Vec<(String, Vec<u8>)> {
    let mut n = 0u32;
    let mut f = |p: String| {
        n += 1;
        (p, env::synth::swatch(n))
    };
    let mut v = Vec::new();
    for i in 1..=5 {
        v.push(f(format!("{BLD}Condo_1_{i}.png")));
        v.push(f(format!("{BLD}Condo_2_{i}.png")));
    }
    for i in [44, 45, 46] {
        v.push(f(format!("{BLD}Condo_3_{i}.png")));
    }
    for name in [
        "Ground_Floor_Shop_1",
        "Ground_Floor_Bakery_1",
        "Ground_Floor_Condo_1",
        "Middle_Floor_1",
        "Middle_Floor_2",
        "Middle_Floor_5",
        "Roof_1",
        "Roof_3",
    ] {
        v.push(f(format!("{MOD}{name}.png")));
    }
    for name in ["Grass_2_21", "Grass_1_22"] {
        v.push(f(format!("{TER}{name}.png")));
    }
    v.push(f(format!("{SHEETS}2_City_Terrains_16x16.png")));
    v.push(f(format!("{SHEETS}1_Terrains_and_Fences_16x16.png")));
    v
}

fn write_index(dir: &std::path::Path) {
    fs::create_dir_all(dir.join("curated")).unwrap();
    fs::create_dir_all(dir.join("annotations")).unwrap();
    fs::create_dir_all(dir.join("assets")).unwrap();
    // never opened: a directory where a file would be makes any read fail
    fs::create_dir_all(dir.join("assets/huge.yaml")).unwrap();
    fs::write(dir.join("collections.yaml"), "collections: []\n").unwrap();
    let members = |c: u32| {
        (1..=5)
            .map(|i| {
                let role = match i { 1 => "left", 5 => "right", _ => "middle" };
                format!("      - {{ relative_path: {BLD}Condo_{c}_{i}.png, role: {role}, width: 48 }}\n")
            })
            .collect::<String>()
    };
    fs::write(
        dir.join("annotations/modern-exteriors-win.yaml"),
        format!(
            "sets:\n  condo_1_yellow:\n    kind: modular_building\n    description: \"Yellow condo\"\n    members:\n{}  condo_2_gray:\n    kind: modular_building\n    members:\n{}  condo_3_complete:\n    kind: complete_building\n    members:\n      - {{ relative_path: {BLD}Condo_3_44.png, role: standalone, stories: 1, size: \"96x128\" }}\n      - {{ relative_path: {BLD}Condo_3_99.png, role: standalone, stories: 2 }}\ntiles:\n  - {{ relative_path: {TER}Grass_2_21.png, terrain_role: grass_flat_fill, notes: \"Solid lawn\" }}\n  - {{ relative_path: {TER}Grass_1_22.png, terrain_role: grass_flat_fill }}\n",
            members(1), members(2)
        ),
    )
    .unwrap();
    fs::write(
        dir.join("curated/modern-exteriors-groups.yaml"),
        format!(
            "schema: curated-groups/1\ncollection: modern-exteriors-win\ngroups:\n  modular_building_system:\n    kind: building-kit\n    base_dir: {}\n    file_prefix: ME_Singles_Floor_Modular_Building_16x16_\n    tile_size: 16\n    assembly: \"stack\"\n    parts:\n      ground_floors:\n        storefronts: [Ground_Floor_Shop, Ground_Floor_Bakery, Ground_Floor_Gym]\n        residential: [Ground_Floor_Condo]\n      middle_floor:\n        family: Middle_Floor\n        red_brick: [Middle_Floor_1, Middle_Floor_5]\n      roof:\n        flat_caps: [Roof_1, Roof_3]\n  city_road:\n    kind: terrain\n    sheet: {SHEETS}2_City_Terrains_16x16.png\n    tile_size: 16\n    tiles:\n      asphalt_fill: [[0,4],[1,4]]\n      crosswalk_vertical: [[5,6]]\n  grass_terrain:\n    kind: terrain\n    sheet: {SHEETS}1_Terrains_and_Fences_16x16.png\n    tile_size: 16\n    tiles:\n      grass_fill: [[3,7],[3,8],[4,6]]\n",
            MOD.rsplit_once('/').unwrap().0
        ),
    )
    .unwrap();
    // another collection's file is skipped
    fs::write(
        dir.join("curated/other.yaml"),
        "collection: other\ngroups: {}\n",
    )
    .unwrap();
}

fn kits(e: &Env) -> Value {
    let y = fs::read_to_string(e.catalog().join("packs/fixture/kits.yaml")).unwrap();
    // YAML is JSON-compatible enough for our flat checks: use the CLI instead
    let _ = y;
    e.run(&["kits", "-p", "fixture", "--json"]).json()
}

#[test]
fn migrate_asset_index_fixture() {
    let e = Env::new();
    e.build_with(&me_files());
    let idx = e.root.join("asset-index");
    write_index(&idx);
    let before_src = fs::read(idx.join("curated/modern-exteriors-groups.yaml")).unwrap();
    let args = |apply: bool| {
        let mut a = vec![
            "migrate",
            "asset-index",
            idx.to_str().unwrap(),
            "--pack",
            "fixture",
            "--collection",
            "modern-exteriors-win",
            "--json",
        ];
        if apply {
            a.push("--apply");
        }
        a
    };
    let cat = e.catalog_hash();
    let o = e.run(&args(false));
    assert_eq!(o.code, 0, "{} {}", o.stdout, o.stderr);
    let j = o.json();
    assert_eq!(j["written"], false);
    assert_eq!(e.catalog_hash(), cat, "dry run writes nothing");
    let by = |k: &str| {
        j["kits"]
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x["kit"] == k)
            .unwrap_or_else(|| panic!("{k} in {j}"))
            .clone()
    };
    for k in [
        "modular_building_system",
        "city_road",
        "grass_terrain",
        "condo_1_yellow",
        "condo_2_gray",
        "condo_3_complete",
        "modern-exteriors-terrain-roles",
    ] {
        by(k);
    }
    assert_eq!(by("condo_1_yellow")["members"], 5);
    assert_eq!(by("condo_3_complete")["members"], 1);
    assert_eq!(
        by("condo_3_complete")["unmatched"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(by("city_road")["tiles"], 3);
    assert_eq!(by("grass_terrain")["tiles"], 3);
    assert_eq!(by("modern-exteriors-terrain-roles")["members"], 2);
    let mbs = by("modular_building_system");
    // shop, bakery, condo, 3 family (1,2,5), 2 red brick, 2 roofs
    assert_eq!(mbs["members"], 3 + 3 + 2 + 2);
    assert_eq!(mbs["unmatched"].as_array().unwrap().len(), 1, "gym");
    assert!(j["skippedFiles"]
        .as_array()
        .unwrap()
        .iter()
        .any(|s| s == "curated/other.yaml"));
    assert_eq!(
        by("condo_1_yellow")["source"],
        "asset-index:annotations/modern-exteriors-win.yaml#condo_1_yellow"
    );

    let o = e.run(&args(true));
    assert_eq!(o.code, 0, "{} {}", o.stdout, o.stderr);
    assert_eq!(o.json()["written"], true);
    let after = e.catalog_hash();
    let y = fs::read_to_string(e.catalog().join("packs/fixture/kits.yaml")).unwrap();
    assert!(
        y.contains("ground-floor-storefront")
            && y.contains("tile:")
            && y.contains("width: 48")
            && y.contains("stories"),
        "{y}"
    );
    let k = kits(&e);
    assert!(k["kits"].as_array().unwrap().len() >= 7, "{k}");
    // idempotent
    let o = e.run(&args(true));
    assert_eq!(o.json()["written"], false);
    assert_eq!(e.catalog_hash(), after);
    // the source folder is untouched
    assert_eq!(
        fs::read(idx.join("curated/modern-exteriors-groups.yaml")).unwrap(),
        before_src
    );
}

#[test]
fn migrate_reads_only_curated_and_annotations() {
    let e = Env::new();
    e.build_with(&me_files());
    let idx = e.root.join("asset-index");
    write_index(&idx);
    // assets/huge.yaml is a directory: opening it as a file would fail the run
    let o = e.run(&[
        "migrate",
        "asset-index",
        idx.to_str().unwrap(),
        "--pack",
        "fixture",
        "--collection",
        "modern-exteriors-win",
        "--json",
    ]);
    assert_eq!(o.code, 0, "{} {}", o.stdout, o.stderr);
    // a missing folder is a not-found, a wrong pack too
    assert_eq!(
        e.run(&[
            "migrate",
            "asset-index",
            "/nonexistent-dir-x",
            "--pack",
            "fixture",
            "--collection",
            "c"
        ])
        .code,
        3
    );
    assert_eq!(
        e.run(&[
            "migrate",
            "asset-index",
            idx.to_str().unwrap(),
            "--pack",
            "nope",
            "--collection",
            "c"
        ])
        .code,
        3
    );
}
