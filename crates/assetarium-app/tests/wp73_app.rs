//! WP-73 in the app (contract v5 §19.25.8): a card's `thumbVersion` is the render key's 12-hex
//! version for every card with a known key (item 4), the 3DS viewer gets a texture named by a
//! DOS 8.3 alias (item 1), and `.meta` is hidden by default (item 3). Synthetic packs only.

#[path = "fixtures/wp61/common.rs"]
mod common;
#[path = "../../asset-catalog/tests/fixtures/wp72/formats.rs"]
mod formats;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;

use asset_catalog::update::apply::{self, ApplyRequest};
use asset_catalog::update::report::ReportKind;
use asset_catalog::update::stage::{self, ReleaseInput, StageEnv, StageOutcome, StageRequest};
use asset_core::clock::FixedClock;
use asset_core::id::IdMinter;
use assetarium_app::commands::{self, Hooks};
use assetarium_app::protocol::{serve_thumb, IMMUTABLE};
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
    let r = rx.recv_timeout(Duration::from_secs(60)).expect("answered");
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    r
}

fn is_version(v: &str) -> bool {
    v.len() == 12 && v.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Release 2.0.0 of the dungeon pack with the tile sheet and the chest's glTF texture changed
/// (same paths, new bytes) and everything else as it was.
fn update_with_changed_files(fx: &Fx) {
    let v2 = fx.root.join("src/v2");
    let files: Vec<(String, Vec<u8>)> = files()
        .into_iter()
        .map(|(p, b)| {
            if p.ends_with("tiles_16x16.png") {
                (p, png("tiles-v2"))
            } else if p.ends_with("chest_tex.png") {
                (p, png("chest_tex-v2"))
            } else {
                (p, b)
            }
        })
        .collect();
    write_files(&v2, &files);
    let clock = FixedClock(CLOCK.into());
    let mut minter = IdMinter::seeded(99);
    let out = stage::stage_update(
        &fx.cfg,
        StageRequest {
            pack: PACK.parse().unwrap(),
            version: "2.0.0".parse().unwrap(),
            seq: None,
            input: ReleaseInput::Folder {
                dir: v2,
                budget: None,
                rescan: false,
            },
        },
        StageEnv {
            clock: &clock,
            minter: &mut minter,
        },
    )
    .unwrap();
    let staged = match out {
        StageOutcome::Staged(s) => s,
        StageOutcome::Incomplete(p) => panic!("incomplete: {p:?}"),
    };
    let r = apply::apply(
        &fx.cfg,
        &ApplyRequest {
            pack: PACK.parse().unwrap(),
            report: staged.dir.join(stage::STAGED_REPORT),
            accept_tombstones: vec![],
            relink: false,
            kind: ReportKind::Update,
        },
    )
    .unwrap();
    assert!(r.applied);
}

#[test]
fn every_card_carries_the_render_key_version_before_any_thumbnail() {
    let fx = Fx::new();
    let vec_src = fx.root.join("src/vec");
    write_files(&vec_src, &[("Vector/icon.svg".into(), formats::svg())]);
    add_pack(&fx.cfg, "vec", &vec_src, "1.0.0", 21);
    let core = fx.start(real_hooks(&fx), Arc::new(Quiet));

    // No thumbnail has been served: every card still has its version, except an FBX-only one
    // (contract v5 §19.26.12: its key covers its textures, so it is pending until its FBX row
    // exists or its first thumbnail is served).
    let (_, cards) = all_cards(&core);
    assert!(cards.len() >= 10, "{}", cards.len());
    for c in &cards {
        assert_eq!(
            is_version(&c.thumb_version),
            !fbx_only(c),
            "{}: {:?}",
            c.name,
            c.thumb_version
        );
    }
    let by_name = |cards: &[assetarium_app::dto::AssetCard], n: &str| {
        cards
            .iter()
            .find(|c| c.name.to_lowercase().contains(n))
            .unwrap_or_else(|| panic!("no {n}"))
            .clone()
    };
    // The same value as the raster viewer's `view.version` for the same key.
    let icon = by_name(&cards, "icon");
    let view = commands::get_asset_view(&core, &icon.id).unwrap();
    assert_eq!(view.viewer.view.unwrap().version, icon.thumb_version);
    // And the `v` the protocol serves immutably once the thumbnail exists.
    let tiles = by_name(&cards, "tiles");
    let r = thumb(&core, &format!("/{}/128", tiles.id));
    assert_eq!(r.status(), 200);
    let r = thumb(
        &core,
        &format!("/{}/128?v={}", tiles.id, tiles.thumb_version),
    );
    assert_eq!(r.headers()[header::CACHE_CONTROL], IMMUTABLE);
    assert_eq!(
        by_name(&all_cards(&core).1, "tiles").thumb_version,
        tiles.thumb_version
    );

    // A changed file changes the version (the asset keeps its ID); a companion counts too.
    let chest = by_name(&cards, "chest");
    let crate0 = by_name(&cards, "crate_00");
    update_with_changed_files(&fx);
    assert!(core.refresh_now().unwrap(), "the generation moved");
    let (_, after) = all_cards(&core);
    for c in &after {
        if c.status == "active" && !fbx_only(c) {
            assert!(
                is_version(&c.thumb_version),
                "{}: {:?}",
                c.name,
                c.thumb_version
            );
        }
    }
    let tiles2 = by_name(&after, "tiles");
    assert_eq!(tiles2.id, tiles.id);
    assert_ne!(tiles2.thumb_version, tiles.thumb_version, "the PNG changed");
    let chest2 = by_name(&after, "chest");
    assert_eq!(chest2.id, chest.id);
    assert_ne!(
        chest2.thumb_version, chest.thumb_version,
        "its texture changed"
    );
    assert_eq!(
        by_name(&after, "crate_00").thumb_version,
        crate0.thumb_version,
        "an unchanged asset keeps its version"
    );
}

/// An FBX-only model (contract v5 §19.26.2).
fn fbx_only(c: &assetarium_app::dto::AssetCard) -> bool {
    !c.formats.is_empty() && c.formats.iter().all(|f| f.starts_with("fbx"))
}

#[test]
fn tds_viewer_lists_the_short_name_texture() {
    let fx = Fx::new();
    let src = fx.root.join("src/tx");
    write_files(
        &src,
        &[
            ("Mesh/barrel.3ds".into(), formats::tds("BARREL~1.PNG")),
            (
                "Mesh/barrel_diffuse.png".into(),
                formats::flat(8, 8, [200, 20, 20, 255]),
            ),
            (
                "Other/barrel_far.png".into(),
                formats::flat(8, 8, [1, 1, 1, 255]),
            ),
        ],
    );
    add_pack(&fx.cfg, "tx", &src, "1.0.0", 22);
    let core = fx.start(real_hooks(&fx), Arc::new(Quiet));
    let (_, cards) = all_cards(&core);
    let model = cards
        .iter()
        .find(|c| c.pack == "tx" && c.formats.iter().any(|f| f == "3ds"))
        .unwrap();
    // FE-7 H2: before `analyze` the WebView gets no 3D viewer for a 3DS (its bytes are not
    // known to be within limits): the thumbnail, with a note.
    let v = commands::get_asset_view(&core, &model.id).unwrap().viewer;
    assert_eq!(v.kind, "none");
    assert!(
        v.problem
            .as_deref()
            .is_some_and(|p| p.contains("thumbnail")),
        "{:?}",
        v.problem
    );
    // The 3DS card's version: its key covers the texture, which needs a read before
    // `analyze`, so the card has no version until the key is known; here from its first
    // thumbnail (after `analyze`, from the catalog and cache alone).
    assert_eq!(model.thumb_version, "", "key not known without reading");
    let r = thumb(&core, &format!("/{}/128", model.id));
    assert_eq!(r.status(), 200);
    let c = all_cards(&core)
        .1
        .into_iter()
        .find(|c| c.id == model.id)
        .unwrap();
    assert!(is_version(&c.thumb_version), "{:?}", c.thumb_version);
    // After `analyze`, a new core knows it from the catalog and cache alone: the same value.
    drop(core);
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
    let core = fx.start(real_hooks(&fx), Arc::new(Quiet));
    let fresh = all_cards(&core)
        .1
        .into_iter()
        .find(|x| x.id == model.id)
        .unwrap();
    assert_eq!(fresh.thumb_version, c.thumb_version);
    // After `analyze` the 3DS is within limits: the 3D viewer, with its texture files.
    let v = commands::get_asset_view(&core, &model.id).unwrap().viewer;
    assert_eq!(
        (v.kind.as_str(), v.format.as_deref()),
        ("model", Some("3ds"))
    );
    let files: Vec<(&str, &str)> = v
        .files
        .iter()
        .map(|f| (f.rel.as_str(), f.pack_path.as_str()))
        .collect();
    assert_eq!(
        files,
        [
            ("Mesh/barrel_diffuse.png", "tx/Mesh/barrel_diffuse.png"),
            // The name as the 3DS asks for it, served from the resolved file only.
            ("Mesh/BARREL~1.PNG", "tx/Mesh/barrel_diffuse.png"),
        ]
    );
}

#[test]
fn meta_is_hidden_by_default_in_the_app() {
    let fx = Fx::new();
    assert_eq!(
        commands::get_app_state(&fx.start(real_hooks(&fx), Arc::new(Quiet)))
            .unwrap()
            .hidden_formats,
        ["meta", "txt", "url", "xml"],
        "§19.25.8 item 3, §19.26.1"
    );
}
