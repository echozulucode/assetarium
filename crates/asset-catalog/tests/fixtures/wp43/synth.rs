//! WP-43 synthetic fixtures: glTF/GLB models, PNGs, WAVs and a font, all generated here from
//! constants (nothing is copied from the commercial packs). Shared by the catalog and CLI tests.
#![allow(dead_code)]

/// Unit box: 24 vertices (position + normal), 36 u16 indices.
pub fn cube() -> (Vec<[f32; 3]>, Vec<[f32; 3]>, Vec<u16>) {
    let faces: [([f32; 3], [f32; 3], [f32; 3]); 6] = [
        ([1., 0., 0.], [0., 1., 0.], [0., 0., 1.]),
        ([-1., 0., 0.], [0., 0., 1.], [0., 1., 0.]),
        ([0., 1., 0.], [0., 0., 1.], [1., 0., 0.]),
        ([0., -1., 0.], [1., 0., 0.], [0., 0., 1.]),
        ([0., 0., 1.], [1., 0., 0.], [0., 1., 0.]),
        ([0., 0., -1.], [0., 1., 0.], [1., 0., 0.]),
    ];
    let (mut pos, mut nrm, mut idx) = (Vec::new(), Vec::new(), Vec::<u16>::new());
    for (n, u, v) in faces {
        let base = pos.len() as u16;
        for (su, sv) in [(-1.0f32, -1.0f32), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            let mut p = [0.0; 3];
            for k in 0..3 {
                p[k] = 0.5 * (n[k] + su * u[k] + sv * v[k]);
            }
            pos.push(p);
            nrm.push(n);
        }
        idx.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    (pos, nrm, idx)
}

pub fn cube_bin() -> Vec<u8> {
    let (pos, nrm, idx) = cube();
    let mut b: Vec<u8> = pos.iter().flatten().flat_map(|f| f.to_le_bytes()).collect();
    b.extend(nrm.iter().flatten().flat_map(|f| f.to_le_bytes()));
    b.extend(idx.iter().flat_map(|i| i.to_le_bytes()));
    while !b.len().is_multiple_of(4) {
        b.push(0);
    }
    b
}

pub struct Gltf<'a> {
    /// `None`: GLB (the buffer is the BIN chunk).
    pub buffer_uri: Option<&'a str>,
    /// A baseColor texture by URI.
    pub image_uri: Option<&'a str>,
    /// Joint nodes of a skin (0 = no skin).
    pub joints: usize,
    /// Declare an accessor count of 2^31 (a hostile model).
    pub hostile_count: bool,
    /// A distinguishing material name (so two models differ in bytes).
    pub material: &'a str,
}

impl Default for Gltf<'_> {
    fn default() -> Self {
        Gltf {
            buffer_uri: Some("cube.bin"),
            image_uri: None,
            joints: 0,
            hostile_count: false,
            material: "mat",
        }
    }
}

pub fn gltf_json(g: &Gltf) -> String {
    let bin_len = cube_bin().len();
    let buf = match g.buffer_uri {
        Some(u) => format!(r#"{{"uri":"{u}","byteLength":{bin_len}}}"#),
        None => format!(r#"{{"byteLength":{bin_len}}}"#),
    };
    let (tex_mat, images) = match g.image_uri {
        Some(u) => (
            r#""baseColorTexture":{"index":0},"#.to_owned(),
            format!(r#","images":[{{"uri":"{u}"}}],"textures":[{{"source":0}}]"#),
        ),
        None => (String::new(), String::new()),
    };
    let mut nodes = String::from(r#"{"name":"body","mesh":0"#);
    if g.joints > 0 {
        nodes.push_str(r#","skin":0"#);
    }
    nodes.push('}');
    let mut scene = String::from("0");
    let mut skins = String::new();
    if g.joints > 0 {
        let mut ids = Vec::new();
        for i in 0..g.joints {
            nodes.push_str(&format!(r#",{{"name":"joint_{i}"}}"#));
            scene.push_str(&format!(",{}", i + 1));
            ids.push((i + 1).to_string());
        }
        skins = format!(r#","skins":[{{"joints":[{}]}}]"#, ids.join(","));
    }
    let count = if g.hostile_count {
        2_147_483_648u64
    } else {
        24
    };
    format!(
        r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[{scene}]}}],"nodes":[{nodes}]{skins},
"meshes":[{{"primitives":[{{"attributes":{{"POSITION":0,"NORMAL":1}},"indices":2,"material":0}}]}}],
"materials":[{{"name":"{mat}","pbrMetallicRoughness":{{{tex_mat}"baseColorFactor":[0.9,0.5,0.2,1],"metallicFactor":0}}}}]{images},
"buffers":[{buf}],
"bufferViews":[{{"buffer":0,"byteOffset":0,"byteLength":288}},{{"buffer":0,"byteOffset":288,"byteLength":288}},{{"buffer":0,"byteOffset":576,"byteLength":72}}],
"accessors":[{{"bufferView":0,"componentType":5126,"count":{count},"type":"VEC3","min":[-0.5,-0.5,-0.5],"max":[0.5,0.5,0.5]}},{{"bufferView":1,"componentType":5126,"count":24,"type":"VEC3"}},{{"bufferView":2,"componentType":5123,"count":36,"type":"SCALAR"}}]}}"#,
        mat = g.material,
    )
}

pub fn glb(json: &str, bin: &[u8]) -> Vec<u8> {
    let mut j = json.as_bytes().to_vec();
    while !j.len().is_multiple_of(4) {
        j.push(b' ');
    }
    let mut b = bin.to_vec();
    while !b.len().is_multiple_of(4) {
        b.push(0);
    }
    let total = 12 + 8 + j.len() + 8 + b.len();
    let mut out = Vec::new();
    out.extend(b"glTF");
    out.extend(2u32.to_le_bytes());
    out.extend((total as u32).to_le_bytes());
    out.extend((j.len() as u32).to_le_bytes());
    out.extend(b"JSON");
    out.extend(&j);
    out.extend((b.len() as u32).to_le_bytes());
    out.extend(b"BIN\0");
    out.extend(&b);
    out
}

/// A GLB with no external references.
pub fn model_glb(material: &str, joints: usize) -> Vec<u8> {
    glb(
        &gltf_json(&Gltf {
            buffer_uri: None,
            joints,
            material,
            ..Default::default()
        }),
        &cube_bin(),
    )
}

fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &b in data {
        c ^= u32::from(b);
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

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], body: &[u8]) {
    out.extend((body.len() as u32).to_be_bytes());
    let mut t = kind.to_vec();
    t.extend(body);
    out.extend(&t);
    out.extend(crc32(&t).to_be_bytes());
}

/// PNG of `w` x `h` (RGBA, stored deflate blocks), each pixel from `f(x, y)`.
pub fn png(w: u32, h: u32, f: impl Fn(u32, u32) -> [u8; 4]) -> Vec<u8> {
    let mut raw = Vec::new();
    for y in 0..h {
        raw.push(0);
        for x in 0..w {
            raw.extend(f(x, y));
        }
    }
    let mut z = vec![0x78, 0x01];
    let mut chunks = raw.chunks(65535).peekable();
    while let Some(c) = chunks.next() {
        z.push(u8::from(chunks.peek().is_none()));
        z.extend((c.len() as u16).to_le_bytes());
        z.extend((!(c.len() as u16)).to_le_bytes());
        z.extend(c);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &v in &raw {
        a = (a + u32::from(v)) % 65521;
        b = (b + a) % 65521;
    }
    z.extend(((b << 16) | a).to_be_bytes());
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = Vec::new();
    ihdr.extend(w.to_be_bytes());
    ihdr.extend(h.to_be_bytes());
    ihdr.extend([8, 6, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &z);
    chunk(&mut out, b"IEND", &[]);
    out
}

/// A flat-colour PNG; `n` picks the colour so 48 of them are all different files.
pub fn swatch(n: u32) -> Vec<u8> {
    let c = [
        (n * 37 % 256) as u8,
        (n * 91 % 256) as u8,
        (n * 53 % 256) as u8,
        255,
    ];
    png(16, 16, move |x, y| {
        if (x / 4 + y / 4) % 2 == 0 {
            c
        } else {
            [30, 30, 30, 255]
        }
    })
}

/// Mono 16-bit PCM WAV, 8 kHz sine.
pub fn wav(seconds: f32) -> Vec<u8> {
    let rate = 8000u32;
    let n = (rate as f32 * seconds) as usize;
    let mut data = Vec::with_capacity(n * 2);
    for i in 0..n {
        let s = ((i as f32 / rate as f32 * 440.0 * std::f32::consts::TAU).sin() * 12000.0) as i16;
        data.extend(s.to_le_bytes());
    }
    let mut out = Vec::new();
    out.extend(b"RIFF");
    out.extend((36 + data.len() as u32).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(rate.to_le_bytes());
    out.extend((rate * 2).to_le_bytes());
    out.extend(2u16.to_le_bytes());
    out.extend(16u16.to_le_bytes());
    out.extend(b"data");
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(data);
    out
}

/// A tiny synthetic TrueType font (from the analyzer tests).
pub const MINI_TTF: &[u8] =
    include_bytes!("../../../../asset-analyze/tests/fixtures/wp41/mini.ttf");
