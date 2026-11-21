//! WP-75 (contract v5 §19.25.9 item 2, QA-8 N1): the index has indexes on the child columns of
//! its foreign keys, on a fresh index and on one built before them, without a schema version
//! change; and replacing a pack deletes its rows without a scan per row.
#[path = "fixtures/wp17/common.rs"]
mod common;

use std::path::Path;

use asset_core::index::build;
use asset_core::index::schema::{self, FK_CHILD_INDEXES};
use asset_core::index::sync::sync;
use common::*;
use rusqlite::Connection;

/// The `(name, table, column)` of every index on a foreign-key child column that §19.25.9 item 2
/// names, as SQLite reports them.
fn fk_indexes(db: &Path) -> Vec<(String, String, String)> {
    let conn = schema::open_reader(db).unwrap();
    let mut out = Vec::new();
    for (name, _) in FK_CHILD_INDEXES {
        let table: Option<String> = conn
            .query_row(
                "SELECT tbl_name FROM sqlite_master WHERE type = 'index' AND name = ?1",
                [name],
                |r| r.get(0),
            )
            .ok();
        let Some(table) = table else { continue };
        let col: String = conn
            .query_row(&format!("PRAGMA index_info({name})"), [], |r| r.get(2))
            .unwrap();
        out.push(((*name).to_owned(), table, col));
    }
    out
}

fn expected() -> Vec<(String, String, String)> {
    [
        ("idx_representations_file", "representations", "file_id"),
        ("idx_file_refs_target", "file_refs", "target_file_id"),
        ("idx_handles_asset", "handles", "asset_id"),
        ("idx_regions_parent", "regions", "parent_id"),
    ]
    .iter()
    .map(|(a, b, c)| ((*a).to_owned(), (*b).to_owned(), (*c).to_owned()))
    .collect()
}

/// An index as a build before WP-75 left it: the same rows and `user_version`, none of the
/// foreign-key child indexes.
fn drop_fk_indexes(db: &Path) {
    let conn = Connection::open(db).unwrap();
    for (name, _) in FK_CHILD_INDEXES {
        conn.execute_batch(&format!("DROP INDEX IF EXISTS {name}"))
            .unwrap();
    }
}

fn user_version(db: &Path) -> u32 {
    schema::user_version(&schema::open_reader(db).unwrap()).unwrap()
}

#[test]
fn fk_child_indexes_exist_on_a_fresh_index() {
    let dir = tempfile::tempdir().unwrap();
    let (cat, ..) = two_pack_catalog(dir.path());
    // First sync: a rebuild.
    let db = dir.path().join("index.sqlite3");
    assert!(sync(&cat, &db).unwrap().rebuilt);
    assert_eq!(fk_indexes(&db), expected());
    // An explicit rebuild.
    let rb = dir.path().join("rebuilt.sqlite3");
    build::rebuild(&cat, &rb).unwrap();
    assert_eq!(fk_indexes(&rb), expected());
    // A writer open of an empty, migrated database.
    let raw = dir.path().join("raw.sqlite3");
    let mut conn = schema::open_writer(&raw).unwrap();
    schema::migrate(&mut conn, schema::INDEX_MIGRATIONS, "raw").unwrap();
    schema::ensure_fk_indexes(&conn).unwrap();
    schema::ensure_fk_indexes(&conn).unwrap();
    drop(conn);
    assert_eq!(fk_indexes(&raw), expected());
    // No schema version change (§19.25.9 item 2 adds no migration).
    assert_eq!(schema::INDEX_MIGRATIONS.len(), 1);
    assert_eq!(user_version(&db), 1);
}

#[test]
fn an_older_index_gains_them_at_the_next_sync_and_stays_readable() {
    let dir = tempfile::tempdir().unwrap();
    let (cat, _a, b) = two_pack_catalog(dir.path());
    let db = dir.path().join("index.sqlite3");
    sync(&cat, &db).unwrap();
    drop_fk_indexes(&db);
    assert!(fk_indexes(&db).is_empty());
    // A reader opens the older index as it is (no migration is pending).
    let n: i64 = schema::open_reader(&db)
        .unwrap()
        .query_row("SELECT count(*) FROM assets", [], |r| r.get(0))
        .unwrap();
    assert!(n > 0);
    assert_eq!(user_version(&db), 1);

    // A sync with nothing to apply still adds them, and changes no row.
    let gen = schema::read_meta(&schema::open_reader(&db).unwrap())
        .unwrap()
        .unwrap()
        .generation;
    let r = sync(&cat, &db).unwrap();
    assert!(!r.applied && !r.rebuilt, "{r:?}");
    assert_eq!(r.generation, gen);
    assert_eq!(fk_indexes(&db), expected());
    assert_eq!(user_version(&db), 1);

    // Replacing a pack (a new release) works with them and leaves no orphan row.
    drop_fk_indexes(&db);
    tick();
    let mut b2 = b.clone();
    b2.version = "1.1.0".into();
    b2.seq = 2;
    b2.rev = 5;
    write_pack(&cat, &b2);
    let r = sync(&cat, &db).unwrap();
    assert!(r.applied && !r.rebuilt, "{r:?}");
    assert_eq!(fk_indexes(&db), expected());
    let conn = schema::open_reader(&db).unwrap();
    let violations: i64 = conn
        .query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(violations, 0);
}

/// The replace path deletes child rows through the new indexes: SQLite's plan for the
/// foreign-key check of a `files` delete searches `representations` and `file_refs` by index.
#[test]
fn deleting_files_uses_the_child_indexes() {
    let dir = tempfile::tempdir().unwrap();
    let raw = dir.path().join("raw.sqlite3");
    let mut conn = schema::open_writer(&raw).unwrap();
    schema::migrate(&mut conn, schema::INDEX_MIGRATIONS, "raw").unwrap();
    schema::ensure_fk_indexes(&conn).unwrap();
    for (sql, want) in [
        (
            "SELECT 1 FROM representations WHERE file_id = 1",
            "idx_representations_file",
        ),
        (
            "SELECT 1 FROM file_refs WHERE target_file_id = 1",
            "idx_file_refs_target",
        ),
        (
            "SELECT 1 FROM handles WHERE asset_id = 'a'",
            "idx_handles_asset",
        ),
        (
            "SELECT 1 FROM regions WHERE parent_id = 'a'",
            "idx_regions_parent",
        ),
    ] {
        let plan: String = conn
            .query_row(&format!("EXPLAIN QUERY PLAN {sql}"), [], |r| r.get(3))
            .unwrap();
        assert!(plan.contains(want), "{sql}: {plan}");
    }
}
