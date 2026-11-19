//! WP-69 acceptance: pack update from the app (preflight, staging as a job with cancel and resume,
//! the staged report, the tombstone gate, apply with relink, discard), adding an older release
//! from a hash listing with borrowed references, and the CLI's location. Synthetic packs written
//! from constants only.

#[path = "fixtures/wp61/common.rs"]
mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant, SystemTime};

use asset_core::scan::hash_path;
use asset_core::RelPath;
use assetarium_app::commands::{self, Hooks, WRITE_COMMANDS};
use assetarium_app::dto::*;
use assetarium_app::{AppCore, AppEvent, EventSink};
use common::*;
use parking_lot::Mutex;

/// Wait for `job` to leave `running`.
fn wait(core: &AppCore, job: &str) -> JobStatus {
    let t = Instant::now();
    loop {
        let st = commands::get_app_state(core).unwrap();
        if let Some(j) = st.jobs.iter().find(|j| j.job == job) {
            if j.state != "running" {
                return j.clone();
            }
        }
        assert!(t.elapsed() < Duration::from_secs(120), "{job} job hangs");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Every file under `root` with size and mtime: a pack folder must be unchanged (I5).
fn snapshot(root: &Path) -> BTreeMap<PathBuf, (u64, SystemTime)> {
    let mut m = BTreeMap::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap().flatten() {
            let md = std::fs::symlink_metadata(e.path()).unwrap();
            if md.is_dir() {
                stack.push(e.path());
            }
            m.insert(e.path(), (md.len(), md.modified().unwrap()));
        }
    }
    m
}

/// Files of the catalog folder with their bytes: staging must not change any of them.
fn catalog_bytes(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut m = BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else {
                m.insert(p.clone(), std::fs::read(&p).unwrap());
            }
        }
    }
    m
}

/// Release folder `name` holding the fixture files that `keep` accepts plus `extra` new PNGs,
/// all an hour old (the hash cache reuses no line of a file modified within 2 s of the line).
fn release(fx: &Fx, name: &str, keep: impl Fn(&str) -> bool, extra: usize) -> PathBuf {
    let dir = fx.root.join("src").join(name);
    let mut files: Vec<(String, Vec<u8>)> = files().into_iter().filter(|(p, _)| keep(p)).collect();
    for i in 0..extra {
        files.push((
            format!("{SUB}/Extra/prop_{i:04}.png"),
            png(&format!("extra{i}")),
        ));
    }
    write_files(&dir, &files);
    let old = SystemTime::now() - Duration::from_secs(3600);
    for (rel, _) in &files {
        std::fs::File::options()
            .write(true)
            .open(dir.join(rel))
            .unwrap()
            .set_modified(old)
            .unwrap();
    }
    dir
}

fn stage_req(dir: &Path, version: &str) -> StageUpdateRequest {
    StageUpdateRequest {
        pack: PACK.into(),
        dir: dir.to_string_lossy().into_owned(),
        version: version.into(),
        seq: None,
        rescan: false,
    }
}

fn apply_req(version: &str, accept: &[&str], relink: bool) -> ApplyUpdateRequest {
    ApplyUpdateRequest {
        pack: PACK.into(),
        version: version.into(),
        accept_tombstones: accept.iter().map(|s| s.to_string()).collect(),
        relink,
        chain: false,
    }
}

fn ledger_release(fx: &Fx) -> String {
    let text =
        std::fs::read_to_string(fx.catalog().join(format!("packs/{PACK}/assets.ndjson"))).unwrap();
    let head: serde_json::Value = serde_json::from_str(text.lines().next().unwrap()).unwrap();
    head["release"].as_str().unwrap().to_owned()
}

fn root_of(fx: &Fx) -> Option<String> {
    let roots = asset_core::paths::Roots::load(&fx.cfg.roots).unwrap();
    roots
        .configured(&PACK.parse().unwrap())
        .map(|p| p.to_string_lossy().into_owned())
}

#[derive(Default)]
struct Rec {
    events: Mutex<Vec<AppEvent>>,
    /// Cancel `update` at its first `hash` progress.
    cancel_on_hash: Mutex<Option<Weak<AppCore>>>,
}

impl EventSink for Rec {
    fn emit(&self, e: &AppEvent) {
        self.events.lock().push(e.clone());
        if let AppEvent::JobProgress(j) = e {
            if j.job == "update" && j.state == "running" && j.message.as_deref() == Some("hash") {
                if let Some(core) = self.cancel_on_hash.lock().take().and_then(|w| w.upgrade()) {
                    commands::cancel_job(&core, "update").unwrap();
                }
            }
        }
    }
}

#[test]
fn stage_report_apply_with_relink() {
    let fx = Fx::new();
    let rec = Arc::new(Rec::default());
    let core = fx.start(fx.hooks(Arc::new(FakeThumbs::default())), rec.clone());
    let dir = release(&fx, "Dungeon v2.0.0", |p| !p.contains("barrel"), 3);
    let before_src = snapshot(&dir);

    let pf = commands::preflight_update(&core, PACK, dir.to_str().unwrap()).unwrap();
    assert!(!pf.blocked, "{:?}", pf.notes);
    assert_eq!(pf.current_release, "1.0.0");
    assert_eq!(pf.current_seq, 1);
    assert_eq!(pf.suggested_version.as_deref(), Some("2.0.0"));
    assert!(pf.suggested_after_current);
    assert!(pf.current_root.is_some());
    assert!(pf.complete);

    // Staging: a job; the catalog does not change.
    let cat_before = catalog_bytes(&fx.catalog());
    let st = commands::stage_update(&core, &stage_req(&dir, "2.0.0")).unwrap();
    assert_eq!((st.job.as_str(), st.state.as_str()), ("update", "running"));
    let st = wait(&core, "update");
    assert_eq!(st.state, "done", "{:?}", st.message);
    let msg = st.message.unwrap();
    assert!(msg.starts_with("staged dungeon 2.0.0: 3 new"), "{msg}");
    assert_eq!(
        catalog_bytes(&fx.catalog()),
        cat_before,
        "staging wrote the catalog"
    );
    assert!(fx.data.join("staging/dungeon/2.0.0/report.json").is_file());

    // The report view.
    let r = commands::get_staged_update(&core, PACK).unwrap().unwrap();
    assert_eq!(
        (r.from.as_str(), r.to.as_str(), r.seq),
        ("1.0.0", "2.0.0", 2)
    );
    assert_eq!(r.source_kind, "folder");
    assert_eq!(r.stale, None);
    assert_eq!(r.assets.tombstoned, 1, "the barrel");
    assert_eq!(r.assets.new, 3);
    assert_eq!(r.files.removed, 2, "barrel.gltf and barrel.bin");
    assert_eq!(r.files.new, 3);
    assert!(r.blocking_subpacks.is_empty());
    assert!(r.subpacks.iter().all(|s| !s.gate));
    assert_eq!(r.reclassify, 3);
    let packs = commands::list_packs(&core).unwrap();
    assert_eq!(packs[0].staged.as_deref(), Some("2.0.0"));
    // Through dispatch, camelCase.
    let v = commands::dispatch(
        &core,
        "get_staged_update",
        &serde_json::json!({"pack": PACK}),
    )
    .unwrap();
    let commands::Reply::Json(v) = v else {
        panic!()
    };
    assert_eq!(v["files"]["movedSameKey"], 0);
    assert_eq!(v["blockingSubpacks"], serde_json::json!([]));

    // Apply with relink, then analyze, thumbnails and classify the pack.
    rec.events.lock().clear();
    let mut a = apply_req("2.0.0", &[], true);
    a.chain = true;
    commands::apply_update(&core, &a).unwrap();
    let st = wait(&core, "update");
    assert_eq!(st.state, "done", "{:?}", st.message);
    let msg = st.message.unwrap();
    assert!(msg.starts_with("applied dungeon 2.0.0 (seq 2)"), "{msg}");
    assert!(msg.contains("folder set to"), "{msg}");
    assert!(
        msg.contains("analyzed") && msg.contains("thumbnails") && msg.contains("classified"),
        "{msg}"
    );
    assert_eq!(ledger_release(&fx), "2.0.0");
    let root = root_of(&fx).unwrap();
    assert_eq!(
        Path::new(&root).canonicalize().unwrap(),
        dir.canonicalize().unwrap()
    );
    assert!(
        !fx.data.join("staging/dungeon/2.0.0").exists(),
        "staging kept"
    );
    assert!(commands::get_staged_update(&core, PACK).unwrap().is_none());
    assert_eq!(commands::list_packs(&core).unwrap()[0].staged, None);
    assert_eq!(commands::list_packs(&core).unwrap()[0].release, "2.0.0");
    // The gallery follows: a catalog-changed event, and the new assets are searchable.
    assert!(rec
        .events
        .lock()
        .iter()
        .any(|e| matches!(e, AppEvent::CatalogChanged { .. })));
    let (_, cards) = all_cards(&core);
    assert!(cards.iter().any(|c| c.name.contains("prop_0001")));
    assert_eq!(snapshot(&dir), before_src, "the release folder changed");

    // The same version again is refused (committed); an older one needs a sequence.
    assert_eq!(
        kind(commands::stage_update(&core, &stage_req(&dir, "2.0.0"))),
        "invalid"
    );
    assert_eq!(
        kind(commands::stage_update(&core, &stage_req(&dir, "1.5"))),
        "invalid"
    );
}

#[test]
fn tombstone_gate_blocks_until_accepted() {
    let fx = Fx::new();
    let core = fx.start(fx.hooks(Arc::new(FakeThumbs::default())), Arc::new(Quiet));
    // Only the chest survives: far more than 20% of the sub-pack is tombstoned.
    let dir = release(
        &fx,
        "Dungeon 2.0",
        |p| p.contains("chest") || p == "License.txt",
        0,
    );
    commands::stage_update(&core, &stage_req(&dir, "2.0")).unwrap();
    let st = wait(&core, "update");
    assert_eq!(st.state, "done", "{:?}", st.message);
    assert!(
        st.message.unwrap().contains("need"),
        "says a gate needs accepting"
    );
    let r = commands::get_staged_update(&core, PACK).unwrap().unwrap();
    assert_eq!(r.blocking_subpacks.len(), 1, "{:?}", r.subpacks);
    let slug = r.blocking_subpacks[0].clone();
    assert!(r.subpacks.iter().any(|s| s.slug == slug && s.gate));
    assert!(r.attention[0].blocking);
    assert_eq!(r.attention[0].code, "tombstone_gate");
    assert_eq!(r.attention[0].subpack.as_deref(), Some(slug.as_str()));

    // Without the acceptance the core refuses; the catalog is unchanged and the staging kept.
    commands::apply_update(&core, &apply_req("2.0", &[], false)).unwrap();
    let st = wait(&core, "update");
    assert_eq!(st.state, "failed");
    assert!(
        st.message.as_deref().unwrap().contains(&slug),
        "{:?}",
        st.message
    );
    assert_eq!(ledger_release(&fx), "1.0.0");
    assert!(commands::get_staged_update(&core, PACK).unwrap().is_some());
    // Accepting a slug whose gate does not fire is refused too.
    commands::apply_update(&core, &apply_req("2.0", &[&slug, "_root"], false)).unwrap();
    assert_eq!(wait(&core, "update").state, "failed");
    // Accepted: applied, root unchanged (no relink).
    let root_before = root_of(&fx);
    commands::apply_update(&core, &apply_req("2.0", &[&slug], false)).unwrap();
    let st = wait(&core, "update");
    assert_eq!(st.state, "done", "{:?}", st.message);
    assert_eq!(ledger_release(&fx), "2.0");
    assert_eq!(root_of(&fx), root_before);
}

#[test]
fn discard_removes_only_the_staged_files() {
    let fx = Fx::new();
    let core = fx.start(fx.hooks(Arc::new(FakeThumbs::default())), Arc::new(Quiet));
    let dir = release(&fx, "v1.1", |_| true, 2);
    let cat_before = catalog_bytes(&fx.catalog());
    commands::stage_update(&core, &stage_req(&dir, "1.1")).unwrap();
    assert_eq!(wait(&core, "update").state, "done");
    assert!(commands::get_staged_update(&core, PACK).unwrap().is_some());
    assert!(commands::discard_update(&core, PACK, "1.1").unwrap());
    assert!(!fx.data.join("staging/dungeon/1.1").exists());
    assert!(commands::get_staged_update(&core, PACK).unwrap().is_none());
    assert!(
        !commands::discard_update(&core, PACK, "1.1").unwrap(),
        "already gone"
    );
    assert_eq!(catalog_bytes(&fx.catalog()), cat_before);
    // The hash cache stays, so staging again is quick; applying a discarded one is not found.
    assert!(fx.data.join("hashcache").is_dir());
    assert_eq!(
        kind(commands::apply_update(&core, &apply_req("1.1", &[], false))),
        "not_found"
    );
    // Hostile names never reach the file system.
    assert_eq!(
        kind(commands::discard_update(&core, PACK, "../x")),
        "invalid"
    );
    assert_eq!(
        kind(commands::discard_update(&core, "../x", "1.1")),
        "invalid"
    );
}

#[test]
fn staging_cancels_between_chunks_and_resumes() {
    let fx = Fx::new();
    let rec = Arc::new(Rec::default());
    let hooks = Hooks {
        pack_chunk: Some(Duration::ZERO),
        ..fx.hooks(Arc::new(FakeThumbs::default()))
    };
    let core = fx.start(hooks, rec.clone());
    let dir = release(&fx, "big 3.0", |_| true, 1500);
    let files_total = files().len() + 1500;
    *rec.cancel_on_hash.lock() = Some(Arc::downgrade(&core));

    commands::stage_update(&core, &stage_req(&dir, "3.0")).unwrap();
    let st = wait(&core, "update");
    assert_eq!(st.state, "canceled", "{:?}", st.message);
    assert!(st.message.unwrap().contains("resumes"));
    assert!(commands::get_staged_update(&core, PACK).unwrap().is_none());
    let cache_lines = || -> usize {
        std::fs::read_dir(fx.data.join("hashcache"))
            .unwrap()
            .flatten()
            .filter(|e| !e.file_name().to_string_lossy().contains(".walk."))
            .map(|e| std::fs::read_to_string(e.path()).unwrap().lines().count())
            .sum()
    };
    let hashed_before = cache_lines().saturating_sub(1);
    assert!(hashed_before > 0, "nothing hashed before the cancel");
    assert!(hashed_before < files_total, "canceled before the end");

    commands::stage_update(&core, &stage_req(&dir, "3.0")).unwrap();
    let st = wait(&core, "update");
    assert_eq!(st.state, "done", "{:?}", st.message);
    // Resumed, not restarted: no file hashed twice (the cache is append-only).
    assert_eq!(cache_lines() - 1, files_total);
    let r = commands::get_staged_update(&core, PACK).unwrap().unwrap();
    assert_eq!(r.assets.new, 1500);
    // Progress reached the UI as `update` job events with stages.
    let stages: Vec<String> = rec
        .events
        .lock()
        .iter()
        .filter_map(|e| match e {
            AppEvent::JobProgress(j) if j.job == "update" && j.state == "running" => {
                j.message.clone()
            }
            _ => None,
        })
        .collect();
    assert!(stages.iter().any(|s| s == "hash"), "{stages:?}");
}

#[test]
fn version_rules_and_one_catalog_job_at_a_time() {
    let fx = Fx::new();
    let hooks = Hooks {
        pack_chunk: Some(Duration::ZERO),
        ..fx.hooks(Arc::new(FakeThumbs::default()))
    };
    let core = fx.start(hooks, Arc::new(Quiet));
    let dir = release(&fx, "old 0.9", |_| true, 400);
    let pf = commands::preflight_update(&core, PACK, dir.to_str().unwrap()).unwrap();
    assert_eq!(pf.suggested_version.as_deref(), Some("0.9"));
    assert!(!pf.suggested_after_current, "0.9 sorts before 1.0.0");
    // Older without a sequence: refused; with one at or below the current: refused.
    assert_eq!(
        kind(commands::stage_update(&core, &stage_req(&dir, "0.9"))),
        "invalid"
    );
    let mut r = stage_req(&dir, "0.9");
    r.seq = Some(1);
    assert_eq!(kind(commands::stage_update(&core, &r)), "invalid");
    // With a sequence above: staged, and while it runs no other catalog job starts.
    r.seq = Some(5);
    commands::stage_update(&core, &r).unwrap();
    assert_eq!(kind(commands::stage_update(&core, &r)), "unavailable");
    let add = AddPackRequest {
        dir: fx.v1.to_string_lossy().into_owned(),
        pack: "other".into(),
        version: "1".into(),
        ..Default::default()
    };
    assert_eq!(kind(commands::add_pack(&core, &add)), "unavailable");
    assert_eq!(
        kind(commands::discard_update(&core, PACK, "0.9")),
        "unavailable"
    );
    assert_eq!(kind(commands::start_job(&core, "update")), "invalid");
    let st = wait(&core, "update");
    assert_eq!(st.state, "done", "{:?}", st.message);
    assert_eq!(
        commands::get_staged_update(&core, PACK)
            .unwrap()
            .unwrap()
            .seq,
        5
    );

    // Folder refusals: the catalog, another pack's folder inside, the pack's own folder warns.
    let pf = commands::preflight_update(&core, PACK, fx.catalog().to_str().unwrap()).unwrap();
    assert!(pf.blocked);
    assert!(pf.notes.iter().any(|n| n.code == "inside_catalog"));
    let pf = commands::preflight_update(&core, PACK, fx.v1.to_str().unwrap()).unwrap();
    assert!(!pf.blocked, "{:?}", pf.notes);
    assert!(pf.notes.iter().any(|n| n.code == "same_root"));
    let inner = fx.v1.join(SUB);
    let pf = commands::preflight_update(&core, PACK, inner.to_str().unwrap()).unwrap();
    assert!(pf
        .notes
        .iter()
        .any(|n| n.code == "inside_pack_root" && n.blocking));
    assert_eq!(
        kind(commands::preflight_update(
            &core,
            "nope",
            fx.v1.to_str().unwrap()
        )),
        "not_found"
    );
    assert_eq!(
        kind(commands::preflight_update(&core, PACK, "relative/x")),
        "invalid"
    );
}

/// A `hashlist` listing of `dir` with SHA-256 only (so `cache.sqlite3`, keyed by BLAKE3, cannot
/// supply references), plus a `.url` shortcut line.
fn sha_listing(dir: &Path, out: &Path) {
    let mut lines = Vec::new();
    for (rel, _) in files() {
        let r = RelPath::parse(&rel).unwrap();
        let h = hash_path(&dir.join(&rel), &r, true, false).unwrap();
        lines.push(serde_json::json!({"path": rel, "size_bytes": h.size, "sha256": h.sha256.unwrap().to_hex()}).to_string());
    }
    lines.push(
        serde_json::json!({"path": "Get more.url", "size_bytes": 40, "sha256": "ab".repeat(32)})
            .to_string(),
    );
    std::fs::write(out, lines.join("\n") + "\n").unwrap();
}

#[test]
fn listing_add_with_borrowed_references() {
    let fx = Fx::new();
    let core = fx.start(fx.hooks(Arc::new(FakeThumbs::default())), Arc::new(Quiet));
    let listing = fx.root.join("lists/path-index.ndjson");
    std::fs::create_dir_all(listing.parent().unwrap()).unwrap();
    sha_listing(&fx.v1, &listing);
    // The "later release" holding the same bytes, moved to another top folder.
    let refs = fx.root.join("src/later v6.1");
    let moved: Vec<(String, Vec<u8>)> = files()
        .into_iter()
        .map(|(p, b)| (p.replace(SUB, "Renamed"), b))
        .collect();
    write_files(&refs, &moved);
    let before = snapshot(&refs);

    let mut q = ListingPreflightRequest {
        file: listing.to_string_lossy().into_owned(),
        format: "okf".into(),
        refs_from: None,
        ignore: vec![],
    };
    let pf = commands::preflight_listing(&core, &q).unwrap();
    assert_eq!(pf.error, None);
    assert_eq!(pf.listed, files().len() as u64 + 1);
    assert_eq!(pf.hashes, ["sha256"]);
    assert!(pf.ref_bearing > 0);
    assert_eq!(
        pf.refs_needed, pf.ref_bearing,
        "sha256-only: the cache cannot help"
    );
    assert!(pf.blocked, "references needed and no folder");
    assert!(pf
        .notes
        .iter()
        .any(|n| n.code == "refs_needed" && n.blocking));
    let url = pf.notes.iter().find(|n| n.code == "url_files").unwrap();
    assert_eq!(url.ignore.as_deref(), Some("*.url"));
    // With the folder and the ignore: not blocked; moved files are only a warning.
    q.refs_from = Some(refs.to_string_lossy().into_owned());
    q.ignore = vec!["*.url".into()];
    let pf = commands::preflight_listing(&core, &q).unwrap();
    assert!(!pf.blocked, "{:?}", pf.notes);
    assert_eq!(pf.ignored, 1);
    assert_eq!(pf.refs_same_path, Some(0));
    assert!(pf
        .notes
        .iter()
        .any(|n| n.code == "refs_unmatched" && !n.blocking));
    assert!(!pf.notes.iter().any(|n| n.code == "url_files"));
    assert_eq!(
        pf.suggested_version, None,
        "the folder's 6.1 is another release"
    );

    // Without the folder the add is refused by the core (missing references).
    let mut add = AddListingRequest {
        listing: listing.to_string_lossy().into_owned(),
        format: "okf".into(),
        refs_from: None,
        allow_missing_refs: false,
        pack: "dungeon-old".into(),
        version: "0.5".into(),
        title: Some("Old dungeon".into()),
        license: None,
        rules: None,
        sha256: true,
        ignore: vec!["*.url".into()],
    };
    commands::add_pack_listing(&core, &add).unwrap();
    let st = wait(&core, "pack");
    assert_eq!(st.state, "failed");
    assert!(st.message.unwrap().contains("references"));
    assert!(!fx.catalog().join("packs/dungeon-old").exists());

    // With the folder: added; no root recorded; the references folder untouched.
    add.refs_from = Some(refs.to_string_lossy().into_owned());
    commands::add_pack_listing(&core, &add).unwrap();
    let st = wait(&core, "pack");
    assert_eq!(st.state, "done", "{:?}", st.message);
    let msg = st.message.unwrap();
    assert!(
        msg.starts_with("added dungeon-old 0.5 from a listing"),
        "{msg}"
    );
    let packs = commands::list_packs(&core).unwrap();
    let old = packs.iter().find(|p| p.pack == "dungeon-old").unwrap();
    assert_eq!(old.root_status, "unset");
    assert_eq!(old.release, "0.5");
    // Grouped as the files would be: same asset count as the original pack.
    let orig = packs.iter().find(|p| p.pack == PACK).unwrap();
    assert_eq!(old.assets, orig.assets);
    assert_eq!(snapshot(&refs), before);

    // Then the update from the later folder, with relink: the pack becomes available.
    let mut r = stage_req(&refs, "6.1");
    r.pack = "dungeon-old".into();
    commands::stage_update(&core, &r).unwrap();
    let st = wait(&core, "update");
    assert_eq!(st.state, "done", "{:?}", st.message);
    let rep = commands::get_staged_update(&core, "dungeon-old")
        .unwrap()
        .unwrap();
    assert_eq!(
        rep.assets.new + rep.assets.changed + rep.assets.tombstoned,
        0,
        "{:?}",
        rep.assets
    );
    // Everything moved to `Renamed/` except License.txt at the root.
    assert_eq!(
        (rep.assets.moved, rep.assets.unchanged),
        (orig.assets - 1, 1)
    );
    let mut a = apply_req("6.1", &[], true);
    a.pack = "dungeon-old".into();
    commands::apply_update(&core, &a).unwrap();
    assert_eq!(wait(&core, "update").state, "done");
    let packs = commands::list_packs(&core).unwrap();
    let old = packs.iter().find(|p| p.pack == "dungeon-old").unwrap();
    assert_eq!(
        (old.release.as_str(), old.root_status.as_str()),
        ("6.1", "available")
    );
}

#[test]
fn listing_preflight_reports_format_errors_with_line_numbers() {
    let fx = Fx::new();
    let core = fx.start(fx.hooks(Arc::new(FakeThumbs::default())), Arc::new(Quiet));
    let bad = fx.root.join("bad.ndjson");
    let ok = serde_json::json!({"path": "a.png", "size": 3, "sha256": "cd".repeat(32)});
    std::fs::write(
        &bad,
        format!(
            "{ok}\n\n{}\n{{\"path\": \"c.png\", \"size\": 1, \"sha256\": \"XYZ\"}}\n",
            serde_json::json!({"path": "b.png", "size": 3, "sha256": "ef".repeat(32)})
        ),
    )
    .unwrap();
    let q = ListingPreflightRequest {
        file: bad.to_string_lossy().into_owned(),
        format: "hashlist".into(),
        refs_from: None,
        ignore: vec![],
    };
    let pf = commands::preflight_listing(&core, &q).unwrap();
    assert!(pf.blocked);
    assert_eq!(pf.lines, 3);
    let e = pf.error.unwrap();
    assert_eq!(e.line, Some(4), "{e:?}");
    assert!(e.message.contains("sha256"), "{e:?}");
    assert!(pf.notes[0].message.starts_with("Line 4:"));
    // Bad inputs never get as far as reading.
    let mut q2 = q.clone();
    q2.format = "csv".into();
    assert_eq!(kind(commands::preflight_listing(&core, &q2)), "invalid");
    q2.format = "okf".into();
    q2.file = "relative.ndjson".into();
    assert_eq!(kind(commands::preflight_listing(&core, &q2)), "invalid");
    q2.file = fx.root.to_string_lossy().into_owned();
    assert_eq!(kind(commands::preflight_listing(&core, &q2)), "invalid");
    q2.file = fx.root.join("nope.ndjson").to_string_lossy().into_owned();
    assert_eq!(kind(commands::preflight_listing(&core, &q2)), "not_found");

    for c in [
        "preflight_update",
        "stage_update",
        "apply_update",
        "discard_update",
        "preflight_listing",
        "add_pack_listing",
    ] {
        assert!(WRITE_COMMANDS.contains(&c), "{c}");
        assert!(commands::COMMANDS.contains(&c), "{c}");
    }
    for c in ["get_staged_update", "cli_info"] {
        assert!(!WRITE_COMMANDS.contains(&c), "{c}");
    }
    assert!(commands::WINDOW_ONLY.contains(&"pick_file"));
}

#[test]
fn cli_info_finds_the_cli_beside_the_app() {
    let fx = Fx::new();
    let cli = if cfg!(windows) {
        "assetarium-cli.exe"
    } else {
        "assetarium-cli"
    };
    let debug = fx.root.join("target/debug");
    std::fs::create_dir_all(&debug).unwrap();
    let hooks = Hooks {
        exe_path: Some(debug.join("assetarium")),
        ..fx.hooks(Arc::new(FakeThumbs::default()))
    };
    let core = fx.start(hooks, Arc::new(Quiet));
    let info = commands::cli_info(&core).unwrap();
    assert!(!info.found);
    assert_eq!(info.path, None);
    assert_eq!(info.mcp_command, None);
    assert_eq!(
        info.searched.len(),
        2,
        "beside the app, then the release profile"
    );
    assert!(info.searched[0].ends_with(cli));
    assert_eq!(info.build_command, "cargo build -p assetarium-cli");

    // Built in the other profile: found there.
    std::fs::create_dir_all(fx.root.join("target/release")).unwrap();
    std::fs::write(fx.root.join("target/release").join(cli), b"x").unwrap();
    let info = commands::cli_info(&core).unwrap();
    assert!(info.found);
    assert!(info.path.as_deref().unwrap().contains("release"));
    // Beside the app wins.
    std::fs::write(debug.join(cli), b"x").unwrap();
    let info = commands::cli_info(&core).unwrap();
    let path = info.path.unwrap();
    assert!(path.contains("debug"), "{path}");
    assert_eq!(
        info.mcp_command.as_deref(),
        Some(format!("claude mcp add assetarium -- \"{path}\" mcp").as_str())
    );
    assert!(info.mcp_import_commands.is_empty());

    // A registered project gives the --allow-import variant.
    let proj = fx.root.join("game");
    std::fs::create_dir_all(&proj).unwrap();
    asset_catalog::project::toml::create(&proj.join("assets.toml"), "godot4").unwrap();
    asset_catalog::update::impact::add(&fx.cfg, &proj).unwrap();
    let info = commands::cli_info(&core).unwrap();
    assert_eq!(info.mcp_import_commands.len(), 1);
    let c = &info.mcp_import_commands[0];
    assert!(
        c.command
            .ends_with(&format!("mcp --allow-import \"{}\"", c.project)),
        "{}",
        c.command
    );
    let v = commands::dispatch(&core, "cli_info", &serde_json::json!({})).unwrap();
    let commands::Reply::Json(v) = v else {
        panic!()
    };
    assert!(v["mcpImportCommands"][0]["command"].is_string());
}
