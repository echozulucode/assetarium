//! STL (contract v5 §19.25.2): binary (size = 84 + 50·n exactly) or ASCII, solid name, triangles,
//! bounds, colour flag.
//! Owner: WP-72A (analyzer-engineer). Pure over bytes; limits checked before allocating.

use crate::AnalysisEnvelope;
use crate::Limits;

/// Facts of an STL file (§19.25.2).
pub fn analyze_stl(_bytes: &[u8], _limits: &Limits) -> AnalysisEnvelope {
    todo!("WP-72A: §19.25.2 stl::analyze_stl")
}
