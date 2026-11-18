//! Sprite-sheet / tileset grid detection (§19.2.8). Owner: WP-41. Deterministic; works on RGBA8.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SheetGrid {
    pub tile_w: u32,
    pub tile_h: u32,
    pub cols: u32,
    pub rows: u32,
    pub margin: u32,
    pub spacing: u32,
    /// Cells with any pixel alpha > 0 (or differing from the background colour).
    pub non_empty: u32,
    /// 0..=1. `tile_size` reaches the index only at >= 0.9.
    pub confidence: f32,
    /// `name` (size token in the file name), `hint` (rule-pack size divides both sides and gutters
    /// align), `gutter` (transparent / uniform separator lines), `atlas` (from a sidecar).
    pub method: String,
}

pub struct GridHints<'a> {
    /// Square tile sizes the rule pack proposes (LimeZu 16/32/48).
    pub sizes: &'a [u32],
    /// File stem, untrusted (`..._16x16`, `tiles_32`).
    pub name: &'a str,
}

/// `None` when the image is not a sheet with confidence >= 0.5, or is smaller than 2 cells.
pub fn detect_grid(
    rgba: &[u8],
    width: u32,
    height: u32,
    hints: &GridHints<'_>,
) -> Option<SheetGrid> {
    let _ = (rgba, width, height, hints);
    todo!("WP-41")
}
