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
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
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

/// Replace the first property of `Objects/Geometry/<name>` (every geometry) with `p`.
fn set_array(nodes: &mut [N], name: &str, p: &P) {
    for o in nodes.iter_mut().filter(|o| o.name == "Objects") {
        for g in o.kids.iter_mut().filter(|g| g.name == "Geometry") {
            for a in g.kids.iter_mut().filter(|a| a.name == name) {
                a.props[0] = p.clone();
            }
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
