//! SVG (contract v5 §19.25.2): size, viewBox, element counts, text/use/images, script and
//! foreignObject flags. A pre-scan enforces depth, element and `<use` limits; any `<!ENTITY` is
//! refused (`refused:dtd`); a script is recorded, never run.
//! Owner: WP-72A (analyzer-engineer). Pure over bytes; limits checked before allocating.

use crate::AnalysisEnvelope;
use crate::Limits;

/// Facts of an SVG file (§19.25.2).
pub fn analyze_svg(_bytes: &[u8], _limits: &Limits) -> AnalysisEnvelope {
    todo!("WP-72A: §19.25.2 svg::analyze_svg")
}
