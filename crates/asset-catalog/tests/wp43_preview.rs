//! WP-43: `PreviewService` (cache layout, failures, sheets, warm-up) on synthetic packs.

#[path = "fixtures/wp43/env.rs"]
mod env;
#[path = "fixtures/wp43/synth.rs"]
mod synth;

use std::time::{Duration, Instant};

use asset_catalog::preview::{PreviewOptions, PreviewService, ThumbsRequest};
use env::Env;

fn pack_with_all(e: &Env) {
    let mut bad = synth::model_glb("bad", 0);
    bad.truncate(60);
    e.add_pack(
        "pk",
        &[
            ("Art/tile.png", synth::swatch(1)),
            ("Models/cube.glb", synth::model_glb("cube", 0)),
            ("Models/hostile.glb", bad),
            ("Models/only.fbx", b"Kaydara FBX Binary  \0junk".to_vec()),
            ("Audio/tone.wav", synth::wav(0.5)),
            ("Fonts/mini.ttf", synth::MINI_TTF.to_vec()),
        ],
    );
}

#[test]
fn render_key_prefixes_per_source() {
    let e = Env::new();
    pack_with_all(&e);
    let r = e.reader();
    let svc = PreviewService::new(&e.cfg).unwrap();
    let key = |name: &str| {
        let id = e.id_of(&r, "pk", name);
        svc.thumb(&r, &id, 128).unwrap().key
    };
    assert!(key("tile").starts_with("b3:"));
    assert!(key("cube").starts_with("rk:"));
    assert_eq!(key("only"), "ph:model:FBX");
    assert!(key("tone").starts_with("b3:"));
    assert!(key("mini").starts_with("b3:"));
}

#[test]
fn every_source_kind_renders_or_falls_back() {
    let e = Env::new();
    pack_with_all(&e);
    let r = e.reader();
    let svc = PreviewService::new(&e.cfg).unwrap();
    for name in ["tile", "cube", "tone", "mini"] {
        let id = e.id_of(&r, "pk", name);
        let t = svc.thumb(&r, &id, 128).unwrap();
        assert!(!t.placeholder, "{name}: {:?}", t.problem);
        assert_eq!(t.mime, "image/webp");
        let png = t.to_png().unwrap();
        assert_eq!(&png[1..4], b"PNG");
    }
    let t = svc.thumb(&r, &e.id_of(&r, "pk", "only"), 128).unwrap();
    assert!(t.placeholder);
    assert_eq!(t.problem.as_deref(), Some("no_preview:fbx"));
}

#[test]
fn thumb_cache_layout_and_reuse() {
    let e = Env::new();
    pack_with_all(&e);
    let r = e.reader();
    let svc = PreviewService::new(&e.cfg).unwrap();
    let id = e.id_of(&r, "pk", "tile");
    assert!(
        svc.cached(&r, &id, 128).unwrap().is_none(),
        "nothing cached yet"
    );
    let first = svc.thumb(&r, &id, 100).unwrap(); // snaps up to 128
    let h = blake3::hash(first.key.as_bytes()).to_hex().to_string();
    let file = e
        .thumbs_dir()
        .join(&h[..2])
        .join(format!("{h}-r1-s128.webp"));
    assert!(file.is_file(), "{}", file.display());
    assert_eq!(
        e.cache_count(
            "SELECT count(*) FROM thumbs WHERE blob = ?1",
            Some(&first.key)
        ),
        1
    );
    // The folder disappears: the cached bytes are still served without reading the pack.
    let root = e.pack_dir("pk");
    std::fs::rename(&root, e.base().join("src/renamed")).unwrap();
    let second = svc.thumb(&r, &id, 128).unwrap();
    assert_eq!(second.bytes, first.bytes);
    let cached = svc.cached(&r, &id, 128).unwrap().unwrap();
    assert_eq!(cached.bytes, first.bytes);
}

#[test]
fn failed_render_is_remembered() {
    let e = Env::new();
    pack_with_all(&e);
    let r = e.reader();
    let svc = PreviewService::new(&e.cfg).unwrap();
    let id = e.id_of(&r, "pk", "hostile");
    let first = svc.thumb(&r, &id, 128).unwrap();
    assert!(first.placeholder);
    let reason = first.problem.clone().unwrap();
    assert!(!reason.is_empty() && reason != "unavailable", "{reason}");
    assert_eq!(
        e.cache_count(
            "SELECT count(*) FROM thumb_failures WHERE key = ?1",
            Some(&first.key)
        ),
        1
    );
    // Without the pack a re-render could only say "unavailable": the remembered reason proves
    // that nothing was rendered again.
    std::fs::rename(e.pack_dir("pk"), e.base().join("src/gone")).unwrap();
    let second = svc.thumb(&r, &id, 128).unwrap();
    assert!(second.placeholder);
    assert_eq!(second.problem.as_deref(), Some(reason.as_str()));
    assert!(svc.cached(&r, &id, 256).unwrap().unwrap().placeholder);
}

#[test]
fn unavailable_pack_is_a_placeholder_and_not_remembered() {
    let e = Env::new();
    pack_with_all(&e);
    let r = e.reader();
    let svc = PreviewService::new(&e.cfg).unwrap();
    let id = e.id_of(&r, "pk", "cube");
    std::fs::rename(e.pack_dir("pk"), e.base().join("src/gone")).unwrap();
    let t = svc.thumb(&r, &id, 128).unwrap();
    assert!(t.placeholder);
    assert_eq!(t.problem.as_deref(), Some("unavailable"));
    assert_eq!(
        e.cache_count("SELECT count(*) FROM thumb_failures", None),
        0
    );
}

#[test]
fn legend_missing_and_problems() {
    let e = Env::new();
    pack_with_all(&e);
    let r = e.reader();
    let svc = PreviewService::new(&e.cfg).unwrap();
    let ids = vec![
        e.id_of(&r, "pk", "tile"),
        "ast_zzzzzzzz".to_owned(),
        e.id_of(&r, "pk", "only"),
        "not an id".to_owned(),
        e.id_of(&r, "pk", "cube"),
    ];
    let s = svc.sheet(&r, &ids, &PreviewOptions::default()).unwrap();
    let l = &s.legend;
    assert_eq!(&s.png[1..4], b"PNG");
    assert_eq!(
        l.missing,
        vec!["ast_zzzzzzzz".to_owned(), "not an id".to_owned()]
    );
    assert_eq!(l.cells.len(), 3);
    assert_eq!(
        l.cells.iter().map(|c| c.cell).collect::<Vec<_>>(),
        vec![1, 2, 3]
    );
    assert!(l.cells[0].problem.is_none() && l.cells[0].shown.as_deref() == Some("png"));
    assert_eq!(l.cells[1].problem.as_deref(), Some("no_preview:fbx"));
    assert!(l.cells[1].shown.is_none());
    assert_eq!(l.cells[2].shown.as_deref(), Some("glb"));
    // nothing resolves: not found; too many or none: usage
    let none = svc.sheet(&r, &["ast_zzzzzzzz".to_owned()], &PreviewOptions::default());
    assert!(matches!(
        none,
        Err(asset_catalog::CatalogError::NotFound(_))
    ));
    assert!(matches!(
        svc.sheet(&r, &[], &PreviewOptions::default()),
        Err(asset_catalog::CatalogError::Invalid(_))
    ));
    let many = vec![ids[0].clone(); 49];
    assert!(matches!(
        svc.sheet(&r, &many, &PreviewOptions::default()),
        Err(asset_catalog::CatalogError::Invalid(_))
    ));
}

#[test]
fn warm_reports_budget_and_resumes() {
    let e = Env::new();
    pack_with_all(&e);
    let r = e.reader();
    let svc = PreviewService::new(&e.cfg).unwrap();
    let mut req = ThumbsRequest {
        packs: vec![],
        sizes: vec![128, 256],
        budget: Some(Duration::ZERO),
        threads: 2,
        force: false,
    };
    let none = svc.warm(&r, &req, &|_| {}).unwrap();
    assert!(!none.complete);
    assert_eq!(none.rendered, 0);
    req.budget = None;
    let a = svc.warm(&r, &req, &|_| {}).unwrap();
    assert!(a.complete);
    assert_eq!(a.assets, 6);
    // tile, cube, tone, mini render; hostile fails; only.fbx is a placeholder: one count per
    // asset (WP-34), two sizes each make 12 thumbnails
    assert_eq!((a.rendered, a.failed, a.placeholders), (4, 1, 1), "{a:?}");
    assert!(a.bytes_written > 0 && a.p95_ms >= a.p50_ms);
    let b = svc.warm(&r, &req, &|_| {}).unwrap();
    assert_eq!((b.rendered, b.cached), (0, 4), "{b:?}");
    assert!(svc
        .warm(
            &r,
            &ThumbsRequest {
                packs: vec!["nope".into()],
                ..req
            },
            &|_| {}
        )
        .is_err());
}

#[test]
fn sheet_48_under_2s_warm() {
    let e = Env::new();
    let files: Vec<(String, Vec<u8>)> = (0..48)
        .map(|i| (format!("Art/s{i:02}.png"), synth::swatch(i)))
        .collect();
    let files: Vec<(&str, Vec<u8>)> = files.iter().map(|(n, b)| (n.as_str(), b.clone())).collect();
    e.add_pack("pk", &files);
    let r = e.reader();
    let svc = PreviewService::new(&e.cfg).unwrap();
    let ids: Vec<String> = e.assets(&r, "pk").into_iter().map(|a| a.0).collect();
    assert_eq!(ids.len(), 48);
    svc.warm(
        &r,
        &ThumbsRequest {
            sizes: vec![128],
            threads: 2,
            ..Default::default()
        },
        &|_| {},
    )
    .unwrap();
    let t = Instant::now();
    let s = svc.sheet(&r, &ids, &PreviewOptions::default()).unwrap();
    let took = t.elapsed();
    eprintln!("sheet of 48 warm cells: {took:?}");
    assert_eq!(s.legend.cells.len(), 48);
    assert!(s.png.len() <= 2 * 1024 * 1024);
    let limit = if cfg!(debug_assertions) { 6 } else { 2 };
    assert!(took < Duration::from_secs(limit), "{took:?}");
}
