//! SWF frame 1 (contract v5 §19.25.3). Owner: WP-72A (analyzer-engineer).
//!
//! Shapes (edge lists rebuilt into closed paths; solid, linear and radial gradient fills; bitmap
//! fills; strokes), sprites at their frame-1 state (nested <= 8), morph shapes at ratio 0. Text
//! and ActionScript are skipped. Uses the `swf` crate (write `::swf::...`: this module shares its
//! name) and tiny-skia.

use crate::{Raster, RenderError};

/// Draw frame 1 (up to the first ShowFrame) with the longest side `max_side` (§19.25.3).
pub fn render_swf(_bytes: &[u8], _max_side: u32) -> Result<Raster, RenderError> {
    todo!("WP-72A: §19.25.3 swf::render_swf")
}
