//! WP-76 hostile files: ZWS/SWF frames, TMX projections and binary DXF (WP-76A2, contract v5
//! §19.26.4-§19.26.7). Generated, never copied. Used by `gen_pathological` (and so by
//! `just datasets`) and by the WP-76A2 tests (`#[path]`), so it uses only std, flate2 and swf.
//!
//! LZMA streams are written by [`lzma_runs`], a minimal LZMA encoder for runs of zeros (one
//! literal, then distance-1 matches of up to 273 bytes), so a 128 MiB `ZWS` body is a few KiB and
//! decodes the way an LZMA encoder's output does (long matches, not literals).

#![allow(dead_code)]

use std::io::Write;

/// `(file name, bytes, must end failed/partial)`.
pub type Hostile = (&'static str, Vec<u8>, bool);

// ------------------------------------------------------------------ LZMA (runs of zeros)

struct RangeEnc {
    low: u64,
    range: u32,
    cache: u8,
    cache_size: u64,
    out: Vec<u8>,
}

impl RangeEnc {
    fn new() -> RangeEnc {
        RangeEnc {
            low: 0,
            range: 0xFFFF_FFFF,
            cache: 0,
            cache_size: 1,
            out: Vec::new(),
        }
    }

    fn shift_low(&mut self) {
        if (self.low as u32) < 0xFF00_0000 || (self.low >> 32) != 0 {
            let carry = (self.low >> 32) as u8;
            let mut temp = self.cache;
            loop {
                self.out.push(temp.wrapping_add(carry));
                temp = 0xFF;
                self.cache_size -= 1;
                if self.cache_size == 0 {
                    break;
                }
            }
            self.cache = ((self.low >> 24) & 0xFF) as u8;
        }
        self.cache_size += 1;
        self.low = (self.low & 0x00FF_FFFF) << 8;
    }

    fn bit(&mut self, prob: &mut u16, bit: u32) {
        let bound = (self.range >> 11) * u32::from(*prob);
        if bit == 0 {
            self.range = bound;
            *prob += (2048 - *prob) >> 5;
        } else {
            self.low += u64::from(bound);
            self.range -= bound;
            *prob -= *prob >> 5;
        }
        while self.range < (1 << 24) {
            self.range <<= 8;
            self.shift_low();
        }
    }

    fn tree(&mut self, probs: &mut [u16], bits: u32, symbol: u32) {
        let mut m = 1usize;
        for i in (0..bits).rev() {
            let b = (symbol >> i) & 1;
            self.bit(&mut probs[m], b);
            m = (m << 1) | b as usize;
        }
    }

    fn finish(mut self) -> Vec<u8> {
        for _ in 0..5 {
            self.shift_low();
        }
        self.out
    }
}

struct LenEnc {
    choice: u16,
    choice2: u16,
    low: [[u16; 8]; 4],
    mid: [[u16; 8]; 4],
    high: [u16; 256],
}

impl LenEnc {
    fn new() -> LenEnc {
        LenEnc {
            choice: 1024,
            choice2: 1024,
            low: [[1024; 8]; 4],
            mid: [[1024; 8]; 4],
            high: [1024; 256],
        }
    }

    /// `len` = match length - 2 (0..=271).
    fn put(&mut self, rc: &mut RangeEnc, len: u32, pos_state: usize) {
        if len < 8 {
            rc.bit(&mut self.choice, 0);
            rc.tree(&mut self.low[pos_state], 3, len);
        } else if len < 16 {
            rc.bit(&mut self.choice, 1);
            rc.bit(&mut self.choice2, 0);
            rc.tree(&mut self.mid[pos_state], 3, len - 8);
        } else {
            rc.bit(&mut self.choice, 1);
            rc.bit(&mut self.choice2, 1);
            rc.tree(&mut self.high, 8, len - 16);
        }
    }
}

/// LZMA properties (lc 3, lp 0, pb 2) and `dict_size`, then a stream that decodes to zeros, cut
/// into matches so that one ends at every boundary of `segments` (their sum is the length; the
/// first segment is at least 3 bytes, the others at least 2). No size field and no end marker:
/// the decoder is given the size (as Flash does for `ZWS`).
pub fn lzma_runs(segments: &[usize], dict_size: u32) -> Vec<u8> {
    let mut rc = RangeEnc::new();
    let mut is_match = [1024u16; 12 * 16];
    let mut is_rep = [1024u16; 12];
    let mut is_rep_g0 = [1024u16; 12];
    let mut is_rep_0long = [1024u16; 12 * 16];
    let mut literal = vec![1024u16; 0x300];
    let mut pos_slot = [[1024u16; 64]; 4];
    let mut len_enc = LenEnc::new();
    let mut rep_len_enc = LenEnc::new();
    let mut state = 0usize;
    let mut pos = 0u64;
    // One literal zero.
    rc.bit(&mut is_match[(state << 4) + (pos & 3) as usize], 0);
    rc.tree(&mut literal, 8, 0);
    pos += 1;
    let mut first_match = true;
    for (k, &seg) in segments.iter().enumerate() {
        let mut left = if k == 0 { seg - 1 } else { seg };
        while left > 0 {
            // Never leave a single byte (a match is at least 2).
            let len = if left > 273 {
                if left - 273 < 2 {
                    left - 2
                } else {
                    273
                }
            } else {
                left
            };
            let ps = (pos & 3) as usize;
            rc.bit(&mut is_match[(state << 4) + ps], 1);
            let l = (len - 2) as u32;
            if first_match {
                // A new distance: slot 0, distance 1.
                rc.bit(&mut is_rep[state], 0);
                len_enc.put(&mut rc, l, ps);
                state = if state < 7 { 7 } else { 10 };
                rc.tree(&mut pos_slot[l.min(3) as usize], 6, 0);
                first_match = false;
            } else {
                // rep0 again.
                rc.bit(&mut is_rep[state], 1);
                rc.bit(&mut is_rep_g0[state], 0);
                rc.bit(&mut is_rep_0long[(state << 4) + ps], 1);
                rep_len_enc.put(&mut rc, l, ps);
                state = if state < 7 { 8 } else { 11 };
            }
            pos += len as u64;
            left -= len;
        }
    }
    let mut out = vec![0x5D];
    out.extend(dict_size.to_le_bytes());
    out.extend(rc.finish());
    out
}

/// A `ZWS` file: header, declared length, compressed-length field, then `lzma` (properties and
/// stream, as [`lzma_runs`] gives them, or `lzma_rs::lzma_compress` without its size field).
pub fn zws(version: u8, declared: u32, lzma: &[u8]) -> Vec<u8> {
    let mut v = b"ZWS".to_vec();
    v.push(version);
    v.extend(declared.to_le_bytes());
    v.extend((lzma.len().saturating_sub(5) as u32).to_le_bytes());
    v.extend(lzma);
    v
}

// ------------------------------------------------------------------ SWF

fn swf_tag(code: u16, body: &[u8]) -> Vec<u8> {
    let mut v = Vec::new();
    if body.len() < 0x3f {
        v.extend(((code << 6) | body.len() as u16).to_le_bytes());
    } else {
        v.extend(((code << 6) | 0x3f).to_le_bytes());
        v.extend((body.len() as u32).to_le_bytes());
    }
    v.extend(body);
    v
}

/// An uncompressed SWF of a 100x100 px stage, 24 fps, then `tags`.
fn fws(tags: &[u8]) -> Vec<u8> {
    // RECT nbits 12: 0, 2000, 0, 2000 twips (53 bits -> 7 bytes).
    let mut bits: Vec<bool> = Vec::new();
    for i in (0..5).rev() {
        bits.push((12 >> i) & 1 == 1);
    }
    for v in [0u32, 2000, 0, 2000] {
        for i in (0..12).rev() {
            bits.push((v >> i) & 1 == 1);
        }
    }
    while !bits.len().is_multiple_of(8) {
        bits.push(false);
    }
    let mut body: Vec<u8> = bits
        .chunks(8)
        .map(|c| c.iter().fold(0u8, |a, b| (a << 1) | *b as u8))
        .collect();
    body.extend([0, 24, 1, 0]);
    body.extend(tags);
    let mut v = b"FWS\x0a".to_vec();
    v.extend((body.len() as u32 + 8).to_le_bytes());
    v.extend(body);
    v
}

fn place_object(action: swf::PlaceObjectAction, depth: u16, m: swf::Matrix) -> swf::Tag<'static> {
    swf::Tag::PlaceObject(Box::new(swf::PlaceObject {
        version: 2,
        action,
        depth,
        matrix: Some(m),
        color_transform: None,
        ratio: None,
        name: None,
        clip_depth: None,
        class_name: None,
        filters: None,
        background_color: None,
        blend_mode: None,
        clip_actions: None,
        has_image: false,
        is_bitmap_cached: None,
        is_visible: None,
        amf_data: None,
    }))
}

/// A full-stage solid shape (id `id`) as a DefineShape3, written with the `swf` crate.
pub fn full_stage_shape(id: u16, rgba: [u8; 4]) -> swf::Tag<'static> {
    use swf::*;
    let r = Rectangle {
        x_min: Twips::ZERO,
        x_max: Twips::from_pixels(100.0),
        y_min: Twips::ZERO,
        y_max: Twips::from_pixels(100.0),
    };
    let e = |dx: f64, dy: f64| ShapeRecord::StraightEdge {
        delta: PointDelta::new(Twips::from_pixels(dx), Twips::from_pixels(dy)),
    };
    Tag::DefineShape(Box::new(Shape {
        version: 3,
        id,
        shape_bounds: r,
        edge_bounds: r,
        flags: ShapeFlag::empty(),
        styles: ShapeStyles {
            fill_styles: vec![FillStyle::Color(Color {
                r: rgba[0],
                g: rgba[1],
                b: rgba[2],
                a: rgba[3],
            })],
            line_styles: vec![],
        },
        shape: vec![
            ShapeRecord::StyleChange(Box::new(StyleChangeData {
                move_to: Some(Point::new(Twips::ZERO, Twips::ZERO)),
                fill_style_0: None,
                fill_style_1: Some(1),
                line_style: None,
                new_styles: None,
            })),
            e(100.0, 0.0),
            e(0.0, 100.0),
            e(-100.0, 0.0),
            e(0.0, -100.0),
        ],
    }))
}

/// `frames` frames over `layers` full-stage shapes stacked on the stage (one moved a twip each
/// frame): every frame paints them all, so with enough layers each frame alone is over the paint
/// budget (WP-74A).
pub fn swf_overdraw_frames(frames: u16, layers: u16) -> Vec<u8> {
    use swf::*;
    let mut tags = vec![full_stage_shape(1, [255, 0, 0, 255])];
    for d in 1..=layers {
        tags.push(place_object(
            PlaceObjectAction::Place(1),
            d,
            Matrix::IDENTITY,
        ));
    }
    tags.push(Tag::ShowFrame);
    for f in 1..frames {
        let m = Matrix {
            tx: Twips::new(i32::from(f % 2)),
            ..Matrix::IDENTITY
        };
        tags.push(place_object(PlaceObjectAction::Modify, 1, m));
        tags.push(Tag::ShowFrame);
    }
    let header = Header {
        compression: Compression::None,
        version: 10,
        stage_size: Rectangle {
            x_min: Twips::ZERO,
            x_max: Twips::from_pixels(100.0),
            y_min: Twips::ZERO,
            y_max: Twips::from_pixels(100.0),
        },
        frame_rate: Fixed8::from_f32(24.0),
        num_frames: frames,
    };
    let mut v = Vec::new();
    write_swf(&header, &tags, &mut v).unwrap();
    v
}

/// A `ZWS` file whose body is `declared - 8` zeros (dictionary 64 MiB).
pub fn zws_zeros(declared: u32) -> Vec<u8> {
    let n = declared as usize - 8;
    zws(13, declared, &lzma_runs(&[n], 1 << 26))
}

fn swf_all(out: &mut Vec<Hostile>) {
    // ZWS over the cap: refused before decoding.
    out.push((
        "zws_declared_128mib_plus1.swf",
        zws(13, 128 * 1024 * 1024 + 1, &lzma_runs(&[4096], 1 << 16)),
        true,
    ));
    // 32 MiB of zeros: decoded within the cap. (The 128 MiB throughput gate, [`zws_zeros`] at the
    // cap, runs in the WP-76A2 tests in a process of its own: decoding peaks at about twice the
    // declared size, §19.26.4, which the shared dataset's process cannot add to its own peak.)
    out.push(("zws_zeros_32mib.swf", zws_zeros(32 * 1024 * 1024), false));
    // A dictionary of 4 GiB with a 1 KiB output: nothing large is allocated.
    out.push((
        "zws_dict_4gib.swf",
        zws(13, 1024, &lzma_runs(&[1016], u32::MAX)),
        false,
    ));
    // Declared 1 KiB, a stream of 65 KiB: exactly 1 KiB decoded.
    out.push((
        "zws_stream_longer.swf",
        zws(13, 1024, &lzma_runs(&[1016, 64 * 1024], 1 << 16)),
        false,
    ));
    // Truncated stream.
    let mut cut = lzma_runs(&[1016, 300_000], 1 << 16);
    cut.truncate(cut.len() / 2);
    out.push(("zws_truncated.swf", zws(13, 300_000, &cut), true));
    // A stream that ends before its declared length.
    out.push((
        "zws_short.swf",
        zws(13, 100_000, &lzma_runs(&[1016], 1 << 16)),
        true,
    ));
    // Properties only, then nothing.
    out.push((
        "zws_props_only.swf",
        zws(13, 1024, &[0x5D, 0, 0, 1, 0]),
        true,
    ));
    // A sprite whose timeline is longer than the sprite-step budget (2.1M PlaceObject2 Modify).
    let mut sprite = vec![2u8, 0, 1, 0];
    let op = swf_tag(26, &[0x01, 1, 0]);
    for _ in 0..2_100_000 {
        sprite.extend(&op);
    }
    sprite.extend(swf_tag(1, &[]));
    sprite.extend(swf_tag(0, &[]));
    // FileAttributes and SetBackgroundColor first: the `swf` crate's header read parses the
    // first tags whole (a DefineSprite there would be read into 2.1M tag values).
    let mut tags = swf_tag(69, &[0, 0, 0, 0]);
    tags.extend(swf_tag(9, &[0x33, 0x66, 0x99]));
    tags.extend(swf_tag(39, &sprite));
    tags.extend(swf_tag(26, &[0x02, 1, 0, 2, 0])); // place sprite 2 at depth 1
    tags.extend(swf_tag(1, &[]));
    out.push(("swf_sprite_steps.swf", fws(&tags), true));
    // 70,000 frames (N is capped at 65,535).
    let tags = swf_tag(1, &[]).repeat(70_000);
    out.push(("swf_frames_70000.swf", fws(&tags), false));
    // 120 frames, each over the paint budget on its own.
    out.push((
        "swf_overdraw_120_frames.swf",
        swf_overdraw_frames(120, 2000),
        false,
    ));
}

// ------------------------------------------------------------------ TMX

/// zlib, then standard base64 (TMX `<data encoding="base64" compression="zlib">`).
pub fn zlib_b64(b: &[u8]) -> String {
    let mut e = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
    e.write_all(b).unwrap();
    let z = e.finish().unwrap();
    const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::new();
    for c in z.chunks(3) {
        let n = (u32::from(c[0]) << 16)
            | (u32::from(*c.get(1).unwrap_or(&0)) << 8)
            | u32::from(*c.get(2).unwrap_or(&0));
        for k in 0..4 {
            if k <= c.len() {
                s.push(A[((n >> (18 - 6 * k)) & 63) as usize] as char);
            } else {
                s.push('=');
            }
        }
    }
    s
}

fn tmx_all(out: &mut Vec<Hostile>) {
    // Isometric map 4e9 cells a side: the map rectangle is refused, never allocated.
    out.push((
        "iso_4e9.tmx",
        br#"<map orientation="isometric" width="4000000000" height="4000000000" tilewidth="64" tileheight="32"><layer name="a" width="1" height="1"><data encoding="csv">1</data></layer></map>"#.to_vec(),
        false,
    ));
    // Hexagonal with a side length past the tile size (clamped) and the largest tile size.
    out.push((
        "hex_side_1e9.tmx",
        br#"<map orientation="hexagonal" width="2" height="2" tilewidth="4294967295" tileheight="4294967295" hexsidelength="1000000000" staggeraxis="x" staggerindex="even"><layer name="a" width="2" height="2"><data encoding="csv">1,1,1,1</data></layer></map>"#.to_vec(),
        false,
    ));
    // Infinite staggered map with chunks at -/+2^40.
    out.push((
        "staggered_chunks_far.tmx",
        br#"<map orientation="staggered" width="1" height="1" tilewidth="64" tileheight="32" infinite="1"><layer name="a" width="1" height="1"><data encoding="csv"><chunk x="-1099511627776" y="-1099511627776" width="1" height="1">1</chunk><chunk x="1099511627776" y="1099511627776" width="1" height="1">1</chunk></data></layer></map>"#.to_vec(),
        false,
    ));
    // Hexagonal (x axis: the drawing order is not the file order), 4 layers of 2048 x 2048
    // non-empty cells, the most a map decodes.
    let cells = [1u8, 0, 0, 0].repeat(2048 * 2048);
    let data = zlib_b64(&cells);
    let mut s = String::from(
        r#"<map orientation="hexagonal" width="2048" height="2048" tilewidth="2" tileheight="2" hexsidelength="1" staggeraxis="x" staggerindex="odd"><tileset firstgid="1" name="t" tilewidth="2" tileheight="2" columns="1"><image source="t.png"/></tileset>"#,
    );
    for k in 0..4 {
        s.push_str(&format!(
            r#"<layer name="l{k}" width="2048" height="2048" offsetx="1e300" offsety="-7"><data encoding="base64" compression="zlib">{data}</data></layer>"#
        ));
    }
    s.push_str("</map>");
    out.push(("hex_16m_cells.tmx", s.into_bytes(), false));
    // Groups 64 deep, each with an offset; a tile offset far away.
    let mut s = String::from(
        r#"<map orientation="isometric" width="1" height="1" tilewidth="8" tileheight="4"><tileset firstgid="1" name="t" tilewidth="8" tileheight="8" columns="1"><tileoffset x="99999999999" y="-5"/><image source="t.png"/></tileset>"#,
    );
    s.push_str(&r#"<group offsetx="1e7" offsety="NaN">"#.repeat(64));
    s.push_str(r#"<layer name="a" width="1" height="1"><data encoding="csv">1</data></layer>"#);
    s.push_str(&"</group>".repeat(64));
    s.push_str("</map>");
    out.push(("iso_groups_offsets.tmx", s.into_bytes(), false));
}

// ------------------------------------------------------------------ binary DXF

/// The binary DXF sentinel (22 bytes).
pub const DXF_SENTINEL: &[u8] = b"AutoCAD Binary DXF\r\n\x1a\0";

/// A 2-byte-code binary DXF from `(code, value bytes)` pairs.
pub fn dxf_bin2(pairs: &[(u16, Vec<u8>)]) -> Vec<u8> {
    let mut v = DXF_SENTINEL.to_vec();
    for (c, b) in pairs {
        v.extend(c.to_le_bytes());
        v.extend(b);
    }
    v
}

/// A NUL-terminated string value.
pub fn s0(s: &str) -> Vec<u8> {
    let mut v = s.as_bytes().to_vec();
    v.push(0);
    v
}

fn dxf_all(out: &mut Vec<Hostile>) {
    let head = || dxf_bin2(&[(0, s0("SECTION")), (2, s0("ENTITIES"))]);
    // A string without its NUL.
    let mut v = head();
    v.extend([0, 0]);
    v.extend(vec![b'A'; 100_000]);
    out.push(("bin_string_no_nul.dxf", v, true));
    // An unknown group code.
    out.push((
        "bin_unknown_code.dxf",
        dxf_bin2(&[(0, s0("SECTION")), (2, s0("ENTITIES")), (2000, vec![0; 8])]),
        true,
    ));
    // 3M pairs (code 70, i16).
    let mut v = head();
    v.extend([70u8, 0, 1, 0].repeat(3_000_000));
    out.push(("bin_3m_pairs.dxf", v, true));
    // A binary chunk whose length runs past the end.
    let mut v = head();
    v.extend([0x36, 0x01, 200, 1, 2, 3]);
    out.push(("bin_chunk_past_end.dxf", v, true));
    // NaN and infinite doubles: dropped as in ASCII (the second line is drawn).
    let f = |x: f64| x.to_le_bytes().to_vec();
    out.push((
        "bin_nan_inf.dxf",
        dxf_bin2(&[
            (0, s0("SECTION")),
            (2, s0("ENTITIES")),
            (0, s0("LINE")),
            (8, s0("0")),
            (10, f(f64::NAN)),
            (20, f(f64::INFINITY)),
            (11, f(f64::NEG_INFINITY)),
            (21, f(1.0)),
            (0, s0("LINE")),
            (8, s0("0")),
            (10, f(0.0)),
            (20, f(0.0)),
            (11, f(10.0)),
            (21, f(5.0)),
            (0, s0("ENDSEC")),
            (0, s0("EOF")),
        ]),
        false,
    ));
    // Neither code width.
    let mut v = DXF_SENTINEL.to_vec();
    v.extend([7, 0, 0]);
    out.push(("bin_bad_width.dxf", v, true));
    // A 1-byte-code file cut inside a 255-escaped code.
    let mut v = DXF_SENTINEL.to_vec();
    v.extend(b"\0SECTION\0\xff\x2f");
    out.push(("bin_r12_cut_escape.dxf", v, true));
    // The text arena past 64 MiB from 2 MiB: the smallest subnormal double is written out in full
    // by Rust `{}` (326 characters from 10 bytes).
    let mut v = head();
    let mut pair = vec![10u8, 0];
    pair.extend(f64::from_bits(1).to_le_bytes());
    v.extend(pair.repeat(210_000));
    out.push(("bin_arena_doubles.dxf", v, true));
}

/// Every hostile file of this set.
pub fn all() -> Vec<Hostile> {
    let mut out = Vec::new();
    swf_all(&mut out);
    tmx_all(&mut out);
    dxf_all(&mut out);
    out
}
