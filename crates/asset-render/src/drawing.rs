//! DXF drawings (contract v5 §19.25.3). Owner: WP-72A (analyzer-engineer).
//!
//! LINE, LWPOLYLINE (bulges), POLYLINE/VERTEX, CIRCLE, ARC, ELLIPSE, SPLINE (as a polyline),
//! INSERT and 3DFACE wireframe projected to XY; Y flipped, fit from the drawn geometry.
//!
//! Lines are [`line_width`] px wide at the output scale: `max(1, round(max_side / 512))`, so
//! thumbnails up to 512 keep 1 px (anti-aliased, Wu, unchanged) and the 1024 and 2048 views
//! draw 2 and 4 px (an anti-aliased band, contract v5 §19.25.8 item 2). The margin is
//! `max(1, ceil(width / 2))` px; at most 32M pixel steps (times the band height) are drawn per
//! drawing. ACI
//! colours 1-9 are drawn as such (ACI 7, white-or-black, is the default ink); everything else is
//! `#202020`. A binary DXF is drawn like an ASCII one (WP-76A2, contract v5 §19.26.7: its pairs
//! are rendered as text first). The parser is shared with `asset-analyze` (`#[path]`).

use crate::{Raster, RenderError};

#[allow(dead_code)]
#[path = "../../asset-analyze/src/parse/dxf.rs"]
mod dxf_parse;

/// Default ink (`#202020`), also ACI 7.
const INK: [u8; 3] = [0x20, 0x20, 0x20];
const MAX_OUTPUT_SIDE: u32 = 16_384;
/// Pixels stepped over all lines of one drawing (a million short lines stay well under 2 s).
const MAX_PIXEL_STEPS: u64 = 32 * 1024 * 1024;

fn aci(c: u8) -> [u8; 3] {
    match c {
        1 => [255, 0, 0],
        2 => [255, 255, 0],
        3 => [0, 255, 0],
        4 => [0, 255, 255],
        5 => [0, 0, 255],
        6 => [255, 0, 255],
        8 => [128, 128, 128],
        9 => [192, 192, 192],
        _ => INK,
    }
}

/// Draw an ASCII or binary DXF with the longest side `max_side` (§19.25.3, §19.26.7).
pub fn render_dxf(bytes: &[u8], max_side: u32) -> Result<Raster, RenderError> {
    let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let err = |e: String| {
            if e.starts_with("limit:") {
                RenderError::Limit(format!("DXF {e}"))
            } else {
                RenderError::Malformed(format!("DXF {e}"))
            }
        };
        let binary;
        let text;
        let pairs = if bytes.starts_with(dxf_parse::BINARY_SENTINEL) {
            binary = dxf_parse::binary_pairs(bytes).map_err(err)?;
            binary.pairs()
        } else {
            text = String::from_utf8_lossy(bytes);
            dxf_parse::pairs(&text).map_err(err)?
        };
        let d = dxf_parse::structure(&pairs);
        let g = dxf_parse::geometry(&d, true);
        draw(&g, max_side)
    }));
    match run {
        Ok(r) => r,
        Err(_) => Err(RenderError::Malformed(
            "renderer panicked on this file".into(),
        )),
    }
}

/// Line width in output px for a drawing whose longest side is `max_side` (contract v5
/// §19.25.8 item 2): `max(1, round(max_side / 512))`.
pub fn line_width(max_side: u32) -> u32 {
    ((f64::from(max_side) / 512.0).round() as u32).max(1)
}

fn draw(g: &dxf_parse::Geometry, max_side: u32) -> Result<Raster, RenderError> {
    let Some([mn, mx]) = g.bounds else {
        return Err(RenderError::Empty);
    };
    let (w, h) = (mx[0] - mn[0], mx[1] - mn[1]);
    let big = w.max(h);
    if !(big.is_finite() && big > 0.0) {
        return Err(RenderError::Empty);
    }
    let m = max_side.clamp(3, MAX_OUTPUT_SIDE);
    let width = line_width(m);
    // 1 px for thumbnails, as before; half the band for wider lines.
    let margin = width.div_ceil(2).max(1);
    let m = m.max(2 * margin + 1);
    let s = (m - 2 * margin) as f64 / big;
    let ow = ((w * s).round() as u32 + 2 * margin).clamp(3, m);
    let oh = ((h * s).round() as u32 + 2 * margin).clamp(3, m);
    let mut out = Raster::new(ow, oh);
    let off = f64::from(margin);
    let px = |p: [f64; 2]| -> (f64, f64) { (off + (p[0] - mn[0]) * s, off + (mx[1] - p[1]) * s) };
    let line = |out: &mut Raster, a, b, c, budget: &mut u64| {
        if width == 1 {
            line(out, a, b, c, budget)
        } else {
            band(out, a, b, c, f64::from(width), budget)
        }
    };
    let mut budget = MAX_PIXEL_STEPS;
    // In ACI order (deterministic; overlaps of different colours are rare).
    'colours: for colour in 0u8..=9 {
        let c = aci(colour);
        for p in g.paths.iter().filter(|p| p.color == colour) {
            let mut prev = px(p.pts[0]);
            let first = prev;
            let closing = p.closed && p.pts.len() > 2;
            let n = p.pts.len();
            for k in 1..n + usize::from(closing) {
                let cur = if k < n { px(p.pts[k]) } else { first };
                if !line(&mut out, prev, cur, c, &mut budget) {
                    break 'colours;
                }
                prev = cur;
            }
            if n == 1 {
                line(&mut out, prev, prev, c, &mut budget);
            }
        }
    }
    Ok(out)
}

fn plot(r: &mut Raster, x: i64, y: i64, c: [u8; 3], cov: f64) {
    if cov <= 0.0 || x < 0 || y < 0 || x >= r.width as i64 || y >= r.height as i64 {
        return;
    }
    let a = (cov.min(1.0) * 255.0 + 0.5) as u32;
    if a == 0 {
        return;
    }
    let o = ((y as u32 * r.width + x as u32) * 4) as usize;
    let d = &mut r.rgba[o..o + 4];
    let da = d[3] as u32;
    let oa = a * 255 + da * (255 - a);
    for k in 0..3 {
        let v = (c[k] as u32 * a * 255 + d[k] as u32 * da * (255 - a) + oa / 2) / oa;
        d[k] = v.min(255) as u8;
    }
    d[3] = ((oa + 127) / 255).min(255) as u8;
}

/// An anti-aliased line `width` px wide (measured across the line): per major-axis pixel, the
/// pixels of the minor axis are covered by their overlap with a band of `width * sqrt(1 +
/// slope^2)` around the centre line (so diagonals are as wide as axis-parallel lines), clipped
/// to the raster. Budgeted like [`line`], by pixels written. Returns false when the drawing's
/// pixel budget is spent (what was drawn stays).
fn band(
    r: &mut Raster,
    a: (f64, f64),
    b: (f64, f64),
    c: [u8; 3],
    width: f64,
    budget: &mut u64,
) -> bool {
    let (mut x0, mut y0, mut x1, mut y1) = (a.0, a.1, b.0, b.1);
    let steep = (y1 - y0).abs() > (x1 - x0).abs();
    if steep {
        std::mem::swap(&mut x0, &mut y0);
        std::mem::swap(&mut x1, &mut y1);
    }
    if x0 > x1 {
        std::mem::swap(&mut x0, &mut x1);
        std::mem::swap(&mut y0, &mut y1);
    }
    let limit = if steep { r.height } else { r.width } as f64;
    let (dx, dy) = (x1 - x0, y1 - y0);
    let grad = if dx.abs() < 1e-12 { 0.0 } else { dy / dx };
    let half = width * (1.0 + grad * grad).sqrt() / 2.0;
    // The band reaches half a width past each end (square caps), so joints have no gaps.
    let cap = width / 2.0;
    let xs = (x0 - cap).max(-1.0);
    let xe = (x1 + cap).min(limit + 1.0);
    if xe < xs {
        return true;
    }
    let rows = half.mul_add(2.0, 2.0).ceil() as u64;
    let steps = ((xe.floor() - xs.floor()) as u64 + 1).saturating_mul(rows);
    if steps > *budget {
        *budget = 0;
        return false;
    }
    *budget -= steps;
    let mut put = |x: i64, y: i64, cov: f64| {
        if steep {
            plot(r, y, x, c, cov)
        } else {
            plot(r, x, y, c, cov)
        }
    };
    let mut x = xs.floor() as i64;
    let end = xe.floor() as i64;
    while x <= end {
        let t = x as f64 + 0.5;
        // The centre line's minor coordinate here (held at the end values on the caps).
        let yc = y0 + grad * (t.clamp(x0, x1) - x0);
        let span = (t + 0.5).min(x1 + cap) - (t - 0.5).max(x0 - cap);
        let w = span.clamp(0.0, 1.0);
        let (lo, hi) = (yc - half, yc + half);
        let mut yi = lo.floor() as i64;
        while (yi as f64) < hi {
            let cov = (hi.min(yi as f64 + 1.0) - lo.max(yi as f64)).clamp(0.0, 1.0);
            put(x, yi, cov * w);
            yi += 1;
        }
        x += 1;
    }
    true
}

/// An anti-aliased 1 px line (Wu), clipped to the raster. Returns false when the drawing's
/// pixel budget is spent (what was drawn stays).
fn line(r: &mut Raster, a: (f64, f64), b: (f64, f64), c: [u8; 3], budget: &mut u64) -> bool {
    let (mut x0, mut y0, mut x1, mut y1) = (a.0, a.1, b.0, b.1);
    let steep = (y1 - y0).abs() > (x1 - x0).abs();
    if steep {
        std::mem::swap(&mut x0, &mut y0);
        std::mem::swap(&mut x1, &mut y1);
    }
    if x0 > x1 {
        std::mem::swap(&mut x0, &mut x1);
        std::mem::swap(&mut y0, &mut y1);
    }
    // Clip the major axis to the raster.
    let limit = if steep { r.height } else { r.width } as f64;
    let (dx, dy) = (x1 - x0, y1 - y0);
    let grad = if dx.abs() < 1e-12 { 0.0 } else { dy / dx };
    let xs = x0.max(-1.0);
    let xe = x1.min(limit + 1.0);
    if xe < xs {
        return true;
    }
    let steps = (xe.floor() - xs.floor()) as u64 + 1;
    if steps > *budget {
        *budget = 0;
        return false;
    }
    *budget -= steps;
    let mut put = |x: i64, y: i64, cov: f64| {
        if steep {
            plot(r, y, x, c, cov)
        } else {
            plot(r, x, y, c, cov)
        }
    };
    let mut x = xs.floor() as i64;
    let end = xe.floor() as i64;
    while x <= end {
        // Pixel centre on the major axis; the line's minor coordinate there.
        let t = x as f64 + 0.5;
        let y = y0 + grad * (t - x0) - 0.5;
        let yi = y.floor();
        let f = y - yi;
        // Partial coverage at the two ends along the major axis.
        let span = (t + 0.5).min(x1 + 0.5) - (t - 0.5).max(x0 - 0.5);
        let w = span.clamp(0.0, 1.0);
        put(x, yi as i64, (1.0 - f) * w);
        put(x, yi as i64 + 1, f * w);
        x += 1;
    }
    true
}
