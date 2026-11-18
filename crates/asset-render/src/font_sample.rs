//! Font sample thumbnails (§19.3.4): "Aa Bb Cc 123" (or the glyphs the font has) rendered with
//! ab_glyph, black on transparent, fitted to `size`. Owner: WP-42. BMFont `.fnt` files show their
//! first page image instead (the caller passes that image to `image2d`).

use crate::{Raster, RenderError};

pub const SAMPLE_TEXT: &str = "Aa Bb Cc 123";

pub fn render_font_sample(bytes: &[u8], size: u32) -> Result<Raster, RenderError> {
    let _ = (bytes, size);
    todo!("WP-42")
}
