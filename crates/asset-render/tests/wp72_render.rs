//! WP-72A acceptance, renderers (contract v5 §19.25.3, §19.25.4): pixel probes per format on
//! synthetic fixtures, determinism (2 runs, 1 vs 2 threads), view sizes, refusals, and the
//! WP-72A hostile set through every renderer.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use asset_render::model::ModelOptions;
use asset_render::vector::SvgFonts;
use asset_render::{drawing, material, mesh, swf, tilemap, vector, Raster, RenderError};

#[path = "../../asset-analyze/tests/fixtures/wp72/mod.rs"]
mod fx;

#[allow(dead_code)]
#[path = "../../asset-analyze/examples/pathological/wp72.rs"]
mod hostile;

/// The tests of this file run one at a time (WP-74A): `hostile_set_through_renderers` checks
/// the process's peak RSS, which renders running beside it would inflate.
fn serial() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn px(r: &Raster, x: u32, y: u32) -> [u8; 4] {
    let o = ((y * r.width + x) * 4) as usize;
    [r.rgba[o], r.rgba[o + 1], r.rgba[o + 2], r.rgba[o + 3]]
}

/// The most opaque pixel within `rad` of (x, y).
fn near(r: &Raster, x: u32, y: u32, rad: u32) -> [u8; 4] {
    let mut best = [0u8; 4];
    for yy in y.saturating_sub(rad)..=(y + rad).min(r.height - 1) {
        for xx in x.saturating_sub(rad)..=(x + rad).min(r.width - 1) {
            let p = px(r, xx, yy);
            if p[3] > best[3] {
                best = p;
            }
        }
    }
    best
}

fn is(p: [u8; 4], c: [u8; 3], tol: u8) -> bool {
    p[3] > 200 && (0..3).all(|k| p[k].abs_diff(c[k]) <= tol)
}

fn dominant(p: [u8; 4]) -> usize {
    (0..3).max_by_key(|k| p[*k]).unwrap()
}

fn files() -> impl Fn(&str) -> Result<Vec<u8>, String> + Sync {
    let png = fx::tileset_png();
    let mut m = HashMap::new();
    m.insert("ts/tiles.tsx".to_string(), fx::tsx("tiles.png"));
    m.insert("ts/tiles.png".to_string(), png.clone());
    m.insert("tiles.png".to_string(), png);
    m.insert(
        format!("unity-guid:{}", fx::GUID),
        fx::png(4, 4, |_, _| fx::GREEN),
    );
    m.insert("TEX.PNG".to_string(), fx::png(4, 4, |_, _| fx::GREEN));
    fx::fetch_map(m)
}

fn none(_: &str) -> Result<Vec<u8>, String> {
    Err("not found".into())
}

fn opts(size: u32) -> ModelOptions {
    ModelOptions {
        size,
        ..ModelOptions::default()
    }
}

// ------------------------------------------------------------------ SVG

#[test]
fn svg_red_square_at_the_centre() {
    let _serial = serial();
    let r = vector::render_svg(&fx::svg_red_square(), 64, &SvgFonts::none()).unwrap();
    assert_eq!((r.width, r.height), (64, 64));
    assert!(is(px(&r, 32, 32), [255, 0, 0], 0), "{:?}", px(&r, 32, 32));
    assert_eq!(px(&r, 2, 2)[3], 0, "transparent background");
    // a 2:1 drawing keeps its aspect with the longest side = size
    let wide = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 100"><rect width="200" height="100" fill="#00f"/></svg>"##;
    let r = vector::render_svg(wide, 512, &SvgFonts::none()).unwrap();
    assert_eq!((r.width, r.height), (512, 256));
    assert!(is(px(&r, 256, 128), [0, 0, 255], 0));
}

#[test]
fn svg_refused_before_usvg() {
    let _serial = serial();
    for (b, want) in [
        (fx::svg_deep(10_000), "limit:depth"),
        (fx::svg_entity(), "refused:dtd"),
        (fx::svg_internal_subset(), "refused:dtd"),
    ] {
        assert_eq!(vector::refusal(&b).as_deref(), Some(want));
        let t = Instant::now();
        let e = vector::render_svg(&b, 256, &SvgFonts::none()).unwrap_err();
        assert!(t.elapsed() < Duration::from_millis(200));
        match want {
            "limit:depth" => assert!(matches!(e, RenderError::Limit(_)), "{e:?}"),
            _ => assert!(matches!(e, RenderError::Unsupported(_)), "{e:?}"),
        }
    }
    assert_eq!(vector::refusal(&fx::svg_red_square()), None);
}

#[test]
fn svg_images_data_only() {
    let _serial = serial();
    // data: PNG drawn; external hrefs never resolved (nothing reads files: only a red rect shows)
    let png = fx::png(2, 2, |_, _| fx::GREEN);
    use base64::Engine;
    let data = base64::engine::general_purpose::STANDARD.encode(png);
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20"><image href="data:image/png;base64,{data}" width="20" height="20"/><image href="Cargo.toml" x="20" width="20" height="20"/><image href="file:///etc/passwd" x="20" width="20" height="20"/></svg>"#
    );
    let r = vector::render_svg(svg.as_bytes(), 40, &SvgFonts::none()).unwrap();
    assert!(is(px(&r, 10, 10), [0, 255, 0], 0), "{:?}", px(&r, 10, 10));
    assert_eq!(px(&r, 30, 10)[3], 0, "external image must not be drawn");
}

#[test]
fn svg_fonts_load_once() {
    let _serial = serial();
    let a = SvgFonts::system();
    let b = SvgFonts::system();
    assert_eq!(a.faces(), b.faces());
    assert_eq!(SvgFonts::none().faces(), 0);
}

// ------------------------------------------------------------------ SWF

#[test]
fn swf_solid_rectangle() {
    let _serial = serial();
    for left in [false, true] {
        let r = swf::render_swf(&fx::swfgen::solid_rect(left), 100).unwrap();
        assert_eq!((r.width, r.height), (100, 100));
        assert!(is(px(&r, 50, 50), [255, 0, 0], 0), "fill0={left}");
        assert!(is(px(&r, 22, 22), [255, 0, 0], 0), "fill0={left}");
        // frame 2's green cover is never drawn; the background colour is not drawn
        assert_eq!(px(&r, 5, 5)[3], 0);
        assert_eq!(px(&r, 90, 90)[3], 0);
    }
}

#[test]
fn swf_shared_edges_and_holes() {
    let _serial = serial();
    let r = swf::render_swf(&fx::swfgen::shared_edge(), 100).unwrap();
    assert!(is(px(&r, 30, 50), [255, 0, 0], 0), "{:?}", px(&r, 30, 50));
    assert!(is(px(&r, 70, 50), [0, 0, 255], 0), "{:?}", px(&r, 70, 50));
    assert!(is(px(&r, 49, 11), [255, 0, 0], 0) && is(px(&r, 50, 88), [0, 0, 255], 0));
    assert_eq!(px(&r, 5, 50)[3], 0);
    assert_eq!(px(&r, 95, 50)[3], 0);
    let r = swf::render_swf(&fx::swfgen::donut(), 100).unwrap();
    assert!(is(px(&r, 20, 20), [255, 0, 0], 0));
    assert!(is(px(&r, 50, 80), [255, 0, 0], 0));
    assert_eq!(px(&r, 50, 50)[3], 0, "hole");
    // the 2 px line on the hole's top edge, nowhere else
    assert!(is(px(&r, 50, 30), [0, 0, 0], 40), "{:?}", px(&r, 50, 30));
    assert_eq!(px(&r, 50, 69)[3], 0);
}

#[test]
fn swf_gradient() {
    let _serial = serial();
    let r = swf::render_swf(&fx::swfgen::gradient(), 100).unwrap();
    let (l, m, rt) = (px(&r, 3, 50), px(&r, 50, 50), px(&r, 96, 50));
    assert!(l[0] > 230 && l[2] < 25, "{l:?}");
    assert!(rt[2] > 230 && rt[0] < 25, "{rt:?}");
    assert!(m[0] > 90 && m[2] > 90, "{m:?}");
}

#[test]
fn swf_lossless_bitmap() {
    let _serial = serial();
    let r = swf::render_swf(&fx::swfgen::lossless_bitmap(), 100).unwrap();
    assert!(is(px(&r, 50, 50), [0, 255, 0], 0), "{:?}", px(&r, 50, 50));
    assert!(is(px(&r, 12, 12), [0, 255, 0], 0));
    assert_eq!(px(&r, 5, 5)[3], 0);
}

#[test]
fn swf_nested_sprite() {
    let _serial = serial();
    let r = swf::render_swf(&fx::swfgen::nested_sprite(), 100).unwrap();
    assert!(is(px(&r, 65, 65), [0, 0, 255], 0), "{:?}", px(&r, 65, 65));
    assert_eq!(px(&r, 55, 55)[3], 0);
    assert_eq!(px(&r, 5, 5)[3], 0);
    // a chain of 8 sprites is drawn; the 9th level is not (nested <= 8)
    let r = swf::render_swf(&fx::swfgen::sprite_chain(8), 100).unwrap();
    assert!(is(px(&r, 5, 5), [0, 0, 255], 0));
    assert!(matches!(
        swf::render_swf(&fx::swfgen::sprite_chain(9), 100),
        Err(RenderError::Empty)
    ));
    // DefineSprite tags nested inside sprites past 8 levels are refused before parsing
    assert!(matches!(
        swf::render_swf(&fx::swfgen::deep_sprites(9), 64),
        Err(RenderError::Limit(_))
    ));
}

/// WP-76A2 (§19.26.4): ZWS is decoded with an output cap; a bad LZMA stream is malformed.
#[test]
fn swf_lzma_bad_stream_is_malformed() {
    let _serial = serial();
    let mut zws = b"ZWS\x0d".to_vec();
    zws.extend(1000u32.to_le_bytes());
    zws.extend([0u8; 32]);
    assert_eq!(
        swf::render_swf(&zws, 64),
        Err(RenderError::Malformed("SWF malformed:lzma".into()))
    );
}

// ------------------------------------------------------------------ meshes

#[test]
fn stl_cube_coverage() {
    let _serial = serial();
    let tris = fx::cube_tris();
    for b in [fx::stl_binary(&tris, "c", 0), fx::stl_ascii(&tris, "c")] {
        let r = mesh::render_stl(&b, &opts(256)).unwrap();
        assert_eq!((r.width, r.height), (256, 256));
        let c = r.coverage();
        assert!((0.15..0.65).contains(&c), "coverage {c}");
        assert_eq!(px(&r, 0, 0)[3], 0);
    }
    assert!(mesh::render_stl(b"solid x\nendsolid x\n", &opts(64)).is_err());
}

#[test]
fn tds_cube_textured_and_plain() {
    let _serial = serial();
    let f = files();
    let t = mesh::render_3ds(
        &fx::tds_cube(Some("TEX.PNG"), [200, 30, 30], true),
        &f,
        &opts(256),
    )
    .unwrap();
    let c = t.coverage();
    assert!((0.15..0.65).contains(&c), "coverage {c}");
    // the texture (green) is applied
    let lit: Vec<[u8; 4]> = t
        .rgba
        .chunks_exact(4)
        .filter(|p| p[3] == 255)
        .map(|p| [p[0], p[1], p[2], p[3]])
        .collect();
    let greenish = lit
        .iter()
        .filter(|p| dominant(**p) == 1 && p[0] < 40)
        .count();
    assert!(greenish * 10 > lit.len() * 9, "{greenish} of {}", lit.len());
    // without the texture: the diffuse colour (red)
    let p = mesh::render_3ds(
        &fx::tds_cube(Some("TEX.PNG"), [200, 30, 30], false),
        &none,
        &opts(256),
    )
    .unwrap();
    let lit: Vec<&[u8]> = p.rgba.chunks_exact(4).filter(|p| p[3] == 255).collect();
    let reddish = lit.iter().filter(|q| q[0] > q[1] && q[0] > q[2]).count();
    assert!(reddish * 10 > lit.len() * 9);
    // hostile texture names never reach fetch
    let asked = std::sync::Mutex::new(Vec::<String>::new());
    let spy = |u: &str| {
        asked.lock().unwrap().push(u.to_owned());
        Err::<Vec<u8>, String>("no".into())
    };
    for name in [
        "/etc/passwd",
        "C:\\x.png",
        "\\\\srv\\x.png",
        "http://example.invalid/x.png",
    ] {
        let _ = mesh::render_3ds(&fx::tds_cube(Some(name), [1, 1, 1], false), &spy, &opts(64));
    }
    let o = ModelOptions {
        source: Some("models/a.3ds".into()),
        ..opts(64)
    };
    let _ = mesh::render_3ds(
        &fx::tds_cube(Some("../../x.png"), [1, 1, 1], false),
        &spy,
        &o,
    );
    assert!(
        asked.lock().unwrap().is_empty(),
        "{:?}",
        asked.lock().unwrap()
    );
}

// ------------------------------------------------------------------ DXF

#[test]
fn dxf_line_circle_arc_insert() {
    let _serial = serial();
    let r = drawing::render_dxf(&fx::dxf_drawing(), 202).unwrap();
    // extents 100 x 90 at scale 2 plus a 1 px margin
    assert_eq!((r.width, r.height), (202, 182));
    let line = near(&r, 100, 181, 1);
    assert!(
        line[0] > 150 && line[1] < 80 && line[2] < 80,
        "line {line:?}"
    );
    let circle = near(&r, 141, 81, 1);
    assert!(circle[2] > 150 && circle[0] < 80, "circle {circle:?}");
    let arc = near(&r, 158, 25, 2);
    assert!(arc[1] > 150 && arc[0] < 80 && arc[2] < 80, "arc {arc:?}");
    // the arc runs 0..90 degrees only
    assert_eq!(near(&r, 44, 138, 3)[3], 0, "no arc in the third quadrant");
    let insert = near(&r, 171, 1, 1);
    assert!(insert[3] > 100 && insert[0] < 80, "insert {insert:?}");
    // binary DXF (WP-76A2, §19.26.7): drawn like ASCII; 32 zero bytes are empty code-0
    // strings that end inside a pair
    let mut bin = b"AutoCAD Binary DXF\r\n\x1a\x00".to_vec();
    bin.extend([0u8; 32]);
    assert_eq!(
        drawing::render_dxf(&bin, 128),
        Err(RenderError::Malformed("DXF malformed:truncated".into()))
    );
}

// ------------------------------------------------------------------ Tiled

/// The four quadrant colours of the tile drawn at (tx, 0) of a map rendered 1:1.
fn quadrants(r: &Raster, tx: u32) -> [[u8; 4]; 4] {
    let x = tx * 8;
    [
        px(r, x + 1, 1),
        px(r, x + 6, 1),
        px(r, x + 1, 6),
        px(r, x + 6, 6),
    ]
}

#[test]
fn tmx_encodings_flips_and_external_tsx() {
    let _serial = serial();
    const H: u32 = 0x8000_0000;
    const V: u32 = 0x4000_0000;
    const D: u32 = 0x2000_0000;
    let gids = [1, 1 | H, 1 | V, 1 | D, 2];
    let f = files();
    let mut first: Option<Raster> = None;
    for enc in [
        fx::Enc::Csv,
        fx::Enc::Base64,
        fx::Enc::Zlib,
        fx::Enc::Gzip,
        fx::Enc::Xml,
    ] {
        for external in [None, Some("ts/tiles.tsx")] {
            let tmx = fx::tmx(enc, 5, 1, &gids, external, "tiles.png");
            let r = tilemap::render_tmx(&tmx, &f, 40).unwrap();
            assert_eq!((r.width, r.height), (40, 8), "{enc:?}");
            match &first {
                None => first = Some(r),
                Some(a) => assert_eq!(&r, a, "{enc:?} external={external:?}"),
            }
        }
    }
    let r = first.unwrap();
    let (rd, gr, bl, wh) = (fx::RED, fx::GREEN, fx::BLUE, fx::WHITE);
    assert_eq!(quadrants(&r, 0), [rd, gr, bl, wh], "no flip");
    assert_eq!(quadrants(&r, 1), [gr, rd, wh, bl], "H");
    assert_eq!(quadrants(&r, 2), [bl, wh, rd, gr], "V");
    assert_eq!(quadrants(&r, 3), [rd, bl, gr, wh], "D");
    assert_eq!(quadrants(&r, 4), [bl, bl, bl, bl], "second tile");
    // downscale (nearest) and upscale keep the longest side
    let tmx = fx::tmx(fx::Enc::Csv, 5, 1, &gids, None, "tiles.png");
    assert_eq!(tilemap::render_tmx(&tmx, &f, 20).unwrap().width, 20);
    assert_eq!(tilemap::render_tmx(&tmx, &f, 1024).unwrap().width, 1024);
    // oblique: placeholder (isometric, staggered and hexagonal are drawn since WP-76A2)
    let obl = String::from_utf8(tmx)
        .unwrap()
        .replace("orthogonal", "oblique");
    assert_eq!(
        tilemap::render_tmx(obl.as_bytes(), &f, 64).unwrap(),
        asset_render::placeholder::placeholder("other", "TMX", 64)
    );
}

#[test]
fn tmx_layer_opacity_and_visibility() {
    let _serial = serial();
    let f = files();
    let two = |extra: &str| {
        format!(
            r#"<map orientation="orthogonal" width="1" height="1" tilewidth="8" tileheight="8"><tileset firstgid="1" name="t" tilewidth="8" tileheight="8" columns="2"><image source="tiles.png"/></tileset><layer name="a" width="1" height="1"><data encoding="csv">2</data></layer><layer name="b" width="1" height="1" {extra}><data encoding="csv">1</data></layer></map>"#
        )
    };
    let r = tilemap::render_tmx(two("").as_bytes(), &f, 8).unwrap();
    assert_eq!(px(&r, 1, 1), fx::RED);
    let r = tilemap::render_tmx(two(r#"visible="0""#).as_bytes(), &f, 8).unwrap();
    assert_eq!(px(&r, 1, 1), fx::BLUE);
    let r = tilemap::render_tmx(two(r#"opacity="0.5""#).as_bytes(), &f, 8).unwrap();
    let p = px(&r, 1, 1);
    assert!(p[0].abs_diff(128) <= 2 && p[2].abs_diff(127) <= 2, "{p:?}");
}

#[test]
fn tsx_renders_its_image() {
    let _serial = serial();
    let f = files();
    let r = tilemap::render_tsx(&fx::tsx("tiles.png"), &f, 64).unwrap();
    assert_eq!((r.width, r.height), (64, 32));
    assert_eq!(px(&r, 2, 2), fx::RED);
    assert_eq!(px(&r, 60, 30), fx::BLUE);
    assert!(tilemap::render_tsx(&fx::tsx("/etc/passwd"), &f, 64).is_err());
}

// ------------------------------------------------------------------ MAT

#[test]
fn mat_swatch_colour_and_texture() {
    let _serial = serial();
    let f = files();
    let r = material::render_unity_mat(
        &fx::mat_new("{r: 1, g: 0.349, b: 0.227, a: 1}", None),
        &f,
        128,
    )
    .unwrap();
    assert_eq!((r.width, r.height), (128, 128));
    let c = px(&r, 64, 64);
    assert_eq!(c[3], 255);
    assert!(c[0] > c[1] && c[1] > c[2], "{c:?}");
    // hue kept: g/r and b/r follow _Color's (lighting scales all three alike, specular aside)
    let side = px(&r, 30, 64);
    assert!(side[0] > side[1] && side[1] > side[2], "{side:?}");
    assert_eq!(px(&r, 1, 1)[3], 0, "transparent outside the sphere");
    // texture through unity-guid: green dominates
    let t = material::render_unity_mat(
        &fx::mat_new("{r: 1, g: 1, b: 1, a: 1}", Some(fx::GUID)),
        &f,
        128,
    )
    .unwrap();
    let c = px(&t, 64, 64);
    assert_eq!(dominant(c), 1, "{c:?}");
    assert!(c[0] < 120 && c[2] < 120, "{c:?}");
    // the texture is missing: colour only (white)
    let w = material::render_unity_mat(
        &fx::mat_new("{r: 1, g: 1, b: 1, a: 1}", Some(fx::GUID)),
        &none,
        128,
    )
    .unwrap();
    let c = px(&w, 64, 64);
    assert!(
        c[0] > 150 && c[0].abs_diff(c[1]) < 3 && c[1].abs_diff(c[2]) < 3,
        "{c:?}"
    );
    assert!(material::render_unity_mat(b"%YAML 1.1\nfoo: 1\n", &f, 64).is_err());
}

// ------------------------------------------------------------------ determinism and sizes

type Job = Box<dyn Fn() -> Raster + Send + Sync>;

fn jobs() -> Vec<(&'static str, Job)> {
    let tris = fx::cube_tris();
    let stl = fx::stl_binary(&tris, "c", 0);
    let tds = fx::tds_cube(Some("TEX.PNG"), [200, 30, 30], false);
    let tmx = fx::tmx(
        fx::Enc::Zlib,
        5,
        1,
        &[1, 2, 1, 2, 1],
        Some("ts/tiles.tsx"),
        "",
    );
    let mat = fx::mat_new("{r: 1, g: 0.349, b: 0.227, a: 1}", Some(fx::GUID));
    vec![
        (
            "svg",
            Box::new(|| vector::render_svg(&fx::svg_red_square(), 256, &SvgFonts::none()).unwrap()),
        ),
        (
            "swf",
            Box::new(|| swf::render_swf(&fx::swfgen::gradient(), 256).unwrap()),
        ),
        (
            "stl",
            Box::new(move || mesh::render_stl(&stl, &opts(128)).unwrap()),
        ),
        (
            "3ds",
            Box::new(move || mesh::render_3ds(&tds, &files(), &opts(128)).unwrap()),
        ),
        (
            "dxf",
            Box::new(|| drawing::render_dxf(&fx::dxf_drawing(), 256).unwrap()),
        ),
        (
            "tmx",
            Box::new(move || tilemap::render_tmx(&tmx, &files(), 256).unwrap()),
        ),
        (
            "mat",
            Box::new(move || material::render_unity_mat(&mat, &files(), 128).unwrap()),
        ),
    ]
}

#[test]
fn renders_are_deterministic_across_runs_and_threads() {
    let _serial = serial();
    let jobs = jobs();
    let once: Vec<Raster> = jobs.iter().map(|(_, j)| j()).collect();
    let twice: Vec<Raster> = jobs.iter().map(|(_, j)| j()).collect();
    for ((n, _), (a, b)) in jobs.iter().zip(once.iter().zip(&twice)) {
        assert_eq!(a, b, "{n}: two runs differ");
    }
    // two threads at once, each rendering everything
    let par: Vec<Vec<Raster>> = std::thread::scope(|s| {
        let hs: Vec<_> = (0..2)
            .map(|_| s.spawn(|| jobs.iter().map(|(_, j)| j()).collect::<Vec<Raster>>()))
            .collect();
        hs.into_iter().map(|h| h.join().unwrap()).collect()
    });
    for p in &par {
        for ((n, _), (a, b)) in jobs.iter().zip(once.iter().zip(p)) {
            assert_eq!(a, b, "{n}: 1 vs 2 threads differ");
        }
    }
}

#[test]
fn view_sizes_keep_the_longest_side() {
    let _serial = serial();
    let f = files();
    for size in asset_render::VIEW_SIZES {
        let r = vector::render_svg(&fx::svg_red_square(), size, &SvgFonts::none()).unwrap();
        assert_eq!(r.width.max(r.height), size, "svg {size}");
        let r = swf::render_swf(&fx::swfgen::solid_rect(false), size).unwrap();
        assert_eq!(r.width.max(r.height), size, "swf {size}");
        let r = drawing::render_dxf(&fx::dxf_drawing(), size).unwrap();
        assert_eq!(r.width.max(r.height), size, "dxf {size}");
        let tmx = fx::tmx(fx::Enc::Csv, 3, 2, &[1, 2, 1, 2, 1, 2], None, "tiles.png");
        let r = tilemap::render_tmx(&tmx, &f, size).unwrap();
        let h = (size as f64 * 2.0 / 3.0).round() as u32;
        assert_eq!((r.width, r.height), (size, h), "tmx {size}");
        let r = material::render_unity_mat(&fx::mat_old(), &f, size).unwrap();
        assert_eq!((r.width, r.height), (size, size), "mat {size}");
    }
}

// ------------------------------------------------------------------ hostile set

fn peak_rss_kb() -> Option<u64> {
    let s = std::fs::read_to_string("/proc/self/status").ok()?;
    let l = s.lines().find(|l| l.starts_with("VmHWM:"))?;
    l.split_whitespace().nth(1)?.parse().ok()
}

fn render_any(ext: &str, b: &[u8], size: u32) -> Result<Raster, RenderError> {
    match ext {
        "svg" => vector::render_svg(b, size, &SvgFonts::none()),
        "swf" => swf::render_swf(b, size),
        "stl" => mesh::render_stl(b, &opts(size)),
        "3ds" => mesh::render_3ds(b, &none, &opts(size)),
        "dxf" => drawing::render_dxf(b, size),
        "tmx" => tilemap::render_tmx(b, &none, size),
        "tsx" => tilemap::render_tsx(b, &none, size),
        "mat" => material::render_unity_mat(b, &none, size),
        _ => unreachable!("{ext}"),
    }
}

/// Every WP-72A hostile file through its renderer at a thumbnail and the largest view size: no
/// panic escapes, < 2 s each, peak RSS < 512 MB (an error becomes the catalog's ERR placeholder).
#[test]
fn hostile_set_through_renderers() {
    let _serial = serial();
    let mut slow = Vec::new();
    // Consumed as it goes, each file shared by its two renders (WP-74A: the 55 MB STL).
    for (name, bytes, _) in hostile::all() {
        let ext = name.rsplit('.').next().unwrap().to_owned();
        let bytes = std::sync::Arc::new(bytes);
        for size in [256u32, 2048] {
            let b = bytes.clone();
            let e = ext.clone();
            let (r, took) = std::thread::Builder::new()
                .stack_size(16 * 1024 * 1024)
                .spawn(move || {
                    let t = Instant::now();
                    let r = std::panic::catch_unwind(|| render_any(&e, &b, size));
                    (r, t.elapsed())
                })
                .unwrap()
                .join()
                .unwrap();
            let r = r.unwrap_or_else(|_| panic!("{name}@{size}: renderer panicked"));
            let _ = r;
            if took >= Duration::from_secs(2) {
                slow.push(format!("{name}@{size}: {took:?}"));
            }
        }
    }
    assert!(slow.is_empty(), "over 2 s: {slow:?}");
    if let Some(kb) = peak_rss_kb() {
        assert!(kb < 512 * 1024, "peak RSS {kb} kB");
    }
}
