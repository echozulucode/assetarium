//! Autodesk 3DS (contract v5 §19.25.2): chunk walk (iterative, depth <= 16), objects, meshes,
//! vertices, triangles, bounds, materials and their textures (resolved through `fetch`), deps.
//! Owner: WP-72A (analyzer-engineer). Pure over bytes; limits checked before allocating.

use crate::AnalysisEnvelope;
use crate::Fetch;
use crate::Limits;

/// Facts of a 3DS file (§19.25.2); texture `found` flags come from `fetch`.
pub fn analyze_3ds(_bytes: &[u8], _fetch: Fetch<'_>, _limits: &Limits) -> AnalysisEnvelope {
    todo!("WP-72A: §19.25.2 tds::analyze_3ds")
}

/// Texture URIs the renderer will request (§19.25.2), as written in the file.
pub fn deps(_bytes: &[u8], _limits: &Limits) -> Vec<String> {
    todo!("WP-72A: §19.25.2 tds::deps")
}
