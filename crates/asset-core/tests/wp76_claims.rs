//! WP-76C1 (contract v5 §19.26.11): the analysis marker in claimed and backfill modes, at the
//! index level. Rows are written straight into the cache here; [`schema::claim_analysis`] stands
//! in for `analyze_finish`.
#[path = "fixtures/wp17/common.rs"]
mod common;

use std::collections::BTreeMap;
use std::path::Path;

use asset_core::index::schema::{self, ClaimsMode};
use asset_core::index::{build, sync::sync};
use common::*;
use rusqlite::{params, Connection};

fn put(cache: &Connection, blob: &str, analyzer: &str, created_at: i64) {
    let json = serde_json::json!({
        "$analysis": 1, "analyzer": analyzer, "version": 1, "status": "ok",
        "index": {}, "facts": null
    })
    .to_string();
    cache
        .execute(
            "INSERT OR REPLACE INTO analysis (blob, analyzer, version, json, created_at) VALUES (?1, ?2, 1, ?3, ?4)",
            params![blob, analyzer, json, created_at],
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

/// Two packs (dungeon-kit, tiny-town) synced once with a cache: the first sync with a cache
/// backfills (nothing to claim) and switches to claimed mode.
fn setup(dir: &Path) -> (std::path::PathBuf, std::path::PathBuf, Connection) {
    let (cat, _, _) = two_pack_catalog(dir);
    let db = dir.join("index.sqlite3");
    sync(&cat, &db).unwrap();
    let cache = schema::open_cache(&schema::cache_path_for(&db)).unwrap();
    assert_eq!(schema::claims_mode(&cache), ClaimsMode::Backfill);
    let rep = sync(&cat, &db).unwrap();
    assert!(!rep.applied);
    assert_eq!(schema::claims_mode(&cache), ClaimsMode::Claimed);
    (cat, db, cache)
}

#[test]
fn only_claimed_rows_move_a_pack() {
    let dir = tempfile::tempdir().unwrap();
    let (cat, db, cache) = setup(dir.path());
    let (a, b) = (hashes(&db, "dungeon-kit"), hashes(&db, "tiny-town"));
    assert!(!a.is_empty() && b.len() >= 2);
    let s0 = sigs(&db);

    // A row nobody claimed (an older build, or another pack's job): no reload.
    put(&cache, &a[0], "image", 1_000);
    let rep = sync(&cat, &db).unwrap();
    assert!(!rep.applied && rep.packs_updated.is_empty());
    assert_eq!(sigs(&db), s0);

    // tiny-town's job: only tiny-town moves.
    put(&cache, &b[0], "image", 1_000);
    assert_eq!(claim(&cache, "tiny-town", &b[0], "image"), 1);
    assert_eq!(claim(&cache, "tiny-town", &b[0], "image"), 0, "idempotent");
    let rep = sync(&cat, &db).unwrap();
    assert_eq!(rep.packs_updated, ["tiny-town"]);
    let s1 = sigs(&db);
    assert_eq!(s1["dungeon-kit"], s0["dungeon-kit"]);
    assert!(s1["tiny-town"].ends_with(&format!("+a1.{}", (1i64 << 40) | 1_000)));

    // dungeon-kit claims the row it already had: it reloads now.
    claim(&cache, "dungeon-kit", &a[0], "image");
    let rep = sync(&cat, &db).unwrap();
    assert_eq!(rep.packs_updated, ["dungeon-kit"]);

    // A forced rewrite of a claimed row moves only a pack that claims it again.
    put(&cache, &b[0], "image", 2_000);
    assert!(
        !sync(&cat, &db).unwrap().applied,
        "the claim keeps its values"
    );
    assert_eq!(claim(&cache, "tiny-town", &b[0], "image"), 1);
    assert_eq!(sync(&cat, &db).unwrap().packs_updated, ["tiny-town"]);

    // A claim whose row is gone does not count, so the pack reloads.
    cache
        .execute("DELETE FROM analysis WHERE blob = ?1", [&b[0]])
        .unwrap();
    assert_eq!(sync(&cat, &db).unwrap().packs_updated, ["tiny-town"]);
    assert_eq!(sigs(&db)["tiny-town"], s0["tiny-town"]);

    // `refs` rows are never claimed.
    assert_eq!(claim(&cache, "tiny-town", &b[1], "refs"), 0);
    // Neither is a pair without a row.
    assert_eq!(claim(&cache, "tiny-town", &b[1], "image"), 0);
}

#[test]
fn backfill_keeps_the_marker_and_switches_once() {
    let dir = tempfile::tempdir().unwrap();
    let (cat, _, _) = two_pack_catalog(dir.path());
    let db = dir.path().join("index.sqlite3");
    sync(&cat, &db).unwrap();
    let cache = schema::open_cache(&schema::cache_path_for(&db)).unwrap();
    let (a, b) = (hashes(&db, "dungeon-kit"), hashes(&db, "tiny-town"));
    put(&cache, &a[0], "image", 1_000);
    put(&cache, &b[0], "image", 1_200);
    put(&cache, &b[1], "image", 1_100);
    // Pre-WP-76 state: rows, no claims, no flag; the index rebuilt with the old marker.
    build::rebuild(&cat, &db).unwrap();
    assert_eq!(schema::claims_mode(&cache), ClaimsMode::Claimed);
    cache
        .execute_batch("DROP TABLE analysis_claims; DROP TABLE cache_flags;")
        .unwrap();
    let old = sigs(&db);
    assert!(old["dungeon-kit"].ends_with(&format!("+a1.{}", (1i64 << 40) | 1_000)));
    assert!(old["tiny-town"].ends_with(&format!("+a2.{}", (2i64 << 40) | 1_200)));

    // Backfill mode (flag absent) gives the old marker: nothing reloads.
    let cache = schema::open_cache(&schema::cache_path_for(&db)).unwrap();
    assert_eq!(schema::claims_mode(&cache), ClaimsMode::Backfill);
    let index = schema::open_reader(&db).unwrap();
    let mut rows = Vec::new();
    let m = build::count_cached_analysis_with(
        &index,
        &cache,
        "tiny-town",
        ClaimsMode::Backfill,
        Some(&mut rows),
    )
    .unwrap();
    assert_eq!(m, (2, (2i64 << 40) | 1_200));
    assert_eq!(rows.len(), 2);
    drop(index);
    let rep = sync(&cat, &db).unwrap();
    assert!(!rep.applied && rep.packs_updated.is_empty());
    assert_eq!(sigs(&db), old, "byte-identical");
    assert_eq!(schema::claims_mode(&cache), ClaimsMode::Claimed);
    let n: i64 = cache
        .query_row("SELECT count(*) FROM analysis_claims", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, 3);
    let uv: i64 = cache
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(uv, 2);
    // Claimed mode gives the same value for every pack at the switch.
    let index = schema::open_reader(&db).unwrap();
    for slug in ["dungeon-kit", "tiny-town"] {
        assert_eq!(
            build::count_cached_analysis_with(&index, &cache, slug, ClaimsMode::Claimed, None)
                .unwrap(),
            build::count_cached_analysis_with(&index, &cache, slug, ClaimsMode::Backfill, None)
                .unwrap(),
            "{slug}"
        );
    }
    assert!(!sync(&cat, &db).unwrap().applied);
}

#[test]
fn a_pack_that_fails_to_load_defers_the_switch() {
    let dir = tempfile::tempdir().unwrap();
    let (cat, _, _) = two_pack_catalog(dir.path());
    let db = dir.path().join("index.sqlite3");
    sync(&cat, &db).unwrap();
    let cache = schema::open_cache(&schema::cache_path_for(&db)).unwrap();
    // A changed pack.yaml that does not parse: the pack is an error, the flag waits.
    let py = catalog_pack_dir(&cat, "tiny-town").join("pack.yaml");
    let good = std::fs::read(&py).unwrap();
    tick();
    std::fs::write(&py, b"{ not: [yaml").unwrap();
    let rep = sync(&cat, &db).unwrap();
    assert_eq!(rep.errors.len(), 1, "{:?}", rep.errors);
    assert_eq!(schema::claims_mode(&cache), ClaimsMode::Backfill);
    tick();
    std::fs::write(&py, good).unwrap();
    let rep = sync(&cat, &db).unwrap();
    assert!(rep.errors.is_empty());
    assert_eq!(schema::claims_mode(&cache), ClaimsMode::Claimed);
}

#[test]
fn rebuild_drops_claims_of_packs_not_in_the_catalog() {
    let dir = tempfile::tempdir().unwrap();
    let (cat, db, cache) = setup(dir.path());
    let b = hashes(&db, "tiny-town");
    put(&cache, &b[0], "image", 1_000);
    claim(&cache, "tiny-town", &b[0], "image");
    claim(&cache, "dungeon-kit", &b[0], "image");
    std::fs::remove_dir_all(catalog_pack_dir(&cat, "tiny-town")).unwrap();
    build::rebuild(&cat, &db).unwrap();
    let left: Vec<String> = schema::claimed_slugs(&cache).unwrap();
    assert_eq!(left, ["dungeon-kit"]);
}
