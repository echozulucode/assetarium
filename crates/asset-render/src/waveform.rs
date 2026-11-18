//! Audio waveform strips (§19.3.5). Owner: WP-42. Input: `asset_analyze::audio::peaks` output.
//! Width = size, height = size / 2 for thumbnails (4:1 strips in contact sheets, centred).
//! Centre line, min/max bars per column, one fixed colour; transparent background.

use crate::Raster;

/// The one waveform colour.
pub const WAVE_RGBA: [u8; 4] = [86, 156, 226, 255];

pub fn render_waveform(peaks: &[[f32; 2]], width: u32, height: u32) -> Raster {
    let mut out = Raster::new(width, height);
    if width == 0 || height == 0 {
        return out;
    }
    let (w, h) = (width as usize, height as usize);
    let cy = h as f32 / 2.0;
    let amp = (cy - 0.5).max(0.0);
    for x in 0..w {
        // min/max over the peak columns this pixel column covers
        let (mut lo, mut hi) = (0.0f32, 0.0f32);
        if !peaks.is_empty() {
            let a = x * peaks.len() / w;
            let b = (((x + 1) * peaks.len()).div_ceil(w)).clamp(a + 1, peaks.len());
            for p in &peaks[a..b] {
                let (pl, ph) = (p[0].min(p[1]), p[0].max(p[1]));
                if pl.is_finite() {
                    lo = lo.min(pl.clamp(-1.0, 1.0));
                }
                if ph.is_finite() {
                    hi = hi.max(ph.clamp(-1.0, 1.0));
                }
            }
        }
        // screen y grows downwards; the line is always at least 1 px thick around the centre
        let top = (cy - hi * amp).min(cy - 0.5);
        let bot = (cy - lo * amp).max(cy + 0.5);
        for y in 0..h {
            let (y0, y1) = (y as f32, y as f32 + 1.0);
            if y1 > top && y0 < bot {
                let o = (y * w + x) * 4;
                out.rgba[o..o + 4].copy_from_slice(&WAVE_RGBA);
            }
        }
    }
    out
}
