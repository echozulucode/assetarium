//! DXF drawings (contract v5 §19.25.3). Owner: WP-72A (analyzer-engineer).
//!
//! LINE, LWPOLYLINE (bulges), POLYLINE/VERTEX, CIRCLE, ARC, ELLIPSE, SPLINE (as a polyline),
//! INSERT and 3DFACE wireframe projected to XY; Y flipped, fit from the drawn geometry.
//!
//! Lines are 1 px wide at the output scale (anti-aliased, Wu), with a 1 px margin; at most
//! 32M pixel steps are drawn per drawing. ACI
//! colours 1-9 are drawn as such (ACI 7, white-or-black, is the default ink); everything else is
//! `#202020`. A binary DXF gives the `DXF` placeholder. The parser is shared with
//! `asset-analyze` (`#[path]`).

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

/// Draw an ASCII DXF with the longest side `max_side` (§19.25.3).
pub fn render_dxf(bytes: &[u8], max_side: u32) -> Result<Raster, RenderError> {
    if bytes.starts_with(dxf_parse::BINARY_SENTINEL) {
        return Ok(crate::placeholder::placeholder("image", "DXF", max_side));
    }
    let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let text = String::from_utf8_lossy(bytes);
        let pairs = dxf_parse::pairs(&text).map_err(|e| {
            if e.starts_with("limit:") {
                RenderError::Limit(format!("DXF {e}"))
            } else {
                RenderError::Malformed(format!("DXF {e}"))
            }
        })?;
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
    let s = (m - 2) as f64 / big;
    let ow = ((w * s).round() as u32 + 2).clamp(3, m);
    let oh = ((h * s).round() as u32 + 2).clamp(3, m);
    let mut out = Raster::new(ow, oh);
    let px = |p: [f64; 2]| -> (f64, f64) { (1.0 + (p[0] - mn[0]) * s, 1.0 + (mx[1] - p[1]) * s) };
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
