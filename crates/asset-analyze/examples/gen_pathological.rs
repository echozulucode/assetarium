//! Deterministic hostile files for every analyzer (§19.2.10): `just datasets` runs
//! `cargo run -p asset-analyze --example gen_pathological -- datasets/pathological`.
//! Everything is generated here; nothing is copied from any pack.

use std::fs;
use std::io;
use std::path::Path;

/// WP-72A: SVG, SWF, STL, 3DS, DXF, Tiled and Unity MAT (shared with the asset-render tests).
#[path = "pathological/wp72.rs"]
pub mod wp72;

/// WP-76A1: FBX and `.blend` (contract v5 §19.26.2-§19.26.4).
#[path = "pathological/wp76_fbx_blend.rs"]
pub mod wp76_fbx_blend;

/// WP-76A2: ZWS, SWF frames, TMX projections and binary DXF (contract v5 §19.26.4-§19.26.7).
#[path = "pathological/wp76_swf_tmx_dxf.rs"]
pub mod wp76_swf_tmx_dxf;

/// WP-77A (FE-8): renderer budgets (H1, H2, H3, L6, M1).
#[path = "pathological/wp77_fe8.rs"]
pub mod wp77_fe8;

/// What the analyzers are expected to do with a file.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Expect {
    /// An envelope with status `failed` or `partial`.
    NotOk,
    /// Any envelope (the file is hostile but legitimately analysable, e.g. unresolved URIs).
    Any,
}

pub struct Gen {
    pub name: &'static str,
    pub bytes: Vec<u8>,
    pub expect: Expect,
}

fn lcg(seed: u64, n: usize) -> Vec<u8> {
    let mut x = seed;
    (0..n)
        .map(|_| {
            x = x
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (x >> 33) as u8
        })
        .collect()
}

fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &b in data {
        c ^= b as u32;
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

fn png_chunk(out: &mut Vec<u8>, ty: &[u8; 4], data: &[u8]) {
    out.extend((data.len() as u32).to_be_bytes());
    let mut body = ty.to_vec();
    body.extend(data);
    out.extend(&body);
    out.extend(crc32(&body).to_be_bytes());
}

pub fn png_header(w: u32, h: u32, idat: &[u8]) -> Vec<u8> {
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = Vec::new();
    ihdr.extend(w.to_be_bytes());
    ihdr.extend(h.to_be_bytes());
    ihdr.extend([8, 6, 0, 0, 0]);
    png_chunk(&mut out, b"IHDR", &ihdr);
    png_chunk(&mut out, b"IDAT", idat);
    png_chunk(&mut out, b"IEND", &[]);
    out
}

fn glb_with(json: &[u8], declared_json_len: u32, declared_total: u32) -> Vec<u8> {
    let mut out = b"glTF".to_vec();
    out.extend(2u32.to_le_bytes());
    out.extend(declared_total.to_le_bytes());
    out.extend(declared_json_len.to_le_bytes());
    out.extend(0x4E4F534Au32.to_le_bytes());
    out.extend(json);
    out
}

const MINI_GLTF: &str = r#"{"asset":{"version":"2.0"},"scenes":[{"nodes":[0]}],"nodes":[{"mesh":0}],"meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}],"accessors":[{"componentType":5126,"count":3,"type":"VEC3"}]}"#;

// ---- FBX binary builders (version 7400, 32-bit offsets)

fn fbx_header(version: u32) -> Vec<u8> {
    let mut v = b"Kaydara FBX Binary  \0\x1a\0".to_vec();
    v.extend(version.to_le_bytes());
    v
}

fn rec32(end: u32, nprops: u32, plen: u32, name: &str) -> Vec<u8> {
    let mut v = Vec::new();
    v.extend(end.to_le_bytes());
    v.extend(nprops.to_le_bytes());
    v.extend(plen.to_le_bytes());
    v.push(name.len() as u8);
    v.extend(name.as_bytes());
    v
}

/// A node whose end offset points back to its own start (a loop).
pub fn fbx_end_offset_backwards() -> Vec<u8> {
    let mut v = fbx_header(7400);
    let at = v.len() as u32;
    v.extend(rec32(at, 0, 0, "Objects"));
    v.extend(vec![0u8; 13]);
    v
}

pub fn fbx_end_offset_past_eof() -> Vec<u8> {
    let mut v = fbx_header(7400);
    v.extend(rec32(0x7FFF_FFF0, 0, 0, "Objects"));
    v.extend(vec![0u8; 13]);
    v
}

/// `depth` nested nodes, each the only child of the previous one (valid offsets: the file is
/// rejected for its depth, not for being malformed).
pub fn fbx_deep(depth: usize) -> Vec<u8> {
    let h = fbx_header(7400).len() as u32;
    let d = depth as u32;
    let mut v = fbx_header(7400);
    for i in 0..d {
        let end = h + d * 14 + 13 * (d - 1 - i);
        v.extend(rec32(end, 0, 0, "N"));
    }
    v.extend(vec![0u8; 13 * (depth - 1)]);
    v.extend(vec![0u8; 13]);
    v
}

/// `Objects { Geometry { Vertices: d[2^32 - 1] } }`, the array header claiming ~4 G elements
/// with a 13-byte payload.
pub fn fbx_array_claims_4g() -> Vec<u8> {
    let h = fbx_header(7400).len() as u32;
    let vend = h + 20 + 21 + 21 + 13;
    let gend = vend + 13;
    let oend = gend + 13;
    let mut v = fbx_header(7400);
    v.extend(rec32(oend, 0, 0, "Objects"));
    v.extend(rec32(gend, 0, 0, "Geometry"));
    v.extend(rec32(vend, 1, 13, "Vertices"));
    v.push(b'd');
    v.extend(0xFFFF_FFFFu32.to_le_bytes());
    v.extend(0u32.to_le_bytes());
    v.extend(0xFFFF_FFF0u32.to_le_bytes());
    v.extend(vec![0u8; 13 * 3]);
    v.extend(vec![0u8; 13]);
    v
}

pub fn all() -> Vec<Gen> {
    let mut out: Vec<Gen> = Vec::new();
    let mut add = |name: &'static str, bytes: Vec<u8>, expect: Expect| {
        out.push(Gen {
            name,
            bytes,
            expect,
        })
    };

    // ---- glTF / GLB
    let good_glb = glb_with(MINI_GLTF.as_bytes(), MINI_GLTF.len() as u32, 0);
    add(
        "truncated.glb",
        good_glb[..good_glb.len() / 2].to_vec(),
        Expect::NotOk,
    );
    add(
        "json_len_past_eof.glb",
        glb_with(MINI_GLTF.as_bytes(), 0x7FFF_0000, 0x7FFF_0020),
        Expect::NotOk,
    );
    add(
        "json_len_4g.glb",
        glb_with(MINI_GLTF.as_bytes(), 0xFFFF_FFF8, 0xFFFF_FFFF),
        Expect::NotOk,
    );
    let deep = format!("{}1{}", "[".repeat(200), "]".repeat(200));
    add(
        "deep_json.gltf",
        format!(r#"{{"asset":{{"version":"2.0"}},"extras":{deep}}}"#).into_bytes(),
        Expect::NotOk,
    );
    let uris = [
        "../x.bin",
        "/etc/passwd",
        "C:\\x.bin",
        "\\\\srv\\share\\x.bin",
        "file:///x.bin",
    ];
    let images: Vec<String> = uris
        .iter()
        .map(|u| format!(r#"{{"uri":{}}}"#, serde_json::to_string(u).unwrap()))
        .collect();
    add(
        "hostile_uris.gltf",
        format!(
            r#"{{"asset":{{"version":"2.0"}},"buffers":[{{"uri":"../../etc/shadow","byteLength":12}}],"images":[{}]}}"#,
            images.join(",")
        )
        .into_bytes(),
        Expect::Any,
    );
    add(
        "accessor_count_2e31.gltf",
        br#"{"asset":{"version":"2.0"},"scenes":[{"nodes":[0]}],"nodes":[{"mesh":0}],"buffers":[{"uri":"a.bin","byteLength":12}],"bufferViews":[{"buffer":0,"byteLength":12}],"accessors":[{"bufferView":0,"componentType":5126,"count":2147483648,"type":"VEC3"}],"meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}]}"#.to_vec(),
        Expect::NotOk,
    );
    add(
        "data_uri_300mb_declared.gltf",
        br#"{"asset":{"version":"2.0"},"buffers":[{"uri":"data:application/octet-stream;base64,AAAA","byteLength":314572800}],"scenes":[{"nodes":[0]}],"nodes":[{"mesh":0}],"bufferViews":[{"buffer":0,"byteLength":314572800}],"accessors":[{"bufferView":0,"componentType":5126,"count":26214400,"type":"VEC3"}],"meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}]}"#.to_vec(),
        Expect::NotOk,
    );
    add("not_json.gltf", lcg(1, 4096), Expect::NotOk);

    // ---- OBJ / MTL
    let mut obj = String::from("mtllib ../../x.mtl\no flood\n");
    for i in 0..200_000u32 {
        obj.push_str(&format!("v {} 0 0\n", i % 1000));
    }
    obj.push_str("f 10000000 10000001 10000002 10000003\n");
    obj.push('f');
    for i in 0..170u32 {
        obj.push_str(&format!(" {}/{}/{}", i + 1, i + 1, i + 1));
    }
    obj.push('\n');
    add("flood.obj", obj.into_bytes(), Expect::Any);
    let mut mtl = String::from("newmtl all\n");
    for key in [
        "map_Kd", "map_Ka", "map_Ks", "map_Bump", "bump", "disp", "norm", "refl",
    ] {
        mtl.push_str(&format!(
            "{key} -blendu on -blendv on -cc on -clamp on -bm 1 -boost 1 -mm 0 1 -o 0 0 0 -s 1 1 1 -t 0 0 0 -texres 1 -imfchan r {}\n",
            "n".repeat(64 * 1024)
        ));
    }
    add("options.mtl", mtl.into_bytes(), Expect::Any);

    // ---- FBX
    add("offset_loop.fbx", fbx_end_offset_backwards(), Expect::NotOk);
    add(
        "offset_past_eof.fbx",
        fbx_end_offset_past_eof(),
        Expect::NotOk,
    );
    add("depth_10000.fbx", fbx_deep(10_000), Expect::NotOk);
    add("array_4g.fbx", fbx_array_claims_4g(), Expect::NotOk);
    let mut unterminated = String::from("; FBX 7.4.0 project file\nObjects:  {\n");
    for _ in 0..30 {
        unterminated.push_str("\tModel: 1, \"Model::a\", \"LimbNode\" {\n");
    }
    add("unterminated.fbx", unterminated.into_bytes(), Expect::NotOk);
    let mut bad_ver = fbx_header(9999);
    bad_ver.extend(vec![0u8; 64]);
    add("version_9999.fbx", bad_ver, Expect::NotOk);

    // ---- images
    add(
        "header_65536.png",
        png_header(65_536, 65_536, &[0x78, 0x9c, 0, 0, 0, 0, 0, 0]),
        Expect::NotOk,
    );
    add(
        "bomb_16384.png",
        png_header(16_384, 16_384, &[0x78, 0x9c, 0x63, 0, 0, 0, 1, 0, 1]),
        Expect::NotOk,
    );
    add(
        "bomb_8000_truncated.png",
        png_header(
            8_000,
            8_000,
            &[0x78, 0x9c, 0x63, 0x60, 0x18, 0x05, 0xA3, 0x60, 0x14, 0x0C],
        ),
        Expect::NotOk,
    );
    let mut gif = b"GIF89a\x01\x00\x01\x00\x80\x00\x00\x00\x00\x00\xFF\xFF\xFF".to_vec();
    for _ in 0..10_000 {
        gif.extend(b"\x2C\x00\x00\x00\x00\x01\x00\x01\x00\x00\x02\x02\x44\x01\x00");
    }
    gif.push(0x3B);
    add("frames_10000.gif", gif, Expect::NotOk);
    add(
        "random.jpg",
        [&b"\xFF\xD8\xFF\xE0"[..], &lcg(2, 2000)].concat(),
        Expect::NotOk,
    );
    add(
        "random.bmp",
        [&b"BM"[..], &lcg(3, 500)].concat(),
        Expect::NotOk,
    );
    add(
        "random.webp",
        [&b"RIFF\xFF\xFF\xFF\x7FWEBPVP8 "[..], &lcg(4, 300)].concat(),
        Expect::NotOk,
    );

    // ---- audio
    let mut wav = b"RIFF\xFF\xFF\xFF\xFFWAVEfmt \x10\x00\x00\x00\x01\x00\x01\x00\x40\x1F\x00\x00\x80\x3E\x00\x00\x02\x00\x10\x00data".to_vec();
    wav.extend(0xFFFF_FFFFu32.to_le_bytes());
    assert_eq!(wav.len(), 44);
    add("data_4g.wav", wav, Expect::Any);
    let mut ogg = b"OggS\x00\x02\x00\x00\x00\x00\x00\x00\x00\x00\x01\x00\x00\x00\x00\x00\x00\x00\xDE\xAD\xBE\xEF\x01\x1E".to_vec();
    ogg.extend(b"\x01vorbis\x00\x00\x00\x00\x01\x44\xAC\x00\x00");
    ogg.extend(lcg(5, 64));
    add("bad_crc.ogg", ogg, Expect::NotOk);
    add("random.mp3", lcg(6, 64 * 1024), Expect::NotOk);
    add(
        "random.flac",
        [&b"fLaC"[..], &lcg(7, 400)].concat(),
        Expect::NotOk,
    );

    // ---- fonts
    let mut ttf = b"\x00\x01\x00\x00\x00\x05\x00\x80\x00\x02\x00\x00".to_vec();
    for tag in [b"cmap", b"glyf", b"head", b"loca", b"maxp"] {
        ttf.extend(tag);
        ttf.extend([0u8; 4]);
        ttf.extend(12u32.to_be_bytes()); // every table points at the directory itself
        ttf.extend(0x0FFF_FFFFu32.to_be_bytes());
    }
    add("offset_loop.ttf", ttf, Expect::NotOk);
    let mut fnt = String::from("info face=\"x\" size=8\ncommon lineHeight=8 pages=1000000\n");
    for i in 0..1_000_000u32 {
        fnt.push_str(&format!("page id={i} file=\"p{i}.png\"\n"));
    }
    add("pages_1e6.fnt", fnt.into_bytes(), Expect::NotOk);
    add("random.ttf", lcg(8, 3000), Expect::NotOk);

    // ---- atlases
    add(
        "billion_laughs.xml",
        br#"<?xml version="1.0"?>
<!DOCTYPE lolz [
 <!ENTITY lol "lol">
 <!ENTITY lol1 "&lol;&lol;&lol;&lol;&lol;&lol;&lol;&lol;&lol;&lol;">
 <!ENTITY lol2 "&lol1;&lol1;&lol1;&lol1;&lol1;&lol1;&lol1;&lol1;&lol1;&lol1;">
 <!ENTITY lol3 "&lol2;&lol2;&lol2;&lol2;&lol2;&lol2;&lol2;&lol2;&lol2;&lol2;">
 <!ENTITY lol9 "&lol3;&lol3;&lol3;&lol3;&lol3;&lol3;&lol3;&lol3;&lol3;&lol3;">
]>
<TextureAtlas imagePath="&lol9;"><SubTexture name="&lol9;" x="0" y="0" width="1" height="1"/></TextureAtlas>"#
            .to_vec(),
        Expect::Any,
    );
    add(
        "external_entity.xml",
        br#"<?xml version="1.0"?><!DOCTYPE a [<!ENTITY x SYSTEM "file:///etc/passwd">]><a>&x;</a>"#
            .to_vec(),
        Expect::NotOk,
    );
    add(
        "deep_atlas.json",
        format!("{}{}", "[".repeat(10_000), "]".repeat(10_000)).into_bytes(),
        Expect::NotOk,
    );

    // ---- WP-72A formats
    for (name, bytes, not_ok) in wp72::all() {
        add(
            name,
            bytes,
            if not_ok { Expect::NotOk } else { Expect::Any },
        );
    }

    // ---- WP-76 formats
    for (name, bytes, not_ok) in wp76_fbx_blend::all()
        .into_iter()
        .chain(wp76_swf_tmx_dxf::all())
        .chain(wp77_fe8::all())
    {
        add(
            name,
            bytes,
            if not_ok { Expect::NotOk } else { Expect::Any },
        );
    }
    out
}

/// Write every file into `dir`; returns the names.
pub fn generate(dir: &Path) -> io::Result<Vec<String>> {
    fs::create_dir_all(dir)?;
    let mut names = Vec::new();
    for g in all() {
        fs::write(dir.join(g.name), &g.bytes)?;
        names.push(g.name.to_owned());
    }
    Ok(names)
}

#[allow(dead_code)]
fn main() {
    let dir = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "datasets/pathological".into());
    match generate(Path::new(&dir)) {
        Ok(n) => println!("wrote {} files to {dir}", n.len()),
        Err(e) => {
            eprintln!("gen_pathological: {e}");
            std::process::exit(1);
        }
    }
}
