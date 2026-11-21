//! WP-76A1 acceptance (contract v5 §19.26.2, §19.26.3): FBX geometry in the CPU renderer and the
//! `.blend` `TEST` thumbnail. Every input is generated (`pathological/wp76_fbx_blend.rs`).

use std::collections::HashMap;
use std::time::{Duration, Instant};

use asset_render::fbx::{render_fbx, render_fbx_report, FbxReport};
use asset_render::model::ModelOptions;
use asset_render::{Raster, RenderError};

#[path = "../../asset-analyze/examples/pathological/wp76_fbx_blend.rs"]
mod w;

use w::fixtures as fx;

fn png(wd: u32, ht: u32, f: impl Fn(u32, u32) -> [u8; 4]) -> Vec<u8> {
    let img = image::RgbaImage::from_fn(wd, ht, |x, y| image::Rgba(f(x, y)));
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

fn none(_: &str) -> Result<Vec<u8>, String> {
    Err("not found".into())
}

fn opts() -> ModelOptions {
    ModelOptions {
        size: 128,
        ..ModelOptions::default()
    }
}

fn draw(bytes: &[u8]) -> (Raster, FbxReport) {
    render_fbx_report(bytes, &none, &opts()).unwrap()
}

/// Covered-pixel bounding box `(x0, y0, x1, y1)` (inclusive).
fn bbox(r: &Raster) -> (u32, u32, u32, u32) {
    let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
    for y in 0..r.height {
        for x in 0..r.width {
            if r.rgba[((y * r.width + x) * 4 + 3) as usize] > 0 {
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x);
                y1 = y1.max(y);
            }
        }
    }
    assert!(x0 <= x1, "nothing drawn");
    (x0, y0, x1, y1)
}

fn wh(r: &Raster) -> (u32, u32) {
    let (x0, y0, x1, y1) = bbox(r);
    (x1 - x0 + 1, y1 - y0 + 1)
}

/// Mean RGB of covered pixels with `pred(x, y)`.
fn mean(r: &Raster, pred: impl Fn(u32, u32) -> bool) -> [f32; 3] {
    let (mut s, mut n) = ([0f32; 3], 0f32);
    for y in 0..r.height {
        for x in 0..r.width {
            let i = ((y * r.width + x) * 4) as usize;
            if r.rgba[i + 3] > 0 && pred(x, y) {
                for (k, v) in s.iter_mut().enumerate() {
                    *v += r.rgba[i + k] as f32;
                }
                n += 1.0;
            }
        }
    }
    assert!(n > 0.0, "no pixels in the probe");
    s.map(|v| v / n)
}

/// Centroid x of pixels where channel `ch` dominates.
fn centroid_x(r: &Raster, ch: usize) -> f32 {
    let (mut s, mut n) = (0f32, 0f32);
    for y in 0..r.height {
        for x in 0..r.width {
            let i = ((y * r.width + x) * 4) as usize;
            let p = &r.rgba[i..i + 4];
            if p[3] > 0 && (0..3).all(|k| k == ch || p[ch] as u32 > p[k] as u32 + 30) {
                s += x as f32;
                n += 1.0;
            }
        }
    }
    assert!(n > 0.0, "no pixels of channel {ch}");
    s / n
}

// ------------------------------------------------------------------ geometry

#[test]
fn cube_in_every_encoding() {
    let mut first: Option<Raster> = None;
    for (enc, bytes) in fx::cube().encodings() {
        let (r, rep) = draw(&bytes);
        assert_eq!((r.width, r.height), (128, 128), "{enc}");
        assert_eq!(rep.triangles, 12, "{enc}");
        assert_eq!(rep.models_drawn, 1, "{enc}");
        assert!(r.coverage() > 0.15, "{enc}: {}", r.coverage());
        let m = mean(&r, |_, _| true);
        assert!(
            m[0] > 2.0 * m[1] && m[0] > 2.0 * m[2],
            "{enc}: red material {m:?}"
        );
        match &first {
            None => first = Some(r),
            Some(f) => assert!(*f == r, "{enc}: pixels differ from bin7400"),
        }
    }
    // ByPolygonVertex/IndexToDirect normals shade the three visible faces differently
    let r = first.unwrap();
    let mut shades: Vec<u8> = r
        .rgba
        .chunks_exact(4)
        .filter(|p| p[3] == 255)
        .map(|p| p[0])
        .collect();
    shades.sort_unstable();
    shades.dedup();
    assert!(shades.len() >= 3, "{shades:?}");
}

#[test]
fn two_materials_by_polygon() {
    for (enc, bytes) in fx::two_materials().encodings() {
        let (r, rep) = draw(&bytes);
        assert_eq!(rep.triangles, 4, "{enc}");
        let (x0, _, x1, _) = bbox(&r);
        let mid = (x0 + x1) / 2;
        let left = mean(&r, |x, _| x + 4 < mid);
        let right = mean(&r, |x, _| x > mid + 4);
        assert!(left[0] > 2.0 * left[2], "{enc}: left red {left:?}");
        assert!(right[2] > 2.0 * right[0], "{enc}: right blue {right:?}");
    }
}

#[test]
fn textured_quad_fetch_embedded_and_uv_flip() {
    let green = png(4, 4, |_, _| [0, 255, 0, 255]);
    let files: HashMap<String, Vec<u8>> = [("textures/quad.png".to_owned(), green.clone())].into();
    let fetch = |u: &str| files.get(u).cloned().ok_or_else(|| u.to_owned());
    for (enc, bytes) in fx::textured_quad(None).encodings() {
        let (r, rep) = render_fbx_report(&bytes, &fetch, &opts()).unwrap();
        assert_eq!(rep.fetched, ["textures/quad.png"], "{enc}");
        let c = &r.rgba[((64 * 128 + 64) * 4) as usize..][..4];
        assert!(
            c[3] == 255 && c[1] > 3 * c[0] / 2 + 20 && c[1] > c[2] + 20,
            "{enc}: centre texel {c:?}"
        );
        // without the texture: the white material
        let (r2, rep2) = render_fbx_report(&bytes, &none, &opts()).unwrap();
        assert_eq!(rep2.fetched, ["textures/quad.png"]);
        let c2 = &r2.rgba[((64 * 128 + 64) * 4) as usize..][..4];
        assert!(c2[0] > 100 && c2[1] > 100 && c2[2] > 100, "{enc}: {c2:?}");
        // textures off: no fetch at all
        let mut o = opts();
        o.textures = false;
        let (_, rep3) = render_fbx_report(&bytes, &fetch, &o).unwrap();
        assert!(rep3.fetched.is_empty());
    }
    // embedded Content: decoded before any fetch
    for (enc, bytes) in fx::textured_quad(Some(green)).encodings() {
        if enc.starts_with("ascii") {
            continue;
        }
        let (r, rep) = render_fbx_report(&bytes, &none, &opts()).unwrap();
        assert!(rep.fetched.is_empty(), "{enc}");
        assert_eq!(rep.embedded, 1, "{enc}");
        let c = &r.rgba[((64 * 128 + 64) * 4) as usize..][..4];
        assert!(c[1] > c[0] + 40 && c[1] > c[2] + 40, "{enc}: {c:?}");
    }
    // UV v is flipped into top-left texture space: image top row (red) on the quad's top
    let split = png(8, 8, |_, y| {
        if y < 4 {
            [255, 0, 0, 255]
        } else {
            [0, 0, 255, 255]
        }
    });
    let bytes = fx::textured_quad(Some(split)).binary(7400, false);
    let (r, _) = draw(&bytes);
    let (_, y0, _, y1) = bbox(&r);
    let top = mean(&r, |_, y| y < y0 + (y1 - y0) / 4);
    let bottom = mean(&r, |_, y| y > y1 - (y1 - y0) / 4);
    assert!(top[0] > 2.0 * top[2], "top {top:?}");
    assert!(bottom[2] > 2.0 * bottom[0], "bottom {bottom:?}");
}

#[test]
fn pentagon_is_three_triangles() {
    for (enc, bytes) in fx::pentagon().encodings() {
        let (r, rep) = draw(&bytes);
        assert_eq!(rep.triangles, 3, "{enc}");
        assert_eq!(rep.polygons_dropped, 0, "{enc}");
        assert!(r.coverage() > 0.1, "{enc}");
    }
}

#[test]
fn parent_chain_shifts_the_child() {
    for enc in 0..5 {
        let on = &fx::parent_chain(true).encodings()[enc];
        let off = &fx::parent_chain(false).encodings()[enc];
        let (ron, _) = draw(&on.1);
        let (roff, _) = draw(&off.1);
        // blue (child) relative to red (root cube): +4 in x moves it right on screen
        let d_on = centroid_x(&ron, 2) - centroid_x(&ron, 0);
        let d_off = centroid_x(&roff, 2) - centroid_x(&roff, 0);
        assert!(d_on > d_off + 10.0, "{}: {d_on} vs {d_off}", on.0);
    }
}

#[test]
fn rotation_order_and_prerotation() {
    for enc in 0..5 {
        let (xyz, _) = draw(&fx::rotation(0).encodings()[enc].1);
        let (zyx, _) = draw(&fx::rotation(5).encodings()[enc].1);
        assert!(xyz != zyx);
        let (a, b) = (wh(&xyz), wh(&zyx));
        assert!(a.0 > a.1, "XYZ: wide {a:?}");
        assert!(b.1 > b.0, "ZYX: tall {b:?}");
        let (pre, _) = draw(&fx::prerotation(true).encodings()[enc].1);
        let (nopre, _) = draw(&fx::prerotation(false).encodings()[enc].1);
        let (p, q) = (wh(&pre), wh(&nopre));
        assert!(p.1 > p.0, "PreRotation: tall {p:?}");
        assert!(q.0 > q.1, "no PreRotation: wide {q:?}");
    }
}

#[test]
fn up_axis_z_is_upright() {
    for enc in 0..5 {
        let (z, _) = draw(&fx::up_axis(2).encodings()[enc].1);
        let (y, _) = draw(&fx::up_axis(1).encodings()[enc].1);
        let (a, b) = (wh(&z), wh(&y));
        assert!(a.1 > a.0, "UpAxis 2: tall {a:?}");
        assert!(b.0 > b.1, "UpAxis 1: wide {b:?}");
    }
    // UpAxis 1 with sign -1 is upside down: the same silhouette, mirrored shading
    let mut sc = fx::up_axis(1);
    sc.up = Some((1, -1));
    let (down, _) = draw(&sc.binary(7400, false));
    assert!(wh(&down).0 > wh(&down).1);
}

#[test]
fn skinned_mesh_draws_in_bind_pose() {
    for enc in 0..5 {
        let (a, ra) = draw(&fx::skinned(true).encodings()[enc].1);
        let (b, _) = draw(&fx::skinned(false).encodings()[enc].1);
        assert!(a == b, "skinned differs from the plain mesh");
        assert_eq!(ra.models_drawn, 1, "the LimbNode is not drawn");
    }
}

#[test]
fn unity_style_export() {
    let tex = png(2, 2, |_, _| [255, 128, 0, 255]);
    let fetch = |u: &str| {
        if u == "..\\Textures\\colormap.png" {
            Ok(tex.clone())
        } else {
            Err(u.to_owned())
        }
    };
    for (enc, bytes) in fx::unity_style().encodings() {
        let (r, rep) = render_fbx_report(&bytes, &fetch, &opts()).unwrap();
        assert_eq!(rep.fetched, ["..\\Textures\\colormap.png"], "{enc}");
        let (w0, h0) = wh(&r);
        assert!(h0 > w0, "{enc}: upright {w0}x{h0}");
    }
}

#[test]
fn deterministic_across_runs_and_threads() {
    let inputs: Vec<Vec<u8>> = vec![
        fx::cube().binary(7500, true),
        fx::two_materials().ascii(),
        fx::parent_chain(true).binary(7400, false),
        fx::textured_quad(Some(png(4, 4, |x, y| [x as u8 * 60, y as u8 * 60, 9, 255])))
            .binary(7400, true),
    ];
    let once: Vec<Raster> = inputs.iter().map(|b| draw(b).0).collect();
    let again: Vec<Raster> = inputs.iter().map(|b| draw(b).0).collect();
    assert!(once == again);
    let threaded: Vec<Raster> = std::thread::scope(|s| {
        let hs: Vec<_> = inputs.iter().map(|b| s.spawn(move || draw(b).0)).collect();
        hs.into_iter().map(|h| h.join().unwrap()).collect()
    });
    assert!(once == threaded);
}

#[test]
fn unsupported_and_malformed() {
    // ASCII 6.x: Unsupported
    let old = w::fbxw::ascii(6100, &fx::cube().nodes()).into_bytes();
    assert!(matches!(
        render_fbx(&old, &none, &opts()),
        Err(RenderError::Unsupported(_))
    ));
    // binary outside 7000-7999
    let mut bad = fx::cube().binary(7400, false);
    bad[23..27].copy_from_slice(&6100u32.to_le_bytes());
    assert!(matches!(
        render_fbx(&bad, &none, &opts()),
        Err(RenderError::Unsupported(_))
    ));
    // no mesh model: Empty
    let mut sc = fx::cube();
    sc.conns.retain(|c| c.1 != 2000);
    assert_eq!(
        render_fbx(&sc.binary(7400, false), &none, &opts()),
        Err(RenderError::Empty)
    );
    assert!(render_fbx(b"garbage", &none, &opts()).is_err());
}

// ------------------------------------------------------------------ hostile FBX

fn peak_rss_kb() -> Option<u64> {
    let s = std::fs::read_to_string("/proc/self/status").ok()?;
    let l = s.lines().find(|l| l.starts_with("VmHWM:"))?;
    l.split_whitespace().nth(1)?.parse().ok()
}

fn on_big_stack<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(f)
        .unwrap()
        .join()
        .expect("no panic escapes")
}

#[test]
fn hostile_files_meet_the_bar() {
    let mut log = Vec::new();
    for (name, bytes, _) in w::all() {
        let fbx = name.ends_with(".fbx");
        let t = Instant::now();
        let (out, rep) = on_big_stack(move || {
            let o = ModelOptions {
                size: 256,
                ..ModelOptions::default()
            };
            if fbx {
                match render_fbx_report(&bytes, &none, &o) {
                    Ok((r, rep)) => (Ok(r), Some(rep)),
                    Err(e) => (Err(e), None),
                }
            } else {
                (asset_render::blend::render_blend(&bytes, 256), None)
            }
        });
        let took = t.elapsed();
        log.push(format!(
            "{name}: {took:?} {}",
            match &out {
                Ok(r) => format!("ok {}x{}", r.width, r.height),
                Err(e) => format!("{e}"),
            }
        ));
        assert!(took < Duration::from_secs(2), "{name}: {took:?}");
        if let Err(RenderError::Malformed(m)) = &out {
            assert!(!m.contains("panicked"), "{name}: {m}");
        }
        let placeholder = asset_render::placeholder::placeholder("source", "BLEND", 256);
        match name {
            "wp76_zlib_100m_budget.fbx" | "wp76_ascii_huge_count.fbx" => {
                assert!(matches!(out, Err(RenderError::Limit(_))), "{name}: {out:?}")
            }
            // the renderer skips unknown top-level nodes, so it never descends the chain
            "wp76_depth_10000.fbx" => assert!(out.is_err(), "{name}"),
            "wp76_nodes_3m.fbx" => {
                assert!(matches!(out, Err(RenderError::Limit(_))), "{name}")
            }
            "wp76_len_mismatch_raw.fbx" | "wp76_len_mismatch_zlib.fbx" => {
                assert!(matches!(out, Err(RenderError::Malformed(_))), "{name}")
            }
            "wp76_zlib_100m.fbx" => assert!(out.is_err(), "{name}"),
            "wp76_cycle.fbx" => {
                assert!(out.is_ok(), "{name}");
                assert!(rep.unwrap().chains_cut >= 1);
            }
            "wp76_index_oob.fbx" => {
                assert!(out.is_ok(), "{name}");
                let rep = rep.unwrap();
                // out of range: [0, 7, 2], [1e6, 2, 0], [2e6 - 1]; too short: [1, 2]
                assert_eq!((rep.triangles, rep.polygons_dropped), (1, 4));
            }
            "wp76_zstd_window_2g.blend" => {
                assert!(matches!(out, Err(RenderError::Malformed(_))), "{name}")
            }
            _ => {
                // every other .blend: no valid TEST before the end, the cap or the error
                assert_eq!(out.as_ref().ok(), Some(&placeholder), "{name}");
            }
        }
    }
    println!("{}", log.join("\n"));
    if let Some(kb) = peak_rss_kb() {
        println!("peak RSS {kb} kB");
        assert!(kb < 512 * 1024, "peak RSS {kb} kB");
    }
}

// ------------------------------------------------------------------ .blend

#[test]
fn blend_thumbnail_flipped_and_fitted() {
    use w::blendw::{self, Layout};
    let px = blendw::corners(128, 68);
    let layouts = [
        Layout::Legacy8 {
            big: false,
            version: 300,
        },
        Layout::Legacy4 {
            big: true,
            version: 279,
        },
        Layout::New { version: 500 },
    ];
    for l in layouts {
        let raw = blendw::file(l, Some((128, 68, &px)));
        for bytes in [raw.clone(), blendw::gzip(&raw), blendw::zstd_multi(&raw)] {
            let r = asset_render::blend::render_blend(&bytes, 128).unwrap();
            assert_eq!((r.width, r.height), (128, 68), "{l:?}");
            assert_eq!(r.rgba, px, "{l:?}: top-down equals the source");
            let px_at = |r: &Raster, x: u32, y: u32| {
                r.rgba[((y * r.width + x) * 4) as usize..][..4].to_vec()
            };
            assert_eq!(px_at(&r, 0, 0), [255, 0, 0, 255]);
            assert_eq!(px_at(&r, 127, 0), [0, 255, 0, 255]);
            assert_eq!(px_at(&r, 0, 67), [0, 0, 255, 255]);
            // 256: a whole-number upscale, still top-left red
            let big = asset_render::blend::render_blend(&bytes, 256).unwrap();
            assert_eq!((big.width, big.height), (256, 136));
            assert_eq!(px_at(&big, 0, 0), [255, 0, 0, 255]);
            // 64: a downscale
            let small = asset_render::blend::render_blend(&bytes, 64).unwrap();
            assert_eq!((small.width, small.height), (64, 34));
        }
        // no TEST: the BLEND placeholder
        assert_eq!(
            asset_render::blend::render_blend(&blendw::file(l, None), 128).unwrap(),
            asset_render::placeholder::placeholder("source", "BLEND", 128)
        );
    }
    // not a blend: Malformed
    assert!(matches!(
        asset_render::blend::render_blend(b"PNG....", 128),
        Err(RenderError::Malformed(_))
    ));
}

/// Measurement (not a gate): a 1M-triangle grid (binary 7500, zlib arrays, per-corner normals
/// and UVs) rendered at 512 px.
#[test]
#[ignore = "measurement; run with --ignored --nocapture"]
fn measure_large_fbx() {
    use w::scene::{geo, single, Layer};
    let n = 708usize; // 707 x 707 quads = ~1.0M triangles
    let mut v = Vec::with_capacity(n * n * 3);
    for j in 0..n {
        for i in 0..n {
            let (x, z) = (i as f64 / n as f64, j as f64 / n as f64);
            v.extend([x, (x * 9.0).sin() * (z * 7.0).cos() * 0.05, z]);
        }
    }
    let mut poly = Vec::new();
    for j in 0..n - 1 {
        for i in 0..n - 1 {
            let a = (j * n + i) as i32;
            poly.extend([a, a + 1, a + n as i32 + 1, -(a + n as i32) - 1]);
        }
    }
    let corners = poly.len();
    let mut g = geo(2000, v, poly);
    g.normals = Some(Layer {
        mapping: "ByPolygonVertex",
        reference: "Direct",
        data: [0.0, 1.0, 0.0].repeat(corners),
        index: None,
    });
    g.uvs = Some(Layer {
        mapping: "ByPolygonVertex",
        reference: "IndexToDirect",
        data: vec![0.0, 0.0, 1.0, 1.0],
        index: Some((0..corners as i32).map(|k| k & 1).collect()),
    });
    let bytes = single(g).binary(7500, true);
    let o = ModelOptions {
        size: 512,
        ..ModelOptions::default()
    };
    let t = Instant::now();
    let (r, rep) = render_fbx_report(&bytes, &none, &o).unwrap();
    println!(
        "file {} bytes, {} triangles, {}x{}, {:?}, peak RSS {:?} kB",
        bytes.len(),
        rep.triangles,
        r.width,
        r.height,
        t.elapsed(),
        peak_rss_kb()
    );
}
