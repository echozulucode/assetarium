//! WP-72C in the app (contract v5 §19.25.3-6): the `thumb` protocol's view sizes (PNG for
//! `raster`-viewer assets, 404 for every other), `ViewerSource` for the display formats
//! (`model` STL/3DS, `sheet` TSX, `raster` with `view`), hidden formats (`get_app_state`,
//! `set_hidden_formats`, `search` and `facet_counts` exclusion, the format facet and the detail
//! chips in alphabetical order).
//!
//! Tests named `with_72a_*` need the WP-72A analyzers and renderers (they fail on the frozen
//! stubs and pass once WP-72A is merged).

#[path = "fixtures/wp61/common.rs"]
mod common;
#[path = "../../asset-catalog/tests/fixtures/wp72/formats.rs"]
mod formats;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;

use assetarium_app::commands::{self, Hooks};
use assetarium_app::dto::{FilterSpec, SearchQuery};
use assetarium_app::protocol::serve_thumb;
use assetarium_app::AppCore;
use common::*;
use http::{header, Request, Response};

fn real_hooks(fx: &Fx) -> Hooks {
    Hooks {
        thumbs: None,
        analysis: None,
        ..fx.hooks(Arc::new(FakeThumbs::default()))
    }
}

/// The WP-61 machine plus a `mx` pack with one asset per display format and an `hd` pack with
/// hidden-by-default formats.
fn machine() -> Fx {
    let fx = Fx::new();
    let mx = fx.root.join("src/mx");
    let files: Vec<(String, Vec<u8>)> = formats::mixed_pack()
        .into_iter()
        .map(|(p, b)| (p.to_owned(), b))
        .collect();
    write_files(&mx, &files);
    add_pack(&fx.cfg, "mx", &mx, "1.0.0", 11);
    let hd = fx.root.join("src/hd");
    write_files(
        &hd,
        &[
            (
                "Docs/site.url".into(),
                b"[InternetShortcut]\nURL=https://example.invalid/\n".to_vec(),
            ),
            (
                "Data/sheet.xml".into(),
                b"<TextureAtlas imagePath=\"none.png\"></TextureAtlas>".to_vec(),
            ),
            ("Art/Wall.png".into(), formats::flat(4, 4, [9, 9, 9, 255])),
        ],
    );
    add_pack(&fx.cfg, "hd", &hd, "1.0.0", 12);
    fx
}

fn analyze(fx: &Fx) {
    let r = asset_catalog::analysis::analyze(
        &fx.cfg,
        &asset_catalog::analysis::AnalyzeRequest {
            packs: vec![],
            budget: None,
            threads: 2,
            force: false,
            limits: Default::default(),
        },
        &|_| {},
    )
    .unwrap();
    assert!(r.complete, "{r:?}");
}

/// `serve_thumb`, waiting for the answer (from the pool when not cached).
fn thumb(core: &AppCore, path: &str) -> Response<Vec<u8>> {
    let (tx, rx) = mpsc::channel();
    let calls = Arc::new(AtomicUsize::new(0));
    let c = calls.clone();
    let req = Request::builder()
        .method("GET")
        .uri(format!("http://thumb.localhost{path}"))
        .body(vec![])
        .unwrap();
    serve_thumb(
        core,
        req,
        Box::new(move |r| {
            c.fetch_add(1, Ordering::SeqCst);
            tx.send(r).unwrap();
        }),
    );
    // The pool answers once its worker reaches the request (no viewport: lane `other`).
    let r = rx.recv_timeout(Duration::from_secs(60)).expect("answered");
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    r
}

fn id_of(core: &AppCore, pack: &str, name: &str) -> String {
    let (_, cards) = all_cards(core);
    cards
        .into_iter()
        .find(|c| c.pack == pack && c.name == name)
        .unwrap_or_else(|| panic!("no {pack}/{name}"))
        .id
}

/// Needs WP-72A (renderers): view sizes are PNG for raster assets; 404 for any other asset.
#[test]
fn with_72a_thumb_view_sizes() {
    let fx = machine();
    analyze(&fx);
    let core = fx.start(real_hooks(&fx), Arc::new(Quiet));
    for name in ["icon", "anim", "plan", "level", "Red"] {
        let id = id_of(&core, "mx", name);
        for size in [1024, 2048] {
            let r = thumb(&core, &format!("/{id}/{size}"));
            assert_eq!(
                r.status(),
                200,
                "{name} {size}: {:?}",
                String::from_utf8_lossy(r.body())
            );
            assert_eq!(r.headers()[header::CONTENT_TYPE], "image/png", "{name}");
            assert!(r.body().starts_with(b"\x89PNG"), "{name}");
            // The 64 x 48 SVG and SWF stage are drawn at the view size (a placeholder would be
            // square): IHDR width and height.
            if matches!(name, "icon" | "anim") {
                let b = r.body();
                let w = u32::from_be_bytes(b[16..20].try_into().unwrap());
                let h = u32::from_be_bytes(b[20..24].try_into().unwrap());
                assert_eq!((w, h), (size, size * 3 / 4), "{name} {size}");
            }
            // Second time: from the cache, answered at once.
            let r2 = thumb(&core, &format!("/{id}/{size}"));
            assert_eq!(r2.body(), r.body(), "{name}");
        }
        // Thumbnail sizes stay WebP.
        let r = thumb(&core, &format!("/{id}/256"));
        assert_eq!(r.headers()[header::CONTENT_TYPE], "image/webp", "{name}");
    }
    for (pack, name) in [
        ("mx", "cube"),
        ("mx", "box"),
        ("mx", "tiles"),
        ("mx", "tex"),
        ("dungeon", "chest"),
    ] {
        let id = id_of(&core, pack, name);
        let r = thumb(&core, &format!("/{id}/1024"));
        assert_eq!(r.status(), 404, "{pack}/{name}");
    }
}

/// Runs on the stubs: a non-raster asset is 404 at a view size whatever the renderers do, and a
/// view size never snaps (1000 is a 512 thumbnail).
#[test]
fn view_sizes_are_404_for_non_raster_assets() {
    let fx = machine();
    let core = fx.start(real_hooks(&fx), Arc::new(Quiet));
    let chest = id_of(&core, "dungeon", "chest");
    let r = thumb(&core, &format!("/{chest}/1024"));
    assert_eq!(r.status(), 404);
    let wall = id_of(&core, "hd", "Wall");
    assert_eq!(thumb(&core, &format!("/{wall}/2048")).status(), 404);
    let r = thumb(&core, &format!("/{wall}/1000"));
    assert_eq!(r.status(), 200);
    assert_eq!(r.headers()[header::CONTENT_TYPE], "image/webp");
}

/// Needs WP-72A (analyzers for the facts the viewer reads, `asset_analyze::deps`).
#[test]
fn with_72a_asset_view_viewer_source() {
    let fx = machine();
    analyze(&fx);
    let core = fx.start(real_hooks(&fx), Arc::new(Quiet));
    let view = |name: &str| commands::get_asset_view(&core, &id_of(&core, "mx", name)).unwrap();

    // STL: a model, the STL itself through `pack`.
    let v = view("cube").viewer;
    assert_eq!(
        (v.kind.as_str(), v.format.as_deref()),
        ("model", Some("stl"))
    );
    assert_eq!(v.main.as_ref().unwrap().rel, "Mesh/cube.stl");
    assert_eq!(v.main.as_ref().unwrap().pack_path, "mx/Mesh/cube.stl");
    assert!(v.files.is_empty() && v.view.is_none());
    // 3DS: the model and its resolved texture (8.3 upper-case name -> the manifest file).
    let v = view("box").viewer;
    assert_eq!(
        (v.kind.as_str(), v.format.as_deref()),
        ("model", Some("3ds"))
    );
    assert_eq!(v.main.as_ref().unwrap().rel, "Mesh/box.3ds");
    let files: Vec<&str> = v.files.iter().map(|f| f.rel.as_str()).collect();
    assert_eq!(files, ["Mesh/tex.png"]);
    // TSX: a sheet of its resolved image with the Tiled grid.
    let v = view("tiles").viewer;
    assert_eq!(v.kind, "sheet");
    assert_eq!(v.main.as_ref().unwrap().rel, "Maps/tilesheet.png");
    let g = v.grid.as_ref().unwrap();
    assert_eq!(
        (g.tile_w, g.tile_h, g.cols, g.rows, g.margin, g.spacing),
        (8, 8, 2, 1, 0, 0)
    );
    assert_eq!((v.width, v.height), (Some(16), Some(8)));
    // Raster formats: no file through `pack`, a view with both sizes and a key version.
    let mut versions = Vec::new();
    for (name, size) in [
        ("icon", Some((64, 48))),
        ("anim", Some((64, 48))),
        ("level", Some((32, 32))),
        ("plan", None),
        ("Red", None),
    ] {
        let v = view(name).viewer;
        assert_eq!(v.kind, "raster", "{name}");
        assert!(v.main.is_none() && v.files.is_empty(), "{name}");
        assert_eq!(v.problem, None, "{name}");
        let rv = v.view.unwrap();
        assert_eq!(rv.sizes, [1024, 2048], "{name}");
        assert_eq!(rv.version.len(), 12, "{name}");
        assert!(rv.version.bytes().all(|b| b.is_ascii_hexdigit()));
        assert_eq!(rv.width.zip(rv.height), size, "{name}");
        versions.push(rv.version);
    }
    versions.sort();
    versions.dedup();
    assert_eq!(versions.len(), 5);
    // The MAT property table reads `analysis` (unitymat facts).
    let a = view("Red").analysis.unwrap();
    assert_eq!(a.reps[0].analyzer, "unitymat");
    // The JSON shape (camelCase, `view` only for raster).
    let j = serde_json::to_value(view("icon").viewer).unwrap();
    assert_eq!(j["view"]["sizes"], serde_json::json!([1024, 2048]));
    let j = serde_json::to_value(view("cube").viewer).unwrap();
    assert!(j.get("view").is_none());
}

/// An unresolved tileset image is `none` with a problem, never a raw TSX.
#[test]
fn tsx_without_image_is_none() {
    let fx = Fx::new();
    let src = fx.root.join("src/ts");
    write_files(
        &src,
        &[("Maps/lone.tsx".into(), formats::tsx("missing.png"))],
    );
    add_pack(&fx.cfg, "ts", &src, "1.0.0", 13);
    let core = fx.start(real_hooks(&fx), Arc::new(Quiet));
    let v = commands::get_asset_view(&core, &id_of(&core, "ts", "lone"))
        .unwrap()
        .viewer;
    assert_eq!(v.kind, "none");
    assert!(v.problem.unwrap().contains("tileset image"));
    assert!(v.main.is_none());
}

#[test]
fn hidden_formats_in_the_app() {
    let fx = machine();
    let core = fx.start(real_hooks(&fx), Arc::new(Quiet));
    // Default: meta, txt, url and xml (§19.25.8 item 3, §19.26.1).
    assert_eq!(
        commands::get_app_state(&core).unwrap().hidden_formats,
        ["meta", "txt", "url", "xml"]
    );
    let q = |formats: &[&str]| SearchQuery {
        query: String::new(),
        filters: FilterSpec {
            packs: vec!["hd".into()],
            formats: formats.iter().map(|s| (*s).to_owned()).collect(),
            ..Default::default()
        },
    };
    let rows = |q: &SearchQuery| decode(&commands::search(&core, q).unwrap()).1.len();
    assert_eq!(rows(&q(&[])), 1, "only the PNG");
    let fc = commands::facet_counts(&core, &q(&[])).unwrap();
    assert_eq!((fc.total, fc.hidden_excluded), (1, 2));
    assert_eq!(fc.hidden_formats, ["meta", "txt", "url", "xml"]);
    let fmt = fc.groups.iter().find(|g| g.name == "format").unwrap();
    let listed: Vec<(&str, u64)> = fmt
        .values
        .iter()
        .map(|v| (v.value.as_str(), v.count))
        .collect();
    assert_eq!(
        listed,
        [("png", 1), ("url", 1), ("xml", 1)],
        "hidden formats still listed"
    );
    // Choosing a hidden format shows its assets.
    assert_eq!(rows(&q(&["xml"])), 1);
    let fc = commands::facet_counts(&core, &q(&["xml"])).unwrap();
    assert_eq!((fc.total, fc.hidden_excluded), (1, 0));
    assert_eq!(fc.hidden_formats, ["meta", "txt", "url"]);

    // set_hidden_formats: normalized, written to config.toml with `catalog` kept, applied at once.
    let cfg_file = fx.data.join("config.toml");
    std::fs::write(&cfg_file, "assetarium = 1\ncatalog = '/elsewhere'\n").unwrap();
    let got =
        commands::set_hidden_formats(&core, &["XML".into(), "not valid".into(), "png".into()])
            .unwrap();
    assert_eq!(got, ["png", "xml"]);
    let text = std::fs::read_to_string(&cfg_file).unwrap();
    assert!(text.contains("catalog = '/elsewhere'"), "{text}");
    assert!(text.contains("hidden_formats"), "{text}");
    assert_eq!(
        commands::get_app_state(&core).unwrap().hidden_formats,
        ["png", "xml"]
    );
    assert_eq!(rows(&q(&[])), 1, "now only the URL");
    // Through dispatch, as the bridge calls it.
    let r = commands::dispatch(
        &core,
        "set_hidden_formats",
        &serde_json::json!({"formats": []}),
    );
    assert!(r.is_ok());
    assert!(commands::get_app_state(&core)
        .unwrap()
        .hidden_formats
        .is_empty());
    assert_eq!(rows(&q(&[])), 3);
    let fc = commands::facet_counts(&core, &q(&[])).unwrap();
    assert_eq!(fc.hidden_excluded, 0);
    assert!(fc.hidden_formats.is_empty());
    // A new core reads the file.
    commands::set_hidden_formats(&core, &["url".into()]).unwrap();
    drop(core);
    let core = fx.start(real_hooks(&fx), Arc::new(Quiet));
    assert_eq!(
        commands::get_app_state(&core).unwrap().hidden_formats,
        ["url"]
    );
    // list_taxonomy marks the hidden formats; formats are alphabetical.
    let t = commands::list_taxonomy(&core).unwrap();
    let names: Vec<&str> = t.formats.iter().map(|f| f.name.as_str()).collect();
    let mut sorted = names.clone();
    sorted.sort_by_key(|n| n.to_lowercase());
    assert_eq!(names, sorted);
    assert!(t.formats.iter().any(|f| f.name == "url" && f.hidden));
    assert!(t.formats.iter().any(|f| f.name == "xml" && !f.hidden));
    // The detail chips are alphabetical too (the chest has gltf and obj).
    let chest = commands::get_asset_view(&core, &id_of(&core, "dungeon", "chest")).unwrap();
    let mut chips = chest.formats.clone();
    chips.sort_by_key(|f| f.to_lowercase());
    assert_eq!(chest.formats, chips);
}
