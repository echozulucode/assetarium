//! RGBA8 image, straight (not premultiplied) alpha, sRGB, and the shared CPU rasterizer (S2 A').
#![allow(clippy::needless_range_loop)]

use crate::RenderError;
use std::sync::{Arc, OnceLock};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Raster {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Raster {
    pub fn new(width: u32, height: u32) -> Raster {
        Raster {
            width,
            height,
            rgba: vec![0; (width as usize) * (height as usize) * 4],
        }
    }

    /// Fraction of pixels with alpha > 0 (S2 coverage rule).
    pub fn coverage(&self) -> f32 {
        let n = self.rgba.len() / 4;
        if n == 0 {
            return 0.0;
        }
        let lit = self.rgba.chunks_exact(4).filter(|p| p[3] > 0).count();
        lit as f32 / n as f32
    }
}

// ======================================================================================
// CPU rasterizer (spike S2 A', ported). Shared by glTF and OBJ loaders in `model.rs`.
// ======================================================================================

pub(crate) type V3 = [f32; 3];
pub(crate) type M4 = [[f32; 4]; 4]; // column-major: m[col][row]

const FOV_DEG: f32 = 30.0;
const PITCH_DEG: f32 = 30.0;
const MARGIN: f32 = 0.08;
const AMBIENT: f32 = 0.35;
const LIGHT: [f32; 3] = [-0.4, 0.8, 0.45];
/// Yaw of the first render and of the retry when coverage is too low.
pub(crate) const YAW_FIRST: f32 = 45.0;
pub(crate) const YAW_RETRY: f32 = 225.0;
/// Below this fraction of lit pixels a second render from the opposite side is tried.
pub(crate) const MIN_COVERAGE: f32 = 0.03;

pub(crate) fn mat_mul(a: &M4, b: &M4) -> M4 {
    let mut r = [[0.0; 4]; 4];
    for c in 0..4 {
        for rw in 0..4 {
            let mut s = 0.0;
            for k in 0..4 {
                s += a[k][rw] * b[c][k];
            }
            r[c][rw] = s;
        }
    }
    r
}

pub(crate) fn ident() -> M4 {
    let mut m = [[0.0; 4]; 4];
    for (i, col) in m.iter_mut().enumerate() {
        col[i] = 1.0;
    }
    m
}

pub(crate) fn xform_pt(m: &M4, p: V3) -> V3 {
    [
        m[0][0] * p[0] + m[1][0] * p[1] + m[2][0] * p[2] + m[3][0],
        m[0][1] * p[0] + m[1][1] * p[1] + m[2][1] * p[2] + m[3][1],
        m[0][2] * p[0] + m[1][2] * p[1] + m[2][2] * p[2] + m[3][2],
    ]
}

pub(crate) fn det3(m: &M4) -> f32 {
    let a = [
        [m[0][0], m[1][0], m[2][0]],
        [m[0][1], m[1][1], m[2][1]],
        [m[0][2], m[1][2], m[2][2]],
    ];
    a[0][0] * (a[1][1] * a[2][2] - a[1][2] * a[2][1])
        - a[0][1] * (a[1][0] * a[2][2] - a[1][2] * a[2][0])
        + a[0][2] * (a[1][0] * a[2][1] - a[1][1] * a[2][0])
}

/// Inverse-transpose of the upper 3x3, applied to normals.
pub(crate) fn normal_matrix(m: &M4) -> [[f32; 3]; 3] {
    let a = [
        [m[0][0], m[1][0], m[2][0]],
        [m[0][1], m[1][1], m[2][1]],
        [m[0][2], m[1][2], m[2][2]],
    ];
    let d = det3(m);
    let id = if d.abs() < 1e-20 { 0.0 } else { 1.0 / d };
    let mut r = [[0.0; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            let (i1, i2) = ((i + 1) % 3, (i + 2) % 3);
            let (j1, j2) = ((j + 1) % 3, (j + 2) % 3);
            r[i][j] = (a[i1][j1] * a[i2][j2] - a[i1][j2] * a[i2][j1]) * id;
        }
    }
    r
}

pub(crate) fn norm3(v: V3) -> V3 {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if l > 1e-20 {
        [v[0] / l, v[1] / l, v[2] / l]
    } else {
        [0.0, 1.0, 0.0]
    }
}
fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

// ---------- scene
pub(crate) type TexTransform = ([f32; 2], f32, [f32; 2], usize);

pub(crate) struct TexRef {
    pub img: usize,
    pub nearest: bool,
    pub wrap_s: u8,
    pub wrap_t: u8,
    pub tt: Option<TexTransform>,
    pub tex_coord: usize,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum AlphaMode {
    Opaque,
    Mask,
    Blend,
}

pub(crate) struct Mat {
    pub base: [f32; 4],
    pub tex: Option<TexRef>,
    pub double: bool,
    pub alpha: AlphaMode,
    pub cutoff: f32,
    pub unlit: bool,
}

impl Mat {
    pub fn plain(base: [f32; 4], double: bool) -> Mat {
        Mat {
            base,
            tex: None,
            double,
            alpha: AlphaMode::Opaque,
            cutoff: 0.5,
            unlit: false,
        }
    }
}

pub(crate) struct Prim {
    pub pos: Vec<V3>,
    pub nrm: Option<Vec<V3>>,
    pub uv: [Option<Vec<[f32; 2]>>; 2],
    pub col: Option<Vec<[f32; 4]>>,
    pub idx: Vec<u32>,
    pub mat: usize,
    pub flip: bool,
}

/// A decoded texture (None = failed or skipped: the material renders untextured).
pub(crate) struct Img {
    pub w: usize,
    pub h: usize,
    pub rgba: Vec<u8>,
}

#[derive(Default)]
pub(crate) struct Scene {
    pub prims: Vec<Prim>,
    pub mats: Vec<Mat>,
    pub imgs: Vec<Option<Arc<Img>>>,
    pub tris: usize,
}

fn aabb(sc: &Scene) -> Result<(V3, V3), String> {
    let mut mn = [f32::INFINITY; 3];
    let mut mx = [f32::NEG_INFINITY; 3];
    for p in &sc.prims {
        for v in &p.pos {
            for k in 0..3 {
                if !v[k].is_finite() {
                    return Err("non-finite position".into());
                }
                mn[k] = mn[k].min(v[k]);
                mx[k] = mx[k].max(v[k]);
            }
        }
    }
    Ok((mn, mx))
}

// ---------- decoded textures (FE-8 H3)

/// Decoded texture pixels one model render may hold, in all (192 MB as RGBA8: three 4096 x 4096
/// textures). Distinct contents only: the same bytes are decoded once per render.
pub(crate) const TEXTURE_BUDGET_PIXELS: u64 = 48 * 1024 * 1024;
/// Pixels one model render may decode, in all, before any reduction (bounds the decode time:
/// ~90 ms per 4000 x 4000 PNG measured, so about 0.75 s).
pub(crate) const TEXTURE_DECODE_PIXELS: u64 = 128 * 1024 * 1024;
/// A texture never keeps more than 16 texels per output sample (4 per side), and never fewer
/// than this cap allows (so textures up to 2048 x 2048 are always kept whole).
const MIN_TEXTURE_CAP: u64 = 4 * 1024 * 1024;
/// Largest reduction per side; a texture that would need more is left out (colour only).
const MAX_REDUCE: u32 = 16;

/// The decoded textures of one model render (FE-8 H3): a total pixel budget for what is kept and
/// one for what is decoded, one decode per distinct content (BLAKE3 of the encoded bytes), and a
/// reduction (a power-of-two box filter after the decode) when a texture is larger than the
/// output can use or than the budget has room for. Textures within both are decoded exactly as
/// before, so normal models keep their pixels. The dimensions are read from the header first, so
/// a texture with no room left is never decoded.
pub(crate) struct TexBudget {
    left: u64,
    decode_left: u64,
    cap: u64,
    max_pixels: u64,
    seen: std::collections::HashMap<[u8; 32], Result<Arc<Img>, RenderError>>,
    /// Decodes saved by an earlier equal content.
    pub reused: usize,
    /// Textures reduced to fit.
    pub reduced: usize,
    /// Textures left out (no room).
    pub refused: usize,
}

impl TexBudget {
    /// For a render at `size` px with supersampling `ss`; `max_pixels` is the per-image decode
    /// limit (`ModelOptions::max_texture_pixels`).
    pub(crate) fn new(size: u32, ss: u32, max_pixels: u64) -> TexBudget {
        let n = size.max(1) as u64 * ss.clamp(1, 4) as u64;
        TexBudget {
            left: TEXTURE_BUDGET_PIXELS,
            decode_left: TEXTURE_DECODE_PIXELS,
            cap: n.saturating_mul(n).saturating_mul(16).max(MIN_TEXTURE_CAP),
            max_pixels,
            seen: std::collections::HashMap::new(),
            reused: 0,
            reduced: 0,
            refused: 0,
        }
    }

    /// `bytes` as a texture: `full` decodes them at full size (the caller's decoder).
    pub(crate) fn decode(
        &mut self,
        bytes: &[u8],
        full: impl FnOnce(&[u8]) -> Result<Arc<Img>, RenderError>,
    ) -> Result<Arc<Img>, RenderError> {
        let key = *asset_core::types::BlobHash::of(bytes).as_bytes();
        if let Some(r) = self.seen.get(&key) {
            self.reused += 1;
            return r.clone();
        }
        let r = self.decode_new(bytes, full);
        self.seen.insert(key, r.clone());
        r
    }

    fn decode_new(
        &mut self,
        bytes: &[u8],
        full: impl FnOnce(&[u8]) -> Result<Arc<Img>, RenderError>,
    ) -> Result<Arc<Img>, RenderError> {
        let (w, h) = match crate::image2d::dimensions(bytes, self.max_pixels) {
            Ok(d) => d,
            // the full decode reports the same failure as before
            Err(_) => return full(bytes),
        };
        let px = w as u64 * h as u64;
        if px == 0 || px > self.max_pixels {
            return full(bytes);
        }
        if px > self.decode_left {
            self.refused += 1;
            return Err(RenderError::Limit("texture decode budget".into()));
        }
        let room = self.cap.min(self.left);
        let mut f = 1u32;
        while w.div_ceil(f) as u64 * h.div_ceil(f) as u64 > room {
            if f >= MAX_REDUCE {
                self.refused += 1;
                return Err(RenderError::Limit("texture budget".into()));
            }
            f *= 2;
        }
        self.decode_left -= px;
        let img = full(bytes)?;
        let img = if f > 1 {
            self.reduced += 1;
            Arc::new(reduce(&img, f))
        } else {
            img
        };
        self.left = self.left.saturating_sub((img.w * img.h) as u64);
        Ok(img)
    }
}

/// `img` reduced `f` times per side (the last row and column average what they cover):
/// a box filter on the RGBA8 values, rounded.
fn reduce(img: &Img, f: u32) -> Img {
    let f = f as usize;
    let (w, h) = (img.w.div_ceil(f), img.h.div_ceil(f));
    let mut rgba = vec![0u8; w * h * 4];
    for y in 0..h {
        let (y0, y1) = (y * f, ((y + 1) * f).min(img.h));
        for x in 0..w {
            let (x0, x1) = (x * f, ((x + 1) * f).min(img.w));
            let mut acc = [0u32; 4];
            for yy in y0..y1 {
                let row = &img.rgba[(yy * img.w + x0) * 4..(yy * img.w + x1) * 4];
                for p in row.chunks_exact(4) {
                    for k in 0..4 {
                        acc[k] += p[k] as u32;
                    }
                }
            }
            let cnt = ((y1 - y0) * (x1 - x0)) as u32;
            for k in 0..4 {
                rgba[(y * w + x) * 4 + k] = ((acc[k] + cnt / 2) / cnt) as u8;
            }
        }
    }
    Img { w, h, rgba }
}

// ---------- camera
struct Cam {
    eye: V3,
    right: V3,
    up: V3,
    fwd: V3,
    f: f32,
    near: f32,
}

/// Camera fitted to the projected vertices (S2 "fit-verts"): centre the screen-space bounds, then
/// pull back until every vertex is inside the margin.
fn make_camera(mn: V3, mx: V3, sc: &Scene, yaw_deg: f32) -> Result<Cam, RenderError> {
    let mut c = [
        (mn[0] + mx[0]) / 2.0,
        (mn[1] + mx[1]) / 2.0,
        (mn[2] + mx[2]) / 2.0,
    ];
    let (yaw, pitch) = (yaw_deg.to_radians(), PITCH_DEG.to_radians());
    let dir = [
        yaw.sin() * pitch.cos(),
        pitch.sin(),
        yaw.cos() * pitch.cos(),
    ]; // centre -> eye
    let fwd = [-dir[0], -dir[1], -dir[2]];
    let right = norm3(cross(fwd, [0.0, 1.0, 0.0]));
    let up = cross(right, fwd);
    let th = (FOV_DEG.to_radians() / 2.0).tan();
    // Pull-back distance that fits every vertex inside the margin for a given centre.
    let fit_dist = |c: V3| -> f32 {
        let mut d = 0.0f32;
        for p in sc.prims.iter().flat_map(|p| p.pos.iter()) {
            let r = sub(*p, c);
            let (x, y, z) = (dot(r, right), dot(r, up), -dot(r, fwd)); // z toward camera
            d = d.max(z + (1.0 + MARGIN) * x.abs().max(y.abs()) / th);
        }
        d
    };
    // Centre the orthographic bounds first, then iterate on the perspective bounds so the lit
    // pixels sit in the middle of the frame (near vertices project larger than far ones).
    for iter in 0..5 {
        let d = if iter == 0 { 0.0 } else { fit_dist(c) };
        let (mut a0, mut a1, mut b0, mut b1) = (
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::INFINITY,
            f32::NEG_INFINITY,
        );
        for p in sc.prims.iter().flat_map(|p| p.pos.iter()) {
            let r = sub(*p, c);
            let (mut x, mut y) = (dot(r, right), dot(r, up));
            if iter > 0 {
                let depth = d + dot(r, fwd); // distance in front of the camera
                if depth <= d * 0.01 {
                    continue;
                }
                x = x * d / depth;
                y = y * d / depth;
            }
            a0 = a0.min(x);
            a1 = a1.max(x);
            b0 = b0.min(y);
            b1 = b1.max(y);
        }
        if !(a0.is_finite() && b0.is_finite()) {
            break;
        }
        let (sx, sy) = ((a0 + a1) / 2.0, (b0 + b1) / 2.0);
        for k in 0..3 {
            c[k] += right[k] * sx + up[k] * sy;
        }
    }
    let d_need = fit_dist(c);
    let rad =
        0.5 * ((mx[0] - mn[0]).powi(2) + (mx[1] - mn[1]).powi(2) + (mx[2] - mn[2]).powi(2)).sqrt();
    if !d_need.is_finite() || d_need <= 0.0 || rad <= 0.0 {
        return Err(RenderError::Empty);
    }
    let eye = [
        c[0] + dir[0] * d_need,
        c[1] + dir[1] * d_need,
        c[2] + dir[2] * d_need,
    ];
    let near = (d_need - rad * 1.2).max(d_need * 0.01).max(1e-4);
    Ok(Cam {
        eye,
        right,
        up,
        fwd,
        f: 1.0 / th,
        near,
    })
}

// ---------- colour
struct Luts {
    to_lin: [f32; 256],
    to_srgb: Vec<u8>,
}
const SRGB_N: usize = 8192;
fn luts() -> &'static Luts {
    static L: OnceLock<Luts> = OnceLock::new();
    L.get_or_init(|| {
        let mut to_lin = [0.0; 256];
        for (i, v) in to_lin.iter_mut().enumerate() {
            let c = i as f32 / 255.0;
            *v = if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            };
        }
        let mut to_srgb = vec![0u8; SRGB_N + 1];
        for (i, v) in to_srgb.iter_mut().enumerate() {
            let l = i as f32 / SRGB_N as f32;
            let s = if l <= 0.0031308 {
                l * 12.92
            } else {
                1.055 * l.powf(1.0 / 2.4) - 0.055
            };
            *v = (s * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
        }
        Luts { to_lin, to_srgb }
    })
}
fn enc(l: &Luts, v: f32) -> u8 {
    l.to_srgb[((v.clamp(0.0, 1.0)) * SRGB_N as f32 + 0.5) as usize]
}

fn wrap(i: i64, n: i64, mode: u8) -> usize {
    match mode {
        0 => i.clamp(0, n - 1) as usize,
        1 => {
            let p = 2 * n;
            let m = i.rem_euclid(p);
            (if m >= n { p - 1 - m } else { m }) as usize
        }
        _ => i.rem_euclid(n) as usize,
    }
}

fn sample_tex(img: &Img, t: &TexRef, u: f32, v: f32, lut: &Luts) -> [f32; 4] {
    let (w, h) = (img.w as i64, img.h as i64);
    let fetch = |x: i64, y: i64| -> [f32; 4] {
        let o = (wrap(y, h, t.wrap_t) * img.w + wrap(x, w, t.wrap_s)) * 4;
        [
            lut.to_lin[img.rgba[o] as usize],
            lut.to_lin[img.rgba[o + 1] as usize],
            lut.to_lin[img.rgba[o + 2] as usize],
            img.rgba[o + 3] as f32 / 255.0,
        ]
    };
    let (fx, fy) = (u * w as f32, v * h as f32);
    if !fx.is_finite() || !fy.is_finite() {
        return [1.0; 4];
    }
    if t.nearest {
        return fetch(fx.floor() as i64, fy.floor() as i64);
    }
    let (x0, y0) = ((fx - 0.5).floor(), (fy - 0.5).floor());
    let (ax, ay) = (fx - 0.5 - x0, fy - 0.5 - y0);
    let (x0, y0) = (x0 as i64, y0 as i64);
    if x0 >= 0 && y0 >= 0 && x0 + 1 < w && y0 + 1 < h {
        // Interior: no wrapping, direct indexing (the common case, ~3x faster).
        let o00 = (y0 as usize * img.w + x0 as usize) * 4;
        let o10 = o00 + img.w * 4;
        let px = &img.rgba;
        let (wa, wb, wc, wd) = (
            (1.0 - ax) * (1.0 - ay),
            ax * (1.0 - ay),
            (1.0 - ax) * ay,
            ax * ay,
        );
        let mut o = [0.0f32; 4];
        for k in 0..3 {
            o[k] = lut.to_lin[px[o00 + k] as usize] * wa
                + lut.to_lin[px[o00 + 4 + k] as usize] * wb
                + lut.to_lin[px[o10 + k] as usize] * wc
                + lut.to_lin[px[o10 + 4 + k] as usize] * wd;
        }
        o[3] = (px[o00 + 3] as f32 * wa
            + px[o00 + 7] as f32 * wb
            + px[o10 + 3] as f32 * wc
            + px[o10 + 7] as f32 * wd)
            * (1.0 / 255.0);
        return o;
    }
    let (a, b, c, d) = (
        fetch(x0, y0),
        fetch(x0 + 1, y0),
        fetch(x0, y0 + 1),
        fetch(x0 + 1, y0 + 1),
    );
    let mut o = [0.0; 4];
    for k in 0..4 {
        o[k] = (a[k] * (1.0 - ax) + b[k] * ax) * (1.0 - ay) + (c[k] * (1.0 - ax) + d[k] * ax) * ay;
    }
    o
}

// ---------- rasterizer
struct Fb {
    n: usize,
    depth: Vec<f32>,
    rgba: Vec<f32>, // premultiplied linear
}

struct Pv {
    sx: f32,
    sy: f32,
    iw: f32,
}

fn project(cam: &Cam, v: V3, n: usize) -> Option<Pv> {
    let r = sub(v, cam.eye);
    let (x, y, z) = (dot(r, cam.right), dot(r, cam.up), dot(r, cam.fwd));
    if z <= cam.near * 0.5 {
        return None;
    }
    let iw = 1.0 / z;
    Some(Pv {
        sx: (x * cam.f * iw * 0.5 + 0.5) * n as f32,
        sy: (0.5 - y * cam.f * iw * 0.5) * n as f32,
        iw,
    })
}

/// Fill budget of one model render (FE-8 H2), in samples: the clipped screen-space bounding box
/// of every triangle that reaches the sample loop is charged before the loop runs, and the first
/// render and the coverage retry share it. A triangle cap does not bound time (100k triangles
/// that each cover the frame are 100k frames of work), and every model format (glTF, OBJ, 3DS,
/// STL, FBX) draws through this one loop. Past the budget the render stops with
/// [`RenderError::Limit`]: no partial image, which would be cached as the model's thumbnail.
///
/// One number for every size: the bar (2 s) does not scale with the output, and small renders
/// of dense models cost more per output sample (every triangle costs at least one sample).
/// Measured (2 cores, shared, load ~4.5): ~7 ns per fully shaded sample, ~2.7 ns per sample
/// that fails the depth test, so 64 Mi samples is under 0.5 s of shading. The normal-model
/// corpus of `tests/wp77_fe8.rs` needs ~3-9 samples per output sample (1.2M samples for a
/// 1M-triangle grid at 64 px); 20 nested double-sided boxes need ~30, which passes at thumbnail
/// sizes and exceeds the budget at 2048 x 2048 samples (the FBX 1024 and 2048 views).
pub(crate) const FILL_BUDGET: u64 = 64 * 1024 * 1024;

fn fill_limit() -> RenderError {
    RenderError::Limit("fill budget".into())
}

/// Render the scene once from `yaw_deg`, charging every triangle's clipped bounding box to
/// `fill` (samples left); past it, [`RenderError::Limit`].
pub(crate) fn render_scene(
    sc: &Scene,
    size: u32,
    ss: u32,
    textures: bool,
    yaw_deg: f32,
    fill: &mut u64,
) -> Result<Raster, RenderError> {
    let (mn, mx) = aabb(sc).map_err(RenderError::Malformed)?;
    let cam = make_camera(mn, mx, sc, yaw_deg)?;
    let lut = luts();
    let out_px = size.max(1) as usize;
    let ss = ss.clamp(1, 4) as usize;
    let n = out_px * ss;
    let mut fb = Fb {
        n,
        depth: vec![0.0; n * n],
        rgba: vec![0.0; n * n * 4],
    };
    let l = norm3(LIGHT);
    let mut blend_tris: Vec<(f32, usize, usize)> = vec![];
    for pass in 0..2 {
        for (pi, p) in sc.prims.iter().enumerate() {
            let m = &sc.mats[p.mat];
            if (m.alpha == AlphaMode::Blend) != (pass == 1) {
                continue;
            }
            let proj: Vec<Option<Pv>> = p.pos.iter().map(|v| project(&cam, *v, n)).collect();
            for t in 0..p.idx.len() / 3 {
                let (i0, i1, i2) = (
                    p.idx[3 * t] as usize,
                    p.idx[3 * t + 1] as usize,
                    p.idx[3 * t + 2] as usize,
                );
                let (a, b, c) = match (&proj[i0], &proj[i1], &proj[i2]) {
                    (Some(a), Some(b), Some(c)) => (a, b, c),
                    _ => continue,
                };
                if pass == 1 {
                    let z = 1.0 / a.iw + 1.0 / b.iw + 1.0 / c.iw;
                    blend_tris.push((z, pi, t));
                    continue;
                }
                raster_tri(
                    &mut fb,
                    sc,
                    p,
                    m,
                    (i0, i1, i2),
                    (a, b, c),
                    textures,
                    lut,
                    l,
                    false,
                    fill,
                )?;
            }
        }
        if pass == 1 {
            blend_tris.sort_by(|x, y| y.0.total_cmp(&x.0).then(x.1.cmp(&y.1)).then(x.2.cmp(&y.2)));
            for &(_, pi, t) in &blend_tris {
                let p = &sc.prims[pi];
                let m = &sc.mats[p.mat];
                let ids = (
                    p.idx[3 * t] as usize,
                    p.idx[3 * t + 1] as usize,
                    p.idx[3 * t + 2] as usize,
                );
                let (Some(a), Some(b), Some(c)) = (
                    project(&cam, p.pos[ids.0], n),
                    project(&cam, p.pos[ids.1], n),
                    project(&cam, p.pos[ids.2], n),
                ) else {
                    continue;
                };
                raster_tri(
                    &mut fb,
                    sc,
                    p,
                    m,
                    ids,
                    (&a, &b, &c),
                    textures,
                    lut,
                    l,
                    true,
                    fill,
                )?;
            }
        }
    }
    // resolve (box filter over ss x ss, alpha-weighted colour)
    let mut out = Raster::new(out_px as u32, out_px as u32);
    for y in 0..out_px {
        for x in 0..out_px {
            let (mut r, mut g, mut b, mut a) = (0.0f32, 0.0, 0.0, 0.0);
            for sy in 0..ss {
                for sx in 0..ss {
                    let i = ((y * ss + sy) * n + x * ss + sx) * 4;
                    r += fb.rgba[i];
                    g += fb.rgba[i + 1];
                    b += fb.rgba[i + 2];
                    a += fb.rgba[i + 3];
                }
            }
            if a > 0.0 {
                let o4 = (y * out_px + x) * 4;
                out.rgba[o4] = enc(lut, r / a);
                out.rgba[o4 + 1] = enc(lut, g / a);
                out.rgba[o4 + 2] = enc(lut, b / a);
                out.rgba[o4 + 3] = ((a / (ss * ss) as f32) * 255.0 + 0.5).min(255.0) as u8;
            }
        }
    }
    Ok(out)
}

/// First render from yaw 45; when coverage is < 3 % render from yaw 225 and keep the better one.
/// Nothing visible from either side is [`RenderError::Empty`].
pub(crate) fn render_best(
    sc: &Scene,
    size: u32,
    ss: u32,
    textures: bool,
) -> Result<Raster, RenderError> {
    if sc.tris == 0 {
        return Err(RenderError::Empty);
    }
    let mut fill = FILL_BUDGET;
    let first = render_scene(sc, size, ss, textures, YAW_FIRST, &mut fill)?;
    let best = if first.coverage() < MIN_COVERAGE {
        let second = render_scene(sc, size, ss, textures, YAW_RETRY, &mut fill)?;
        if second.coverage() > first.coverage() {
            second
        } else {
            first
        }
    } else {
        first
    };
    if best.coverage() <= 0.0 {
        return Err(RenderError::Empty);
    }
    Ok(best)
}

#[allow(clippy::too_many_arguments)]
fn raster_tri(
    fb: &mut Fb,
    sc: &Scene,
    p: &Prim,
    m: &Mat,
    ids: (usize, usize, usize),
    pv: (&Pv, &Pv, &Pv),
    textures: bool,
    lut: &Luts,
    l: V3,
    blend: bool,
    fill: &mut u64,
) -> Result<(), RenderError> {
    let (a, b, c) = pv;
    let n = fb.n;
    let area = (b.sx - a.sx) * (c.sy - a.sy) - (c.sx - a.sx) * (b.sy - a.sy);
    if !area.is_finite() || area.abs() < 1e-12 {
        return Ok(());
    }
    // y-down screen space: CCW (front) in glTF appears with area < 0
    let front = (area < 0.0) != p.flip;
    if !front && !m.double {
        return Ok(());
    }
    let minx = a.sx.min(b.sx).min(c.sx).floor().max(0.0) as usize;
    let maxx = (a.sx.max(b.sx).max(c.sx).ceil().min(n as f32)) as usize;
    let miny = a.sy.min(b.sy).min(c.sy).floor().max(0.0) as usize;
    let maxy = (a.sy.max(b.sy).max(c.sy).ceil().min(n as f32)) as usize;
    // The samples the loops below visit (FE-8 H2), charged before any is visited.
    let cost = (maxx.saturating_sub(minx) as u64) * (maxy.saturating_sub(miny) as u64);
    *fill = fill.checked_sub(cost).ok_or_else(fill_limit)?;
    let inv_area = 1.0 / area;
    let (i0, i1, i2) = ids;
    let flat = if p.nrm.is_none() {
        let e1 = sub(p.pos[i1], p.pos[i0]);
        let e2 = sub(p.pos[i2], p.pos[i0]);
        Some(norm3(cross(e1, e2)))
    } else {
        None
    };
    let tex = if textures { m.tex.as_ref() } else { None };
    // Texture transform: sin/cos once per triangle; identity transforms are dropped.
    let tt = tex.and_then(|t| t.tt).and_then(|(off, rot, sc2, _)| {
        if off == [0.0; 2] && rot == 0.0 && sc2 == [1.0; 2] {
            None
        } else {
            let (sn, cs) = rot.sin_cos();
            Some((off, sn, cs, sc2))
        }
    });
    let tex_img = tex.and_then(|t| sc.imgs.get(t.img).and_then(|i| i.as_deref()));
    for y in miny..maxy {
        let py = y as f32 + 0.5;
        for x in minx..maxx {
            let px = x as f32 + 0.5;
            let w0 = ((b.sx - px) * (c.sy - py) - (c.sx - px) * (b.sy - py)) * inv_area;
            let w1 = ((c.sx - px) * (a.sy - py) - (a.sx - px) * (c.sy - py)) * inv_area;
            let w2 = 1.0 - w0 - w1;
            if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                continue;
            }
            let iw = w0 * a.iw + w1 * b.iw + w2 * c.iw;
            let di = y * n + x;
            if iw <= fb.depth[di] {
                continue;
            }
            let inv_iw = 1.0 / iw;
            let (q0, q1, q2) = (w0 * a.iw * inv_iw, w1 * b.iw * inv_iw, w2 * c.iw * inv_iw);
            let mut base = m.base;
            if let Some(cols) = &p.col {
                for k in 0..4 {
                    base[k] *= q0 * cols[i0][k] + q1 * cols[i1][k] + q2 * cols[i2][k];
                }
            }
            if let (Some(t), Some(img)) = (tex, tex_img) {
                let set = t.tt.map(|x| x.3).unwrap_or(t.tex_coord).min(1);
                if let Some(uvs) = p.uv[set].as_ref().or(p.uv[0].as_ref()) {
                    let u = q0 * uvs[i0][0] + q1 * uvs[i1][0] + q2 * uvs[i2][0];
                    let v = q0 * uvs[i0][1] + q1 * uvs[i1][1] + q2 * uvs[i2][1];
                    let (u, v) = match tt {
                        Some((off, sn, cs, sc2)) => (
                            off[0] + cs * sc2[0] * u + sn * sc2[1] * v,
                            off[1] - sn * sc2[0] * u + cs * sc2[1] * v,
                        ),
                        None => (u, v),
                    };
                    let tx = sample_tex(img, t, u, v, lut);
                    for k in 0..4 {
                        base[k] *= tx[k];
                    }
                }
            }
            let alpha = match m.alpha {
                AlphaMode::Opaque => 1.0,
                _ => base[3],
            };
            if m.alpha == AlphaMode::Mask && alpha < m.cutoff {
                continue;
            }
            let shade = if m.unlit {
                1.0
            } else {
                let mut nn = match (&p.nrm, flat) {
                    (Some(ns), _) => norm3([
                        q0 * ns[i0][0] + q1 * ns[i1][0] + q2 * ns[i2][0],
                        q0 * ns[i0][1] + q1 * ns[i1][1] + q2 * ns[i2][1],
                        q0 * ns[i0][2] + q1 * ns[i1][2] + q2 * ns[i2][2],
                    ]),
                    (None, Some(f)) => f,
                    _ => [0.0, 1.0, 0.0],
                };
                if !front {
                    nn = [-nn[0], -nn[1], -nn[2]];
                }
                AMBIENT + (1.0 - AMBIENT) * dot(nn, l).max(0.0)
            };
            let (r, g, bb) = (base[0] * shade, base[1] * shade, base[2] * shade);
            let ci = di * 4;
            if blend {
                let ia = 1.0 - alpha;
                fb.rgba[ci] = r * alpha + fb.rgba[ci] * ia;
                fb.rgba[ci + 1] = g * alpha + fb.rgba[ci + 1] * ia;
                fb.rgba[ci + 2] = bb * alpha + fb.rgba[ci + 2] * ia;
                fb.rgba[ci + 3] = alpha + fb.rgba[ci + 3] * ia;
            } else {
                fb.depth[di] = iw;
                fb.rgba[ci] = r;
                fb.rgba[ci + 1] = g;
                fb.rgba[ci + 2] = bb;
                fb.rgba[ci + 3] = 1.0;
            }
        }
    }
    Ok(())
}

// ======================================================================================
// 2D drawing helpers shared by placeholders, glyphs and sheets.
// ======================================================================================

/// Source-over blend of a straight-alpha colour onto a straight-alpha pixel.
pub(crate) fn blend_px(dst: &mut [u8], src: [u8; 4]) {
    let sa = src[3] as u32;
    if sa == 0 {
        return;
    }
    let da = dst[3] as u32;
    if sa == 255 || da == 0 {
        dst.copy_from_slice(&src);
        return;
    }
    // out_a = sa + da*(255-sa)/255
    let oa = sa * 255 + da * (255 - sa);
    for k in 0..3 {
        let c = (src[k] as u32 * sa * 255 + dst[k] as u32 * da * (255 - sa) + oa / 2) / oa;
        dst[k] = c.min(255) as u8;
    }
    dst[3] = ((oa + 127) / 255).min(255) as u8;
}

impl Raster {
    /// Fill an axis-aligned rectangle (clipped) with source-over blending.
    pub(crate) fn fill_rect(&mut self, x: i32, y: i32, w: i32, h: i32, rgba: [u8; 4]) {
        let x0 = x.max(0);
        let y0 = y.max(0);
        let x1 = (x + w).min(self.width as i32);
        let y1 = (y + h).min(self.height as i32);
        for yy in y0..y1 {
            for xx in x0..x1 {
                let o = (yy as usize * self.width as usize + xx as usize) * 4;
                blend_px(&mut self.rgba[o..o + 4], rgba);
            }
        }
    }

    pub(crate) fn put(&mut self, x: i32, y: i32, rgba: [u8; 4]) {
        if x >= 0 && y >= 0 && (x as u32) < self.width && (y as u32) < self.height {
            let o = (y as usize * self.width as usize + x as usize) * 4;
            blend_px(&mut self.rgba[o..o + 4], rgba);
        }
    }
}
