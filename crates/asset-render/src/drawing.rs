//! DXF drawings (contract v5 §19.25.3). Owner: WP-72A (analyzer-engineer).
//!
//! LINE, LWPOLYLINE (bulges), POLYLINE/VERTEX, CIRCLE, ARC, ELLIPSE, SPLINE (as a polyline),
//! INSERT and 3DFACE wireframe projected to XY; Y flipped, fit from the drawn geometry.

use crate::{Raster, RenderError};

/// Draw an ASCII DXF with the longest side `max_side` (§19.25.3).
pub fn render_dxf(_bytes: &[u8], _max_side: u32) -> Result<Raster, RenderError> {
    todo!("WP-72A: §19.25.3 drawing::render_dxf")
}
