//! WP-33: regression tests for the FE-3 review findings of Phase 3 (H1, M1, M2, M3, L1, L3, L4,
//! L5). Fixtures come from WP-32's synthetic folder; nothing is read from a real asset folder.

#[path = "fixtures/wp32/common.rs"]
mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use asset_catalog::update::apply::{self, ApplyRequest};
use asset_catalog::update::report::{ReportKind, UpdateReport};
use asset_catalog::update::stage::{
    self, FileStat, HashCache, HashCacheEntry, HashOutcome, HashRequest, ListedFile, StageEnv,
    StageRequest, STAGED_MANIFEST, STAGED_REPORT,
};
use asset_catalog::CatalogError;
use asset_core::clock::FixedClock;
use asset_core::id::IdMinter;
use asset_core::index::schema;
use asset_core::refs;
use asset_core::scan::{self, ScanOptions};
use asset_core::types::{BlobHash, PackId};
use asset_core::RelPath;
use common::{Env, CLOCK, PACK};

// ---------------------------------------------------------------------------------- helpers

fn set_mtime(p: &Path, t: SystemTime) {
    let f = fs::OpenOptions::new().write(true).open(p).unwrap();
    f.set_modified(t).unwrap();
}

fn mtime(p: &Path) -> SystemTime {
    fs::metadata(p).unwrap().modified().unwrap()
}

/// Every file of `dir` gets an mtime two hours ago (so no hash of it is racily clean).
fn age_tree(dir: &Path) {
    let t = SystemTime::now() - Duration::from_secs(7200);
    for f in common::walkdir_files(dir) {
        set_mtime(&f, t);
    }
}

fn req<'a>(
    dir: &'a Path,
    opts: &'a ScanOptions,
    max: Option<usize>,
    scope: &'a str,
) -> HashRequest<'a> {
    HashRequest {
        dir,
        opts,
        sha256: opts.sha256,
        only: None,
        deadline: None,
        max_files: max,
        rescan: false,
        scope,
    }
}

fn walk_file(env: &Env, dir: &Path) -> PathBuf {
    let id = stage::hashcache_id(&dir.canonicalize().unwrap());
    stage::hashcache_dir(&env.cfg).join(format!("{id}.walk.ndjson"))
}

fn complete(o: HashOutcome) -> asset_core::scan::ScanResult {
    match o {
        HashOutcome::Complete(s) => s,
        HashOutcome::Incomplete(p) => panic!("incomplete: {p:?}"),
    }
}

fn hash_of(s: &asset_core::scan::ScanResult, rel: &str) -> Option<BlobHash> {
    s.files
        .iter()
        .find(|f| f.path.as_str() == rel)
        .map(|f| f.blake3)
}

fn apply_req(dir: &Path) -> ApplyRequest {
    ApplyRequest {
        pack: PACK.parse().unwrap(),
        report: dir.join(STAGED_REPORT),
        accept_tombstones: vec![],
        relink: false,
        kind: ReportKind::Update,
    }
}

fn v2_of(env: &Env, v1: &Path) -> PathBuf {
    let v2 = env.dir("src/v2");
    common::copy_tree(v1, &v2);
    fs::write(v2.join("License.txt"), "Changed license text.\n").unwrap();
    v2
}

// ------------------------------------------------------------------------------------- H1

#[test]
fn h1_resume_rehashes_a_file_changed_with_size_and_mtime_restored() {
    // Fresh files: their mtime is within the racily-clean window of the recording, so a restored
    // size and mtime cannot make a stale hash look current.
    let env = Env::new();
    let dir = env.dir("src/h1a");
    common::write_fixture(&dir);
    let opts = ScanOptions::default();
    let clock = FixedClock(CLOCK.into());
    let n = scan::scan(&dir, &opts, &clock).unwrap().files.len();
    let HashOutcome::Incomplete(_) =
        stage::hash_folder(&env.cfg, &req(&dir, &opts, Some(n - 2), "s"), &clock).unwrap()
    else {
        panic!("a partial run")
    };
    let target = dir.join("License.txt");
    let before = mtime(&target);
    let old = fs::read(&target).unwrap();
    let mut new = old.clone();
    new[0] ^= 1; // same length
    fs::write(&target, &new).unwrap();
    set_mtime(&target, before);
    let done =
        complete(stage::hash_folder(&env.cfg, &req(&dir, &opts, None, "s"), &clock).unwrap());
    assert_eq!(
        hash_of(&done, "License.txt"),
        Some(BlobHash::of(&new)),
        "the hash is of the bytes now on disk"
    );
}

#[test]
fn h1_resume_restats_the_walk_changed_removed_and_unseen_files() {
    let env = Env::new();
    let dir = env.dir("src/h1b");
    common::write_fixture(&dir);
    age_tree(&dir);
    let opts = ScanOptions::default();
    let clock = FixedClock(CLOCK.into());
    let n = scan::scan(&dir, &opts, &clock).unwrap().files.len();
    let HashOutcome::Incomplete(_) =
        stage::hash_folder(&env.cfg, &req(&dir, &opts, Some(n - 1), "s"), &clock).unwrap()
    else {
        panic!("a partial run")
    };
    // Changed (new size), removed, and added since the walk was saved.
    fs::write(dir.join("License.txt"), "a different, longer license\n").unwrap();
    fs::remove_file(dir.join("Gamma Pack 1.0/Docs/notes.txt")).unwrap();
    fs::write(dir.join("added-later.bin"), "late").unwrap();
    let done =
        complete(stage::hash_folder(&env.cfg, &req(&dir, &opts, None, "s"), &clock).unwrap());
    assert_eq!(
        hash_of(&done, "License.txt"),
        Some(BlobHash::of(b"a different, longer license\n"))
    );
    assert!(
        hash_of(&done, "Gamma Pack 1.0/Docs/notes.txt").is_none(),
        "gone from disk, gone from the scan"
    );
    assert!(
        hash_of(&done, "added-later.bin").is_none(),
        "unseen until --rescan (§18.6)"
    );
    assert_eq!(done.files.len(), n - 1);
}

#[test]
fn h1_saved_walk_is_discarded_for_another_scope_or_when_too_old() {
    let env = Env::new();
    let dir = env.dir("src/h1c");
    common::write_fixture(&dir);
    age_tree(&dir);
    let opts = ScanOptions::default();
    let clock = FixedClock(CLOCK.into());
    let n = scan::scan(&dir, &opts, &clock).unwrap().files.len();
    let partial = |scope: &str| {
        let HashOutcome::Incomplete(p) =
            stage::hash_folder(&env.cfg, &req(&dir, &opts, Some(1), scope), &clock).unwrap()
        else {
            panic!("a partial run")
        };
        p
    };
    partial("update:p:1");
    fs::write(dir.join("a-new-file.bin"), "x").unwrap();
    // Same scope: the saved walk is reused, the new file is not seen.
    assert_eq!(partial("update:p:1").total, n);
    // Another pack/version: a new walk sees it.
    assert_eq!(partial("update:p:2").total, n + 1);
    // Too old: rewrite `created` to the epoch.
    fs::remove_file(dir.join("a-new-file.bin")).unwrap();
    let wf = walk_file(&env, &dir);
    let text = fs::read_to_string(&wf).unwrap();
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    let mut header: serde_json::Value = serde_json::from_str(&lines[0]).unwrap();
    header["created"] = serde_json::json!(1);
    lines[0] = header.to_string();
    fs::write(&wf, lines.join("\n") + "\n").unwrap();
    fs::write(dir.join("a-new-file.bin"), "x").unwrap();
    assert_eq!(
        partial("update:p:2").total,
        n + 1,
        "an expired walk is walked again"
    );
}

#[test]
fn h1_saved_walk_is_deleted_on_an_error_exit() {
    let env = Env::new();
    let dir = env.dir("src/h1d");
    common::write_fixture(&dir);
    let opts = ScanOptions::default();
    let clock = FixedClock(CLOCK.into());
    let HashOutcome::Incomplete(_) =
        stage::hash_folder(&env.cfg, &req(&dir, &opts, Some(1), "s"), &clock).unwrap()
    else {
        panic!("a partial run")
    };
    assert!(
        walk_file(&env, &dir).exists(),
        "kept while incomplete (exit 6)"
    );
    // A cache written by a newer tool: the run fails; the walk must not outlive it.
    let id = stage::hashcache_id(&dir.canonicalize().unwrap());
    fs::write(
        stage::hashcache_dir(&env.cfg).join(format!("{id}.ndjson")),
        "{\"$hashcache\":99}\n",
    )
    .unwrap();
    assert!(stage::hash_folder(&env.cfg, &req(&dir, &opts, None, "s"), &clock).is_err());
    assert!(!walk_file(&env, &dir).exists());
}

#[test]
fn h1_refs_are_stored_only_under_the_hash_of_the_parsed_bytes() {
    let env = Env::new();
    let dir = env.dir("src/h1e");
    common::write_fixture(&dir);
    let opts = ScanOptions::default();
    let clock = FixedClock(CLOCK.into());
    let rel = "Gamma Pack 1.0/gltf/lamp.gltf";
    let target = dir.join(rel);
    let old_bytes = fs::read(&target).unwrap();
    let first =
        complete(stage::hash_folder(&env.cfg, &req(&dir, &opts, None, "s"), &clock).unwrap());
    let old_hash = hash_of(&first, rel).unwrap();
    // Same length, other buffer name, mtime restored: stat alone cannot tell.
    let before = mtime(&target);
    let new_bytes = String::from_utf8(old_bytes.clone())
        .unwrap()
        .replace("lamp.bin", "lamq.bin")
        .into_bytes();
    assert_eq!(new_bytes.len(), old_bytes.len());
    fs::write(&target, &new_bytes).unwrap();
    set_mtime(&target, before);
    let second =
        complete(stage::hash_folder(&env.cfg, &req(&dir, &opts, None, "s"), &clock).unwrap());
    let new_hash = hash_of(&second, rel).unwrap();
    assert_eq!(new_hash, BlobHash::of(&new_bytes));
    let conn = schema::open_cache(&env.cfg.cache).unwrap();
    let rel_path: RelPath = rel.parse().unwrap();
    let under_old = schema::get_refs(&conn, &old_hash).unwrap().unwrap();
    let under_new = schema::get_refs(&conn, &new_hash).unwrap().unwrap();
    assert_eq!(
        under_old,
        refs::extract(&rel_path, &old_bytes),
        "no poisoning of the old content"
    );
    assert_eq!(under_new, refs::extract(&rel_path, &new_bytes));
}

// ------------------------------------------------------------------------------------- M1

#[test]
fn m1_cache_entries_that_could_be_racily_clean_are_not_reused() {
    let env = Env::new();
    let dir = env.dir("src/m1");
    let mut c = HashCache::open(&env.cfg, &dir).unwrap();
    let path: RelPath = "a.bin".parse().unwrap();
    let st = |m: i64, id: Option<u64>| FileStat {
        size: 3,
        mtime_ns: m,
        file_id: id,
    };
    let rec = |m: i64, w: i64, id: Option<u64>| HashCacheEntry {
        path: path.clone(),
        size: 3,
        mtime_ns: m,
        blake3: BlobHash::of(b"abc"),
        sha256: None,
        file_id: id,
        recorded_ns: w,
    };
    let s = 1_000_000_000i64;
    c.record(rec(100 * s, 200 * s, Some(7)));
    assert!(
        c.get(&path, &st(100 * s, Some(7)), false).is_some(),
        "old enough"
    );
    assert!(
        c.get(&path, &st(100 * s, Some(8)), false).is_none(),
        "another file ID"
    );
    assert!(
        c.get(&path, &st(100 * s, None), false).is_some(),
        "no ID to compare"
    );
    c.record(rec(199 * s, 200 * s, Some(7)));
    assert!(
        c.get(&path, &st(199 * s, Some(7)), false).is_none(),
        "within 2 s of the recording"
    );
    c.record(rec(0, 200 * s, Some(7)));
    assert!(
        c.get(&path, &st(0, Some(7)), false).is_none(),
        "mtime 0 is unknown"
    );
    c.record(rec(100 * s, 0, Some(7)));
    assert!(
        c.get(&path, &st(100 * s, Some(7)), false).is_none(),
        "no recording time"
    );
}

#[cfg(unix)]
#[test]
fn m1_a_replaced_file_with_equal_stat_is_hashed_again() {
    let env = Env::new();
    let dir = env.dir("src/m1b");
    common::write_fixture(&dir);
    age_tree(&dir);
    let opts = ScanOptions::default();
    let clock = FixedClock(CLOCK.into());
    let first =
        complete(stage::hash_folder(&env.cfg, &req(&dir, &opts, None, "s"), &clock).unwrap());
    // Replace License.txt by a new file (new inode) with the same size and mtime.
    let p = dir.join("License.txt");
    let t = mtime(&p);
    let mut bytes = fs::read(&p).unwrap();
    bytes[0] ^= 1;
    // The old file stays (renamed), so the new one cannot reuse its inode number.
    fs::rename(&p, env.root().join("old-license")).unwrap();
    fs::write(&p, &bytes).unwrap();
    set_mtime(&p, t);
    let second =
        complete(stage::hash_folder(&env.cfg, &req(&dir, &opts, None, "s"), &clock).unwrap());
    assert_ne!(
        hash_of(&first, "License.txt"),
        hash_of(&second, "License.txt")
    );
    assert_eq!(hash_of(&second, "License.txt"), Some(BlobHash::of(&bytes)));
}

// ------------------------------------------------------------------------------------- M2

#[test]
fn m2_apply_refuses_a_ledger_that_does_not_describe_the_manifest() {
    for case in ["missing path", "other hash"] {
        let env = Env::new();
        let v1 = env.add_fixture(7);
        let v2 = v2_of(&env, &v1);
        let staged = env.fake_stage("2.0.0", &v2, |l| {
            let e = l
                .entries
                .iter_mut()
                .find(|e| e.status == asset_core::ledger::LedgerStatus::Active)
                .unwrap();
            let f = e.reps.values_mut().next().unwrap();
            if case == "missing path" {
                f.p = "Nowhere/not-in-the-manifest.gltf".to_owned();
            } else {
                f.h = asset_core::types::ContentHash::B3(BlobHash::of(b"not the file"));
            }
        });
        match apply::apply(&env.cfg, &apply_req(&staged.dir)) {
            Err(e) => assert!(e.to_string().contains("staged manifest"), "{case}: {e}"),
            Ok(_) => panic!("{case}: applied"),
        }
        assert_eq!(
            env.ledger(PACK).ledger.header.release.as_str(),
            "1.0.0",
            "nothing committed"
        );
    }
}

#[test]
fn m2_the_digests_are_of_the_bytes_that_apply_reads() {
    let env = Env::new();
    let v1 = env.add_fixture(7);
    let v2 = v2_of(&env, &v1);
    let staged = env.fake_stage("2.0.0", &v2, |_| {});
    let m = fs::read(staged.dir.join(STAGED_MANIFEST)).unwrap();
    let l = fs::read(staged.dir.join(asset_catalog::update::stage::STAGED_LEDGER)).unwrap();
    let from = staged.report.from.parse().unwrap();
    let inputs =
        apply::current_inputs_for(&env.cfg, &PACK.parse().unwrap(), &from, &m, &l).unwrap();
    assert_eq!(inputs.manifest, BlobHash::of(&m).to_string());
    assert_eq!(inputs.ledger, BlobHash::of(&l).to_string());
    assert_eq!(inputs, staged.report.inputs);
}

// ------------------------------------------------------------------------------------- M3

fn pending_copy(env: &Env, staged: &Path, version: &str, seq: u64) -> PathBuf {
    let text = fs::read_to_string(staged.join(STAGED_MANIFEST)).unwrap();
    let (head, rest) = text.split_once('\n').unwrap();
    let mut h: serde_json::Value = serde_json::from_str(head).unwrap();
    h["version"] = serde_json::json!(version);
    h["seq"] = serde_json::json!(seq);
    let p = env
        .pack_dir(PACK)
        .join(format!("releases/{version}.manifest.ndjson"));
    fs::write(&p, format!("{h}\n{rest}")).unwrap();
    p
}

#[test]
fn m3_staging_refuses_a_pending_manifest_of_another_release() {
    let env = Env::new();
    let v1 = env.add_fixture(7);
    let v2 = v2_of(&env, &v1);
    let staged = env.fake_stage("2.0.0", &v2, |_| {});
    // A crash left 9.9.9 (seq 2) behind; staging 2.0.0 (seq 2) would later make it look committed.
    pending_copy(&env, &staged.dir, "9.9.9", 2);
    match env.try_stage_folder("2.0.0", &v2, 11, None, None) {
        Err(CatalogError::Denied(m)) => {
            assert!(m.contains("9.9.9") && m.contains("pending"), "{m}")
        }
        other => panic!("{:?}", other.map(|_| ())),
    }
}

#[test]
fn m3_commit_refuses_what_a_pending_manifest_would_turn_into_committed() {
    let env = Env::new();
    let v1 = env.add_fixture(7);
    let v2 = v2_of(&env, &v1);
    let staged = env.fake_stage("2.0.0", &v2, |_| {});
    let pending = pending_copy(&env, &staged.dir, "9.9.9", 2);
    assert!(apply::apply(&env.cfg, &apply_req(&staged.dir)).is_err());
    assert_eq!(env.ledger(PACK).ledger.header.release.as_str(), "1.0.0");
    // Once it is gone, the same staged update applies.
    fs::remove_file(pending).unwrap();
    apply::apply(&env.cfg, &apply_req(&staged.dir)).unwrap();
}

#[test]
fn m3_a_committed_manifest_is_never_overwritten_by_a_newer_seq() {
    let env = Env::new();
    let v1 = env.add_fixture(7);
    // "1.0.0" is committed (seq 1). A staged update that reuses the name at seq 2 must not
    // replace its manifest: the file already there decides, by its own seq.
    let v2 = v2_of(&env, &v1);
    let staged = env.fake_stage("1.0.0", &v2, |_| {});
    let committed = env.pack_dir(PACK).join("releases/1.0.0.manifest.ndjson");
    let before = fs::read(&committed).unwrap();
    assert!(apply::apply(&env.cfg, &apply_req(&staged.dir)).is_err());
    assert_eq!(fs::read(&committed).unwrap(), before);
}

// ------------------------------------------------------------------------------------- L1

#[test]
fn l1_machine_local_data_inside_the_catalog_is_refused() {
    let env = Env::new();
    let v1 = env.add_fixture(7);
    let v2 = v2_of(&env, &v1);
    let mut cfg = env.cfg.clone();
    let inside = env.catalog().join(".local");
    cfg.index = inside.join("index.sqlite3");
    cfg.cache = inside.join("cache.sqlite3");
    let clock = FixedClock(CLOCK.into());
    let mut minter = IdMinter::seeded(3);
    let r = stage::stage_update(
        &cfg,
        StageRequest {
            pack: PACK.parse().unwrap(),
            version: "2.0.0".parse().unwrap(),
            seq: None,
            input: stage::ReleaseInput::Folder {
                dir: v2,
                budget: None,
                rescan: false,
            },
        },
        StageEnv {
            clock: &clock,
            minter: &mut minter,
        },
    );
    assert!(
        matches!(r, Err(CatalogError::Denied(ref m)) if m.contains("inside the catalog")),
        "{:?}",
        r.map(|_| ())
    );
    assert!(!inside.exists(), "nothing was created there");

    // projects.toml beside a roots.toml inside the catalog.
    let mut cfg = env.cfg.clone();
    cfg.roots = env.catalog().join("roots.toml");
    let proj = env.dir("proj");
    fs::write(proj.join("assets.toml"), "assetarium = 1\n").unwrap();
    let r = asset_catalog::update::impact::add(&cfg, &proj);
    assert!(
        matches!(r, Err(CatalogError::Denied(_))),
        "{:?}",
        r.map(|_| ())
    );
}

// ------------------------------------------------------------------------------------- L3

#[test]
fn l3_cached_refs_are_only_used_for_their_own_extension_class() {
    let env = Env::new();
    env.cfg.ensure_dirs().unwrap();
    let bytes = b"mtllib x.mtl\nv 0 0 0\n";
    let blob = BlobHash::of(bytes);
    let obj: RelPath = "m/a.obj".parse().unwrap();
    let conn = schema::open_cache(&env.cfg.cache).unwrap();
    schema::put_refs(&conn, &blob, &refs::extract(&obj, bytes)).unwrap();
    drop(conn);
    let entry = |p: &str| asset_core::manifest::ManifestEntry {
        path: p.parse().unwrap(),
        size: bytes.len() as u64,
        blake3: Some(blob),
        sha256: None,
        kind: "model/obj".into(),
    };
    let same = stage::refs_from_cache(&env.cfg, &[entry("m/a.obj")]).unwrap();
    assert_eq!(same.len(), 1);
    // The same bytes under `.mtl` parse differently: the `.obj` result must not serve it.
    let other = stage::refs_from_cache(&env.cfg, &[entry("m/a.mtl")]).unwrap();
    assert_eq!(other.len(), 0);
}

// ------------------------------------------------------------------------------------- L4

fn listed(path: &str, size: u64) -> ListedFile {
    ListedFile {
        path: path.to_owned(),
        size,
        blake3: Some(BlobHash::of(path.as_bytes())),
        sha256: None,
    }
}

#[test]
fn l4_listings_skip_nested_repositories_like_the_scanner() {
    let env = Env::new();
    let dir = env.dir("src/l4");
    for (rel, body) in [
        ("keep/a.png", "a"),
        ("lib/.git/HEAD", "ref"),
        ("lib/x/y.png", "y"),
        ("lib/z.png", "z"),
        ("sub/.git", "gitdir: ../elsewhere"), // a gitfile, not a folder
        ("sub/w.png", "w"),
        (".git/config", "root repo"),
    ] {
        let p = dir.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, body).unwrap();
    }
    let walked = scan::walk_tree(&dir, &ScanOptions::default()).unwrap();
    let files: Vec<ListedFile> = [
        "keep/a.png",
        "lib/.git/HEAD",
        "lib/x/y.png",
        "lib/z.png",
        "sub/.git",
        "sub/w.png",
        ".git/config",
    ]
    .iter()
    .map(|p| listed(p, 1))
    .collect();
    let py = asset_core::pack::PackYaml::new(PACK.parse().unwrap());
    let (m, skips) = stage::manifest_from_listing(
        &PACK.parse().unwrap(),
        &"1".parse().unwrap(),
        1,
        &files,
        &py,
    )
    .unwrap();
    let kept: Vec<&str> = m.entries.iter().map(|e| e.path.as_str()).collect();
    let walked_paths: Vec<&str> = walked.entries.iter().map(|e| e.path.as_str()).collect();
    assert_eq!(kept, walked_paths);
    assert_eq!(kept, ["keep/a.png"]);
    assert_eq!(skips.nested_repos, ["lib", "sub"]);
    assert_eq!(skips.ignored, walked.ignored);
}

#[test]
fn l4_listing_sizes_that_overflow_are_invalid() {
    let files = vec![listed("a.png", u64::MAX), listed("b.png", 2)];
    let py = asset_core::pack::PackYaml::new(PACK.parse().unwrap());
    let r = stage::manifest_from_listing(
        &PACK.parse().unwrap(),
        &"1".parse().unwrap(),
        1,
        &files,
        &py,
    );
    assert!(
        matches!(r, Err(CatalogError::Invalid(_))),
        "{:?}",
        r.map(|_| ())
    );
}

// ------------------------------------------------------------------------------------- L5

fn set_source(dir: &Path, path: &str) {
    let rp = dir.join(STAGED_REPORT);
    let mut r = UpdateReport::read(&rp).unwrap();
    r.source.path = path.to_owned();
    fs::write(rp, r.to_bytes()).unwrap();
}

#[test]
fn l5_relink_verifies_the_folder_before_it_becomes_the_root() {
    // A folder that is not the release: roots.toml is left alone, the commit stands.
    let env = Env::new();
    let v1 = env.add_fixture(7);
    let v2 = v2_of(&env, &v1);
    let wrong = env.dir("src/wrong");
    fs::write(wrong.join("License.txt"), "not it").unwrap();
    let staged = env.fake_stage("2.0.0", &v2, |_| {});
    set_source(&staged.dir, wrong.to_str().unwrap());
    let mut r = apply_req(&staged.dir);
    r.relink = true;
    let res = apply::apply(&env.cfg, &r).unwrap();
    assert_eq!(res.relinked, None);
    assert!(
        res.warnings
            .iter()
            .any(|w| w.starts_with("root_not_recorded")),
        "{:?}",
        res.warnings
    );
    assert_eq!(env.ledger(PACK).ledger.header.release.as_str(), "2.0.0");

    // The real folder passes.
    let env = Env::new();
    let v1 = env.add_fixture(7);
    let v2 = v2_of(&env, &v1);
    let staged = env.fake_stage("2.0.0", &v2, |_| {});
    set_source(
        &staged.dir,
        asset_core::paths::display_path(&v2.canonicalize().unwrap()).as_str(),
    );
    let mut r = apply_req(&staged.dir);
    r.relink = true;
    let res = apply::apply(&env.cfg, &r).unwrap();
    assert!(res.relinked.is_some(), "{:?}", res.warnings);
}

#[allow(dead_code)]
fn unused(_: PackId) {}

#[test]
fn d7_apply_warns_when_the_recorded_root_no_longer_matches() {
    let env = Env::new();
    let v1 = env.add_fixture(7); // records v1 as the root
    let v2 = v2_of(&env, &v1);
    let staged = env.fake_stage("2.0.0", &v2, |_| {});
    fs::remove_dir_all(&v1).unwrap();
    let res = apply::apply(&env.cfg, &apply_req(&staged.dir)).unwrap();
    assert!(
        res.warnings.iter().any(|w| w.starts_with("root_mismatch")),
        "{:?}",
        res.warnings
    );
}
