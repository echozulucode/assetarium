//! WP-68 acceptance: catalog management from the app (new catalog, preflight, add as a job with
//! cancel and resume, the pack list, locate). Synthetic packs written from constants only.

#[path = "fixtures/wp61/common.rs"]
mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant, SystemTime};

use assetarium_app::commands::{self, Hooks, WRITE_COMMANDS};
use assetarium_app::dto::*;
use assetarium_app::{AppCore, AppEvent, EventSink};
use common::*;
use parking_lot::Mutex;

fn req(dir: &Path, pack: &str, version: &str) -> AddPackRequest {
    AddPackRequest {
        dir: dir.to_string_lossy().into_owned(),
        pack: pack.into(),
        version: version.into(),
        title: Some("Extra props".into()),
        license: Some("CC0-1.0".into()),
        rules: Some("default".into()),
        sha256: false,
        ignore: vec![],
        chain: false,
        license_file: None,
        ..Default::default()
    }
}

/// Wait for the `pack` job to leave `running`.
fn wait_pack(core: &AppCore) -> JobStatus {
    let t = Instant::now();
    loop {
        let st = commands::get_app_state(core).unwrap();
        if let Some(j) = st.jobs.iter().find(|j| j.job == "pack") {
            if j.state != "running" {
                return j.clone();
            }
        }
        assert!(t.elapsed() < Duration::from_secs(120), "pack job hangs");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Every file under `root` with size and mtime: the pack folder must be unchanged (I5).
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

/// `n` distinct small PNGs in a few folders, plus a nested git repository `tools/`.
fn extra_pack(root: &Path, n: usize) -> PathBuf {
    let dir = root.join("src/Extra Props v2.1");
    let files: Vec<(String, Vec<u8>)> = (0..n)
        .map(|i| {
            (
                format!("set_{}/prop_{i:04}.png", i % 4),
                png(&format!("prop{i}")),
            )
        })
        .chain([
            (
                "tools/.git/HEAD".to_owned(),
                b"ref: refs/heads/main\n".to_vec(),
            ),
            ("tools/readme.txt".to_owned(), b"tooling".to_vec()),
        ])
        .collect();
    write_files(&dir, &files);
    // An hour old: the hash cache reuses no line of a file modified within 2 s of the line (§18.12).
    let old = SystemTime::now() - Duration::from_secs(3600);
    for (rel, _) in &files {
        let f = std::fs::File::options()
            .write(true)
            .open(dir.join(rel))
            .unwrap();
        f.set_modified(old).unwrap();
    }
    dir
}

#[derive(Default)]
struct Rec {
    events: Mutex<Vec<AppEvent>>,
    /// Cancel the pack job at its first `hash` progress.
    cancel_on_hash: Mutex<Option<Weak<AppCore>>>,
}

impl EventSink for Rec {
    fn emit(&self, e: &AppEvent) {
        self.events.lock().push(e.clone());
        if let AppEvent::JobProgress(j) = e {
            if j.job == "pack" && j.state == "running" && j.message.as_deref() == Some("hash") {
                if let Some(core) = self.cancel_on_hash.lock().take().and_then(|w| w.upgrade()) {
                    commands::cancel_job(&core, "pack").unwrap();
                }
            }
        }
    }
}

#[test]
fn preflight_suggests_and_add_job_adds_the_pack() {
    let fx = Fx::new();
    let rec = Arc::new(Rec::default());
    let core = fx.start(fx.hooks(Arc::new(FakeThumbs::default())), rec.clone());
    let dir = extra_pack(&fx.root, 24);
    let before = snapshot(&dir);

    let pf = commands::preflight_pack(&core, dir.to_str().unwrap()).unwrap();
    assert!(!pf.blocked, "{:?}", pf.notes);
    assert!(pf.complete);
    assert_eq!(pf.files, 24, "the nested repository is not counted");
    assert_eq!(pf.nested_repos, vec!["tools".to_owned()]);
    let nested = pf.notes.iter().find(|n| n.code == "nested_repo").unwrap();
    assert_eq!(nested.ignore.as_deref(), Some("tools/**"));
    assert_eq!(pf.suggested_pack, "extra-props");
    assert_eq!(pf.suggested_version.as_deref(), Some("2.1"));
    assert_eq!(pf.suggested_rules, "default");
    assert_eq!(pf.rule_packs, ["default", "kaykit", "kenney", "limezu"]);
    assert_eq!(pf.top_folders.len(), 5);

    // Add with the chain (analyze, thumbnails, classify) and the suggested ignore.
    let mut r = req(&dir, &pf.suggested_pack, "2.1");
    r.ignore = vec!["tools/**".into()];
    r.chain = true;
    let st = commands::add_pack(&core, &r).unwrap();
    assert_eq!((st.job.as_str(), st.state.as_str()), ("pack", "running"));
    // A second add while one runs is refused, not queued.
    assert_eq!(kind(commands::add_pack(&core, &r)), "unavailable");
    let done = wait_pack(&core);
    assert_eq!(done.state, "done", "{:?}", done.message);
    let msg = done.message.unwrap();
    assert!(
        msg.starts_with("added extra-props 2.1: 24 files, 24 assets"),
        "{msg}"
    );
    assert!(
        msg.contains("analyzed") && msg.contains("thumbnails") && msg.contains("classified"),
        "{msg}"
    );

    let st = commands::get_app_state(&core).unwrap();
    let cat = st.catalog.unwrap();
    assert_eq!(cat.packs.len(), 2);
    assert!(cat.assets >= 24 + 11, "{}", cat.assets);
    let packs = commands::list_packs(&core).unwrap();
    let p = packs.iter().find(|p| p.pack == "extra-props").unwrap();
    assert_eq!(p.root_status, "available");
    assert_eq!(p.release, "2.1");
    assert_eq!(p.assets, 24);
    assert_eq!(
        Path::new(p.root.as_deref().unwrap())
            .canonicalize()
            .unwrap(),
        dir.canonicalize().unwrap()
    );
    let yaml = std::fs::read_to_string(fx.catalog().join("packs/extra-props/pack.yaml")).unwrap();
    assert!(
        yaml.contains("tools/**") && yaml.contains("CC0-1.0"),
        "{yaml}"
    );

    // Events: pack progress, the end, and the gallery told once the pack is in the index.
    let ev = rec.events.lock().clone();
    assert!(ev
        .iter()
        .any(|e| matches!(e, AppEvent::CatalogChanged { .. })));
    let stages: Vec<String> = ev
        .iter()
        .filter_map(|e| match e {
            AppEvent::JobProgress(j) if j.job == "pack" => j.message.clone(),
            _ => None,
        })
        .collect();
    assert!(stages.last().unwrap().starts_with("added"), "{stages:?}");

    // I5: nothing was written into the pack folder.
    assert_eq!(snapshot(&dir), before);
    // The job is listed once it has run; `start_job` cannot start it.
    assert_eq!(commands::get_app_state(&core).unwrap().jobs.len(), 3);
    assert_eq!(kind(commands::start_job(&core, "pack")), "invalid");
}

#[test]
fn add_job_cancels_between_chunks_and_resumes() {
    let fx = Fx::new();
    let rec = Arc::new(Rec::default());
    let hooks = Hooks {
        pack_chunk: Some(Duration::ZERO),
        ..fx.hooks(Arc::new(FakeThumbs::default()))
    };
    let core = fx.start(hooks, rec.clone());
    let dir = extra_pack(&fx.root, 1500);
    *rec.cancel_on_hash.lock() = Some(Arc::downgrade(&core));

    let r = req(&dir, "extra", "1.0");
    commands::add_pack(&core, &r).unwrap();
    let st = wait_pack(&core);
    assert_eq!(st.state, "canceled", "{:?}", st.message);
    assert!(st.message.unwrap().contains("resumes"));
    // Nothing reached the catalog; the hashing so far is kept in the hash cache.
    assert!(!fx.catalog().join("packs/extra").exists());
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
    assert!(
        hashed_before < 1500,
        "canceled before the end: {hashed_before}"
    );

    // The same add again resumes and completes.
    rec.events.lock().clear();
    commands::add_pack(&core, &r).unwrap();
    let st = wait_pack(&core);
    assert_eq!(st.state, "done", "{:?}", st.message);
    assert!(
        st.message
            .as_deref()
            .unwrap()
            .starts_with("added extra 1.0: 1500 files"),
        "{:?}",
        st.message
    );
    // Resumed, not restarted: no file was hashed twice (the cache is append-only).
    assert_eq!(cache_lines() - 1, 1500);
}

#[test]
fn preflight_refusals_warnings_and_add_validation() {
    let fx = Fx::new();
    let hooks = Hooks {
        preflight_cap: Some(Duration::ZERO),
        ..fx.hooks(Arc::new(FakeThumbs::default()))
    };
    let core = fx.start(hooks, Arc::new(Quiet));
    let codes = |dir: &Path| {
        let pf = commands::preflight_pack(&core, dir.to_str().unwrap()).unwrap();
        let blocking: Vec<String> = pf
            .notes
            .iter()
            .filter(|n| n.blocking)
            .map(|n| n.code.clone())
            .collect();
        let warn: Vec<String> = pf
            .notes
            .iter()
            .filter(|n| !n.blocking)
            .map(|n| n.code.clone())
            .collect();
        assert_eq!(pf.blocked, !blocking.is_empty());
        (blocking, warn, pf)
    };

    // Inside the catalog; holding the catalog (and the dungeon pack's folder).
    let (b, _, _) = codes(&fx.catalog().join("packs"));
    assert_eq!(b, ["inside_catalog"]);
    let (b, w, _) = codes(&fx.root);
    assert_eq!(b, ["contains_catalog"]);
    assert!(w.contains(&"contains_pack_root".to_owned()), "{w:?}");
    // Already the root of `dungeon`; inside it.
    let (b, _, _) = codes(&fx.v1);
    assert_eq!(b, ["already_registered"]);
    let (b, _, _) = codes(&fx.v1.join(SUB));
    assert_eq!(b, ["inside_pack_root"]);

    // A Kenney all-in-one bundle root: warn, suggest each top folder; time cap hit.
    let kenney = fx.root.join("assets/Kenney Game Assets All-in-1 3.5.0");
    for (rel, i) in [
        ("3D assets/Kit/a.png", 1),
        ("2D assets/Kit/b.png", 2),
        ("Audio/Kit/c.png", 3),
        ("Other/d.png", 4),
    ] {
        write_files(&kenney, &[(rel.to_owned(), png(&format!("k{i}")))]);
    }
    let (b, w, pf) = codes(&kenney);
    assert!(b.is_empty(), "{b:?}");
    assert!(w.contains(&"kenney_bundle_root".to_owned()), "{w:?}");
    assert!(w.contains(&"walk_truncated".to_owned()), "{w:?}");
    let k = pf
        .notes
        .iter()
        .find(|n| n.code == "kenney_bundle_root")
        .unwrap();
    assert_eq!(k.folders, ["2D assets", "3D assets", "Audio"]);
    assert_eq!(pf.suggested_rules, "kenney");
    assert_eq!(pf.suggested_version.as_deref(), Some("3.5.0"));
    // Its top folder: the publisher comes from the parent.
    let pf3 = commands::preflight_pack(&core, kenney.join("3D assets").to_str().unwrap()).unwrap();
    assert_eq!(pf3.suggested_pack, "kenney-3d-assets");
    assert_eq!(pf3.suggested_title, "Kenney 3D assets");

    // An empty folder.
    let empty = fx.root.join("assets/empty");
    std::fs::create_dir_all(&empty).unwrap();
    let core2 = fx.start(fx.hooks(Arc::new(FakeThumbs::default())), Arc::new(Quiet));
    let pf = commands::preflight_pack(&core2, empty.to_str().unwrap()).unwrap();
    assert!(pf.blocked && pf.notes.iter().any(|n| n.code == "empty"));

    // add_pack validates before starting a job.
    let ok_dir = kenney.join("3D assets");
    assert_eq!(
        kind(commands::add_pack(&core, &req(&fx.v1, "other", "1"))),
        "denied"
    );
    assert_eq!(
        kind(commands::add_pack(
            &core,
            &req(&fx.catalog().join("packs"), "other", "1")
        )),
        "denied"
    );
    assert_eq!(
        kind(commands::add_pack(&core, &req(&ok_dir, PACK, "1"))),
        "denied",
        "pack ID in use"
    );
    assert_eq!(
        kind(commands::add_pack(&core, &req(&ok_dir, "Bad Id", "1"))),
        "invalid"
    );
    assert_eq!(
        kind(commands::add_pack(&core, &req(&ok_dir, "ok", "1."))),
        "invalid"
    );
    assert_eq!(
        kind(commands::add_pack(
            &core,
            &req(Path::new("relative/dir"), "ok", "1")
        )),
        "invalid"
    );
    let mut bad = req(&ok_dir, "ok", "1");
    bad.rules = Some("unknown".into());
    assert_eq!(kind(commands::add_pack(&core, &bad)), "invalid");
    bad.rules = None;
    bad.ignore = vec![r"a\b".into()];
    assert_eq!(kind(commands::add_pack(&core, &bad)), "invalid");
    assert!(commands::get_app_state(&core)
        .unwrap()
        .jobs
        .iter()
        .all(|j| j.job != "pack"));

    // The bridge serves these only with --allow-writes.
    for c in ["preflight_pack", "add_pack", "locate_pack", "init_catalog"] {
        assert!(WRITE_COMMANDS.contains(&c), "{c}");
    }
    for c in ["list_packs", "detect_git"] {
        assert!(!WRITE_COMMANDS.contains(&c), "{c}");
    }
    // Through dispatch with camelCase arguments.
    let v = commands::dispatch(&core, "list_packs", &serde_json::json!({})).unwrap();
    let commands::Reply::Json(v) = v else {
        panic!()
    };
    assert_eq!(v[0]["rootStatus"], "available");
}

#[test]
fn new_catalog_then_add_a_pack_into_it() {
    let fx = Fx::new();
    // Setup mode: same data folder, no catalog flag.
    let core = commands::start_with(
        assetarium_app::StartOptions::default(),
        Arc::new(Quiet),
        Hooks {
            // A PATH holding a stand-in `git` that records its arguments and makes `.git/`.
            env: Some(Arc::new({
                let bin = fx.root.join("bin");
                move |k: &str| (k == "PATH").then(|| bin.to_string_lossy().into_owned())
            })),
            ..fx.hooks(Arc::new(FakeThumbs::default()))
        },
    )
    .unwrap();
    assert!(commands::get_app_state(&core).unwrap().setup_needed);
    assert!(!commands::detect_git(&core).found);
    let bin = fx.root.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    #[cfg(windows)]
    {
        // A shell script renamed to git.exe cannot run on Windows.
        let fixture =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/wp68/git.rs");
        let status = std::process::Command::new("rustc")
            .arg("--edition=2021")
            .arg(fixture)
            .arg("-o")
            .arg(bin.join("git.exe"))
            .status()
            .unwrap();
        assert!(status.success());
    }
    #[cfg(unix)]
    {
        let git = bin.join("git");
        std::fs::write(
            &git,
            "#!/bin/sh\necho \"$@\" > \"$3/../git-args\"\nmkdir \"$3/.git\"\n",
        )
        .unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&git, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    assert!(commands::detect_git(&core).found);

    // Refusals: relative, not empty, already a catalog, inside a pack folder (I5).
    assert_eq!(
        kind(commands::init_catalog(&core, "rel/cat", false)),
        "invalid"
    );
    assert_eq!(
        kind(commands::init_catalog(
            &core,
            fx.v1.to_str().unwrap(),
            false
        )),
        "invalid"
    );
    assert_eq!(
        kind(commands::init_catalog(
            &core,
            fx.catalog().to_str().unwrap(),
            false
        )),
        "invalid"
    );
    assert_eq!(
        kind(commands::init_catalog(
            &core,
            fx.v1.join("cat").to_str().unwrap(),
            false
        )),
        "denied"
    );
    assert!(!fx.v1.join("cat").exists());
    assert_eq!(
        kind(commands::init_catalog(
            &core,
            fx.root.join("no/such/cat").to_str().unwrap(),
            false
        )),
        "not_found"
    );

    let target = fx.root.join("new-catalog");
    let r = commands::init_catalog(&core, target.to_str().unwrap(), true).unwrap();
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
    {
        assert!(r.git);
        assert!(target.join(".git").is_dir());
        assert_eq!(
            r.created,
            ["packs/", ".gitignore", ".gitattributes", ".git/"]
        );
        let args = std::fs::read_to_string(fx.root.join("git-args")).unwrap();
        assert!(args.starts_with("init --quiet "), "{args}");
    }
    assert!(!r.state.setup_needed);
    let cat = r.state.catalog.unwrap();
    assert_eq!(
        Path::new(&cat.path).canonicalize().unwrap(),
        target.canonicalize().unwrap()
    );
    assert!(cat.packs.is_empty());
    assert_eq!(
        std::fs::read_to_string(target.join(".gitattributes")).unwrap(),
        "*.ndjson -text\n*.yaml text eol=lf\n"
    );
    assert!(target.join(".gitignore").is_file() && target.join("packs").is_dir());

    // Add a pack into the new catalog (index and roots in the data folder).
    let dir = extra_pack(&fx.root, 6);
    let mut rq = req(&dir, "extra", "1");
    rq.ignore = vec!["tools/**".into()];
    commands::add_pack(&core, &rq).unwrap();
    let st = wait_pack(&core);
    assert_eq!(st.state, "done", "{:?}", st.message);
    let packs = commands::list_packs(&core).unwrap();
    assert_eq!(packs.len(), 1);
    assert_eq!((packs[0].pack.as_str(), packs[0].assets), ("extra", 6));
    assert!(target.join("packs/extra/assets.ndjson").is_file());
}

#[test]
fn packs_list_shows_a_missing_root_and_locate_fixes_it() {
    let fx = Fx::new();
    let core = fx.start(fx.hooks(Arc::new(FakeThumbs::default())), Arc::new(Quiet));
    let p = &commands::list_packs(&core).unwrap()[0];
    assert_eq!(
        (p.pack.as_str(), p.root_status.as_str()),
        (PACK, "available")
    );

    let moved = fx.root.join("src/moved");
    std::fs::rename(&fx.v1, &moved).unwrap();
    let p = &commands::list_packs(&core).unwrap()[0];
    assert_eq!(p.root_status, "missing");

    // A folder with other content fails the sample check; nothing changes.
    let other = extra_pack(&fx.root, 3);
    assert_eq!(
        kind(commands::locate_pack(&core, PACK, other.to_str().unwrap())),
        "denied"
    );
    assert_eq!(
        commands::list_packs(&core).unwrap()[0].root_status,
        "missing"
    );
    assert_eq!(
        kind(commands::locate_pack(
            &core,
            "nope",
            moved.to_str().unwrap()
        )),
        "not_found"
    );

    let r = commands::locate_pack(&core, PACK, moved.to_str().unwrap()).unwrap();
    assert!(r.verified > 0);
    let p = &commands::list_packs(&core).unwrap()[0];
    assert_eq!(p.root_status, "available");
    assert_eq!(
        Path::new(p.root.as_deref().unwrap())
            .canonicalize()
            .unwrap(),
        moved.canonicalize().unwrap()
    );
    let st = commands::get_app_state(&core).unwrap();
    assert!(st.catalog.unwrap().packs[0].available);
}
