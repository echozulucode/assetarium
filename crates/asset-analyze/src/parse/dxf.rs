//! DXF parser and 2D geometry shared by `asset-analyze` (facts) and `asset-render` (drawing)
//! (contract v5 §19.25.2, §19.25.3). Owner: WP-72A. Self-contained (std only): `asset-render`
//! includes this file with `#[path]`.
//!
//! ASCII and binary DXF (WP-76A2, contract v5 §19.26.7: [`binary_pairs`] renders every binary
//! value as text into one arena, so the same pipeline runs). Group-code pairs are read once
//! (<= 4M lines; binary: <= 2M pairs and a 64 MiB arena), then
//! sections, layers and blocks are indexed, and the drawable entities are turned into polylines
//! in world XY: LINE, LWPOLYLINE (bulge arcs <= 64 segments), POLYLINE/VERTEX (polyface faces as
//! wireframe), CIRCLE, ARC, ELLIPSE, SPLINE (de Boor when the knots are consistent, else the
//! control polygon), SOLID/TRACE outlines, 3DFACE wireframe and INSERT/MINSERT (depth <= 8,
//! <= 10,000 copies, <= 1M entities after expansion). Text is counted and skipped.
//!
//! WP-74A (FE-7 H1): every entity is parsed once into a typed record before the walk, so an
//! INSERT visit costs the points it draws, never a re-scan of the entity's pairs. Pairs scanned,
//! entity visits and points generated share one budget ([`MAX_WORK`]) in both modes.

use std::collections::{BTreeMap, HashMap};

pub const MAX_LINES: usize = 4_000_000;
pub const MAX_ENTITIES: u64 = 1_000_000;
pub const MAX_INSERT_DEPTH: usize = 8;
pub const MAX_MINSERT: u64 = 10_000;
pub const MAX_SPLINE_POINTS: usize = 10_000;
/// Most points kept for drawing (the renderer).
pub const MAX_POINTS: u64 = 4_000_000;
pub const MAX_LAYERS: usize = 512;
pub const MAX_BULGE_SEGMENTS: usize = 64;
const CIRCLE_SEGMENTS: usize = 96;

pub const BINARY_SENTINEL: &[u8] = b"AutoCAD Binary DXF\r\n\x1a\0";

pub type Pair<'a> = (i32, &'a str);

/// Group-code pairs of an ASCII DXF.
pub fn pairs(text: &str) -> Result<Vec<Pair<'_>>, String> {
    let mut out = Vec::new();
    let mut lines = text.split('\n');
    let mut n = 0usize;
    while let Some(code) = lines.next() {
        n += 1;
        if n > MAX_LINES {
            return Err("limit:lines".into());
        }
        let code = code.trim();
        if code.is_empty() {
            // trailing newline at the end of the file
            if lines.clone().all(|l| l.trim().is_empty()) {
                break;
            }
            return Err("malformed:group_code".into());
        }
        let c: i32 = code
            .parse()
            .map_err(|_| "malformed:group_code".to_owned())?;
        let Some(v) = lines.next() else {
            return Err("malformed:truncated".into());
        };
        n += 1;
        out.push((c, v.trim_end_matches('\r').trim()));
        if c == 0 && v.trim() == "EOF" {
            break;
        }
    }
    Ok(out)
}

/// Most pairs of a binary DXF (§19.26.7).
pub const MAX_BINARY_PAIRS: usize = 2_000_000;
/// Largest text arena of a binary DXF.
pub const MAX_BINARY_ARENA: usize = 64 * 1024 * 1024;
/// Longest binary string value (NUL excluded).
const MAX_BINARY_STRING: usize = 65_535;

/// The pairs of a binary DXF rendered as text (§19.26.7): one arena, `(code, start, end)` spans.
#[derive(Clone, Debug, Default)]
pub struct BinaryPairs {
    pub text: String,
    pub spans: Vec<(i32, u32, u32)>,
    /// 1 (before R13) or 2 (R13 and later).
    pub code_width: u8,
}

impl BinaryPairs {
    /// The pairs, as [`pairs`] gives them for an ASCII DXF.
    pub fn pairs(&self) -> Vec<Pair<'_>> {
        self.spans
            .iter()
            .map(|&(c, a, b)| (c, &self.text[a as usize..b as usize]))
            .collect()
    }
}

/// How a binary value of group code `code` is stored (the ASCII DXF type ranges).
#[derive(Clone, Copy, PartialEq, Eq)]
enum BinKind {
    Str,
    F64,
    I16,
    I32,
    I64,
    Bool,
    Chunk,
}

fn bin_kind(code: i32) -> Option<BinKind> {
    use BinKind::*;
    Some(match code {
        0..=9
        | 100..=102
        | 105
        | 300..=309
        | 320..=369
        | 390..=399
        | 410..=419
        | 430..=439
        | 470..=481
        | 999
        | 1000..=1003
        | 1005..=1009 => Str,
        10..=59 | 110..=149 | 210..=239 | 460..=469 | 1010..=1059 => F64,
        60..=79 | 170..=179 | 270..=289 | 370..=389 | 400..=409 | 1060..=1070 => I16,
        90..=99 | 420..=429 | 440..=459 | 1071 => I32,
        160..=169 => I64,
        290..=299 => Bool,
        310..=319 | 1004 => Chunk,
        _ => return None,
    })
}

/// The group-code pairs of a binary DXF (§19.26.7), every value rendered as text: strings
/// (NUL-terminated, <= 65,535 bytes, lossy UTF-8, trimmed as ASCII values are), doubles with
/// Rust `{}` (which round-trips; NaN and infinities are dropped later, as in ASCII), integers in
/// decimal, binary chunks in upper-case hex. Code width after the 22-byte sentinel: `00 00` →
/// 2-byte little-endian codes (R13+); `00` then a non-zero byte → 1-byte codes (before R13),
/// where 255 is followed by a u16 code. Stops at `0 EOF` or the end of the data. Errors:
/// `malformed:binary_dxf`, `malformed:group_code`, `malformed:truncated`, `limit:lines`,
/// `limit:bytes`.
pub fn binary_pairs(bytes: &[u8]) -> Result<BinaryPairs, String> {
    let b = bytes
        .strip_prefix(BINARY_SENTINEL)
        .ok_or_else(|| "malformed:binary_dxf".to_owned())?;
    let code_width: u8 = match b {
        [0, 0, ..] => 2,
        [0, c, ..] if *c != 0 => 1,
        _ => return Err("malformed:binary_dxf".into()),
    };
    let mut out = BinaryPairs {
        code_width,
        ..BinaryPairs::default()
    };
    let short = || "malformed:truncated".to_owned();
    let mut i = 0usize;
    let take = |i: &mut usize, n: usize| -> Result<&[u8], String> {
        let s = b.get(*i..*i + n).ok_or_else(short)?;
        *i += n;
        Ok(s)
    };
    while i < b.len() {
        if out.spans.len() >= MAX_BINARY_PAIRS {
            return Err("limit:lines".into());
        }
        let code: i32 = if code_width == 2 {
            let c = take(&mut i, 2)?;
            i32::from(i16::from_le_bytes([c[0], c[1]]))
        } else {
            match take(&mut i, 1)?[0] {
                255 => {
                    let c = take(&mut i, 2)?;
                    i32::from(u16::from_le_bytes([c[0], c[1]]))
                }
                c => i32::from(c),
            }
        };
        let kind = bin_kind(code).ok_or_else(|| "malformed:group_code".to_owned())?;
        let start = out.text.len();
        match kind {
            BinKind::Str => {
                let rest = &b[i..];
                let n = rest
                    .iter()
                    .take(MAX_BINARY_STRING + 1)
                    .position(|c| *c == 0)
                    .ok_or_else(short)?;
                out.text
                    .push_str(String::from_utf8_lossy(&rest[..n]).trim());
                i += n + 1;
            }
            BinKind::F64 => {
                let v = take(&mut i, 8)?;
                let f = f64::from_le_bytes([v[0], v[1], v[2], v[3], v[4], v[5], v[6], v[7]]);
                out.text.push_str(&format!("{f}"));
            }
            BinKind::I16 => {
                let v = take(&mut i, 2)?;
                out.text
                    .push_str(&i16::from_le_bytes([v[0], v[1]]).to_string());
            }
            BinKind::I32 => {
                let v = take(&mut i, 4)?;
                out.text
                    .push_str(&i32::from_le_bytes([v[0], v[1], v[2], v[3]]).to_string());
            }
            BinKind::I64 => {
                let v = take(&mut i, 8)?;
                let n = i64::from_le_bytes([v[0], v[1], v[2], v[3], v[4], v[5], v[6], v[7]]);
                out.text.push_str(&n.to_string());
            }
            BinKind::Bool => {
                let v = take(&mut i, 1)?;
                out.text.push_str(&v[0].to_string());
            }
            BinKind::Chunk => {
                let n = take(&mut i, 1)?[0] as usize;
                let v = take(&mut i, n)?;
                const HEX: &[u8; 16] = b"0123456789ABCDEF";
                for c in v {
                    out.text.push(HEX[usize::from(c >> 4)] as char);
                    out.text.push(HEX[usize::from(c & 15)] as char);
                }
            }
        }
        if out.text.len() > MAX_BINARY_ARENA {
            return Err("limit:bytes".into());
        }
        out.spans.push((code, start as u32, out.text.len() as u32));
        if code == 0 && &out.text[start..] == "EOF" {
            break;
        }
    }
    Ok(out)
}

#[derive(Clone, Debug)]
pub struct Ent<'a> {
    pub kind: &'a str,
    pub body: &'a [Pair<'a>],
}

impl<'a> Ent<'a> {
    pub fn get(&self, code: i32) -> Option<&'a str> {
        self.body.iter().find(|p| p.0 == code).map(|p| p.1)
    }

    pub fn f(&self, code: i32) -> Option<f64> {
        self.get(code)
            .and_then(|v| v.parse::<f64>().ok())
            .filter(|f| f.is_finite())
    }

    pub fn f_or(&self, code: i32, d: f64) -> f64 {
        self.f(code).unwrap_or(d)
    }

    pub fn i(&self, code: i32) -> Option<i64> {
        self.get(code).and_then(|v| v.trim().parse::<i64>().ok())
    }
}

#[derive(Clone, Debug)]
pub struct Block<'a> {
    pub name: &'a str,
    pub base: [f64; 2],
    pub ents: Vec<Ent<'a>>,
}

#[derive(Clone, Debug, Default)]
pub struct LayerDef {
    pub name: String,
    pub color: i64,
    pub hidden: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Dxf<'a> {
    pub acadver: Option<String>,
    pub insunits: Option<i64>,
    pub header_extents: Option<[[f64; 2]; 2]>,
    pub layers: Vec<LayerDef>,
    pub blocks: Vec<Block<'a>>,
    pub entities: Vec<Ent<'a>>,
}

fn split_ents<'a>(p: &'a [Pair<'a>]) -> Vec<Ent<'a>> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < p.len() {
        if p[i].0 != 0 {
            i += 1;
            continue;
        }
        let kind = p[i].1;
        let mut j = i + 1;
        while j < p.len() && p[j].0 != 0 {
            j += 1;
        }
        out.push(Ent {
            kind,
            body: &p[i + 1..j],
        });
        i = j;
    }
    out
}

/// Index sections, layers and blocks.
pub fn structure<'a>(p: &'a [Pair<'a>]) -> Dxf<'a> {
    let mut d = Dxf::default();
    let mut i = 0;
    while i < p.len() {
        if !(p[i].0 == 0 && p[i].1 == "SECTION") {
            i += 1;
            continue;
        }
        let name = p.get(i + 1).filter(|x| x.0 == 2).map(|x| x.1).unwrap_or("");
        let start = i + 2;
        let mut end = start;
        while end < p.len() && !(p[end].0 == 0 && p[end].1 == "ENDSEC") {
            end += 1;
        }
        let sec = &p[start.min(end)..end];
        match name {
            "HEADER" => header(sec, &mut d),
            "TABLES" => {
                for e in split_ents(sec) {
                    if e.kind == "LAYER" && d.layers.len() < MAX_LAYERS {
                        if let Some(n) = e.get(2) {
                            let color = e.i(62).unwrap_or(7);
                            let flags = e.i(70).unwrap_or(0);
                            d.layers.push(LayerDef {
                                name: n.chars().take(128).collect(),
                                color,
                                hidden: color < 0 || flags & 1 != 0,
                            });
                        }
                    }
                }
            }
            "BLOCKS" => {
                let mut cur: Option<Block<'a>> = None;
                for e in split_ents(sec) {
                    match e.kind {
                        "BLOCK" => {
                            cur = Some(Block {
                                name: e.get(2).unwrap_or(""),
                                base: [e.f_or(10, 0.0), e.f_or(20, 0.0)],
                                ents: Vec::new(),
                            })
                        }
                        "ENDBLK" => {
                            if let Some(b) = cur.take() {
                                d.blocks.push(b);
                            }
                        }
                        _ => {
                            if let Some(b) = cur.as_mut() {
                                b.ents.push(e);
                            }
                        }
                    }
                }
            }
            "ENTITIES" => d.entities = split_ents(sec),
            _ => {}
        }
        i = end + 1;
    }
    d
}

fn header(sec: &[Pair<'_>], d: &mut Dxf<'_>) {
    let mut i = 0;
    while i < sec.len() {
        if sec[i].0 != 9 {
            i += 1;
            continue;
        }
        let var = sec[i].1;
        let mut j = i + 1;
        while j < sec.len() && sec[j].0 != 9 {
            j += 1;
        }
        let vals = &sec[i + 1..j];
        let get = |c: i32| vals.iter().find(|p| p.0 == c).map(|p| p.1);
        let f = |c: i32| {
            get(c)
                .and_then(|v| v.parse::<f64>().ok())
                .filter(|f| f.is_finite())
        };
        match var {
            "$ACADVER" => d.acadver = get(1).map(|s| s.chars().take(16).collect()),
            "$INSUNITS" => d.insunits = get(70).and_then(|v| v.parse().ok()),
            "$EXTMIN" | "$EXTMAX" => {
                if let (Some(x), Some(y)) = (f(10), f(20)) {
                    let e = d.header_extents.get_or_insert([[x, y], [x, y]]);
                    e[if var == "$EXTMIN" { 0 } else { 1 }] = [x, y];
                }
            }
            _ => {}
        }
        i = j;
    }
}

/// Entity counts by type (top-level ENTITIES section), at most 64 names (others under `OTHER`).
pub fn counts(d: &Dxf<'_>) -> BTreeMap<String, u64> {
    let mut m: BTreeMap<String, u64> = BTreeMap::new();
    for e in &d.entities {
        let k: String = e.kind.chars().take(32).collect();
        if m.contains_key(&k) || m.len() < 64 {
            *m.entry(k).or_default() += 1;
        } else {
            *m.entry("OTHER".into()).or_default() += 1;
        }
    }
    m
}

/// `$ACADVER` of a binary DXF, read from the first 64 KiB (best effort).
pub fn binary_acadver(b: &[u8]) -> Option<String> {
    let head = &b[..b.len().min(64 * 1024)];
    let at = head.windows(9).position(|w| w == b"$ACADVER\0")? + 9;
    let rest = &head[at..];
    let s = match rest {
        [1, 0, s @ ..] => s,
        [1, s @ ..] => s,
        _ => return None,
    };
    let n = s.iter().position(|c| *c == 0)?;
    let v: String = s[..n.min(16)]
        .iter()
        .filter(|c| c.is_ascii_graphic())
        .map(|c| *c as char)
        .collect();
    (!v.is_empty()).then_some(v)
}

// ------------------------------------------------------------------ geometry

/// 2D affine transform: x' = a x + c y + e, y' = b x + d y + f.
#[derive(Clone, Copy, Debug)]
pub struct Xf([f64; 6]);

impl Xf {
    pub const ID: Xf = Xf([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);

    pub fn apply(&self, p: [f64; 2]) -> [f64; 2] {
        let m = &self.0;
        [
            m[0] * p[0] + m[2] * p[1] + m[4],
            m[1] * p[0] + m[3] * p[1] + m[5],
        ]
    }

    /// `self` after `o` (apply `o` first).
    pub fn then(&self, o: &Xf) -> Xf {
        let (a, b) = (&self.0, &o.0);
        Xf([
            a[0] * b[0] + a[2] * b[1],
            a[1] * b[0] + a[3] * b[1],
            a[0] * b[2] + a[2] * b[3],
            a[1] * b[2] + a[3] * b[3],
            a[0] * b[4] + a[2] * b[5] + a[4],
            a[1] * b[4] + a[3] * b[5] + a[5],
        ])
    }

    fn translate(x: f64, y: f64) -> Xf {
        Xf([1.0, 0.0, 0.0, 1.0, x, y])
    }

    fn rotate(deg: f64) -> Xf {
        let (s, c) = deg.to_radians().sin_cos();
        Xf([c, s, -s, c, 0.0, 0.0])
    }

    fn scale(x: f64, y: f64) -> Xf {
        Xf([x, 0.0, 0.0, y, 0.0, 0.0])
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Path {
    pub pts: Vec<[f64; 2]>,
    pub closed: bool,
    /// ACI colour 1-9, or 0 for the default ink.
    pub color: u8,
}

#[derive(Clone, Debug, Default)]
pub struct Geometry {
    pub paths: Vec<Path>,
    pub bounds: Option<[[f64; 2]; 2]>,
    /// Entities visited after INSERT expansion (inserts included).
    pub expanded: u64,
    pub text_skipped: u64,
    pub points: u64,
    /// Work units spent ([`MAX_WORK`]).
    pub work: u64,
    /// `limit:...` when expansion stopped early (what was drawn is kept).
    pub stopped: Option<String>,
}

/// Work units of one expansion (contract v5 §19.25.4, WP-74A): every group-code pair is scanned
/// once (when the entities are compiled), then each entity visit costs one unit and every point
/// generated or transformed costs one more. Over the budget the walk stops with `limit:work`
/// and keeps what it has (analyzer `partial`, renderer draws what was gathered). The same
/// budget applies with and without `keep`.
pub const MAX_WORK: u64 = 32_000_000;

/// How an entity is coloured (resolved once from its layer and group 62).
#[derive(Clone, Copy, Debug)]
enum Ink {
    /// Hidden layer or negative ACI: not drawn.
    Hidden,
    Fixed(u8),
    /// ACI 0: the colour of the INSERT that draws the block.
    ByBlock,
}

#[derive(Clone, Copy, Debug)]
struct PVert {
    p: [f64; 2],
    bulge: f64,
    flags: i64,
    faces: [i64; 4],
}

#[derive(Clone, Debug)]
struct Ins {
    /// Index into the compiled blocks (the first block of that name).
    block: Option<usize>,
    cols: u64,
    rows: u64,
    cs: f64,
    rs: f64,
    pos: [f64; 2],
    sx: f64,
    sy: f64,
    rot: f64,
}

#[derive(Clone, Debug)]
struct SplineIn {
    deg: i64,
    knots: Vec<f64>,
    weights: Vec<f64>,
    ctrl: Vec<[f64; 2]>,
    fit: Vec<[f64; 2]>,
}

/// An ARC: centre, radius, start and end angle (radians, end after start).
#[derive(Clone, Copy, Debug)]
struct ArcIn {
    c: [f64; 2],
    r: f64,
    a0: f64,
    a1: f64,
}

/// An ELLIPSE: centre, major axis end, minor/major ratio, start and end parameter.
#[derive(Clone, Copy, Debug)]
struct EllipseIn {
    c: [f64; 2],
    m: [f64; 2],
    k: f64,
    t0: f64,
    t1: f64,
}

/// One entity, parsed once: a visit costs its points, never a re-scan of its pairs.
#[derive(Clone, Debug)]
enum Shape {
    /// Counted as visited, nothing drawn (VERTEX alone, SEQEND, unknown kinds, ...).
    Nothing,
    Text,
    Line([f64; 2], [f64; 2]),
    LwPoly(Vec<([f64; 2], f64)>, bool),
    /// POLYLINE flags and its VERTEX run.
    Polyline(i64, Vec<PVert>),
    Circle([f64; 2], f64),
    Arc(Box<ArcIn>),
    Ellipse(Box<EllipseIn>),
    Spline(Box<Result<SplineIn, &'static str>>, bool),
    /// Corners and whether they are in the object coordinate system (SOLID, TRACE).
    Face(Vec<[f64; 2]>, bool),
    Insert(Box<Ins>),
}

#[derive(Clone, Debug)]
struct Step {
    ink: Ink,
    /// Extrusion (0, 0, -1): the object coordinate system mirrors X.
    neg_z: bool,
    shape: Shape,
}

struct Prog {
    /// Base point and compiled entities of each block, in file order.
    blocks: Vec<([f64; 2], Vec<Step>)>,
    top: Vec<Step>,
}

struct Ctx<'p> {
    prog: &'p Prog,
    keep: bool,
    work: u64,
    g: Geometry,
}

fn ok_pt(p: [f64; 2]) -> bool {
    p[0].is_finite() && p[1].is_finite() && p[0].abs() < 1e15 && p[1].abs() < 1e15
}

/// `a1` moved past `a0` by whole turns, as `while a1 <= a0 { a1 += TAU }` does, without looping
/// for ever when `a0` is huge (the addition is absorbed). `None` when it cannot get past.
fn past(a0: f64, mut a1: f64) -> Option<f64> {
    let mut n = 0;
    while a1 <= a0 {
        if n == 1024 {
            let k = ((a0 - a1) / std::f64::consts::TAU).floor() + 1.0;
            a1 += k * std::f64::consts::TAU;
            return (a1 > a0).then_some(a1);
        }
        a1 += std::f64::consts::TAU;
        n += 1;
    }
    Some(a1)
}

fn ink_of(e: &Ent<'_>, layers: &HashMap<&str, &LayerDef>) -> Ink {
    let layer = e.get(8).and_then(|n| layers.get(n).copied());
    if layer.is_some_and(|l| l.hidden) {
        return Ink::Hidden;
    }
    let aci = match e.i(62).unwrap_or(256) {
        256 => layer.map(|l| l.color.abs()).unwrap_or(7),
        0 => return Ink::ByBlock,
        c if c < 0 => return Ink::Hidden,
        c => c,
    };
    Ink::Fixed(if (1..=9).contains(&aci) { aci as u8 } else { 0 })
}

fn compile(
    ents: &[Ent<'_>],
    names: &HashMap<&str, usize>,
    layers: &HashMap<&str, &LayerDef>,
    scanned: &mut u64,
) -> Vec<Step> {
    let mut out = Vec::with_capacity(ents.len());
    let mut i = 0;
    while i < ents.len() {
        let e = &ents[i];
        i += 1;
        *scanned += e.body.len() as u64 + 1;
        if matches!(e.kind, "TEXT" | "MTEXT" | "ATTRIB" | "ATTDEF") {
            out.push(Step {
                ink: Ink::Hidden,
                neg_z: false,
                shape: Shape::Text,
            });
            continue;
        }
        let ink = ink_of(e, layers);
        if let Ink::Hidden = ink {
            // hidden layer: a POLYLINE still owns its VERTEX run
            if e.kind == "POLYLINE" {
                while i < ents.len() && ents[i].kind != "SEQEND" && ents[i].kind == "VERTEX" {
                    *scanned += ents[i].body.len() as u64 + 1;
                    i += 1;
                }
            }
            out.push(Step {
                ink,
                neg_z: false,
                shape: Shape::Nothing,
            });
            continue;
        }
        let neg_z = e.f(230).is_some_and(|z| z < 0.0);
        let shape = match e.kind {
            "LINE" => Shape::Line(
                [e.f_or(10, 0.0), e.f_or(20, 0.0)],
                [e.f_or(11, 0.0), e.f_or(21, 0.0)],
            ),
            "LWPOLYLINE" => {
                let mut verts: Vec<([f64; 2], f64)> = Vec::new();
                for p in e.body {
                    let v = p.1.parse::<f64>().ok().filter(|f| f.is_finite());
                    match (p.0, v) {
                        (10, Some(x)) => verts.push(([x, 0.0], 0.0)),
                        (20, Some(y)) => {
                            if let Some(l) = verts.last_mut() {
                                l.0[1] = y;
                            }
                        }
                        (42, Some(b)) => {
                            if let Some(l) = verts.last_mut() {
                                l.1 = b;
                            }
                        }
                        _ => {}
                    }
                }
                Shape::LwPoly(verts, e.i(70).unwrap_or(0) & 1 != 0)
            }
            "POLYLINE" => {
                let flags = e.i(70).unwrap_or(0);
                let mut verts: Vec<PVert> = Vec::new();
                while i < ents.len() && ents[i].kind == "VERTEX" {
                    let v = &ents[i];
                    *scanned += v.body.len() as u64 + 1;
                    verts.push(PVert {
                        p: [v.f_or(10, 0.0), v.f_or(20, 0.0)],
                        bulge: v.f_or(42, 0.0),
                        flags: v.i(70).unwrap_or(0),
                        faces: [
                            v.i(71).unwrap_or(0),
                            v.i(72).unwrap_or(0),
                            v.i(73).unwrap_or(0),
                            v.i(74).unwrap_or(0),
                        ],
                    });
                    i += 1;
                }
                if i < ents.len() && ents[i].kind == "SEQEND" {
                    *scanned += ents[i].body.len() as u64 + 1;
                    i += 1;
                }
                Shape::Polyline(flags, verts)
            }
            "CIRCLE" => {
                let c = [e.f_or(10, 0.0), e.f_or(20, 0.0)];
                let r = e.f_or(40, 0.0).abs();
                if r > 0.0 {
                    Shape::Circle(c, r)
                } else {
                    Shape::Nothing
                }
            }
            "ARC" => {
                let c = [e.f_or(10, 0.0), e.f_or(20, 0.0)];
                let r = e.f_or(40, 0.0).abs();
                let a0 = e.f_or(50, 0.0).to_radians();
                match past(a0, e.f_or(51, 360.0).to_radians()) {
                    Some(a1) if r > 0.0 && (a1 - a0) < 1e3 => {
                        Shape::Arc(Box::new(ArcIn { c, r, a0, a1 }))
                    }
                    _ => Shape::Nothing,
                }
            }
            "ELLIPSE" => {
                let c = [e.f_or(10, 0.0), e.f_or(20, 0.0)];
                let m = [e.f_or(11, 1.0), e.f_or(21, 0.0)];
                let k = e.f_or(40, 1.0);
                let t0 = e.f_or(41, 0.0);
                match past(t0, e.f_or(42, std::f64::consts::TAU)) {
                    Some(t1) if (t1 - t0) < 1e3 => {
                        Shape::Ellipse(Box::new(EllipseIn { c, m, k, t0, t1 }))
                    }
                    _ => Shape::Nothing,
                }
            }
            "SPLINE" => Shape::Spline(Box::new(spline_in(e)), e.i(70).unwrap_or(0) & 1 != 0),
            "3DFACE" | "SOLID" | "TRACE" => {
                let mut c: Vec<[f64; 2]> = (0..4)
                    .map(|k| [e.f_or(10 + k, 0.0), e.f_or(20 + k, 0.0)])
                    .collect();
                if e.kind != "3DFACE" {
                    c.swap(2, 3); // SOLID corners are 1-2-4-3 around
                }
                if c[3] == c[2] {
                    c.pop();
                }
                Shape::Face(c, e.kind != "3DFACE")
            }
            "INSERT" => Shape::Insert(Box::new(Ins {
                block: e.get(2).and_then(|n| names.get(n)).copied(),
                cols: e.i(70).unwrap_or(1).max(1) as u64,
                rows: e.i(71).unwrap_or(1).max(1) as u64,
                cs: e.f_or(44, 0.0),
                rs: e.f_or(45, 0.0),
                pos: [e.f_or(10, 0.0), e.f_or(20, 0.0)],
                sx: e.f_or(41, 1.0),
                sy: e.f_or(42, 1.0),
                rot: e.f_or(50, 0.0),
            })),
            _ => Shape::Nothing,
        };
        out.push(Step { ink, neg_z, shape });
    }
    out
}

impl<'p> Ctx<'p> {
    /// Spend `n` work units; false (and `limit:work`) when the budget is gone.
    fn charge(&mut self, n: u64) -> bool {
        self.work = self.work.saturating_add(n);
        if self.work > MAX_WORK {
            self.stop("limit:work");
            return false;
        }
        true
    }

    /// Points that may still be generated before the work budget is gone.
    fn room(&self) -> usize {
        usize::try_from(MAX_WORK.saturating_sub(self.work)).unwrap_or(usize::MAX)
    }

    fn emit(&mut self, pts: Vec<[f64; 2]>, closed: bool, color: u8, xf: &Xf) {
        if pts.len() < 2 && !(pts.len() == 1 && closed) {
            return;
        }
        if !self.charge(pts.len() as u64) {
            return;
        }
        let pts: Vec<[f64; 2]> = pts.into_iter().map(|p| xf.apply(p)).collect();
        if !pts.iter().all(|p| ok_pt(*p)) {
            return;
        }
        for p in &pts {
            match &mut self.g.bounds {
                None => self.g.bounds = Some([*p, *p]),
                Some([mn, mx]) => {
                    mn[0] = mn[0].min(p[0]);
                    mn[1] = mn[1].min(p[1]);
                    mx[0] = mx[0].max(p[0]);
                    mx[1] = mx[1].max(p[1]);
                }
            }
        }
        self.g.points += pts.len() as u64;
        if self.keep {
            if self.g.points > MAX_POINTS {
                self.stop("limit:points");
                return;
            }
            self.g.paths.push(Path { pts, closed, color });
        }
    }

    /// A bulge polyline within the work budget (`limit:work` past it).
    fn bulged(&mut self, v: &[([f64; 2], f64)], closed: bool) -> Option<Vec<[f64; 2]>> {
        let pts = bulge_path_max(v, closed, self.room());
        if pts.is_none() {
            self.stop("limit:work");
        }
        pts
    }

    fn stop(&mut self, why: &str) {
        if self.g.stopped.is_none() {
            self.g.stopped = Some(why.to_owned());
        }
    }

    fn walk(&mut self, steps: &'p [Step], xf: &Xf, depth: usize, by_block: u8) {
        for st in steps {
            if self.g.stopped.is_some() {
                return;
            }
            self.g.expanded += 1;
            if self.g.expanded > MAX_ENTITIES {
                self.g.expanded = MAX_ENTITIES;
                self.stop("limit:entities");
                return;
            }
            if !self.charge(1) {
                return;
            }
            let color = match (&st.shape, st.ink) {
                (Shape::Text, _) => {
                    self.g.text_skipped += 1;
                    continue;
                }
                (_, Ink::Hidden) => continue,
                (_, Ink::Fixed(c)) => c,
                (_, Ink::ByBlock) => by_block,
            };
            // Object coordinate system with extrusion (0, 0, -1): mirrored X.
            let ocs = if st.neg_z {
                xf.then(&Xf::scale(-1.0, 1.0))
            } else {
                *xf
            };
            match &st.shape {
                Shape::Nothing | Shape::Text => {}
                Shape::Line(a, b) => self.emit(vec![*a, *b], false, color, xf),
                Shape::LwPoly(verts, closed) => {
                    if !self.charge(verts.len() as u64) {
                        return;
                    }
                    let Some(pts) = self.bulged(verts, *closed) else {
                        return;
                    };
                    self.emit(pts, *closed, color, &ocs);
                }
                Shape::Polyline(flags, verts) => {
                    if !self.charge(verts.len() as u64) {
                        return;
                    }
                    let pxf = if flags & (8 | 16 | 64) != 0 { xf } else { &ocs };
                    if flags & 64 != 0 {
                        // Polyface: position vertices (64|128) and face records (128).
                        let pos: Vec<[f64; 2]> = verts
                            .iter()
                            .filter(|v| v.flags & 64 != 0)
                            .map(|v| v.p)
                            .collect();
                        for v in verts
                            .iter()
                            .filter(|v| v.flags & 128 != 0 && v.flags & 64 == 0)
                        {
                            let face: Vec<[f64; 2]> = v
                                .faces
                                .iter()
                                .filter(|k| **k != 0)
                                .filter_map(|k| {
                                    pos.get((k.unsigned_abs() as usize).wrapping_sub(1))
                                })
                                .copied()
                                .collect();
                            self.emit(face, true, color, pxf);
                            if self.g.stopped.is_some() {
                                return;
                            }
                        }
                    } else {
                        let closed = flags & 1 != 0;
                        let vb: Vec<([f64; 2], f64)> =
                            verts.iter().map(|v| (v.p, v.bulge)).collect();
                        let Some(pts) = self.bulged(&vb, closed) else {
                            return;
                        };
                        self.emit(pts, closed, color, pxf);
                    }
                }
                Shape::Circle(c, r) => {
                    let pts = arc_pts(*c, *r, 0.0, std::f64::consts::TAU, CIRCLE_SEGMENTS);
                    self.emit(pts, true, color, &ocs);
                }
                Shape::Arc(a) => {
                    let ArcIn { c, r, a0, a1 } = **a;
                    let n = segments(a1 - a0, CIRCLE_SEGMENTS);
                    self.emit(arc_pts(c, r, a0, a1, n), false, color, &ocs);
                }
                Shape::Ellipse(el) => {
                    let EllipseIn { c, m, k, t0, t1 } = **el;
                    let minor = [-m[1] * k, m[0] * k];
                    let n = segments(t1 - t0, CIRCLE_SEGMENTS);
                    let pts = (0..=n)
                        .map(|s| {
                            let t = t0 + (t1 - t0) * s as f64 / n as f64;
                            let (sn, cs) = t.sin_cos();
                            [
                                c[0] + m[0] * cs + minor[0] * sn,
                                c[1] + m[1] * cs + minor[1] * sn,
                            ]
                        })
                        .collect();
                    let full = (t1 - t0 - std::f64::consts::TAU).abs() < 1e-9;
                    self.emit(pts, full, color, xf);
                }
                Shape::Spline(sp, closed) => match &**sp {
                    Ok(sp) => {
                        if !self.charge(sp.cost()) {
                            return;
                        }
                        self.emit(sp.points(), *closed, color, xf);
                    }
                    Err(why) => self.stop(why),
                },
                Shape::Face(c, in_ocs) => {
                    let fx = if *in_ocs { &ocs } else { xf };
                    self.emit(c.clone(), true, color, fx);
                }
                Shape::Insert(ins) => {
                    if depth >= MAX_INSERT_DEPTH {
                        self.stop("limit:insert_depth");
                        continue;
                    }
                    let Some(bi) = ins.block else {
                        continue;
                    };
                    let (cols, rows) = (ins.cols, ins.rows);
                    if cols.saturating_mul(rows) > MAX_MINSERT {
                        self.stop("limit:minsert");
                        continue;
                    }
                    let prog = self.prog;
                    let (base, ents) = &prog.blocks[bi];
                    for r in 0..rows {
                        for c in 0..cols {
                            let local = Xf::translate(ins.pos[0], ins.pos[1])
                                .then(&Xf::rotate(ins.rot))
                                .then(&Xf::translate(c as f64 * ins.cs, r as f64 * ins.rs))
                                .then(&Xf::scale(ins.sx, ins.sy))
                                .then(&Xf::translate(-base[0], -base[1]));
                            let child = ocs.then(&local);
                            self.walk(ents, &child, depth + 1, color);
                            if self.g.stopped.is_some() {
                                return;
                            }
                        }
                    }
                }
            }
        }
    }
}

fn segments(sweep: f64, full: usize) -> usize {
    ((sweep.abs() / std::f64::consts::TAU * full as f64).ceil() as usize).clamp(2, full)
}

fn arc_pts(c: [f64; 2], r: f64, a0: f64, a1: f64, n: usize) -> Vec<[f64; 2]> {
    (0..=n)
        .map(|s| {
            let a = a0 + (a1 - a0) * s as f64 / n as f64;
            [c[0] + r * a.cos(), c[1] + r * a.sin()]
        })
        .collect()
}

/// A polyline with bulges (`(point, bulge to the next point)`) as points; bulge arcs get at most
/// [`MAX_BULGE_SEGMENTS`] segments.
pub fn bulge_path(v: &[([f64; 2], f64)], closed: bool) -> Vec<[f64; 2]> {
    bulge_path_max(v, closed, usize::MAX).unwrap_or_default()
}

/// [`bulge_path`], or `None` as soon as it would hold more than `max` points.
pub fn bulge_path_max(v: &[([f64; 2], f64)], closed: bool, max: usize) -> Option<Vec<[f64; 2]>> {
    if v.len() > max {
        return None;
    }
    let mut out = Vec::with_capacity(v.len());
    let n = v.len();
    for k in 0..n {
        let (p1, b) = v[k];
        out.push(p1);
        let next = if k + 1 < n {
            k + 1
        } else if closed {
            0
        } else {
            break;
        };
        let p2 = v[next].0;
        if b.abs() > 1e-9 && b.abs() < 1e6 {
            let theta = 4.0 * b.atan();
            let (dx, dy) = (p2[0] - p1[0], p2[1] - p1[1]);
            let d = (dx * dx + dy * dy).sqrt();
            if d > 0.0 {
                let r = d / (2.0 * (theta / 2.0).sin());
                let a0 = dy.atan2(dx);
                let ang = a0 + std::f64::consts::FRAC_PI_2 - theta / 2.0;
                let c = [p1[0] + r * ang.cos(), p1[1] + r * ang.sin()];
                let s0 = (p1[1] - c[1]).atan2(p1[0] - c[0]);
                let segs = ((theta.abs() / (std::f64::consts::PI / 32.0)).ceil() as usize)
                    .clamp(1, MAX_BULGE_SEGMENTS);
                let rr = r.abs();
                // this arc, then one point for each vertex still to come
                if out.len() + (segs - 1) + (n - k - 1) > max {
                    return None;
                }
                for s in 1..segs {
                    let a = s0 + theta * s as f64 / segs as f64;
                    out.push([c[0] + rr * a.cos(), c[1] + rr * a.sin()]);
                }
            }
        }
    }
    Some(out)
}

fn spline_in(e: &Ent<'_>) -> Result<SplineIn, &'static str> {
    let deg = e.i(71).unwrap_or(3);
    let mut knots: Vec<f64> = Vec::new();
    let mut weights: Vec<f64> = Vec::new();
    let mut ctrl: Vec<[f64; 2]> = Vec::new();
    let mut fit: Vec<[f64; 2]> = Vec::new();
    for p in e.body {
        let v = p.1.parse::<f64>().ok().filter(|f| f.is_finite());
        match (p.0, v) {
            (40, Some(k)) => knots.push(k),
            (41, Some(w)) => weights.push(w),
            (10, Some(x)) => ctrl.push([x, 0.0]),
            (20, Some(y)) => {
                if let Some(c) = ctrl.last_mut() {
                    c[1] = y;
                }
            }
            (11, Some(x)) => fit.push([x, 0.0]),
            (21, Some(y)) => {
                if let Some(c) = fit.last_mut() {
                    c[1] = y;
                }
            }
            _ => {}
        }
        if ctrl.len() > MAX_SPLINE_POINTS
            || fit.len() > MAX_SPLINE_POINTS
            || knots.len() > MAX_SPLINE_POINTS + 64
        {
            return Err("limit:spline_points");
        }
    }
    Ok(SplineIn {
        deg,
        knots,
        weights,
        ctrl,
        fit,
    })
}

impl SplineIn {
    /// `(degree, samples)` when the knots are consistent (de Boor), else `None` (polygon).
    fn plan(&self) -> Option<(usize, usize)> {
        let (n, knots) = (self.ctrl.len(), &self.knots);
        let p = self.deg.clamp(1, 32) as usize;
        let consistent = self.deg >= 1
            && n > p
            && knots.len() == n + p + 1
            && knots.windows(2).all(|w| w[0] <= w[1])
            && knots[n] > knots[p];
        consistent.then(|| (p, (n * 8).clamp(32, MAX_SPLINE_POINTS)))
    }

    /// Work units of [`SplineIn::points`]: `(samples + 1) * (degree + 1)^2`, or the polygon.
    fn cost(&self) -> u64 {
        match self.plan() {
            Some((p, samples)) => (samples as u64 + 1) * (p as u64 + 1) * (p as u64 + 1),
            None => self.ctrl.len().max(self.fit.len()) as u64,
        }
    }

    fn points(&self) -> Vec<[f64; 2]> {
        let n = self.ctrl.len();
        let Some((p, samples)) = self.plan() else {
            return if n >= 2 {
                self.ctrl.clone()
            } else {
                self.fit.clone()
            };
        };
        let (knots, ctrl) = (&self.knots, &self.ctrl);
        let w: Vec<f64> = if self.weights.len() == n && self.weights.iter().all(|w| *w > 0.0) {
            self.weights.clone()
        } else {
            vec![1.0; n]
        };
        let (t0, t1) = (knots[p], knots[n]);
        let mut out = Vec::with_capacity(samples + 1);
        let mut d = vec![[0.0f64; 3]; p + 1];
        // t only grows, so the knot span does too: the search resumes where it stopped.
        let mut k = p;
        for s in 0..=samples {
            let t = t0 + (t1 - t0) * s as f64 / samples as f64;
            // knot span k with knots[k] <= t < knots[k + 1] (the last span for t == t1)
            while k < n - 1 && knots[k + 1] <= t {
                k += 1;
            }
            for j in 0..=p {
                let c = ctrl[j + k - p];
                let wj = w[j + k - p];
                d[j] = [c[0] * wj, c[1] * wj, wj];
            }
            for r in 1..=p {
                for j in (r..=p).rev() {
                    let i = j + k - p;
                    let den = knots[i + p + 1 - r] - knots[i];
                    let a = if den.abs() < 1e-300 {
                        0.0
                    } else {
                        (t - knots[i]) / den
                    };
                    let prev = d[j - 1];
                    for (q, v) in d[j].iter_mut().enumerate() {
                        *v = (1.0 - a) * prev[q] + a * *v;
                    }
                }
            }
            let h = d[p][2];
            if h.abs() > 1e-300 {
                out.push([d[p][0] / h, d[p][1] / h]);
            }
        }
        out
    }
}

/// The drawable geometry of the ENTITIES section. With `keep`, the polylines are returned (the
/// renderer); without, only bounds and counts (the analyzer).
pub fn geometry(d: &Dxf<'_>, keep: bool) -> Geometry {
    let mut names = HashMap::new();
    for (i, b) in d.blocks.iter().enumerate() {
        names.entry(b.name).or_insert(i);
    }
    let layers: HashMap<&str, &LayerDef> = d.layers.iter().map(|l| (l.name.as_str(), l)).collect();
    let mut scanned = 0u64;
    let blocks = d
        .blocks
        .iter()
        .map(|b| (b.base, compile(&b.ents, &names, &layers, &mut scanned)))
        .collect();
    let top = compile(&d.entities, &names, &layers, &mut scanned);
    let prog = Prog { blocks, top };
    let mut cx = Ctx {
        prog: &prog,
        keep,
        work: scanned,
        g: Geometry::default(),
    };
    cx.walk(&prog.top, &Xf::ID, 0, 7);
    cx.g.work = cx.work;
    cx.g
}
