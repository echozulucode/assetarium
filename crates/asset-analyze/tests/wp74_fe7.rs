//! WP-74A regressions for the FE-7 review (`docs/evidence/phase6/fe-7-review.md`): DXF INSERT
//! fan-out (H1), 3DS empty TriMesh chunks (H2), TMX `<data>` outside a map layer and the
//! open-element stack (L1, L2), SVG names cut inside a character, and `deps()` on hostile input.
//! The recipes themselves are in the pathological set (`examples/pathological/wp72.rs`).

use std::time::{Duration, Instant};

use asset_analyze::{analyze, deps, AnalysisEnvelope, AnalysisStatus, Limits};

#[allow(dead_code)]
#[path = "../examples/pathological/wp72.rs"]
mod hostile;

#[path = "fixtures/wp72/mod.rs"]
mod fx;

fn recipe(name: &str) -> Vec<u8> {
    let mut v = Vec::new();
    hostile::fe7_all(&mut v);
    v.into_iter()
        .find(|(n, _, _)| *n == name)
        .unwrap_or_else(|| panic!("no recipe {name}"))
        .1
}

/// Analyze on a 16 MiB-stack thread (as asset-catalog does); the envelope and the time taken.
fn timed(ext: &str, bytes: Vec<u8>) -> (AnalysisEnvelope, Duration) {
    let ext = ext.to_owned();
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(move || {
            let none = |_: &str| Err::<Vec<u8>, String>("not found".into());
            let t = Instant::now();
            let e = analyze(&ext, "x", &bytes, &none, &Limits::default()).unwrap();
            (e, t.elapsed())
        })
        .unwrap()
        .join()
        .expect("analyze must never panic outward")
}

fn chunk(id: u16, body: &[u8]) -> Vec<u8> {
    let mut c = id.to_le_bytes().to_vec();
    c.extend((body.len() as u32 + 6).to_le_bytes());
    c.extend(body);
    c
}

#[test]
fn dxf_insert_fanout_of_a_long_polyline_stops_on_the_work_budget() {
    let (e, took) = timed("dxf", recipe("fe7_h1a_insert_polyline.dxf"));
    assert!(took < Duration::from_secs(2), "{took:?}");
    assert_eq!(e.status, AnalysisStatus::Partial);
    assert_eq!(e.reason.as_deref(), Some("limit:work"));
    assert_eq!(e.facts["truncated"], true);
}

#[test]
fn dxf_insert_fanout_of_a_long_entity_body_costs_its_points_only() {
    // 10^5 visits of a LINE carrying 10^6 comment pairs: parsed once, so it completes.
    let (e, took) = timed("dxf", recipe("fe7_h1b_insert_comments.dxf"));
    assert!(took < Duration::from_secs(2), "{took:?}");
    assert_eq!(e.status, AnalysisStatus::Ok, "{:?}", e.reason);
    // 1 + 10 + ... + 10^5 INSERTs and 10^5 LINEs
    assert_eq!(e.facts["expandedEntities"], 211_111);
    // five levels of INSERTs at x = 0..9, then the LINE (0,0)-(1,1)
    assert_eq!(
        e.facts["extents"],
        serde_json::json!([[0.0, 0.0], [46.0, 1.0]])
    );
}

#[test]
fn dxf_angles_that_never_unwrap_do_not_hang() {
    let (e, took) = timed("dxf", recipe("fe7_arc_angle_1e300.dxf"));
    assert!(took < Duration::from_secs(1), "{took:?}");
    assert_eq!(e.status, AnalysisStatus::Ok);
    // the ARC and ELLIPSE are dropped, the LINE stays
    assert_eq!(
        e.facts["extents"],
        serde_json::json!([[0.0, 0.0], [1.0, 1.0]])
    );
}

#[test]
fn dxf_existing_limits_keep_their_reasons() {
    // INSERT bomb: still the entity cap, not the work budget.
    let (e, _) = timed("dxf", fx::dxf_insert_bomb(7, 10));
    assert_eq!(e.reason.as_deref(), Some("limit:entities"));
}

#[test]
fn tds_empty_trimesh_chunks_are_capped_before_allocating() {
    let (e, took) = timed("3ds", recipe("fe7_h2_empty_trimesh.3ds"));
    assert!(took < Duration::from_secs(1), "{took:?}");
    assert_ne!(e.status, AnalysisStatus::Ok);
    assert_eq!(e.reason.as_deref(), Some("limit:meshes"));
    assert!(!asset_analyze::tds::viewer_ok(&e));
}

#[test]
fn tds_empty_trimesh_chunks_change_no_facts() {
    // A cube, then the same object with 100 empty 0x4100 chunks before its mesh: the empty
    // chunks still count as meshes (as before), nothing else changes.
    let cube = fx::tds_cube(None, [1, 2, 3], false);
    let base = timed("3ds", cube.clone()).0;
    let at = cube
        .windows(2)
        .position(|w| w == [0x00, 0x41])
        .expect("the 0x4100 chunk");
    let mut padded = cube[..at].to_vec();
    for _ in 0..100 {
        padded.extend(chunk(0x4100, &[]));
    }
    padded.extend(&cube[at..]);
    // grow the three enclosing chunk lengths (main, editor, object) by 600
    for id in [0x4D4Du16, 0x3D3D, 0x4000] {
        let p = padded
            .windows(2)
            .position(|w| w == id.to_le_bytes())
            .unwrap();
        let l = u32::from_le_bytes(padded[p + 2..p + 6].try_into().unwrap()) + 600;
        padded[p + 2..p + 6].copy_from_slice(&l.to_le_bytes());
    }
    let e = timed("3ds", padded).0;
    assert_eq!(e.status, AnalysisStatus::Ok, "{:?}", e.reason);
    let mut want = base.facts.clone();
    want["meshes"] = serde_json::json!(101);
    assert_eq!(e.facts, want);
    assert!(asset_analyze::tds::viewer_ok(&base));
}

#[test]
fn tds_viewer_gate() {
    let ok = timed("3ds", fx::tds_cube(None, [1, 2, 3], false)).0;
    assert!(asset_analyze::tds::viewer_ok(&ok));
    let mut partial = ok.clone();
    partial.status = AnalysisStatus::Partial;
    assert!(!asset_analyze::tds::viewer_ok(&partial));
    let mut many = ok.clone();
    many.facts["meshes"] = serde_json::json!(asset_analyze::tds::VIEWER_MAX_MESHES + 1);
    assert!(!asset_analyze::tds::viewer_ok(&many));
    let mut big = ok.clone();
    big.facts["vertices"] = serde_json::json!(asset_analyze::tds::VIEWER_MAX_VERTICES + 1);
    assert!(!asset_analyze::tds::viewer_ok(&big));
    let mut other = ok;
    other.analyzer = "gltf".into();
    assert!(!asset_analyze::tds::viewer_ok(&other));
}

#[test]
fn tmx_data_outside_a_map_layer_is_ignored() {
    let b = recipe("fe7_l1_data_outside_layer.tmx");
    // `deps` has no catch_unwind of its own: it must not panic on any input.
    assert!(deps("tmx", &b, &Limits::default()).is_empty());
    let (e, _) = timed("tmx", b);
    assert_ne!(e.reason.as_deref(), Some("panic"));
    assert_eq!(e.status, AnalysisStatus::Ok);
}

#[test]
fn tmx_open_element_stack_is_bounded() {
    let (e, took) = timed("tmx", recipe("fe7_l2_open_4900000.tmx"));
    assert!(took < Duration::from_secs(2), "{took:?}");
    assert_eq!(e.status, AnalysisStatus::Partial);
    assert_eq!(e.reason.as_deref(), Some("limit:depth"));
}

#[test]
fn deps_never_panics_on_the_hostile_sets() {
    let l = Limits::default();
    for (name, bytes, _) in hostile::all() {
        let ext = name.rsplit('.').next().unwrap();
        let _ = deps(ext, &bytes, &l);
    }
}

#[test]
fn svg_names_cut_inside_a_character() {
    let (e, _) = timed("svg", recipe("fe7_svg_split_chars.svg"));
    assert_ne!(e.reason.as_deref(), Some("panic"));
    assert_eq!(e.status, AnalysisStatus::Ok);
    // `data\u{e9}x` is not a data: URI
    assert_eq!(e.facts["images"]["dataUri"], 0);
    assert_eq!(e.facts["images"]["external"], 1);
}
