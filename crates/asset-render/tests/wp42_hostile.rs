//! Deterministic hostile inputs for every format `asset-render` parses (invariant: one bad file
//! never fails a batch or kills the process; names inside files are data).
mod common;

use asset_render::model::{render_gltf, render_gltf_report, render_obj, ModelOptions};
use asset_render::{image2d, RenderError};
use common::*;
use std::cell::RefCell;

fn opts() -> ModelOptions {
    ModelOptions::default()
}

fn garbage(n: usize, seed: u32) -> Vec<u8> {
    let mut s = seed.max(1);
    (0..n)
        .map(|_| {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            (s >> 8) as u8
        })
        .collect()
}

#[test]
fn garbage_never_panics() {
    for seed in 1..40 {
        for n in [0usize, 1, 7, 64, 3000] {
            let g = garbage(n, seed);
            assert!(render_gltf(&g, &no_fetch, &opts()).is_err());
            let _ = render_obj(&g, &no_fetch, &opts());
            assert!(image2d::thumb_image(&g, "png", 128, 1 << 24).is_err());
            let _ = asset_render::font_sample::render_font_sample(&g, 128);
        }
    }
    // truncated GLB: header claims more than is there
    let m = unit_cube();
    let bin = bin_of(&m);
    let json = gltf_json(
        &m,
        bin.len(),
        &GltfOpts {
            buffer_uri: None,
            ..Default::default()
        },
    );
    let g = glb(&json, &bin);
    for cut in [4, 12, 20, g.len() / 2, g.len() - 1] {
        assert!(
            render_gltf(&g[..cut], &no_fetch, &opts()).is_err(),
            "cut {cut}"
        );
    }
    // truncated buffer: accessors run past the end
    let short = &bin[..bin.len() / 2];
    let json = gltf_json(&m, bin.len(), &GltfOpts::default());
    let fetch = |_: &str| Ok(short.to_vec());
    assert!(render_gltf(json.as_bytes(), &fetch, &opts()).is_err());
}

#[test]
fn parent_and_absolute_references_are_never_fetched() {
    let m = quad(false);
    for uri in [
        "../secret.bin",
        "a/../../secret.bin",
        "/etc/passwd",
        "\\\\server\\share\\x.bin",
        "C:/x.bin",
        "file:///etc/passwd",
        "%2e%2e/secret.bin",
    ] {
        let bin = bin_of(&m);
        let json = gltf_json(
            &m,
            bin.len(),
            &GltfOpts {
                buffer_uri: Some(uri),
                ..Default::default()
            },
        );
        let log = RefCell::new(vec![]);
        let fetch = |n: &str| {
            log.borrow_mut().push(n.to_string());
            Ok(bin.clone())
        };
        assert!(
            matches!(
                render_gltf(json.as_bytes(), &fetch, &opts()),
                Err(RenderError::Malformed(_))
            ),
            "{uri}"
        );
        assert!(
            log.borrow().is_empty(),
            "{uri} reached fetch: {:?}",
            log.borrow()
        );
    }
    // a hostile texture reference is skipped with a warning, the render still succeeds
    let bin = bin_of(&m);
    let json = gltf_json(
        &m,
        bin.len(),
        &GltfOpts {
            image_uri: Some("../../x.png"),
            ..Default::default()
        },
    );
    let log = RefCell::new(vec![]);
    let fetch = |n: &str| {
        log.borrow_mut().push(n.to_string());
        Ok(bin.clone())
    };
    let (r, w) = render_gltf_report(json.as_bytes(), &fetch, &opts()).unwrap();
    assert!(r.coverage() > 0.05 && w.len() == 1);
    assert_eq!(*log.borrow(), vec!["mesh.bin".to_string()]);
    // OBJ: mtllib with a parent reference is refused, the model renders grey
    let obj = "mtllib ../../m.mtl\nv 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";
    let fetch = |n: &str| -> Result<Vec<u8>, String> { panic!("fetched {n}") };
    assert!(render_obj(obj.as_bytes(), &fetch, &opts()).is_ok());
}

#[test]
fn node_cycles_and_deep_chains_are_bounded() {
    let m = unit_cube();
    let json = gltf_data_uri(&m, &GltfOpts::default());
    // node 0 lists itself as a child: a cycle
    let cyc = json.replace(
        r#""nodes":[{"mesh":0}]"#,
        r#""nodes":[{"mesh":0,"children":[0]}]"#,
    );
    assert_ne!(cyc, json);
    assert!(matches!(
        render_gltf(cyc.as_bytes(), &no_fetch, &opts()),
        Err(RenderError::Limit(_))
    ));
    // exponential fan-out through shared children: bounded by node visits or elements
    let mut nodes = String::from(r#"{"mesh":0,"children":[1,1]}"#);
    for i in 1..40 {
        nodes.push_str(&format!(r#",{{"children":[{n},{n}]}}"#, n = i + 1));
    }
    nodes.push_str(r#",{"mesh":0}"#);
    let fan = json.replace(r#""nodes":[{"mesh":0}]"#, &format!(r#""nodes":[{nodes}]"#));
    assert!(matches!(
        render_gltf(fan.as_bytes(), &no_fetch, &opts()),
        Err(RenderError::Limit(_))
    ));
}

#[test]
fn bad_indices_and_counts() {
    let mut m = unit_cube();
    m.idx[0] = 60; // out of range
    let json = gltf_data_uri(&m, &GltfOpts::default());
    assert!(matches!(
        render_gltf(json.as_bytes(), &no_fetch, &opts()),
        Err(RenderError::Malformed(_))
    ));
    // NaN positions
    let mut m = unit_cube();
    m.pos[3][1] = f32::NAN;
    let json = gltf_data_uri(&m, &GltfOpts::default());
    assert!(render_gltf(json.as_bytes(), &no_fetch, &opts()).is_err());
    // OBJ: out-of-range and absurd values
    for obj in [
        "v 0 0 0\nf 1 2 3\n",
        "v 0 0 0\nv 1 0 0\nv 0 1 0\nf -9 2 3\n",
        "v nan 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n",
        "v 1e39 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n",
        "f 1\nf 1 1 1\n",
    ] {
        assert!(
            render_obj(obj.as_bytes(), &no_fetch, &opts()).is_err(),
            "{obj:?}"
        );
    }
    // element limit
    let o = ModelOptions {
        max_elements: 10,
        ..opts()
    };
    let mut obj = String::new();
    for i in 0..20 {
        obj.push_str(&format!("v {i} 0 0\n"));
    }
    assert!(matches!(
        render_obj(obj.as_bytes(), &no_fetch, &o),
        Err(RenderError::Limit(_))
    ));
}

#[test]
fn degenerate_geometry_is_empty_not_a_panic() {
    // all triangles collapsed to one point
    let mut m = unit_cube();
    for p in &mut m.pos {
        *p = [1.0, 1.0, 1.0];
    }
    let json = gltf_data_uri(&m, &GltfOpts::default());
    assert!(render_gltf(json.as_bytes(), &no_fetch, &opts()).is_err());
    // enormous coordinates
    let mut m = unit_cube();
    for p in &mut m.pos {
        for c in p.iter_mut() {
            *c *= 1e30;
        }
    }
    let json = gltf_data_uri(&m, &GltfOpts::default());
    let _ = render_gltf(json.as_bytes(), &no_fetch, &opts());
}

#[test]
fn hostile_huge_glyph_font_is_skipped_not_allocated() {
    // Generated with fontTools: unitsPerEm 16, every glyph box +-16000 units (FE-4 H1). Before
    // the fix `draw` tried to allocate tens of gigabytes and aborted the process.
    let ttf = std::fs::read("tests/fixtures/wp42/hostile-huge-glyph.ttf").unwrap();
    for size in [64u32, 128, 512] {
        let r = asset_render::font_sample::render_font_sample(&ttf, size);
        assert!(matches!(r, Err(RenderError::Empty)), "size {size}: {r:?}");
    }
}
