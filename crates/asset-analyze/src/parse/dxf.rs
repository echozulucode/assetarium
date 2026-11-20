//! DXF parser and 2D geometry shared by `asset-analyze` (facts) and `asset-render` (drawing)
//! (contract v5 §19.25.2, §19.25.3). Owner: WP-72A. Self-contained (std only): `asset-render`
//! includes this file with `#[path]`.
//!
//! ASCII DXF only (binary DXF: header facts). Group-code pairs are read once (<= 4M lines), then
//! sections, layers and blocks are indexed, and the drawable entities are turned into polylines
//! in world XY: LINE, LWPOLYLINE (bulge arcs <= 64 segments), POLYLINE/VERTEX (polyface faces as
//! wireframe), CIRCLE, ARC, ELLIPSE, SPLINE (de Boor when the knots are consistent, else the
//! control polygon), SOLID/TRACE outlines, 3DFACE wireframe and INSERT/MINSERT (depth <= 8,
//! <= 10,000 copies, <= 1M entities after expansion). Text is counted and skipped.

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
    /// `limit:...` when expansion stopped early (what was drawn is kept).
    pub stopped: Option<String>,
}

struct Ctx<'a, 'd> {
    d: &'d Dxf<'a>,
    blocks: HashMap<&'a str, usize>,
    layers: HashMap<&'d str, &'d LayerDef>,
    keep: bool,
    g: Geometry,
}

fn ok_pt(p: [f64; 2]) -> bool {
    p[0].is_finite() && p[1].is_finite() && p[0].abs() < 1e15 && p[1].abs() < 1e15
}

impl Ctx<'_, '_> {
    fn emit(&mut self, pts: Vec<[f64; 2]>, closed: bool, color: u8, xf: &Xf) {
        if pts.len() < 2 && !(pts.len() == 1 && closed) {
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

    fn stop(&mut self, why: &str) {
        if self.g.stopped.is_none() {
            self.g.stopped = Some(why.to_owned());
        }
    }

    fn color_of(&self, e: &Ent<'_>, by_block: u8) -> Option<u8> {
        let layer = e.get(8).and_then(|n| self.layers.get(n).copied());
        if layer.is_some_and(|l| l.hidden) {
            return None;
        }
        let aci = e.i(62).unwrap_or(256);
        let aci = match aci {
            256 => layer.map(|l| l.color.abs()).unwrap_or(7),
            0 => by_block as i64,
            c if c < 0 => return None,
            c => c,
        };
        Some(if (1..=9).contains(&aci) { aci as u8 } else { 0 })
    }

    fn walk(&mut self, ents: &[Ent<'_>], xf: &Xf, depth: usize, by_block: u8) {
        let mut i = 0;
        while i < ents.len() {
            if self.g.stopped.is_some() {
                return;
            }
            let e = &ents[i];
            i += 1;
            self.g.expanded += 1;
            if self.g.expanded > MAX_ENTITIES {
                self.g.expanded = MAX_ENTITIES;
                self.stop("limit:entities");
                return;
            }
            if matches!(e.kind, "TEXT" | "MTEXT" | "ATTRIB" | "ATTDEF") {
                self.g.text_skipped += 1;
                continue;
            }
            let Some(color) = self.color_of(e, by_block) else {
                // hidden layer: a POLYLINE still owns its VERTEX run
                if e.kind == "POLYLINE" {
                    while i < ents.len() && ents[i].kind != "SEQEND" && ents[i].kind == "VERTEX" {
                        i += 1;
                    }
                }
                continue;
            };
            // Object coordinate system with extrusion (0, 0, -1): mirrored X.
            let ocs = if e.f(230).is_some_and(|z| z < 0.0) {
                xf.then(&Xf::scale(-1.0, 1.0))
            } else {
                *xf
            };
            match e.kind {
                "LINE" => {
                    let a = [e.f_or(10, 0.0), e.f_or(20, 0.0)];
                    let b = [e.f_or(11, 0.0), e.f_or(21, 0.0)];
                    self.emit(vec![a, b], false, color, xf);
                }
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
                    let closed = e.i(70).unwrap_or(0) & 1 != 0;
                    let pts = bulge_path(&verts, closed);
                    self.emit(pts, closed, color, &ocs);
                }
                "POLYLINE" => {
                    let flags = e.i(70).unwrap_or(0);
                    let mut verts: Vec<([f64; 2], f64, i64, [i64; 4])> = Vec::new();
                    while i < ents.len() && ents[i].kind == "VERTEX" {
                        let v = &ents[i];
                        let vf = v.i(70).unwrap_or(0);
                        verts.push((
                            [v.f_or(10, 0.0), v.f_or(20, 0.0)],
                            v.f_or(42, 0.0),
                            vf,
                            [
                                v.i(71).unwrap_or(0),
                                v.i(72).unwrap_or(0),
                                v.i(73).unwrap_or(0),
                                v.i(74).unwrap_or(0),
                            ],
                        ));
                        i += 1;
                    }
                    if i < ents.len() && ents[i].kind == "SEQEND" {
                        i += 1;
                    }
                    let pxf = if flags & (8 | 16 | 64) != 0 { xf } else { &ocs };
                    if flags & 64 != 0 {
                        // Polyface: position vertices (64|128) and face records (128).
                        let pos: Vec<[f64; 2]> = verts
                            .iter()
                            .filter(|v| v.2 & 64 != 0)
                            .map(|v| v.0)
                            .collect();
                        for v in verts.iter().filter(|v| v.2 & 128 != 0 && v.2 & 64 == 0) {
                            let face: Vec<[f64; 2]> =
                                v.3.iter()
                                    .filter(|k| **k != 0)
                                    .filter_map(|k| {
                                        pos.get((k.unsigned_abs() as usize).wrapping_sub(1))
                                    })
                                    .copied()
                                    .collect();
                            self.emit(face, true, color, pxf);
                        }
                    } else {
                        let closed = flags & 1 != 0;
                        let vb: Vec<([f64; 2], f64)> = verts.iter().map(|v| (v.0, v.1)).collect();
                        let pts = bulge_path(&vb, closed);
                        self.emit(pts, closed, color, pxf);
                    }
                }
                "CIRCLE" => {
                    let c = [e.f_or(10, 0.0), e.f_or(20, 0.0)];
                    let r = e.f_or(40, 0.0).abs();
                    if r > 0.0 {
                        let pts = arc_pts(c, r, 0.0, std::f64::consts::TAU, CIRCLE_SEGMENTS);
                        self.emit(pts, true, color, &ocs);
                    }
                }
                "ARC" => {
                    let c = [e.f_or(10, 0.0), e.f_or(20, 0.0)];
                    let r = e.f_or(40, 0.0).abs();
                    let a0 = e.f_or(50, 0.0).to_radians();
                    let mut a1 = e.f_or(51, 360.0).to_radians();
                    while a1 <= a0 {
                        a1 += std::f64::consts::TAU;
                    }
                    if r > 0.0 && (a1 - a0) < 1e3 {
                        let n = segments(a1 - a0, CIRCLE_SEGMENTS);
                        self.emit(arc_pts(c, r, a0, a1, n), false, color, &ocs);
                    }
                }
                "ELLIPSE" => {
                    let c = [e.f_or(10, 0.0), e.f_or(20, 0.0)];
                    let m = [e.f_or(11, 1.0), e.f_or(21, 0.0)];
                    let k = e.f_or(40, 1.0);
                    let t0 = e.f_or(41, 0.0);
                    let mut t1 = e.f_or(42, std::f64::consts::TAU);
                    while t1 <= t0 {
                        t1 += std::f64::consts::TAU;
                    }
                    if (t1 - t0) < 1e3 {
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
                }
                "SPLINE" => match spline_pts(e) {
                    Ok(pts) => {
                        let closed = e.i(70).unwrap_or(0) & 1 != 0;
                        self.emit(pts, closed, color, xf);
                    }
                    Err(why) => self.stop(why),
                },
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
                    let fx = if e.kind == "3DFACE" { xf } else { &ocs };
                    self.emit(c, true, color, fx);
                }
                "INSERT" => {
                    if depth >= MAX_INSERT_DEPTH {
                        self.stop("limit:insert_depth");
                        continue;
                    }
                    let Some(&bi) = e.get(2).and_then(|n| self.blocks.get(n)) else {
                        continue;
                    };
                    let cols = e.i(70).unwrap_or(1).max(1) as u64;
                    let rows = e.i(71).unwrap_or(1).max(1) as u64;
                    if cols.saturating_mul(rows) > MAX_MINSERT {
                        self.stop("limit:minsert");
                        continue;
                    }
                    let (cs, rs) = (e.f_or(44, 0.0), e.f_or(45, 0.0));
                    let pos = [e.f_or(10, 0.0), e.f_or(20, 0.0)];
                    let (sx, sy) = (e.f_or(41, 1.0), e.f_or(42, 1.0));
                    let rot = e.f_or(50, 0.0);
                    let d = self.d;
                    let block = &d.blocks[bi];
                    for r in 0..rows {
                        for c in 0..cols {
                            let local = Xf::translate(pos[0], pos[1])
                                .then(&Xf::rotate(rot))
                                .then(&Xf::translate(c as f64 * cs, r as f64 * rs))
                                .then(&Xf::scale(sx, sy))
                                .then(&Xf::translate(-block.base[0], -block.base[1]));
                            let child = ocs.then(&local);
                            self.walk(&block.ents, &child, depth + 1, color);
                            if self.g.stopped.is_some() {
                                return;
                            }
                        }
                    }
                }
                _ => {}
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
                for s in 1..segs {
                    let a = s0 + theta * s as f64 / segs as f64;
                    out.push([c[0] + rr * a.cos(), c[1] + rr * a.sin()]);
                }
            }
        }
    }
    out
}

fn spline_pts(e: &Ent<'_>) -> Result<Vec<[f64; 2]>, &'static str> {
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
    let n = ctrl.len();
    let p = deg.clamp(1, 32) as usize;
    let consistent = deg >= 1
        && n > p
        && knots.len() == n + p + 1
        && knots.windows(2).all(|w| w[0] <= w[1])
        && knots[n] > knots[p];
    if !consistent {
        return Ok(if n >= 2 { ctrl } else { fit });
    }
    let w: Vec<f64> = if weights.len() == n && weights.iter().all(|w| *w > 0.0) {
        weights
    } else {
        vec![1.0; n]
    };
    let samples = (n * 8).clamp(32, MAX_SPLINE_POINTS);
    let (t0, t1) = (knots[p], knots[n]);
    let mut out = Vec::with_capacity(samples + 1);
    let mut d = vec![[0.0f64; 3]; p + 1];
    for s in 0..=samples {
        let t = t0 + (t1 - t0) * s as f64 / samples as f64;
        // knot span k with knots[k] <= t < knots[k + 1] (the last span for t == t1)
        let mut k = p;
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
    Ok(out)
}

/// The drawable geometry of the ENTITIES section. With `keep`, the polylines are returned (the
/// renderer); without, only bounds and counts (the analyzer).
pub fn geometry(d: &Dxf<'_>, keep: bool) -> Geometry {
    let mut blocks = HashMap::new();
    for (i, b) in d.blocks.iter().enumerate() {
        blocks.entry(b.name).or_insert(i);
    }
    let layers = d.layers.iter().map(|l| (l.name.as_str(), l)).collect();
    let mut cx = Ctx {
        d,
        blocks,
        layers,
        keep,
        g: Geometry::default(),
    };
    cx.walk(&d.entities, &Xf::ID, 0, 7);
    cx.g
}
