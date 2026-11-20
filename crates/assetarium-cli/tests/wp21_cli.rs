//! WP-21: the Phase 2 list commands as the real binary: text output, exit codes, clean stdout.
//! (`--json` equals the MCP DTO: see `cli_json_equals_the_mcp_dto` in `wp21_mcp.rs`.)
#[path = "fixtures/wp21/env.rs"]
mod env;
use env::*;

#[test]
fn folders_lists_subfolders_and_assets() {
    let e = Env::new();
    e.build(false);
    // One pack: the argument is optional.
    let o = e.run(&["folders"]);
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert!(o.stdout.contains("Dungeon/"), "{}", o.stdout);
    assert!(o.stdout.contains("fixture/root/license"), "{}", o.stdout);
    let o = e.run(&[
        "folders",
        "fixture",
        "Dungeon/obj",
        "--json",
        "--max-assets",
        "2",
    ]);
    assert_eq!(o.code, 0);
    let j = o.json();
    assert_eq!(j["folder"], "Dungeon/obj");
    assert_eq!(j["parent"], "Dungeon");
    assert_eq!(j["assets"].as_array().unwrap().len(), 2);
    assert_eq!(j["assetsTruncated"], true);
    // Paths are pack-relative.
    assert!(!o.stdout.contains(e.root.to_str().unwrap()));
}

#[test]
fn folders_needs_a_pack_when_there_are_several_and_refuses_unknown_ones() {
    let e = Env::new();
    e.build(true);
    let o = e.run(&["folders"]);
    assert_eq!(o.code, 2, "{}", o.stderr);
    assert!(o.stderr.contains("fixture, props"), "{}", o.stderr);
    assert!(o.stdout.is_empty());
    let o = e.run(&["folders", "nope"]);
    assert_eq!(o.code, 2);
    assert!(o.stderr.contains("unknown pack"));
    let o = e.run(&["folders", "fixture", "Nowhere"]);
    assert_eq!(o.code, 2, "{}", o.stderr);
}

#[test]
fn taxonomy_lists_vocabulary_and_one_facet() {
    let e = Env::new();
    e.build(false);
    let o = e.run(&["taxonomy"]);
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert!(o.stdout.contains("kind model"));
    assert!(o.stdout.contains("facet theme"));
    let o = e.run(&["taxonomy", "--facet", "style", "--json"]);
    let j = o.json();
    assert_eq!(j["kinds"], serde_json::json!([]));
    assert_eq!(j["facets"].as_array().unwrap().len(), 1);
    let o = e.run(&["taxonomy", "--facet", "nope"]);
    assert_eq!(o.code, 2);
    assert!(o.stderr.contains("unknown facet"));
}

#[test]
fn kits_and_exit_codes() {
    let e = Env::new();
    e.build(true);
    // No kits.yaml anywhere: nothing found.
    let o = e.run(&["kits"]);
    assert_eq!(o.code, 3, "{}", o.stderr);
    e.write_kits();
    let o = e.run(&["kits"]);
    assert_eq!(o.code, 0);
    assert!(o.stdout.contains("fixture/walls"), "{}", o.stdout);
    assert!(o.stdout.contains("2 members"));
    assert_eq!(e.run(&["kits", "-p", "props"]).code, 3);
    assert_eq!(e.run(&["kits", "-p", "nope"]).code, 2);
    // A damaged kits.yaml: warning on stderr when listing every pack, stdout stays clean.
    std::fs::write(e.catalog().join("packs/props/kits.yaml"), "kits: [oops").unwrap();
    let o = e.run(&["kits", "--json"]);
    assert_eq!(o.code, 0);
    assert!(o.json()["warnings"][0].as_str().unwrap().contains("props"));
    assert_eq!(
        e.run(&["kits", "-p", "props"]).code,
        1,
        "named pack: unreadable kits.yaml is an error"
    );
}

#[test]
fn related_modes_and_exit_codes() {
    let e = Env::new();
    e.build(false);
    e.write_kits();
    let blue = e.id_of("wall_blue");
    let o = e.run(&["related", &blue]);
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert!(
        o.stdout.contains("wall_red") && o.stdout.contains("wall_green"),
        "{}",
        o.stdout
    );
    assert!(!o.stdout.contains("wall_blue"), "never the asset itself");
    assert!(o.stdout.contains("2 of 2"));
    let o = e.run(&["related", &blue, "--mode", "kit"]);
    assert!(o.stdout.contains("kit walls (wall-corner)"), "{}", o.stdout);
    // A handle works.
    assert_eq!(e.run(&["related", "fixture/dungeon/wall_blue"]).code, 0);
    // A standalone asset with no relatives: nothing found.
    let lic = e.id_of("License");
    assert_eq!(e.run(&["related", &lic, "--mode", "kit"]).code, 3);
    // contract v5 §19.24.2: mode rig is served; an asset without a rig has no relatives (3).
    let o = e.run(&["related", &blue, "--mode", "rig"]);
    assert_eq!(o.code, 3, "{}", o.stderr);
    assert!(o.stdout.contains("0 of 0"), "{}", o.stdout);
    assert!(!o.stderr.contains("Phase 4"), "{}", o.stderr);
    assert_eq!(e.run(&["related", "ast_zzzzzzzz"]).code, 2);
    assert_eq!(e.run(&["related", &blue, "--limit", "0"]).code, 2);
}

#[test]
fn tags_are_empty_before_classification() {
    let e = Env::new();
    e.build(false);
    let o = e.run(&["tags", "--json"]);
    assert_eq!(o.code, 3);
    assert_eq!(o.json(), serde_json::json!({"tags": [], "total": 0}));
    let o = e.run(&["tags"]);
    assert_eq!(o.code, 3);
    assert!(o.stdout.is_empty());
    assert!(o.stderr.contains("no tags yet"), "{}", o.stderr);
}

#[test]
fn show_reports_kit_membership() {
    let e = Env::new();
    e.build(false);
    e.write_kits();
    let o = e.run(&["show", &e.id_of("wall_red"), "--json"]);
    assert_eq!(
        o.json()["kits"],
        serde_json::json!([{"kit": "walls", "role": "wall-corner"}])
    );
}
