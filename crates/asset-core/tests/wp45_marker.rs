//! WP-45 (FE-4 M1): the analysis marker sees `analyze --force` rewrites (same row count, same
//! versions, newer `created_at`) and the sync that follows applies them.
#[path = "fixtures/wp17/common.rs"]
mod common;

use std::path::Path;

use asset_core::index::build;
use asset_core::index::schema;
use asset_core::index::sync::sync;
use common::*;
use rusqlite::{params, Connection};

fn envelope(clips: u32) -> String {
    serde_json::json!({
        "$analysis": 1, "analyzer": "fbx", "version": 1, "status": "ok",
        "index": {"clips": clips}, "facts": serde_json::Value::Null
    })
    .to_string()
}

fn put(cache: &Connection, blob: &str, json: &str, created_at: i64) {
    cache
        .execute(
            "INSERT OR REPLACE INTO analysis (blob, analyzer, version, json, created_at) VALUES (?1, 'fbx', 1, ?2, ?3)",
            params![blob, json, created_at],
        )
        .unwrap();
}

fn kind_of(db: &Path, name: &str) -> String {
    let c = schema::open_reader(db).unwrap();
    c.query_row("SELECT kind FROM assets WHERE name = ?1", [name], |r| {
        r.get(0)
    })
    .unwrap()
}

#[test]
fn a_forced_rewrite_of_a_row_reaches_the_index() {
    let dir = tempfile::tempdir().unwrap();
    let cat = dir.path().join("catalog");
    let spec = PackSpec::new("kit-a", "Kit A")
        .subpack("F", "f", "f", None)
        .group(Group::model("F", "fbx_clips"));
    write_pack(&cat, &spec);
    let db = dir.path().join("index.sqlite3");
    sync(&cat, &db).unwrap();
    let cache = schema::open_cache(&schema::cache_path_for(&db)).unwrap();
    let hash: String = schema::open_reader(&db)
        .unwrap()
        .query_row(
            "SELECT hash FROM files WHERE rel_path = 'F/fbx/fbx_clips.fbx'",
            [],
            |r| r.get(0),
        )
        .unwrap();

    // Contract v5 §19.26.11: a row moves the pack's signature once the pack's analysis job
    // claims it with the row's (version, created_at); `analyze_finish` does that. The first sync
    // with the cache (backfill mode) counts every row.
    let claim =
        || schema::claim_analysis(&cache, &[("kit-a".into(), hash.clone(), "fbx".into())]).unwrap();
    put(&cache, &hash, &envelope(2), 1_000);
    assert!(sync(&cat, &db).unwrap().applied);
    assert_eq!(kind_of(&db, "fbx_clips"), "animation");
    assert!(
        !sync(&cat, &db).unwrap().applied,
        "unchanged: nothing to do"
    );

    // `analyze --force`: same blob, same analyzer version, one row, new content, newer time.
    put(&cache, &hash, &envelope(0), 2_000);
    assert_eq!(claim(), 1);
    let rep = sync(&cat, &db).unwrap();
    assert!(rep.applied, "the rewritten row must be applied");
    assert_eq!(kind_of(&db, "fbx_clips"), "model");

    // The marker itself: count and versions alone no longer decide.
    let index = schema::open_reader(&db).unwrap();
    let m1 = build::count_cached_analysis(&index, &cache, "kit-a").unwrap();
    put(&cache, &hash, &envelope(0), 3_000);
    assert_eq!(
        build::count_cached_analysis(&index, &cache, "kit-a").unwrap(),
        m1,
        "an unclaimed rewrite does not move it"
    );
    claim();
    let m2 = build::count_cached_analysis(&index, &cache, "kit-a").unwrap();
    assert_eq!(m1.0, m2.0);
    assert_ne!(m1.1, m2.1);
    // and an empty cache still adds nothing to the signature
    assert_eq!(build::full_signature_v5("base", 0, (0, 0)), "base");
}
