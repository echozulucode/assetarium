//! SWF frame 1 (contract v5 §19.25.3). Owner: WP-72A (analyzer-engineer).
//!
//! Shapes (edge lists rebuilt into closed paths; solid, linear and radial gradient fills; bitmap
//! fills; strokes), sprites at their frame-1 state (nested <= 8), morph shapes at ratio 0. Text
//! and ActionScript are skipped. Uses the `swf` crate (write `::swf::...`: this module shares its
//! name) and tiny-skia.
//!
//! Fill reconstruction: every edge goes to its `fillStyle1` list as written and to its
//! `fillStyle0` list reversed, so each style's edges form closed, consistently oriented loops;
//! the loops are rebuilt by joining an edge to one that starts where it ends (twip-exact) and
//! filled even-odd. A style layer (`NewStyles`) is drawn fills first, then strokes. Clip layers
//! (`clipDepth`) are not applied: the mask shape is skipped and the clipped content drawn
//! whole. Colour transforms apply to solid, gradient and line colours and to bitmap alpha.
//! Limits: <= 20,000 shapes drawn, <= 2M edges, a paint budget of 64x the output pixels within
//! 16M..96M (fill and stroke bounding boxes plus edge rows, WP-74A), bitmaps <= 16 Mpx each and
//! 64 Mpx in all, stage <= 16,384 px a side; `ZWS` (LZMA) is refused (see `asset-analyze` `parse/swfraw.rs`).

use std::collections::{BTreeMap, HashMap};
use std::io::Read;

use ::swf::{
    CharacterId, ColorTransform, FillStyle, Gradient, GradientSpread, LineStyle, Matrix,
    PlaceObjectAction, ShapeRecord, Tag,
};
use resvg::tiny_skia;
use tiny_skia::{
    FillRule, FilterQuality, GradientStop, Paint, PathBuilder, Pixmap, Point, Shader, SpreadMode,
    Stroke, Transform,
};

use crate::{Raster, RenderError};

#[allow(dead_code)]
#[path = "../../asset-analyze/src/parse/swfraw.rs"]
mod swfraw;

const MAX_SHAPES_DRAWN: u64 = 20_000;
const MAX_EDGES: u64 = 2_000_000;
const MAX_BITMAP_PIXELS: u64 = 16 * 1024 * 1024;
const MAX_TOTAL_BITMAP_PIXELS: u64 = 64 * 1024 * 1024;
const MAX_STAGE_PX: f64 = 16_384.0;
const MAX_DISPLAY_DEPTH: usize = 8;
/// Paint budget of one frame (WP-74A, FE-7 M1): [`paint_cost`] summed over every fill and stroke
/// may reach this many times the output pixels, at least [`MIN_PAINT_BUDGET`] and at most
/// [`MAX_PAINT_BUDGET`] (about a second of painting); past it the render stops with a limit.
/// Thumbnails allow 64 full-stage layers of overdraw (256 px: 256), a 2048 px view about 23.
const PAINT_COST_PER_PIXEL: f64 = 64.0;
const MIN_PAINT_BUDGET: f64 = 16.0 * 1024.0 * 1024.0;
const MAX_PAINT_BUDGET: f64 = 96.0 * 1024.0 * 1024.0;

/// Colour transform: c' = c * mul + add (add in 0..255 units).
#[derive(Clone, Copy, Debug)]
struct Cx {
    mul: [f32; 4],
    add: [f32; 4],
}

impl Cx {
    const ID: Cx = Cx {
        mul: [1.0; 4],
        add: [0.0; 4],
    };

    fn from(c: &ColorTransform) -> Cx {
        Cx {
            mul: [
                c.r_multiply.to_f32(),
                c.g_multiply.to_f32(),
                c.b_multiply.to_f32(),
                c.a_multiply.to_f32(),
            ],
            add: [
                c.r_add as f32,
                c.g_add as f32,
                c.b_add as f32,
                c.a_add as f32,
            ],
        }
    }

    /// `self` applied after `inner`.
    fn after(&self, inner: &Cx) -> Cx {
        let mut r = Cx::ID;
        for k in 0..4 {
            r.mul[k] = inner.mul[k] * self.mul[k];
            r.add[k] = inner.add[k] * self.mul[k] + self.add[k];
        }
        r
    }

    fn apply(&self, c: &::swf::Color) -> tiny_skia::Color {
        let v = [c.r, c.g, c.b, c.a];
        let mut o = [0.0f32; 4];
        for k in 0..4 {
            o[k] = ((v[k] as f32 * self.mul[k] + self.add[k]) / 255.0).clamp(0.0, 1.0);
        }
        tiny_skia::Color::from_rgba(o[0], o[1], o[2], o[3]).unwrap_or(tiny_skia::Color::BLACK)
    }
}

fn xf(m: &Matrix) -> Transform {
    Transform::from_row(
        m.a.to_f32(),
        m.b.to_f32(),
        m.c.to_f32(),
        m.d.to_f32(),
        m.tx.get() as f32,
        m.ty.get() as f32,
    )
}

#[derive(Clone)]
struct Placement {
    id: CharacterId,
    matrix: Matrix,
    cx: Cx,
    clip: bool,
    visible: bool,
}

/// A shape ready to draw: style layers, each with its styles and records.
struct ShapeDef {
    fills: Vec<FillStyle>,
    lines: Vec<LineStyle>,
    records: Vec<ShapeRecord>,
}

enum Char {
    Shape(ShapeDef),
    Sprite(BTreeMap<u16, Placement>),
}

/// A bitmap tag kept undecoded until a fill uses it.
enum BitmapSrc<'a> {
    Jpeg(Vec<u8>),
    Jpeg3 { data: &'a [u8], alpha: &'a [u8] },
    Lossless(::swf::DefineBitsLossless<'a>),
}

struct Movie<'a> {
    version: u8,
    chars: HashMap<CharacterId, Char>,
    bitmaps: HashMap<CharacterId, BitmapSrc<'a>>,
    decoded: HashMap<CharacterId, Option<Pixmap>>,
    bitmap_pixels: u64,
    jpeg_tables: Option<&'a [u8]>,
    shapes_drawn: u64,
    edges: u64,
    /// Paint cost spent so far and the budget for this output size ([`paint_cost`]).
    cost: f64,
    budget: f64,
}

fn read_tag<'a>(full: &'a [u8], version: u8) -> Option<Tag<'a>> {
    ::swf::read::Reader::new(full, version).read_tag().ok()
}

/// Apply a PlaceObject/RemoveObject tag to a display list.
fn apply_display(list: &mut BTreeMap<u16, Placement>, tag: &Tag<'_>) {
    match tag {
        Tag::PlaceObject(p) => {
            let prev = list.get(&p.depth).cloned();
            let (id, base) = match p.action {
                PlaceObjectAction::Place(id) => (Some(id), None),
                PlaceObjectAction::Replace(id) => (Some(id), prev),
                PlaceObjectAction::Modify => (prev.as_ref().map(|x| x.id), prev),
                PlaceObjectAction::None => (None, None),
            };
            let Some(id) = id else {
                return;
            };
            let mut pl = base.unwrap_or(Placement {
                id,
                matrix: Matrix::IDENTITY,
                cx: Cx::ID,
                clip: false,
                visible: true,
            });
            pl.id = id;
            if let Some(m) = p.matrix {
                pl.matrix = m;
            }
            if let Some(c) = &p.color_transform {
                pl.cx = Cx::from(c);
            }
            if p.clip_depth.is_some() {
                pl.clip = true;
            }
            if let Some(v) = p.is_visible {
                pl.visible = v;
            }
            list.insert(p.depth, pl);
        }
        Tag::RemoveObject(r) => {
            list.remove(&r.depth);
        }
        _ => {}
    }
}

fn guarded(f: impl FnOnce() -> Result<Raster, RenderError>) -> Result<Raster, RenderError> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Ok(r) => r,
        Err(_) => Err(RenderError::Malformed(
            "renderer panicked on this file".into(),
        )),
    }
}

/// An SWF's timeline (contract v5 §19.26.5): `frames` = N, the top-level `ShowFrame` count
/// before `End` (at most 65,535; 1 when there is none); `frame_rate` = the header's fixed-8.8
/// rate (12 when not finite or <= 0, clamped to [1, 60]); `sample` = `sample_frames(N)` (<= 120,
/// strictly increasing, first 1, last N).
#[derive(Clone, Debug, PartialEq)]
pub struct Timeline {
    pub frames: u32,
    pub frame_rate: f32,
    pub sample: Vec<u32>,
}

/// The timeline of an SWF (§19.26.5).
pub fn timeline(_bytes: &[u8]) -> Result<Timeline, RenderError> {
    todo!("WP-76A2: §19.26.5 swf::timeline")
}

/// Draw frame `frame` (1-based, 1 <= frame <= N) through the display list with the longest side
/// `max_side` (§19.26.5). `render_swf(bytes, max_side)` becomes `render_swf_frame(bytes, 1,
/// max_side)`, with pixels equal to the WP-72 renderer's.
pub fn render_swf_frame(_bytes: &[u8], _frame: u32, _max_side: u32) -> Result<Raster, RenderError> {
    todo!("WP-76A2: §19.26.5 swf::render_swf_frame")
}

/// Draw frame 1 (up to the first ShowFrame) with the longest side `max_side` (§19.25.3).
pub fn render_swf(bytes: &[u8], max_side: u32) -> Result<Raster, RenderError> {
    guarded(|| {
        let buf = swfraw::open(bytes).map_err(|e| {
            if e.starts_with("limit:") {
                RenderError::Limit(format!("SWF {e}"))
            } else if e.starts_with("unsupported:") {
                RenderError::Unsupported(format!("SWF {e}"))
            } else {
                RenderError::Malformed(format!("SWF {e}"))
            }
        })?;
        render_buf(&buf, max_side)
    })
}

fn render_buf(buf: &::swf::SwfBuf, max_side: u32) -> Result<Raster, RenderError> {
    let version = buf.header.version();
    let st = *buf.header.stage_size();
    let (sx0, sy0) = (st.x_min.get() as f64, st.y_min.get() as f64);
    let w = (st.x_max.get() as f64 - sx0) / 20.0;
    let h = (st.y_max.get() as f64 - sy0) / 20.0;
    if !(w > 0.0 && h > 0.0) {
        return Err(RenderError::Malformed("SWF stage is empty".into()));
    }
    if w > MAX_STAGE_PX || h > MAX_STAGE_PX {
        return Err(RenderError::Limit("SWF stage over 16,384 px".into()));
    }
    let mut mv = Movie {
        version,
        chars: HashMap::new(),
        bitmaps: HashMap::new(),
        decoded: HashMap::new(),
        bitmap_pixels: 0,
        jpeg_tables: None,
        shapes_drawn: 0,
        edges: 0,
        cost: 0.0,
        budget: 0.0,
    };
    let mut stage: BTreeMap<u16, Placement> = BTreeMap::new();
    let mut problem: Option<RenderError> = None;
    // Top-level tags of frame 1. Sprite bodies are handled when their DefineSprite is met.
    let data: &[u8] = &buf.data;
    let mut pos = 0usize;
    let mut tags = 0u64;
    while pos < data.len() {
        let Some((code, hl, bl)) = swfraw::tag_header(&data[pos..]) else {
            break;
        };
        if hl + bl > data.len() - pos {
            break;
        }
        tags += 1;
        if tags > swfraw::MAX_TAGS {
            return Err(RenderError::Limit("SWF tag count".into()));
        }
        let full = &data[pos..pos + hl + bl];
        let body = &data[pos + hl..pos + hl + bl];
        pos += hl + bl;
        match code {
            swfraw::TAG_END | swfraw::TAG_SHOW_FRAME => break,
            swfraw::TAG_DEFINE_SPRITE => {
                if body.len() < 4 {
                    continue;
                }
                // This sprite is one level; its nested DefineSprite tags add the rest.
                if swfraw::sprite_depth(body, MAX_DISPLAY_DEPTH) + 1 > MAX_DISPLAY_DEPTH {
                    problem = Some(RenderError::Limit("SWF sprite nesting".into()));
                    continue;
                }
                let id = u16::from_le_bytes([body[0], body[1]]);
                let mut list = BTreeMap::new();
                let mut p = 4usize;
                while p < body.len() {
                    let Some((c, h2, b2)) = swfraw::tag_header(&body[p..]) else {
                        break;
                    };
                    if h2 + b2 > body.len() - p {
                        break;
                    }
                    let f = &body[p..p + h2 + b2];
                    p += h2 + b2;
                    match c {
                        swfraw::TAG_END | swfraw::TAG_SHOW_FRAME => break,
                        4 | 5 | 26 | 28 | 70 => {
                            if let Some(t) = read_tag(f, version) {
                                apply_display(&mut list, &t);
                            }
                        }
                        _ => {}
                    }
                }
                mv.chars.insert(id, Char::Sprite(list));
            }
            2 | 22 | 32 | 83 => {
                if let Some(Tag::DefineShape(s)) = read_tag(full, version) {
                    let s = *s;
                    mv.chars.insert(
                        s.id,
                        Char::Shape(ShapeDef {
                            fills: s.styles.fill_styles,
                            lines: s.styles.line_styles,
                            records: s.shape,
                        }),
                    );
                }
            }
            46 | 84 => {
                if let Some(Tag::DefineMorphShape(m)) = read_tag(full, version) {
                    let m = *m;
                    mv.chars.insert(
                        m.id,
                        Char::Shape(ShapeDef {
                            fills: m.start.fill_styles,
                            lines: m.start.line_styles,
                            records: m.start.shape,
                        }),
                    );
                }
            }
            8 => mv.jpeg_tables = Some(body),
            6 | 21 | 35 | 20 | 36 => match read_tag(full, version) {
                Some(Tag::DefineBits { id, jpeg_data }) => {
                    let glued = glue_jpeg(mv.jpeg_tables, jpeg_data);
                    mv.bitmaps.insert(id, BitmapSrc::Jpeg(glued));
                }
                Some(Tag::DefineBitsJpeg2 { id, jpeg_data }) => {
                    mv.bitmaps
                        .insert(id, BitmapSrc::Jpeg(strip_bad_header(jpeg_data)));
                }
                Some(Tag::DefineBitsJpeg3(j)) => {
                    mv.bitmaps.insert(
                        j.id,
                        BitmapSrc::Jpeg3 {
                            data: j.data,
                            alpha: j.alpha_data,
                        },
                    );
                }
                Some(Tag::DefineBitsLossless(l)) => {
                    mv.bitmaps.insert(l.id, BitmapSrc::Lossless(l));
                }
                _ => {}
            },
            4 | 5 | 26 | 28 | 70 => {
                if let Some(t) = read_tag(full, version) {
                    apply_display(&mut stage, &t);
                }
            }
            _ => {}
        }
    }

    let (ow, oh, s) = crate::vector::fit_size(w, h, max_side);
    let mut pix =
        Pixmap::new(ow, oh).ok_or_else(|| RenderError::Limit("SWF output size".into()))?;
    mv.budget = (PAINT_COST_PER_PIXEL * f64::from(ow) * f64::from(oh))
        .clamp(MIN_PAINT_BUDGET, MAX_PAINT_BUDGET);
    let k = (s / 20.0) as f32;
    let base = Transform::from_row(k, 0.0, 0.0, k, (-sx0 as f32) * k, (-sy0 as f32) * k);
    for p in stage.values() {
        if p.clip || !p.visible {
            continue;
        }
        let t = base.pre_concat(xf(&p.matrix));
        draw_char(&mut mv, &mut pix, p.id, t, p.cx, 0)?;
    }
    if mv.shapes_drawn == 0 {
        return Err(problem.unwrap_or(RenderError::Empty));
    }
    Ok(crate::vector::from_pixmap(&pix))
}

fn draw_char(
    mv: &mut Movie<'_>,
    pix: &mut Pixmap,
    id: CharacterId,
    t: Transform,
    cx: Cx,
    depth: usize,
) -> Result<(), RenderError> {
    if depth > MAX_DISPLAY_DEPTH {
        return Ok(());
    }
    // Take the character out while drawing it (a sprite may not contain itself: depth bound).
    let Some(ch) = mv.chars.remove(&id) else {
        return Ok(());
    };
    let r = match &ch {
        Char::Shape(s) => draw_shape(mv, pix, s, t, &cx),
        Char::Sprite(list) => {
            let mut r = Ok(());
            for p in list.values() {
                if p.clip || !p.visible {
                    continue;
                }
                let ct = t.pre_concat(xf(&p.matrix));
                let ccx = cx.after(&p.cx);
                r = draw_char(mv, pix, p.id, ct, ccx, depth + 1);
                if r.is_err() {
                    break;
                }
            }
            r
        }
    };
    mv.chars.insert(id, ch);
    r
}

#[derive(Clone, Copy)]
struct Edge {
    from: (i32, i32),
    ctrl: Option<(i32, i32)>,
    to: (i32, i32),
}

impl Edge {
    fn reversed(&self) -> Edge {
        Edge {
            from: self.to,
            ctrl: self.ctrl,
            to: self.from,
        }
    }
}

/// One style layer's edges: per fill style (1-based in the file) and per line style.
struct Layer {
    fills: Vec<Vec<Edge>>,
    lines: Vec<Vec<Edge>>,
}

impl Layer {
    fn new(nf: usize, nl: usize) -> Layer {
        Layer {
            fills: vec![Vec::new(); nf],
            lines: vec![Vec::new(); nl],
        }
    }
}

fn draw_shape(
    mv: &mut Movie<'_>,
    pix: &mut Pixmap,
    s: &ShapeDef,
    t: Transform,
    cx: &Cx,
) -> Result<(), RenderError> {
    mv.shapes_drawn += 1;
    if mv.shapes_drawn > MAX_SHAPES_DRAWN {
        return Err(RenderError::Limit("SWF draws over 20,000 shapes".into()));
    }
    let mut fills: &[FillStyle] = &s.fills;
    let mut lines: &[LineStyle] = &s.lines;
    let mut layer = Layer::new(fills.len(), lines.len());
    let (mut x, mut y) = (0i32, 0i32);
    let (mut f0, mut f1, mut ln) = (0usize, 0usize, 0usize);
    for rec in &s.records {
        let edge = match rec {
            ShapeRecord::StyleChange(sc) => {
                if let Some(ns) = &sc.new_styles {
                    paint_layer(mv, pix, &layer, fills, lines, t, cx)?;
                    fills = &ns.fill_styles;
                    lines = &ns.line_styles;
                    layer = Layer::new(fills.len(), lines.len());
                    (f0, f1, ln) = (0, 0, 0);
                }
                if let Some(p) = &sc.move_to {
                    x = p.x.get();
                    y = p.y.get();
                }
                if let Some(v) = sc.fill_style_0 {
                    f0 = v as usize;
                }
                if let Some(v) = sc.fill_style_1 {
                    f1 = v as usize;
                }
                if let Some(v) = sc.line_style {
                    ln = v as usize;
                }
                continue;
            }
            ShapeRecord::StraightEdge { delta } => {
                let to = (
                    x.wrapping_add(delta.dx.get()),
                    y.wrapping_add(delta.dy.get()),
                );
                Edge {
                    from: (x, y),
                    ctrl: None,
                    to,
                }
            }
            ShapeRecord::CurvedEdge {
                control_delta,
                anchor_delta,
            } => {
                let c = (
                    x.wrapping_add(control_delta.dx.get()),
                    y.wrapping_add(control_delta.dy.get()),
                );
                let to = (
                    c.0.wrapping_add(anchor_delta.dx.get()),
                    c.1.wrapping_add(anchor_delta.dy.get()),
                );
                Edge {
                    from: (x, y),
                    ctrl: Some(c),
                    to,
                }
            }
        };
        mv.edges += 1;
        if mv.edges > MAX_EDGES {
            return Err(RenderError::Limit("SWF over 2M edges".into()));
        }
        (x, y) = edge.to;
        if f1 > 0 && f1 <= layer.fills.len() {
            layer.fills[f1 - 1].push(edge);
        }
        if f0 > 0 && f0 <= layer.fills.len() {
            layer.fills[f0 - 1].push(edge.reversed());
        }
        if ln > 0 && ln <= layer.lines.len() {
            layer.lines[ln - 1].push(edge);
        }
    }
    paint_layer(mv, pix, &layer, fills, lines, t, cx)
}

/// What filling (`half_w` 0) or stroking `edges` under `t` costs on a `w` x `h` pixmap, in
/// pixels: the device-space bounding box of the edges clipped to the pixmap (the spans the
/// rasterizer may blend; for a stroke at most its length times its width), plus the clipped
/// rows each edge spans (the edge stepping). Non-finite geometry costs infinity.
fn paint_cost(edges: &[Edge], t: Transform, half_w: f32, w: f64, h: f64) -> f64 {
    let map = |p: (i32, i32)| {
        let (x, y) = pt(p);
        (
            f64::from(t.sx * x + t.kx * y + t.tx),
            f64::from(t.ky * x + t.sy * y + t.ty),
        )
    };
    let hw = f64::from(half_w);
    let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    let (mut rows, mut band) = (0.0f64, 0.0f64);
    for e in edges {
        let a = map(e.from);
        let b = map(e.to);
        let c = e.ctrl.map(map).unwrap_or(a);
        let ex0 = a.0.min(b.0).min(c.0) - hw;
        let ex1 = a.0.max(b.0).max(c.0) + hw;
        let ey0 = a.1.min(b.1).min(c.1) - hw;
        let ey1 = a.1.max(b.1).max(c.1) + hw;
        if !(ex0.is_finite() && ex1.is_finite() && ey0.is_finite() && ey1.is_finite()) {
            return f64::INFINITY;
        }
        (x0, y0, x1, y1) = (x0.min(ex0), y0.min(ey0), x1.max(ex1), y1.max(ey1));
        rows += (ey1.min(h) - ey0.max(0.0)).max(0.0) + 1.0;
        band += ((ex1 - ex0).hypot(ey1 - ey0) + 1.0) * (2.0 * hw + 1.0);
    }
    let area = (x1.min(w) - x0.max(0.0)).max(0.0) * (y1.min(h) - y0.max(0.0)).max(0.0);
    let spans = if half_w > 0.0 { area.min(band) } else { area };
    spans + rows
}

/// Spend the paint cost of one fill or stroke; a limit error when the frame's budget is gone.
fn spend(mv: &mut Movie<'_>, cost: f64) -> Result<(), RenderError> {
    mv.cost += cost;
    if mv.cost.is_nan() || mv.cost > mv.budget {
        return Err(RenderError::Limit(
            "SWF frame 1 paints over its pixel budget".into(),
        ));
    }
    Ok(())
}

fn pt(p: (i32, i32)) -> (f32, f32) {
    (p.0 as f32, p.1 as f32)
}

/// Closed loops from a fill style's directed edges (joined end-to-start, twip-exact).
fn fill_path(edges: &[Edge]) -> Option<tiny_skia::Path> {
    if edges.is_empty() {
        return None;
    }
    let mut starts: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
    for (i, e) in edges.iter().enumerate().rev() {
        starts.entry(e.from).or_default().push(i);
    }
    let mut used = vec![false; edges.len()];
    let mut pb = PathBuilder::new();
    for first in 0..edges.len() {
        if used[first] {
            continue;
        }
        let origin = edges[first].from;
        let (ox, oy) = pt(origin);
        pb.move_to(ox, oy);
        let mut cur = first;
        loop {
            used[cur] = true;
            let e = edges[cur];
            let (tx, ty) = pt(e.to);
            match e.ctrl {
                Some(c) => {
                    let (cx, cy) = pt(c);
                    pb.quad_to(cx, cy, tx, ty);
                }
                None => pb.line_to(tx, ty),
            }
            if e.to == origin {
                break;
            }
            let next = starts.get_mut(&e.to).and_then(|v| {
                while let Some(i) = v.pop() {
                    if !used[i] {
                        return Some(i);
                    }
                }
                None
            });
            match next {
                Some(n) => cur = n,
                None => break,
            }
        }
        pb.close();
    }
    pb.finish()
}

/// A stroke path: consecutive edges continue the current sub-path.
fn line_path(edges: &[Edge]) -> Option<tiny_skia::Path> {
    let mut pb = PathBuilder::new();
    let mut pen: Option<(i32, i32)> = None;
    for e in edges {
        if pen != Some(e.from) {
            let (x, y) = pt(e.from);
            pb.move_to(x, y);
        }
        let (tx, ty) = pt(e.to);
        match e.ctrl {
            Some(c) => {
                let (cx, cy) = pt(c);
                pb.quad_to(cx, cy, tx, ty);
            }
            None => pb.line_to(tx, ty),
        }
        pen = Some(e.to);
    }
    pb.finish()
}

fn spread(s: GradientSpread) -> SpreadMode {
    match s {
        GradientSpread::Pad => SpreadMode::Pad,
        GradientSpread::Reflect => SpreadMode::Reflect,
        GradientSpread::Repeat => SpreadMode::Repeat,
    }
}

fn stops(g: &Gradient, cx: &Cx) -> Vec<GradientStop> {
    g.records
        .iter()
        .map(|r| GradientStop::new(r.ratio as f32 / 255.0, cx.apply(&r.color)))
        .collect()
}

fn shader<'p>(mv: &'p Movie<'_>, fill: &FillStyle, cx: &Cx) -> Option<Shader<'p>> {
    const G: f32 = 16_384.0;
    match fill {
        FillStyle::Color(c) => Some(Shader::SolidColor(cx.apply(c))),
        FillStyle::LinearGradient(g) => {
            if g.records.len() <= 1 {
                return g
                    .records
                    .first()
                    .map(|r| Shader::SolidColor(cx.apply(&r.color)));
            }
            let st = stops(g, cx);
            tiny_skia::LinearGradient::new(
                Point::from_xy(-G, 0.0),
                Point::from_xy(G, 0.0),
                st,
                spread(g.spread),
                xf(&g.matrix),
            )
        }
        FillStyle::RadialGradient(g) | FillStyle::FocalGradient { gradient: g, .. } => {
            let focal = match fill {
                FillStyle::FocalGradient { focal_point, .. } => {
                    focal_point.to_f32().clamp(-0.98, 0.98)
                }
                _ => 0.0,
            };
            if g.records.len() <= 1 {
                return g
                    .records
                    .first()
                    .map(|r| Shader::SolidColor(cx.apply(&r.color)));
            }
            let st = stops(g, cx);
            tiny_skia::RadialGradient::new(
                Point::from_xy(focal * G, 0.0),
                0.0,
                Point::from_xy(0.0, 0.0),
                G,
                st,
                spread(g.spread),
                xf(&g.matrix),
            )
        }
        FillStyle::Bitmap {
            id,
            matrix,
            is_smoothed,
            is_repeating,
        } => {
            let p = mv.decoded.get(id)?.as_ref()?;
            Some(tiny_skia::Pattern::new(
                p.as_ref(),
                if *is_repeating {
                    SpreadMode::Repeat
                } else {
                    SpreadMode::Pad
                },
                if *is_smoothed {
                    FilterQuality::Bilinear
                } else {
                    FilterQuality::Nearest
                },
                cx.mul[3].clamp(0.0, 1.0),
                xf(matrix),
            ))
        }
    }
}

fn paint_layer(
    mv: &mut Movie<'_>,
    pix: &mut Pixmap,
    layer: &Layer,
    fills: &[FillStyle],
    lines: &[LineStyle],
    t: Transform,
    cx: &Cx,
) -> Result<(), RenderError> {
    let (pw, ph) = (f64::from(pix.width()), f64::from(pix.height()));
    // The whole layer's cost first: nothing is painted when it does not fit.
    let scale = (t.sx * t.sy - t.kx * t.ky).abs().sqrt();
    let mut cost = 0.0;
    for edges in layer.fills.iter().filter(|e| !e.is_empty()) {
        cost += paint_cost(edges, t, 0.0, pw, ph);
    }
    for (i, edges) in layer.lines.iter().enumerate() {
        if !edges.is_empty() {
            // half the stroke width in device pixels (a hairline is one pixel wide)
            let hw = (lines[i].width().get() as f32 * scale / 2.0).max(0.5);
            cost += paint_cost(edges, t, hw, pw, ph);
        }
    }
    spend(mv, cost)?;
    // Decode the bitmaps this layer uses first (the shader borrows them).
    for f in fills.iter().chain(lines.iter().map(|l| l.fill_style())) {
        if let FillStyle::Bitmap { id, .. } = f {
            ensure_bitmap(mv, *id);
        }
    }
    let mv: &Movie<'_> = mv;
    for (i, edges) in layer.fills.iter().enumerate() {
        let Some(path) = fill_path(edges) else {
            continue;
        };
        let Some(sh) = shader(mv, &fills[i], cx) else {
            continue;
        };
        let paint = Paint {
            shader: sh,
            anti_alias: true,
            ..Paint::default()
        };
        pix.fill_path(&path, &paint, FillRule::EvenOdd, t, None);
    }
    for (i, edges) in layer.lines.iter().enumerate() {
        let Some(path) = line_path(edges) else {
            continue;
        };
        let ls = &lines[i];
        let Some(sh) = shader(mv, ls.fill_style(), cx) else {
            continue;
        };
        let wt = ls.width().get() as f32;
        // Under one output pixel: a hairline (as Flash draws thin lines).
        let width = if wt * scale < 1.0 { 0.0 } else { wt };
        let stroke = Stroke {
            width,
            line_cap: tiny_skia::LineCap::Round,
            line_join: tiny_skia::LineJoin::Round,
            ..Stroke::default()
        };
        let paint = Paint {
            shader: sh,
            anti_alias: true,
            ..Paint::default()
        };
        pix.stroke_path(&path, &paint, &stroke, t, None);
    }
    Ok(())
}

/// JPEG data with Flash's erroneous `FF D9 FF D8` marker pair removed.
fn strip_bad_header(d: &[u8]) -> Vec<u8> {
    if let Some(i) = d.windows(4).position(|w| w == [0xFF, 0xD9, 0xFF, 0xD8]) {
        let mut v = d[..i].to_vec();
        v.extend_from_slice(&d[i + 4..]);
        v
    } else {
        d.to_vec()
    }
}

/// DefineBits data glued to the JPEGTables (tables without EOI + image without SOI).
fn glue_jpeg(tables: Option<&[u8]>, data: &[u8]) -> Vec<u8> {
    let data = strip_bad_header(data);
    match tables {
        Some(t) if t.len() > 4 => {
            let t = strip_bad_header(t);
            let mut v = t[..t.len().saturating_sub(2)].to_vec();
            v.extend_from_slice(data.get(2..).unwrap_or(&[]));
            v
        }
        _ => data,
    }
}

fn inflate_exact(data: &[u8], n: u64) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    flate2::read::ZlibDecoder::new(data)
        .take(n)
        .read_to_end(&mut out)
        .ok()?;
    (out.len() as u64 == n).then_some(out)
}

fn ensure_bitmap(mv: &mut Movie<'_>, id: CharacterId) {
    if mv.decoded.contains_key(&id) {
        return;
    }
    let p = mv
        .bitmaps
        .get(&id)
        .and_then(|src| decode_bitmap(src, mv.version, mv.bitmap_pixels));
    if let Some(p) = &p {
        mv.bitmap_pixels += p.width() as u64 * p.height() as u64;
    }
    mv.decoded.insert(id, p);
}

fn premultiplied(w: u32, h: u32, mut rgba: Vec<u8>) -> Option<Pixmap> {
    for p in rgba.chunks_exact_mut(4) {
        let a = p[3] as u32;
        for c in p.iter_mut().take(3) {
            *c = ((*c as u32 * a + 127) / 255) as u8;
        }
    }
    Pixmap::from_vec(rgba, tiny_skia::IntSize::from_wh(w, h)?)
}

fn decode_bitmap(src: &BitmapSrc<'_>, _version: u8, used: u64) -> Option<Pixmap> {
    let room = MAX_TOTAL_BITMAP_PIXELS
        .saturating_sub(used)
        .min(MAX_BITMAP_PIXELS);
    match src {
        BitmapSrc::Jpeg(d) => {
            let r = crate::image2d::decode_rgba(d, "", room).ok()?;
            premultiplied(r.width, r.height, r.rgba)
        }
        BitmapSrc::Jpeg3 { data, alpha } => {
            let mut r = crate::image2d::decode_rgba(&strip_bad_header(data), "", room).ok()?;
            let n = r.width as u64 * r.height as u64;
            if let Some(a) = inflate_exact(alpha, n) {
                for (p, a) in r.rgba.chunks_exact_mut(4).zip(a) {
                    p[3] = a;
                }
            }
            premultiplied(r.width, r.height, r.rgba)
        }
        BitmapSrc::Lossless(l) => {
            let (w, h) = (l.width as u32, l.height as u32);
            let px = w as u64 * h as u64;
            if px == 0 || px > room {
                return None;
            }
            let v2 = l.version >= 2;
            let mut rgba = vec![0u8; (px * 4) as usize];
            match l.format {
                ::swf::BitmapFormat::ColorMap8 { num_colors } => {
                    let entries = num_colors as usize + 1;
                    let es = if v2 { 4 } else { 3 };
                    let pitch = (w as usize + 3) & !3;
                    let raw = inflate_exact(&l.data, (entries * es + pitch * h as usize) as u64)?;
                    let (table, idx) = raw.split_at(entries * es);
                    for y in 0..h as usize {
                        for x in 0..w as usize {
                            let i = idx[y * pitch + x] as usize;
                            let o = (y * w as usize + x) * 4;
                            if i < entries {
                                let e = &table[i * es..i * es + es];
                                let a = if v2 { e[3] } else { 255 };
                                // Lossless2 colour maps are premultiplied: keep c <= a.
                                rgba[o] = e[0].min(a);
                                rgba[o + 1] = e[1].min(a);
                                rgba[o + 2] = e[2].min(a);
                                rgba[o + 3] = a;
                            }
                        }
                    }
                    let size = tiny_skia::IntSize::from_wh(w, h)?;
                    return if v2 {
                        Pixmap::from_vec(rgba, size)
                    } else {
                        premultiplied(w, h, rgba)
                    };
                }
                ::swf::BitmapFormat::Rgb15 => {
                    let pitch = (w as usize * 2 + 3) & !3;
                    let raw = inflate_exact(&l.data, (pitch * h as usize) as u64)?;
                    for y in 0..h as usize {
                        for x in 0..w as usize {
                            let v = u16::from_be_bytes([
                                raw[y * pitch + 2 * x],
                                raw[y * pitch + 2 * x + 1],
                            ]);
                            let c5 = |s: u16| (((v >> s) & 0x1f) as u32 * 255 / 31) as u8;
                            let o = (y * w as usize + x) * 4;
                            rgba[o..o + 4].copy_from_slice(&[c5(10), c5(5), c5(0), 255]);
                        }
                    }
                }
                ::swf::BitmapFormat::Rgb32 => {
                    let raw = inflate_exact(&l.data, px * 4)?;
                    for (o, p) in rgba.chunks_exact_mut(4).zip(raw.chunks_exact(4)) {
                        // ARGB; Lossless2 is premultiplied, Lossless has no alpha.
                        let a = if v2 { p[0] } else { 255 };
                        o.copy_from_slice(&[p[1].min(a), p[2].min(a), p[3].min(a), a]);
                    }
                    let size = tiny_skia::IntSize::from_wh(w, h)?;
                    return if v2 {
                        Pixmap::from_vec(rgba, size)
                    } else {
                        premultiplied(w, h, rgba)
                    };
                }
            }
            premultiplied(w, h, rgba)
        }
    }
}
