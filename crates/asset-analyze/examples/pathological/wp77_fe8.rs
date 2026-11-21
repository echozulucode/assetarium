//! WP-77A hostile files: the FE-8 renderer recipes (H1, H2, H3, L6, M1). Generated, never
//! copied. Used by `gen_pathological` (and so by `just datasets`) and by the `asset-analyze` and
//! `asset-render` WP-77A tests (`#[path]`, beside `wp76_fbx_blend.rs`, whose FBX writer this
//! file reuses as `super::wp76_fbx_blend`). Only std, flate2 and lzma-rs, which both crates
//! depend on.
//!
//! - [`fbx_shared_geometry`] (H1): one geometry with millions of vertices shared by many models;
//! - [`fbx_fill`] (H2): one triangle drawn `t` times (zlib makes the index array tiny);
//! - [`fbx_textures`] (H3): `k` materials, each with an embedded 4000 x 4000 PNG;
//! - [`fbx_texture_lookups`] (H3, fetch): `k` distinct lookups that resolve to one file;
//! - [`fbx_zlib_reserve`] (L6): a zlib array that claims the whole element budget, garbage payload;
//! - [`zws_literal`] (M1): a literal-heavy LZMA SWF (lzma-rs' encoder writes literals only).
#![allow(dead_code)]

use super::wp76_fbx_blend::fbxw::{self, n, s, N, P};
use super::wp76_fbx_blend::scene::{geo, material, model, Layer, Scene, Tex, Video};
use std::io::Write;

/// `(file name, bytes, must end failed/partial)`.
pub type Hostile = (&'static str, Vec<u8>, bool);

/// A deterministic 32-bit generator (xorshift).
struct Rng(u32);

impl Rng {
    fn next(&mut self) -> u32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        x
    }
}

// ---------------------------------------------------------------- streamed arrays

/// A zlib array of `len` elements of `kind` (`elem` bytes each, little-endian, written by
/// `put`), compressed as it is produced: only the compressed bytes are ever held, so a recipe
/// of millions of elements costs the generator (and the processes that hold the whole set)
/// a few hundred KB.
fn zlib_array(kind: u8, len: usize, put: impl Fn(usize, &mut Vec<u8>)) -> P {
    // level 1: the large recipes compress tens of MB, and the dataset is generated per test
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
    let mut buf = Vec::with_capacity(1 << 16);
    for i in 0..len {
        put(i, &mut buf);
        if buf.len() >= 60_000 {
            z.write_all(&buf).unwrap();
            buf.clear();
        }
    }
    z.write_all(&buf).unwrap();
    let data = z.finish().unwrap();
    P::ArrRaw {
        kind,
        len: len as u32,
        enc: 1,
        clen: data.len() as u32,
        data,
    }
}

/// Replace the first property of every node `name` under `Objects/Geometry` (at any depth, so
/// layer elements too) with `p`.
fn set_array(nodes: &mut [N], name: &str, p: &P) {
    fn walk(n: &mut N, name: &str, p: &P) {
        for k in n.kids.iter_mut() {
            if k.name == name {
                k.props[0] = p.clone();
            }
            walk(k, name, p);
        }
    }
    for o in nodes.iter_mut().filter(|o| o.name == "Objects") {
        for g in o.kids.iter_mut().filter(|g| g.name == "Geometry") {
            walk(g, name, p);
        }
    }
}

/// `elems` `d` elements, all zero but `[3]` and `[7]` (one triangle `(0,0,0) (1,0,0) (0,1,0)`).
fn one_triangle_verts(elems: usize) -> P {
    zlib_array(b'd', elems.max(9), |i, out| {
        let x: f64 = if i == 3 || i == 7 { 1.0 } else { 0.0 };
        out.extend(x.to_le_bytes())
    })
}

// ---------------------------------------------------------------- H1

/// One geometry whose `Vertices` has `elems` `d` elements, all zero except one triangle
/// (`PolygonVertexIndex` = `[0, 1, -3]`), shared by `models` mesh models. FE-8 H1 used 1,000
/// models and 6.6M elements (285 KB).
pub fn fbx_shared_geometry(models: usize, elems: usize) -> Vec<u8> {
    let mut sc = Scene {
        geos: vec![geo(1, vec![0.0; 9], vec![0, 1, -3])],
        ..Default::default()
    };
    for m in 0..models as i64 {
        sc.models.push(model(1000 + m, "Mesh"));
        sc.conns.push(("OO", 1000 + m, 0, None));
        sc.conns.push(("OO", 1, 1000 + m, None));
    }
    let mut nodes = sc.nodes();
    set_array(&mut nodes, "Vertices", &one_triangle_verts(elems));
    fbxw::binary(7400, true, &nodes)
}

/// As [`fbx_shared_geometry`], each model moved to its own place in a 40-wide grid, so the
/// triangles do not overlap and the render is cheap to fill: only the transforms are heavy.
pub fn fbx_shared_geometry_spread(models: usize, elems: usize) -> Vec<u8> {
    let mut sc = Scene {
        geos: vec![geo(1, vec![0.0; 9], vec![0, 1, -3])],
        ..Default::default()
    };
    for m in 0..models as i64 {
        let mut md = model(1000 + m, "Mesh");
        md.vecs.push((
            "Lcl Translation",
            [(m % 40) as f64 * 1.5, (m / 40) as f64 * 1.5, 0.0],
        ));
        sc.models.push(md);
        sc.conns.push(("OO", 1000 + m, 0, None));
        sc.conns.push(("OO", 1, 1000 + m, None));
    }
    let mut nodes = sc.nodes();
    set_array(&mut nodes, "Vertices", &one_triangle_verts(elems));
    fbxw::binary(7400, true, &nodes)
}

// ---------------------------------------------------------------- H2

/// Three vertices and `PolygonVertexIndex` = `[0, 1, -3]` repeated `t` times, normals and UVs
/// `AllSame` / `Direct`. FE-8 H2: t = 100,000 (3,139 bytes) and t = 4,000,000 (94 KB).
pub fn fbx_fill(t: usize) -> Vec<u8> {
    let mut g = geo(
        2000,
        vec![0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0],
        vec![0, 1, -3],
    );
    g.normals = Some(Layer {
        mapping: "AllSame",
        reference: "Direct",
        data: vec![0.0, 0.0, 1.0],
        index: None,
    });
    g.uvs = Some(Layer {
        mapping: "AllSame",
        reference: "Direct",
        data: vec![0.0, 0.0],
        index: None,
    });
    let mut nodes = super::wp76_fbx_blend::scene::single(g).nodes();
    let poly = zlib_array(b'i', 3 * t, |i, out| {
        out.extend([0i32, 1, -3][i % 3].to_le_bytes())
    });
    set_array(&mut nodes, "PolygonVertexIndex", &poly);
    fbxw::binary(7400, true, &nodes)
}

/// As [`fbx_fill`], but each triangle is a little nearer the camera than the one before, so
/// every one passes the depth test and is shaded in full (the costliest fill).
pub fn fbx_fill_near(t: usize) -> Vec<u8> {
    let mut v = Vec::with_capacity(t * 9);
    let mut poly = Vec::with_capacity(t * 3);
    for i in 0..t {
        let z = i as f64 * 1e-6;
        v.extend([0.0, 0.0, z, 1.0, 0.0, z, 0.0, 1.0, z]);
        let b = (3 * i) as i32;
        poly.extend([b, b + 1, -(b + 2) - 1]);
    }
    let mut g = geo(2000, v, poly);
    g.normals = Some(Layer {
        mapping: "AllSame",
        reference: "Direct",
        data: vec![0.0, 0.0, 1.0],
        index: None,
    });
    super::wp76_fbx_blend::scene::single(g).binary(7400, true)
}

/// H2 in OBJ (the fill budget is shared by every model format): one triangle `t` times, about
/// 8 bytes a triangle.
pub fn obj_fill(t: usize) -> Vec<u8> {
    let mut s = String::from("v 0 0 0\nv 1 0 0\nv 0 1 0\n");
    s.push_str(&"f 1 2 3\n".repeat(t));
    s.into_bytes()
}

/// H2 in binary STL: one triangle `t` times (50 bytes a triangle).
pub fn stl_fill(t: usize) -> Vec<u8> {
    let mut v = vec![0u8; 80];
    v.extend((t as u32).to_le_bytes());
    let mut tri = Vec::with_capacity(50);
    for x in [
        0.0f32, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0,
    ] {
        tri.extend(x.to_le_bytes());
    }
    tri.extend([0, 0]);
    for _ in 0..t {
        v.extend(&tri);
    }
    v
}

// ---------------------------------------------------------------- H3

fn chunk(out: &mut Vec<u8>, ty: &[u8; 4], data: &[u8]) {
    out.extend((data.len() as u32).to_be_bytes());
    let mut crc = flate2::Crc::new();
    crc.update(ty);
    crc.update(data);
    out.extend(ty);
    out.extend(data);
    out.extend(crc.sum().to_be_bytes());
}

/// A `w` x `h` RGBA PNG of one colour, streamed row by row (no full image in memory): the first
/// row unfiltered, the rest `Up` (all zero), zlib level 9. 4000 x 4000 is about 70 KB.
pub fn solid_png(w: u32, h: u32, rgba: [u8; 4]) -> Vec<u8> {
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = Vec::new();
    ihdr.extend(w.to_be_bytes());
    ihdr.extend(h.to_be_bytes());
    ihdr.extend([8, 6, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
    let mut row = vec![0u8; 1 + 4 * w as usize];
    for x in 0..w as usize {
        row[1 + 4 * x..5 + 4 * x].copy_from_slice(&rgba);
    }
    z.write_all(&row).unwrap();
    let up = {
        let mut r = vec![0u8; 1 + 4 * w as usize];
        r[0] = 2;
        r
    };
    for _ in 1..h {
        z.write_all(&up).unwrap();
    }
    chunk(&mut out, b"IDAT", &z.finish().unwrap());
    chunk(&mut out, b"IEND", &[]);
    out
}

/// `k` triangles in a row, each with its own material (`LayerElementMaterial` `ByPolygon`),
/// texture (`OP … "DiffuseColor"`) and `Video`. With `content`, each video embeds `content(i)`;
/// without, the texture's `RelativeFilename` is `lookup(i)` and nothing is embedded.
fn textured_strip(
    k: usize,
    content: &dyn Fn(usize) -> Option<Vec<u8>>,
    lookup: &dyn Fn(usize) -> String,
) -> Vec<u8> {
    let mut v = Vec::new();
    let mut poly = Vec::new();
    let mut uv = Vec::new();
    for i in 0..k {
        let x = i as f64 * 1.1;
        v.extend([x, 0.0, 0.0, x + 1.0, 0.0, 0.0, x, 1.0, 0.0]);
        let b = (3 * i) as i32;
        poly.extend([b, b + 1, -(b + 2) - 1]);
        uv.extend([0.0, 0.0, 1.0, 0.0, 0.0, 1.0]);
    }
    let mut g = geo(2000, v, poly);
    g.uvs = Some(Layer {
        mapping: "ByVertice",
        reference: "Direct",
        data: uv,
        index: None,
    });
    g.mats = Some(("ByPolygon", (0..k as i32).collect()));
    let mut sc = super::wp76_fbx_blend::scene::single(g);
    for i in 0..k as i64 {
        let (mat, tex, vid) = (100 + i, 100_000 + i, 200_000 + i);
        sc.materials.push(material(mat, [1.0, 1.0, 1.0]));
        let name = lookup(i as usize);
        sc.textures.push(Tex {
            id: tex,
            rel: Some(name.clone()),
            file: None,
        });
        sc.videos.push(Video {
            id: vid,
            rel: Some(name),
            file: None,
            content: content(i as usize),
        });
        sc.conns.push(("OO", mat, 1000, None));
        sc.conns.push(("OP", tex, mat, Some("DiffuseColor")));
        sc.conns.push(("OO", vid, tex, None));
    }
    sc.binary(7400, false)
}

/// FE-8 H3: `k` materials, each embedding a `side` x `side` solid PNG. `distinct`: a different
/// colour per texture (no two contents equal); else every video embeds the same bytes.
pub fn fbx_textures(k: usize, side: u32, distinct: bool) -> Vec<u8> {
    let same = solid_png(side, side, [200, 40, 40, 255]);
    let content = |i: usize| {
        Some(if distinct {
            solid_png(side, side, [i as u8, 255 - i as u8, 40, 255])
        } else {
            same.clone()
        })
    };
    textured_strip(k, &content, &|i| format!("t{i}.png"))
}

/// The image every lookup of [`fbx_texture_lookups`] resolves to (by the §19.26.2
/// final-component rule): `wp77_t.png` beside it.
pub const LOOKUP_TARGET: &str = "wp77_t.png";

/// FE-8 H3 through `fetch`: `k` textures whose lookups `d{i}/wp77_t.png` are distinct strings
/// that all resolve to [`LOOKUP_TARGET`] in the FBX's folder.
pub fn fbx_texture_lookups(k: usize) -> Vec<u8> {
    textured_strip(k, &|_| None, &|i| format!("d{i}/{LOOKUP_TARGET}"))
}

// ---------------------------------------------------------------- L6

/// FE-8 L6: a zlib `Vertices` of kind `b` claiming 20M elements (the whole element budget,
/// 160 MB as `f64`) with an 18 KB payload that is not a zlib stream.
pub fn fbx_zlib_reserve() -> Vec<u8> {
    let len = 20_000_000u32;
    let clen = len / 1100 + 1;
    let mut r = Rng(77);
    let data: Vec<u8> = (0..clen).map(|_| r.next() as u8).collect();
    let nodes = vec![
        n(
            "Objects",
            vec![],
            vec![
                n(
                    "Geometry",
                    vec![P::L(2), P::Name("G".into(), "Geometry".into()), s("Mesh")],
                    vec![
                        n(
                            "Vertices",
                            vec![P::ArrRaw {
                                kind: b'b',
                                len,
                                enc: 1,
                                clen,
                                data,
                            }],
                            vec![],
                        ),
                        n("PolygonVertexIndex", vec![P::ArrI(vec![0, 1, -3])], vec![]),
                    ],
                ),
                n(
                    "Model",
                    vec![P::L(1), P::Name("M".into(), "Model".into()), s("Mesh")],
                    vec![],
                ),
            ],
        ),
        n(
            "Connections",
            vec![],
            vec![
                n("C", vec![s("OO"), P::L(1), P::L(0)], vec![]),
                n("C", vec![s("OO"), P::L(2), P::L(1)], vec![]),
            ],
        ),
    ];
    fbxw::binary(7400, false, &nodes)
}

// ---------------------------------------------------------------- M1

/// The body of a 8000 x 8000 px, 12 fps, 2-frame SWF whose one unknown tag (77, long form)
/// holds `payload` bytes of 4-bit noise, then two ShowFrames and End: `(header bytes, tail)`
/// around the payload.
fn zws_parts(payload: u64) -> (Vec<u8>, Vec<u8>) {
    // RECT with 15-bit fields: 5 + 60 bits = 9 bytes
    let fields = [0u32, 8000, 0, 8000];
    let mut bits: Vec<bool> = (0..5).rev().map(|b| (15 >> b) & 1 == 1).collect();
    for f in fields {
        bits.extend((0..15).rev().map(|b| (f >> b) & 1 == 1));
    }
    while !bits.len().is_multiple_of(8) {
        bits.push(false);
    }
    let mut head: Vec<u8> = bits
        .chunks(8)
        .map(|c| c.iter().fold(0u8, |a, b| (a << 1) | *b as u8))
        .collect();
    head.extend((12u16 << 8).to_le_bytes());
    head.extend(2u16.to_le_bytes());
    head.extend(((77u16 << 6) | 0x3F).to_le_bytes());
    head.extend((payload as u32).to_le_bytes());
    let mut tail = Vec::new();
    for _ in 0..2 {
        tail.extend((1u16 << 6).to_le_bytes());
    }
    tail.extend(0u16.to_le_bytes());
    (head, tail)
}

/// A reader of `head`, `payload` bytes of 4-bit noise, then `tail` (nothing held in memory).
struct Body {
    head: Vec<u8>,
    tail: Vec<u8>,
    left: u64,
    pos: usize,
    rng: Rng,
    buf: Vec<u8>,
    at: usize,
}

impl std::io::Read for Body {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        let b = std::io::BufRead::fill_buf(self)?;
        let k = b.len().min(out.len());
        out[..k].copy_from_slice(&b[..k]);
        std::io::BufRead::consume(self, k);
        Ok(k)
    }
}

impl std::io::BufRead for Body {
    fn fill_buf(&mut self) -> std::io::Result<&[u8]> {
        if self.at < self.buf.len() {
            return Ok(&self.buf[self.at..]);
        }
        self.buf.clear();
        self.at = 0;
        if self.pos < self.head.len() {
            self.buf.extend_from_slice(&self.head[self.pos..]);
            self.pos = self.head.len();
        } else if self.left > 0 {
            let k = self.left.min(1 << 16) as usize;
            for _ in 0..k {
                self.buf.push((self.rng.next() >> 7) as u8 & 0x0F);
            }
            self.left -= k as u64;
        } else if self.pos == self.head.len() {
            self.buf.extend_from_slice(&self.tail);
            self.pos += 1;
        }
        Ok(&self.buf)
    }

    fn consume(&mut self, k: usize) {
        self.at += k;
    }
}

/// The payload that makes a [`zws_literal`] body declare exactly `declared` bytes (header
/// included).
pub fn zws_payload_for(declared: u64) -> u64 {
    let (head, tail) = zws_parts(0);
    declared - 8 - head.len() as u64 - tail.len() as u64
}

/// FE-8 M1: a ZWS whose body carries `payload` bytes of 4-bit noise, compressed by lzma-rs
/// (literals only, so the decoder decodes one literal per byte: its slowest path). With
/// `stream_cap`, the LZMA stream is cut after that many bytes (the header still declares the
/// whole body): a file past the ZWS cap is refused from its header, so the stream past the cap
/// is never read and need not be generated.
pub fn zws_literal(payload: u64, stream_cap: Option<u64>) -> Vec<u8> {
    let (head, tail) = zws_parts(payload);
    let body_len = head.len() as u64 + payload + tail.len() as u64;
    let gen_payload = match stream_cap {
        // ~ 2 stream bytes per 3 body bytes for 4-bit literals; generate a little more
        Some(c) => payload.min(c * 2),
        None => payload,
    };
    let mut body = Body {
        head,
        tail,
        left: gen_payload,
        pos: 0,
        rng: Rng(0x5eed),
        buf: Vec::new(),
        at: 0,
    };
    let mut lz = Vec::new();
    lzma_rs::lzma_compress_with_options(
        &mut body,
        &mut lz,
        &lzma_rs::compress::Options {
            unpacked_size: lzma_rs::compress::UnpackedSize::WriteToHeader(Some(body_len)),
        },
    )
    .unwrap();
    // .lzma: 5 property bytes, 8 size bytes, the stream
    let mut stream = lz[13..].to_vec();
    if let Some(c) = stream_cap {
        stream.truncate(c as usize);
    }
    let mut out = b"ZWS\x0d".to_vec();
    out.extend((8 + body_len as u32).to_le_bytes());
    out.extend((stream.len() as u32).to_le_bytes());
    out.extend(&lz[..5]);
    out.extend(stream);
    out
}

// ---------------------------------------------------------------- QA-10 (D-1, D-2, D-3)

/// QA-10 D-1 (`q-fbx-overdraw`): a quad's two halves, each over the whole view, repeated: `t`
/// triangles (200,000 is 6.6 KB; 3,900,000 is 114 KB).
pub fn fbx_overdraw(t: usize) -> Vec<u8> {
    let g = geo(
        2000,
        vec![
            -1.0, -1.0, 0.0, 1.0, -1.0, 0.0, 1.0, 1.0, 0.0, -1.0, 1.0, 0.0,
        ],
        vec![0, 1, -3],
    );
    let mut nodes = super::wp76_fbx_blend::scene::single(g).nodes();
    let poly = zlib_array(b'i', 3 * t, |i, out| {
        let tri = if (i / 3) % 2 == 0 {
            [0i32, 1, -3]
        } else {
            [0, 2, -4]
        };
        out.extend(tri[i % 3].to_le_bytes())
    });
    set_array(&mut nodes, "PolygonVertexIndex", &poly);
    fbxw::binary(7500, true, &nodes)
}

/// QA-10 D-1 control: the same two triangles `t` times as a binary STL (200,000 is 10 MB).
pub fn stl_overdraw(t: usize) -> Vec<u8> {
    let mut v = b"wp77 overdraw".to_vec();
    v.resize(80, b' ');
    v.extend((t as u32).to_le_bytes());
    let tri = |p: [f32; 9]| {
        let mut b = Vec::with_capacity(50);
        for x in [0.0f32, 0.0, 1.0].iter().chain(p.iter()) {
            b.extend(x.to_le_bytes());
        }
        b.extend([0, 0]);
        b
    };
    let t1 = tri([-1.0, -1.0, 0.0, 1.0, -1.0, 0.0, 1.0, 1.0, 0.0]);
    let t2 = tri([-1.0, -1.0, 0.0, 1.0, 1.0, 0.0, -1.0, 1.0, 0.0]);
    for i in 0..t {
        v.extend(if i % 2 == 0 { &t1 } else { &t2 });
    }
    v
}

/// A `side` x `side` vertex grid (`d`), triangles over its quads (wrapping), as `PolygonVertexIndex`
/// of `tris` triangles; with `corner_normals`, `ByPolygonVertex` / `Direct` normals (3 per
/// corner), else `ByVertice` normals (3 per vertex). Streamed.
fn fbx_grid(side: usize, tris: usize, corner_normals: bool) -> Vec<u8> {
    let mut g = geo(2000, vec![0.0; 9], vec![0, 1, -3]);
    g.normals = Some(Layer {
        mapping: if corner_normals {
            "ByPolygonVertex"
        } else {
            "ByVertice"
        },
        reference: "Direct",
        data: vec![0.0, 0.0, 1.0],
        index: None,
    });
    let mut nodes = super::wp76_fbx_blend::scene::single(g).nodes();
    let n = side;
    let verts = zlib_array(b'd', 3 * n * n, |i, out| {
        let (v, k) = (i / 3, i % 3);
        let (y, x) = (v / n, v % n);
        let c = [x as f64, y as f64, ((x * y) % 5) as f64 * 0.1][k];
        out.extend(c.to_le_bytes())
    });
    let poly = zlib_array(b'i', 3 * tris, |i, out| {
        let (t, k) = (i / 3, i % 3);
        let q = (t / 2) % ((n - 1) * (n - 1));
        let (y, x) = (q / (n - 1), q % (n - 1));
        let a = (y * n + x) as i32;
        let n = n as i32;
        let c = if t % 2 == 0 {
            [a, a + 1, -(a + n) - 1]
        } else {
            [a + 1, a + n + 1, -(a + n) - 1]
        };
        out.extend(c[k].to_le_bytes())
    });
    let normals = zlib_array(
        b'd',
        if corner_normals { 9 * tris } else { 3 * n * n },
        |i, out| out.extend([0.0f64, 0.0, 1.0][i % 3].to_le_bytes()),
    );
    set_array(&mut nodes, "Vertices", &verts);
    set_array(&mut nodes, "PolygonVertexIndex", &poly);
    set_array(&mut nodes, "Normals", &normals);
    fbxw::binary(7500, true, &nodes)
}

/// QA-10 D-2 (`q-fbx-worst`): 1000 x 1000 vertices, 3,990,000 triangles, `ByVertice` normals:
/// 17.97M elements, under the WP-76 caps (4M triangles, 20M elements).
pub fn fbx_worst_qa10() -> Vec<u8> {
    fbx_grid(1000, 3_990_000, false)
}

/// D-2 at the WP-77A caps: 999,999 triangles (the FBX cap is 1,000,000) and just under the 20M
/// element budget with the 3M-element index array: `corner` = per-corner normals (9M elements)
/// over a 1580 x 1580 grid (7.49M), else `ByVertice` normals over a 1680 x 1680 grid
/// (8.47M + 8.47M).
pub fn fbx_worst_at_caps(corner: bool) -> Vec<u8> {
    if corner {
        fbx_grid(1580, 999_999, true)
    } else {
        fbx_grid(1680, 999_999, false)
    }
}

fn b64(b: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity(b.len().div_ceil(3) * 4);
    for c in b.chunks(3) {
        let v = (c[0] as u32) << 16
            | (*c.get(1).unwrap_or(&0) as u32) << 8
            | *c.get(2).unwrap_or(&0) as u32;
        for k in 0..4 {
            if k <= c.len() {
                s.push(T[((v >> (18 - 6 * k)) & 63) as usize] as char);
            } else {
                s.push('=');
            }
        }
    }
    s
}

/// An isometric `n` x `n` map, 4 layers of gid 1 everywhere, 64 x 32 cells; the tileset is
/// `image` (`iw` x `ih`) of tiles `tw` x `th`.
fn tmx_iso(n: usize, image: &str, iw: u32, ih: u32, tw: u32, th: u32) -> Vec<u8> {
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
    for _ in 0..n * n {
        z.write_all(&1u32.to_le_bytes()).unwrap();
    }
    let data = b64(&z.finish().unwrap());
    let mut s = format!(
        r#"<?xml version="1.0"?><map version="1.10" orientation="isometric" width="{n}" height="{n}" tilewidth="64" tileheight="32"><tileset firstgid="1" name="t" tilewidth="{tw}" tileheight="{th}" tilecount="2" columns="2"><image source="{image}" width="{iw}" height="{ih}"/></tileset>"#
    );
    for k in 0..4 {
        s.push_str(&format!(
            r#"<layer name="l{k}" width="{n}" height="{n}"><data encoding="base64" compression="zlib">{data}</data></layer>"#
        ));
    }
    s.push_str("</map>");
    s.into_bytes()
}

/// QA-10 D-3 (`q-tmx-tall-tiles`): isometric 2048 x 2048 cells x 4 layers drawing 64 x 4096
/// tiles from [`TALL_TILES`] (128 x 4096).
pub fn tmx_tall_tiles() -> Vec<u8> {
    tmx_iso(2048, TALL_TILES, 128, 4096, 64, 4096)
}

/// The control: the same map with 64 x 32 tiles from [`ISO_TILES`] (128 x 32); a normal
/// (large) map that must still render.
pub fn tmx_iso_2048() -> Vec<u8> {
    tmx_iso(2048, ISO_TILES, 128, 32, 64, 32)
}

/// The stage/rate/count block of an SWF (8000 x 8000 twips, 12 fps, `frames`).
fn swf_head(frames: u16) -> Vec<u8> {
    let (mut head, _) = zws_parts(0);
    head.truncate(head.len() - 6); // drop the tag-77 header `zws_parts` appends
    let n = head.len();
    head[n - 2..].copy_from_slice(&frames.to_le_bytes());
    head
}

/// QA-10 D-5: an FWS of 65,535 frames, each 3 empty `Metadata` tags (77) and a `ShowFrame`
/// (262,140 tags: past `MAX_TAGS` = 200,000 at frame 50,000), then `End`.
pub fn swf_65535_frames() -> Vec<u8> {
    let mut body = swf_head(65_535);
    let other = (77u16 << 6).to_le_bytes();
    let show = (1u16 << 6).to_le_bytes();
    for _ in 0..65_535 {
        for _ in 0..3 {
            body.extend(other);
        }
        body.extend(show);
    }
    body.extend(0u16.to_le_bytes());
    let mut out = b"FWS\x0a".to_vec();
    out.extend((8 + body.len() as u32).to_le_bytes());
    out.extend(body);
    out
}

/// D-5's cost bound: a CWS declaring 128 MiB (the cap) of empty 2-byte tags and no
/// `ShowFrame`, so the frame count scans ~67M tag headers (~130 KB of zlib).
pub fn swf_scan_128m() -> Vec<u8> {
    let declared = 128u32 * 1024 * 1024;
    let head = swf_head(1);
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
    z.write_all(&head).unwrap();
    let left = declared as usize - 8 - head.len();
    let chunk = (77u16 << 6).to_le_bytes().repeat(1 << 15);
    let mut k = 0;
    while k + chunk.len() <= left {
        z.write_all(&chunk).unwrap();
        k += chunk.len();
    }
    z.write_all(&(77u16 << 6).to_le_bytes().repeat((left - k) / 2))
        .unwrap();
    if (left - k) % 2 == 1 {
        z.write_all(&[0]).unwrap();
    }
    let mut out = b"CWS\x0a".to_vec();
    out.extend(declared.to_le_bytes());
    out.extend(z.finish().unwrap());
    out
}

/// Tileset images of the TMX recipes, beside them.
pub const TALL_TILES: &str = "wp77_tall_tiles.png";
pub const ISO_TILES: &str = "wp77_iso_tiles.png";

// ---------------------------------------------------------------- the set

/// A recipe: `(file name, generator, the analyzer must end failed/partial)`. The tests generate one file at a
/// time, so a peak RSS reading is not inflated by the others.
pub type Recipe = (&'static str, fn() -> Vec<u8>, bool);

/// The WP-77A hostile set (FE-8). `wp77_zws_literal_110m.swf` is FE-8 M1's 110 MB body with its
/// stream cut short (past the ZWS cap it is refused from the header, before any stream byte is
/// read); `wp77_zws_literal_at_cap.swf` is a whole stream of the same kind just under the cap.
pub fn recipes() -> Vec<Recipe> {
    vec![
        // H1
        (
            "wp77_shared_geometry_1000x6m.fbx",
            || fbx_shared_geometry(1000, 6_600_000),
            false,
        ),
        (
            "wp77_shared_geometry_spread_1000x6m.fbx",
            || fbx_shared_geometry_spread(1000, 6_600_000),
            false,
        ),
        // H2
        ("wp77_fill_100k.fbx", || fbx_fill(100_000), false),
        ("wp77_fill_4m.fbx", || fbx_fill(4_000_000), false),
        ("wp77_fill_near_100k.fbx", || fbx_fill_near(100_000), false),
        // H3
        (
            "wp77_tex16_same.fbx",
            || fbx_textures(16, 4000, false),
            false,
        ),
        (
            "wp77_tex16_distinct.fbx",
            || fbx_textures(16, 4000, true),
            false,
        ),
        (
            "wp77_tex_lookups_256.fbx",
            || fbx_texture_lookups(256),
            false,
        ),
        (
            LOOKUP_TARGET,
            || solid_png(4000, 4000, [40, 200, 40, 255]),
            false,
        ),
        ("wp77_obj_fill_100k.obj", || obj_fill(100_000), false),
        ("wp77_stl_fill_100k.stl", || stl_fill(100_000), false),
        // L6
        ("wp77_zlib_reserve.fbx", fbx_zlib_reserve, false),
        // QA-10 D-1 (FE-8 H2 by another route) and its STL control
        (
            "wp77_qa10_overdraw_200k.fbx",
            || fbx_overdraw(200_000),
            false,
        ),
        (
            "wp77_qa10_overdraw_3m9.fbx",
            || fbx_overdraw(3_900_000),
            false,
        ),
        (
            "wp77_qa10_overdraw_200k.stl",
            || stl_overdraw(200_000),
            false,
        ),
        // QA-10 D-2: QA's file (past the WP-77A triangle cap) and two at the WP-77A caps
        ("wp77_qa10_worst.fbx", fbx_worst_qa10, false),
        (
            "wp77_worst_at_caps_vertices.fbx",
            || fbx_worst_at_caps(false),
            false,
        ),
        (
            "wp77_worst_at_caps_corners.fbx",
            || fbx_worst_at_caps(true),
            false,
        ),
        // QA-10 D-3 and its control, with their tileset images
        ("wp77_qa10_tmx_tall_tiles.tmx", tmx_tall_tiles, false),
        ("wp77_tmx_iso_2048.tmx", tmx_iso_2048, false),
        (
            TALL_TILES,
            || solid_png(128, 4096, [200, 120, 60, 255]),
            false,
        ),
        (ISO_TILES, || solid_png(128, 32, [60, 160, 200, 255]), false),
        // QA-10 D-5 ([`swf_scan_128m`], the cost bound of the fix, is not in the set: its
        // decode peaks at about twice 128 MiB, which the shared dataset's process cannot add to
        // its own peak; the WP-77A tests run it on its own)
        ("wp77_qa10_swf_65535_frames.swf", swf_65535_frames, false),
        // M1 (the body FE-8 measured; refused from the header)
        (
            "wp77_zws_literal_110m.swf",
            || zws_literal(110_000_000, Some(4 << 20)),
            true,
        ),
    ]
}

/// Every file of [`recipes`], generated.
pub fn all() -> Vec<Hostile> {
    recipes()
        .into_iter()
        .map(|(name, f, not_ok)| (name, f(), not_ok))
        .collect()
}
