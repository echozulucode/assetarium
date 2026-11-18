//! Contact sheets (§19.3.6): numbered cells for `preview_assets`, `preview` and classification
//! batches. Owner: WP-42.

use crate::Raster;

pub const MAX_CELLS: usize = 48;
pub const MAX_SIDE: u32 = 2048;
pub const MAX_PNG_BYTES: usize = 2 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Background {
    #[default]
    Checker,
    White,
    Dark,
    Transparent,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SheetOptions {
    /// Cell size (64..=256; 512 when there is one cell).
    pub cell: u32,
    /// Columns; `None` = ceil(sqrt(n)) capped so the sheet stays <= MAX_SIDE.
    pub columns: Option<u32>,
    pub background: Background,
    /// Draw the 1-based cell number in the top-left corner.
    pub numbers: bool,
}

/// One cell: an already-rendered thumbnail (any size; fitted into the cell) or a problem, which
/// shows as an `ERR` placeholder.
pub struct SheetCell {
    pub image: Result<Raster, String>,
}

pub struct SheetImage {
    pub png: Vec<u8>,
    pub width: u32,
    pub height: u32,
    /// The cell size actually used (shrunk until the PNG is <= MAX_PNG_BYTES).
    pub cell: u32,
    pub columns: u32,
}

/// Compose and encode as PNG. More than [`MAX_CELLS`] cells is the caller's error (`Err`).
pub fn compose(cells: &[SheetCell], opts: &SheetOptions) -> Result<SheetImage, String> {
    let _ = (cells, opts);
    todo!("WP-42")
}
