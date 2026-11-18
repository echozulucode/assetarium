//! Built-in 5×7 bitmap glyphs for cell numbers and placeholder badges: `0-9`, `A-Z`, `#`, `.`,
//! `-`, `?`, space. No system fonts, so sheets are identical on every machine. Owner: WP-42.

use crate::Raster;

/// Draw `text` (unsupported characters as `?`) at integer `scale`, top-left at (x, y).
pub fn draw_text(dst: &mut Raster, x: i32, y: i32, scale: u32, rgba: [u8; 4], text: &str) {
    let _ = (dst, x, y, scale, rgba, text);
    todo!("WP-42")
}

/// Width in pixels of `text` at `scale`.
pub fn text_width(text: &str, scale: u32) -> u32 {
    let _ = (text, scale);
    todo!("WP-42")
}
