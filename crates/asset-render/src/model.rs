//! 3D thumbnails: spike S2 A′ (`spikes/s2-thumbnails/render-cpu/src/main.rs`) as a library
//! (§19.3.1). Owner: WP-42.
//!
//! Camera: yaw 45°, pitch 30°, FOV 30°, fitted to projected vertices (S2 "fit-verts"), margin 8%.
//! Lambert + ambient 0.35, base colour × texture × vertex colour, KHR_texture_transform, alpha
//! mask/blend, double-sided flag, bind pose, supersampling 2×. If coverage < 3 %, render once more
//! from yaw 225° and keep the higher coverage. Transparent background.

use crate::{Fetch, Raster, RenderError};

#[derive(Clone, Debug, PartialEq)]
pub struct ModelOptions {
    pub size: u32,
    /// Supersampling factor (1 or 2).
    pub ss: u32,
    pub textures: bool,
    /// Same as `asset_analyze::Limits` (elements, fetch bytes, pixels of decoded textures).
    pub max_elements: u64,
    pub max_fetch_bytes: u64,
    pub max_texture_pixels: u64,
}

impl Default for ModelOptions {
    fn default() -> Self {
        ModelOptions {
            size: 256,
            ss: 2,
            textures: true,
            max_elements: 20_000_000,
            max_fetch_bytes: 256 * 1024 * 1024,
            max_texture_pixels: 16 * 1024 * 1024,
        }
    }
}

/// glTF or GLB. External buffers and images come only through `fetch` (data: URIs are decoded
/// here). A missing texture renders untextured with the base colour; a missing buffer is
/// `Malformed`.
pub fn render_gltf(
    bytes: &[u8],
    fetch: Fetch<'_>,
    opts: &ModelOptions,
) -> Result<Raster, RenderError> {
    let _ = (bytes, fetch, opts);
    todo!("WP-42")
}

/// OBJ with its MTL (`mtllib` through `fetch`) and `map_Kd` textures; same camera and shading.
pub fn render_obj(
    bytes: &[u8],
    fetch: Fetch<'_>,
    opts: &ModelOptions,
) -> Result<Raster, RenderError> {
    let _ = (bytes, fetch, opts);
    todo!("WP-42")
}
