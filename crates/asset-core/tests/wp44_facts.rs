//! WP-44: analysis facts reach `index.sqlite3` (contract v5 §19.2.6).
#[path = "fixtures/wp17/common.rs"]
mod common;

use std::path::Path;

use asset_core::index::build;
use asset_core::index::schema;
use asset_core::index::sync::sync;
use common::*;
use rusqlite::{params, Connection};

fn envelope(
    analyzer: &str,
    status: &str,
    index: serde_json::Value,
    facts: serde_json::Value,
) -> String {
    serde_json::json!({
        "$analysis": 1, "analyzer": analyzer, "version": 1, "status": status,
        "index": index, "facts": facts
    })
    .to_string()
}

fn put(cache: &Connection, blob: &str, analyzer: &str, json: &str) {
    cache
        .execute(
            "INSERT OR REPLACE INTO analysis (blob, analyzer, version, json, created_at) VALUES (?1, ?2, 1, ?3, 0)",
            params![blob, analyzer, json],
        )
        .unwrap();
}

fn hash_of(db: &Path, rel: &str) -> String {
    let c = schema::open_reader(db).unwrap();
    c.query_row("SELECT hash FROM files WHERE rel_path = ?1", [rel], |r| {
        r.get(0)
    })
    .unwrap_or_else(|e| panic!("{rel}: {e}"))
}

fn kind_of(db: &Path, name: &str) -> String {
    let c = schema::open_reader(db).unwrap();
    c.query_row("SELECT kind FROM assets WHERE name = ?1", [name], |r| {
        r.get(0)
    })
    .unwrap()
}

fn rig_of(db: &Path, name: &str) -> Option<String> {
    let c = schema::open_reader(db).unwrap();
    c.query_row("SELECT rig FROM assets WHERE name = ?1", [name], |r| {
        r.get(0)
    })
    .unwrap()
}

fn facets_of(db: &Path, name: &str) -> Vec<String> {
    let c = schema::open_reader(db).unwrap();
    let mut st = c
        .prepare(
            "SELECT f.name || '=' || f.value || '/' || f.source FROM facets f JOIN assets a ON a.id = f.asset_id \
             WHERE a.name = ?1 ORDER BY 1",
        )
        .unwrap();
    st.query_map([name], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

fn generation(db: &Path) -> i64 {
    schema::read_meta(&schema::open_reader(db).unwrap())
        .unwrap()
        .unwrap()
        .generation
}

fn fixture(dir: &Path) -> (std::path::PathBuf, std::path::PathBuf) {
    let cat = dir.join("catalog");
    let spec = PackSpec::new("kit-a", "Kit A")
        .subpack("F", "f", "f", None)
        .group(Group::model("F", "rigged_char"))
        .group(Group::model("F", "fbx_clips"))
        .group(Group::model("F", "mixed"))
        .group(Group::model("F", "plain"))
        .group(Group::image("F", "S", "sheet16"))
        .group(Group::image("F", "S", "sheet08"))
        .group(Group::image("F", "S", "sheet.png_owner"))
        .group(Group::image("F", "S", "sheet_atlas"))
        .group(Group::image("F", "S", "sheet"));
    write_pack(&cat, &spec);
    let db = dir.join("index.sqlite3");
    sync(&cat, &db).unwrap();
    (cat, db)
}

#[test]
fn facts_reach_index() {
    let dir = tempfile::tempdir().unwrap();
    let (cat, db) = fixture(dir.path());
    let cache = schema::open_cache(&schema::cache_path_for(&db)).unwrap();
    let h = |p: &str| hash_of(&db, p);
    let none = serde_json::Value::Null;

    // skinned glTF -> rig, rigged=true
    put(
        &cache,
        &h("F/gltf/rigged_char.gltf"),
        "gltf",
        &envelope(
            "gltf",
            "ok",
            serde_json::json!({"rig": "rig:0123456789abcdef", "clips": 0}),
            none.clone(),
        ),
    );
    // FBX-only analysis with clips -> animation (glTF not analysed)
    put(
        &cache,
        &h("F/fbx/fbx_clips.fbx"),
        "fbx",
        &envelope("fbx", "ok", serde_json::json!({"clips": 2}), none.clone()),
    );
    // glTF + FBX: the glTF rule decides (no clips) even though the FBX has clips
    put(
        &cache,
        &h("F/gltf/mixed.gltf"),
        "gltf",
        &envelope("gltf", "ok", serde_json::json!({"clips": 0}), none.clone()),
    );
    put(
        &cache,
        &h("F/fbx/mixed.fbx"),
        "fbx",
        &envelope(
            "fbx",
            "ok",
            serde_json::json!({"clips": 5, "rig": "rig:ffffffffffffffff"}),
            none.clone(),
        ),
    );
    // images
    put(
        &cache,
        &h("F/S/sheet16.png"),
        "image",
        &envelope(
            "image",
            "ok",
            serde_json::json!({"cells": 16, "tile_size": 16, "width": 64, "height": 64}),
            serde_json::json!({"grid": {"tileW": 16, "tileH": 16, "confidence": 0.95}}),
        ),
    );
    put(
        &cache,
        &h("F/S/sheet08.png"),
        "image",
        &envelope(
            "image",
            "ok",
            serde_json::json!({"cells": 16, "tile_size": 16}),
            serde_json::json!({"grid": {"tileW": 16, "tileH": 16, "confidence": 0.8}}),
        ),
    );
    // a failed analysis gives no facts
    put(
        &cache,
        &h("F/gltf/plain.gltf"),
        "gltf",
        &envelope(
            "gltf",
            "failed",
            serde_json::json!({"clips": 9, "rig": "rig:1111111111111111"}),
            none,
        ),
    );
    drop(cache);

    build::rebuild(&cat, &db).unwrap();
    assert_eq!(
        rig_of(&db, "rigged_char").as_deref(),
        Some("rig:0123456789abcdef")
    );
    assert_eq!(kind_of(&db, "rigged_char"), "model");
    assert_eq!(
        facets_of(&db, "rigged_char"),
        vec!["animated=false/fact", "rigged=true/fact"]
    );

    assert_eq!(kind_of(&db, "fbx_clips"), "animation");
    assert_eq!(
        facets_of(&db, "fbx_clips"),
        vec!["animated=true/fact", "rigged=false/fact"]
    );

    assert_eq!(kind_of(&db, "mixed"), "model", "the glTF rule decides");
    assert_eq!(
        rig_of(&db, "mixed").as_deref(),
        Some("rig:ffffffffffffffff"),
        "first rep with a rig"
    );
    assert_eq!(
        facets_of(&db, "mixed"),
        vec!["animated=false/fact", "rigged=true/fact"]
    );

    assert_eq!(kind_of(&db, "plain"), "model");
    assert!(facets_of(&db, "plain").is_empty());
    assert_eq!(rig_of(&db, "plain"), None);

    assert_eq!(kind_of(&db, "sheet16"), "sheet");
    assert_eq!(facets_of(&db, "sheet16"), vec!["tile_size=16/fact"]);
    assert_eq!(kind_of(&db, "sheet08"), "image");
    assert!(facets_of(&db, "sheet08").is_empty());
}

#[test]
fn atlas_sidecar_makes_sheet() {
    let dir = tempfile::tempdir().unwrap();
    let (cat, db) = fixture(dir.path());
    let cache = schema::open_cache(&schema::cache_path_for(&db)).unwrap();
    // An atlas envelope on a file in the same folder names `sheet.png` (as written, any case and
    // separators); a failed atlas names nothing. (The fixture writer only makes .png files, so the
    // sidecar is a .png-named blob here; the build keys on the envelope, not the extension.)
    put(
        &cache,
        &hash_of(&db, "F/S/sheet_atlas.png"),
        "atlas",
        &envelope(
            "atlas",
            "ok",
            serde_json::json!({"cells": 4}),
            serde_json::json!({"image": "Sheet.PNG?x=1", "frames": []}),
        ),
    );
    put(
        &cache,
        &hash_of(&db, "F/S/sheet.png_owner.png"),
        "atlas",
        &envelope(
            "atlas",
            "failed",
            serde_json::json!({}),
            serde_json::json!({"image": "sheet16.png"}),
        ),
    );
    drop(cache);
    build::rebuild(&cat, &db).unwrap();
    assert_eq!(kind_of(&db, "sheet"), "sheet");
    assert_eq!(
        kind_of(&db, "sheet16"),
        "image",
        "a failed atlas names nothing"
    );
    assert_eq!(kind_of(&db, "sheet_atlas"), "image");
}

#[test]
fn analysis_marker_triggers_sync() {
    let dir = tempfile::tempdir().unwrap();
    let (cat, db) = fixture(dir.path());
    let g0 = generation(&db);
    let rep = sync(&cat, &db).unwrap();
    assert!(!rep.applied);
    assert_eq!(generation(&db), g0);

    let cache = schema::open_cache(&schema::cache_path_for(&db)).unwrap();
    put(
        &cache,
        &hash_of(&db, "F/fbx/fbx_clips.fbx"),
        "fbx",
        &envelope(
            "fbx",
            "ok",
            serde_json::json!({"clips": 2}),
            serde_json::Value::Null,
        ),
    );
    // The first sync with the cache runs in backfill mode (contract v5 §19.26.11): every row of
    // the pack's blobs counts, and the sync then switches the cache to claimed mode.
    let rep = sync(&cat, &db).unwrap();
    assert!(rep.applied, "a new analysis row must be applied");
    assert_eq!(rep.packs_updated, vec!["kit-a".to_owned()]);
    assert_eq!(generation(&db), g0 + 1);
    assert_eq!(kind_of(&db, "fbx_clips"), "animation");

    // no row change: nothing to apply
    let rep = sync(&cat, &db).unwrap();
    assert!(!rep.applied);
    assert_eq!(generation(&db), g0 + 1);

    // a second row (another analyzer version sum) applies again once the pack's analysis job
    // claims it (§19.26.11; `analyze_finish` writes the claim)
    let sheet16 = hash_of(&db, "F/S/sheet16.png");
    put(
        &cache,
        &sheet16,
        "image",
        &envelope(
            "image",
            "ok",
            serde_json::json!({}),
            serde_json::Value::Null,
        ),
    );
    assert!(!sync(&cat, &db).unwrap().applied, "not claimed yet");
    schema::claim_analysis(&cache, &[("kit-a".into(), sheet16, "image".into())]).unwrap();
    assert!(sync(&cat, &db).unwrap().applied);
    assert_eq!(generation(&db), g0 + 2);

    // a refs row alone is not an analysis row
    let c2 = build::full_signature_v5("base", 0, (0, 0));
    assert_eq!(c2, "base");
    assert_eq!(
        build::full_signature_v5("base", 3, (2, 2)),
        format!("{}+a2.2", build::full_signature("base", 3))
    );
}
