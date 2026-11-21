//! WP-45 (FE-4 L2, M3): the renderer reads references the way `asset_core::refs` and the
//! analyzers do, and bounds what a hostile OBJ or glTF can make it do.
mod common;

use asset_render::model::{render_gltf_report, render_obj_report, ModelOptions};
use asset_render::RenderError;
use common::*;
use std::cell::RefCell;

fn gltf_with_image(image_uri: &str) -> (String, Vec<u8>) {
    let m = quad(false);
    let bin = bin_of(&m);
    let json = gltf_json(
        &m,
        bin.len(),
        &GltfOpts {
            image_uri: Some(image_uri),
            ..Default::default()
        },
    );
    (json, bin)
}

/// Fetch names asked for, in order; `mesh.bin` answers with the buffer, anything else fails.
fn run(json: &str, bin: &[u8], source: Option<&str>) -> Vec<String> {
    let log = RefCell::new(Vec::new());
    let fetch = |n: &str| {
        log.borrow_mut().push(n.to_owned());
        if n == "mesh.bin" {
            Ok(bin.to_vec())
        } else {
            Err("not in the manifest".to_owned())
        }
    };
    let opts = ModelOptions {
        source: source.map(str::to_owned),
        ..Default::default()
    };
    let _ = render_gltf_report(json.as_bytes(), &fetch, &opts);
    log.into_inner()
}

#[test]
fn parent_reference_inside_the_pack_follows_the_source_folder() {
    let (json, bin) = gltf_with_image("../Textures/t.png");
    // From Models/m.gltf, `..` stays inside the pack: it reaches fetch, like the analyzer's.
    let got = run(&json, &bin, Some("Models/m.gltf"));
    assert_eq!(got, vec!["mesh.bin", "../Textures/t.png"]);
    // From the pack root, the same text leaves the pack: refused before fetch.
    let got = run(&json, &bin, None);
    assert_eq!(got, vec!["mesh.bin"]);
    let got = run(&json, &bin, Some("m.gltf"));
    assert_eq!(got, vec!["mesh.bin"]);
}

#[test]
fn gltf_uris_lose_query_and_fragment_and_decode_once() {
    for (uri, want) in [
        ("t.png?v=2", "t.png"),
        ("t.png#frag", "t.png"),
        ("my%20tex.png", "my tex.png"),
        ("a%2Fb.png", "a/b.png"),
        // one decode only: `%2541` is `%41`, not `A`
        ("p%2541.png", "p%41.png"),
    ] {
        let (json, bin) = gltf_with_image(uri);
        let got = run(&json, &bin, Some("m.gltf"));
        assert_eq!(got, vec!["mesh.bin".to_owned(), want.to_owned()], "{uri}");
    }
}

#[test]
fn obj_names_are_literal() {
    let obj = "mtllib my%20lib.mtl\nv 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";
    let log = RefCell::new(Vec::new());
    let fetch = |n: &str| {
        log.borrow_mut().push(n.to_owned());
        Err("not in the manifest".to_owned())
    };
    let _ = render_obj_report(obj.as_bytes(), &fetch, &ModelOptions::default()).unwrap();
    assert_eq!(*log.borrow(), vec!["my%20lib.mtl".to_owned()]);
}

#[test]
fn obj_mtllib_groups_and_warnings_are_bounded() {
    // 100 mtllib lines: the analyzer reads 16, so does the renderer.
    let mut obj = String::new();
    for i in 0..100 {
        obj.push_str(&format!("mtllib lib{i}.mtl\n"));
    }
    obj.push_str("v 0 0 0\nv 1 0 0\nv 0 1 0\n");
    // two names alternating 10 000 times: two groups, not 10 000
    for i in 0..10_000 {
        obj.push_str(&format!("usemtl m{}\nf 1 2 3\n", i % 2));
    }
    let calls = RefCell::new(0u32);
    let fetch = |_: &str| {
        *calls.borrow_mut() += 1;
        Err("not in the manifest".to_owned())
    };
    // One triangle drawn 10,000 times is FE-8 H2's fill pattern: at 256 px it meets the fill
    // budget (WP-77A), so it is drawn at 16 px; the fetches and warnings do not depend on size.
    let small = ModelOptions {
        size: 16,
        ..ModelOptions::default()
    };
    let (r, warnings) = render_obj_report(obj.as_bytes(), &fetch, &small).unwrap();
    assert!(r.coverage() > 0.0);
    assert_eq!(*calls.borrow(), 16);
    assert!(warnings.len() <= 33, "{}", warnings.len());

    // 5000 distinct materials: refused with a limit, not 5000 groups
    let mut many = String::from("v 0 0 0\nv 1 0 0\nv 0 1 0\n");
    for i in 0..5_000 {
        many.push_str(&format!("usemtl d{i}\nf 1 2 3\n"));
    }
    assert!(matches!(
        render_obj_report(many.as_bytes(), &no_fetch, &ModelOptions::default()),
        Err(RenderError::Limit(_))
    ));
}

#[test]
fn fetch_calls_are_capped() {
    // 4096 materials (the group limit), each with its own texture: one MTL fetch plus 4096
    // texture fetches would be 4097; the renderer stops at 4096 whatever the file lists.
    let mut obj = String::from("mtllib all.mtl\nv 0 0 0\nv 1 0 0\nv 0 1 0\n");
    let mut mtl = String::new();
    for i in 0..4096 {
        obj.push_str(&format!("usemtl t{i}\nf 1 2 3\n"));
        mtl.push_str(&format!("newmtl t{i}\nmap_Kd tex{i}.png\n"));
    }
    let calls = RefCell::new(0u32);
    let fetch = |n: &str| {
        *calls.borrow_mut() += 1;
        if n == "all.mtl" {
            Ok(mtl.clone().into_bytes())
        } else {
            Err("not in the manifest".to_owned())
        }
    };
    // 16 px: one triangle drawn 4,096 times meets the WP-77A fill budget at 256 px.
    let small = ModelOptions {
        size: 16,
        ..ModelOptions::default()
    };
    let (r, w) = render_obj_report(obj.as_bytes(), &fetch, &small).unwrap();
    assert!(r.coverage() > 0.0);
    assert_eq!(*calls.borrow(), 4096);
    assert!(w.len() <= 33, "{}", w.len());
}
