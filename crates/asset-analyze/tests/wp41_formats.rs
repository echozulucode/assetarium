//! WP-41 acceptance: per-format analyzers over synthetic fixtures (§19.2).

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use asset_analyze::{AnalysisStatus, Limits};
use serde_json::{json, Value};

#[path = "fixtures/wp41/common.rs"]
mod common;
use common::*;

// ------------------------------------------------------------------ counting allocator

struct Counting;

thread_local! {
    static MAX_ALLOC: Cell<usize> = const { Cell::new(0) };
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let _ = MAX_ALLOC.try_with(|m| m.set(m.get().max(l.size())));
        System.alloc(l)
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        let _ = MAX_ALLOC.try_with(|m| m.set(m.get().max(l.size())));
        System.alloc_zeroed(l)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        System.dealloc(p, l)
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        let _ = MAX_ALLOC.try_with(|m| m.set(m.get().max(n)));
        System.realloc(p, l, n)
    }
}

#[global_allocator]
static A: Counting = Counting;

// ------------------------------------------------------------------ glTF

fn model_summary(f: &Value) -> Value {
    json!({
        "meshes": f["meshes"], "primitives": f["primitives"], "vertices": f["vertices"],
        "triangles": f["triangles"], "bounds": f["bounds"],
    })
}

#[test]
fn gltf_counts_and_bounds() {
    let bin = geo_bin();
    let text = serde_json::to_vec(&geo_json(Some("geo.bin"))).unwrap();
    let files = Files::new(&[("geo.bin", bin.clone())]);
    let e = run("gltf", "geo", &text, &files);
    assert_ok(&e);
    let f = facts(&e);
    assert_eq!(f["container"], "gltf");
    assert_eq!(f["meshes"], 1);
    assert_eq!(f["primitives"], 2);
    assert_eq!(f["vertices"], 9);
    assert_eq!(f["triangles"], 5); // 6 indices -> 2, strip of 5 -> 3
                                   // parent translates by +10 on x; primitive B's box is read from the buffer
    assert_eq!(f["bounds"], json!([[10.0, 0.0, 0.0], [11.0, 1.0, 2.0]]));
    assert_eq!(e.index.triangles, Some(5));
    assert_eq!(e.index.clips, Some(0));
    assert_eq!(files.requested(), vec!["geo.bin"]);

    // The same model as a GLB (embedded BIN chunk): same counts and bounds.
    let g = glb(&geo_json(None), Some(&bin));
    let eg = run("glb", "geo", &g, &Files::new(&[]));
    assert_ok(&eg);
    assert_eq!(eg.facts["container"], "glb");
    assert_eq!(model_summary(&eg.facts), model_summary(f));

    // The extension does not decide: GLB bytes under a .gltf name are still a GLB.
    let eg2 = run("gltf", "geo", &g, &Files::new(&[]));
    assert_eq!(eg2.facts["container"], "glb");
}

#[test]
fn gltf_skin_clips_rig() {
    let bytes = serde_json::to_vec(&skinned_json()).unwrap();
    let files = Files::new(&[("skin.bin", vec![0u8; 80])]);
    let e = run("gltf", "skin", &bytes, &files);
    assert_ok(&e);
    let f = facts(&e);
    assert_eq!(f["skins"], 1);
    assert_eq!(f["joints"], json!(["Root", "upperarm.l", "mixamorig:Hand"]));
    let clips = f["clips"].as_array().unwrap();
    assert_eq!(clips.len(), 1, "the clip with 0 channels is not listed");
    assert_eq!(clips[0]["name"], "Idle");
    assert_eq!(clips[0]["channels"], 1);
    assert!((clips[0]["duration_s"].as_f64().unwrap() - 1.5).abs() < 1e-6);
    assert_eq!(e.index.clips, Some(1));
    let expected = asset_analyze::rig::rig_signature(["root", "upperarml", "hand"]);
    assert!(expected.as_deref().unwrap().starts_with("rig:"));
    assert_eq!(e.index.rig, expected);
    // the same signature from the raw names (normalization is shared)
    assert_eq!(
        e.index.rig,
        asset_analyze::rig::rig_signature(["Root", "upperarm.l", "mixamorig:Hand"])
    );
}

#[test]
fn gltf_fetch_is_the_only_io() {
    let mut j = geo_json(Some("geo.bin"));
    j["images"] = json!([
        {"uri": "data:image/png;base64,iVBORw0KGgo="},
        {"uri": "tex.png"},
        {"uri": "missing.png"},
        {"uri": "tex.png"}
    ]);
    let bytes = serde_json::to_vec(&j).unwrap();
    let files = Files::new(&[("geo.bin", geo_bin()), ("tex.png", vec![1, 2, 3])]);
    let e = run("gltf", "m", &bytes, &files);
    assert_ok(&e);
    let req = files.requested();
    assert!(req.iter().all(|u| !u.starts_with("data:")), "{req:?}");
    assert!(req.contains(&"geo.bin".to_string()));
    assert!(req.contains(&"tex.png".to_string()));
    assert!(req.contains(&"missing.png".to_string()));
    assert_eq!(
        req.iter().filter(|u| *u == "tex.png").count(),
        1,
        "one fetch per uri"
    );
    let t = e.facts["textures"].as_array().unwrap();
    assert_eq!(t.len(), 4);
    assert_eq!(
        (t[0]["embedded"].as_bool(), t[0]["found"].as_bool()),
        (Some(true), Some(true))
    );
    assert_eq!(
        (t[1]["uri"].as_str(), t[1]["found"].as_bool()),
        (Some("tex.png"), Some(true))
    );
    assert_eq!(t[2]["uri"], "missing.png");
    assert_eq!(
        t[2]["found"], false,
        "fetch error: not found, analysis still ok"
    );
}

#[test]
fn gltf_uri_hostile() {
    let hostile = [
        "../x.bin",
        "/etc/passwd",
        "C:\\x",
        "\\\\srv\\s",
        "file:///x",
    ];
    let mut j = geo_json(Some("../x.bin"));
    j["images"] = Value::Array(hostile.iter().map(|u| json!({ "uri": u })).collect());
    let bytes = serde_json::to_vec(&j).unwrap();
    let files = Files::new(&[]);
    let e = run("gltf", "m", &bytes, &files);
    assert_ne!(e.status, AnalysisStatus::Failed, "{:?}", e.reason);
    let req = files.requested();
    for u in hostile {
        assert!(
            req.contains(&u.to_string()),
            "{u} not passed to fetch as written: {req:?}"
        );
    }
    assert!(e.facts["textures"]
        .as_array()
        .unwrap()
        .iter()
        .all(|t| t["found"] == false));
}

// ------------------------------------------------------------------ OBJ / MTL

const MTL: &str = "# materials\nnewmtl Red\nKd 1 0 0\nmap_Kd -s 1 1 1 -o 0 0 diffuse red.png\n\
bump -bm 0.5 normal map.png\ndisp -mm 0 1 disp.png\nnorm n.png\nrefl -type sphere sky.png\n\
newmtl Blue\nmap_Ka -blendu off -clamp on a.png\n";

#[test]
fn obj_mtl_counts() {
    let obj = "mtllib my materials.mtl\no Thing\nv 0 0 0\nv 2 0 0\nv 2 3 0\nv 0 3 -1\nv 1 1 1\n\
vt 0 0\nvt 1 0\nvn 0 0 1\nusemtl Red\nf 1 2 3 4\nf 1/1/1 2/2/1 3/1/1\nusemtl Blue\nf 3 4 5\nusemtl Red\n";
    let files = Files::new(&[
        ("my materials.mtl", MTL.as_bytes().to_vec()),
        ("diffuse red.png", vec![0]),
        ("normal map.png", vec![0]),
    ]);
    let e = run("obj", "thing", obj.as_bytes(), &files);
    assert_ok(&e);
    let f = facts(&e);
    assert_eq!(f["container"], "obj");
    assert_eq!(f["vertices"], 5);
    assert_eq!(f["triangles"], 4); // quad = 2, + 1 + 1
    assert_eq!(f["materials"], json!(["Red", "Blue"]));
    assert_eq!(f["bounds"], json!([[0.0, 0.0, -1.0], [2.0, 3.0, 1.0]]));
    assert_eq!(f["meshes"], 1);
    // mtllib with spaces: the whole rest of the line, found by fetch
    assert_eq!(files.requested()[0], "my materials.mtl");
    let tex = f["textures"].as_array().unwrap();
    let found = |u: &str| {
        tex.iter()
            .find(|t| t["uri"] == u)
            .map(|t| t["found"].as_bool().unwrap())
    };
    assert_eq!(found("diffuse red.png"), Some(true));
    assert_eq!(found("normal map.png"), Some(true));
    assert_eq!(found("disp.png"), Some(false));

    // mtllib split on whitespace when the joined name does not exist
    let files = Files::new(&[("a.mtl", MTL.as_bytes().to_vec())]);
    let e = run("obj", "t", b"mtllib a.mtl b.mtl\nv 0 0 0\n", &files);
    assert_ok(&e);
    assert_eq!(
        files.requested()[..2],
        ["a.mtl b.mtl".to_string(), "a.mtl".to_string()]
    );
    assert!(!e.facts["textures"].as_array().unwrap().is_empty());
}

#[test]
fn mtl_maps_skip_options_by_arity() {
    let e = run("mtl", "m", MTL.as_bytes(), &Files::new(&[]));
    assert_ok(&e);
    let m = e.facts["materials"].as_array().unwrap();
    assert_eq!(m.len(), 2);
    assert_eq!(m[0]["name"], "Red");
    assert_eq!(
        m[0]["maps"],
        json!({"map_Kd": "diffuse red.png", "bump": "normal map.png", "disp": "disp.png",
               "norm": "n.png", "refl": "sky.png"})
    );
    assert_eq!(m[1]["maps"], json!({"map_Ka": "a.png"}));
}

// ------------------------------------------------------------------ FBX

fn check_fbx_scene(e: &asset_analyze::AnalysisEnvelope, binary: bool) {
    assert_ok(e);
    let f = facts(e);
    assert_eq!(f["binary"], binary);
    assert_eq!(f["geometries"], 2, "the Shape geometry is not a mesh");
    assert_eq!(
        f["vertices"], 108,
        "8 uncompressed + 100 from a compressed header, never inflated"
    );
    assert_eq!(f["materials"], json!(["Metal"]));
    let t = f["textures"].as_array().unwrap();
    assert_eq!(
        t.len(),
        2,
        "Texture and Video with the same file are one reference: {t:?}"
    );
    assert_eq!(t[0]["relative"], "knight_texture.png");
    assert_eq!(
        t[0]["file_name"], "knight_texture.png",
        "FileName reduced to its final component"
    );
    assert_eq!(t[0]["lookup"], "knight_texture.png");
    assert_eq!(t[1]["relative"], Value::Null);
    assert_eq!(t[1]["lookup"], "only_abs.png");
    let json_text = e.facts.to_string();
    assert!(
        !json_text.contains("Users") && !json_text.contains("C:\\") && !json_text.contains("D:/")
    );
    assert_eq!(f["bones"], json!(["mixamorig:Hips", "upperarm.l"]));
    assert_eq!(
        f["clips"],
        json!(["Idle"]),
        "only the stack that reaches a curve"
    );
    assert_eq!(f["up_axis"], 1);
    assert_eq!(f["unit_scale"], 2.5);
    assert_eq!(e.index.clips, Some(1));
    assert_eq!(
        e.index.rig,
        asset_analyze::rig::rig_signature(["hips", "upperarml"])
    );
}

#[test]
fn fbx_binary_7400_and_7500() {
    for (version, expected_version) in [(7400u32, 7400), (7500, 7500)] {
        let bytes = fbx_binary(version, &fbx_scene());
        let e = run("fbx", "k", &bytes, &Files::new(&[]));
        check_fbx_scene(&e, true);
        assert_eq!(facts(&e)["version"], expected_version);
        // 4 exact (two quads) + 300 / 3 estimated from the compressed header
        assert_eq!(facts(&e)["triangles_est"], 104);
    }
}

#[test]
fn fbx_ascii() {
    let e = run("fbx", "k", fbx_ascii_scene().as_bytes(), &Files::new(&[]));
    check_fbx_scene(&e, false);
    assert_eq!(facts(&e)["version"], 7400);
}

// ------------------------------------------------------------------ images

#[test]
fn image_facts_each_format() {
    use image::{DynamicImage, ImageFormat as F};
    let rgba = rgba_img(8, 4, |x, y| {
        if x < 4 {
            [200, 10, 10, 255]
        } else {
            [10, 10 + y as u8, 200, 128]
        }
    });
    let opaque = DynamicImage::ImageRgb8(DynamicImage::ImageRgba8(rgba.clone()).to_rgb8());
    let cases: Vec<(&str, F, DynamicImage, bool, bool)> = vec![
        (
            "png",
            F::Png,
            DynamicImage::ImageRgba8(rgba.clone()),
            true,
            true,
        ),
        ("jpg", F::Jpeg, opaque.clone(), false, false),
        (
            "webp",
            F::WebP,
            DynamicImage::ImageRgba8(rgba.clone()),
            true,
            true,
        ),
        (
            "gif",
            F::Gif,
            DynamicImage::ImageRgba8(rgba.clone()),
            true,
            true,
        ),
        ("bmp", F::Bmp, opaque.clone(), false, false),
        (
            "tga",
            F::Tga,
            DynamicImage::ImageRgba8(rgba.clone()),
            true,
            true,
        ),
    ];
    for (ext, fmt, img, has_alpha, alpha_used) in cases {
        let bytes = encode(&img, fmt);
        let e = run(ext, "pic", &bytes, &Files::new(&[]));
        assert_eq!(
            e.status,
            AnalysisStatus::Ok,
            "{ext}: {:?} {:?}",
            e.reason,
            e.facts
        );
        let f = facts(&e);
        let want = match ext {
            "jpg" => "jpeg",
            x => x,
        };
        assert_eq!(f["format"], want, "{ext}");
        assert_eq!(
            (f["width"].as_u64(), f["height"].as_u64()),
            (Some(8), Some(4)),
            "{ext}"
        );
        if ext != "gif" {
            // (the GIF encoder reduces alpha to on/off; only the other formats are exact)
            assert_eq!(f["has_alpha"], has_alpha, "{ext}");
            assert_eq!(f["alpha_used"], alpha_used, "{ext}");
        }
        assert_eq!(f["frames"], 1, "{ext}");
        assert_eq!((e.index.width, e.index.height), (Some(8), Some(4)));
        if ext == "png" || ext == "bmp" || ext == "tga" || ext == "webp" {
            let n = f["palette_colours"].as_u64().unwrap();
            assert!((1..=256).contains(&n), "{ext} palette {n}");
        }
    }
    // exact palette count for a 3-colour PNG, 8-bit depth from the header
    let img = rgba_img(6, 6, |x, _| {
        [[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]][(x % 3) as usize]
    });
    let e = run(
        "png",
        "p",
        &encode(&DynamicImage::ImageRgba8(img), F::Png),
        &Files::new(&[]),
    );
    assert_eq!(facts(&e)["palette_colours"], 3);
    assert_eq!(facts(&e)["bit_depth"], 8);
}

#[test]
fn gif_frames_are_counted_without_decoding() {
    use image::codecs::gif::GifEncoder;
    use image::{Delay, Frame};
    let mut buf = Vec::new();
    {
        let mut enc = GifEncoder::new(&mut buf);
        for i in 0..3u8 {
            let img = rgba_img(4, 4, |_, _| [i * 80, 0, 0, 255]);
            enc.encode_frame(Frame::from_parts(
                img,
                0,
                0,
                Delay::from_numer_denom_ms(100, 1),
            ))
            .unwrap();
        }
    }
    let e = run("gif", "anim", &buf, &Files::new(&[]));
    assert_ok(&e);
    assert_eq!(facts(&e)["frames"], 3);
}

#[test]
fn image_header_limit_before_decode() {
    let bytes = png_header_only(65_536, 65_536);
    MAX_ALLOC.with(|m| m.set(0));
    let e = run("png", "huge", &bytes, &Files::new(&[]));
    let biggest = MAX_ALLOC.with(|m| m.get());
    assert_eq!(e.status, AnalysisStatus::Failed);
    assert_eq!(e.reason.as_deref(), Some("limit:pixels"));
    assert!(biggest <= 64 * 1024 * 1024, "largest allocation {biggest}");
    // the longest side alone is enough
    let e = run("png", "wide", &png_header_only(20_000, 2), &Files::new(&[]));
    assert_eq!(e.status, AnalysisStatus::Failed);
    // a sane header with broken pixel data keeps the header facts
    let e = run("png", "broken", &png_header_only(16, 16), &Files::new(&[]));
    assert_eq!(e.status, AnalysisStatus::Partial);
    assert_eq!(e.index.width, Some(16));
}

// ------------------------------------------------------------------ sheets

#[test]
fn grid_by_name_hint_gutter() {
    use asset_analyze::sheet::{detect_grid, GridHints};
    let flat = |w: u32, h: u32, f: &dyn Fn(u32, u32) -> [u8; 4]| rgba_img(w, h, f).into_raw();

    // name: opaque 64x32 tileset, 16x16 cells in distinct colours
    let px = flat(64, 32, &|x, y| {
        [(x / 16) as u8 * 40 + 10, (y / 16) as u8 * 100 + 10, 99, 255]
    });
    let g = detect_grid(
        &px,
        64,
        32,
        &GridHints {
            sizes: &[],
            name: "x_16x16",
        },
    )
    .expect("name");
    assert_eq!(
        (g.method.as_str(), g.tile_w, g.tile_h, g.cols, g.rows),
        ("name", 16, 16, 4, 2)
    );
    assert_eq!(g.confidence, 0.95);
    assert_eq!(
        g.non_empty, 7,
        "cell (0,0) has the background colour of pixel (0,0)"
    );
    // the token must divide the image
    assert!(detect_grid(
        &px,
        64,
        32,
        &GridHints {
            sizes: &[],
            name: "x_24x24"
        }
    )
    .is_none());

    // hint: 128x64 sheet, 24x24 sprites centred in 32 px cells, transparent elsewhere
    let px = flat(128, 64, &|x, y| {
        let (cx, cy) = (x % 32, y % 32);
        if (4..28).contains(&cx) && (4..28).contains(&cy) && (x / 32 + y / 32) % 3 != 2 {
            [200, 50, 50, 255]
        } else {
            [0, 0, 0, 0]
        }
    });
    let g = detect_grid(
        &px,
        128,
        64,
        &GridHints {
            sizes: &[16, 32, 48],
            name: "hero",
        },
    )
    .expect("hint");
    assert_eq!(
        (g.method.as_str(), g.tile_w, g.cols, g.rows),
        ("hint", 32, 4, 2)
    );
    assert_eq!(g.confidence, 0.9);
    assert_eq!(g.non_empty, 6, "cells where (col + row) % 3 == 2 are empty");
    // without the hint the same image is found by its gutters
    let g = detect_grid(
        &px,
        128,
        64,
        &GridHints {
            sizes: &[],
            name: "hero",
        },
    )
    .expect("gutter");
    assert_eq!(g.method, "gutter");
    assert_eq!(g.confidence, 0.8);

    // gutter: 16 px tiles, 1 px margin, 2 px transparent separators, 4 x 2
    let (w, h) = (1 + 4 * 16 + 3 * 2 + 1, 1 + 2 * 16 + 2 + 1);
    let px = flat(w, h, &|x, y| {
        let tile = |v: u32| {
            if v >= 1 {
                ((v - 1) % 18 < 16).then_some((v - 1) / 18)
            } else {
                None
            }
        };
        match (tile(x), tile(y)) {
            (Some(c), Some(r)) if c < 4 && r < 2 => [60 + c as u8 * 40, 60 + r as u8 * 80, 30, 255],
            _ => [0, 0, 0, 0],
        }
    });
    let g = detect_grid(
        &px,
        w,
        h,
        &GridHints {
            sizes: &[],
            name: "tiles",
        },
    )
    .expect("gutter");
    assert_eq!(g.method, "gutter");
    assert_eq!(
        (g.tile_w, g.tile_h, g.cols, g.rows, g.margin, g.spacing),
        (16, 16, 4, 2, 1, 2)
    );

    // a single sprite is not a sheet
    let px = flat(32, 32, &|x, y| {
        if (8..24).contains(&x) && (8..24).contains(&y) {
            [1, 2, 3, 255]
        } else {
            [0; 4]
        }
    });
    assert!(detect_grid(
        &px,
        32,
        32,
        &GridHints {
            sizes: &[16],
            name: "hero"
        }
    )
    .is_none());
    // deterministic, and a wrong buffer length never panics
    assert!(detect_grid(
        &px[..10],
        32,
        32,
        &GridHints {
            sizes: &[],
            name: ""
        }
    )
    .is_none());
}

#[test]
fn grid_reaches_the_index_through_analyze_image() {
    let img = rgba_img(64, 32, |x, y| {
        [(x / 16) as u8 * 40 + 10, (y / 16) as u8 * 100 + 10, 99, 255]
    });
    let bytes = encode(
        &image::DynamicImage::ImageRgba8(img),
        image::ImageFormat::Png,
    );
    let e = run("png", "tiles_16x16", &bytes, &Files::new(&[]));
    assert_ok(&e);
    assert_eq!(e.index.tile_size, Some(16));
    assert_eq!(e.index.cells, Some(8));
    assert_eq!(facts(&e)["grid"]["method"], "name");
}

// ------------------------------------------------------------------ atlases

#[test]
fn atlas_xml_and_json() {
    let xml = br#"<?xml version="1.0" encoding="UTF-8"?>
<TextureAtlas imagePath="sheet.png">
  <SubTexture name="a &amp; b.png" x="0" y="0" width="16" height="16"/>
  <SubTexture name="c.png" x="16" y="0" width="16" height="16"/>
</TextureAtlas>"#;
    let e = run("xml", "sheet", xml, &Files::new(&[]));
    assert_ok(&e);
    assert_eq!(e.facts["image"], "sheet.png");
    assert_eq!(
        e.facts["frames"][0],
        json!({"name": "a & b.png", "x": 0, "y": 0, "w": 16, "h": 16})
    );
    assert_eq!(e.facts["frames"].as_array().unwrap().len(), 2);
    assert_eq!((e.index.cells, e.index.tile_size), (Some(2), Some(16)));

    let hash = br#"{"frames": {"a.png": {"frame": {"x":1,"y":2,"w":3,"h":4}}, "b.png": {"frame": {"x":5,"y":6,"w":7,"h":8}}},
                    "meta": {"image": "atlas.png"}}"#;
    let e = run("json", "atlas", hash, &Files::new(&[]));
    assert_ok(&e);
    assert_eq!(e.facts["image"], "atlas.png");
    assert_eq!(e.facts["frames"].as_array().unwrap().len(), 2);
    let arr = br#"{"frames": [{"filename": "a.png", "frame": {"x":1,"y":2,"w":3,"h":4}}], "meta": {"image": "atlas.png"}}"#;
    let e = run("json", "atlas", arr, &Files::new(&[]));
    assert_ok(&e);
    assert_eq!(e.facts["frames"][0]["name"], "a.png");
    assert_eq!(e.facts["frames"][0]["h"], 4);

    for (ext, other) in [
        (
            "xml",
            &b"<svg xmlns='http://www.w3.org/2000/svg'><rect/></svg>"[..],
        ),
        ("json", &br#"{"name": "package", "version": "1.0.0"}"#[..]),
        ("json", &b"[1, 2, 3]"[..]),
        ("xml", &b"not xml at all"[..]),
    ] {
        let e = run(ext, "other", other, &Files::new(&[]));
        assert_eq!(e.status, AnalysisStatus::Failed, "{ext}");
        assert_eq!(e.reason.as_deref(), Some("not_an_atlas"));
    }

    // DTD and external entities are never expanded; billion laughs costs nothing
    let xxe = br#"<?xml version="1.0"?>
<!DOCTYPE TextureAtlas [
  <!ENTITY xxe SYSTEM "file:///etc/passwd">
  <!ENTITY lol "lol"><!ENTITY lol1 "&lol;&lol;&lol;&lol;&lol;&lol;&lol;&lol;&lol;&lol;">
  <!ENTITY lol2 "&lol1;&lol1;&lol1;&lol1;&lol1;&lol1;&lol1;&lol1;&lol1;&lol1;">
]>
<TextureAtlas imagePath="&xxe;"><SubTexture name="&lol2;" x="0" y="0" width="1" height="1"/></TextureAtlas>"#;
    let e = run("xml", "x", xxe, &Files::new(&[]));
    assert_ok(&e);
    assert_eq!(e.facts["image"], "&xxe;");
    assert_eq!(e.facts["frames"][0]["name"], "&lol2;");
}

// ------------------------------------------------------------------ audio

#[test]
fn audio_each_codec() {
    let cases = [
        ("wav", "sine_pcm16.wav", "pcm_s16le"),
        ("wav", "sine_adpcm.wav", "adpcm_ima_wav"),
        ("ogg", "sine.ogg", "vorbis"),
        ("mp3", "sine.mp3", "mp3"),
        ("flac", "sine.flac", "flac"),
    ];
    for (ext, file, codec) in cases {
        let bytes = fixture(file);
        let e = run(ext, "sine", &bytes, &Files::new(&[]));
        assert_eq!(
            e.status,
            AnalysisStatus::Ok,
            "{file}: {:?} {:?}",
            e.reason,
            e.facts
        );
        let f = facts(&e);
        assert_eq!(f["codec"], codec, "{file}");
        assert_eq!(f["sample_rate"], 8000, "{file}");
        assert_eq!(f["channels"], 1, "{file}");
        let ms = f["duration_ms"].as_u64().unwrap() as f64;
        assert!((ms - 1200.0).abs() <= 12.0, "{file}: {ms} ms");
        assert!(f["peak_dbfs"].as_f64().unwrap() < 0.0, "{file}");
        assert!(
            f["rms_dbfs"].as_f64().unwrap() < f["peak_dbfs"].as_f64().unwrap(),
            "{file}"
        );
        assert_eq!(f["truncated"], false);
        assert_eq!(e.index.channels, Some(1));

        // a 1-second decode limit: header facts, truncated, partial
        let limits = Limits {
            max_audio_seconds: 1,
            ..Limits::default()
        };
        let none = |_: &str| Err::<Vec<u8>, String>(String::new());
        let t = asset_analyze::analyze(ext, "sine", &bytes, &none, &limits).unwrap();
        assert_eq!(t.status, AnalysisStatus::Partial, "{file}");
        assert_eq!(t.facts["truncated"], true, "{file}");
        let tm = t.facts["duration_ms"].as_u64().unwrap() as f64;
        assert!(
            (tm - 1200.0).abs() <= 250.0,
            "{file}: truncated duration {tm}"
        );
    }
}

#[test]
fn audio_loop_points_from_wav_smpl() {
    let wav = wav_pcm16(8000, 1, &sine(8000, 0.5), Some((100, 3000)));
    let e = run("wav", "loop", &wav, &Files::new(&[]));
    assert_ok(&e);
    assert_eq!(e.facts["loop_points"], json!([100, 3000]));
    assert_eq!(e.facts["duration_ms"], 500);
    let plain = wav_pcm16(8000, 1, &sine(8000, 0.5), None);
    assert_eq!(
        run("wav", "x", &plain, &Files::new(&[])).facts["loop_points"],
        Value::Null
    );
}

#[test]
fn audio_peaks_deterministic() {
    for (ext, file) in [
        ("wav", "sine_pcm16.wav"),
        ("ogg", "sine.ogg"),
        ("mp3", "sine.mp3"),
        ("flac", "sine.flac"),
    ] {
        let bytes = fixture(file);
        let l = Limits::default();
        let a = asset_analyze::audio::peaks(&bytes, ext, 512, &l).unwrap();
        let b = asset_analyze::audio::peaks(&bytes, ext, 512, &l).unwrap();
        assert_eq!(a, b, "{file}");
        assert_eq!(a.len(), 512);
        assert!(
            a.iter()
                .all(|p| p[0] >= -1.0 && p[1] <= 1.0 && p[0] <= p[1]),
            "{file}"
        );
        assert!(
            a.iter().any(|p| p[1] > 0.1) && a.iter().any(|p| p[0] < -0.1),
            "{file}: a sine has peaks"
        );
    }
    let l = Limits::default();
    assert!(asset_analyze::audio::peaks(&fixture("sine.flac"), "flac", 8, &l).is_err());
    assert!(asset_analyze::audio::peaks(b"not audio", "wav", 64, &l).is_err());
}

// ------------------------------------------------------------------ fonts

#[test]
fn font_ttf_and_fnt() {
    let e = run("ttf", "mini", &fixture("mini.ttf"), &Files::new(&[]));
    assert_ok(&e);
    let f = facts(&e);
    assert_eq!(f["format"], "truetype");
    assert_eq!(f["family"], "Wp41 Mini");
    assert_eq!(f["subfamily"], "Regular");
    assert_eq!(f["units_per_em"], 1000);
    assert_eq!(f["glyphs"], 1 + 95 + 25 + 25);
    assert_eq!(f["monospace"], true);
    let cov: Vec<&str> = f["coverage"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert_eq!(cov, ["basic-latin", "greek", "digits"]);
    assert_eq!(e.index.family.as_deref(), Some("Wp41 Mini"));

    let text = "info face=\"Mini Font\" size=32 bold=0\ncommon lineHeight=36 pages=2\n\
page id=0 file=\"mini_0.png\"\npage id=1 file=\"mini 1.png\"\nchars count=2\nchar id=65 x=0\nchar id=66 x=1\n";
    let e = run("fnt", "mini", text.as_bytes(), &Files::new(&[]));
    assert_ok(&e);
    assert_eq!(e.facts["format"], "bmfont");
    assert_eq!(e.facts["family"], "Mini Font");
    assert_eq!(e.facts["size"], 32);
    assert_eq!(e.facts["pages"], json!(["mini_0.png", "mini 1.png"]));
    assert_eq!(e.facts["glyphs"], 2);

    // binary BMFont
    let mut b = b"BMF\x03".to_vec();
    let mut info = vec![0u8; 14];
    info[0..2].copy_from_slice(&24i16.to_le_bytes());
    info.extend(b"Bin Font\0");
    b.push(1);
    b.extend((info.len() as u32).to_le_bytes());
    b.extend(&info);
    let pages = b"b_0.png\0b_1.png\0";
    b.push(3);
    b.extend((pages.len() as u32).to_le_bytes());
    b.extend(pages);
    b.push(4);
    b.extend(40u32.to_le_bytes());
    b.extend(vec![0u8; 40]);
    let e = run("fnt", "bin", &b, &Files::new(&[]));
    assert_ok(&e);
    assert_eq!(e.facts["family"], "Bin Font");
    assert_eq!(e.facts["size"], 24);
    assert_eq!(e.facts["pages"], json!(["b_0.png", "b_1.png"]));
    assert_eq!(e.facts["glyphs"], 2);
}

// ------------------------------------------------------------------ rig signature

#[test]
fn rig_signature_vectors() {
    let v: Value = serde_json::from_slice(&fixture("rig_vectors.json")).unwrap();
    for c in v["normalize"].as_array().unwrap() {
        let input = c["input"].as_str().unwrap();
        assert_eq!(
            asset_analyze::rig::normalize_joint(input),
            c["expected"].as_str().unwrap(),
            "{input:?}"
        );
    }
    for c in v["signatures"].as_array().unwrap() {
        let joints: Vec<&str> = c["joints"]
            .as_array()
            .unwrap()
            .iter()
            .map(|j| j.as_str().unwrap())
            .collect();
        let want = c["expected"].as_str();
        assert_eq!(
            asset_analyze::rig::rig_signature(joints.iter().copied()).as_deref(),
            want,
            "{joints:?}"
        );
    }
    // order and namespace do not matter; different sets differ
    let a = asset_analyze::rig::rig_signature(["b", "a"]);
    assert_eq!(a, asset_analyze::rig::rig_signature(["ns:a", "B", "a"]));
    assert_ne!(a, asset_analyze::rig::rig_signature(["a", "b", "c"]));
    assert_eq!(asset_analyze::rig::rig_signature(std::iter::empty()), None);
}
