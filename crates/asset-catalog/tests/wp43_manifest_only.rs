//! WP-43: only files of the committed manifest are ever read (I4). The read hook sees the
//! canonical path of every pack file the analysis and preview code opens. The hook is global, so
//! the tests of this file take a lock.

#[path = "fixtures/wp43/env.rs"]
mod env;
#[path = "fixtures/wp43/synth.rs"]
mod synth;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use asset_catalog::analysis::{analyze, set_read_hook, AnalyzeRequest};
use asset_catalog::preview::PreviewService;
use env::Env;

static LOCK: Mutex<()> = Mutex::new(());

fn logged() -> Arc<Mutex<Vec<PathBuf>>> {
    let log: Arc<Mutex<Vec<PathBuf>>> = Arc::default();
    let l = log.clone();
    set_read_hook(Some(Arc::new(move |p| {
        l.lock().unwrap().push(p.to_path_buf())
    })));
    log
}

fn req() -> AnalyzeRequest {
    AnalyzeRequest {
        packs: vec![],
        budget: None,
        threads: 2,
        force: false,
        limits: Default::default(),
    }
}

#[test]
fn analyze_reads_only_manifest_files() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let e = Env::new();
    e.add_pack(
        "pk",
        &[("a.png", synth::swatch(1)), ("b.png", synth::swatch(2))],
    );
    // Added after `pack add`: not in the manifest.
    e.write("pk", "late.png", &synth::swatch(3));
    e.write("pk", "sub/late2.glb", &synth::model_glb("late", 0));
    let log = logged();
    let r = analyze(&e.cfg, &req(), &|_| {}).unwrap();
    set_read_hook(None);
    assert!(r.complete);
    assert_eq!(r.packs[0].analyzed, 2);
    let read = log.lock().unwrap().clone();
    assert_eq!(read.len(), 2, "{read:?}");
    assert!(
        read.iter().all(|p| !p.to_string_lossy().contains("late")),
        "{read:?}"
    );
}

#[test]
fn fetch_refuses_outside_manifest() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let e = Env::new();
    let refs = |a: &str, b: &str| {
        let mut j = synth::gltf_json(&synth::Gltf {
            buffer_uri: Some(a),
            image_uri: Some(b),
            ..Default::default()
        });
        j.push(' ');
        j.into_bytes()
    };
    e.add_pack(
        "pk",
        &[
            ("Models/a.gltf", refs("../outside.bin", "other-pack/x.png")),
            ("top.gltf", refs("../outside2.bin", "../outside3.png")),
            ("Models/img.png", synth::swatch(9)),
        ],
    );
    // Real files that the models name, none of them in the manifest.
    e.write("pk", "outside.bin", &synth::cube_bin());
    e.write("pk", "Models/other-pack/x.png", &synth::swatch(4));
    let above = e.pack_dir("pk").parent().unwrap().to_path_buf();
    std::fs::write(above.join("outside2.bin"), synth::cube_bin()).unwrap();
    std::fs::write(above.join("outside3.png"), synth::swatch(5)).unwrap();

    let log = logged();
    let r = analyze(&e.cfg, &req(), &|_| {}).unwrap();
    assert!(r.complete, "{r:?}");
    let reader = e.reader();
    let svc = PreviewService::new(&e.cfg).unwrap();
    for name in ["a", "top"] {
        let id = e.id_of(&reader, "pk", name);
        let t = svc.thumb(&reader, &id, 128).unwrap();
        assert!(t.placeholder, "{name}: the buffer is unreachable, so ERR");
    }
    set_read_hook(None);
    let read = log.lock().unwrap().clone();
    for p in &read {
        let s = p.to_string_lossy();
        assert!(!s.contains("outside"), "read {s}");
        assert!(!s.contains("other-pack"), "read {s}");
    }
    assert!(
        read.len() >= 3,
        "the manifest files themselves are read: {read:?}"
    );
}
