//! WP-74A regressions for the FE-7 review (`docs/evidence/phase6/fe-7-review.md`): SVG image
//! budget and once-per-href decoding (H3), SWF paint budget (M1), DXF INSERT fan-out in the
//! renderer (H1), 3DS empty TriMesh chunks (H2) and STL thinning (L3). The recipes themselves are
//! in the pathological set (`asset-analyze/examples/pathological/wp72.rs`).

use std::time::{Duration, Instant};

use asset_render::model::ModelOptions;
use asset_render::vector::SvgFonts;
use asset_render::{drawing, mesh, swf, vector, Raster, RenderError};

#[allow(dead_code)]
#[path = "../../asset-analyze/examples/pathological/wp72.rs"]
mod hostile;

#[path = "../../asset-analyze/tests/fixtures/wp72/mod.rs"]
mod fx;

fn recipe(name: &str) -> Vec<u8> {
    let mut v = Vec::new();
    hostile::fe7_all(&mut v);
    v.into_iter()
        .find(|(n, _, _)| *n == name)
        .unwrap_or_else(|| panic!("no recipe {name}"))
        .1
}

fn timed<T>(f: impl FnOnce() -> T) -> (T, Duration) {
    let t = Instant::now();
    let r = f();
    (r, t.elapsed())
}

fn px(r: &Raster, x: u32, y: u32) -> [u8; 4] {
    let o = ((y * r.width + x) * 4) as usize;
    r.rgba[o..o + 4].try_into().unwrap()
}

fn b64(b: &[u8]) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(b)
}

fn green_png() -> String {
    b64(&fx::png(2, 2, |_, _| fx::GREEN))
}

fn svg(body: &str, w: u32) -> Vec<u8> {
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="{w}" height="10">{body}</svg>"#
    )
    .into_bytes()
}

#[test]
fn svg_image_reused_through_use_is_drawn_from_one_decode() {
    // Three uses of one data: image at x = 0, 20, 40: green there, nothing between.
    let body = format!(
        r##"<defs><image id="i" width="10" height="10" xlink:href="data:image/png;base64,{}"/></defs><use xlink:href="#i"/><use xlink:href="#i" x="20"/><use xlink:href="#i" x="40"/>"##,
        green_png()
    );
    let r = vector::render_svg(&svg(&body, 50), 50, &SvgFonts::none()).unwrap();
    for x in [5, 25, 45] {
        assert_eq!(px(&r, x, 5), [0, 255, 0, 255], "x {x}");
    }
    assert_eq!(px(&r, 15, 5)[3], 0);
}

#[test]
fn svg_data_href_spelled_with_references_is_decoded_once_too() {
    // `&#100;` is `d`: still a data: URI for the XML parser, now through the token path.
    let body = format!(
        r##"<defs><image id="i" width="10" height="10" xlink:href="&#100;ata:image/png;base64,{}"/></defs><use xlink:href="#i"/><use xlink:href="#i" x="20"/>"##,
        green_png()
    );
    let r = vector::render_svg(&svg(&body, 30), 30, &SvgFonts::none()).unwrap();
    assert_eq!(px(&r, 5, 5), [0, 255, 0, 255]);
    assert_eq!(px(&r, 25, 5), [0, 255, 0, 255]);
    // an unreadable reference with <use> is refused (usvg would decode it per use)
    let body = r##"<defs><image id="i" width="10" height="10" xlink:href="&#xZZ;ata:x"/></defs><use xlink:href="#i"/>"##;
    let r = vector::render_svg(&svg(body, 30), 30, &SvgFonts::none());
    assert!(matches!(r, Err(RenderError::Unsupported(_))), "{r:?}");
}

#[test]
fn svg_image_use_19000_is_fast_and_looks_like_one_use() {
    let b = recipe("fe7_h3_image_use_19000.svg");
    let s = String::from_utf8(b.clone()).unwrap();
    let one = format!(
        "{}<use xlink:href=\"#i\"/></svg>",
        &s[..s.find("</defs>").unwrap() + 7]
    );
    for size in [256, 2048] {
        let (r, took) = timed(|| vector::render_svg(&b, size, &SvgFonts::none()).unwrap());
        assert!(took < Duration::from_secs(2), "{size}: {took:?}");
        let single = vector::render_svg(one.as_bytes(), size, &SvgFonts::none()).unwrap();
        assert!(r.rgba == single.rgba, "{size}: differs from one use");
    }
}

#[test]
fn svg_image_use_chain_is_bounded() {
    let b = recipe("fe7_h3_image_use_chain.svg");
    for size in [256, 2048] {
        let (r, took) = timed(|| vector::render_svg(&b, size, &SvgFonts::none()));
        assert!(took < Duration::from_secs(2), "{size}: {took:?}");
        // at most MAX_IMAGE_DECODES of the 65,536 instantiations are drawn
        assert!(r.unwrap().coverage() > 0.0);
    }
}

#[test]
fn svg_images_past_the_area_budget_are_dropped() {
    // 64 full-canvas uses of a tiny image: at 2048 px each covers 4 Mpx, so only the first fits
    // the 6 Mpx budget; at 256 px all 64 fit (64 x 65,536 px).
    let body = format!(
        r##"<defs><image id="i" width="100" height="100" xlink:href="data:image/png;base64,{}"/></defs>{}"##,
        green_png(),
        r##"<use xlink:href="#i"/>"##.repeat(64)
    );
    let b = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="100" height="100">{body}</svg>"#
    );
    for size in [256, 2048] {
        let (r, took) = timed(|| vector::render_svg(b.as_bytes(), size, &SvgFonts::none()));
        assert!(took < Duration::from_secs(2), "{size}: {took:?}");
        assert_eq!(
            px(&r.unwrap(), size / 2, size / 2),
            [0, 255, 0, 255],
            "{size}"
        );
    }
}

#[test]
fn svg_split_characters_do_not_panic() {
    let r = vector::render_svg(&recipe("fe7_svg_split_chars.svg"), 64, &SvgFonts::none());
    assert!(r.is_ok(), "{r:?}");
}

#[test]
fn swf_overdraw_stops_on_the_paint_budget() {
    let b = recipe("fe7_m1_overdraw.swf");
    for size in [256, 2048] {
        let (r, took) = timed(|| swf::render_swf(&b, size));
        assert!(took < Duration::from_secs(2), "{size}: {took:?}");
        assert!(matches!(r, Err(RenderError::Limit(_))), "{size}: {r:?}");
    }
    // ordinary files are far below it
    assert!(swf::render_swf(&fx::swfgen::gradient(), 2048).is_ok());
}

#[test]
fn dxf_insert_fanout_renders_what_fits() {
    for name in ["fe7_h1a_insert_polyline.dxf", "fe7_h1b_insert_comments.dxf"] {
        let b = recipe(name);
        for size in [256, 2048] {
            let (r, took) = timed(|| drawing::render_dxf(&b, size));
            assert!(took < Duration::from_secs(2), "{name}@{size}: {took:?}");
            assert!(r.unwrap().coverage() > 0.0, "{name}@{size}");
        }
    }
}

fn opts(size: u32) -> ModelOptions {
    ModelOptions {
        size,
        ..ModelOptions::default()
    }
}

#[test]
fn tds_empty_trimesh_chunks_fail_fast() {
    let b = recipe("fe7_h2_empty_trimesh.3ds");
    let none = |_: &str| Err::<Vec<u8>, String>("nf".into());
    let (r, took) = timed(|| mesh::render_3ds(&b, &none, &opts(256)));
    assert!(took < Duration::from_secs(1), "{took:?}");
    assert!(matches!(r, Err(RenderError::Limit(_))), "{r:?}");
}

#[test]
fn stl_over_the_cap_is_thinned_evenly() {
    // 1,100,000 triangles: every second one is drawn; the grid still covers its area.
    let b = recipe("fe7_l3_binary_1100000.stl");
    for size in [256, 2048] {
        let (r, took) = timed(|| mesh::render_stl(&b, &opts(size)));
        assert!(took < Duration::from_secs(2), "{size}: {took:?}");
        assert!(r.unwrap().coverage() > 0.05, "{size}");
    }
    // under the cap nothing changes: the cube renders as in WP-72
    let cube = fx::stl_binary(&fx::cube_tris(), "solid cube", 0);
    let a = mesh::render_stl(&cube, &opts(256)).unwrap();
    let ascii = mesh::render_stl(&fx::stl_ascii(&fx::cube_tris(), "cube"), &opts(256)).unwrap();
    assert!(a.rgba == ascii.rgba);
}
