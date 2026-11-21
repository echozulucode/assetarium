//! WP-76C2 acceptance, catalog side (contract v5 §19.26.2, §19.26.3, §19.26.5, §19.26.8,
//! §19.26.9, §19.26.12): preview source selection and keys, FBX thumbnails with their texture
//! resolution, `.blend` thumbnails, SWF frames and their cache, OBJ alias pairs and the card
//! version lookup. Every file is generated (`wp76_preview_support`).

#[path = "fixtures/wp43/env.rs"]
mod env;
#[path = "fixtures/wp72/formats.rs"]
mod fx;
#[path = "wp76_preview_support/mod.rs"]
mod w;

use asset_catalog::analysis::{analyze, AnalyzeRequest};
use asset_catalog::dto::{AssetDetail, RepDto};
use asset_catalog::preview::source::{
    choose, dep_key, render_key, rev_key, PreviewSource, DXF_KEY_REV, TMX_KEY_REV,
};
use asset_catalog::preview::{
    key_version, obj_aliases, thumb_version, thumb_versions, CardVersion, PreviewService,
    ThumbsRequest, VersionLookup,
};
use asset_catalog::CatalogError;
use asset_render::Raster;
use env::Env;

fn req() -> AnalyzeRequest {
    AnalyzeRequest {
        packs: vec![],
        budget: None,
        threads: 2,
        force: false,
        limits: Default::default(),
    }
}

fn detail(media: &str, reps: &[(&str, &str, &str)]) -> AssetDetail {
    AssetDetail {
        id: "ast_aaaaaaaa".into(),
        handle: "pk/a".into(),
        redirected_from: None,
        name: "a".into(),
        kind: "x".into(),
        media: media.into(),
        category: None,
        pack: "pk".into(),
        subpack: None,
        license: None,
        status: "active".into(),
        first_seen: String::new(),
        last_seen: String::new(),
        changed_in: None,
        reps: reps
            .iter()
            .map(|(f, p, h)| RepDto {
                format: (*f).into(),
                path: (*p).into(),
                size: Some(1),
                hash: (*h).into(),
            })
            .collect(),
        companions: Default::default(),
        companions_truncated: false,
        tags: vec![],
        facets: Default::default(),
        kits: vec![],
        analysis: None,
        rig: None,
    }
}

fn model(format: &str, path: &str) -> PreviewSource {
    PreviewSource::Model {
        format: format.into(),
        path: path.into(),
    }
}

/// `source_choice`: FBX after every other model format, both FBX IDs; `.blend` as a raster
/// format of a `source` asset; the key revisions of §19.26.12.
#[test]
fn source_choice() {
    for id in ["fbx", "fbx-unity"] {
        let d = detail("model", &[(id, "M/a.fbx", "b3:0f")]);
        assert_eq!(choose(&d), model("fbx", "M/a.fbx"), "{id}");
        assert_eq!(render_key(&d, &choose(&d)), dep_key("fbx", "b3:0f", &[]));
    }
    // `fbx` before `fbx-unity`, whatever the order of the representations.
    let d = detail(
        "model",
        &[
            ("fbx-unity", "U/a.fbx", "b3:01"),
            ("fbx", "F/a.fbx", "b3:02"),
        ],
    );
    assert_eq!(choose(&d), model("fbx", "F/a.fbx"));
    let d = detail(
        "model",
        &[("fbx", "a.fbx", "b3:01"), ("glb", "a.glb", "b3:02")],
    );
    assert!(matches!(choose(&d), PreviewSource::Model { ref format, .. } if format == "glb"));
    let d = detail(
        "model",
        &[("fbx", "a.fbx", "b3:01"), ("stl", "a.stl", "b3:02")],
    );
    assert_eq!(choose(&d), model("stl", "a.stl"));
    for (f, p) in [("gltf", "a.gltf"), ("obj", "a.obj"), ("3ds", "a.3ds")] {
        let d = detail("model", &[("fbx", "a.fbx", "b3:01"), (f, p, "b3:02")]);
        assert!(
            matches!(choose(&d), PreviewSource::Model { ref format, .. } if format == f),
            "{f} beats fbx"
        );
    }
    // `.blend`: a raster format of its `source` asset, keyed by its blob.
    let d = detail("source", &[("blend", "Src/kit.blend", "b3:b1")]);
    let s = choose(&d);
    assert_eq!(
        s,
        PreviewSource::Format {
            ext: "blend".into(),
            path: "Src/kit.blend".into()
        }
    );
    assert!(asset_catalog::preview::source::is_raster(&s));
    assert_eq!(render_key(&d, &s), "b3:b1");
    // Keys (§19.26.12): DXF and TMX revised once; SWF unchanged.
    assert_eq!(
        rev_key("x@2", "b3:01"),
        format!("rk:{}", blake3::hash(b"x@2\nb3:01").to_hex())
    );
    let d = detail("other", &[("dxf", "c/p.dxf", "b3:d1")]);
    assert_eq!(render_key(&d, &choose(&d)), rev_key(DXF_KEY_REV, "b3:d1"));
    let d = detail("other", &[("tmx", "m/l.tmx", "b3:71")]);
    assert_eq!(
        render_key(&d, &choose(&d)),
        rev_key(TMX_KEY_REV, &dep_key("tmx", "b3:71", &[]))
    );
    let d = detail("image", &[("swf", "v/a.swf", "b3:5f")]);
    assert_eq!(render_key(&d, &choose(&d)), "b3:5f");
}

/// The SWF failure key carries `#swf2` (a failure remembered under the old key is tried once
/// more), and the `.blend` thumbnail renders from its blob key.
#[test]
fn swf_failure_key_and_blend_key() {
    let e = Env::new();
    let mut bad = w::swf_frames(3);
    bad.truncate(40); // a header and part of the first tags
    e.add_pack(
        "pk",
        &[
            ("Vector/broken.swf", bad),
            ("Vector/fine.swf", w::swf_frames(1)),
            (
                "Source/kit.blend",
                w::blend(Some((128, 68, &w::corners(128, 68)))),
            ),
        ],
    );
    let r = e.reader();
    let svc = PreviewService::new(&e.cfg).unwrap();
    // An old failure (pre-WP-76 key) of a file that renders now is not served.
    let fine = e.id_of(&r, "pk", "fine");
    let key = svc.thumb(&r, &fine, 128).unwrap().key;
    std::fs::remove_dir_all(e.thumbs_dir()).unwrap();
    let conn = asset_core::index::schema::open_cache(&e.cfg.cache).unwrap();
    conn.execute("DELETE FROM thumbs WHERE blob = ?1", [key.as_str()])
        .unwrap();
    conn.execute(
        "INSERT INTO thumb_failures (key, renderer_version, reason, created_at) VALUES (?1, 1, 'malformed', 0)",
        [key.as_str()],
    )
    .unwrap();
    let t = svc.thumb(&r, &fine, 128).unwrap();
    assert!(t.problem.is_none(), "retried once: {:?}", t.problem);
    // A new failure is remembered under `<key>#swf2`.
    let broken = e.id_of(&r, "pk", "broken");
    let t = svc.thumb(&r, &broken, 128).unwrap();
    assert!(t.placeholder && t.problem.is_some());
    assert_eq!(
        e.cache_count(
            "SELECT count(*) FROM thumb_failures WHERE key = ?1",
            Some(&format!("{}#swf2", t.key))
        ),
        1
    );
    let v = svc.view(&r, &broken, 1024).unwrap();
    assert!(v.problem.is_some());
    assert_eq!(
        e.cache_count(
            "SELECT count(*) FROM thumb_failures WHERE key = ?1",
            Some(&format!("{}#swf2@1024", t.key))
        ),
        1
    );
    // `.blend`: `b3:` key, the embedded thumbnail drawn top-down.
    let kit = e.id_of(&r, "pk", "kit");
    let t = svc.view(&r, &kit, 1024).unwrap();
    assert!(t.key.starts_with("b3:") && t.problem.is_none(), "{t:?}");
    let px = asset_render::encode::decode_thumb(&t.bytes).unwrap();
    assert_eq!((px.width, px.height), (1024, 544));
    assert_eq!(
        pixel(&px, 2, 2),
        [255, 0, 0, 255],
        "top-left is the top row"
    );
    assert_eq!(pixel(&px, 1021, 541), [255, 255, 255, 255]);
    assert_eq!(thumb_version(&r, &kit).unwrap(), Some(key_version(&t.key)));
}

fn pixel(r: &Raster, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * r.width + x) * 4) as usize;
    [r.rgba[i], r.rgba[i + 1], r.rgba[i + 2], r.rgba[i + 3]]
}

/// Mean RGB of the opaque pixels.
fn mean(r: &Raster) -> [f32; 3] {
    let (mut s, mut n) = ([0f32; 3], 0f32);
    for p in r.rgba.chunks(4) {
        if p[3] > 200 {
            for k in 0..3 {
                s[k] += f32::from(p[k]);
            }
            n += 1.0;
        }
    }
    assert!(n > 0.0, "nothing drawn");
    s.map(|v| v / n)
}

fn fbx_pack(texture: &str, files: &[(&str, [u8; 4])]) -> Vec<(String, Vec<u8>)> {
    let mut v = vec![("Models/crate.fbx".to_owned(), w::fbx_quad(Some(texture)))];
    for (p, c) in files {
        v.push(((*p).to_owned(), w::flat(8, 8, *c)));
    }
    v
}

fn add(e: &Env, pack: &str, files: &[(String, Vec<u8>)]) {
    let files: Vec<(&str, Vec<u8>)> = files.iter().map(|(p, b)| (p.as_str(), b.clone())).collect();
    e.add_pack(pack, &files);
}

/// `fbx_thumbnail`: an FBX-only asset renders with its texture; the key covers the texture; a
/// lookup with folders falls back to its final component, then to the 8.3 rule; the key from the
/// analysis row equals the key from the bytes.
#[test]
fn fbx_thumbnail() {
    let e = Env::new();
    const RED: [u8; 4] = [230, 20, 20, 255];
    const BLUE: [u8; 4] = [20, 20, 230, 255];
    add(
        &e,
        "fa",
        &fbx_pack("../Textures/quad.png", &[("Textures/quad.png", RED)]),
    );
    add(
        &e,
        "fb",
        &fbx_pack("../Textures/quad.png", &[("Textures/quad.png", BLUE)]),
    );
    add(
        &e,
        "fc",
        &fbx_pack("Some/Artist/Folder/quad.png", &[("Models/quad.png", BLUE)]),
    );
    add(
        &e,
        "fd",
        &fbx_pack(
            "D:/maps/QUADTE~1.PNG",
            &[("Models/quad texture.png", RED), ("Models/quad.png", BLUE)],
        ),
    );
    add(&e, "fe", &fbx_pack("../Textures/missing.png", &[]));
    let r = e.reader();
    let svc = PreviewService::new(&e.cfg).unwrap();
    let ids: Vec<String> = ["fa", "fb", "fc", "fd", "fe"]
        .iter()
        .map(|p| e.id_of(&r, p, "crate"))
        .collect();
    let refs: Vec<&str> = ids.iter().map(String::as_str).collect();
    // Before analysis the key needs a read: the cards are pending.
    assert_eq!(thumb_versions(&r, &refs), vec![None; 5]);
    let mut lookup = VersionLookup::new();
    assert_eq!(lookup.versions(&r, &refs), vec![CardVersion::Pending; 5]);
    let thumbs: Vec<_> = ids
        .iter()
        .map(|id| svc.thumb(&r, id, 128).unwrap())
        .collect();
    for (t, p) in thumbs.iter().zip(["fa", "fb", "fc", "fd", "fe"]) {
        assert!(
            !t.placeholder && t.problem.is_none(),
            "{p}: {:?}",
            t.problem
        );
        assert!(t.key.starts_with("rk:"), "{p}: {}", t.key);
    }
    let colour = |t: &asset_catalog::preview::Thumb| {
        mean(&asset_render::encode::decode_thumb(&t.bytes).unwrap())
    };
    let (a, b, c, d, none) = (
        colour(&thumbs[0]),
        colour(&thumbs[1]),
        colour(&thumbs[2]),
        colour(&thumbs[3]),
        colour(&thumbs[4]),
    );
    assert!(a[0] > a[2] + 80.0, "fa red: {a:?}");
    assert!(b[2] > b[0] + 80.0, "fb blue: {b:?}");
    assert!(
        c[2] > c[0] + 80.0,
        "fc: final component in the FBX's folder: {c:?}"
    );
    assert!(d[0] > d[2] + 80.0, "fd: the 8.3 alias: {d:?}");
    assert!(
        (none[0] - none[2]).abs() < 30.0,
        "fe: no texture, colour only: {none:?}"
    );
    // Same FBX bytes, other texture blob: other key.
    assert_ne!(thumbs[0].key, thumbs[1].key);
    assert_ne!(thumbs[0].key, thumbs[4].key);
    // After analysis: the key from the row (`facts.textures[].lookup`) equals the byte key, and
    // the cards know their version.
    analyze(&e.cfg, &req(), &|_| {}).unwrap();
    let r = e.reader();
    let after = thumb_versions(&r, &refs);
    for ((v, t), p) in after
        .iter()
        .zip(&thumbs)
        .zip(["fa", "fb", "fc", "fd", "fe"])
    {
        assert_eq!(v.as_deref(), Some(key_version(&t.key).as_str()), "{p}");
        let again = svc.thumb(&r, &ids[0], 128).unwrap();
        assert_eq!(again.key, thumbs[0].key);
    }
    let mut lookup = VersionLookup::new();
    assert_eq!(
        lookup.versions(&r, &refs),
        thumbs
            .iter()
            .map(|t| CardVersion::Known(key_version(&t.key)))
            .collect::<Vec<_>>()
    );
    // `thumbs` warms FBX thumbnails like any other model.
    let rep = svc
        .warm(
            &r,
            &ThumbsRequest {
                packs: vec!["fa".into()],
                sizes: vec![64],
                ..Default::default()
            },
            &|_| {},
        )
        .unwrap();
    assert_eq!(rep.failed, 0, "{rep:?}");
}

/// `frames`: `frame` and `cached_frame` write and read `-s512-f7.png` under the `#f7` row, remember
/// failures per frame, refuse frames outside the sample and other assets, and `thumbs` jobs never
/// draw frames.
#[test]
fn frames() {
    let e = Env::new();
    e.add_pack(
        "pk",
        &[
            ("Anim/walk.swf", w::swf_frames(10)),
            ("Anim/still.swf", w::swf_frames(1)),
            ("Art/tile.png", w::flat(8, 8, [1, 2, 3, 255])),
        ],
    );
    let r = e.reader();
    let svc = PreviewService::new(&e.cfg).unwrap();
    let walk = e.id_of(&r, "pk", "walk");
    let key = svc.thumb(&r, &walk, 128).unwrap().key;
    // Without a current `swf` row the frame cannot be checked without reading: not cached.
    assert_eq!(svc.cached_frame(&r, &walk, 512, 7).unwrap(), None);
    let f7 = svc.frame(&r, &walk, 512, 7).unwrap();
    assert_eq!(f7.mime, "image/png");
    assert!(f7.problem.is_none() && f7.cacheable && f7.key == key);
    let h = blake3::hash(key.as_bytes()).to_hex().to_string();
    let file = e.thumbs_dir().join(&h[..2]).join(format!(
        "{h}-r{}-s512-f7.png",
        asset_render::RENDERER_VERSION
    ));
    assert!(file.is_file(), "{}", file.display());
    assert_eq!(
        e.cache_count(
            "SELECT count(*) FROM thumbs WHERE blob = ?1 AND size = 512",
            Some(&format!("{key}#f7"))
        ),
        1
    );
    // Frames differ (the rectangle moves), frame 1 is the thumbnail's picture.
    let f1 = svc.frame(&r, &walk, 512, 1).unwrap();
    assert_ne!(f1.bytes, f7.bytes);
    let a = asset_render::encode::decode_thumb(&f1.bytes).unwrap();
    let b = asset_render::encode::decode_thumb(&f7.bytes).unwrap();
    assert_eq!((a.width, a.height), (512, 384));
    let red_x = |r: &Raster| {
        (0..r.width)
            .find(|x| {
                let p = pixel(r, *x, r.height / 2);
                p[0] > 200 && p[1] < 60
            })
            .unwrap()
    };
    assert!(red_x(&b) > red_x(&a) + 80, "frame 7 is further right");
    // After analysis the row gives the sample: cached frames are served from this thread.
    analyze(&e.cfg, &req(), &|_| {}).unwrap();
    let r = e.reader();
    let hit = svc.cached_frame(&r, &walk, 512, 7).unwrap().unwrap();
    assert_eq!(hit.bytes, f7.bytes);
    assert_eq!(svc.cached_frame(&r, &walk, 1024, 7).unwrap(), None);
    let big = svc.frame(&r, &walk, 1024, 7).unwrap();
    assert_eq!(
        asset_render::encode::decode_thumb(&big.bytes)
            .unwrap()
            .width,
        1024
    );
    // Failure memory is per frame (and size).
    asset_core::index::schema::open_cache(&e.cfg.cache)
        .unwrap()
        .execute(
            "INSERT INTO thumb_failures (key, renderer_version, reason, created_at) VALUES (?1, ?2, 'limit:paint', 0)",
            [format!("{key}#swf2#f3@512"), asset_render::RENDERER_VERSION.to_string()],
        )
        .unwrap();
    let f3 = svc.frame(&r, &walk, 512, 3).unwrap();
    assert!(f3.placeholder && !f3.cacheable);
    assert_eq!(f3.problem.as_deref(), Some("limit:paint"));
    assert_eq!(
        svc.cached_frame(&r, &walk, 512, 3)
            .unwrap()
            .unwrap()
            .problem
            .as_deref(),
        Some("limit:paint")
    );
    assert!(svc.frame(&r, &walk, 1024, 3).unwrap().problem.is_none());
    assert!(svc.frame(&r, &walk, 512, 4).unwrap().problem.is_none());
    // Refused: frames outside the sample, other sizes, other assets.
    let nf = |x: Result<asset_catalog::preview::Thumb, CatalogError>| {
        matches!(x, Err(CatalogError::NotFound(_)))
    };
    assert!(nf(svc.frame(&r, &walk, 512, 11)));
    assert!(nf(svc.frame(&r, &walk, 512, 0)));
    assert!(matches!(
        svc.cached_frame(&r, &walk, 512, 11),
        Err(CatalogError::NotFound(_))
    ));
    for size in [256, 2048, 1000] {
        assert!(nf(svc.frame(&r, &walk, size, 2)), "{size}");
    }
    assert!(
        nf(svc.frame(&r, &e.id_of(&r, "pk", "still"), 512, 1)),
        "N = 1"
    );
    assert!(nf(svc.frame(&r, &e.id_of(&r, "pk", "tile"), 512, 1)));
    // `thumbs` jobs never draw frames.
    let frames_on_disk = || frame_files(&e.thumbs_dir());
    let before = frames_on_disk();
    std::fs::remove_dir_all(e.thumbs_dir().join(&h[..2])).unwrap();
    let rep = svc
        .warm(
            &r,
            &ThumbsRequest {
                packs: vec!["pk".into()],
                sizes: vec![128, 256, 512],
                force: true,
                ..Default::default()
            },
            &|_| {},
        )
        .unwrap();
    assert!(rep.complete);
    assert!(before >= 4);
    assert_eq!(frames_on_disk(), 0, "a thumbs job drew frames");
}

/// Files named `...-f<frame>.png` under `dir`.
fn frame_files(dir: &std::path::Path) -> usize {
    let mut n = 0;
    for d in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        for f in std::fs::read_dir(d.path()).into_iter().flatten().flatten() {
            let name = f.file_name().to_string_lossy().into_owned();
            if name.contains("-f") && name.ends_with(".png") {
                n += 1;
            }
        }
    }
    n
}

/// `obj_aliases`: the pairs the thumbnail uses; empty for other assets.
#[test]
fn obj_alias_pairs() {
    let e = Env::new();
    add(&e, "pk", &w::obj_short("Models"));
    let r = e.reader();
    let id = e.id_of(&r, "pk", "crate");
    let pairs = obj_aliases(&r, &id).unwrap();
    assert_eq!(pairs.len(), 1, "{pairs:?}");
    assert_eq!(pairs[0].0, "models/woodte~1.png");
    assert_eq!(pairs[0].1.rel.as_str(), "Models/wood texture.png");
    let png = e.id_of(&r, "pk", "wood texture");
    assert!(obj_aliases(&r, &png).unwrap().is_empty());
}

/// The card lookup keeps its index session between calls, reopens it after `release`, answers
/// `Unknown` for an unknown ID, and `Pending` for a dependency source without its row.
#[test]
fn version_lookup_sessions() {
    let e = Env::new();
    e.add_pack(
        "pk",
        &[
            ("Mesh/box.3ds", fx::tds("TEX.PNG")),
            ("Mesh/tex.png", fx::flat(8, 8, [40, 160, 40, 255])),
        ],
    );
    let r = e.reader();
    let tds = e.id_of(&r, "pk", "box");
    let png = e.id_of(&r, "pk", "tex");
    let mut l = VersionLookup::new();
    assert!(!l.is_open(), "new() opens nothing");
    let v = l.versions(&r, &[tds.as_str(), png.as_str(), "ast_zzzzzzzz"]);
    assert_eq!(v[0], CardVersion::Pending);
    assert!(matches!(v[1], CardVersion::Known(ref s) if s.len() == 12));
    assert_eq!(v[2], CardVersion::Unknown);
    assert!(l.is_open());
    let rows = asset_catalog::preview::version_index_rows();
    assert_eq!(l.versions(&r, &[png.as_str()]), vec![v[1].clone()]);
    assert!(asset_catalog::preview::version_index_rows() > rows);
    l.release();
    assert!(!l.is_open());
    assert!(!l.release_if_idle(std::time::Duration::ZERO));
    analyze(&e.cfg, &req(), &|_| {}).unwrap();
    let r = e.reader();
    let v = l.versions(&r, &[tds.as_str()]);
    assert!(matches!(v[0], CardVersion::Known(_)), "{v:?}");
    assert!(l.release_if_idle(std::time::Duration::ZERO));
    // `thumb_versions` (CLI, MCP) is the same lookup, opened and closed per call.
    assert_eq!(
        thumb_versions(&r, &[tds.as_str()]),
        vec![v[0].clone().known()]
    );
}
