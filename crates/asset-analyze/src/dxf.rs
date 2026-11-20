//! DXF (contract v5 §19.25.2): ASCII header variables, extents, entity counts, layers, blocks
//! (INSERT expansion bounded); binary DXF gives header facts only (status `partial`).
//! Owner: WP-72A (analyzer-engineer). Pure over bytes; limits checked before allocating.

use crate::AnalysisEnvelope;
use crate::Limits;

/// Facts of a DXF file (§19.25.2).
pub fn analyze_dxf(_bytes: &[u8], _limits: &Limits) -> AnalysisEnvelope {
    todo!("WP-72A: §19.25.2 dxf::analyze_dxf")
}
