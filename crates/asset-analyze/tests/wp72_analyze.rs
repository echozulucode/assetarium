//! WP-72A acceptance, analyzers (contract v5 §19.25.2, §19.25.4): golden facts per format on
//! synthetic fixtures, `deps`, limits and refusals, and the WP-72A hostile set.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use asset_analyze::{analyze, deps, AnalysisEnvelope, AnalysisStatus, Limits};
use serde_json::json;

#[path = "fixtures/wp72/mod.rs"]
mod fx;

#[allow(dead_code)]
#[path = "../examples/gen_pathological.rs"]
mod gen;

fn files() -> impl Fn(&str) -> Result<Vec<u8>, String> {
    let png = fx::tileset_png();
    let mut m = HashMap::new();
    m.insert("ts/tiles.tsx".to_string(), fx::tsx("tiles.png"));
    m.insert("ts/tiles.png".to_string(), png.clone());
    m.insert("tiles.png".to_string(), png);
    m.insert(
        format!("unity-guid:{}", fx::GUID),
        fx::png(2, 2, |_, _| fx::GREEN),
    );
    m.insert("TEX.PNG".to_string(), fx::png(2, 2, |_, _| fx::GREEN));
    fx::fetch_map(m)
}

fn run(ext: &str, bytes: &[u8]) -> AnalysisEnvelope {
    let f = files();
    analyze(ext, "x", bytes, &f, &Limits::default()).expect("an analyzer for the extension")
}

fn reason(e: &AnalysisEnvelope) -> &str {
    e.reason.as_deref().unwrap_or("")
}

#[test]
fn analyzers_are_registered() {
    for (ext, name, version) in [
        ("svg", "svg", 1),
        // Version 2 since WP-76 (contract v5 §19.26.5, §19.26.7).
        ("swf", "swf", 2),
        ("stl", "stl", 1),
        ("3ds", "3ds", 1),
        ("dxf", "dxf", 2),
        // Version 2 since WP-74 (stray <data>), 3 since WP-76 (§19.26.6); GUID targets recorded.
        ("tmx", "tiled", 3),
        ("tsx", "tiled", 3),
        ("mat", "unitymat", 2),
        // New in WP-76 (§19.26.3).
        ("blend", "blend", 1),
    ] {
        assert_eq!(
            asset_analyze::analyzer_for(ext),
            Some((name, version)),
            "{ext}"
        );
    }
}

// ------------------------------------------------------------------ golden facts

#[test]
fn golden_svg() {
    let e = run("svg", &fx::svg_red_square());
    assert_eq!(e.status, AnalysisStatus::Ok);
    assert_eq!((e.index.width, e.index.height), (Some(100), Some(100)));
    assert_eq!(
        e.facts,
        json!({"elementTotal":2,"elements":{"rect":1,"svg":1},"hasForeignObject":false,
               "hasScript":false,"height":100.0,"images":{"dataUri":0,"external":0},
               "maxDepth":1,"text":0,"use":0,"viewBox":[0.0,0.0,100.0,100.0],"width":100.0})
    );
    // text/use/images/script/foreignObject, width in mm with the height from the viewBox
    let e = run("svg", &fx::svg_features());
    assert_eq!(e.status, AnalysisStatus::Ok, "{:?}", e.reason);
    let f = &e.facts;
    assert_eq!(f["text"], 1);
    assert_eq!(f["use"], 2);
    assert_eq!(f["images"], json!({"dataUri": 1, "external": 1}));
    assert_eq!(f["hasScript"], true);
    assert_eq!(f["hasForeignObject"], true);
    assert_eq!(f["maxDepth"], 2);
    assert_eq!(f["elementTotal"], 12);
    assert_eq!((e.index.width, e.index.height), (Some(76), Some(38)));
}

#[test]
fn golden_stl() {
    let tris = fx::cube_tris();
    let golden = |enc: &str| {
        json!({"bounds":[[0.0,0.0,0.0],[1.0,1.0,1.0]],"encoding":enc,"hasColour":false,
               "name":"cube","triangles":12})
    };
    let e = run("stl", &fx::stl_binary(&tris, "solid cube", 0));
    assert_eq!(e.facts, golden("binary"));
    assert_eq!(e.index.triangles, Some(12));
    let e = run("stl", &fx::stl_ascii(&tris, "cube"));
    assert_eq!(e.facts, golden("ascii"));
    // VisCAM colour bit; a binary header starting with "solid" is still binary by size
    let e = run(
        "stl",
        &fx::stl_binary(&tris, "solid but binary", 0x8000 | 31),
    );
    assert_eq!(e.facts["hasColour"], true);
    assert_eq!(e.facts["encoding"], "binary");
    // one byte more breaks the size rule: read as ASCII, which it is not
    let mut b = fx::stl_binary(&tris, "x", 0);
    b.push(0);
    let e = run("stl", &b);
    assert_eq!(
        (e.status, reason(&e)),
        (AnalysisStatus::Failed, "malformed:not_stl")
    );
}

#[test]
fn golden_3ds() {
    let e = run("3ds", &fx::tds_cube(Some("TEX.PNG"), [200, 100, 50], true));
    assert_eq!(e.status, AnalysisStatus::Ok);
    assert_eq!(e.index.triangles, Some(12));
    assert_eq!(
        e.facts,
        json!({"bounds":[[0.0,0.0,0.0],[1.0,1.0,1.0]],"deps":[{"found":true,"uri":"TEX.PNG"}],
               "droppedFaces":1,"materials":[{"diffuse":"#c86432","name":"Mat1",
               "texture":{"found":true,"name":"TEX.PNG"}}],"meshes":1,"objects":1,
               "triangles":12,"truncated":false,"version":3,"vertices":36})
    );
    // texture not in the pack: found false, still a dependency
    let none = |_: &str| Err::<Vec<u8>, String>("nf".into());
    let e = analyze(
        "3ds",
        "x",
        &fx::tds_cube(Some("missing.png"), [1, 2, 3], false),
        &none,
        &Limits::default(),
    )
    .unwrap();
    assert_eq!(
        e.facts["deps"],
        json!([{"found": false, "uri": "missing.png"}])
    );
    assert_eq!(e.facts["droppedFaces"], 0);
    // cut short: every enclosing chunk now overruns its parent, so nothing fits (§19.25.2)
    let full = fx::tds_cube(None, [1, 2, 3], false);
    let e = run("3ds", &full[..full.len() - 40]);
    assert_eq!(
        (e.status, reason(&e)),
        (AnalysisStatus::Failed, "malformed:truncated")
    );
}

#[test]
fn golden_dxf() {
    let e = run("dxf", &fx::dxf_drawing());
    assert_eq!(e.status, AnalysisStatus::Ok, "{:?}", e.reason);
    assert_eq!(
        e.facts,
        json!({"acadver":"AC1015","blocks":1,"encoding":"ascii",
               "entities":{"ARC":1,"CIRCLE":1,"INSERT":1,"LINE":1,"TEXT":1},
               "expandedEntities":9,"extents":[[0.0,0.0],[100.0,90.0]],
               "headerExtents":[[0.0,0.0],[100.0,90.0]],"insunits":4,"layers":["0","RED"],
               "textSkipped":1,"truncated":false})
    );
}

#[test]
fn golden_tiled() {
    let tmx = fx::tmx(fx::Enc::Zlib, 2, 1, &[1, 2], Some("ts/tiles.tsx"), "");
    let e = run("tmx", &tmx);
    assert_eq!(e.status, AnalysisStatus::Ok, "{:?}", e.reason);
    assert_eq!(
        (e.index.width, e.index.height, e.index.tile_size),
        (Some(16), Some(8), Some(8))
    );
    assert_eq!(
        e.facts,
        json!({"deps":[{"found":true,"uri":"ts/tiles.tsx"},{"found":true,"uri":"ts/tiles.png"}],
               "height":1,"infinite":false,
               "layers":[{"compression":"zlib","encoding":"base64","kind":"tile","name":"Ground",
                          "visible":true},{"kind":"object","name":"Things","visible":true}],
               "objects":1,"orientation":"orthogonal","hexSideLength":0,
               "renderOrder":"right-down","staggerAxis":"y","staggerIndex":"odd",
               "tileHeight":8,"tileWidth":8,
               "tilesets":[{"firstgid":1,"found":true,"image":"ts/tiles.png",
                            "source":"ts/tiles.tsx"}],
               "truncated":false,"width":2})
    );
    let e = run("tsx", &fx::tsx("tiles.png"));
    assert_eq!(
        e.facts,
        json!({"columns":2,"deps":[{"found":true,"uri":"tiles.png"}],
               "image":{"found":true,"source":"tiles.png"},"margin":0,"name":"tiles",
               "spacing":0,"tileCount":2,"tileHeight":8,"tileWidth":8})
    );
    assert_eq!(e.index.cells, Some(2));
}

#[test]
fn tiled_encodings_and_problems() {
    for enc in [
        fx::Enc::Csv,
        fx::Enc::Base64,
        fx::Enc::Zlib,
        fx::Enc::Gzip,
        fx::Enc::Xml,
    ] {
        let e = run(
            "tmx",
            &fx::tmx(enc, 3, 2, &[1, 2, 0, 2, 1, 0], None, "tiles.png"),
        );
        assert_eq!(e.status, AnalysisStatus::Ok, "{enc:?}: {:?}", e.reason);
        assert_eq!(e.facts["tilesets"][0]["found"], true, "{enc:?}");
    }
    // zstd: the layer says why; facts kept, status partial
    let z = br#"<map orientation="orthogonal" width="1" height="1" tilewidth="8" tileheight="8"><layer name="z" width="1" height="1"><data encoding="base64" compression="zstd">AAAA</data></layer></map>"#;
    let e = run("tmx", z);
    assert_eq!(
        (e.status, reason(&e)),
        (AnalysisStatus::Partial, "unsupported:zstd")
    );
    assert_eq!(e.facts["layers"][0]["status"], "unsupported:zstd");
    // inflated length must be 4 * w * h
    let short = fx::tmx(fx::Enc::Zlib, 2, 2, &[1, 1], None, "tiles.png");
    let e = run("tmx", &short);
    assert_eq!(reason(&e), "malformed:data_length");
    // isometric maps keep their facts (drawn since WP-76A2)
    let iso = String::from_utf8(fx::tmx(fx::Enc::Csv, 1, 1, &[1], None, "tiles.png"))
        .unwrap()
        .replace("orthogonal", "isometric");
    let e = run("tmx", iso.as_bytes());
    assert_eq!(e.status, AnalysisStatus::Ok);
    assert_eq!(e.facts["orientation"], "isometric");
}

#[test]
fn golden_unity_mat() {
    let e = run(
        "mat",
        &fx::mat_new("{r: 1, g: 0.349, b: 0.227, a: 1}", Some(fx::GUID)),
    );
    assert_eq!(e.status, AnalysisStatus::Ok);
    let g = format!("unity-guid:{}", fx::GUID);
    assert_eq!(
        e.facts,
        json!({"colors":[{"a":1.0,"b":0.227f32,"g":0.349f32,"name":"_Color","r":1.0},
                         {"a":1.0,"b":0.0,"g":0.0,"name":"_EmissionColor","r":0.0}],
               "deps":[{"found":true,"uri":g}],
               "floats":[{"name":"_Glossiness","value":0.5},{"name":"_Metallic","value":0.0},
                         {"name":"_Mode","value":0.0}],
               "keywords":["_EMISSION"],"name":"carRed",
               "shader":{"fileID":46,"guid":"0000000000000000f000000000000000"},
               "textures":[{"fileID":0,"found":false,"name":"_BumpMap","offset":[0.0,0.0],
                            "scale":[1.0,1.0]},
                           {"fileID":2800000,"found":true,"guid":fx::GUID,"name":"_MainTex",
                            "offset":[0.0,0.5],"scale":[2.0,1.0]}],
               "truncated":false})
    );
    let e = run("mat", &fx::mat_old());
    assert_eq!(
        e.facts,
        json!({"colors":[{"a":1.0,"b":0.6f32,"g":0.4f32,"name":"_Color","r":0.2f32}],
               "deps":[{"found":true,"uri":g}],
               "floats":[{"name":"_Glossiness","value":0.25}],"keywords":[],"name":"legacy",
               "shader":{"fileID":46,"guid":"0000000000000000f000000000000000"},
               "textures":[{"fileID":2800000,"found":true,"guid":fx::GUID,"name":"_MainTex",
                            "offset":[0.0,0.0],"scale":[1.0,1.0]}],
               "truncated":false})
    );
    // not a Unity material
    for b in [
        &b"%YAML 1.1\nkey: value\n"[..],
        b"Material:\n  m_Name: x\n",
        b"%YAML 1.1\n--- !u!114 &1\nMaterial:\n  m_Name: x\n",
    ] {
        let e = run("mat", b);
        assert_eq!(
            (e.status, reason(&e)),
            (AnalysisStatus::Failed, "not_unity_material")
        );
    }
}

#[test]
fn golden_swf() {
    let e = run("swf", &fx::swfgen::solid_rect(false));
    assert_eq!(e.status, AnalysisStatus::Ok, "{:?}", e.reason);
    assert_eq!((e.index.width, e.index.height), (Some(100), Some(100)));
    assert_eq!(
        e.facts,
        json!({"backgroundColor":"#336699","bitmaps":0,"declaredLength":112,"frameRate":24.0,
               "frames":1,"hasActionScript":false,"height":100.0,"morphShapes":0,"shapes":2,
               "signature":"CWS","sprites":0,
               "tagCounts":{"DefineShape3":2,"PlaceObject2":2,"SetBackgroundColor":1,
                            "ShowFrame":2},
               "shownFrames":2,"tags":7,"texts":0,"version":10,"width":100.0})
    );
    let e = run("swf", &fx::swfgen::nested_sprite());
    assert_eq!(e.facts["sprites"], 2);
    assert_eq!(e.facts["tagCounts"]["PlaceObject2"], 3);
    let e = run("swf", &fx::swfgen::lossless_bitmap());
    assert_eq!(e.facts["bitmaps"], 1);
}

// ------------------------------------------------------------------ limits and refusals

#[test]
fn svg_refused_before_parsing() {
    for (bytes, want) in [
        (fx::svg_deep(10_000), "limit:depth"),
        (fx::svg_deep(257), "limit:depth"),
        (fx::svg_entity(), "refused:dtd"),
        (fx::svg_internal_subset(), "refused:dtd"),
        (vec![0x1f, 0x8b, 8, 0, 0, 0], "unsupported:svgz"),
        (vec![b' '; 16 * 1024 * 1024 + 1], "limit:file_bytes"),
    ] {
        let t = Instant::now();
        let e = run("svg", &bytes);
        assert_eq!((e.status, reason(&e)), (AnalysisStatus::Failed, want));
        assert!(t.elapsed() < Duration::from_millis(500));
    }
    // 256 levels are fine
    assert_eq!(run("svg", &fx::svg_deep(255)).status, AnalysisStatus::Ok);
}

#[test]
fn swf_container_limits() {
    let mut zws = b"ZWS\x0d".to_vec();
    zws.extend(1000u32.to_le_bytes());
    zws.extend([0u8; 32]);
    let e = run("swf", &zws);
    // WP-76A2 (§19.26.4): ZWS is decoded; a bad stream keeps header facts
    assert_eq!(
        (e.status, reason(&e)),
        (AnalysisStatus::Partial, "malformed:lzma")
    );
    assert_eq!(e.facts["signature"], "ZWS");
    assert_eq!(e.facts["version"], 13);
    let mut big = b"CWS\x0a".to_vec();
    big.extend((128u32 * 1024 * 1024 + 1).to_le_bytes());
    big.extend([0x78, 0x9c, 3, 0, 0, 0, 0, 1]);
    assert_eq!(reason(&run("swf", &big)), "limit:uncompressed");
    let e = run("swf", &fx::swfgen::deep_sprites(9));
    assert_eq!(
        (e.status, reason(&e)),
        (AnalysisStatus::Partial, "limit:sprite_depth")
    );
    let e = run("swf", &fx::swfgen::deep_sprites(7));
    assert_eq!(e.status, AnalysisStatus::Ok, "{:?}", e.reason);
}

#[test]
fn dxf_expansion_limits() {
    let e = run("dxf", &fx::dxf_insert_bomb(7, 10));
    assert_eq!(
        (e.status, reason(&e)),
        (AnalysisStatus::Partial, "limit:entities")
    );
    assert_eq!(e.facts["expandedEntities"], 1_000_000);
    let e = run("dxf", &fx::dxf_insert_bomb(9, 2));
    assert_eq!(reason(&e), "limit:insert_depth");
    let e = run("dxf", &fx::dxf_insert_bomb(3, 3));
    assert_eq!(e.status, AnalysisStatus::Ok);
    assert_eq!(e.facts["expandedEntities"], 1 + 3 + 9 + 27 + 27);
    // binary DXF (WP-76A2, §19.26.7): full facts through the ASCII pipeline
    let mut bin = b"AutoCAD Binary DXF\r\n\x1a\x00".to_vec();
    bin.extend([0, 0, b'S', b'E', b'C', b'T', b'I', b'O', b'N', 0, 2, 0]);
    bin.extend(b"HEADER\0\x09\0$ACADVER\0\x01\0AC1018\0\0\0ENDSEC\0\0\0EOF\0");
    let e = run("dxf", &bin);
    assert_eq!(e.status, AnalysisStatus::Ok, "{:?}", e.reason);
    assert_eq!(e.facts["acadver"], "AC1018");
    assert_eq!(e.facts["encoding"], "binary");
    assert_eq!(e.facts["binaryCodeWidth"], 2);
}

#[test]
fn unity_mat_limits() {
    let mut s = String::from(
        "%YAML 1.1\n--- !u!21 &1\nMaterial:\n  m_Name: p\n  m_SavedProperties:\n    m_Colors:\n",
    );
    for i in 0..600 {
        s.push_str(&format!("    - _C{i}: {{r: 1, g: 1, b: 1, a: 1}}\n"));
    }
    let e = run("mat", s.as_bytes());
    assert_eq!(
        (e.status, reason(&e)),
        (AnalysisStatus::Partial, "limit:properties")
    );
    assert_eq!(e.facts["colors"].as_array().unwrap().len(), 512);
    assert_eq!(e.facts["truncated"], true);
}

#[test]
fn deps_per_format() {
    let l = Limits::default();
    assert_eq!(
        deps("3DS", &fx::tds_cube(Some("WOOD.JPG"), [1, 1, 1], false), &l),
        vec!["WOOD.JPG"]
    );
    assert_eq!(
        deps(
            "tmx",
            &fx::tmx(fx::Enc::Csv, 1, 1, &[1], Some("ts/tiles.tsx"), ""),
            &l
        ),
        vec!["ts/tiles.tsx"]
    );
    assert_eq!(
        deps(
            "tmx",
            &fx::tmx(fx::Enc::Csv, 1, 1, &[1], None, "img/t.png"),
            &l
        ),
        vec!["img/t.png"]
    );
    assert_eq!(
        deps("tsx", &fx::tsx("../img/t.png"), &l),
        vec!["../img/t.png"]
    );
    // the MAT swatch uses the albedo texture only
    assert_eq!(
        deps(
            "mat",
            &fx::mat_new("{r: 1, g: 1, b: 1, a: 1}", Some(fx::GUID)),
            &l
        ),
        vec![format!("unity-guid:{}", fx::GUID)]
    );
    assert!(deps("mat", &fx::mat_new("{r: 1, g: 1, b: 1, a: 1}", None), &l).is_empty());
    for ext in ["svg", "swf", "stl", "dxf", "png"] {
        assert!(deps(ext, b"anything", &l).is_empty(), "{ext}");
    }
    // hostile references never become dependencies (".." is left to the fetcher)
    let mut hostile = Vec::new();
    for (i, src) in [
        "/etc/passwd",
        "C:/x.tsx",
        "\\\\srv\\x.tsx",
        "http://example.invalid/x.tsx",
        "../up.tsx",
    ]
    .iter()
    .enumerate()
    {
        hostile.push(format!(r#"<tileset firstgid="{}" source="{src}"/>"#, i + 1));
    }
    let tmx = format!(
        r#"<map orientation="orthogonal" width="1" height="1" tilewidth="8" tileheight="8">{}</map>"#,
        hostile.concat()
    );
    assert_eq!(deps("tmx", tmx.as_bytes(), &l), vec!["../up.tsx"]);
}

#[test]
fn tmx_external_image_is_joined_to_the_tsx_folder() {
    let png = fx::tileset_png();
    let mut m = HashMap::new();
    m.insert("../sets/a.tsx".to_string(), fx::tsx("img/../img/t.png"));
    m.insert("../sets/img/t.png".to_string(), png);
    let f = fx::fetch_map(m);
    let tmx = fx::tmx(fx::Enc::Csv, 1, 1, &[1], Some("../sets/a.tsx"), "");
    let e = analyze("tmx", "x", &tmx, &f, &Limits::default()).unwrap();
    assert_eq!(
        e.facts["deps"],
        json!([{"found": true, "uri": "../sets/a.tsx"}, {"found": true, "uri": "../sets/img/t.png"}])
    );
    assert_eq!(e.facts["tilesets"][0]["image"], "../sets/img/t.png");
}

#[test]
fn oversized_input_is_refused_for_new_formats() {
    let tight = Limits {
        max_file_bytes: 16,
        ..Limits::default()
    };
    let none = |_: &str| Err::<Vec<u8>, String>(String::new());
    for ext in ["svg", "swf", "stl", "3ds", "dxf", "tmx", "tsx", "mat"] {
        let e = analyze(ext, "x", &[b'a'; 17], &none, &tight).unwrap();
        assert_eq!(e.reason.as_deref(), Some("limit:file_bytes"), "{ext}");
    }
}

/// The WP-72A hostile set, on 16 MiB-stack threads as asset-catalog runs analyzers: an envelope
/// for every file, `failed`/`partial` where expected, never a caught panic, < 2 s each.
#[test]
fn wp72_hostile_set() {
    let all = gen::wp72::all();
    assert!(all.len() >= 50, "{}", all.len());
    for ext in ["svg", "swf", "stl", "3ds", "dxf", "tmx", "tsx", "mat"] {
        assert!(
            all.iter().any(|(n, _, _)| n.ends_with(&format!(".{ext}"))),
            "no hostile .{ext}"
        );
    }
    let mut slow = Vec::new();
    for (name, bytes, not_ok) in all {
        let ext = name.rsplit('.').next().unwrap().to_owned();
        let (env, took) = std::thread::Builder::new()
            .stack_size(16 * 1024 * 1024)
            .spawn(move || {
                let t = Instant::now();
                let none = |_: &str| Err::<Vec<u8>, String>("not found".into());
                let e = analyze(&ext, "x", &bytes, &none, &Limits::default());
                (e, t.elapsed())
            })
            .unwrap()
            .join()
            .expect("analyze must never panic outward");
        let env = env.unwrap();
        assert_ne!(env.reason.as_deref(), Some("panic"), "{name}");
        if not_ok {
            assert_ne!(env.status, AnalysisStatus::Ok, "{name}: {:?}", env.facts);
        }
        if took >= Duration::from_secs(2) {
            slow.push(format!("{name}: {took:?}"));
        }
    }
    assert!(slow.is_empty(), "over 2 s: {slow:?}");
}
