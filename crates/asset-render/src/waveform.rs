//! Audio waveform strips (§19.3.5). Owner: WP-42. Input: `asset_analyze::audio::peaks` output.
//! Width = size, height = size / 2 for thumbnails (4:1 strips in contact sheets, centred).
//! Centre line, min/max bars per column, one fixed colour; transparent background.

use crate::Raster;

pub fn render_waveform(peaks: &[[f32; 2]], width: u32, height: u32) -> Raster {
    let _ = (peaks, width, height);
    todo!("WP-42")
}
