//! FBX geometry (contract v5 §19.26.2). Owner: WP-76A1 (analyzer-engineer).
//!
//! Binary FBX 7000–7999 and ASCII FBX 7.x through the node reader shared with `asset-analyze`
//! (`parse/fbxnode.rs`, `#[path]`): `Objects/Model` meshes with their connected geometry, layer
//! elements (normals, UVs, materials), the model transform chain, `GlobalSettings` axes,
//! materials and textures (embedded `Video` content, else `fetch` of the `lookup` names).
//! Skinned meshes in bind pose. The §19.3.1 camera, shading, supersampling and coverage retry.

use crate::model::ModelOptions;
use crate::{Fetch, Raster, RenderError};

/// Draw an FBX (§19.26.2). Textures only through `fetch`, called only with the
/// `asset_analyze::deps("fbx", ..)` strings; ASCII 6.x is `Unsupported` (placeholder).
pub fn render_fbx(
    _bytes: &[u8],
    _fetch: Fetch<'_>,
    _opts: &ModelOptions,
) -> Result<Raster, RenderError> {
    todo!("WP-76A1: §19.26.2 fbx::render_fbx")
}
