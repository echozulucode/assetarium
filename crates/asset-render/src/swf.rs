//! SWF frames (contract v5 §19.25.3, §19.26.5). Owner: WP-72A, WP-76A2 (analyzer-engineer).
//!
//! Shapes (edge lists rebuilt into closed paths; solid, linear and radial gradient fills; bitmap
//! fills; strokes), sprites on their own looping timelines (nested <= 8), morph shapes at their
//! placement's ratio. Text, buttons and ActionScript are skipped.
//!
//! Frame k is drawn through the display list: the top-level tags are replayed up to the k-th
//! `ShowFrame` (PlaceObject 1-3 place, replace and modify; RemoveObject 1-2 remove), keeping the
//! definitions met on the way. A sprite placed at its parent's local frame p shows its local frame
//! `((q - p) mod n_s) + 1` when the parent is at q. Frame 1 is the WP-72 thumbnail, pixel for
//! pixel. Per frame request: <= 200,000 top-level tags replayed and <= 2,000,000 sprite steps. Uses the `swf` crate (write `::swf::...`: this module shares its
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
//! 64 Mpx in all, stage <= 16,384 px a side; `ZWS` (LZMA) is decoded with an output cap (see
//! `asset-analyze` `parse/swfraw.rs`).

use std::collections::{BTreeMap, HashMap};
use std::io::Read;
use std::rc::Rc;

use ::swf::{
    CharacterId, ColorTransform, FillStyle, Fixed16, Fixed8, Gradient, GradientSpread, LineStyle,
    Matrix, PlaceObjectAction, ShapeRecord, Tag, Twips,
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
/// Sprite operations and frames replayed (and sprite tags read) per frame request (§19.26.5).
const MAX_SPRITE_STEPS: u64 = 2_000_000;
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

/// One instance on a display list (§19.26.5).
#[derive(Clone)]
struct Placement {
    id: CharacterId,
    matrix: Matrix,
    cx: Cx,
    clip: bool,
    visible: bool,
    /// Morph ratio (0 = start shape, 65535 = end shape).
    ratio: u16,
    /// The frame of its timeline at which it was placed or replaced (a sprite starts there).
    placed_at: u32,
}

#[derive(Clone, Copy)]
enum Action {
    Place(CharacterId),
    Replace(CharacterId),
    Modify,
}

/// A PlaceObject (1-3) or RemoveObject (1-2) tag, parsed once.
#[derive(Clone)]
enum Op {
    Place {
        depth: u16,
        action: Action,
        matrix: Option<Matrix>,
        cx: Option<Cx>,
        ratio: Option<u16>,
        clip: bool,
        visible: Option<bool>,
    },
    Remove(u16),
}

/// A shape ready to draw: style layers, each with its styles and records.
struct ShapeDef {
    fills: Vec<FillStyle>,
    lines: Vec<LineStyle>,
    records: Vec<ShapeRecord>,
}

/// A morph shape: its start and end shapes (fill and line styles pair one to one).
struct MorphDef {
    start: ShapeDef,
    end: ShapeDef,
}

/// A sprite's timeline: its display-list operations and where each frame ends in them
/// (`frame_ends.len()` = n_s >= 1).
struct SpriteDef {
    ops: Vec<Op>,
    frame_ends: Vec<usize>,
}

enum Char {
    Shape(ShapeDef),
    Morph(Box<MorphDef>),
    Sprite(SpriteDef),
}

/// A bitmap tag kept undecoded until a fill uses it.
enum BitmapSrc<'a> {
    Jpeg(Vec<u8>),
    Jpeg3 { data: &'a [u8], alpha: &'a [u8] },
    Lossless(::swf::DefineBitsLossless<'a>),
}

type DisplayList = BTreeMap<u16, Placement>;

struct Movie<'a> {
    version: u8,
    /// The frame being drawn (1-based), for messages.
    frame: u32,
    chars: HashMap<CharacterId, Rc<Char>>,
    /// Sprite display lists by (sprite, local frame), built once per frame request.
    lists: HashMap<(CharacterId, u32), Rc<DisplayList>>,
    /// Sprite steps spent (operations and frames replayed), at most [`MAX_SPRITE_STEPS`].
    steps: u64,
    /// The characters being drawn (a sprite never draws itself again inside itself).
    active: Vec<CharacterId>,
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

/// A display-list operation from a PlaceObject/RemoveObject tag (`None` for anything else).
fn parse_op(full: &[u8], version: u8) -> Option<Op> {
    match read_tag(full, version)? {
        Tag::PlaceObject(p) => {
            let action = match p.action {
                PlaceObjectAction::Place(id) => Action::Place(id),
                PlaceObjectAction::Replace(id) => Action::Replace(id),
                PlaceObjectAction::Modify => Action::Modify,
                PlaceObjectAction::None => return None,
            };
            Some(Op::Place {
                depth: p.depth,
                action,
                matrix: p.matrix,
                cx: p.color_transform.as_ref().map(Cx::from),
                ratio: p.ratio,
                clip: p.clip_depth.is_some(),
                visible: p.is_visible,
            })
        }
        Tag::RemoveObject(r) => Some(Op::Remove(r.depth)),
        _ => None,
    }
}

/// Apply an operation to a display list whose timeline is at frame `now` (§19.26.5): `Place`
/// makes a new instance placed now; `Replace` changes the character, keeps what is not given
/// and restarts a sprite; `Modify` updates the given fields; `Remove` empties the depth.
fn apply_op(list: &mut DisplayList, op: &Op, now: u32) {
    match op {
        Op::Remove(depth) => {
            list.remove(depth);
        }
        Op::Place {
            depth,
            action,
            matrix,
            cx,
            ratio,
            clip,
            visible,
        } => {
            let prev = list.get(depth).cloned();
            let (id, base, restart) = match *action {
                Action::Place(id) => (id, None, true),
                Action::Replace(id) => (id, prev, true),
                Action::Modify => match prev {
                    Some(p) => (p.id, Some(p), false),
                    None => return,
                },
            };
            let mut pl = base.unwrap_or(Placement {
                id,
                matrix: Matrix::IDENTITY,
                cx: Cx::ID,
                clip: false,
                visible: true,
                ratio: 0,
                placed_at: now,
            });
            pl.id = id;
            if restart {
                pl.placed_at = now;
            }
            if let Some(m) = matrix {
                pl.matrix = *m;
            }
            if let Some(c) = cx {
                pl.cx = *c;
            }
            if let Some(r) = ratio {
                pl.ratio = *r;
            }
            if *clip {
                pl.clip = true;
            }
            if let Some(v) = visible {
                pl.visible = *v;
            }
            list.insert(*depth, pl);
        }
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

fn open_err(e: String) -> RenderError {
    if e.starts_with("limit:") {
        RenderError::Limit(format!("SWF {e}"))
    } else if e.starts_with("unsupported:") {
        RenderError::Unsupported(format!("SWF {e}"))
    } else {
        RenderError::Malformed(format!("SWF {e}"))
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

/// The frames sampled for the scrubber out of `n` (§19.26.5): `1..=n` when n <= 120, else 120
/// evenly spaced frames, first 1 and last n.
pub fn sample_frames(n: u32) -> Vec<u32> {
    swfraw::sample_frames(n)
}

/// An SWF inflated once (FE-8 M1): the decode (zlib, or LZMA for `ZWS`, the costly part: about
/// 50 ns per literal-heavy byte with lzma-rs) and the frame count, reusable for the timeline and
/// any number of frame renders. A caller that renders several frames of one blob (the scrubber,
/// WP-77C) keeps one of these instead of handing the bytes to [`render_swf_frame`] each time.
/// The pixels and errors are those of [`timeline`] and [`render_swf_frame`] on the same bytes
/// (they are built on it). `Send + Sync`: share it behind an `Arc`.
pub struct DecodedSwf {
    buf: ::swf::SwfBuf,
    frames: u32,
}

impl std::fmt::Debug for DecodedSwf {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DecodedSwf")
            .field("frames", &self.frames)
            .field("bytes", &self.buf.data.len())
            .finish()
    }
}

impl DecodedSwf {
    /// Inflate `bytes` (the §19.25.2 / §19.26.4 caps apply) and count the frames.
    pub fn decode(bytes: &[u8]) -> Result<DecodedSwf, RenderError> {
        let r = std::panic::catch_unwind(|| {
            let buf = swfraw::open(bytes).map_err(open_err)?;
            let frames = swfraw::frame_count(&buf.data);
            Ok(DecodedSwf { buf, frames })
        });
        r.unwrap_or_else(|_| {
            Err(RenderError::Malformed(
                "renderer panicked on this file".into(),
            ))
        })
    }

    /// The timeline (§19.26.5), as [`timeline`].
    pub fn timeline(&self) -> Timeline {
        Timeline {
            frames: self.frames,
            frame_rate: swfraw::frame_rate(self.buf.header.frame_rate().to_f32()),
            sample: swfraw::sample_frames(self.frames),
        }
    }

    /// Frame `frame` (1-based) with the longest side `max_side`, as [`render_swf_frame`].
    pub fn render_frame(&self, frame: u32, max_side: u32) -> Result<Raster, RenderError> {
        guarded(|| {
            if frame == 0 {
                return Err(RenderError::Malformed("SWF frames start at 1".into()));
            }
            if frame > 1 && frame > self.frames {
                return Err(RenderError::Malformed(format!(
                    "SWF frame {frame} is past the last frame {}",
                    self.frames
                )));
            }
            render_buf(&self.buf, frame, max_side)
        })
    }

    /// Bytes held (the inflated tag data), for a cache's weight.
    pub fn heap_bytes(&self) -> usize {
        self.buf.data.capacity()
    }
}

/// The timeline of an SWF (§19.26.5).
pub fn timeline(bytes: &[u8]) -> Result<Timeline, RenderError> {
    DecodedSwf::decode(bytes).map(|d| d.timeline())
}

/// Draw frame `frame` (1-based, 1 <= frame <= N) through the display list with the longest side
/// `max_side` (§19.26.5). `render_swf(bytes, max_side)` becomes `render_swf_frame(bytes, 1,
/// max_side)`, with pixels equal to the WP-72 renderer's. Decodes `bytes` on every call: see
/// [`DecodedSwf`] to decode once.
pub fn render_swf_frame(bytes: &[u8], frame: u32, max_side: u32) -> Result<Raster, RenderError> {
    if frame == 0 {
        return Err(RenderError::Malformed("SWF frames start at 1".into()));
    }
    DecodedSwf::decode(bytes)?.render_frame(frame, max_side)
}

/// Draw frame 1 (up to the first ShowFrame) with the longest side `max_side` (§19.25.3).
pub fn render_swf(bytes: &[u8], max_side: u32) -> Result<Raster, RenderError> {
    render_swf_frame(bytes, 1, max_side)
}

/// A DefineSprite body's timeline (control tags of every frame), or a limit.
fn sprite_def(body: &[u8], version: u8, steps: &mut u64) -> Result<SpriteDef, RenderError> {
    let mut def = SpriteDef {
        ops: Vec::new(),
        frame_ends: Vec::new(),
    };
    let mut p = 4usize;
    while p < body.len() {
        let Some((c, h2, b2)) = swfraw::tag_header(&body[p..]) else {
            break;
        };
        if h2 + b2 > body.len() - p {
            break;
        }
        *steps += 1;
        if *steps > MAX_SPRITE_STEPS {
            return Err(RenderError::Limit("SWF sprite steps".into()));
        }
        let f = &body[p..p + h2 + b2];
        p += h2 + b2;
        match c {
            swfraw::TAG_END => break,
            swfraw::TAG_SHOW_FRAME => {
                def.frame_ends.push(def.ops.len());
                if def.frame_ends.len() >= swfraw::MAX_FRAMES as usize {
                    break;
                }
            }
            4 | 5 | 26 | 28 | 70 => {
                if let Some(op) = parse_op(f, version) {
                    def.ops.push(op);
                }
            }
            _ => {}
        }
    }
    if def.frame_ends.is_empty() {
        // No ShowFrame: every tag is frame 1.
        def.frame_ends.push(def.ops.len());
    }
    Ok(def)
}

fn render_buf(buf: &::swf::SwfBuf, frame: u32, max_side: u32) -> Result<Raster, RenderError> {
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
        frame,
        chars: HashMap::new(),
        lists: HashMap::new(),
        steps: 0,
        active: Vec::new(),
        bitmaps: HashMap::new(),
        decoded: HashMap::new(),
        bitmap_pixels: 0,
        jpeg_tables: None,
        shapes_drawn: 0,
        edges: 0,
        cost: 0.0,
        budget: 0.0,
    };
    let mut stage = DisplayList::new();
    let mut problem: Option<RenderError> = None;
    // Top-level tags up to the `frame`-th ShowFrame. Definitions met on the way are kept; sprite
    // timelines are read when their DefineSprite is met.
    let data: &[u8] = &buf.data;
    let mut pos = 0usize;
    let mut tags = 0u64;
    let mut now = 1u32;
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
            swfraw::TAG_END => break,
            swfraw::TAG_SHOW_FRAME => {
                if now >= frame {
                    break;
                }
                now += 1;
            }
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
                let def = sprite_def(body, version, &mut mv.steps)?;
                mv.chars.insert(id, Rc::new(Char::Sprite(def)));
            }
            2 | 22 | 32 | 83 => {
                if let Some(Tag::DefineShape(s)) = read_tag(full, version) {
                    let s = *s;
                    mv.chars.insert(
                        s.id,
                        Rc::new(Char::Shape(ShapeDef {
                            fills: s.styles.fill_styles,
                            lines: s.styles.line_styles,
                            records: s.shape,
                        })),
                    );
                }
            }
            46 | 84 => {
                if let Some(Tag::DefineMorphShape(m)) = read_tag(full, version) {
                    let m = *m;
                    mv.chars.insert(
                        m.id,
                        Rc::new(Char::Morph(Box::new(MorphDef {
                            start: ShapeDef {
                                fills: m.start.fill_styles,
                                lines: m.start.line_styles,
                                records: m.start.shape,
                            },
                            end: ShapeDef {
                                fills: m.end.fill_styles,
                                lines: m.end.line_styles,
                                records: m.end.shape,
                            },
                        }))),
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
                if let Some(op) = parse_op(full, version) {
                    apply_op(&mut stage, &op, now);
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
        draw_char(&mut mv, &mut pix, p, now, t, p.cx, 0)?;
    }
    if mv.shapes_drawn == 0 {
        return Err(problem.unwrap_or(RenderError::Empty));
    }
    Ok(crate::vector::from_pixmap(&pix))
}

/// The display list of sprite `id` at its local frame `f` (1..=n_s), replayed from frame 1 and
/// kept for this frame request.
fn sprite_list(
    mv: &mut Movie<'_>,
    id: CharacterId,
    def: &SpriteDef,
    f: u32,
) -> Result<Rc<DisplayList>, RenderError> {
    if let Some(l) = mv.lists.get(&(id, f)) {
        return Ok(l.clone());
    }
    let mut list = DisplayList::new();
    let mut from = 0usize;
    for (i, &end) in def.frame_ends.iter().take(f as usize).enumerate() {
        mv.steps += 1 + (end - from) as u64;
        if mv.steps > MAX_SPRITE_STEPS {
            return Err(RenderError::Limit("SWF sprite steps".into()));
        }
        for op in &def.ops[from..end] {
            apply_op(&mut list, op, i as u32 + 1);
        }
        from = end;
    }
    let list = Rc::new(list);
    mv.lists.insert((id, f), list.clone());
    Ok(list)
}

/// Draw the instance `p` of a timeline that is at its local frame `q`.
fn draw_char(
    mv: &mut Movie<'_>,
    pix: &mut Pixmap,
    p: &Placement,
    q: u32,
    t: Transform,
    cx: Cx,
    depth: usize,
) -> Result<(), RenderError> {
    let id = p.id;
    // A character never draws itself inside itself (the depth bound covers the rest).
    if depth > MAX_DISPLAY_DEPTH || mv.active.contains(&id) {
        return Ok(());
    }
    let Some(ch) = mv.chars.get(&id).cloned() else {
        return Ok(());
    };
    mv.active.push(id);
    let r = match &*ch {
        Char::Shape(s) => draw_shape(mv, pix, s, t, &cx),
        Char::Morph(m) => {
            if p.ratio == 0 {
                draw_shape(mv, pix, &m.start, t, &cx)
            } else {
                match morph_at(m, p.ratio) {
                    Some(s) => draw_shape(mv, pix, &s, t, &cx),
                    None => draw_shape(mv, pix, &m.start, t, &cx),
                }
            }
        }
        Char::Sprite(def) => {
            // Sprites loop: placed at p, at local frame ((q - p) mod n_s) + 1.
            let n = def.frame_ends.len().max(1) as u32;
            let f = q.saturating_sub(p.placed_at) % n + 1;
            match sprite_list(mv, id, def, f) {
                Ok(list) => {
                    let mut r = Ok(());
                    for c in list.values() {
                        if c.clip || !c.visible {
                            continue;
                        }
                        let ct = t.pre_concat(xf(&c.matrix));
                        let ccx = cx.after(&c.cx);
                        r = draw_char(mv, pix, c, f, ct, ccx, depth + 1);
                        if r.is_err() {
                            break;
                        }
                    }
                    r
                }
                Err(e) => Err(e),
            }
        }
    };
    mv.active.pop();
    r
}

// ------------------------------------------------------------------ morph shapes

fn lerp_i(a: i32, b: i32, t: f64) -> i32 {
    (f64::from(a) + (f64::from(b) - f64::from(a)) * t)
        .round()
        .clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32
}

fn lerp_u8(a: u8, b: u8, t: f64) -> u8 {
    lerp_i(i32::from(a), i32::from(b), t).clamp(0, 255) as u8
}

fn lerp_color(a: &::swf::Color, b: &::swf::Color, t: f64) -> ::swf::Color {
    ::swf::Color {
        r: lerp_u8(a.r, b.r, t),
        g: lerp_u8(a.g, b.g, t),
        b: lerp_u8(a.b, b.b, t),
        a: lerp_u8(a.a, b.a, t),
    }
}

fn lerp_matrix(a: &Matrix, b: &Matrix, t: f64) -> Matrix {
    let f = |x: Fixed16, y: Fixed16| Fixed16::from_bits(lerp_i(x.get(), y.get(), t));
    Matrix {
        a: f(a.a, b.a),
        b: f(a.b, b.b),
        c: f(a.c, b.c),
        d: f(a.d, b.d),
        tx: Twips::new(lerp_i(a.tx.get(), b.tx.get(), t)),
        ty: Twips::new(lerp_i(a.ty.get(), b.ty.get(), t)),
    }
}

fn lerp_gradient(a: &Gradient, b: &Gradient, t: f64) -> Option<Gradient> {
    if a.records.len() != b.records.len() {
        return None;
    }
    Some(Gradient {
        matrix: lerp_matrix(&a.matrix, &b.matrix, t),
        spread: a.spread,
        interpolation: a.interpolation,
        records: a
            .records
            .iter()
            .zip(&b.records)
            .map(|(x, y)| ::swf::GradientRecord {
                ratio: lerp_u8(x.ratio, y.ratio, t),
                color: lerp_color(&x.color, &y.color, t),
            })
            .collect(),
    })
}

fn lerp_fill(a: &FillStyle, b: &FillStyle, t: f64) -> Option<FillStyle> {
    Some(match (a, b) {
        (FillStyle::Color(x), FillStyle::Color(y)) => FillStyle::Color(lerp_color(x, y, t)),
        (FillStyle::LinearGradient(x), FillStyle::LinearGradient(y)) => {
            FillStyle::LinearGradient(lerp_gradient(x, y, t)?)
        }
        (FillStyle::RadialGradient(x), FillStyle::RadialGradient(y)) => {
            FillStyle::RadialGradient(lerp_gradient(x, y, t)?)
        }
        (
            FillStyle::FocalGradient {
                gradient: x,
                focal_point: fx,
            },
            FillStyle::FocalGradient {
                gradient: y,
                focal_point: fy,
            },
        ) => FillStyle::FocalGradient {
            gradient: lerp_gradient(x, y, t)?,
            focal_point: Fixed8::from_bits(
                lerp_i(i32::from(fx.get()), i32::from(fy.get()), t)
                    .clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16,
            ),
        },
        (
            FillStyle::Bitmap {
                id,
                matrix: mx,
                is_smoothed,
                is_repeating,
            },
            FillStyle::Bitmap { matrix: my, .. },
        ) => FillStyle::Bitmap {
            id: *id,
            matrix: lerp_matrix(mx, my, t),
            is_smoothed: *is_smoothed,
            is_repeating: *is_repeating,
        },
        _ => return None,
    })
}

/// The absolute control point (curves) and end point of an edge drawn from `(x, y)`.
type AbsEdge = (Option<(i32, i32)>, (i32, i32));

fn edge_abs(r: &ShapeRecord, x: i32, y: i32) -> Option<AbsEdge> {
    match r {
        ShapeRecord::StraightEdge { delta } => Some((
            None,
            (
                x.wrapping_add(delta.dx.get()),
                y.wrapping_add(delta.dy.get()),
            ),
        )),
        ShapeRecord::CurvedEdge {
            control_delta,
            anchor_delta,
        } => {
            let c = (
                x.wrapping_add(control_delta.dx.get()),
                y.wrapping_add(control_delta.dy.get()),
            );
            let a = (
                c.0.wrapping_add(anchor_delta.dx.get()),
                c.1.wrapping_add(anchor_delta.dy.get()),
            );
            Some((Some(c), a))
        }
        ShapeRecord::StyleChange(_) => None,
    }
}

fn move_only(x: i32, y: i32) -> ShapeRecord {
    ShapeRecord::StyleChange(Box::new(::swf::StyleChangeData {
        move_to: Some(::swf::Point::new(Twips::new(x), Twips::new(y))),
        fill_style_0: None,
        fill_style_1: None,
        line_style: None,
        new_styles: None,
    }))
}

/// The start and end records interpolated (§19.26.5): edges are paired in order, anchors and
/// controls interpolated, a straight edge paired with a curve becomes a curve with its control
/// at its midpoint; the end shape's style changes give its move-to points. `None` when the edges
/// do not pair (different counts).
fn morph_records(s: &[ShapeRecord], e: &[ShapeRecord], t: f64) -> Option<Vec<ShapeRecord>> {
    let mut out = Vec::with_capacity(s.len() + 4);
    let (mut sp, mut ep, mut op) = ((0i32, 0i32), (0i32, 0i32), (0i32, 0i32));
    let lerp2 = |a: (i32, i32), b: (i32, i32)| (lerp_i(a.0, b.0, t), lerp_i(a.1, b.1, t));
    let mut j = 0usize;
    for rec in s {
        if let ShapeRecord::StyleChange(sc) = rec {
            let mut nc = (**sc).clone();
            let mut moved = false;
            if let Some(ShapeRecord::StyleChange(ec)) = e.get(j) {
                j += 1;
                if let Some(m) = &ec.move_to {
                    ep = (m.x.get(), m.y.get());
                    moved = true;
                }
            }
            if let Some(m) = &sc.move_to {
                sp = (m.x.get(), m.y.get());
                moved = true;
            }
            if moved {
                op = lerp2(sp, ep);
                nc.move_to = Some(::swf::Point::new(Twips::new(op.0), Twips::new(op.1)));
            }
            out.push(ShapeRecord::StyleChange(Box::new(nc)));
            continue;
        }
        // End-shape style changes with no start counterpart only move the end pen.
        while let Some(ShapeRecord::StyleChange(ec)) = e.get(j) {
            if let Some(m) = &ec.move_to {
                ep = (m.x.get(), m.y.get());
            }
            j += 1;
        }
        let (sc, sa) = edge_abs(rec, sp.0, sp.1)?;
        let (ec, ea) = edge_abs(e.get(j)?, ep.0, ep.1)?;
        j += 1;
        let from = lerp2(sp, ep);
        if from != op {
            out.push(move_only(from.0, from.1));
        }
        let to = lerp2(sa, ea);
        if sc.is_none() && ec.is_none() {
            out.push(ShapeRecord::StraightEdge {
                delta: ::swf::PointDelta::new(
                    Twips::new(to.0.wrapping_sub(from.0)),
                    Twips::new(to.1.wrapping_sub(from.1)),
                ),
            });
        } else {
            let mid = |a: (i32, i32), b: (i32, i32)| {
                (
                    ((i64::from(a.0) + i64::from(b.0)) / 2) as i32,
                    ((i64::from(a.1) + i64::from(b.1)) / 2) as i32,
                )
            };
            let c0 = sc.unwrap_or_else(|| mid(sp, sa));
            let c1 = ec.unwrap_or_else(|| mid(ep, ea));
            let c = lerp2(c0, c1);
            out.push(ShapeRecord::CurvedEdge {
                control_delta: ::swf::PointDelta::new(
                    Twips::new(c.0.wrapping_sub(from.0)),
                    Twips::new(c.1.wrapping_sub(from.1)),
                ),
                anchor_delta: ::swf::PointDelta::new(
                    Twips::new(to.0.wrapping_sub(c.0)),
                    Twips::new(to.1.wrapping_sub(c.1)),
                ),
            });
        }
        op = to;
        sp = sa;
        ep = ea;
    }
    if e[j.min(e.len())..]
        .iter()
        .any(|r| !matches!(r, ShapeRecord::StyleChange(_)))
    {
        return None;
    }
    Some(out)
}

/// A morph shape at `ratio` (§19.26.5): solid colours, gradient stops and matrices, bitmap
/// matrices, line widths and colours interpolated. `None` (draw the start shape) when the
/// records or styles do not pair.
fn morph_at(m: &MorphDef, ratio: u16) -> Option<ShapeDef> {
    let t = f64::from(ratio) / 65535.0;
    if m.start.fills.len() != m.end.fills.len() || m.start.lines.len() != m.end.lines.len() {
        return None;
    }
    let fills = m
        .start
        .fills
        .iter()
        .zip(&m.end.fills)
        .map(|(a, b)| lerp_fill(a, b, t))
        .collect::<Option<Vec<_>>>()?;
    let lines = m
        .start
        .lines
        .iter()
        .zip(&m.end.lines)
        .map(|(a, b)| {
            let fill = lerp_fill(a.fill_style(), b.fill_style(), t)?;
            let w = Twips::new(lerp_i(a.width().get(), b.width().get(), t));
            Some(a.clone().with_width(w).with_fill_style(fill))
        })
        .collect::<Option<Vec<_>>>()?;
    let records = morph_records(&m.start.records, &m.end.records, t)?;
    Some(ShapeDef {
        fills,
        lines,
        records,
    })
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
        return Err(RenderError::Limit(format!(
            "SWF frame {} paints over its pixel budget",
            mv.frame
        )));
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

/// A solid, pixel-aligned stage background over identical rows has the same
/// result on every row, including for translucent source-over compositing.
/// Use the normal rasterizer for the first row so color rounding stays identical.
fn paint_background(
    pix: &mut Pixmap,
    edges: &[Edge],
    path: &tiny_skia::Path,
    paint: &Paint,
    t: Transform,
) -> bool {
    if edges.len() != 4
        || !matches!(paint.shader, Shader::SolidColor(_))
        || pix.height() < 2
        || t.kx != 0.0
        || t.ky != 0.0
    {
        return false;
    }
    let width = pix.width();
    let mut corners = 0u8;
    for (i, edge) in edges.iter().enumerate() {
        if edge.ctrl.is_some()
            || edge.to != edges[(i + 1) % 4].from
            || (edge.from.0 != edge.to.0 && edge.from.1 != edge.to.1)
        {
            return false;
        }
        let mut p = Point::from_xy(edge.from.0 as f32, edge.from.1 as f32);
        t.map_point(&mut p);
        if (p.x != 0.0 && p.x != width as f32) || (p.y != 0.0 && p.y != pix.height() as f32) {
            return false;
        }
        corners |= 1 << (u8::from(p.x != 0.0) + 2 * u8::from(p.y != 0.0));
    }
    let stride = width as usize * 4;
    let bytes = pix.data_mut();
    if corners != 0b1111 || bytes[stride..] != bytes[..bytes.len() - stride] {
        return false;
    }
    let (first, rest) = bytes.split_at_mut(stride);
    let Some(mut row) = tiny_skia::PixmapMut::from_bytes(first, width, 1) else {
        return false;
    };
    row.fill_path(path, paint, FillRule::EvenOdd, t, None);
    for dest in rest.chunks_exact_mut(stride) {
        dest.copy_from_slice(first);
    }
    true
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
        if !paint_background(pix, edges, &path, &paint, t) {
            pix.fill_path(&path, &paint, FillRule::EvenOdd, t, None);
        }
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

#[cfg(test)]
mod background_tests {
    use super::*;

    fn rectangle() -> [Edge; 4] {
        let points = [(0, 0), (40, 0), (40, 24), (0, 24)];
        std::array::from_fn(|i| Edge {
            from: points[i],
            to: points[(i + 1) % 4],
            ctrl: None,
        })
    }

    #[test]
    fn background_matches_full_raster_after_each_overlay() {
        let edges = rectangle();
        let path = fill_path(&edges).unwrap();
        let mut actual = Pixmap::new(20, 12).unwrap();
        for row in actual.data_mut().chunks_exact_mut(80) {
            row[4..8].copy_from_slice(&[5, 90, 1, 125]);
        }
        let mut reference = actual.clone();
        let mut paint = Paint::default();
        for alpha in [0, 1, 127, 128, 128, 254, 255] {
            paint.set_color_rgba8(253, 20, 170, alpha);
            let t = Transform::from_scale(0.5, 0.5);
            reference.fill_path(&path, &paint, FillRule::EvenOdd, t, None);
            assert!(paint_background(&mut actual, &edges, &path, &paint, t));
            assert_eq!(actual.data(), reference.data());
        }
    }

    #[test]
    fn preserve_nonuniform_or_partial_backgrounds() {
        let mut edges = rectangle();
        let path = fill_path(&edges).unwrap();
        let mut pix = Pixmap::new(40, 24).unwrap();
        let paint = Paint::default();
        let t = Transform::identity();
        assert!(!paint_background(
            &mut pix,
            &edges,
            &path,
            &paint,
            Transform::from_translate(0.5, 0.0)
        ));
        edges[0].ctrl = Some((12, 1));
        assert!(!paint_background(&mut pix, &edges, &path, &paint, t));
        edges[0].ctrl = None;
        pix.data_mut()[163] = 255;
        let original = pix.clone();
        assert!(!paint_background(&mut pix, &edges, &path, &paint, t));
        assert_eq!(pix.data(), original.data());
    }
}
