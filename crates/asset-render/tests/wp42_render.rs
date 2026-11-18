//! WP-42 acceptance tests (implementation-plan §19.3). Fixtures are generated in `common.rs`.
mod common;

use asset_render::encode::{decode_thumb, encode_png, encode_thumb};
use asset_render::glyphs::{draw_text, text_width};
use asset_render::model::{
    render_gltf, render_gltf_report, render_obj, render_obj_report, ModelOptions,
};
use asset_render::sheet::{compose, Background, SheetCell, SheetOptions};
use asset_render::{image2d, Raster, RenderError};
use common::*;
use std::cell::RefCell;

fn opts() -> ModelOptions {
    ModelOptions::default()
}

fn mean_abs(a: &Raster, b: &Raster) -> f64 {
    assert_eq!((a.width, a.height), (b.width, b.height));
    let s: u64 = a
        .rgba
        .iter()
        .zip(&b.rgba)
        .map(|(x, y)| (*x as i64 - *y as i64).unsigned_abs())
        .sum();
    s as f64 / a.rgba.len() as f64
}

#[test]
fn cube_gltf_renders_centred() {
    let m = unit_cube();
    let bin = bin_of(&m);
    let json = gltf_json(&m, bin.len(), &GltfOpts::default());
    let fetch = |n: &str| {
        if n == "mesh.bin" {
            Ok(bin.clone())
        } else {
            Err(format!("no {n}"))
        }
    };
    let r = render_gltf(json.as_bytes(), &fetch, &opts()).unwrap();
    assert_eq!((r.width, r.height), (256, 256));
    let cov = r.coverage();
    assert!((0.15..0.65).contains(&cov), "coverage {cov}");
    let b = lit_bbox(&r).unwrap();
    let (cx, cy) = ((b.x0 + b.x1) as i32 / 2, (b.y0 + b.y1) as i32 / 2);
    assert!(
        (cx - 128).abs() <= 8 && (cy - 128).abs() <= 8,
        "bbox centre {cx},{cy}"
    );
    for (x, y) in [(0, 0), (255, 0), (0, 255), (255, 255)] {
        assert_eq!(px(&r, x, y)[3], 0, "corner {x},{y} must be transparent");
    }
}

#[test]
fn glb_equals_gltf() {
    let m = unit_cube();
    let bin = bin_of(&m);
    let json = gltf_json(&m, bin.len(), &GltfOpts::default());
    let fetch = |_: &str| Ok(bin.clone());
    let a = render_gltf(json.as_bytes(), &fetch, &opts()).unwrap();
    let json_glb = gltf_json(
        &m,
        bin.len(),
        &GltfOpts {
            buffer_uri: None,
            ..Default::default()
        },
    );
    let g = glb(&json_glb, &bin);
    let b = render_gltf(&g, &no_fetch, &opts()).unwrap();
    assert_eq!(a, b);
}

#[test]
fn texture_via_fetch_only() {
    let m = quad(false);
    let bin = bin_of(&m);
    let json = gltf_json(
        &m,
        bin.len(),
        &GltfOpts {
            buffer_uri: Some("quad.bin"),
            image_uri: Some("tex.png"),
            ..Default::default()
        },
    );
    let png = png_rgba(4, 4, |x, _| {
        if x < 2 {
            [255, 0, 0, 255]
        } else {
            [0, 0, 255, 255]
        }
    });
    let log = RefCell::new(Vec::<String>::new());
    let fetch = |n: &str| {
        log.borrow_mut().push(n.to_string());
        match n {
            "quad.bin" => Ok(bin.clone()),
            "tex.png" => Ok(png.clone()),
            _ => Err("nope".into()),
        }
    };
    let (textured, warn) = render_gltf_report(json.as_bytes(), &fetch, &opts()).unwrap();
    assert!(warn.is_empty(), "{warn:?}");
    let mut l = log.borrow().clone();
    l.sort();
    assert_eq!(l, vec!["quad.bin".to_string(), "tex.png".to_string()]);
    // red on one side, blue on the other
    let b = lit_bbox(&textured).unwrap();
    let (mid_y, left, right) = (
        (b.y0 + b.y1) / 2,
        b.x0 + (b.x1 - b.x0) / 4,
        b.x0 + 3 * (b.x1 - b.x0) / 4,
    );
    let (l, r) = (px(&textured, left, mid_y), px(&textured, right, mid_y));
    assert!(
        l[0] > l[2] + 40 && r[2] > r[0] + 40,
        "left {l:?} right {r:?}"
    );

    // PNG fetch fails: untextured render (white-ish) with a warning, no error
    let bad = |n: &str| {
        if n == "quad.bin" {
            Ok(bin.clone())
        } else {
            Err("gone".into())
        }
    };
    let (plain, warn) = render_gltf_report(json.as_bytes(), &bad, &opts()).unwrap();
    assert_eq!(warn.len(), 1, "{warn:?}");
    let notex = render_gltf(
        json.as_bytes(),
        &bad,
        &ModelOptions {
            textures: false,
            ..opts()
        },
    )
    .unwrap();
    assert_eq!(plain, notex);
    assert_ne!(plain, textured);
}

#[test]
fn data_uri_buffers() {
    let m = unit_cube();
    let json = gltf_data_uri(&m, &GltfOpts::default());
    let r = render_gltf(json.as_bytes(), &no_fetch, &opts()).unwrap();
    assert!(r.coverage() > 0.15);
}

#[test]
fn one_sided_retry() {
    // Back-facing single plane: nothing from yaw 45, the retry from yaw 225 shows it.
    let m = quad(true);
    let json = gltf_data_uri(&m, &GltfOpts::default());
    let r = render_gltf(json.as_bytes(), &no_fetch, &opts()).unwrap();
    assert!(r.coverage() >= 0.03, "coverage {}", r.coverage());
    // The same plane facing the camera shows at the first yaw; the two renders are mirror views.
    let front = gltf_data_uri(&quad(false), &GltfOpts::default());
    let f = render_gltf(front.as_bytes(), &no_fetch, &opts()).unwrap();
    assert!(f.coverage() >= 0.03);
    // A primitive with no triangles (POINTS mode) leaves nothing to draw: Empty, not a panic.
    let pts = gltf_data_uri(&quad(false), &GltfOpts::default())
        .replace(r#""material":0}"#, r#""material":0,"mode":0}"#);
    assert_eq!(
        render_gltf(pts.as_bytes(), &no_fetch, &opts()),
        Err(RenderError::Empty)
    );
}

#[test]
fn fit_to_vertices() {
    // Long thin bar with a small off-axis block at one end: a big empty AABB and an off-centre
    // silhouette (the S2 framing failures).
    let mut m = box_mesh([-5.0, -0.1, -0.1], [5.0, 0.1, 0.1]);
    m.append(&box_mesh([4.0, 2.5, -0.2], [4.6, 3.0, 0.2]));
    let json = gltf_data_uri(&m, &GltfOpts::default());
    let r = render_gltf(json.as_bytes(), &no_fetch, &opts()).unwrap();
    let b = lit_bbox(&r).unwrap();
    let margin = 3; // 8 % margin on half the frame is ~10 px; require >= 3 px on every side
    assert!(b.x0 >= margin && b.y0 >= margin, "bbox {},{}", b.x0, b.y0);
    assert!(
        b.x1 + margin < 256 && b.y1 + margin < 256,
        "bbox {},{}",
        b.x1,
        b.y1
    );
    let longest = (b.x1 - b.x0).max(b.y1 - b.y0);
    assert!(longest >= 160, "object fills only {longest} px");
    let (cx, cy) = ((b.x0 + b.x1) as i32 / 2, (b.y0 + b.y1) as i32 / 2);
    assert!(
        (cx - 128).abs() <= 12 && (cy - 128).abs() <= 12,
        "centre {cx},{cy}"
    );
}

fn quad_obj() -> &'static str {
    "mtllib m.mtl\nv -1 -1 0\nv 1 -1 0\nv 1 1 0\nv -1 1 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nvn 0 0 1\nusemtl a\nf 1/1/1 2/2/1 3/3/1 4/4/1\n"
}

#[test]
fn obj_with_mtl_texture() {
    let png = png_rgba(4, 4, |_, _| [255, 0, 0, 255]);
    let mtl = "newmtl a\nKd 1 1 1\nmap_Kd tex.png\n";
    let log = RefCell::new(Vec::<String>::new());
    let fetch = |n: &str| {
        log.borrow_mut().push(n.to_string());
        match n {
            "m.mtl" => Ok(mtl.as_bytes().to_vec()),
            "tex.png" => Ok(png.clone()),
            _ => Err("nope".into()),
        }
    };
    let r = render_obj(quad_obj().as_bytes(), &fetch, &opts()).unwrap();
    assert_eq!(
        *log.borrow(),
        vec!["m.mtl".to_string(), "tex.png".to_string()]
    );
    let b = lit_bbox(&r).unwrap();
    let p = px(&r, (b.x0 + b.x1) / 2, (b.y0 + b.y1) / 2);
    assert!(p[0] > 100 && p[1] < 30 && p[2] < 30, "textured pixel {p:?}");

    // missing MTL: base grey, with a warning
    let nofetch = |_: &str| Err("missing".to_string());
    let (g, warn) = render_obj_report(quad_obj().as_bytes(), &nofetch, &opts()).unwrap();
    assert!(!warn.is_empty());
    let b = lit_bbox(&g).unwrap();
    let p = px(&g, (b.x0 + b.x1) / 2, (b.y0 + b.y1) / 2);
    assert!(
        p[0] == p[1] && p[1] == p[2] && p[0] > 60,
        "grey pixel {p:?}"
    );
}

#[test]
fn deterministic_pixels() {
    let m = unit_cube();
    let json = gltf_data_uri(&m, &GltfOpts::default());
    for ss in [1, 2] {
        let o = ModelOptions { ss, ..opts() };
        let a = render_gltf(json.as_bytes(), &no_fetch, &o).unwrap();
        let b = render_gltf(json.as_bytes(), &no_fetch, &o).unwrap();
        assert_eq!(a, b, "gltf ss {ss}");
        let a = render_obj(quad_obj().as_bytes(), &|_: &str| Err("x".into()), &o).unwrap();
        let b = render_obj(quad_obj().as_bytes(), &|_: &str| Err("x".into()), &o).unwrap();
        assert_eq!(a, b, "obj ss {ss}");
    }
    let peaks: Vec<[f32; 2]> = (0..100)
        .map(|i| {
            let v = (i as f32 / 5.0).sin();
            [-v.abs(), v.abs()]
        })
        .collect();
    assert_eq!(
        asset_render::waveform::render_waveform(&peaks, 128, 64),
        asset_render::waveform::render_waveform(&peaks, 128, 64)
    );
    assert_eq!(
        asset_render::placeholder::placeholder("model", "FBX", 128),
        asset_render::placeholder::placeholder("model", "FBX", 128)
    );
    let ttf = std::fs::read("tests/fixtures/wp42/mini.ttf").unwrap();
    assert_eq!(
        asset_render::font_sample::render_font_sample(&ttf, 128),
        asset_render::font_sample::render_font_sample(&ttf, 128)
    );
    let img = png_rgba(40, 30, |x, y| [(x * 6) as u8, (y * 8) as u8, 9, 255]);
    assert_eq!(
        image2d::thumb_image(&img, "png", 128, 1 << 24),
        image2d::thumb_image(&img, "png", 128, 1 << 24)
    );
    let cells: Vec<SheetCell> = (0..5)
        .map(|i| SheetCell {
            image: Ok(noise_raster(64, 64, i + 1)),
        })
        .collect();
    let so = SheetOptions {
        cell: 96,
        columns: None,
        background: Background::Checker,
        numbers: true,
    };
    assert_eq!(
        compose(&cells, &so).unwrap().png,
        compose(&cells, &so).unwrap().png
    );
    let r = noise_raster(32, 32, 3);
    assert_eq!(encode_thumb(&r), encode_thumb(&r));
}

/// PNG with a valid IHDR announcing `w`×`h` and no image data.
fn png_header_only(w: u32, h: u32) -> Vec<u8> {
    fn crc32(data: &[u8]) -> u32 {
        let mut c = 0xFFFF_FFFFu32;
        for b in data {
            c ^= *b as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 {
                    0xEDB8_8320 ^ (c >> 1)
                } else {
                    c >> 1
                };
            }
        }
        !c
    }
    let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    let mut ihdr = Vec::new();
    ihdr.extend(w.to_be_bytes());
    ihdr.extend(h.to_be_bytes());
    ihdr.extend([8, 6, 0, 0, 0]);
    let mut chunk = b"IHDR".to_vec();
    chunk.extend(&ihdr);
    out.extend(13u32.to_be_bytes());
    out.extend(&chunk);
    out.extend(crc32(&chunk).to_be_bytes());
    let mut idat = b"IDAT".to_vec();
    idat.extend([0u8; 8]);
    out.extend(8u32.to_be_bytes());
    out.extend(&idat);
    out.extend(crc32(&idat).to_be_bytes());
    out
}

#[test]
fn limits_refuse() {
    let m = unit_cube();
    let json = gltf_data_uri(
        &m,
        &GltfOpts {
            accessor_count_override: Some(1 << 31),
            ..Default::default()
        },
    );
    match render_gltf(json.as_bytes(), &no_fetch, &opts()) {
        Err(RenderError::Limit(_)) => {}
        other => panic!("expected Limit, got {other:?}"),
    }
    // 20k x 20k texture header: untextured render plus a warning
    let q = quad(false);
    let bin = bin_of(&q);
    let json = gltf_json(
        &q,
        bin.len(),
        &GltfOpts {
            image_uri: Some("big.png"),
            ..Default::default()
        },
    );
    let big = png_header_only(20_000, 20_000);
    let fetch = |n: &str| {
        if n == "mesh.bin" {
            Ok(bin.clone())
        } else {
            Ok(big.clone())
        }
    };
    let (r, warn) = render_gltf_report(json.as_bytes(), &fetch, &opts()).unwrap();
    assert!(r.coverage() > 0.05);
    assert_eq!(warn.len(), 1, "{warn:?}");
    assert!(warn[0].contains("limit"), "{warn:?}");
    // same for the 2D path
    assert!(matches!(
        image2d::thumb_image(&big, "png", 128, 16 * 1024 * 1024),
        Err(RenderError::Limit(_))
    ));
}

#[test]
fn image_thumbs_pixel_art() {
    // 16x16 sprite -> 128, each source pixel an 8x8 block
    let sprite = png_rgba(16, 16, |x, y| {
        [(x * 16) as u8, (y * 16) as u8, ((x + y) * 8) as u8, 255]
    });
    let t = image2d::thumb_image(&sprite, "png", 128, 1 << 24).unwrap();
    assert_eq!((t.width, t.height), (128, 128));
    for y in 0..128 {
        for x in 0..128 {
            let want = [
                ((x / 8) * 16) as u8,
                ((y / 8) * 16) as u8,
                (((x / 8) + (y / 8)) * 8) as u8,
                255,
            ];
            assert_eq!(px(&t, x, y), want, "at {x},{y}");
        }
    }
    // 1024x512 single-pixel checkerboard -> 128x64, triangle filter averages to grey
    let photo = png_rgba(1024, 512, |x, y| {
        if (x + y) % 2 == 0 {
            [0, 0, 0, 255]
        } else {
            [255, 255, 255, 255]
        }
    });
    let t = image2d::thumb_image(&photo, "png", 128, 1 << 24).unwrap();
    assert_eq!((t.width, t.height), (128, 64));
    for y in 4..60 {
        for x in 4..124 {
            let v = px(&t, x, y)[0];
            assert!(
                (96..=160).contains(&v),
                "pixel {x},{y} = {v} is not filtered"
            );
        }
    }
    // animated GIF: first frame
    let mut gif = Vec::new();
    {
        use image::codecs::gif::GifEncoder;
        let mut enc = GifEncoder::new(&mut gif);
        for c in [[255u8, 0, 0, 255], [0, 0, 255, 255]] {
            let f = image::Frame::new(image::RgbaImage::from_pixel(8, 8, image::Rgba(c)));
            enc.encode_frame(f).unwrap();
        }
    }
    let t = image2d::thumb_image(&gif, "gif", 64, 1 << 24).unwrap();
    assert_eq!((t.width, t.height), (64, 64));
    let p = px(&t, 10, 10);
    assert!(
        p[0] > 200 && p[2] < 50,
        "first frame must be red, got {p:?}"
    );
    // garbage is Malformed, unknown format Unsupported
    assert!(matches!(
        image2d::thumb_image(b"not an image at all", "png", 128, 1 << 24),
        Err(RenderError::Malformed(_))
    ));
    assert!(matches!(
        image2d::thumb_image(b"xx", "xyz", 128, 1 << 24),
        Err(RenderError::Unsupported(_))
    ));
}

#[test]
fn waveform_shape() {
    use asset_render::waveform::render_waveform;
    let peaks: Vec<[f32; 2]> = (0..256)
        .map(|i| {
            let a = (i as f32 * std::f32::consts::TAU / 64.0).sin().abs() * 0.9;
            [-a, a]
        })
        .collect();
    let r = render_waveform(&peaks, 256, 128);
    assert_eq!((r.width, r.height), (256, 128));
    let lit = |x: u32, y: u32| px(&r, x, y)[3] > 0;
    for x in 0..256 {
        for y in 0..64 {
            assert_eq!(lit(x, y), lit(x, 127 - y), "asymmetric at {x},{y}");
        }
        assert!(lit(x, 63) && lit(x, 64), "centre line missing at {x}");
    }
    assert!(r.coverage() > 0.05);
    // silence: only the centre line
    let silent = vec![[0.0f32, 0.0]; 256];
    let r = render_waveform(&silent, 256, 128);
    for y in 0..128 {
        for x in 0..256 {
            assert_eq!(
                px(&r, x, y)[3] > 0,
                y == 63 || y == 64,
                "silence at {x},{y}"
            );
        }
    }
    // no peaks at all is silence too
    assert!(render_waveform(&[], 64, 32).coverage() > 0.0);
}

#[test]
fn font_sample_renders() {
    let ttf = std::fs::read("tests/fixtures/wp42/mini.ttf").unwrap();
    let r = asset_render::font_sample::render_font_sample(&ttf, 256).unwrap();
    assert_eq!((r.width, r.height), (256, 128));
    assert!(r.coverage() > 0.01, "coverage {}", r.coverage());
    // black on transparent
    assert!(r
        .rgba
        .chunks_exact(4)
        .all(|p| p[3] == 0 || (p[0] == 0 && p[1] == 0 && p[2] == 0)));
    let garbage: Vec<u8> = (0..4000u32)
        .map(|i| (i.wrapping_mul(2654435761) >> 24) as u8)
        .collect();
    assert!(matches!(
        asset_render::font_sample::render_font_sample(&garbage, 256),
        Err(RenderError::Malformed(_))
    ));
    assert!(matches!(
        asset_render::font_sample::render_font_sample(b"", 256),
        Err(RenderError::Malformed(_))
    ));
}

fn snapshot_path() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/wp42/draw_text_fbx12.png")
}

#[test]
fn placeholder_and_glyphs() {
    for media in [
        "model", "image", "audio", "font", "source", "document", "archive", "other",
    ] {
        for size in [64, 128, 256] {
            let p = asset_render::placeholder::placeholder(media, "FBX", size);
            assert_eq!((p.width, p.height), (size, size));
            assert!(p.coverage() > 0.99, "{media} tile is opaque");
            // the badge and pictogram change pixels away from the flat tile colour
            let distinct: std::collections::BTreeSet<[u8; 4]> = p
                .rgba
                .chunks_exact(4)
                .map(|c| [c[0], c[1], c[2], c[3]])
                .collect();
            assert!(
                distinct.len() >= 3,
                "{media}@{size}: {} colours",
                distinct.len()
            );
        }
    }
    let err = asset_render::placeholder::placeholder("other", "ERR", 128);
    let ok = asset_render::placeholder::placeholder("other", "ZIP", 128);
    assert_ne!(err, ok);

    // draw_text snapshot
    assert_eq!(text_width("FBX 12", 1), 6 * 6 - 1);
    assert_eq!(text_width("", 3), 0);
    let mut r = Raster::new(text_width("FBX 12", 2) + 4, 7 * 2 + 4);
    draw_text(&mut r, 2, 2, 2, [255, 255, 255, 255], "FBX 12");
    let png = encode_png(&r);
    let path = snapshot_path();
    if std::env::var("UPDATE_SNAPSHOTS").is_ok() {
        std::fs::write(&path, &png).unwrap();
    }
    let want =
        decode_thumb(&std::fs::read(&path).expect("snapshot PNG (UPDATE_SNAPSHOTS=1 to create)"))
            .unwrap();
    assert_eq!(r, want);
    // spot checks that do not depend on the snapshot: 'F' top bar and stem at scale 2
    let lit = |x: u32, y: u32| px(&r, x, y)[3] > 0;
    assert!(lit(2, 2) && lit(10, 2) && lit(2, 14) && !lit(10, 14));
    // unsupported characters become '?'
    let (mut a, mut b) = (Raster::new(20, 12), Raster::new(20, 12));
    draw_text(&mut a, 1, 1, 1, [255; 4], "?");
    draw_text(&mut b, 1, 1, 1, [255; 4], "~");
    assert_eq!(a, b);
}

#[test]
fn sheet_layout_and_limits() {
    // 48 noisy cells at 256: the sheet must stay within 2048 px and 2 MB, so the cell shrinks
    let cells: Vec<SheetCell> = (0..48)
        .map(|i| SheetCell {
            image: Ok(noise_raster(256, 256, i + 1)),
        })
        .collect();
    let o = SheetOptions {
        cell: 256,
        columns: None,
        background: Background::Checker,
        numbers: true,
    };
    let s = compose(&cells, &o).unwrap();
    assert!(
        s.width <= 2048 && s.height <= 2048,
        "{}x{}",
        s.width,
        s.height
    );
    assert!(s.png.len() <= 2 * 1024 * 1024, "{} bytes", s.png.len());
    assert!(s.cell < 256, "cell {} should have shrunk for noise", s.cell);
    assert_eq!(s.columns, 7);
    let back = decode_thumb(&s.png).unwrap();
    assert_eq!((back.width, back.height), (s.width, s.height));

    // smooth cells fit at full size: 7 columns x 7 rows x 256 = 1792
    let smooth: Vec<SheetCell> = (0..48)
        .map(|i| SheetCell {
            image: Ok({
                let mut r = Raster::new(256, 256);
                for y in 0..256 {
                    for x in 0..256 {
                        let o = (y * 256 + x) * 4;
                        r.rgba[o..o + 4].copy_from_slice(&[(i * 5) as u8, 90, 160, 255]);
                    }
                }
                r
            }),
        })
        .collect();
    let s = compose(&smooth, &o).unwrap();
    assert_eq!((s.cell, s.columns, s.width, s.height), (256, 7, 1792, 1792));

    // one cell at 512
    let one = vec![SheetCell {
        image: Ok(noise_raster(512, 512, 9)),
    }];
    let s = compose(
        &one,
        &SheetOptions {
            cell: 512,
            columns: None,
            background: Background::White,
            numbers: true,
        },
    )
    .unwrap();
    assert_eq!((s.cell, s.columns, s.width, s.height), (512, 1, 512, 512));

    // numbers 1..48 in reading order: the number badge of cell i sits at its top-left, so a
    // sheet with numbers differs from one without exactly inside those badges
    let flat = |n: usize| -> Vec<SheetCell> {
        (0..n)
            .map(|_| SheetCell {
                image: Ok(Raster::new(64, 64)),
            })
            .collect()
    };
    let with = compose(
        &flat(6),
        &SheetOptions {
            cell: 96,
            columns: Some(3),
            background: Background::White,
            numbers: true,
        },
    )
    .unwrap();
    let without = compose(
        &flat(6),
        &SheetOptions {
            cell: 96,
            columns: Some(3),
            background: Background::White,
            numbers: false,
        },
    )
    .unwrap();
    let (a, b) = (
        decode_thumb(&with.png).unwrap(),
        decode_thumb(&without.png).unwrap(),
    );
    assert_eq!((a.width, a.height), (288, 192));
    for i in 0..6u32 {
        let (cx, cy) = ((i % 3) * 96, (i / 3) * 96);
        let mut changed = false;
        for y in 0..20 {
            for x in 0..20 {
                changed |= px(&a, cx + x, cy + y) != px(&b, cx + x, cy + y);
            }
        }
        assert!(changed, "cell {} has no number badge", i + 1);
        // and nothing changed in the bottom right of the cell
        assert_eq!(px(&a, cx + 90, cy + 90), px(&b, cx + 90, cy + 90));
    }
    // two-digit numbers draw wider badges than one-digit numbers
    assert!(text_width("48", 1) > text_width("4", 1));

    // an Err cell shows the ERR placeholder, a good cell does not
    let mut mixed = flat(2);
    mixed[1] = SheetCell {
        image: Err("boom".into()),
    };
    let o2 = SheetOptions {
        cell: 128,
        columns: Some(2),
        background: Background::Dark,
        numbers: false,
    };
    let s = compose(&mixed, &o2).unwrap();
    let img = decode_thumb(&s.png).unwrap();
    let errcell: Vec<u8> = (0..128u32)
        .flat_map(|y| (128..256u32).flat_map(move |x| [x, y]))
        .map(|v| v as u8)
        .collect();
    let _ = errcell;
    let reference = asset_render::placeholder::placeholder("other", "ERR", 128 - 2 * 4);
    // the placeholder is centred with padding 4 inside the cell
    assert_eq!(px(&img, 128 + 4 + 20, 4 + 20), px(&reference, 20, 20));

    // limits
    assert!(compose(&[], &o).is_err());
    let many: Vec<SheetCell> = (0..49)
        .map(|_| SheetCell {
            image: Ok(Raster::new(8, 8)),
        })
        .collect();
    assert!(compose(&many, &o).is_err());
}

#[test]
fn webp_roundtrip() {
    // a smooth, partly transparent image (thumbnails are renders, not noise)
    let mut r = Raster::new(256, 256);
    for y in 0..256u32 {
        for x in 0..256u32 {
            let o = ((y * 256 + x) * 4) as usize;
            let inside = (x as i32 - 128).pow(2) + (y as i32 - 128).pow(2) < 100 * 100;
            if inside {
                r.rgba[o..o + 4].copy_from_slice(&[(x) as u8, (y) as u8, 128, 255]);
            }
        }
    }
    let bytes = encode_thumb(&r);
    assert!(bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP");
    let back = decode_thumb(&bytes).unwrap();
    assert_eq!((back.width, back.height), (256, 256));
    let e = mean_abs(&r, &back);
    assert!(e < 6.0, "mean abs error {e}");
    // PNG path is lossless
    assert_eq!(decode_thumb(&encode_png(&r)).unwrap(), r);
    assert!(decode_thumb(b"garbage").is_err());
}
