//! STL and 3DS meshes with the §19.3.1 camera and shading (contract v5 §19.25.3). Owner: WP-72A
//! (analyzer-engineer). STL: flat normals. 3DS: diffuse colour plus texture through `fetch`.

use crate::model::ModelOptions;
use crate::{Fetch, Raster, RenderError};

/// Render an STL mesh (binary or ASCII) (§19.25.3).
pub fn render_stl(_bytes: &[u8], _opts: &ModelOptions) -> Result<Raster, RenderError> {
    todo!("WP-72A: §19.25.3 mesh::render_stl")
}

/// Render a 3DS file; textures only through `fetch` (§19.25.3, §19.25.4).
pub fn render_3ds(
    _bytes: &[u8],
    _fetch: Fetch<'_>,
    _opts: &ModelOptions,
) -> Result<Raster, RenderError> {
    todo!("WP-72A: §19.25.3 mesh::render_3ds")
}
