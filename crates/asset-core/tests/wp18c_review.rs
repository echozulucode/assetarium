//! WP-18c: regression tests for the Phase 1 review fixes in asset-core (FE-1 findings).
//!
//! Each test names the finding it covers. Windows-only behaviour (M6 reparse points) cannot be
//! exercised on this machine and has no test here.
#[path = "fixtures/wp17/common.rs"]
mod common;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

use asset_core::clock::FixedClock;
use asset_core::error::CoreError;
use asset_core::group::{
    group_release, group_with_refs, GroupFile, GroupResult, MAX_SIBLING_FBX_PER_FOLDER,
};
use asset_core::id::IdMinter;
use asset_core::index::build;
use asset_core::index::schema;
use asset_core::index::sync::{sync, sync_with, SyncOptions};
use asset_core::ledger::guard;
use asset_core::ledger::write::{commit_release, first_mint, FirstMintInput};
use asset_core::ledger::Ledger;
use asset_core::lock::CatalogLock;
use asset_core::manifest::Manifest;
use asset_core::pack::PackYaml;
use asset_core::paths::Roots;
use asset_core::refs::{self, RefsError, RefsResult};
use asset_core::relpath::RelPath;
use asset_core::rules::RulePack;
use asset_core::scan::{scan, ScanOptions};
use asset_core::search::catalog::{Catalog, CatalogCell};
use asset_core::types::{PackId, ReleaseVersion, SubpackId};
use common::*;

fn rp(s: &str) -> RelPath {
    RelPath::parse(s).unwrap()
}

fn clock() -> FixedClock {
    FixedClock("2026-11-20T10:00:00Z".into())
}

// ------------------------------------------------------------------------------------------
// A real pack on disk, committed into a catalog folder (scan, group, first mint, commit).
// ------------------------------------------------------------------------------------------

struct RealPack {
    _dir: tempfile::TempDir,
    cat: PathBuf,
    root: PathBuf,
    pack: PackId,
}

const ANIM_GLTF: &str = r#"{"animations":[{}],"skins":[],"buffers":[{"uri":"hero.bin"}]}"#;

fn real_pack(slug: &str, files: &[(&str, &[u8])]) -> RealPack {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let root = base.join("root");
    let cat = base.join("catalog");
    for (p, b) in files {
        let f = root.join(p);
        fs::create_dir_all(f.parent().unwrap()).unwrap();
        fs::write(f, b).unwrap();
    }
    fs::create_dir_all(&cat).unwrap();
    let pack: PackId = slug.parse().unwrap();
    let opts = ScanOptions::default();
    let s = scan(&root, &opts, &clock()).unwrap();
    let manifest = Manifest::from_scan(pack.clone(), "1.0.0".parse().unwrap(), 1, &s, &opts, None);
    let gfiles = asset_core::group::group_files_from_manifest(&manifest);
    let subs = asset_core::group::subpack_lookup(&manifest);
    let groups = group_release(&gfiles, &subs, &RulePack::default_pack(), &mut |p| {
        fs::read(root.join(p.as_str()))
    });
    let mut minter = IdMinter::seeded(3);
    let ledger = first_mint(FirstMintInput {
        groups: &groups,
        manifest: &manifest,
        pack_yaml: &PackYaml::new(pack.clone()),
        clock: &clock(),
        minter: &mut minter,
        id_taken: &|_| false,
        handle_issued: &|_| false,
    })
    .unwrap();
    let lock = CatalogLock::acquire_default(&cat).unwrap();
    let pack_dir = cat.join("packs").join(slug);
    let bytes = manifest.to_bytes(&clock()).unwrap();
    commit_release(&pack_dir, &bytes, None, &ledger, &lock).unwrap();
    drop(lock);
    RealPack {
        _dir: dir,
        cat,
        root,
        pack,
    }
}

fn anim_pack() -> RealPack {
    real_pack(
        "hero-pack",
        &[
            ("Hero/gltf/hero.gltf", ANIM_GLTF.as_bytes()),
            ("Hero/gltf/hero.bin", b"bin"),
            ("Hero/fbx/hero.fbx", b"fbx"),
        ],
    )
}

fn q1(db: &Path, sql: &str) -> String {
    let c = schema::open_reader(db).unwrap();
    c.query_row(sql, [], |r| r.get::<_, rusqlite::types::Value>(0))
        .map(|v| match v {
            rusqlite::types::Value::Text(t) => t,
            rusqlite::types::Value::Integer(i) => i.to_string(),
            other => format!("{other:?}"),
        })
        .unwrap()
}

fn kind_of_hero(db: &Path) -> String {
    q1(db, "SELECT kind FROM assets WHERE name = 'hero'")
}

fn ref_rows(db: &Path) -> String {
    q1(db, "SELECT count(*) FROM file_refs")
}

fn roots_of(p: &RealPack) -> Roots {
    Roots::from_map([(p.pack.clone(), p.root.clone())])
}

// ------------------------------------------------------------------------------------------
// M2 (core part): a read error is counted apart from a deterministic rejection.
// ------------------------------------------------------------------------------------------

fn gf(p: &str) -> GroupFile {
    GroupFile {
        path: rp(p),
        size: 10,
        hash: None,
    }
}

fn sp(_: &RelPath) -> SubpackId {
    "p".parse().unwrap()
}

#[test]
fn m2_read_error_is_counted_apart_from_rejections() {
    let files = [
        gf("P/gltf/a.gltf"),
        gf("P/gltf/b.gltf"),
        gf("P/gltf/c.gltf"),
    ];
    let mut refs_of = |f: &GroupFile| -> io::Result<RefsResult> {
        match f.path.as_str() {
            "P/gltf/a.gltf" => Err(io::Error::other("transient")),
            "P/gltf/b.gltf" => Ok(RefsResult::failed(RefsError::Malformed)),
            _ => Ok(refs::extract(&f.path, br#"{"buffers":[{"uri":"c.bin"}]}"#)),
        }
    };
    let r = group_with_refs(&files, &sp, &RulePack::default_pack(), &mut refs_of);
    assert_eq!(r.report.read_errors, 1);
    assert_eq!(r.report.read_error_paths, ["P/gltf/a.gltf"]);
    // the deterministic rejection is a different counter and names no path
    assert_eq!(r.report.refs_rejected["malformed"], 1);
    assert!(!r.report.refs_rejected.contains_key("read_error"));
    // the other file's references are still used
    assert_eq!(r.report.refs_total, 1);
}

// ------------------------------------------------------------------------------------------
// M3: references and `animation` come back from the files when the cache misses.
// ------------------------------------------------------------------------------------------

#[test]
fn m3_empty_cache_with_roots_refills_refs_and_animation() {
    let p = anim_pack();
    let db = p.cat.join("index.sqlite3");
    // Without roots nothing can be refilled: model kind, no refs, one warning.
    let r = sync(&p.cat, &db).unwrap();
    assert!(r.rebuilt);
    assert_eq!(kind_of_hero(&db), "model");
    assert_eq!(ref_rows(&db), "0");
    assert!(
        r.warnings
            .iter()
            .any(|w| w.contains("no cached references")),
        "{:?}",
        r.warnings
    );
    // A rebuild with roots re-reads the gltf, verifies its hash and refills the cache.
    let roots = roots_of(&p);
    let rb = build::rebuild_with(&p.cat, &db, Some(&roots)).unwrap();
    assert!(rb.warnings.is_empty(), "{:?}", rb.warnings);
    assert_eq!(kind_of_hero(&db), "animation");
    assert_eq!(ref_rows(&db), "1");
}

#[test]
fn m3_refilled_cache_changes_the_signature_so_sync_picks_it_up() {
    let p = anim_pack();
    let db = p.cat.join("index.sqlite3");
    sync(&p.cat, &db).unwrap();
    assert_eq!(kind_of_hero(&db), "model");
    let cache = schema::cache_path_for(&db);
    // Someone fills the cache (a `pack add` on another run, a re-scan): the next plain sync
    // must reload the pack although no catalog file changed.
    let gltf = p.root.join("Hero/gltf/hero.gltf");
    let h = asset_core::types::BlobHash::of(&fs::read(&gltf).unwrap());
    {
        let c = schema::open_cache(&cache).unwrap();
        schema::put_refs(
            &c,
            &h,
            &refs::extract(&rp("Hero/gltf/hero.gltf"), ANIM_GLTF.as_bytes()),
        )
        .unwrap();
    }
    let r = sync(&p.cat, &db).unwrap();
    assert!(r.applied, "a refilled cache must trigger a resync");
    assert_eq!(r.packs_updated, ["hero-pack"]);
    assert_eq!(kind_of_hero(&db), "animation");
    // and it settles
    assert!(!sync(&p.cat, &db).unwrap().applied);
    // The cache is emptied again: the index follows (honestly) instead of keeping stale refs.
    fs::remove_file(&cache).unwrap();
    for s in ["-wal", "-shm"] {
        let _ = fs::remove_file(format!("{}{s}", cache.display()));
    }
    let r = sync(&p.cat, &db).unwrap();
    assert!(r.applied);
    assert_eq!(kind_of_hero(&db), "model");
    assert!(!sync(&p.cat, &db).unwrap().applied);
}

#[test]
fn m3_sync_with_roots_heals_a_deleted_cache_and_rejects_a_changed_file() {
    let p = anim_pack();
    let db = p.cat.join("index.sqlite3");
    let opts = || SyncOptions {
        roots: Some(roots_of(&p)),
        ..SyncOptions::default()
    };
    // First sync with roots: the cache does not exist yet and is created and filled.
    sync_with(&p.cat, &db, &opts()).unwrap();
    assert_eq!(kind_of_hero(&db), "animation");
    assert_eq!(ref_rows(&db), "1");
    assert!(!sync_with(&p.cat, &db, &opts()).unwrap().applied);

    // The file changes on disk after the pack was added: its hash no longer matches the manifest,
    // so it is not trusted. (Cache deleted to force the refill attempt.)
    let cache = schema::cache_path_for(&db);
    fs::remove_file(&cache).unwrap();
    for s in ["-wal", "-shm"] {
        let _ = fs::remove_file(format!("{}{s}", cache.display()));
    }
    fs::write(
        p.root.join("Hero/gltf/hero.gltf"),
        br#"{"animations":[{},{}],"buffers":[{"uri":"elsewhere.bin"}]}"#,
    )
    .unwrap();
    let r = sync_with(&p.cat, &db, &opts()).unwrap();
    assert!(r.applied);
    assert_eq!(kind_of_hero(&db), "model");
    assert_eq!(ref_rows(&db), "0");
    assert!(
        r.warnings
            .iter()
            .any(|w| w.contains("no cached references")),
        "{:?}",
        r.warnings
    );
}

// ------------------------------------------------------------------------------------------
// M4: one bad pack does not fail the whole sync or rebuild.
// ------------------------------------------------------------------------------------------

/// Two packs from the synthetic fixture; the second pack's ledger is then damaged by `edit`.
fn two_packs_with_damage(edit: impl Fn(&str) -> String) -> (tempfile::TempDir, PathBuf, PathBuf) {
    let d = tempfile::tempdir().unwrap();
    let (cat, ..) = two_pack_catalog(d.path());
    let ledger = cat.join("packs/tiny-town/assets.ndjson");
    let text = fs::read_to_string(&ledger).unwrap();
    fs::write(&ledger, edit(&text)).unwrap();
    let db = d.path().join("index.sqlite3");
    (d, cat, db)
}

fn count_packs(db: &Path) -> String {
    q1(db, "SELECT group_concat(slug) FROM packs ORDER BY slug")
}

#[test]
fn m4_handle_of_another_pack_is_that_packs_error_on_sync_and_rebuild() {
    let (_d, cat, db) = two_packs_with_damage(|t| t.replace("\"tiny-town/", "\"dungeon-kit/"));
    let r = sync(&cat, &db).unwrap();
    assert_eq!(r.errors.len(), 1, "{:?}", r.errors);
    assert_eq!(r.errors[0].0, "tiny-town");
    assert!(r.errors[0].1.contains("does not belong"), "{:?}", r.errors);
    assert_eq!(count_packs(&db), "dungeon-kit");
    let rb = build::rebuild(&cat, &db).unwrap();
    assert_eq!(rb.errors.len(), 1);
    assert_eq!(count_packs(&db), "dungeon-kit");
}

#[test]
fn m4_insert_failure_rolls_back_that_pack_only_and_keeps_old_rows() {
    // Start from a good two-pack index, then give pack tiny-town an asset ID that dungeon-kit
    // owns: loading succeeds, the INSERT violates the primary key.
    let d = tempfile::tempdir().unwrap();
    let (cat, a, _b) = two_pack_catalog(d.path());
    let db = d.path().join("index.sqlite3");
    sync(&cat, &db).unwrap();
    let before = q1(&db, "SELECT count(*) FROM assets");
    let gen_before = schema::read_meta(&schema::open_reader(&db).unwrap())
        .unwrap()
        .unwrap()
        .generation;

    let stolen = asset_id(&a.slug, "Dungeon Pack 1.1", "banner_blue");
    let mine = asset_id("tiny-town", "Tilemap", "tile_grass");
    let ledger = cat.join("packs/tiny-town/assets.ndjson");
    let text = fs::read_to_string(&ledger).unwrap();
    assert!(text.contains(&mine));
    tick();
    fs::write(&ledger, text.replace(&mine, &stolen)).unwrap();

    let r = sync(&cat, &db).unwrap();
    assert_eq!(r.errors.len(), 1, "{:?}", r.errors);
    assert_eq!(r.errors[0].0, "tiny-town");
    assert!(r.packs_updated.is_empty());
    assert!(!r.applied, "nothing applied: no generation bump");
    // old rows kept, both packs still there
    assert_eq!(q1(&db, "SELECT count(*) FROM assets"), before);
    assert_eq!(count_packs(&db), "dungeon-kit,tiny-town");
    let gen_after = schema::read_meta(&schema::open_reader(&db).unwrap())
        .unwrap()
        .unwrap()
        .generation;
    assert_eq!(gen_after, gen_before);

    // The same damage in a rebuild: the good pack is built, the bad one is an error.
    let rb = build::rebuild(&cat, &db).unwrap();
    assert_eq!(rb.errors.len(), 1);
    assert_eq!(rb.errors[0].0, "tiny-town");
    assert_eq!(count_packs(&db), "dungeon-kit");
}

#[test]
fn m4_good_pack_still_applies_next_to_a_bad_one() {
    let d = tempfile::tempdir().unwrap();
    let (cat, a, _b) = two_pack_catalog(d.path());
    let db = d.path().join("index.sqlite3");
    sync(&cat, &db).unwrap();
    // damage tiny-town (insert failure) and change dungeon-kit in the same sync
    let stolen = asset_id(&a.slug, "Dungeon Pack 1.1", "banner_blue");
    let mine = asset_id("tiny-town", "Tilemap", "tile_grass");
    let ledger = cat.join("packs/tiny-town/assets.ndjson");
    let text = fs::read_to_string(&ledger).unwrap();
    tick();
    fs::write(&ledger, text.replace(&mine, &stolen)).unwrap();
    let mut a2 = a.clone();
    a2.rev = 2;
    a2.seq = 1;
    write_pack(&cat, &a2);
    let r = sync(&cat, &db).unwrap();
    assert_eq!(r.errors.len(), 1);
    assert_eq!(r.packs_updated, ["dungeon-kit"]);
    assert!(r.applied);
    assert_eq!(count_packs(&db), "dungeon-kit,tiny-town");
}

// ------------------------------------------------------------------------------------------
// M5: a reader waits for a rebuild's exclusive lock.
// ------------------------------------------------------------------------------------------

#[test]
fn m5_reader_open_takes_the_shared_lock() {
    let d = tempfile::tempdir().unwrap();
    let (cat, ..) = two_pack_catalog(d.path());
    let db = d.path().join("index.sqlite3");
    sync(&cat, &db).unwrap();
    let x = build::lock_exclusive(&db).unwrap();

    let (tx, rx) = mpsc::channel();
    let db2 = db.clone();
    let t = std::thread::spawn(move || {
        let r = Catalog::open(&db2).map(|c| c.generation());
        tx.send(r.is_ok()).unwrap();
        let cell = CatalogCell::open(&db2).unwrap();
        tx.send(cell.refresh(&db2).is_ok()).unwrap();
    });
    assert!(
        rx.recv_timeout(Duration::from_millis(400)).is_err(),
        "the open must wait while a rebuild holds the exclusive lock"
    );
    drop(x);
    assert!(rx.recv_timeout(Duration::from_secs(20)).unwrap());
    assert!(rx.recv_timeout(Duration::from_secs(20)).unwrap());
    t.join().unwrap();
    // an absent index does not create a lock file
    let none = d.path().join("none.sqlite3");
    assert!(Catalog::open(&none).is_err());
    assert!(!build::lock_path(&none).exists());
    assert!(build::lock_for_read(&none).unwrap().is_none());
}

// ------------------------------------------------------------------------------------------
// L1: a large GLB is read by its JSON chunk only.
// ------------------------------------------------------------------------------------------

fn glb_header_and_json(json: &str) -> Vec<u8> {
    let mut b = b"glTF".to_vec();
    b.extend(2u32.to_le_bytes());
    b.extend(0u32.to_le_bytes());
    b.extend((json.len() as u32).to_le_bytes());
    b.extend(b"JSON");
    b.extend(json.as_bytes());
    b
}

#[test]
fn l1_large_glb_is_read_by_prefix_not_rejected() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("big.glb");
    let head = glb_header_and_json(r#"{"animations":[{}],"images":[{"uri":"t.png"}]}"#);
    fs::write(&path, &head).unwrap();
    // sparse tail: 70 MiB file, over the old whole-file cap
    let f = fs::OpenOptions::new().write(true).open(&path).unwrap();
    f.set_len(70 * 1024 * 1024).unwrap();
    drop(f);

    let prefix = refs::read_glb_json_prefix(&path).unwrap();
    assert_eq!(prefix, head);
    assert_eq!(
        refs::read_for_extract(&path, &rp("P/big.glb")).unwrap(),
        head
    );

    let files = [GroupFile {
        path: rp("P/big.glb"),
        size: 70 * 1024 * 1024,
        hash: None,
    }];
    let r = group_with_refs(&files, &sp, &RulePack::default_pack(), &mut |f| {
        refs::extract(&f.path, &refs::read_for_extract(&path, &f.path)?).pipe_ok()
    });
    assert!(
        r.report.refs_rejected.is_empty(),
        "{:?}",
        r.report.refs_rejected
    );
    assert_eq!(r.report.refs_total, 1);
    assert_eq!(r.gltf_facts[0].animations, 1);
    assert_eq!(r.assets[0].kind.as_str(), "animation");

    // A .gltf over the cap is still rejected (it is read whole), and a JSON chunk over the cap too.
    let g = [GroupFile {
        path: rp("P/big.gltf"),
        size: 70 * 1024 * 1024,
        hash: None,
    }];
    let r = group_with_refs(&g, &sp, &RulePack::default_pack(), &mut |_| unreachable!());
    assert_eq!(r.report.refs_rejected["too_large"], 1);
    // short / non-GLB files come back as what they are
    fs::write(&path, b"nope").unwrap();
    assert_eq!(refs::read_glb_json_prefix(&path).unwrap(), b"nope");
    assert_eq!(
        refs::extract(&rp("P/x.glb"), b"nope").error,
        Some(RefsError::Malformed)
    );
}

trait PipeOk: Sized {
    fn pipe_ok(self) -> io::Result<Self> {
        Ok(self)
    }
}
impl PipeOk for RefsResult {}

// ------------------------------------------------------------------------------------------
// L3: sub-pack slugs are validated when a manifest header is parsed.
// ------------------------------------------------------------------------------------------

#[test]
fn l3_bad_subpack_slug_in_a_manifest_header_fails_at_parse() {
    let d = tempfile::tempdir().unwrap();
    fs::write(d.path().join("a.txt"), b"x").unwrap();
    let opts = ScanOptions::default();
    let s = scan(d.path(), &opts, &clock()).unwrap();
    let m = Manifest::from_scan(
        "pk".parse().unwrap(),
        "1".parse().unwrap(),
        1,
        &s,
        &opts,
        None,
    );
    let text = String::from_utf8(m.to_bytes(&clock()).unwrap()).unwrap();
    assert!(Manifest::parse(&text, "ok").is_ok());
    let bad = text.replace("\"_root\"", "\"Not A Slug\"");
    assert_ne!(bad, text);
    assert!(Manifest::parse(&bad, "bad").is_err());
    // and `load_pack` therefore reports it as that pack's error
}

// ------------------------------------------------------------------------------------------
// L5: roots.toml
// ------------------------------------------------------------------------------------------

#[test]
fn l5_relative_root_is_refused_and_missing_root_is_rechecked() {
    let d = tempfile::tempdir().unwrap();
    let base = d.path().canonicalize().unwrap();
    let toml = base.join("roots.toml");
    fs::write(&toml, "assetarium = 1\n[packs.pk]\npath = 'relative/dir'\n").unwrap();
    assert!(matches!(Roots::load(&toml), Err(CoreError::Invalid(_))));

    // a root that is missing at load comes back without roots.toml changing
    let later = base.join("later");
    fs::write(
        &toml,
        format!("assetarium = 1\n[packs.pk]\npath = '{}'\n", later.display()),
    )
    .unwrap();
    let mut roots = Roots::load(&toml).unwrap();
    let pk: PackId = "pk".parse().unwrap();
    assert!(roots.root(&pk).is_err());
    assert!(!roots.is_stale());
    fs::create_dir_all(&later).unwrap();
    assert!(roots.is_stale(), "a missing root that exists now is stale");
    assert!(roots.reload_if_changed().unwrap());
    assert!(roots.root(&pk).is_ok());
    assert!(!roots.is_stale());

    // in-memory roots re-check their missing roots on refresh too
    let gone = base.join("gone-then-back");
    let mut mem = Roots::from_map([(pk.clone(), gone.clone())]);
    assert!(mem.root(&pk).is_err());
    assert!(!mem.reload_if_changed().unwrap());
    fs::create_dir_all(&gone).unwrap();
    assert!(mem.reload_if_changed().unwrap());
    assert!(mem.root(&pk).is_ok());
}

// ------------------------------------------------------------------------------------------
// L6: the cell never swaps to a lower generation, whatever its epoch.
// ------------------------------------------------------------------------------------------

#[test]
fn l6_swap_forward_refuses_a_lower_generation_of_another_epoch() {
    let d1 = tempfile::tempdir().unwrap();
    let (cat1, ..) = two_pack_catalog(d1.path());
    let db1 = d1.path().join("index.sqlite3");
    build::rebuild(&cat1, &db1).unwrap();
    build::rebuild(&cat1, &db1).unwrap(); // generation 2, epoch 2
    let cell = CatalogCell::open(&db1).unwrap();
    assert_eq!(cell.current().generation(), 2);

    let d2 = tempfile::tempdir().unwrap();
    let (cat2, ..) = two_pack_catalog(d2.path());
    let db2 = d2.path().join("index.sqlite3");
    build::rebuild(&cat2, &db2).unwrap(); // generation 1, another epoch
    let other = Catalog::open(&db2).unwrap();
    assert_ne!(other.epoch(), cell.current().epoch());
    assert!(!cell.swap_forward(other));
    assert_eq!(cell.current().generation(), 2);

    // a rebuild continues the generation, so it is a forward move
    build::rebuild(&cat1, &db1).unwrap();
    assert!(cell.refresh(&db1).unwrap());
    assert_eq!(cell.current().generation(), 3);
}

// ------------------------------------------------------------------------------------------
// L7: keys are unique per result and per ledger.
// ------------------------------------------------------------------------------------------

fn group_names(paths: &[&str]) -> GroupResult {
    let files: Vec<GroupFile> = paths.iter().map(|p| gf(p)).collect();
    group_with_refs(&files, &sp, &RulePack::default_pack(), &mut |f| {
        Ok(refs::extract(&f.path, b"{}"))
    })
}

fn assert_unique_keys(r: &GroupResult) {
    let mut keys: Vec<&str> = r.assets.iter().map(|a| a.key.as_str()).collect();
    let n = keys.len();
    keys.sort_unstable();
    keys.dedup();
    assert_eq!(
        keys.len(),
        n,
        "duplicate keys: {:?}",
        r.assets.iter().map(|a| &a.key).collect::<Vec<_>>()
    );
}

#[test]
fn l7_standalone_keys_keep_their_extension_and_never_collide() {
    let r = group_names(&["P/art/foo.png", "P/art/foo.wav"]);
    let keys: Vec<&str> = r.assets.iter().map(|a| a.key.as_str()).collect();
    assert_eq!(keys, ["p/art/foo.png", "p/art/foo.wav"]);

    // an extension-less file next to a model of the same stem
    let r = group_names(&["P/foo.fbx", "P/foo"]);
    assert_unique_keys(&r);
    assert_eq!(r.assets.len(), 2);
    assert!(r.assets.iter().any(|a| a.key == "p/foo"));
    assert!(
        r.assets.iter().any(|a| a.key == "p/foo#2"),
        "{:?}",
        r.assets.iter().map(|a| &a.key).collect::<Vec<_>>()
    );

    // two spellings of one key (case): the first in path order keeps the plain key
    let r = group_names(&["P/Art/Foo.png", "P/art/foo.png"]);
    assert_unique_keys(&r);
    assert_eq!(r.assets.len(), 2);
}

#[test]
fn l7_guard_refuses_two_active_assets_with_one_key() {
    let p = real_pack("keys", &[("Top/a.png", b"1"), ("Top/b.png", b"2")]);
    let mut l = Ledger::read(&p.cat.join("packs/keys/assets.ndjson")).unwrap();
    guard::check_ledger(&l).unwrap();
    let k = l.entries[0].key.clone();
    l.entries[1].key = k;
    let e = guard::check_ledger(&l).unwrap_err();
    assert!(matches!(e, CoreError::Invalid(_)), "{e:?}");
    assert!(e.to_string().contains("two active assets"));
    // a tombstoned entry may reuse a key
    l.entries[1].status = asset_core::ledger::LedgerStatus::Tombstoned;
    l.recount();
    guard::check_ledger(&l).unwrap();
}

// ------------------------------------------------------------------------------------------
// L8: Windows device names
// ------------------------------------------------------------------------------------------

#[test]
fn l8_device_names_are_refused_in_pack_ids_and_release_versions() {
    for bad in ["con", "prn", "aux", "nul", "com1", "com9", "lpt1", "lpt9"] {
        assert!(bad.parse::<PackId>().is_err(), "{bad}");
        assert!(bad.parse::<ReleaseVersion>().is_err(), "{bad}");
    }
    for bad in [
        "CON", "Nul", "COM3", "LPT2", "con.1", "aux.txt", "com1.2", "NUL.v",
    ] {
        assert!(bad.parse::<ReleaseVersion>().is_err(), "{bad}");
    }
    for ok in [
        "com",
        "com0",
        "com10",
        "console",
        "lpt",
        "auxiliary",
        "kaykit",
        "1.0.0",
        "v2",
        "x.con",
    ] {
        assert!(ok.parse::<ReleaseVersion>().is_ok(), "{ok}");
    }
    for ok in ["kaykit", "com10", "console", "con-1"] {
        assert!(ok.parse::<PackId>().is_ok(), "{ok}");
    }
}

// ------------------------------------------------------------------------------------------
// L9 (core): `via: sibling` is capped per folder.
// ------------------------------------------------------------------------------------------

fn fbx_folder(n: usize) -> GroupResult {
    let mut paths: Vec<String> = (0..n).map(|i| format!("P/fbx/m{i:03}.fbx")).collect();
    paths.push("P/fbx/atlas.png".to_owned());
    let refs: Vec<&str> = paths.iter().map(String::as_str).collect();
    group_names(&refs)
}

#[test]
fn l9_sibling_companions_are_capped_per_folder() {
    let at = fbx_folder(MAX_SIBLING_FBX_PER_FOLDER);
    assert_eq!(at.report.sibling_capped_folders, 0);
    assert_eq!(at.report.sibling_companions, MAX_SIBLING_FBX_PER_FOLDER);
    assert_eq!(at.report.sibling_files, 1);

    let over = fbx_folder(MAX_SIBLING_FBX_PER_FOLDER + 1);
    assert_eq!(over.report.sibling_capped_folders, 1);
    assert_eq!(over.report.sibling_companions, 0);
    assert_eq!(over.report.sibling_files, 0);
    // the image is then an asset of its own, not silently dropped
    assert!(over.assets.iter().any(|a| a.key == "p/fbx/atlas.png"));
    assert_unique_keys(&over);
}
