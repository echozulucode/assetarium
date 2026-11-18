//! Wavefront OBJ and MTL facts (§19.2.4). Owner: WP-41. Same `mtllib` / `map_*` rules as
//! `asset_core::refs` (§5.1), plus `bump`, `disp`, `norm` and `refl`.

use crate::{AnalysisEnvelope, Fetch, Limits};

/// Counts `v`, `vt`, `vn`, `f` (fan-triangulated), `o`/`g`, `usemtl`; bounds from `v`.
/// Facts type: `gltf_facts::ModelFacts` with container `obj`.
pub fn analyze_obj(bytes: &[u8], fetch: Fetch<'_>, limits: &Limits) -> AnalysisEnvelope {
    let _ = (bytes, fetch, limits);
    todo!("WP-41")
}

/// Materials and texture references of an MTL (`facts`: `{materials:[{name, maps:{key: uri}}]}`).
pub fn analyze_mtl(bytes: &[u8], limits: &Limits) -> AnalysisEnvelope {
    let _ = (bytes, limits);
    todo!("WP-41")
}
