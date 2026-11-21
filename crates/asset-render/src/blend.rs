//! Blender `.blend` thumbnails (contract v5 §19.26.3). Owner: WP-76A1 (analyzer-engineer).
//!
//! The embedded `TEST` block (bottom-up RGBA), through the parser shared with `asset-analyze`
//! (`parse/blend.rs`, `#[path]`), with the §19.26.4 caps: the walk stops after the `TEST` block
//! or after 64 MiB of decompressed stream without one.

use crate::{Raster, RenderError};

/// The embedded thumbnail flipped to top-down, then `image2d::fit(&r, max_side)` (upscale
/// <= 8x). No `TEST` block: `Ok(placeholder("source", "BLEND", max_side))` (§19.26.3).
pub fn render_blend(_bytes: &[u8], _max_side: u32) -> Result<Raster, RenderError> {
    todo!("WP-76A1: §19.26.3 blend::render_blend")
}
