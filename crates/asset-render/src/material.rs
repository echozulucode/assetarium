//! Unity material swatches: a shaded sphere (contract v5 §19.25.3). Owner: WP-72A
//! (analyzer-engineer). `_Color` x `_MainTex` (only when `unity-guid:` resolves through
//! `fetch`), Blinn-Phong from `_Glossiness`, `_Metallic`, `_EmissionColor`; 2x supersampled.

use crate::{Fetch, Raster, RenderError};

/// Draw the swatch of a Unity `.mat` at `size` px (§19.25.3).
pub fn render_unity_mat(
    _bytes: &[u8],
    _fetch: Fetch<'_>,
    _size: u32,
) -> Result<Raster, RenderError> {
    todo!("WP-72A: §19.25.3 material::render_unity_mat")
}
