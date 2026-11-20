//! Tiled TMX maps and TSX tilesets (contract v5 §19.25.2), through the existing XML scanner (no
//! DTD, no external entities). Tileset and image references are facts (`deps`), never grouping
//! companions.
//! Owner: WP-72A (analyzer-engineer). Pure over bytes; limits checked before allocating.

use crate::AnalysisEnvelope;
use crate::Fetch;
use crate::Limits;

/// Facts of a `tmx` or `tsx` file (§19.25.2); `found` flags come from `fetch`.
pub fn analyze_tiled(
    _bytes: &[u8],
    _ext: &str,
    _fetch: Fetch<'_>,
    _limits: &Limits,
) -> AnalysisEnvelope {
    todo!("WP-72A: §19.25.2 tiled::analyze_tiled")
}

/// URIs the renderer will request (§19.25.2), nested references joined (a TSX image becomes
/// `dir(tsx)/image`).
pub fn deps(_bytes: &[u8], _ext: &str, _limits: &Limits) -> Vec<String> {
    todo!("WP-72A: §19.25.2 tiled::deps")
}
