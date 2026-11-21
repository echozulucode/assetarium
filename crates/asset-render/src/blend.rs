//! Blender `.blend` thumbnails (contract v5 §19.26.3). Owner: WP-76A1 (analyzer-engineer).
//!
//! The embedded `TEST` block (bottom-up RGBA), through the parser shared with `asset-analyze`
//! (`parse/blend.rs`, `#[path]`), with the §19.26.4 caps: the walk stops after the `TEST` block
//! or after 64 MiB of decompressed stream without one.

use crate::{Raster, RenderError};

#[allow(dead_code)]
#[path = "../../asset-analyze/src/parse/blend.rs"]
mod blend_parse;

/// The embedded thumbnail flipped to top-down, then `image2d::fit(&r, max_side)` (upscale
/// <= 8x). No `TEST` block: `Ok(placeholder("source", "BLEND", max_side))` (§19.26.3).
///
/// An unreadable header (or a container that fails before it) is `Malformed`; every other file
/// without a valid `TEST` block (a malformed `TEST`, a truncated or failing stream) gets the
/// placeholder.
pub fn render_blend(bytes: &[u8], max_side: u32) -> Result<Raster, RenderError> {
    let w = blend_parse::walk(bytes, &blend_parse::THUMB).map_err(RenderError::Malformed)?;
    let Some(t) = w.thumbnail else {
        return Ok(crate::placeholder::placeholder("source", "BLEND", max_side));
    };
    let Some(px) = t.rgba_bottom_up else {
        return Ok(crate::placeholder::placeholder("source", "BLEND", max_side));
    };
    let row = t.width as usize * 4;
    let mut r = Raster::new(t.width, t.height);
    for (y, src) in px.chunks_exact(row).rev().enumerate() {
        r.rgba[y * row..(y + 1) * row].copy_from_slice(src);
    }
    Ok(crate::image2d::fit(&r, max_side))
}
