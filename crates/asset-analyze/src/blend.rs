//! Blender `.blend` (contract v5 §19.26.3): container (none, gzip, zstd), header (legacy 12-byte
//! and `BLENDER17-01v` 17-byte), block heads, block counts by code and the embedded `TEST`
//! thumbnail size. The parser (`parse/blend.rs`) is shared with `asset-render` (`#[path]`).
//! Decoding is a stream with the §19.26.4 caps: nothing holds the decompressed file.
//! Owner: WP-76A1 (analyzer-engineer). Pure over bytes; limits checked before allocating.

use crate::AnalysisEnvelope;
use crate::Limits;

/// Facts of a `.blend` file (§19.26.3, `BlendFacts`). Index facts: none (media stays `source`).
pub fn analyze_blend(_bytes: &[u8], _limits: &Limits) -> AnalysisEnvelope {
    todo!("WP-76A1: §19.26.3 blend::analyze_blend")
}
