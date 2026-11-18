//! 2D thumbnails (§19.3.4). Owner: WP-42.
//!
//! Fit inside `size`×`size`, keep aspect, never upscale beyond 8×. Nearest-neighbour when the
//! scale factor is an integer >= 1 or the source is <= 64 px on its longest side (pixel art);
//! otherwise a triangle (bilinear) filter when shrinking. Animated GIF/WebP: first frame.

use crate::{Raster, RenderError};

/// `max_pixels` is checked from the header before decoding.
pub fn thumb_image(
    bytes: &[u8],
    ext: &str,
    size: u32,
    max_pixels: u64,
) -> Result<Raster, RenderError> {
    let _ = (bytes, ext, size, max_pixels);
    todo!("WP-42")
}

/// Full decode to RGBA8 (for the app's sheet slicer previews and grid detection callers).
pub fn decode_rgba(bytes: &[u8], ext: &str, max_pixels: u64) -> Result<Raster, RenderError> {
    let _ = (bytes, ext, max_pixels);
    todo!("WP-42")
}

/// Scale an existing raster to fit `size` with the same filter rule.
pub fn fit(src: &Raster, size: u32) -> Raster {
    let _ = (src, size);
    todo!("WP-42")
}
