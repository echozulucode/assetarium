//! Synthetic fixtures for the WP-42 tests: everything is generated here, nothing is copied from
//! the commercial packs.
#![allow(dead_code)]

use asset_render::Raster;
use base64::Engine;

#[derive(Clone, Default)]
pub struct Mesh {
    pub pos: Vec<[f32; 3]>,
    pub nrm: Vec<[f32; 3]>,
    pub uv: Vec<[f32; 2]>,
    pub idx: Vec<u16>,
}

impl Mesh {
    pub fn append(&mut self, o: &Mesh) {
        let base = self.pos.len() as u16;
        self.pos.extend(&o.pos);
        self.nrm.extend(&o.nrm);
        self.uv.extend(&o.uv);
        self.idx.extend(o.idx.iter().map(|i| i + base));
    }
}

/// Axis-aligned box with outward CCW faces and normals.
pub fn box_mesh(min: [f32; 3], max: [f32; 3]) -> Mesh {
    let c = [
        (min[0] + max[0]) / 2.0,
        (min[1] + max[1]) / 2.0,
        (min[2] + max[2]) / 2.0,
    ];
    let h = [
        (max[0] - min[0]) / 2.0,
        (max[1] - min[1]) / 2.0,
        (max[2] - min[2]) / 2.0,
    ];
    // (normal, u, v) with u x v = normal
    let faces: [([f32; 3], [f32; 3], [f32; 3]); 6] = [
        ([1., 0., 0.], [0., 1., 0.], [0., 0., 1.]),
        ([-1., 0., 0.], [0., 0., 1.], [0., 1., 0.]),
        ([0., 1., 0.], [0., 0., 1.], [1., 0., 0.]),
        ([0., -1., 0.], [1., 0., 0.], [0., 0., 1.]),
        ([0., 0., 1.], [1., 0., 0.], [0., 1., 0.]),
        ([0., 0., -1.], [0., 1., 0.], [1., 0., 0.]),
    ];
    let mut m = Mesh::default();
    for (n, u, v) in faces {
        let base = m.pos.len() as u16;
        for (su, sv, uv) in [
            (-1.0f32, -1.0f32, [0.0, 1.0]),
            (1.0, -1.0, [1.0, 1.0]),
            (1.0, 1.0, [1.0, 0.0]),
            (-1.0, 1.0, [0.0, 0.0]),
        ] {
            let mut p = [0.0; 3];
            for k in 0..3 {
                p[k] = c[k] + h[k] * (n[k] + su * u[k] + sv * v[k]);
            }
            m.pos.push(p);
            m.nrm.push(n);
            m.uv.push(uv);
        }
        m.idx
            .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    m
}

pub fn unit_cube() -> Mesh {
    box_mesh([-0.5; 3], [0.5; 3])
}

/// A quad in the XY plane facing +Z (or -Z when `back`), with UVs.
pub fn quad(back: bool) -> Mesh {
    let mut m = Mesh {
        pos: vec![[-1., -1., 0.], [1., -1., 0.], [1., 1., 0.], [-1., 1., 0.]],
        nrm: vec![[0., 0., if back { -1. } else { 1. }]; 4],
        uv: vec![[0., 1.], [1., 1.], [1., 0.], [0., 0.]],
        idx: vec![0, 1, 2, 0, 2, 3],
    };
    if back {
        m.idx = vec![0, 2, 1, 0, 3, 2];
    }
    m
}

fn f32s(v: &[[f32; 3]]) -> Vec<u8> {
    v.iter()
        .flat_map(|p| p.iter().flat_map(|f| f.to_le_bytes()))
        .collect()
}

/// pos | nrm | uv | idx (each padded to 4 bytes).
pub fn bin_of(m: &Mesh) -> Vec<u8> {
    let mut b = f32s(&m.pos);
    b.extend(f32s(&m.nrm));
    for t in &m.uv {
        b.extend(t[0].to_le_bytes());
        b.extend(t[1].to_le_bytes());
    }
    for i in &m.idx {
        b.extend(i.to_le_bytes());
    }
    while !b.len().is_multiple_of(4) {
        b.push(0);
    }
    b
}

pub struct GltfOpts<'a> {
    /// `None` = GLB buffer (no uri).
    pub buffer_uri: Option<&'a str>,
    pub image_uri: Option<&'a str>,
    pub double_sided: bool,
    pub accessor_count_override: Option<u64>,
    pub extra_nodes: &'a str,
}

impl Default for GltfOpts<'_> {
    fn default() -> Self {
        GltfOpts {
            buffer_uri: Some("mesh.bin"),
            image_uri: None,
            double_sided: false,
            accessor_count_override: None,
            extra_nodes: "",
        }
    }
}

pub fn gltf_json(m: &Mesh, bin_len: usize, o: &GltfOpts) -> String {
    let nv = m.pos.len();
    let (po, no, to) = (0usize, nv * 12, nv * 24);
    let io = nv * 24 + if m.uv.is_empty() { 0 } else { nv * 8 };
    let ilen = m.idx.len() * 2;
    let cnt = o.accessor_count_override.unwrap_or(nv as u64);
    let buf = match o.buffer_uri {
        Some(u) => format!(r#"{{"uri":"{u}","byteLength":{bin_len}}}"#),
        None => format!(r#"{{"byteLength":{bin_len}}}"#),
    };
    let tex_mat = if o.image_uri.is_some() {
        r#""baseColorTexture":{"index":0},"#
    } else {
        ""
    };
    let images = match o.image_uri {
        Some(u) => format!(r#","images":[{{"uri":"{u}"}}],"textures":[{{"source":0}}]"#),
        None => String::new(),
    };
    let uv_attr = if m.uv.is_empty() {
        ""
    } else {
        r#","TEXCOORD_0":2"#
    };
    let uv_acc = if m.uv.is_empty() {
        String::new()
    } else {
        format!(r#",{{"bufferView":2,"componentType":5126,"count":{nv},"type":"VEC2"}}"#)
    };
    let uv_view = if m.uv.is_empty() {
        String::new()
    } else {
        format!(
            r#",{{"buffer":0,"byteOffset":{to},"byteLength":{}}}"#,
            nv * 8
        )
    };
    let idx_acc_i = if m.uv.is_empty() { 2 } else { 3 };
    let idx_view_i = if m.uv.is_empty() { 2 } else { 3 };
    let (mn, mx) = bounds(&m.pos);
    format!(
        r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0{extra}]}}],"nodes":[{{"mesh":0}}],
"meshes":[{{"primitives":[{{"attributes":{{"POSITION":0,"NORMAL":1{uv_attr}}},"indices":{idx_acc_i},"material":0}}]}}],
"materials":[{{"doubleSided":{ds},"pbrMetallicRoughness":{{{tex_mat}"baseColorFactor":[1,1,1,1],"metallicFactor":0}}}}]{images},
"buffers":[{buf}],
"bufferViews":[{{"buffer":0,"byteOffset":{po},"byteLength":{pl}}},{{"buffer":0,"byteOffset":{no},"byteLength":{pl}}}{uv_view},{{"buffer":0,"byteOffset":{io},"byteLength":{ilen}}}],
"accessors":[{{"bufferView":0,"componentType":5126,"count":{cnt},"type":"VEC3","min":[{},{},{}],"max":[{},{},{}]}},{{"bufferView":1,"componentType":5126,"count":{nv},"type":"VEC3"}}{uv_acc},{{"bufferView":{idx_view_i},"componentType":5123,"count":{},"type":"SCALAR"}}]}}"#,
        mn[0],
        mn[1],
        mn[2],
        mx[0],
        mx[1],
        mx[2],
        m.idx.len(),
        extra = o.extra_nodes,
        ds = o.double_sided,
        pl = nv * 12,
    )
}

fn bounds(p: &[[f32; 3]]) -> ([f32; 3], [f32; 3]) {
    let mut mn = [f32::MAX; 3];
    let mut mx = [f32::MIN; 3];
    for v in p {
        for k in 0..3 {
            mn[k] = mn[k].min(v[k]);
            mx[k] = mx[k].max(v[k]);
        }
    }
    (mn, mx)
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

/// glTF JSON with the buffer embedded as a data URI.
pub fn gltf_data_uri(m: &Mesh, o: &GltfOpts) -> String {
    let bin = bin_of(m);
    let uri = format!(
        "data:application/octet-stream;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(&bin)
    );
    gltf_json(
        m,
        bin.len(),
        &GltfOpts {
            buffer_uri: Some(&uri),
            image_uri: o.image_uri,
            double_sided: o.double_sided,
            accessor_count_override: o.accessor_count_override,
            extra_nodes: o.extra_nodes,
        },
    )
}

pub fn png_rgba(w: u32, h: u32, f: impl Fn(u32, u32) -> [u8; 4]) -> Vec<u8> {
    let mut img = image::RgbaImage::new(w, h);
    for y in 0..h {
        for x in 0..w {
            img.put_pixel(x, y, image::Rgba(f(x, y)));
        }
    }
    let mut out = Vec::new();
    image::DynamicImage::ImageRgba8(img)
        .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    out
}

pub struct Bbox {
    pub x0: u32,
    pub y0: u32,
    pub x1: u32,
    pub y1: u32,
}

/// Bounding box of pixels with alpha > 0 (inclusive max).
pub fn lit_bbox(r: &Raster) -> Option<Bbox> {
    let mut b: Option<Bbox> = None;
    for y in 0..r.height {
        for x in 0..r.width {
            if r.rgba[((y * r.width + x) * 4 + 3) as usize] > 0 {
                match &mut b {
                    None => {
                        b = Some(Bbox {
                            x0: x,
                            y0: y,
                            x1: x,
                            y1: y,
                        })
                    }
                    Some(b) => {
                        b.x0 = b.x0.min(x);
                        b.y0 = b.y0.min(y);
                        b.x1 = b.x1.max(x);
                        b.y1 = b.y1.max(y);
                    }
                }
            }
        }
    }
    b
}

pub fn px(r: &Raster, x: u32, y: u32) -> [u8; 4] {
    let o = ((y * r.width + x) * 4) as usize;
    [r.rgba[o], r.rgba[o + 1], r.rgba[o + 2], r.rgba[o + 3]]
}

pub fn no_fetch(_: &str) -> Result<Vec<u8>, String> {
    Err("fetch must not be called".into())
}

/// Deterministic xorshift noise.
pub fn noise_raster(w: u32, h: u32, seed: u32) -> Raster {
    let mut s = seed.wrapping_mul(2654435761).max(1);
    let mut r = Raster::new(w, h);
    for p in r.rgba.chunks_exact_mut(4) {
        for c in p.iter_mut().take(3) {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            *c = (s >> 8) as u8;
        }
        p[3] = 255;
    }
    r
}
