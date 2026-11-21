//! WP-74C: catalog fixes from FE-7 (M2, L4, M4, D2, D3, L10) on generated packs. No asset file is
//! read from anywhere but the test's own temporary folder.

#[path = "fixtures/wp43/env.rs"]
mod env;
#[path = "fixtures/wp72/formats.rs"]
mod fx;
#[path = "fixtures/wp43/synth.rs"]
mod synth;

use asset_catalog::analysis::{analyze, asset_analysis, AnalyzeRequest};
use asset_catalog::preview::{
    format_view, snapshot_thumb_version, thumb_version, thumb_versions, PreviewService,
    SnapshotVersion, ThumbsRequest,
};
use asset_core::index::schema;
use env::Env;

fn analyze_all(e: &Env) {
    let r = analyze(
        &e.cfg,
        &AnalyzeRequest {
            packs: vec![],
            budget: None,
            threads: 2,
            force: false,
            limits: Default::default(),
        },
        &|_| {},
    )
    .unwrap();
    assert!(r.complete);
}

/// The renderer version the cache rows carry (from a remembered failure the test made).
fn renderer_version(e: &Env) -> i64 {
    schema::open_cache(&e.cfg.cache)
        .unwrap()
        .query_row(
            "SELECT renderer_version FROM thumb_failures LIMIT 1",
            [],
            |r| r.get(0),
        )
        .unwrap()
}

fn remember_failure(e: &Env, key: &str, rv: i64) {
    schema::open_cache(&e.cfg.cache)
        .unwrap()
        .execute(
            "INSERT OR REPLACE INTO thumb_failures (key, renderer_version, reason, created_at) \
             VALUES (?1, ?2, 'decode', 0)",
            (key, rv),
        )
        .unwrap();
}

fn models_pack(e: &Env) {
    let mut bad = synth::model_glb("bad", 0);
    bad.truncate(60);
    e.add_pack(
        "pk",
        &[
            ("Art/tile.png", synth::swatch(1)),
            ("Art/other.png", synth::swatch(2)),
            ("Models/cube.glb", synth::model_glb("cube", 0)),
            ("Models/hostile.glb", bad),
            ("Models/only.fbx", b"Kaydara FBX Binary  \0junk".to_vec()),
            ("Audio/tone.wav", synth::wav(0.5)),
            ("Fonts/mini.ttf", synth::MINI_TTF.to_vec()),
        ],
    );
}

/// FE-7 M2: only renders and `no_preview` placeholders are cacheable; every placeholder that
/// marks a problem is not, and a failure that `--force` turns into a picture becomes cacheable.
#[test]
fn m2_problem_placeholders_are_never_cacheable() {
    let e = Env::new();
    models_pack(&e);
    let r = e.reader();
    let svc = PreviewService::new(&e.cfg).unwrap();
    let id = |n: &str| e.id_of(&r, "pk", n);

    let tile = svc.thumb(&r, &id("tile"), 128).unwrap();
    assert!(tile.problem.is_none() && tile.cacheable);
    let hit = svc.cached(&r, &id("tile"), 128).unwrap().unwrap();
    assert!(hit.problem.is_none() && hit.cacheable, "a cached render");

    let fbx = svc.thumb(&r, &id("only"), 128).unwrap();
    assert!(fbx.problem.as_deref().unwrap().starts_with("no_preview"));
    assert!(fbx.cacheable, "a format placeholder is fixed by its key");
    assert!(svc.cached(&r, &id("only"), 128).unwrap().unwrap().cacheable);

    // A failed render: ERR now and remembered later, never cacheable.
    let bad = svc.thumb(&r, &id("hostile"), 128).unwrap();
    assert!(bad.placeholder && bad.problem.is_some() && !bad.cacheable);
    let again = svc.cached(&r, &id("hostile"), 256).unwrap().unwrap();
    assert!(again.problem.is_some() && !again.cacheable, "remembered");

    // A file that cannot be read now (here: replaced by a folder) is not remembered, and its
    // ERR is not cacheable either.
    let other = e.pack_dir("pk").join("Art/other.png");
    std::fs::remove_file(&other).unwrap();
    std::fs::create_dir(&other).unwrap();
    let refused = svc.thumb(&r, &id("other"), 128).unwrap();
    assert!(
        refused.problem.is_some() && !refused.cacheable,
        "{refused:?}"
    );
    std::fs::remove_dir(&other).unwrap();
    std::fs::write(&other, synth::swatch(2)).unwrap();
    let back = svc.thumb(&r, &id("other"), 128).unwrap();
    assert!(
        back.problem.is_none() && back.cacheable,
        "the file came back"
    );
    assert_eq!(
        back.key, refused.key,
        "same key, so the URL token is the same"
    );

    // A remembered failure of a model that does render (as after a renderer fix): ERR and not
    // cacheable; after `thumbs --force` the picture, cacheable under the same key.
    let rv = renderer_version(&e);
    let cube = id("cube");
    let key = format_key(&svc, &r, &cube);
    remember_failure(&e, &key, rv);
    let err = svc.thumb(&r, &cube, 128).unwrap();
    assert!(err.problem.is_some() && !err.cacheable);
    svc.warm(
        &r,
        &ThumbsRequest {
            packs: vec!["pk".into()],
            sizes: vec![128],
            budget: None,
            threads: 1,
            force: true,
        },
        &|_| {},
    )
    .unwrap();
    let ok = svc.thumb(&r, &cube, 128).unwrap();
    assert!(ok.problem.is_none() && ok.cacheable, "{:?}", ok.problem);
    assert_eq!(ok.key, err.key);
}

/// The render key of an asset's thumbnail (any served thumbnail carries it).
fn format_key(svc: &PreviewService, r: &asset_catalog::reader::CatalogReader, id: &str) -> String {
    svc.thumb(r, id, 64).unwrap().key
}

/// FE-7 L4: a failure remembered for a view size (1024, 2048) never turns thumbnails into ERR,
/// and a thumbnail failure still applies to thumbnail sizes.
#[test]
fn l4_view_failures_are_kept_per_view_size() {
    let e = Env::new();
    models_pack(&e);
    e.add_pack("vec", &[("Vector/icon.svg", fx::svg())]);
    let r = e.reader();
    let svc = PreviewService::new(&e.cfg).unwrap();
    // Make a remembered failure so the renderer version is known.
    let _ = svc.thumb(&r, &e.id_of(&r, "pk", "hostile"), 64).unwrap();
    let rv = renderer_version(&e);
    let icon = e.id_of(&r, "vec", "icon");
    let key = format_view(&r, &icon).unwrap().unwrap().key;
    remember_failure(&e, &format!("{key}@2048"), rv);
    let view = svc.view(&r, &icon, 2048).unwrap();
    assert!(
        view.problem.is_some() && !view.cacheable,
        "the view failure is remembered"
    );
    for size in [64, 128, 256, 512] {
        let t = svc.thumb(&r, &icon, size).unwrap();
        assert!(t.problem.is_none(), "{size}: {:?}", t.problem);
    }
    let v1024 = svc.view(&r, &icon, 1024).unwrap();
    assert!(v1024.problem.is_none(), "another view size renders");
}

/// FE-7 M4 (and D3): the batched versions and the snapshot fast path give exactly the
/// per-asset `thumb_version`, for every source kind; the MAT's version is known from its
/// analysis row in a process that never served its thumbnail.
#[test]
fn m4_batched_and_snapshot_versions_match_single() {
    let e = Env::new();
    models_pack(&e);
    e.add_pack("mix", &fx::mixed_pack());
    e.add_pack("obj", &obj_pack("wood.png", "wood.png"));
    let check = |expect_mat: bool| {
        let r = e.reader();
        let snap = r.snapshot();
        let mut ids: Vec<String> = Vec::new();
        for pack in ["pk", "mix", "obj"] {
            ids.extend(e.assets(&r, pack).into_iter().map(|a| a.0));
        }
        let refs: Vec<&str> = ids.iter().map(String::as_str).collect();
        let mut with_unknown = refs.clone();
        with_unknown.push("ast_zzzzzzzz");
        let batch = thumb_versions(&r, &with_unknown);
        assert_eq!(batch.len(), with_unknown.len());
        assert_eq!(batch.last().unwrap(), &None, "unknown ID");
        let (mut known, mut needs) = (0, 0);
        for (i, id) in refs.iter().enumerate() {
            let single = thumb_version(&r, id).unwrap();
            assert_eq!(batch[i], single, "{id}");
            let row = snap.row_of(id).unwrap();
            match snapshot_thumb_version(&snap.asset_reps(row).unwrap()) {
                SnapshotVersion::Known(v) => {
                    known += 1;
                    assert_eq!(Some(v), single, "{id}");
                }
                SnapshotVersion::NeedsIndex => needs += 1,
            }
        }
        assert!(known >= 8 && needs >= 5, "{known} {needs}");
        let mat = e.id_of(&r, "mix", "Red");
        assert_eq!(
            thumb_version(&r, &mat).unwrap().is_some(),
            expect_mat,
            "MAT version"
        );
    };
    // Before analysis a dependency source has no version (its key needs a read) ...
    check(false);
    analyze_all(&e);
    // ... after it, the MAT's comes from the row's recorded GUID target (FE-7 D3): no
    // thumbnail was served and no `.meta` file read in this process for the preview.
    check(true);
    let r = e.reader();
    let mat = e.id_of(&r, "mix", "Red");
    let before = thumb_version(&r, &mat).unwrap().unwrap();
    let svc = PreviewService::new(&e.cfg).unwrap();
    let t = svc.thumb(&r, &mat, 128).unwrap();
    assert!(t.problem.is_none(), "{:?}", t.problem);
    assert_eq!(
        asset_catalog::preview::key_version(&t.key),
        before,
        "the served key is the one the row gave"
    );
    assert_eq!(thumb_version(&r, &mat).unwrap().unwrap(), before);
}

/// An OBJ quad with UVs, its MTL naming `map` as its diffuse map, and the texture `file`.
fn obj_pack(map: &str, file: &'static str) -> Vec<(&'static str, Vec<u8>)> {
    vec![
        (
            "Models/crate.obj",
            b"mtllib crate.mtl\nv -1 -1 0\nv 1 -1 0\nv 1 1 0\nv -1 1 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nvn 0 0 1\nusemtl wood\nf 1/1/1 2/2/1 3/3/1\nf 1/1/1 3/3/1 4/4/1\n"
                .to_vec(),
        ),
        (
            "Models/crate.mtl",
            format!("newmtl wood\nKd 1 1 1\nmap_Kd {map}\n").into_bytes(),
        ),
        (file, fx::flat(8, 8, [220, 20, 20, 255])),
    ]
}

/// Analyze one pack (optionally re-writing rows that are current).
fn analyze_pack(e: &Env, pack: &str, force: bool) {
    let r = analyze(
        &e.cfg,
        &AnalyzeRequest {
            packs: vec![pack.to_owned()],
            budget: None,
            threads: 1,
            force,
            limits: Default::default(),
        },
        &|_| {},
    )
    .unwrap();
    assert!(r.complete);
}

/// FE-7 D2: an MTL map named by a DOS 8.3 alias (`WOODTE~1.PNG` beside `wood texture.png`) is
/// not a grouping companion. The OBJ's key covers the file it resolves to, from the pack's own
/// reference rows, so it is known before any analysis and the first thumbnail is textured: the
/// same picture as the same OBJ with a directly named texture.
///
/// Both packs hold the same OBJ bytes, so they share one content-addressed analysis row. The
/// key must not depend on which pack's analysis wrote that row last (the flake of 6c1a41c, where
/// the row carried one pack's fetches): here each order is forced in turn.
#[test]
fn d2_obj_short_name_map_is_rendered_and_keyed() {
    let e = Env::new();
    e.add_pack(
        "short",
        &obj_pack("WOODTE~1.PNG", "Models/wood texture.png"),
    );
    e.add_pack("direct", &obj_pack("wood.png", "Models/wood.png"));
    let r = e.reader();
    let svc = PreviewService::new(&e.cfg).unwrap();
    let short = e.id_of(&r, "short", "crate");
    let direct = e.id_of(&r, "direct", "crate");
    let (vs, vd) = (
        thumb_version(&r, &short).unwrap().unwrap(),
        thumb_version(&r, &direct).unwrap().unwrap(),
    );
    assert_eq!(
        thumb_versions(&r, &[short.as_str(), direct.as_str()]),
        vec![Some(vs.clone()), Some(vd.clone())]
    );
    let textured = svc.thumb(&r, &direct, 128).unwrap();
    assert!(textured.problem.is_none(), "{:?}", textured.problem);
    let first = svc.thumb(&r, &short, 128).unwrap();
    assert!(first.problem.is_none(), "{:?}", first.problem);
    assert_eq!(asset_catalog::preview::key_version(&first.key), vs);
    assert_eq!(first.bytes, textured.bytes, "textured like the direct name");
    assert_ne!(first.key, textured.key);

    // Whichever pack's analysis writes the shared OBJ row last, nothing changes.
    for (a, b) in [("short", "direct"), ("direct", "short")] {
        analyze_pack(&e, a, true);
        analyze_pack(&e, b, true);
        let r = e.reader();
        assert_eq!(thumb_version(&r, &short).unwrap().unwrap(), vs, "{b} last");
        assert_eq!(thumb_version(&r, &direct).unwrap().unwrap(), vd, "{b} last");
        assert_eq!(
            thumb_versions(&r, &[short.as_str()])[0].as_deref(),
            Some(vs.as_str())
        );
        let t = svc.thumb(&r, &short, 256).unwrap();
        assert!(t.problem.is_none(), "{:?}", t.problem);
        assert_eq!(asset_catalog::preview::key_version(&t.key), vs);
    }
    let facts = asset_analysis(&e.reader(), &short).unwrap();
    let obj = facts.reps.iter().find(|x| x.format == "obj").unwrap();
    assert!(
        obj.facts["facts"]["textures"][0]["found"].is_boolean(),
        "{}",
        obj.facts
    );
}

/// FE-7 L10: text read from files reaches analysis DTOs without bidi or other format
/// controls.
#[test]
fn l10_analysis_facts_are_display_clean() {
    let e = Env::new();
    e.add_pack(
        "bidi",
        &[
            (
                "Materials/Evil.mat",
                fx::unity_mat("Red\u{202E}gnp.exe\u{2066}x\u{2069}", fx::RED_GUID),
            ),
            ("Textures/red.png", fx::flat(8, 8, [255, 0, 0, 255])),
            ("Textures/red.png.meta", fx::unity_meta(fx::RED_GUID)),
        ],
    );
    analyze_all(&e);
    let r = e.reader();
    let a = asset_analysis(&r, &e.id_of(&r, "bidi", "Evil")).unwrap();
    let name = a.reps[0].facts["facts"]["name"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(name, "Redgnp.exex");
}
