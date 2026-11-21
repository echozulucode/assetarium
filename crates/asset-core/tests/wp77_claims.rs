//! WP-77C (FE-8 L2, L3), contract v5 §19.26.11: the backfill never sets a fresher claim back, and
//! claims whose analysis row is gone are pruned, so they cannot re-join a row written later.
//! Rows are written straight into the cache; [`schema::claim_analysis`] stands in for
//! `analyze_finish`.
#[path = "fixtures/wp17/common.rs"]
mod common;

use std::collections::BTreeMap;
use std::path::Path;

use asset_core::index::build;
use asset_core::index::schema::{self, ClaimRow, ClaimsMode};
use asset_core::index::sync::{sync, sync_with, SyncOptions};
use common::*;
use rusqlite::{params, Connection};

fn put(cache: &Connection, blob: &str, analyzer: &str, version: i64, created_at: i64) {
    let json = serde_json::json!({
        "$analysis": 1, "analyzer": analyzer, "version": version, "status": "ok",
        "index": {}, "facts": null
    })
    .to_string();
    cache
        .execute(
            "INSERT OR REPLACE INTO analysis (blob, analyzer, version, json, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![blob, analyzer, version, json, created_at],
        )
        .unwrap();
}

fn claim(cache: &Connection, slug: &str, blob: &str, analyzer: &str) -> usize {
    schema::claim_analysis(
        cache,
        &[(slug.to_owned(), blob.to_owned(), analyzer.to_owned())],
    )
    .unwrap()
}

fn claim_of(cache: &Connection, slug: &str, blob: &str) -> Option<(i64, i64)> {
    cache
        .query_row(
            "SELECT version, created_at FROM analysis_claims WHERE slug = ?1 AND blob = ?2",
            params![slug, blob],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .ok()
}

fn claims_of_slug(cache: &Connection, slug: &str) -> i64 {
    cache
        .query_row(
            "SELECT count(*) FROM analysis_claims WHERE slug = ?1",
            [slug],
            |r| r.get(0),
        )
        .unwrap()
}

fn hashes(db: &Path, slug: &str) -> Vec<String> {
    let c = schema::open_reader(db).unwrap();
    let mut st = c
        .prepare(
            "SELECT f.hash FROM files f JOIN packs p ON p.id = f.pack_id \
             WHERE p.slug = ?1 AND f.ext = 'png' ORDER BY f.rel_path",
        )
        .unwrap();
    let v = st
        .query_map([slug], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    v
}

fn sigs(db: &Path) -> BTreeMap<String, String> {
    let c = schema::open_reader(db).unwrap();
    let mut st = c.prepare("SELECT slug, catalog_sig FROM packs").unwrap();
    let v = st
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    v
}

/// Touch `pack.yaml` of `slug` (same bytes, new mtime): the pack's stat signature changes, so the
/// next sync reloads it and runs its `before_apply` hook.
fn touch_pack(cat: &Path, slug: &str) {
    let py = catalog_pack_dir(cat, slug).join("pack.yaml");
    let bytes = std::fs::read(&py).unwrap();
    tick();
    std::fs::write(&py, bytes).unwrap();
}

/// FE-8 L2: the first sync after the upgrade reads row R as (v1, t1) for its backfill; an analysis
/// job then rewrites R as (v2, t2) and claims it; the sync commits and records its backfill. The
/// fresher claim stays, so the pack reloads for that analysis.
#[test]
fn backfill_keeps_a_fresher_claim() {
    let dir = tempfile::tempdir().unwrap();
    let (cat, _, _) = two_pack_catalog(dir.path());
    let db = dir.path().join("index.sqlite3");
    sync(&cat, &db).unwrap();
    let cache_path = schema::cache_path_for(&db);
    let cache = schema::open_cache(&cache_path).unwrap();
    let b = hashes(&db, "tiny-town");
    put(&cache, &b[0], "image", 1, 1_000);
    // Pre-WP-76 state: the row, no claims, no flag; the index built with the old marker.
    build::rebuild(&cat, &db).unwrap();
    cache
        .execute_batch("DROP TABLE analysis_claims; DROP TABLE cache_flags;")
        .unwrap();
    let cache = schema::open_cache(&cache_path).unwrap();
    assert_eq!(schema::claims_mode(&cache), ClaimsMode::Backfill);
    let before = sigs(&db);

    // dungeon-kit changed, so the sync applies rows and runs the hook after tiny-town's marker
    // (and its backfill claim (1, 1000)) was read.
    touch_pack(&cat, "dungeon-kit");
    let blob = b[0].clone();
    let path = cache_path.clone();
    let opts = SyncOptions {
        roots: None,
        before_apply: Some(Box::new(move |_| {
            let c = schema::open_cache(&path).unwrap();
            put(&c, &blob, "image", 2, 2_000);
            assert_eq!(claim(&c, "tiny-town", &blob, "image"), 1);
        })),
    };
    let rep = sync_with(&cat, &db, &opts).unwrap();
    assert_eq!(rep.packs_updated, ["dungeon-kit"]);
    assert_eq!(schema::claims_mode(&cache), ClaimsMode::Claimed);
    assert_eq!(
        claim_of(&cache, "tiny-town", &b[0]),
        Some((2, 2_000)),
        "the backfill must not set the job's claim back"
    );
    assert_eq!(sigs(&db)["tiny-town"], before["tiny-town"]);
    // The next sync sees the job's claim: tiny-town reloads for that analysis.
    let rep = sync(&cat, &db).unwrap();
    assert_eq!(rep.packs_updated, ["tiny-town"]);
    assert!(sigs(&db)["tiny-town"].ends_with(&format!("+a1.{}", (2i64 << 40) | 2_000)));

    // The backfill still records an older claim it finds, and moves one forward.
    put(&cache, &b[1], "image", 1, 3_000);
    let row = |created_at: i64| ClaimRow {
        slug: "dungeon-kit".into(),
        blob: b[1].clone(),
        analyzer: "image".into(),
        version: 1,
        created_at,
    };
    assert_eq!(
        schema::put_claim_rows(&cache, &[row(2_000)], false).unwrap(),
        1
    );
    assert_eq!(
        schema::put_claim_rows(&cache, &[row(3_000)], false).unwrap(),
        1
    );
    assert_eq!(
        schema::put_claim_rows(&cache, &[row(2_500)], false).unwrap(),
        0
    );
    assert_eq!(claim_of(&cache, "dungeon-kit", &b[1]), Some((1, 3_000)));
}

/// FE-8 L3: after the rows are cleared, the sync drops the claims they had; when another pack's
/// job writes the row again, the old claim no longer joins it and the pack stays put.
#[test]
fn claims_without_a_row_are_pruned() {
    let dir = tempfile::tempdir().unwrap();
    let (cat, _, _) = two_pack_catalog(dir.path());
    let db = dir.path().join("index.sqlite3");
    sync(&cat, &db).unwrap();
    let cache = schema::open_cache(&schema::cache_path_for(&db)).unwrap();
    assert!(!sync(&cat, &db).unwrap().applied);
    assert_eq!(schema::claims_mode(&cache), ClaimsMode::Claimed);
    let s0 = sigs(&db);
    let b = hashes(&db, "tiny-town");
    put(&cache, &b[0], "image", 1, 1_000);
    put(&cache, &b[1], "image", 1, 1_000);
    claim(&cache, "tiny-town", &b[0], "image");
    claim(&cache, "tiny-town", &b[1], "image");
    assert_eq!(sync(&cat, &db).unwrap().packs_updated, ["tiny-town"]);
    assert_eq!(claims_of_slug(&cache, "tiny-town"), 2);

    // A cache clear (of one row): the pack reloads and the claim without a row goes.
    cache
        .execute("DELETE FROM analysis WHERE blob = ?1", [&b[0]])
        .unwrap();
    assert_eq!(sync(&cat, &db).unwrap().packs_updated, ["tiny-town"]);
    assert_eq!(claims_of_slug(&cache, "tiny-town"), 1);
    assert_eq!(claim_of(&cache, "tiny-town", &b[0]), None);
    assert!(
        claim_of(&cache, "tiny-town", &b[1]).is_some(),
        "a live claim stays"
    );
    let s1 = sigs(&db);

    // Another pack's job writes the row again (and claims it for itself): tiny-town stays put.
    put(&cache, &b[0], "image", 1, 5_000);
    claim(&cache, "dungeon-kit", &b[0], "image");
    let rep = sync(&cat, &db).unwrap();
    assert!(rep.packs_updated.is_empty(), "{:?}", rep.packs_updated);
    assert_eq!(sigs(&db), s1);
    assert_ne!(s1["tiny-town"], s0["tiny-town"]);

    // A rebuild prunes too; nothing is deleted while the row exists.
    cache.execute("DELETE FROM analysis", []).unwrap();
    build::rebuild(&cat, &db).unwrap();
    let left: i64 = cache
        .query_row("SELECT count(*) FROM analysis_claims", [], |r| r.get(0))
        .unwrap();
    assert_eq!(left, 0);
    put(&cache, &b[1], "image", 1, 6_000);
    claim(&cache, "tiny-town", &b[1], "image");
    let orphan = ClaimRow {
        slug: "tiny-town".into(),
        blob: b[1].clone(),
        analyzer: "image".into(),
        version: 1,
        created_at: 6_000,
    };
    assert_eq!(schema::delete_orphan_claims(&cache, &[orphan]).unwrap(), 0);
    assert_eq!(claims_of_slug(&cache, "tiny-town"), 1);
}
