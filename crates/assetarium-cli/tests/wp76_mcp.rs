//! WP-76S (contract v5 §19.26.1): `txt` is hidden by default in MCP `search_assets`. A TXT-only
//! asset is left out and counted by default, shown when `txt` is named in `formats` or with
//! `include_hidden_formats: true`; the note names `meta, txt, url, xml`; `list_taxonomy` marks
//! `txt` hidden and still counts it; CLI `search` still lists it. Instruction line 7 and the
//! `include_hidden_formats` description are verbatim. A real `assetarium-cli mcp` child over stdio,
//! against a catalog built through the binary from generated files (never the asset folders).
//!
//! The `preview_assets` FBX-only and `.blend` acceptance of 76S needs WP-76A1 and WP-76C2 merged
//! and is not part of this file yet.

#[path = "fixtures/wp21/env.rs"]
mod env;
#[path = "../../asset-catalog/tests/fixtures/wp72/formats.rs"]
mod fx;
#[path = "fixtures/wp72/mcp.rs"]
mod mcp;
#[path = "fixtures/wp72/pack.rs"]
mod pack;

use std::collections::BTreeSet;
use std::fs;

use env::*;
use mcp::*;
use serde_json::{json, Value};

/// §19.26.1, verbatim.
const LINE7: &str = "7. search_assets hides assets whose only formats are hidden on this machine (by default meta, txt, url and xml); naming a format in formats, or include_hidden_formats: true, shows them. list_taxonomy lists the formats and marks the hidden ones.";
/// §19.26.1: what the `include_hidden_formats` description says.
const PARAM_DEFAULTS: &str = "(by default meta, txt, url and xml)";
/// The default list as the note writes it.
const NOTE_LIST: &str = "meta, txt, url, xml";

fn names(sc: &Value) -> BTreeSet<String> {
    sc["hits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| h["name"].as_str().unwrap().to_owned())
        .collect()
}

fn set(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

fn note(n: u64, list: &str) -> String {
    let (noun, verb) = if n == 1 {
        ("asset", "is")
    } else {
        ("assets", "are")
    };
    format!("{n} more {noun} {verb} in formats hidden on this machine ({list}); name the format in formats or pass include_hidden_formats: true.")
}

/// Pack `tx`: one TXT-only asset (`readme_tiles`) and one PNG (`red`), added through `pack add`.
fn add_txt_pack(e: &Env) {
    let src = e.root.join("src/tx");
    let files: Vec<(&str, Vec<u8>)> = vec![
        ("Docs/readme_tiles.txt", b"Tile notes".to_vec()),
        ("Textures/red.png", fx::flat(8, 8, [255, 0, 0, 255])),
    ];
    for (rel, bytes) in files {
        let p = src.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, bytes).unwrap();
    }
    let o = e.run(&[
        "pack",
        "add",
        "tx",
        "--from",
        src.to_str().unwrap(),
        "--version",
        "1.0.0",
        "--json",
    ]);
    assert_eq!(o.code, 0, "pack add tx: {} {}", o.stdout, o.stderr);
}

#[tokio::test(flavor = "multi_thread")]
async fn txt_only_asset_is_hidden_by_default_and_shown_on_request() {
    let e = Env::new();
    add_txt_pack(&e);
    // No `[search] hidden_formats` key: the default (meta, txt, url, xml; §19.26.1).
    if !pack::hidden_formats_default(&e) {
        return;
    }
    assert_eq!(pack::DEFAULT_HIDDEN, ["meta", "txt", "url", "xml"]);

    // CLI `search` applies no hidden formats: the TXT asset is in the index.
    let o = e.run(&["search", "--json", "--limit", "100", "-p", "tx"]);
    assert_eq!(o.code, 0, "{}", o.stderr);
    let cli = o.json();
    assert_eq!(names(&cli), set(&["readme_tiles", "red"]), "{cli}");
    assert!(cli.get("hiddenExcluded").is_none(), "{cli}");
    let txt_id = cli["hits"]
        .as_array()
        .unwrap()
        .iter()
        .find(|h| h["name"] == "readme_tiles")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();

    let c = connect(&e, &[]).await;

    // Default: the TXT-only asset is left out, counted and named in the note.
    let r = call(&c, "search_assets", json!({"packs": ["tx"], "limit": 100})).await;
    assert_ne!(r.is_error, Some(true), "{}", text(&r));
    assert_schema_valid(&c, "search_assets", &r).await;
    let sc = r.structured_content.clone().unwrap();
    assert_eq!(names(&sc), set(&["red"]), "{sc}");
    assert_eq!(sc["total"], 1, "{sc}");
    assert_eq!(
        sc["hiddenFormats"],
        json!(["meta", "txt", "url", "xml"]),
        "{sc}"
    );
    assert_eq!(sc["hiddenExcluded"], 1, "{sc}");
    let t = text(&r);
    assert!(t.lines().any(|l| l == note(1, NOTE_LIST)), "{t}");

    // Naming txt shows it; txt leaves the applied list and nothing is excluded.
    for named in ["txt", "TXT"] {
        let r = call(
            &c,
            "search_assets",
            json!({"packs": ["tx"], "formats": [named]}),
        )
        .await;
        assert_ne!(r.is_error, Some(true), "{named}: {}", text(&r));
        assert_schema_valid(&c, "search_assets", &r).await;
        let sc = r.structured_content.clone().unwrap();
        assert_eq!(names(&sc), set(&["readme_tiles"]), "{named}: {sc}");
        assert_eq!(sc["hiddenFormats"], json!(["meta", "url", "xml"]), "{sc}");
        assert!(sc.get("hiddenExcluded").is_none(), "omitted when 0: {sc}");
        assert!(!text(&r).contains("in formats hidden"), "{}", text(&r));
    }

    // include_hidden_formats: true shows both; both structured fields are omitted.
    let r = call(
        &c,
        "search_assets",
        json!({"packs": ["tx"], "limit": 100, "include_hidden_formats": true}),
    )
    .await;
    assert_schema_valid(&c, "search_assets", &r).await;
    let sc = r.structured_content.clone().unwrap();
    assert_eq!(names(&sc), set(&["readme_tiles", "red"]), "{sc}");
    assert_eq!(sc["total"], 2, "{sc}");
    assert!(sc.get("hiddenFormats").is_none(), "{sc}");
    assert!(sc.get("hiddenExcluded").is_none(), "{sc}");
    assert!(!text(&r).contains("in formats hidden"));

    // A query that matches only the TXT asset: "No assets found." plus the note.
    let r = call(&c, "search_assets", json!({"query": "readme_tiles"})).await;
    assert_eq!(r.structured_content.as_ref().unwrap()["total"], 0);
    assert_eq!(
        text(&r),
        format!("No assets found.\n{}", note(1, NOTE_LIST))
    );

    // Hidden is a search filter only: get_asset still finds the asset.
    let r = call(&c, "get_asset", json!({"id": txt_id})).await;
    assert_ne!(r.is_error, Some(true), "{}", text(&r));
    assert_eq!(
        r.structured_content.as_ref().unwrap()["name"],
        "readme_tiles"
    );

    // list_taxonomy marks txt hidden and still counts it.
    let r = call(&c, "list_taxonomy", json!({})).await;
    assert_schema_valid(&c, "list_taxonomy", &r).await;
    let sc = r.structured_content.clone().unwrap();
    let txt = sc["formats"]
        .as_array()
        .expect("formats")
        .iter()
        .find(|f| f["name"] == "txt")
        .unwrap_or_else(|| panic!("txt in {sc}"))
        .clone();
    assert_eq!(txt["hidden"], true, "{txt}");
    assert_eq!(txt["count"], 1, "{txt}");
    let png = sc["formats"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["name"] == "png")
        .unwrap();
    assert_eq!(png["hidden"], false, "{png}");
    let t = text(&r);
    assert!(t.contains("txt 1 (hidden)"), "{t}");
    c.cancel().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn line_7_and_parameter_description_are_verbatim() {
    // The constants are the contract's own words.
    let plan = fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/implementation-plan.md"),
    )
    .unwrap();
    assert!(
        plan.contains(&format!("- MCP instruction line 7, verbatim: `{LINE7}`")),
        "§19.26.1 line 7"
    );
    assert!(
        plan.contains(&format!(
            "The `include_hidden_formats` parameter description says `{PARAM_DEFAULTS}`"
        )),
        "§19.26.1 parameter description"
    );

    let e = Env::new();
    add_txt_pack(&e);
    let allowed = e.root.join("games-allowed-tx");
    fs::create_dir_all(&allowed).unwrap();
    let allowed_s = allowed.to_str().unwrap().to_owned();
    for (import, tagging) in [(false, false), (true, false), (false, true), (true, true)] {
        let mut flags: Vec<&str> = Vec::new();
        if import {
            flags.extend(["--allow-import", allowed_s.as_str()]);
        }
        if tagging {
            flags.push("--allow-tagging");
        }
        let c = connect(&e, &flags).await;
        let ins = c.peer_info().unwrap().instructions.clone().unwrap();
        let ctx = format!("import={import} tagging={tagging}:\n{ins}");
        let lines: Vec<&str> = ins.lines().collect();
        assert_eq!(lines.iter().filter(|l| **l == LINE7).count(), 1, "{ctx}");
        assert_eq!(
            lines.iter().filter(|l| l.starts_with("7. ")).count(),
            1,
            "{ctx}"
        );
        assert!(!ins.contains("meta, url and xml"), "old default: {ctx}");
        assert!(ins.chars().count() <= 3000, "{ctx}");

        let tools = c.list_all_tools().await.unwrap();
        let s = tools.iter().find(|t| t.name == "search_assets").unwrap();
        let input = serde_json::to_value(&s.input_schema).unwrap();
        let desc = input["properties"]["include_hidden_formats"]["description"]
            .as_str()
            .unwrap_or_else(|| panic!("{input}"));
        assert!(desc.contains(PARAM_DEFAULTS), "{desc}");
        assert!(!desc.contains("meta, url and xml"), "{desc}");
        c.cancel().await.unwrap();
    }
}
