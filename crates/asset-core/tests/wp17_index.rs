//! WP-17 index tests: migrations, row scope, rebuild == incremental, concurrent sync.
#[path = "fixtures/wp17/common.rs"]
mod common;

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::{Arc, Barrier};

use asset_core::index::build;
use asset_core::index::schema::{self, Migration, INDEX_MIGRATIONS};
use asset_core::index::sync::{sync, sync_with, SyncOptions};
use asset_core::refs::{ExtractedRef, RefKind, RefsResult};
use asset_core::{CoreError, GuardError};
use common::*;
use rusqlite::types::Value;
use rusqlite::Connection;

fn val(v: Value) -> String {
    match v {
        Value::Null => "NULL".into(),
        Value::Integer(i) => i.to_string(),
        Value::Real(r) => r.to_string(),
        Value::Text(t) => t,
        Value::Blob(b) => format!("blob{}", b.len()),
    }
}

fn dump_sql(conn: &Connection, sql: &str) -> Vec<String> {
    let mut st = conn.prepare(sql).unwrap();
    let n = st.column_count();
    let mut rows: Vec<String> = st
        .query_map([], |r| {
            Ok((0..n)
                .map(|i| val(r.get::<_, Value>(i).unwrap()))
                .collect::<Vec<_>>()
                .join("|"))
        })
        .unwrap()
        .map(Result::unwrap)
        .collect();
    rows.sort();
    rows
}

/// Every table, keyed by natural keys (surrogate row IDs, `mtime_ns` and the epoch, generation and
/// build time of `meta` are excluded).
fn dump(db: &Path) -> BTreeMap<&'static str, Vec<String>> {
    let conn = schema::open_reader(db).unwrap();
    let q: [(&str, &str); 15] = [
        ("meta", "SELECT taxonomy_sig, taxonomy_version FROM meta"),
        ("packs", "SELECT slug,title,publisher,license_id,commit_to_repo,rules,current_release,current_seq,catalog_sig FROM packs"),
        ("subpacks", "SELECT p.slug,s.slug,s.alias,s.title,s.folder FROM subpacks s JOIN packs p ON p.id=s.pack_id"),
        ("releases", "SELECT p.slug,r.version,r.seq,r.manifest_b3,r.files,r.bytes FROM releases r JOIN packs p ON p.id=r.pack_id"),
        ("files", "SELECT p.slug,f.rel_path,f.path_key,f.size,f.hash,f.sha256,f.media,f.ext,s.slug,f.asset_id,f.roles FROM files f JOIN packs p ON p.id=f.pack_id LEFT JOIN subpacks s ON s.id=f.subpack_id"),
        ("assets", "SELECT a.id,p.slug,s.slug,a.handle,a.name,a.logical_key,a.media,a.kind,a.category,a.status,a.first_seen,a.last_seen,a.changed_in,a.parent_id,a.rig,a.path_rank FROM assets a JOIN packs p ON p.id=a.pack_id LEFT JOIN subpacks s ON s.id=a.subpack_id"),
        ("handles", "SELECT handle,asset_id,current FROM handles"),
        ("representations", "SELECT r.asset_id,r.format,f.rel_path FROM representations r JOIN files f ON f.id=r.file_id"),
        ("companions", "SELECT c.asset_id,c.format,f.rel_path,c.via FROM companions c JOIN files f ON f.id=c.file_id"),
        ("file_refs", "SELECT p.slug,f.rel_path,r.ord,r.rel,r.raw,t.rel_path,r.embedded,r.unresolved_reason FROM file_refs r JOIN files f ON f.id=r.file_id JOIN packs p ON p.id=f.pack_id LEFT JOIN files t ON t.id=r.target_file_id"),
        ("regions", "SELECT * FROM regions"),
        ("tags", "SELECT * FROM tags"),
        ("facets", "SELECT * FROM facets"),
        ("count_files", "SELECT count(*) FROM files"),
        ("count_assets", "SELECT count(*) FROM assets"),
    ];
    q.iter()
        .map(|(k, sql)| (*k, dump_sql(&conn, sql)))
        .collect()
}

fn assert_same(a: &Path, b: &Path, what: &str) {
    let (da, db) = (dump(a), dump(b));
    assert!(
        !da["files"].is_empty() && !da["assets"].is_empty(),
        "{what}: empty dump"
    );
    for (k, va) in &da {
        assert_eq!(
            va, &db[k],
            "{what}: table {k} differs between incremental and rebuild"
        );
    }
}

fn rebuilt_copy(cat: &Path, dir: &Path, name: &str) -> std::path::PathBuf {
    let p = dir.join(name);
    build::rebuild(cat, &p).unwrap();
    p
}

fn meta(db: &Path) -> schema::Meta {
    schema::read_meta(&schema::open_reader(db).unwrap())
        .unwrap()
        .unwrap()
}

// ------------------------------------------------------------------ migrations

#[test]
fn migrations_are_idempotent_and_newer_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("index.sqlite3");
    let mut conn = schema::open_writer(&db).unwrap();
    let r1 = schema::migrate(&mut conn, INDEX_MIGRATIONS, "index").unwrap();
    assert_eq!((r1.from, r1.to, r1.rebuild_needed), (0, 1, false));
    let r2 = schema::migrate(&mut conn, INDEX_MIGRATIONS, "index").unwrap();
    assert_eq!((r2.from, r2.to), (1, 1));
    assert_eq!(schema::user_version(&conn).unwrap(), 1);
    // the DDL exists exactly once
    let n: i64 = conn
        .query_row(
            "SELECT count(*) FROM sqlite_master WHERE name='assets'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(n, 1);
    // pragmas of §6
    let fk: i64 = conn
        .query_row("PRAGMA foreign_keys", [], |r| r.get(0))
        .unwrap();
    assert_eq!(fk, 1);
    let jm: String = conn
        .query_row("PRAGMA journal_mode", [], |r| r.get(0))
        .unwrap();
    assert_eq!(jm, "wal");
    let bt: i64 = conn
        .query_row("PRAGMA busy_timeout", [], |r| r.get(0))
        .unwrap();
    assert_eq!(bt, 5000);

    // a newer database is refused by migrate, by the reader and by sync (and is left alone)
    conn.pragma_update(None, "user_version", 99).unwrap();
    let e = schema::migrate(&mut conn, INDEX_MIGRATIONS, "index").unwrap_err();
    assert!(
        matches!(
            e,
            CoreError::Guard(GuardError::NewerFormat {
                found: 99,
                supported: 1,
                ..
            })
        ),
        "{e}"
    );
    drop(conn);
    assert!(matches!(
        schema::open_reader(&db).unwrap_err(),
        CoreError::Guard(GuardError::NewerFormat { .. })
    ));
    let (cat, ..) = two_pack_catalog(dir.path());
    let e = sync(&cat, &db).unwrap_err();
    assert!(
        matches!(e, CoreError::Guard(GuardError::NewerFormat { .. })),
        "{e}"
    );
    let c = Connection::open(&db).unwrap();
    let v: i64 = c
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(v, 99, "a newer index is never overwritten");
}

#[test]
fn migrations_are_append_only_and_rebuild_kind_is_reported() {
    const M: &[Migration] = &[
        Migration {
            name: "1",
            sql: "CREATE TABLE a (x INTEGER);",
            rebuild: false,
        },
        Migration {
            name: "2",
            sql: "CREATE TABLE b (x INTEGER);",
            rebuild: false,
        },
        Migration {
            name: "3",
            sql: "DROP TABLE a; CREATE TABLE a (y TEXT);",
            rebuild: true,
        },
    ];
    let mut conn = Connection::open_in_memory().unwrap();
    // a database at version 1 only runs what follows
    schema::migrate(&mut conn, &M[..1], "t").unwrap();
    conn.execute("INSERT INTO a (x) VALUES (7)", []).unwrap();
    let p = schema::plan(1, M, "t").unwrap();
    assert!(p.rebuild && p.current == 1 && p.target == 3);
    let p = schema::plan(2, &M[..2], "t").unwrap();
    assert!(!p.rebuild);
    let r = schema::migrate(&mut conn, M, "t").unwrap();
    assert_eq!((r.from, r.to, r.rebuild_needed), (1, 3, true));
    assert_eq!(schema::user_version(&conn).unwrap(), 3);
    assert!(
        conn.execute("INSERT INTO a (x) VALUES (1)", []).is_err(),
        "table was recreated"
    );
}

#[test]
fn cache_has_its_own_migrations() {
    let dir = tempfile::tempdir().unwrap();
    let c = schema::open_cache(&dir.path().join("cache.sqlite3")).unwrap();
    // contract v5 §19.3.3 adds 0002_previews
    assert_eq!(
        schema::user_version(&c).unwrap(),
        schema::CACHE_MIGRATIONS.len() as u32
    );
    let n: i64 = c
        .query_row(
            "SELECT count(*) FROM sqlite_master WHERE name IN ('analysis','thumbs','llm_cache')",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(n, 3);
    let blob = asset_core::types::BlobHash::of(b"x");
    assert!(schema::get_refs(&c, &blob).unwrap().is_none());
    let r = RefsResult {
        animations: Some(2),
        ..RefsResult::default()
    };
    schema::put_refs(&c, &blob, &r).unwrap();
    assert_eq!(schema::get_refs(&c, &blob).unwrap(), Some(r));
}

// ------------------------------------------------------------------ build, row scope

#[test]
fn build_rows_follow_the_row_scope() {
    let dir = tempfile::tempdir().unwrap();
    let (cat, a, _b) = two_pack_catalog(dir.path());
    // a pending manifest (seq 2) that the ledger does not name: ignored
    write_pending_manifest(&cat, &a, "2.0.0", 2);
    let db = dir.path().join("data").join("index.sqlite3");
    let rep = sync(&cat, &db).unwrap();
    assert!(
        rep.applied && rep.rebuilt && rep.errors.is_empty(),
        "{rep:?}"
    );
    assert_eq!(rep.generation, 1);

    let conn = schema::open_reader(&db).unwrap();
    let one = |sql: &str| -> i64 { conn.query_row(sql, [], |r| r.get(0)).unwrap() };
    assert_eq!(one("SELECT count(*) FROM packs"), 2);
    // releases: committed only
    assert_eq!(one("SELECT count(*) FROM releases r JOIN packs p ON p.id=r.pack_id WHERE p.slug='dungeon-kit'"), 1);
    assert_eq!(
        one("SELECT count(*) FROM releases WHERE version='2.0.0'"),
        0
    );
    // dungeon: 3 models x 4 files + 1 sprite = 13 files; 5 assets (one tombstoned)
    assert_eq!(one("SELECT count(*) FROM files f JOIN packs p ON p.id=f.pack_id WHERE p.slug='dungeon-kit'"), 13);
    assert_eq!(one("SELECT count(*) FROM assets a JOIN packs p ON p.id=a.pack_id WHERE p.slug='dungeon-kit'"), 5);
    assert_eq!(
        one("SELECT count(*) FROM assets WHERE status='tombstoned'"),
        1
    );
    // a tombstoned asset has an assets row, no file rows, no representations
    let tomb: String = conn
        .query_row("SELECT id FROM assets WHERE status='tombstoned'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(
        one(&format!(
            "SELECT count(*) FROM files WHERE asset_id='{tomb}'"
        )),
        0
    );
    assert_eq!(
        one(&format!(
            "SELECT count(*) FROM representations WHERE asset_id='{tomb}'"
        )),
        0
    );
    // roles: fbx/gltf are representations (1), bin and texture companions only (2, asset_id NULL), sprite standalone (4)
    let roles = |like: &str| -> (i64, Option<String>) {
        conn.query_row(
            "SELECT roles, asset_id FROM files WHERE rel_path LIKE ?1",
            [like],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap()
    };
    assert_eq!(roles("%/fbx/banner_blue.fbx").0, 1);
    assert!(roles("%/fbx/banner_blue.fbx").1.is_some());
    assert_eq!(roles("%/gltf/banner_blue.bin"), (2, None));
    assert_eq!(roles("%/Textures/banner_blue_tex.png"), (2, None));
    assert_eq!(roles("%/Sprites/torch.png").0, 4);
    // companions table lists them, with via
    assert_eq!(one("SELECT count(*) FROM companions WHERE via='ref'"), 4);
    assert_eq!(
        one("SELECT count(*) FROM companions WHERE via='sibling'"),
        4
    );
    // sub-packs: folder map and aliases
    let (alias, folder): (String, String) = conn
        .query_row(
            "SELECT alias, folder FROM subpacks WHERE slug='dungeon-pack-1-1'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(
        (alias.as_str(), folder.as_str()),
        ("dungeon", "Dungeon Pack 1.1")
    );
    // pack fields, license, commit_to_repo
    let (title, lic, commit, seq): (String, String, i64, i64) = conn.query_row(
        "SELECT title, license_id, commit_to_repo, current_seq FROM packs WHERE slug='dungeon-kit'", [],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).unwrap();
    assert_eq!(
        (title.as_str(), lic.as_str(), commit, seq),
        ("Dungeon Kit", "CC0-1.0", 1, 1)
    );
    // kind: media; category NULL; no tags yet
    assert_eq!(one("SELECT count(*) FROM assets WHERE kind='model'"), 4);
    assert_eq!(
        one("SELECT count(*) FROM assets WHERE category IS NOT NULL"),
        0
    );
    assert_eq!(one("SELECT count(*) FROM tags"), 0);
    // path_rank is a pack-local rank 0..n-1
    let (mn, mx): (i64, i64) = conn.query_row(
        "SELECT min(path_rank), max(path_rank) FROM assets a JOIN packs p ON p.id=a.pack_id WHERE p.slug='dungeon-kit'", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    assert_eq!((mn, mx), (0, 4));
    // meta
    let m = schema::read_meta(&conn).unwrap().unwrap();
    assert_eq!(m.epoch.len(), 8);
    assert!(m.epoch.chars().all(|c| c.is_ascii_hexdigit()));
    // unchanged catalog: nothing applied, no write
    let rep2 = sync(&cat, &db).unwrap();
    assert!(!rep2.applied && rep2.generation == 1, "{rep2:?}");
}

#[test]
fn handles_current_and_old_are_one_table() {
    let dir = tempfile::tempdir().unwrap();
    let cat = dir.path().join("catalog");
    let mut g = Group::model("Dungeon", "banner_blue");
    g.old_handles = vec!["banner-old".into(), "flag-blue".into()];
    let spec = PackSpec::new("kit-a", "Kit A")
        .subpack("Dungeon", "dungeon", "dungeon", None)
        .group(g);
    write_pack(&cat, &spec);
    let db = dir.path().join("index.sqlite3");
    sync(&cat, &db).unwrap();
    let conn = schema::open_reader(&db).unwrap();
    let rows = dump_sql(&conn, "SELECT handle, current FROM handles");
    assert_eq!(
        rows,
        vec![
            "kit-a/dungeon/banner-old|0",
            "kit-a/dungeon/banner_blue|1",
            "kit-a/dungeon/flag-blue|0"
        ]
    );
}

#[test]
fn file_refs_and_animation_kind_come_from_the_cache_not_from_asset_files() {
    let dir = tempfile::tempdir().unwrap();
    let cat = dir.path().join("catalog");
    let spec = PackSpec::new("kit-a", "Kit A")
        .subpack("Dungeon", "dungeon", "dungeon", None)
        .group(Group::model("Dungeon", "banner_blue"))
        .group(Group::model("Dungeon", "wall"));
    let w = write_pack(&cat, &spec);
    let db = dir.path().join("index.sqlite3");

    // without a cache: no file_refs, kind = media
    sync(&cat, &db).unwrap();
    let conn = schema::open_reader(&db).unwrap();
    assert_eq!(dump_sql(&conn, "SELECT * FROM file_refs").len(), 0);
    assert_eq!(
        dump_sql(&conn, "SELECT id FROM assets WHERE kind='animation'").len(),
        0
    );
    drop(conn);

    // fill the cache the way pack add will, then rebuild
    let banner = w.assets.iter().find(|a| a.name == "banner_blue").unwrap();
    let (gltf_path, gltf_hash) = banner.gltf.clone().unwrap();
    let cache = schema::open_cache(&schema::cache_path_for(&db)).unwrap();
    let res = RefsResult {
        refs: vec![
            ExtractedRef {
                kind: RefKind::GltfBuffer,
                raw: "banner_blue.bin".into(),
                target: Some("banner_blue.bin".into()),
                embedded: false,
                bad_encoding: false,
            },
            ExtractedRef {
                kind: RefKind::GltfImage,
                raw: "../Textures/BANNER_blue_tex.png".into(),
                target: Some("../Textures/BANNER_blue_tex.png".into()),
                embedded: false,
                bad_encoding: false,
            },
            ExtractedRef {
                kind: RefKind::GltfImage,
                raw: "data:image/png;base64,AAAA".into(),
                target: None,
                embedded: true,
                bad_encoding: false,
            },
            ExtractedRef {
                kind: RefKind::GltfImage,
                raw: "missing.png".into(),
                target: Some("missing.png".into()),
                embedded: false,
                bad_encoding: false,
            },
            ExtractedRef {
                kind: RefKind::GltfBuffer,
                raw: "C:/x/y.bin".into(),
                target: Some("C:/x/y.bin".into()),
                embedded: false,
                bad_encoding: false,
            },
        ],
        truncated: false,
        animations: Some(3),
        skins: Some(0),
        error: None,
        class: None,
    };
    schema::put_refs(&cache, &gltf_hash, &res).unwrap();
    drop(cache);
    build::rebuild(&cat, &db).unwrap();
    let conn = schema::open_reader(&db).unwrap();
    let rows = dump_sql(
        &conn,
        "SELECT f.rel_path, r.ord, r.rel, r.raw, t.rel_path, r.embedded, r.unresolved_reason FROM file_refs r JOIN files f ON f.id=r.file_id LEFT JOIN files t ON t.id=r.target_file_id",
    );
    assert_eq!(rows.len(), 5, "{rows:#?}");
    let s = |o: usize| format!("{gltf_path}|{o}|");
    assert!(
        rows.iter().any(|r| r.starts_with(&s(0))
            && r.contains("|gltf-buffer|banner_blue.bin|Dungeon/gltf/banner_blue.bin|0|NULL")),
        "{rows:#?}"
    );
    // case-insensitive target by key, resolved with ".." against the source folder
    assert!(
        rows.iter()
            .any(|r| r.starts_with(&s(1))
                && r.contains("|Dungeon/Textures/banner_blue_tex.png|0|NULL")),
        "{rows:#?}"
    );
    assert!(
        rows.iter()
            .any(|r| r.starts_with(&s(2)) && r.ends_with("|NULL|1|NULL")),
        "{rows:#?}"
    );
    assert!(
        rows.iter()
            .any(|r| r.starts_with(&s(3)) && r.ends_with("|NULL|0|not_found")),
        "{rows:#?}"
    );
    assert!(
        rows.iter()
            .any(|r| r.starts_with(&s(4)) && r.ends_with("|NULL|0|absolute")),
        "{rows:#?}"
    );
    // glTF animations make the model an `animation`
    let kinds = dump_sql(&conn, "SELECT name, kind FROM assets");
    assert_eq!(kinds, vec!["banner_blue|animation", "wall|model"]);
    // and an incremental sync after the cache changed nothing in the catalog leaves it alone
    let rep = sync(&cat, &db).unwrap();
    assert!(!rep.applied);
}

#[test]
fn a_broken_pack_is_reported_and_does_not_block_the_others() {
    let dir = tempfile::tempdir().unwrap();
    let (cat, a, b) = two_pack_catalog(dir.path());
    let db = dir.path().join("index.sqlite3");
    sync(&cat, &db).unwrap();
    tick();
    fs::write(
        common::catalog_pack_dir(&cat, "tiny-town").join("assets.ndjson"),
        "garbage\n",
    )
    .unwrap();
    let mut a2 = a.clone();
    a2.rev = 1;
    write_pack(&cat, &a2);
    let rep = sync(&cat, &db).unwrap();
    assert!(rep.applied);
    assert_eq!(rep.packs_updated, vec!["dungeon-kit"]);
    assert_eq!(rep.errors.len(), 1);
    assert_eq!(rep.errors[0].0, "tiny-town");
    // the broken pack keeps its old rows
    let conn = schema::open_reader(&db).unwrap();
    let n: i64 = conn
        .query_row(
            "SELECT count(*) FROM assets a JOIN packs p ON p.id=a.pack_id WHERE p.slug='tiny-town'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(n, 4);
    let _ = b;
}

// ------------------------------------------------------------------ rebuild == incremental

#[test]
fn incremental_sync_equals_full_rebuild() {
    let dir = tempfile::tempdir().unwrap();
    let (cat, a, b) = two_pack_catalog(dir.path());
    let db = dir.path().join("index.sqlite3");
    let r0 = sync(&cat, &db).unwrap();
    assert!(r0.rebuilt);
    let m0 = meta(&db);
    assert_same(
        &db,
        &rebuilt_copy(&cat, dir.path(), "rb0.sqlite3"),
        "initial",
    );

    // 1. modify one pack: new asset, a new release and changed hashes
    tick();
    let mut b2 = b.clone();
    b2.version = "1.1.0".into();
    b2.seq = 2;
    b2.rev = 5;
    b2 = b2.group(Group::image("Tilemap", "Tiles", "tile_lava"));
    write_pack(&cat, &b2);
    let r1 = sync(&cat, &db).unwrap();
    assert!(r1.applied && !r1.rebuilt, "{r1:?}");
    assert_eq!(r1.packs_updated, vec!["tiny-town"]);
    assert_eq!(r1.generation, m0.generation + 1);
    let m1 = meta(&db);
    assert_eq!(
        (m1.epoch.as_str(), m1.generation),
        (m0.epoch.as_str(), m0.generation + 1)
    );
    assert_same(
        &db,
        &rebuilt_copy(&cat, dir.path(), "rb1.sqlite3"),
        "modify one pack",
    );
    // the manifest of release 1.0.0 is still on disk: both releases are committed rows
    let conn = schema::open_reader(&db).unwrap();
    let n: i64 = conn.query_row("SELECT count(*) FROM releases r JOIN packs p ON p.id=r.pack_id WHERE p.slug='tiny-town'", [], |r| r.get(0)).unwrap();
    assert_eq!(n, 2);
    drop(conn);

    // 2. add a pack and remove another
    tick();
    let c = PackSpec::new("pixel-ui", "Pixel UI")
        .subpack("UI", "ui", "ui", None)
        .group(Group::image("UI", "Buttons", "button_ok"));
    write_pack(&cat, &c);
    fs::remove_dir_all(common::catalog_pack_dir(&cat, "dungeon-kit")).unwrap();
    let r2 = sync(&cat, &db).unwrap();
    assert!(r2.applied);
    assert_eq!(r2.packs_removed, vec!["dungeon-kit"]);
    assert_eq!(r2.packs_updated, vec!["pixel-ui"]);
    assert_eq!(r2.generation, m1.generation + 1);
    assert_same(
        &db,
        &rebuilt_copy(&cat, dir.path(), "rb2.sqlite3"),
        "add and remove",
    );

    // 3. bring the removed pack back with another license, plus a taxonomy file
    tick();
    let mut a3 = a.clone();
    a3.license = Some("CC-BY-4.0".into());
    write_pack(&cat, &a3);
    fs::write(
        cat.join("taxonomy.yaml"),
        "assetarium: 1\nversion: \"1\"\nkinds:\n  model: { media: model }\n",
    )
    .unwrap();
    let r3 = sync(&cat, &db).unwrap();
    assert!(r3.applied && r3.taxonomy_changed, "{r3:?}");
    assert_eq!(r3.generation, r2.generation + 1, "one bump per sync");
    let rb3 = rebuilt_copy(&cat, dir.path(), "rb3.sqlite3");
    assert_same(&db, &rb3, "readd and taxonomy");
    assert_eq!(meta(&db).taxonomy_version.as_deref(), Some("1"));

    // 4. taxonomy only
    tick();
    fs::write(cat.join("taxonomy.yaml"), "assetarium: 1\nversion: \"2\"\nkinds:\n  model: { media: model }\n  extra: { media: other }\n").unwrap();
    let r4 = sync(&cat, &db).unwrap();
    assert!(r4.applied && r4.packs_updated.is_empty() && r4.taxonomy_changed);
    assert_eq!(meta(&db).taxonomy_version.as_deref(), Some("2"));
    assert_same(
        &db,
        &rebuilt_copy(&cat, dir.path(), "rb4.sqlite3"),
        "taxonomy only",
    );

    // generation strictly increased on every apply and the epoch never changed incrementally
    assert_eq!(meta(&db).epoch, m0.epoch);
}

#[test]
fn rebuild_takes_a_new_epoch_and_continues_the_generation() {
    let dir = tempfile::tempdir().unwrap();
    let (cat, ..) = two_pack_catalog(dir.path());
    let db = dir.path().join("index.sqlite3");
    sync(&cat, &db).unwrap();
    let m0 = meta(&db);
    let r = build::rebuild(&cat, &db).unwrap();
    let m1 = meta(&db);
    assert_ne!(m1.epoch, m0.epoch);
    assert_eq!(m1.generation, m0.generation + 1);
    assert_eq!(
        (r.epoch.as_str(), r.generation),
        (m1.epoch.as_str(), m1.generation)
    );
    // no temp files are left behind
    let left: Vec<_> = fs::read_dir(dir.path())
        .unwrap()
        .filter_map(Result::ok)
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".tmp"))
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

#[test]
fn corrupt_or_empty_index_is_rebuilt() {
    let dir = tempfile::tempdir().unwrap();
    let (cat, ..) = two_pack_catalog(dir.path());
    let db = dir.path().join("index.sqlite3");
    fs::write(
        &db,
        b"this is not a database at all, but it is longer than a header",
    )
    .unwrap();
    let r = sync(&cat, &db).unwrap();
    assert!(r.rebuilt && r.applied);
    assert_eq!(dump(&db)["count_assets"], vec!["9"]);
    // an empty (version 0) database file too
    let db2 = dir.path().join("two.sqlite3");
    Connection::open(&db2)
        .unwrap()
        .execute_batch("CREATE TABLE junk (x)")
        .unwrap();
    assert!(sync(&cat, &db2).unwrap().rebuilt);
}

// ------------------------------------------------------------------ concurrency

#[test]
fn two_concurrent_syncs_apply_once_and_lose_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let (cat, _a, b) = two_pack_catalog(dir.path());
    let db = dir.path().join("index.sqlite3");
    sync(&cat, &db).unwrap();
    let g0 = meta(&db).generation;

    for round in 0..4u32 {
        tick();
        let mut b2 = b.clone();
        b2.version = format!("1.{}.0", round + 1);
        b2.seq = round + 2;
        b2.rev = round + 10;
        b2 = b2.group(Group::image(
            "Tilemap",
            "Tiles",
            &format!("tile_extra_{round}"),
        ));
        write_pack(&cat, &b2);
        let before = meta(&db).generation;

        // both threads read the same stale state, compute their rows, and only then race for the write lock
        let gate = Arc::new(Barrier::new(2));
        let handles: Vec<_> = (0..2)
            .map(|_| {
                let (cat, db, gate) = (cat.clone(), db.clone(), gate.clone());
                std::thread::spawn(move || {
                    let opts = SyncOptions {
                        before_apply: Some(Box::new(move |attempt| {
                            if attempt == 0 {
                                gate.wait();
                            }
                        })),
                        ..SyncOptions::default()
                    };
                    sync_with(&cat, &db, &opts).unwrap()
                })
            })
            .collect();
        let reports: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
        let applied: Vec<_> = reports.iter().filter(|r| r.applied).collect();
        let dropped: Vec<_> = reports.iter().filter(|r| !r.applied).collect();
        assert_eq!(applied.len(), 1, "round {round}: {reports:?}");
        assert_eq!(dropped.len(), 1, "round {round}: {reports:?}");
        assert!(
            dropped[0].retried,
            "the loser drops its work and retries: {:?}",
            dropped[0]
        );
        assert_eq!(applied[0].generation, before + 1);
        assert_eq!(meta(&db).generation, before + 1, "exactly one bump");
        // no lost update: the final index equals a rebuild of the catalog
        assert_same(
            &db,
            &rebuilt_copy(&cat, dir.path(), &format!("rb-{round}.sqlite3")),
            "concurrent",
        );
    }
    assert_eq!(
        meta(&db).generation,
        g0 + 4,
        "generation strictly increased once per change"
    );
}

#[test]
fn many_unsynchronised_syncs_converge() {
    let dir = tempfile::tempdir().unwrap();
    let (cat, a, b) = two_pack_catalog(dir.path());
    let db = dir.path().join("index.sqlite3");
    sync(&cat, &db).unwrap();
    tick();
    let mut a2 = a.clone();
    a2.rev = 3;
    let mut b2 = b.clone();
    b2.rev = 4;
    write_pack(&cat, &a2);
    write_pack(&cat, &b2);
    let g0 = meta(&db).generation;
    let hs: Vec<_> = (0..4)
        .map(|_| {
            let (cat, db) = (cat.clone(), db.clone());
            std::thread::spawn(move || sync(&cat, &db))
        })
        .collect();
    let mut gens = Vec::new();
    for h in hs {
        // a sync that loses twice reports an error; none may corrupt the index
        if let Ok(r) = h.join().unwrap() {
            gens.push(r.generation);
        }
    }
    assert!(!gens.is_empty());
    assert!(gens.iter().all(|g| *g > g0 - 1));
    assert_same(
        &db,
        &rebuilt_copy(&cat, dir.path(), "rb.sqlite3"),
        "unsynchronised",
    );
    let r = sync(&cat, &db).unwrap();
    assert!(!r.applied, "converged: {r:?}");
    assert!(meta(&db).generation > g0);
}
