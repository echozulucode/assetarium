//! WP-76A1 acceptance (contract v5 §19.26.2-§19.26.4): FBX facts unchanged over the shared node
//! reader, `deps("fbx")`, the `blend` analyzer, hostile FBX and `.blend` files.

use asset_analyze::{analyze, AnalysisEnvelope, Limits};

#[allow(dead_code)]
#[path = "../examples/gen_pathological.rs"]
mod gen;

#[path = "fixtures/wp41/common.rs"]
mod common;

use gen::wp76_fbx_blend as w;

fn none(_: &str) -> Result<Vec<u8>, String> {
    Err("not found".into())
}

fn png(w: u32, h: u32, c: [u8; 4]) -> Vec<u8> {
    let img = image::RgbaImage::from_pixel(w, h, image::Rgba(c));
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

fn run_on_big_stack<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(f)
        .unwrap()
        .join()
        .expect("must not panic outward")
}

// ------------------------------------------------------------------ FBX facts golden

/// Every FBX input whose facts are pinned: the WP-41 fixtures, every `.fbx` of the pathological
/// set, the WP-41 hostile depth cases, lowered-limit variants, and the WP-76A1 scenes.
fn golden_inputs() -> Vec<(String, Vec<u8>, Limits)> {
    let d = Limits::default;
    let mut v: Vec<(String, Vec<u8>, Limits)> = vec![
        (
            "wp41.bin7400".into(),
            common::fbx_binary(7400, &common::fbx_scene()),
            d(),
        ),
        (
            "wp41.bin7500".into(),
            common::fbx_binary(7500, &common::fbx_scene()),
            d(),
        ),
        (
            "wp41.ascii".into(),
            common::fbx_ascii_scene().into_bytes(),
            d(),
        ),
        ("wp41.deep10".into(), gen::fbx_deep(10), d()),
        (
            "wp41.deep10.tight".into(),
            gen::fbx_deep(10),
            Limits {
                max_fbx_depth: 4,
                ..d()
            },
        ),
    ];
    // Lowered limits exercise the warning order, cuts and truncation.
    for (tag, l) in [
        (
            "names1",
            Limits {
                max_names: 1,
                ..d()
            },
        ),
        (
            "chars3",
            Limits {
                max_name_chars: 3,
                ..d()
            },
        ),
        (
            "nodes10",
            Limits {
                max_fbx_nodes: 10,
                ..d()
            },
        ),
        (
            "lines20",
            Limits {
                max_text_lines: 20,
                ..d()
            },
        ),
        (
            "elements5",
            Limits {
                max_elements: 5,
                ..d()
            },
        ),
    ] {
        v.push((
            format!("wp41.bin7400.{tag}"),
            common::fbx_binary(7400, &common::fbx_scene()),
            l.clone(),
        ));
        v.push((
            format!("wp41.ascii.{tag}"),
            common::fbx_ascii_scene().into_bytes(),
            l,
        ));
    }
    for g in gen::all() {
        // WP-77A's files came after the golden was recorded (`wp77_fe8.rs` covers them).
        if g.name.ends_with(".fbx") && !g.name.starts_with("wp77_") {
            v.push((format!("gen.{}", g.name), g.bytes, d()));
        }
    }
    for (name, bytes) in w::fixtures::all(png(4, 4, [0, 200, 0, 255])) {
        v.push((format!("scene.{name}"), bytes, d()));
    }
    v
}

/// The envelope JSON, or for long inputs' entries a BLAKE3 of it (`b3:` + hex).
fn facts_json(bytes: Vec<u8>, l: Limits) -> String {
    let env: AnalysisEnvelope =
        run_on_big_stack(move || analyze("fbx", "x", &bytes, &none, &l).unwrap());
    serde_json::to_string(&env).unwrap()
}

fn pinned(name: &str, json: &str) -> String {
    if name.starts_with("scene.") || name.starts_with("gen.wp76_") {
        format!("b3:{}", blake3::hash(json.as_bytes()).to_hex())
    } else {
        json.to_owned()
    }
}

/// Recorded with the WP-41 analyzer at 6b7f3aa, before the node-reader refactor
/// (`cargo test -p asset-analyze --test wp76_fbx_blend record_fbx_golden -- --ignored --nocapture`).
#[test]
#[ignore = "records the golden; only meaningful on the pre-refactor analyzer"]
fn record_fbx_golden() {
    println!("const GOLDEN: &[(&str, &str)] = &[");
    for (name, bytes, l) in golden_inputs() {
        let j = facts_json(bytes, l);
        println!("    ({name:?}, {:?}),", pinned(&name, &j));
    }
    println!("];");
}

#[test]
fn fbx_facts_unchanged() {
    let inputs = golden_inputs();
    assert_eq!(
        inputs.len(),
        GOLDEN.len(),
        "golden table and inputs differ in length"
    );
    let mut bad = Vec::new();
    for ((name, bytes, l), (gname, gjson)) in inputs.into_iter().zip(GOLDEN) {
        assert_eq!(name, *gname);
        let j = facts_json(bytes, l);
        let got = pinned(&name, &j);
        if got != *gjson {
            bad.push(format!("{name}:\n  got  {got}\n  want {gjson}\n  json {j}"));
        }
    }
    assert!(
        bad.is_empty(),
        "{} facts differ:\n{}",
        bad.len(),
        bad.join("\n")
    );
}

// ------------------------------------------------------------------ deps("fbx")

fn lookups(env: &AnalysisEnvelope) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    env.facts["textures"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|t| t["lookup"].as_str())
                .filter(|l| !l.is_empty() && seen.insert(l.to_string()))
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn deps_fbx_equals_fact_lookups() {
    let l = Limits::default();
    let mut inputs = vec![
        common::fbx_binary(7400, &common::fbx_scene()),
        common::fbx_ascii_scene().into_bytes(),
    ];
    inputs.extend(
        w::fixtures::all(png(4, 4, [0, 200, 0, 255]))
            .into_iter()
            .map(|(_, b)| b),
    );
    let mut with_textures = 0;
    for bytes in inputs {
        let env = analyze("fbx", "x", &bytes, &none, &l).unwrap();
        let want = lookups(&env);
        if !want.is_empty() {
            with_textures += 1;
        }
        assert_eq!(asset_analyze::deps("fbx", &bytes, &l), want);
        assert_eq!(asset_analyze::deps("FBX", &bytes, &l), want);
    }
    assert!(with_textures >= 10, "{with_textures}");
    // the WP-41 scene: two lookups, in fact order
    assert_eq!(
        asset_analyze::deps("fbx", &common::fbx_binary(7500, &common::fbx_scene()), &l),
        ["knight_texture.png", "only_abs.png"]
    );
    // Unity-style relative path kept as written; textured quad: one lookup for texture + video
    let unity = w::fixtures::unity_style().binary(7400, false);
    assert_eq!(
        asset_analyze::deps("fbx", &unity, &l),
        ["..\\Textures\\colormap.png"]
    );
    let quad = w::fixtures::textured_quad(None).ascii();
    assert_eq!(asset_analyze::deps("fbx", &quad, &l), ["textures/quad.png"]);
    // unreadable input: no deps, no panic
    assert!(asset_analyze::deps("fbx", b"garbage", &l).is_empty());
    assert!(asset_analyze::deps("fbx", &w::fbx_deep(10_000), &l).is_empty());
}

// ------------------------------------------------------------------ .blend facts

use w::blendw::{self, Layout};

fn blend_env(bytes: &[u8]) -> AnalysisEnvelope {
    let b = bytes.to_vec();
    run_on_big_stack(move || analyze("blend", "x", &b, &none, &Limits::default()).unwrap())
}

const LAYOUTS: [(Layout, &str); 3] = [
    (
        Layout::Legacy8 {
            big: false,
            version: 300,
        },
        "le8",
    ),
    (
        Layout::Legacy4 {
            big: true,
            version: 279,
        },
        "be4",
    ),
    (Layout::New { version: 500 }, "new"),
];

fn containers(raw: &[u8]) -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("none", raw.to_vec()),
        ("gzip", blendw::gzip(raw)),
        ("zstd", blendw::zstd_multi(raw)),
    ]
}

#[test]
fn blend_golden_facts() {
    let px = blendw::corners(128, 68);
    for (layout, tag) in LAYOUTS {
        let raw = blendw::file(layout, Some((128, 68, &px)));
        for (cname, bytes) in containers(&raw) {
            let e = blend_env(&bytes);
            let (fv, ver, hf, ps, endian) = match tag {
                "le8" => (300, "3.0", 0, 8, "little"),
                "be4" => (279, "2.79", 0, 4, "big"),
                _ => (500, "5.0", 1, 8, "little"),
            };
            let want = serde_json::json!({
                "$analysis": 1, "analyzer": "blend", "version": 1, "status": "ok", "index": {},
                "facts": {
                    "fileVersion": fv, "version": ver, "headerFormat": hf, "pointerSize": ps,
                    "endian": endian, "compression": cname,
                    "thumbnail": {"width": 128, "height": 68},
                    "blocks": 7,
                    "blockCounts": {"DATA": 2, "DNA1": 1, "GLOB": 1, "REND": 1, "SC": 1, "TEST": 1},
                    "blockCountsTruncated": false, "warnings": []
                }
            });
            assert_eq!(serde_json::to_value(&e).unwrap(), want, "{tag}/{cname}");
        }
        // no TEST: no thumbnail, 6 blocks
        let e = blend_env(&blendw::file(layout, None));
        assert_eq!(e.status, asset_analyze::AnalysisStatus::Ok, "{tag}");
        assert!(e.facts.get("thumbnail").is_none(), "{tag}");
        assert_eq!(e.facts["blocks"], 6, "{tag}");
    }
    // Eric's file shape: BLENDER-v300, uncompressed, TEST 128x68
    let raw = blendw::file(LAYOUTS[0].0, Some((128, 68, &px)));
    assert!(raw.starts_with(b"BLENDER-v300"));
    // the registry and dispatch
    assert_eq!(asset_analyze::analyzer_for("blend"), Some(("blend", 1)));
    let e = analyze("BLEND", "x", &raw, &none, &Limits::default()).unwrap();
    assert_eq!(e.analyzer, "blend");
    assert!(e.index.width.is_none() && e.index.triangles.is_none());
}

#[test]
fn blend_headers_and_codes() {
    // not a blend, short header, bad pointer char, bad 17-byte format
    for (bytes, reason) in [
        (&b"NOTBLENDFILE...."[..], "malformed:header"),
        (&b"BLENDER-v3"[..], "malformed:header"),
        (&b"BLENDER*v300"[..], "malformed:header"),
        (&b"BLENDER17-02v0500"[..], "malformed:header"),
        (&b"BLENDER-vABC"[..], "malformed:header"),
    ] {
        let e = blend_env(bytes);
        assert_eq!(e.status, asset_analyze::AnalysisStatus::Failed);
        assert_eq!(e.reason.as_deref(), Some(reason));
    }
    // codes: trailing NULs cut, non-printable -> "?"; >64 codes capped with a warning
    let l = LAYOUTS[0].0;
    let mut v = l.header();
    v.extend(l.block(b"\x01\x02AB", &[0; 4]));
    for i in 0..70u32 {
        v.extend(l.block(format!("C{i:03}").as_bytes(), &[]));
    }
    v.extend(l.bhead(b"ENDB", 0));
    let e = blend_env(&v);
    assert_eq!(e.facts["blockCounts"]["?"], 1);
    assert_eq!(e.facts["blockCounts"].as_object().unwrap().len(), 64);
    assert_eq!(e.facts["blocks"], 71);
    assert_eq!(
        e.facts["warnings"],
        serde_json::json!(["block_codes_capped"])
    );
    // missing ENDB: partial
    let mut v = l.header();
    v.extend(l.block(b"REND", &[0; 8]));
    let e = blend_env(&v);
    assert_eq!(e.reason.as_deref(), Some("malformed:block"));
    assert_eq!(e.facts["blocks"], 1);
    // gzip corrupted after the header: partial, header facts only
    let mut gz = blendw::gzip(&blendw::file(l, Some((4, 4, &blendw::corners(4, 4)))));
    let n = gz.len();
    for b in &mut gz[30..n - 8] {
        *b ^= 0x5A;
    }
    let e = blend_env(&gz);
    assert_ne!(e.status, asset_analyze::AnalysisStatus::Ok);
}

/// ruzstd 0.9.1's `StreamingDecoder` reads one frame only (the architect's open question);
/// `parse/blend.rs` therefore decodes frames in sequence itself.
#[test]
fn ruzstd_streaming_decoder_stops_after_one_frame() {
    use std::io::Read;
    let data: Vec<u8> = (0..3000u32).map(|i| (i % 251) as u8).collect();
    let multi = blendw::zstd_multi(&data);
    let mut d = ruzstd::decoding::StreamingDecoder::new(&multi[..]).unwrap();
    let mut out = Vec::new();
    d.read_to_end(&mut out).unwrap();
    assert_eq!(out, data[..1000], "one frame only");
    // our reader: all three frames, skippable frame skipped
    let raw = blendw::file(LAYOUTS[0].0, None);
    assert_eq!(
        blend_env(&blendw::zstd_multi(&raw)).facts,
        blend_env(&raw)
            .facts
            .as_object()
            .map(|o| {
                let mut o = o.clone();
                o.insert("compression".into(), "zstd".into());
                serde_json::Value::Object(o)
            })
            .unwrap()
    );
}

// ------------------------------------------------------------------ hostile

fn peak_rss_kb() -> Option<u64> {
    let s = std::fs::read_to_string("/proc/self/status").ok()?;
    let l = s.lines().find(|l| l.starts_with("VmHWM:"))?;
    l.split_whitespace().nth(1)?.parse().ok()
}

#[test]
fn hostile_files_meet_the_bar() {
    use asset_analyze::AnalysisStatus::*;
    let mut times = Vec::new();
    for (name, bytes, not_ok) in w::all() {
        let ext = name.rsplit('.').next().unwrap().to_owned();
        let t = std::time::Instant::now();
        let e = run_on_big_stack(move || {
            analyze(&ext, "x", &bytes, &none, &Limits::default()).unwrap()
        });
        let took = t.elapsed();
        times.push(format!("{name}: {took:?} {:?} {:?}", e.status, e.reason));
        assert!(took < std::time::Duration::from_secs(2), "{name}: {took:?}");
        assert_ne!(e.reason.as_deref(), Some("panic"), "{name}");
        if not_ok {
            assert_ne!(e.status, Ok, "{name}");
        }
        let want: Option<(asset_analyze::AnalysisStatus, Option<&str>)> = match name {
            "wp76_zlib_100m.fbx" => Some((Partial, Some("limit"))),
            "wp76_depth_10000.fbx" => Some((Failed, Some("limit:depth"))),
            "wp76_nodes_3m.fbx" => Some((Partial, Some("limit"))),
            "wp76_test_65535.blend" | "wp76_test_len_mismatch.blend" => Some((Ok, None)),
            "wp76_bhead_negative.blend" | "wp76_bhead_overlong.blend" => {
                Some((Partial, Some("malformed:block")))
            }
            "wp76_zstd_window_2g.blend" => Some((Failed, Some("malformed:compression"))),
            "wp76_gzip_1g_zeros.blend" | "wp76_blocks_2m.blend" => Some((Ok, None)),
            _ => None,
        };
        if let Some((st, r)) = want {
            assert_eq!((e.status, e.reason.as_deref()), (st, r), "{name}");
        }
        match name {
            "wp76_test_65535.blend" | "wp76_test_len_mismatch.blend" => {
                assert!(e.facts.get("thumbnail").is_none());
                assert_eq!(
                    e.facts["warnings"],
                    serde_json::json!(["thumbnail_malformed"])
                );
            }
            "wp76_gzip_1g_zeros.blend" => {
                assert_eq!(e.facts["blockCountsTruncated"], true);
                assert_eq!(e.facts["blocks"], 1);
            }
            "wp76_blocks_2m.blend" => {
                assert_eq!(e.facts["blockCountsTruncated"], true);
                assert_eq!(e.facts["blocks"], 1_000_000);
            }
            _ => {}
        }
    }
    println!("{}", times.join("\n"));
    if let Some(kb) = peak_rss_kb() {
        println!("peak RSS {kb} kB");
        assert!(kb < 512 * 1024, "peak RSS {kb} kB");
    }
}

/// Facts JSON (or its BLAKE3 for the long WP-76 entries) recorded before the refactor.
#[rustfmt::skip]
const GOLDEN: &[(&str, &str)] = &[
    ("wp41.bin7400", "{\"$analysis\":1,\"analyzer\":\"fbx\",\"version\":1,\"status\":\"ok\",\"index\":{\"rig\":\"rig:2ab6a1eb06f6b093\",\"clips\":1,\"triangles\":104},\"facts\":{\"binary\":true,\"bones\":[\"mixamorig:Hips\",\"upperarm.l\"],\"clips\":[\"Idle\"],\"geometries\":2,\"materials\":[\"Metal\"],\"textures\":[{\"file_name\":\"knight_texture.png\",\"lookup\":\"knight_texture.png\",\"relative\":\"knight_texture.png\"},{\"file_name\":\"only_abs.png\",\"lookup\":\"only_abs.png\",\"relative\":null}],\"triangles_est\":104,\"unit_scale\":2.5,\"up_axis\":1,\"version\":7400,\"vertices\":108,\"warnings\":[]}}"),
    ("wp41.bin7500", "{\"$analysis\":1,\"analyzer\":\"fbx\",\"version\":1,\"status\":\"ok\",\"index\":{\"rig\":\"rig:2ab6a1eb06f6b093\",\"clips\":1,\"triangles\":104},\"facts\":{\"binary\":true,\"bones\":[\"mixamorig:Hips\",\"upperarm.l\"],\"clips\":[\"Idle\"],\"geometries\":2,\"materials\":[\"Metal\"],\"textures\":[{\"file_name\":\"knight_texture.png\",\"lookup\":\"knight_texture.png\",\"relative\":\"knight_texture.png\"},{\"file_name\":\"only_abs.png\",\"lookup\":\"only_abs.png\",\"relative\":null}],\"triangles_est\":104,\"unit_scale\":2.5,\"up_axis\":1,\"version\":7500,\"vertices\":108,\"warnings\":[]}}"),
    ("wp41.ascii", "{\"$analysis\":1,\"analyzer\":\"fbx\",\"version\":1,\"status\":\"ok\",\"index\":{\"rig\":\"rig:2ab6a1eb06f6b093\",\"clips\":1,\"triangles\":102},\"facts\":{\"binary\":false,\"bones\":[\"mixamorig:Hips\",\"upperarm.l\"],\"clips\":[\"Idle\"],\"geometries\":2,\"materials\":[\"Metal\"],\"textures\":[{\"file_name\":\"knight_texture.png\",\"lookup\":\"knight_texture.png\",\"relative\":\"knight_texture.png\"},{\"file_name\":\"only_abs.png\",\"lookup\":\"only_abs.png\",\"relative\":null}],\"triangles_est\":102,\"unit_scale\":2.5,\"up_axis\":1,\"version\":7400,\"vertices\":108,\"warnings\":[]}}"),
    ("wp41.deep10", "{\"$analysis\":1,\"analyzer\":\"fbx\",\"version\":1,\"status\":\"ok\",\"index\":{\"clips\":0,\"triangles\":0},\"facts\":{\"binary\":true,\"bones\":[],\"clips\":[],\"geometries\":0,\"materials\":[],\"textures\":[],\"triangles_est\":0,\"unit_scale\":null,\"up_axis\":null,\"version\":7400,\"vertices\":0,\"warnings\":[]}}"),
    ("wp41.deep10.tight", "{\"$analysis\":1,\"analyzer\":\"fbx\",\"version\":1,\"status\":\"failed\",\"reason\":\"limit:depth\",\"index\":{},\"facts\":null}"),
    ("wp41.bin7400.names1", "{\"$analysis\":1,\"analyzer\":\"fbx\",\"version\":1,\"status\":\"ok\",\"index\":{\"rig\":\"rig:c12b5e0c0cdf97dc\",\"clips\":1,\"triangles\":104},\"facts\":{\"binary\":true,\"bones\":[\"mixamorig:Hips\"],\"clips\":[\"Idle\"],\"geometries\":2,\"materials\":[\"Metal\"],\"textures\":[{\"file_name\":\"knight_texture.png\",\"lookup\":\"knight_texture.png\",\"relative\":\"knight_texture.png\"}],\"triangles_est\":104,\"unit_scale\":2.5,\"up_axis\":1,\"version\":7400,\"vertices\":108,\"warnings\":[\"truncated\"]}}"),
    ("wp41.ascii.names1", "{\"$analysis\":1,\"analyzer\":\"fbx\",\"version\":1,\"status\":\"ok\",\"index\":{\"rig\":\"rig:c12b5e0c0cdf97dc\",\"clips\":1,\"triangles\":102},\"facts\":{\"binary\":false,\"bones\":[\"mixamorig:Hips\"],\"clips\":[\"Idle\"],\"geometries\":2,\"materials\":[\"Metal\"],\"textures\":[{\"file_name\":\"knight_texture.png\",\"lookup\":\"knight_texture.png\",\"relative\":\"knight_texture.png\"}],\"triangles_est\":102,\"unit_scale\":2.5,\"up_axis\":1,\"version\":7400,\"vertices\":108,\"warnings\":[\"truncated\"]}}"),
    ("wp41.bin7400.chars3", "{\"$analysis\":1,\"analyzer\":\"fbx\",\"version\":1,\"status\":\"ok\",\"index\":{\"rig\":\"rig:99b79cfd66519e72\",\"clips\":1,\"triangles\":104},\"facts\":{\"binary\":true,\"bones\":[\"mix\",\"upp\"],\"clips\":[\"Idl\"],\"geometries\":2,\"materials\":[\"Met\"],\"textures\":[{\"file_name\":\"kni\",\"lookup\":\"kni\",\"relative\":\"kni\"},{\"file_name\":\"onl\",\"lookup\":\"onl\",\"relative\":null}],\"triangles_est\":104,\"unit_scale\":2.5,\"up_axis\":1,\"version\":7400,\"vertices\":108,\"warnings\":[]}}"),
    ("wp41.ascii.chars3", "{\"$analysis\":1,\"analyzer\":\"fbx\",\"version\":1,\"status\":\"ok\",\"index\":{\"rig\":\"rig:99b79cfd66519e72\",\"clips\":1,\"triangles\":102},\"facts\":{\"binary\":false,\"bones\":[\"mix\",\"upp\"],\"clips\":[\"Idl\"],\"geometries\":2,\"materials\":[\"Met\"],\"textures\":[{\"file_name\":\"kni\",\"lookup\":\"kni\",\"relative\":\"kni\"},{\"file_name\":\"onl\",\"lookup\":\"onl\",\"relative\":null}],\"triangles_est\":102,\"unit_scale\":2.5,\"up_axis\":1,\"version\":7400,\"vertices\":108,\"warnings\":[]}}"),
    ("wp41.bin7400.nodes10", "{\"$analysis\":1,\"analyzer\":\"fbx\",\"version\":1,\"status\":\"partial\",\"reason\":\"limit\",\"index\":{\"clips\":0,\"triangles\":4},\"facts\":{\"binary\":true,\"bones\":[],\"clips\":[],\"geometries\":2,\"materials\":[],\"textures\":[],\"triangles_est\":4,\"unit_scale\":2.5,\"up_axis\":1,\"version\":7400,\"vertices\":108,\"warnings\":[\"limit:nodes\"]}}"),
    ("wp41.ascii.nodes10", "{\"$analysis\":1,\"analyzer\":\"fbx\",\"version\":1,\"status\":\"ok\",\"index\":{\"rig\":\"rig:2ab6a1eb06f6b093\",\"clips\":1,\"triangles\":102},\"facts\":{\"binary\":false,\"bones\":[\"mixamorig:Hips\",\"upperarm.l\"],\"clips\":[\"Idle\"],\"geometries\":2,\"materials\":[\"Metal\"],\"textures\":[{\"file_name\":\"knight_texture.png\",\"lookup\":\"knight_texture.png\",\"relative\":\"knight_texture.png\"},{\"file_name\":\"only_abs.png\",\"lookup\":\"only_abs.png\",\"relative\":null}],\"triangles_est\":102,\"unit_scale\":2.5,\"up_axis\":1,\"version\":7400,\"vertices\":108,\"warnings\":[]}}"),
    ("wp41.bin7400.lines20", "{\"$analysis\":1,\"analyzer\":\"fbx\",\"version\":1,\"status\":\"ok\",\"index\":{\"rig\":\"rig:2ab6a1eb06f6b093\",\"clips\":1,\"triangles\":104},\"facts\":{\"binary\":true,\"bones\":[\"mixamorig:Hips\",\"upperarm.l\"],\"clips\":[\"Idle\"],\"geometries\":2,\"materials\":[\"Metal\"],\"textures\":[{\"file_name\":\"knight_texture.png\",\"lookup\":\"knight_texture.png\",\"relative\":\"knight_texture.png\"},{\"file_name\":\"only_abs.png\",\"lookup\":\"only_abs.png\",\"relative\":null}],\"triangles_est\":104,\"unit_scale\":2.5,\"up_axis\":1,\"version\":7400,\"vertices\":108,\"warnings\":[]}}"),
    ("wp41.ascii.lines20", "{\"$analysis\":1,\"analyzer\":\"fbx\",\"version\":1,\"status\":\"partial\",\"reason\":\"limit\",\"index\":{\"clips\":0,\"triangles\":2},\"facts\":{\"binary\":false,\"bones\":[],\"clips\":[],\"geometries\":1,\"materials\":[],\"textures\":[],\"triangles_est\":2,\"unit_scale\":2.5,\"up_axis\":1,\"version\":7400,\"vertices\":8,\"warnings\":[\"limit:text_lines\",\"unterminated\"]}}"),
    ("wp41.bin7400.elements5", "{\"$analysis\":1,\"analyzer\":\"fbx\",\"version\":1,\"status\":\"ok\",\"index\":{\"rig\":\"rig:2ab6a1eb06f6b093\",\"clips\":1,\"triangles\":102},\"facts\":{\"binary\":true,\"bones\":[\"mixamorig:Hips\",\"upperarm.l\"],\"clips\":[\"Idle\"],\"geometries\":2,\"materials\":[\"Metal\"],\"textures\":[{\"file_name\":\"knight_texture.png\",\"lookup\":\"knight_texture.png\",\"relative\":\"knight_texture.png\"},{\"file_name\":\"only_abs.png\",\"lookup\":\"only_abs.png\",\"relative\":null}],\"triangles_est\":102,\"unit_scale\":2.5,\"up_axis\":1,\"version\":7400,\"vertices\":108,\"warnings\":[]}}"),
    ("wp41.ascii.elements5", "{\"$analysis\":1,\"analyzer\":\"fbx\",\"version\":1,\"status\":\"ok\",\"index\":{\"rig\":\"rig:2ab6a1eb06f6b093\",\"clips\":1,\"triangles\":102},\"facts\":{\"binary\":false,\"bones\":[\"mixamorig:Hips\",\"upperarm.l\"],\"clips\":[\"Idle\"],\"geometries\":2,\"materials\":[\"Metal\"],\"textures\":[{\"file_name\":\"knight_texture.png\",\"lookup\":\"knight_texture.png\",\"relative\":\"knight_texture.png\"},{\"file_name\":\"only_abs.png\",\"lookup\":\"only_abs.png\",\"relative\":null}],\"triangles_est\":102,\"unit_scale\":2.5,\"up_axis\":1,\"version\":7400,\"vertices\":108,\"warnings\":[]}}"),
    ("gen.offset_loop.fbx", "{\"$analysis\":1,\"analyzer\":\"fbx\",\"version\":1,\"status\":\"failed\",\"reason\":\"malformed\",\"index\":{},\"facts\":null}"),
    ("gen.offset_past_eof.fbx", "{\"$analysis\":1,\"analyzer\":\"fbx\",\"version\":1,\"status\":\"failed\",\"reason\":\"malformed\",\"index\":{},\"facts\":null}"),
    ("gen.depth_10000.fbx", "{\"$analysis\":1,\"analyzer\":\"fbx\",\"version\":1,\"status\":\"failed\",\"reason\":\"limit:depth\",\"index\":{},\"facts\":null}"),
    ("gen.array_4g.fbx", "{\"$analysis\":1,\"analyzer\":\"fbx\",\"version\":1,\"status\":\"partial\",\"reason\":\"limit\",\"index\":{\"clips\":0,\"triangles\":0},\"facts\":{\"binary\":true,\"bones\":[],\"clips\":[],\"geometries\":1,\"materials\":[],\"textures\":[],\"triangles_est\":0,\"unit_scale\":null,\"up_axis\":null,\"version\":7400,\"vertices\":0,\"warnings\":[\"array_bounds\"]}}"),
    ("gen.unterminated.fbx", "{\"$analysis\":1,\"analyzer\":\"fbx\",\"version\":1,\"status\":\"partial\",\"reason\":\"limit\",\"index\":{\"rig\":\"rig:17762fddd969a453\",\"clips\":0,\"triangles\":0},\"facts\":{\"binary\":false,\"bones\":[\"a\"],\"clips\":[],\"geometries\":0,\"materials\":[],\"textures\":[],\"triangles_est\":0,\"unit_scale\":null,\"up_axis\":null,\"version\":7400,\"vertices\":0,\"warnings\":[\"unterminated\"]}}"),
    ("gen.version_9999.fbx", "{\"$analysis\":1,\"analyzer\":\"fbx\",\"version\":1,\"status\":\"failed\",\"reason\":\"unsupported:version\",\"index\":{},\"facts\":null}"),
    ("gen.wp76_zlib_100m.fbx", "b3:57e2793cdd8ea29d37a7b82d429bc056282711a5ba0c464623bffde16f5293a2"),
    ("gen.wp76_zlib_100m_budget.fbx", "b3:c55206b90bc35dbfe8cd22147e929bee700aa0a2e51cfb0947e5444a01b4c48b"),
    ("gen.wp76_len_mismatch_raw.fbx", "b3:ded9e8b213886b2f2d897c01488207df5ac2fa9d9f4da2c13bfce47897937eb9"),
    ("gen.wp76_len_mismatch_zlib.fbx", "b3:ded9e8b213886b2f2d897c01488207df5ac2fa9d9f4da2c13bfce47897937eb9"),
    ("gen.wp76_depth_10000.fbx", "b3:1fac9aa2d40e06440d008e0b132c69dcd3dc68c46a68812910041e2b7f0c249b"),
    ("gen.wp76_nodes_3m.fbx", "b3:f584727770767c5d664827c2120bd7007c1a63fca864bfee7b9408d897890303"),
    ("gen.wp76_cycle.fbx", "b3:ded9e8b213886b2f2d897c01488207df5ac2fa9d9f4da2c13bfce47897937eb9"),
    ("gen.wp76_index_oob.fbx", "b3:6c67ef7e58fb5d7815cabc73547938d9fcafde92d913f8f91b151f341d448896"),
    ("gen.wp76_ascii_huge_count.fbx", "b3:2e9addb11b8bd60a5d551b03703d387c8611424558366581efda0fbcf4a84eaf"),
    ("scene.cube.bin7400", "b3:b37a7acd87d5cd64beb8f0c6efa742dbc11b9fb2a14bfdfaf108c465d8079938"),
    ("scene.cube.bin7400z", "b3:a0b525f9e096ed42902794718ac644ab29ac12d1b9e176edfb10d6bd482fdec8"),
    ("scene.cube.bin7500", "b3:33e630e33180e9cb48e66176ffb43f2cef91ed70b569ceb1ea170faf7002a9fc"),
    ("scene.cube.bin7500z", "b3:b13b43f9d1a7de3ab3918f0879d6375654db4448a8a638606c387d7ec9f06b54"),
    ("scene.cube.ascii7400", "b3:d3541443691f5d56a8a131efdee9c9507db66b798a6c663fa6b6a5ffb1493991"),
    ("scene.two_materials.bin7400", "b3:28dd4bf59a3a4a25cd66b6157abd3de762147437b49e94aacdb224af3d60b72f"),
    ("scene.two_materials.bin7400z", "b3:f0bcd16e91dca5f6fc51241a2937cc82feb0bc8de56f36c1876176efa9047fa1"),
    ("scene.two_materials.bin7500", "b3:2581d5b439ae2eabfd73cdc4105d28bab661c13e3184f62019b323135b882821"),
    ("scene.two_materials.bin7500z", "b3:27076931dada6904e83d1e2c4851572af145e51f57fd074787b7f510a08d1614"),
    ("scene.two_materials.ascii7400", "b3:7f29573dfd489a538d8a71b4c06fff245fb5428a7ad3246254e2f0c68243f7d1"),
    ("scene.textured_fetch.bin7400", "b3:f3110703c8e4726e99b4b4bcfa3980de74a88a8e06f7fa98a44fc798642c6b51"),
    ("scene.textured_fetch.bin7400z", "b3:2841b744ae486a1140c707d896d70abf90484d1cb5452e5e22504b1bfb47f5ae"),
    ("scene.textured_fetch.bin7500", "b3:bb619f6b930cbae501ffe6da6ff8120b2a5eb21de99cb4c0d1f020903ddf996a"),
    ("scene.textured_fetch.bin7500z", "b3:01cdc15e33eb2ec03d328b745b5ec6a4724079826ef7b68e5ccf7a6404919ce1"),
    ("scene.textured_fetch.ascii7400", "b3:e1392b49bee1c6432827ea7147db3beb000116a6ee1cbf09713e7454de140f6a"),
    ("scene.textured_embedded.bin7400", "b3:f3110703c8e4726e99b4b4bcfa3980de74a88a8e06f7fa98a44fc798642c6b51"),
    ("scene.textured_embedded.bin7400z", "b3:2841b744ae486a1140c707d896d70abf90484d1cb5452e5e22504b1bfb47f5ae"),
    ("scene.textured_embedded.bin7500", "b3:bb619f6b930cbae501ffe6da6ff8120b2a5eb21de99cb4c0d1f020903ddf996a"),
    ("scene.textured_embedded.bin7500z", "b3:01cdc15e33eb2ec03d328b745b5ec6a4724079826ef7b68e5ccf7a6404919ce1"),
    ("scene.pentagon.bin7400", "b3:1328e374154c71f15b9a5495a015b8332ea6b6e03a1d776fb194c63509b99c1d"),
    ("scene.pentagon.bin7400z", "b3:60c0541d8440d5f57a942a0cfe72e089cb75fe625b71369dc89cbdf3919831da"),
    ("scene.pentagon.bin7500", "b3:1027a4bb44235dbd16c191299791f538cdca91774faf3435d049ea0f43820378"),
    ("scene.pentagon.bin7500z", "b3:af4e764dccd8c0c63f7fc40c3fcff6cda79ae1d55e6eb4bcb956721cf3e00828"),
    ("scene.pentagon.ascii7400", "b3:bb91f04ec92c1b6522c9b09efb0ec96475b1edef9a2b339f75e02e64f04488f5"),
    ("scene.chain_on.bin7400", "b3:f238577653c8ea9a1e9c2c5c2a79290595b67f4fadf7578ec7192741efbd2203"),
    ("scene.chain_on.bin7400z", "b3:d8128deb5edf9177aa312d66aa8cd9a69e5952179fa86938c20cc662de2289e7"),
    ("scene.chain_on.bin7500", "b3:26e27f9ce396dbed9fcc369799f40ca52c60bcac3c459726fa460e64c41f3f04"),
    ("scene.chain_on.bin7500z", "b3:6fb9b4bb39eeb27cf843d035267686661aee787d4005665241ecea74b0445922"),
    ("scene.chain_on.ascii7400", "b3:3c1a74764c0ae6adb10b6ae348176ad016ab1c966e2d9961eee8188dc1be789a"),
    ("scene.chain_off.bin7400", "b3:f238577653c8ea9a1e9c2c5c2a79290595b67f4fadf7578ec7192741efbd2203"),
    ("scene.chain_off.bin7400z", "b3:d8128deb5edf9177aa312d66aa8cd9a69e5952179fa86938c20cc662de2289e7"),
    ("scene.chain_off.bin7500", "b3:26e27f9ce396dbed9fcc369799f40ca52c60bcac3c459726fa460e64c41f3f04"),
    ("scene.chain_off.bin7500z", "b3:6fb9b4bb39eeb27cf843d035267686661aee787d4005665241ecea74b0445922"),
    ("scene.chain_off.ascii7400", "b3:3c1a74764c0ae6adb10b6ae348176ad016ab1c966e2d9961eee8188dc1be789a"),
    ("scene.rot_xyz.bin7400", "b3:622c8e8b72b2316526dc1fde1b1a200b2f8eb8da3c9efe8633ffd6e28724b3c9"),
    ("scene.rot_xyz.bin7400z", "b3:d7207a836e6beb50b6b9879ea22290997940f03dcfc8062d6623f2826334713a"),
    ("scene.rot_xyz.bin7500", "b3:ed7ac70f107d802b32138449bd417c9ce21e2679b335a1090d1e8ed13e99d651"),
    ("scene.rot_xyz.bin7500z", "b3:9876d4438ce1b3c988fef30974f4a70a3fe088de724f120c99f86168c0e5f1d6"),
    ("scene.rot_xyz.ascii7400", "b3:48a7d2e8a206c836af5d636003ccfac6b0a5917ccdaf5cb5063ace1d729ff79f"),
    ("scene.rot_zyx.bin7400", "b3:622c8e8b72b2316526dc1fde1b1a200b2f8eb8da3c9efe8633ffd6e28724b3c9"),
    ("scene.rot_zyx.bin7400z", "b3:d7207a836e6beb50b6b9879ea22290997940f03dcfc8062d6623f2826334713a"),
    ("scene.rot_zyx.bin7500", "b3:ed7ac70f107d802b32138449bd417c9ce21e2679b335a1090d1e8ed13e99d651"),
    ("scene.rot_zyx.bin7500z", "b3:9876d4438ce1b3c988fef30974f4a70a3fe088de724f120c99f86168c0e5f1d6"),
    ("scene.rot_zyx.ascii7400", "b3:48a7d2e8a206c836af5d636003ccfac6b0a5917ccdaf5cb5063ace1d729ff79f"),
    ("scene.pre_on.bin7400", "b3:622c8e8b72b2316526dc1fde1b1a200b2f8eb8da3c9efe8633ffd6e28724b3c9"),
    ("scene.pre_on.bin7400z", "b3:d7207a836e6beb50b6b9879ea22290997940f03dcfc8062d6623f2826334713a"),
    ("scene.pre_on.bin7500", "b3:ed7ac70f107d802b32138449bd417c9ce21e2679b335a1090d1e8ed13e99d651"),
    ("scene.pre_on.bin7500z", "b3:9876d4438ce1b3c988fef30974f4a70a3fe088de724f120c99f86168c0e5f1d6"),
    ("scene.pre_on.ascii7400", "b3:48a7d2e8a206c836af5d636003ccfac6b0a5917ccdaf5cb5063ace1d729ff79f"),
    ("scene.pre_off.bin7400", "b3:622c8e8b72b2316526dc1fde1b1a200b2f8eb8da3c9efe8633ffd6e28724b3c9"),
    ("scene.pre_off.bin7400z", "b3:d7207a836e6beb50b6b9879ea22290997940f03dcfc8062d6623f2826334713a"),
    ("scene.pre_off.bin7500", "b3:ed7ac70f107d802b32138449bd417c9ce21e2679b335a1090d1e8ed13e99d651"),
    ("scene.pre_off.bin7500z", "b3:9876d4438ce1b3c988fef30974f4a70a3fe088de724f120c99f86168c0e5f1d6"),
    ("scene.pre_off.ascii7400", "b3:48a7d2e8a206c836af5d636003ccfac6b0a5917ccdaf5cb5063ace1d729ff79f"),
    ("scene.up_z.bin7400", "b3:244f0ec5d2d3443862650e36380e19dc30e3c7ce994e1d9189ab68afaab6e058"),
    ("scene.up_z.bin7400z", "b3:b26e5ac5ec7d88b91a7ee1510868e3d98eaa2bb73922efc462a2c2911d58a4eb"),
    ("scene.up_z.bin7500", "b3:c8f7671a78cd925cbb36b3f3fd243aad05f28f46ccb1a89e6d58e37b6e9d1da6"),
    ("scene.up_z.bin7500z", "b3:3277ebafd2ed9d8d652925c72774afd5a9ccc4c572b4a3dfb9490da597eadf56"),
    ("scene.up_z.ascii7400", "b3:bfd0221919c26bd645e26fbf33eb97aca1a87d488588f614b376a359edd27f32"),
    ("scene.up_y.bin7400", "b3:f6387c6339e880d4a97fc0e699bcdec2da2f3d960c44b6df2d3e09f2ce0d8660"),
    ("scene.up_y.bin7400z", "b3:e2d9dfae41366f6b3b36084eaa43c1d5ac77c06e3cf349aaaad6ffd8e0e52031"),
    ("scene.up_y.bin7500", "b3:3e93878ef5649a7ab1317ca6363d1ddd73f07b01b941a7074c785de111885c00"),
    ("scene.up_y.bin7500z", "b3:2ea4b98298443cbd24837a3e2045b2029229084d8a7dae22b5910f2d4f7fa947"),
    ("scene.up_y.ascii7400", "b3:4542d86897623e2a4079bdb3b8432230d4dd63507f729c92524e5f4b2821711e"),
    ("scene.skin_on.bin7400", "b3:7f0bca10fe642d6fb7921416f4ffc09f32af58681943e62b901119636b016dc7"),
    ("scene.skin_on.bin7400z", "b3:518dced1257ea03509198b86eafabd27a40d3eda4dc98d6c12cd35f6ccbf0f5c"),
    ("scene.skin_on.bin7500", "b3:cc9a934f959f80d51dbc981d160180944ae1980a56839ed5fc49a8de2539b8b8"),
    ("scene.skin_on.bin7500z", "b3:963a4db5bed7a7be859ea83e19ce93a961921d2f7814e7c0b47f26136778a809"),
    ("scene.skin_on.ascii7400", "b3:6ecd8cdafebe60e01b07805ac8ee3d0a24f881891ca0944923542cefe57869f0"),
    ("scene.skin_off.bin7400", "b3:b37a7acd87d5cd64beb8f0c6efa742dbc11b9fb2a14bfdfaf108c465d8079938"),
    ("scene.skin_off.bin7400z", "b3:a0b525f9e096ed42902794718ac644ab29ac12d1b9e176edfb10d6bd482fdec8"),
    ("scene.skin_off.bin7500", "b3:33e630e33180e9cb48e66176ffb43f2cef91ed70b569ceb1ea170faf7002a9fc"),
    ("scene.skin_off.bin7500z", "b3:b13b43f9d1a7de3ab3918f0879d6375654db4448a8a638606c387d7ec9f06b54"),
    ("scene.skin_off.ascii7400", "b3:d3541443691f5d56a8a131efdee9c9507db66b798a6c663fa6b6a5ffb1493991"),
    ("scene.unity.bin7400", "b3:5fb6e06cad262b87f2dac22fb822ff3ab57ee9e232175ce534c4ad7a790d4dc7"),
    ("scene.unity.bin7400z", "b3:5112fc8d12101bcd3f5ad627273ed21faca0dd20238aa036e993fd37eb013266"),
    ("scene.unity.bin7500", "b3:a41256a87c9b6509908cd13c165fc0841b3405f42b78047b3711b15611dda752"),
    ("scene.unity.bin7500z", "b3:eceee2cd25cbcf41fea739c0fed239d44c80de606e494c01ec5e0e5e56c4b7ca"),
    ("scene.unity.ascii7400", "b3:e95c5265984fa3aa915239ccd3c873e89ea614cde5eda37fd974cf4d60769691"),
];
