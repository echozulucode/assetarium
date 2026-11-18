//! Font sample thumbnails (§19.3.4): "Aa Bb Cc 123" (or the glyphs the font has) rendered with
//! ab_glyph, black on transparent, fitted to `size`. Owner: WP-42. BMFont `.fnt` files show their
//! first page image instead (the caller passes that image to `image2d`).

use crate::{Raster, RenderError};
use ab_glyph::{point, Font, FontRef, PxScale, ScaleFont};

pub const SAMPLE_TEXT: &str = "Aa Bb Cc 123";

/// Output is `size` wide and `size / 2` high.
pub fn render_font_sample(bytes: &[u8], size: u32) -> Result<Raster, RenderError> {
    if bytes.len() > 64 * 1024 * 1024 {
        return Err(RenderError::Limit("font file larger than 64 MiB".into()));
    }
    let font = std::panic::catch_unwind(|| FontRef::try_from_slice(bytes))
        .map_err(|_| RenderError::Malformed("font parser panicked".into()))?
        .map_err(|e| RenderError::Malformed(format!("font: {e}")))?;
    let (w, h) = (size.max(8), (size / 2).max(4));

    // Characters the font actually has; fall back to its first mapped glyphs.
    let mut chars: Vec<char> = SAMPLE_TEXT
        .chars()
        .filter(|c| *c == ' ' || font.glyph_id(*c).0 != 0)
        .collect();
    if !chars.iter().any(|c| *c != ' ') {
        chars = font
            .codepoint_ids()
            .filter(|(_, c)| !c.is_control() && !c.is_whitespace())
            .map(|(_, c)| c)
            .take(10)
            .collect();
    }
    if chars.is_empty() {
        return Err(RenderError::Malformed("font has no usable glyphs".into()));
    }

    // Lay out at a reference scale, then scale to fit.
    let ref_px = 100.0f32;
    let sf = font.as_scaled(PxScale::from(ref_px));
    let (asc, desc) = (sf.ascent(), sf.descent());
    let mut width = 0.0f32;
    for c in &chars {
        width += sf.h_advance(font.glyph_id(*c));
    }
    let line_h = (asc - desc).max(1.0);
    if !(width.is_finite() && width > 0.0) {
        return Err(RenderError::Malformed("font has zero advance".into()));
    }
    let fit = ((w as f32 * 0.92) / width).min((h as f32 * 0.8) / line_h);
    let px = (ref_px * fit).max(1.0);
    let sf = font.as_scaled(PxScale::from(px));
    let total: f32 = chars.iter().map(|c| sf.h_advance(font.glyph_id(*c))).sum();
    let mut x = (w as f32 - total) / 2.0;
    let baseline = (h as f32 - (sf.ascent() - sf.descent())) / 2.0 + sf.ascent();
    let mut out = Raster::new(w, h);
    for c in chars {
        let id = font.glyph_id(c);
        let glyph = id.with_scale_and_position(PxScale::from(px), point(x, baseline));
        x += sf.h_advance(id);
        if let Some(og) = font.outline_glyph(glyph) {
            let b = og.px_bounds();
            // `draw` allocates width x height f32 before any check: a hostile glyph box must
            // be skipped here (FE-4 H1), not caught later.
            let (bw, bh) = (b.width(), b.height());
            if !(bw.is_finite() && bh.is_finite()) || bw > 2.0 * w as f32 || bh > 2.0 * h as f32 {
                continue;
            }
            og.draw(|gx, gy, cov| {
                let (xx, yy) = (b.min.x as i32 + gx as i32, b.min.y as i32 + gy as i32);
                if xx >= 0 && yy >= 0 && (xx as u32) < w && (yy as u32) < h && cov > 0.0 {
                    let a = (cov.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                    out.put(xx, yy, [0, 0, 0, a]);
                }
            });
        }
    }
    if out.coverage() == 0.0 {
        return Err(RenderError::Empty);
    }
    Ok(out)
}
