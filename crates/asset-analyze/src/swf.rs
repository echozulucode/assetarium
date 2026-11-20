//! SWF (contract v5 §19.25.2): header (FWS/CWS/ZWS), stage, frame rate, tag counts, shapes,
//! bitmaps, sprites, ActionScript presence, background colour. Uses the `swf` crate (write
//! `::swf::...`: this module shares its name). Compressed and declared sizes are checked before
//! inflating.
//! Owner: WP-72A (analyzer-engineer). Pure over bytes; limits checked before allocating.

use crate::AnalysisEnvelope;
use crate::Limits;

/// Facts of an SWF file (§19.25.2).
pub fn analyze_swf(_bytes: &[u8], _limits: &Limits) -> AnalysisEnvelope {
    todo!("WP-72A: §19.25.2 swf::analyze_swf")
}
