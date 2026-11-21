//! WP-76C2 acceptance, app side (contract v5 §19.26.2, §19.26.3, §19.26.5, §19.26.8, §19.26.9):
//! viewer sources (`.blend` raster, SWF timeline, TMX `map_rect`, OBJ alias entries), the
//! `thumb` protocol's `f` frames, the dev bridge passing `f` through, and the cards of FBX-only
//! assets. Generated files only (`asset-catalog/tests/wp76_preview_support`).

#[path = "fixtures/wp61/common.rs"]
mod common;
#[path = "../../asset-catalog/tests/wp76_preview_support/mod.rs"]
mod w;

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::{mpsc, Arc};
use std::time::Duration;

use assetarium_app::bridge::{bind, BridgeOptions};
use assetarium_app::commands::{self, Hooks};
use assetarium_app::dto::{AssetCard, ViewerSource};
use assetarium_app::protocol::{parse_thumb_request, serve_thumb, IMMUTABLE};
use assetarium_app::AppCore;
use common::*;
use http::{header, Request, Response};

/// The real `PreviewService` and analysis (no fakes).
fn real_hooks(fx: &Fx) -> Hooks {
    Hooks {
        thumbs: None,
        analysis: None,
        ..fx.hooks(Arc::new(FakeThumbs::default()))
    }
}

fn thumb(core: &AppCore, path: &str) -> Response<Vec<u8>> {
    let (tx, rx) = mpsc::channel();
    let req = Request::builder()
        .method("GET")
        .uri(format!("http://thumb.localhost{path}"))
        .body(vec![])
        .unwrap();
    serve_thumb(core, req, Box::new(move |r| tx.send(r).unwrap()));
    rx.recv_timeout(Duration::from_secs(60)).expect("answered")
}

fn analyze(fx: &Fx) {
    let a = asset_catalog::analysis::analyze(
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
    assert!(a.complete);
}

fn files() -> Vec<(String, Vec<u8>)> {
    let mut v: Vec<(String, Vec<u8>)> = vec![
        (
            "Source/kit.blend".into(),
            w::blend(Some((128, 68, &w::corners(128, 68)))),
        ),
        ("Source/plain.blend".into(), w::blend(None)),
        ("Anim/walk.swf".into(), w::swf_frames(10)),
        ("Anim/still.swf".into(), w::swf_frames(1)),
        ("Maps/iso.tmx".into(), w::tmx_isometric()),
        ("Maps/tiles.tsx".into(), w::tsx_iso()),
        ("Maps/tiles.png".into(), w::flat(64, 32, [90, 160, 90, 255])),
        (
            "Fbx/crate.fbx".into(),
            w::fbx_quad(Some("../Textures/quad.png")),
        ),
        (
            "Textures/quad.png".into(),
            w::flat(8, 8, [230, 20, 20, 255]),
        ),
    ];
    v.extend(w::obj_short("Obj"));
    v
}

fn setup() -> Fx {
    let fx = Fx::new();
    let src = fx.root.join("src/wv");
    write_files(&src, &files());
    add_pack(&fx.cfg, "wv", &src, "1.0.0", 31);
    fx
}

fn cards(core: &AppCore) -> Vec<AssetCard> {
    all_cards(core)
        .1
        .into_iter()
        .filter(|c| c.pack == "wv")
        .collect()
}

fn named(cards: &[AssetCard], name: &str, format: &str) -> AssetCard {
    cards
        .iter()
        .find(|c| c.name == name && c.formats.iter().any(|f| f == format))
        .unwrap_or_else(|| panic!("no {name} ({format})"))
        .clone()
}

fn viewer(core: &AppCore, id: &str) -> ViewerSource {
    commands::get_asset_view(core, id).unwrap().viewer
}

/// `asset_view_viewer_source`: blend raster at `[1024]` with the thumbnail size (none with a
/// problem when the row has no thumbnail); SWF `timeline` for N >= 2 only; TMX width and height
/// from `map_rect`; OBJ alias entries.
#[test]
fn asset_view_viewer_source() {
    let fx = setup();
    let core = fx.start(real_hooks(&fx), Arc::new(Quiet));
    let c = cards(&core);
    let (kit, plain) = (named(&c, "kit", "blend"), named(&c, "plain", "blend"));
    let (walk, still) = (named(&c, "walk", "swf"), named(&c, "still", "swf"));
    let iso = named(&c, "iso", "tmx");
    let obj = named(&c, "crate", "obj");

    // Before `analyze`: the blend raster without a size; the SWF timeline from the file.
    let v = viewer(&core, &kit.id);
    assert_eq!(v.kind, "raster", "{v:?}");
    let view = v.view.unwrap();
    assert_eq!(view.sizes, vec![1024]);
    assert_eq!((view.width, view.height), (None, None));
    assert_eq!(
        view.version, kit.thumb_version,
        "the card's version is the view's"
    );
    assert_eq!(viewer(&core, &plain.id).kind, "raster", "no row yet");
    let t = viewer(&core, &walk.id).view.unwrap().timeline.unwrap();
    assert_eq!((t.frames, t.frame_rate), (10, 24.0));
    assert_eq!(t.sample, (1..=10).collect::<Vec<_>>());
    assert_eq!(t.sizes, vec![512, 1024]);
    let sv = viewer(&core, &still.id).view.unwrap();
    assert!(sv.timeline.is_none(), "N = 1: no scrubber");
    assert_eq!(sv.sizes, vec![1024, 2048]);
    // OBJ: the companions, plus the 8.3 alias entry (served from the resolved file).
    let v = viewer(&core, &obj.id);
    assert_eq!(v.kind, "model");
    let alias = v
        .files
        .iter()
        .find(|f| f.alias.is_some())
        .unwrap_or_else(|| panic!("{:?}", v.files));
    assert_eq!(alias.alias.as_deref(), Some("obj/woodte~1.png"));
    assert_eq!(alias.rel, "Obj/wood texture.png");
    assert_eq!(alias.pack_path, "wv/Obj/wood%20texture.png");
    assert_eq!(v.files.iter().filter(|f| f.alias.is_some()).count(), 1);
    // FBX keeps the 3D viewer (FBXLoader).
    let fbx = named(&c, "crate", "fbx");
    let v = viewer(&core, &fbx.id);
    assert_eq!(
        (v.kind.as_str(), v.format.as_deref()),
        ("model", Some("fbx"))
    );
    drop(core);

    // After `analyze`.
    analyze(&fx);
    let core = fx.start(real_hooks(&fx), Arc::new(Quiet));
    let view = viewer(&core, &kit.id).view.unwrap();
    assert_eq!(
        (view.sizes, view.width, view.height),
        (vec![1024], Some(128), Some(68))
    );
    let v = viewer(&core, &plain.id);
    assert_eq!(
        (v.kind.as_str(), v.problem.as_deref()),
        ("none", Some("no embedded thumbnail"))
    );
    let t = viewer(&core, &walk.id).view.unwrap().timeline.unwrap();
    assert_eq!((t.frames, t.sample.len()), (10, 10));
    assert!(viewer(&core, &still.id).view.unwrap().timeline.is_none());
    let tv = viewer(&core, &iso.id).view.unwrap();
    assert_eq!((tv.width, tv.height), (Some(160), Some(80)), "map_rect");
}

/// The `thumb` protocol with `f`: 512 and 1024 only, never snapped (400), 404 outside the
/// sample or for any other asset; PNG; pinned only with the view's version.
#[test]
fn protocol_frames() {
    let fx = setup();
    let core = fx.start(real_hooks(&fx), Arc::new(Quiet));
    let c = cards(&core);
    let walk = named(&c, "walk", "swf");
    let version = viewer(&core, &walk.id).view.unwrap().version;
    assert_eq!(version, walk.thumb_version);
    for size in [512, 1024] {
        let r = thumb(&core, &format!("/{}/{size}?f=7&v={version}", walk.id));
        assert_eq!(
            r.status(),
            200,
            "{size}: {:?}",
            String::from_utf8_lossy(r.body())
        );
        assert_eq!(r.headers()[header::CONTENT_TYPE], "image/png");
        assert_eq!(r.headers()[header::CACHE_CONTROL], IMMUTABLE);
        let w = u32::from_be_bytes(r.body()[16..20].try_into().unwrap());
        assert_eq!(w, size);
        // Again: from the cache, the same bytes.
        let again = thumb(&core, &format!("/{}/{size}?f=7&v={version}", walk.id));
        assert_eq!(again.body(), r.body());
    }
    let r = thumb(&core, &format!("/{}/512?f=2", walk.id));
    assert_eq!(r.status(), 200);
    assert_eq!(r.headers()[header::CACHE_CONTROL], "no-cache", "no token");
    for size in [256, 2048, 1000] {
        let r = thumb(&core, &format!("/{}/{size}?f=2&v={version}", walk.id));
        assert_eq!(r.status(), 400, "{size}");
    }
    for f in [0, 11, 65535] {
        assert_eq!(
            thumb(&core, &format!("/{}/512?f={f}", walk.id)).status(),
            404,
            "{f}"
        );
    }
    for (name, format) in [("still", "swf"), ("kit", "blend"), ("quad", "png")] {
        let id = named(&c, name, format).id;
        assert_eq!(
            thumb(&core, &format!("/{id}/512?f=1")).status(),
            404,
            "{name}"
        );
    }
    // Without `f` nothing changed: the thumbnail and the view.
    assert_eq!(thumb(&core, &format!("/{}/128", walk.id)).status(), 200);
    assert_eq!(thumb(&core, &format!("/{}/1024", walk.id)).status(), 200);
    assert_eq!(
        parse_thumb_request(&format!("/{}/1000", walk.id), Some("f=1")),
        None
    );
}

/// FBX-only cards (§19.26.9): pending (empty) before `analyze` until a thumbnail is served
/// (its token), then known from the catalog and the cache; the thumbnail is a render.
#[test]
fn fbx_cards() {
    let fx = setup();
    let core = fx.start(real_hooks(&fx), Arc::new(Quiet));
    let fbx = named(&cards(&core), "crate", "fbx");
    assert_eq!(fbx.thumb_version, "", "pending: the key needs a read");
    let r = thumb(&core, &format!("/{}/128", fbx.id));
    assert_eq!(r.status(), 200);
    assert_eq!(r.headers()[header::CACHE_CONTROL], "no-cache");
    let again = named(&cards(&core), "crate", "fbx");
    assert_eq!(again.thumb_version.len(), 12, "the served token");
    drop(core);
    analyze(&fx);
    let core = fx.start(real_hooks(&fx), Arc::new(Quiet));
    let fresh = named(&cards(&core), "crate", "fbx");
    assert_eq!(fresh.thumb_version, again.thumb_version);
    let r = thumb(&core, &format!("/{}/128?v={}", fbx.id, fresh.thumb_version));
    assert_eq!(r.headers()[header::CACHE_CONTROL], IMMUTABLE, "a render");
    // `.blend` cards are known from the snapshot from the start.
    let kit = named(&cards(&core), "kit", "blend");
    assert_eq!(kit.thumb_version.len(), 12);
}

// ------------------------------------------------------------------ bridge

const ORIGIN: &str = "http://localhost:1420";

fn get(addr: SocketAddr, path: &str) -> (u16, String, Vec<u8>) {
    let mut s = TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(60))).unwrap();
    let req = format!(
        "GET {path} HTTP/1.1\r\nConnection: close\r\nHost: {addr}\r\nOrigin: {ORIGIN}\r\n\r\n"
    );
    s.write_all(req.as_bytes()).unwrap();
    let mut raw = Vec::new();
    s.read_to_end(&mut raw).unwrap();
    let split = raw.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    let head = String::from_utf8_lossy(&raw[..split]).into_owned();
    let status = head.split(' ').nth(1).unwrap().parse().unwrap();
    let ctype = head
        .split("\r\n")
        .filter_map(|l| l.split_once(": "))
        .find(|(k, _)| k.eq_ignore_ascii_case("content-type"))
        .map(|(_, v)| v.to_owned())
        .unwrap_or_default();
    (status, ctype, raw[split + 4..].to_vec())
}

/// The dev bridge passes `f` through to the `thumb` protocol.
#[test]
fn bridge_passes_frames_through() {
    let fx = setup();
    let core = fx.start(
        Hooks {
            platform: Some("bridge".into()),
            ..real_hooks(&fx)
        },
        Arc::new(Quiet),
    );
    let walk = named(&cards(&core), "walk", "swf");
    let bridge = bind(
        core.clone(),
        &BridgeOptions {
            addr: "127.0.0.1:0".into(),
            allow_origin: ORIGIN.into(),
            allow_writes: false,
        },
    )
    .unwrap();
    let addr = bridge.local_addr();
    let stop = bridge.stopper();
    let th = std::thread::spawn(move || bridge.run());
    let (status, ctype, body) = get(addr, &format!("/thumb/{}/512?f=3", walk.id));
    assert_eq!((status, ctype.as_str()), (200, "image/png"));
    assert_eq!(&body[1..4], b"PNG");
    assert_eq!(get(addr, &format!("/thumb/{}/256?f=3", walk.id)).0, 400);
    assert_eq!(get(addr, &format!("/thumb/{}/512?f=12", walk.id)).0, 404);
    stop.stop();
    th.join().unwrap();
}
