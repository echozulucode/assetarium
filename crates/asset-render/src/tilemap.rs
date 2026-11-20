//! Tiled maps and tilesets (contract v5 §19.25.3). Owner: WP-72A (analyzer-engineer).
//!
//! Orthogonal TMX maps (layers in order, visible/opacity, flip flags); other orientations give
//! the `TMX` placeholder. Tileset files and images only through `fetch`.

use crate::{Fetch, Raster, RenderError};

/// Draw a TMX map with the longest side `max_side` (nearest downscale) (§19.25.3).
pub fn render_tmx(_bytes: &[u8], _fetch: Fetch<'_>, _max_side: u32) -> Result<Raster, RenderError> {
    todo!("WP-72A: §19.25.3 tilemap::render_tmx")
}

/// Draw a TSX tileset's image with the longest side `max_side` (§19.25.3).
pub fn render_tsx(_bytes: &[u8], _fetch: Fetch<'_>, _max_side: u32) -> Result<Raster, RenderError> {
    todo!("WP-72A: §19.25.3 tilemap::render_tsx")
}
