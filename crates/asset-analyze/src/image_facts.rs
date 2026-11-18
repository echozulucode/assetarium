//! PNG / JPG / WebP / GIF / BMP / TGA facts (§19.2.4). Owner: WP-41. The header is read first;
//! `max_pixels` / `max_side` are checked before any decode.

use serde::{Deserialize, Serialize};

use crate::{AnalysisEnvelope, Limits};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ImageFacts {
    pub format: String,
    pub width: u32,
    pub height: u32,
    /// Colour type has alpha.
    pub has_alpha: bool,
    /// Some pixel has alpha < 255 (decoded; false when not decoded).
    pub alpha_used: bool,
    /// Distinct colours when <= 256 (pixel-art signal), else None.
    pub palette_colours: Option<u32>,
    pub bit_depth: u8,
    pub frames: u32,
    /// Grid detection result (sheet.rs), when it found one.
    pub grid: Option<crate::sheet::SheetGrid>,
}

/// `name` is the file stem (hints such as `_16x16`); `tile_hints` come from the rule pack
/// (`classification.tile_sizes`).
pub fn analyze_image(
    bytes: &[u8],
    ext: &str,
    name: &str,
    tile_hints: &[u32],
    limits: &Limits,
) -> AnalysisEnvelope {
    let _ = (bytes, ext, name, tile_hints, limits);
    todo!("WP-41")
}
