//! WP-43: the `analyze` run and the analysis block of `get_asset` (contract v5 §19.2.2, §19.2.9).
//! Synthetic packs in a tempdir; nothing is read from the machine's asset folders.

#[path = "fixtures/wp43/env.rs"]
mod env;
#[path = "fixtures/wp43/synth.rs"]
mod synth;

use std::time::Duration;

use asset_catalog::analysis::{analyze, asset_analysis, pending, AnalyzeRequest};
use asset_core::search::catalog::{Filters, SearchRequest};
use env::Env;

fn req(packs: &[&str]) -> AnalyzeRequest {
    AnalyzeRequest {
        packs: packs.iter().map(|s| (*s).to_owned()).collect(),
        budget: None,
        threads: 2,
        force: false,
        limits: Default::default(),
    }
}

fn quiet(_: &asset_catalog::analysis::Progress) {}

#[test]
fn analyze_fills_cache_once_per_blob() {
    let e = Env::new();
    // Two byte-identical glTFs (two assets, one blob), a skinned one and an image.
    e.add_pack(
        "models",
        &[
            ("Models/a.glb", synth::model_glb("m", 0)),
            ("Models/b.glb", synth::model_glb("m", 0)),
            ("Models/rigged.glb", synth::model_glb("skin", 3)),
            ("Art/tile.png", synth::swatch(1)),
        ],
    );
    let r = analyze(&e.cfg, &req(&[]), &quiet).unwrap();
    assert!(r.complete, "{r:?}");
    let p = &r.packs[0];
    assert_eq!(p.pack, "models");
    assert_eq!(p.files, 4);
    assert_eq!(p.blobs, 3, "the two identical glbs are one blob");
    assert_eq!((p.analyzed, p.cached, p.failed), (3, 0, 0), "{p:?}");
    assert_eq!(p.by_analyzer.get("gltf"), Some(&2));
    assert_eq!(p.by_analyzer.get("image"), Some(&1));
    assert_eq!(e.analysis_rows("gltf"), 2, "one row per blob");

    let again = analyze(&e.cfg, &req(&[]), &quiet).unwrap();
    assert!(again.complete);
    let p = &again.packs[0];
    assert_eq!((p.analyzed, p.cached), (0, 3), "{p:?}");
    assert_eq!(e.analysis_rows("gltf"), 2);
    assert!(pending(&e.cfg).unwrap().values().all(|n| *n == 0));

    // --force analyzes again.
    let mut forced = req(&[]);
    forced.force = true;
    let f = analyze(&e.cfg, &forced, &quiet).unwrap();
    assert_eq!((f.packs[0].analyzed, f.packs[0].cached), (3, 0));
}

#[test]
fn analyze_changed_on_disk() {
    let e = Env::new();
    e.add_pack(
        "pk",
        &[("a.png", synth::swatch(1)), ("b.png", synth::swatch(2))],
    );
    // Same size, different bytes: only the hash can tell.
    let mut edited = synth::swatch(1);
    let last = edited.len() - 1;
    edited[last] ^= 0xFF;
    assert_eq!(edited.len(), synth::swatch(1).len());
    e.write("pk", "a.png", &edited);
    let r = analyze(&e.cfg, &req(&["pk"]), &quiet).unwrap();
    let p = &r.packs[0];
    assert_eq!((p.changed_on_disk, p.analyzed), (1, 1), "{p:?}");
    assert_eq!(e.analysis_rows("image"), 1, "the changed file got no row");
    assert!(r.complete);
    assert!(r.warnings.iter().any(|w| w.contains("changed on disk")));
}

#[test]
fn analyze_budget_then_completes() {
    let e = Env::new();
    let files: Vec<(String, Vec<u8>)> = (0..6)
        .map(|i| (format!("t{i}.png"), synth::swatch(i)))
        .collect();
    let files: Vec<(&str, Vec<u8>)> = files.iter().map(|(n, b)| (n.as_str(), b.clone())).collect();
    e.add_pack("pk", &files);
    let mut r0 = req(&["pk"]);
    r0.budget = Some(Duration::ZERO);
    let a = analyze(&e.cfg, &r0, &quiet).unwrap();
    assert!(!a.complete);
    assert_eq!(a.packs[0].analyzed, 0);
    assert_eq!(e.analysis_rows("image"), 0);
    assert_eq!(pending(&e.cfg).unwrap()["pk"], 6);

    let b = analyze(&e.cfg, &req(&["pk"]), &quiet).unwrap();
    assert!(b.complete);
    assert_eq!(b.packs[0].analyzed, 6);
    assert_eq!(e.analysis_rows("image"), 6, "row count equals the blobs");
}

#[test]
fn analyze_unknown_pack_is_not_found() {
    let e = Env::new();
    e.add_pack("pk", &[("a.png", synth::swatch(1))]);
    let err = analyze(&e.cfg, &req(&["nope"]), &quiet).unwrap_err();
    assert!(
        matches!(err, asset_catalog::CatalogError::NotFound(_)),
        "{err}"
    );
}

#[test]
fn analyze_triggers_index_sync() {
    let e = Env::new();
    e.add_pack(
        "mp",
        &[
            ("rigged.glb", synth::model_glb("skin", 3)),
            ("plain.glb", synth::model_glb("plain", 0)),
        ],
    );
    let reader = e.reader();
    let rigged = |r: &asset_catalog::reader::CatalogReader| {
        r.search(&SearchRequest {
            filters: Filters {
                rigged: Some(true),
                ..Default::default()
            },
            ..Default::default()
        })
        .unwrap()
        .total
    };
    assert_eq!(rigged(&reader), 0, "no facts before analyze");
    analyze(&e.cfg, &req(&[]), &quiet).unwrap();
    reader.refresh_now().unwrap();
    assert_eq!(
        rigged(&reader),
        1,
        "analyze synced the facts into the index"
    );
}

#[test]
fn show_analysis_reads_the_cache_and_marks_missing() {
    let e = Env::new();
    e.add_pack("mp", &[("rigged.glb", synth::model_glb("skin", 3))]);
    let reader = e.reader();
    let id = e.id_of(&reader, "mp", "rigged");
    let before = asset_analysis(&reader, &id).unwrap();
    assert_eq!(before.reps.len(), 1);
    assert_eq!(before.reps[0].status, "missing", "never analyzes on demand");
    assert_eq!(e.analysis_rows("gltf"), 0);

    analyze(&e.cfg, &req(&[]), &quiet).unwrap();
    let a = asset_analysis(&reader, &id).unwrap();
    assert!(!a.truncated);
    let rep = &a.reps[0];
    assert_eq!(
        (rep.format.as_str(), rep.analyzer.as_str()),
        ("glb", "gltf")
    );
    assert_eq!(rep.status, "ok", "{rep:?}");
    assert!(rep.facts["index"]["rig"]
        .as_str()
        .unwrap()
        .starts_with("rig:"));
    assert_eq!(rep.facts["facts"]["triangles"], 12);
    assert_eq!(rep.facts["facts"]["joints"].as_array().unwrap().len(), 3);
}

#[test]
fn show_analysis_truncates_at_20kb() {
    let e = Env::new();
    e.add_pack("mp", &[("many.glb", synth::model_glb("skin", 5000))]);
    analyze(&e.cfg, &req(&[]), &quiet).unwrap();
    let reader = e.reader();
    let id = e.id_of(&reader, "mp", "many");
    let a = asset_analysis(&reader, &id).unwrap();
    assert!(a.truncated, "5,000 joints cannot fit");
    let json = serde_json::to_vec(&a).unwrap();
    assert!(json.len() <= 20 * 1024, "{} bytes", json.len());
    assert_eq!(a.reps[0].status, "ok");
}

#[test]
fn analyzer_failures_are_rows_and_do_not_stop_the_run() {
    let e = Env::new();
    let mut bad = synth::model_glb("x", 0);
    bad.truncate(40); // a truncated GLB
    e.add_pack(
        "pk",
        &[
            ("bad.glb", bad),
            ("good.png", synth::swatch(3)),
            ("notes.json", b"{\"a\":1}".to_vec()),
        ],
    );
    let r = analyze(&e.cfg, &req(&[]), &quiet).unwrap();
    assert!(r.complete);
    let p = &r.packs[0];
    assert_eq!(p.analyzed, 3, "{p:?}");
    assert_eq!(
        p.failed, 2,
        "truncated GLB and a JSON that is no atlas: {p:?}"
    );
}
