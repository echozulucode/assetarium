//! Contact sheets (§19.3.6): numbered cells for `preview_assets`, `preview` and classification
//! batches. Owner: WP-42.

use crate::encode::encode_png;
use crate::glyphs::{draw_text, text_height, text_width};
use crate::image2d::fit;
use crate::placeholder::placeholder;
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

/// Smallest cell the size-limit loop will shrink to.
const MIN_CELL: u32 = 32;

/// Compose and encode as PNG. More than [`MAX_CELLS`] cells is the caller's error (`Err`).
pub fn compose(cells: &[SheetCell], opts: &SheetOptions) -> Result<SheetImage, String> {
    if cells.is_empty() {
        return Err("no cells".into());
    }
    if cells.len() > MAX_CELLS {
        return Err(format!("{} cells; at most {MAX_CELLS}", cells.len()));
    }
    let n = cells.len() as u32;
    let max_cell = if n == 1 { 512 } else { 256 };
    let mut cell = opts.cell.clamp(64.min(max_cell), max_cell);
    let want_cols = opts
        .columns
        .unwrap_or_else(|| (n as f64).sqrt().ceil() as u32)
        .clamp(1, n);
    // Fit the side limit first: shrink the cell, then (if columns were not forced) add columns.
    let mut cols = want_cols;
    let rows_for = |c: u32| n.div_ceil(c);
    loop {
        let side_ok = cols * cell <= MAX_SIDE && rows_for(cols) * cell <= MAX_SIDE;
        if side_ok {
            break;
        }
        if opts.columns.is_none()
            && cols < n
            && cols * cell <= MAX_SIDE
            && rows_for(cols) * cell > MAX_SIDE
        {
            cols += 1;
            continue;
        }
        if cell <= MIN_CELL {
            return Err("cannot fit the sheet within 2048 px".into());
        }
        cell = (cell * 7 / 8).max(MIN_CELL);
    }
    // Pre-fit every thumbnail once per cell size is wasteful; fit per attempt (cheap).
    let mut tries = 0;
    loop {
        let (img, png) = build(cells, opts, cell, cols);
        if png.len() <= MAX_PNG_BYTES {
            return Ok(SheetImage {
                png,
                width: img.width,
                height: img.height,
                cell,
                columns: cols,
            });
        }
        tries += 1;
        if cell <= MIN_CELL || tries > 12 {
            return Err(format!(
                "sheet PNG is {} bytes at the smallest cell",
                png.len()
            ));
        }
        // PNG size scales roughly with area: jump close to the limit instead of crawling.
        let ratio = (MAX_PNG_BYTES as f64 / png.len() as f64).sqrt() * 0.92;
        cell = ((cell as f64 * ratio) as u32).clamp(MIN_CELL, cell - 1);
    }
}

fn checker(x: u32, y: u32, cell: u32) -> [u8; 4] {
    let sq = (cell / 16).max(4);
    if ((x / sq) + (y / sq)).is_multiple_of(2) {
        [204, 204, 204, 255]
    } else {
        [236, 236, 236, 255]
    }
}

fn build(cells: &[SheetCell], opts: &SheetOptions, cell: u32, cols: u32) -> (Raster, Vec<u8>) {
    let n = cells.len() as u32;
    let rows = n.div_ceil(cols);
    let mut sheet = Raster::new(cols * cell, rows * cell);
    let pad = (cell / 32).max(2);
    let inner = cell.saturating_sub(2 * pad).max(1);
    for i in 0..(cols * rows) as usize {
        let (cx, cy) = ((i as u32 % cols) * cell, (i as u32 / cols) * cell);
        // background (also the unused cells of the last row, so the sheet reads as a grid)
        match opts.background {
            Background::Transparent => {}
            bg => {
                for y in 0..cell {
                    let o = ((cy + y) as usize * sheet.width as usize + cx as usize) * 4;
                    for x in 0..cell {
                        let px = match bg {
                            Background::Checker => checker(x, y, cell),
                            Background::White => [255, 255, 255, 255],
                            _ => [40, 42, 48, 255],
                        };
                        sheet.rgba[o + x as usize * 4..o + x as usize * 4 + 4].copy_from_slice(&px);
                    }
                }
            }
        }
        let Some(c) = cells.get(i) else { continue };
        // image
        let thumb = match &c.image {
            Ok(r) if r.width > 0 && r.height > 0 => fit_into(r, inner),
            _ => placeholder("other", "ERR", inner),
        };
        let (ox, oy) = (
            cx + pad + (inner.saturating_sub(thumb.width)) / 2,
            cy + pad + (inner.saturating_sub(thumb.height)) / 2,
        );
        for y in 0..thumb.height.min(inner) {
            for x in 0..thumb.width.min(inner) {
                let s = (y as usize * thumb.width as usize + x as usize) * 4;
                let d = ((oy + y) as usize * sheet.width as usize + (ox + x) as usize) * 4;
                crate::raster::blend_px(
                    &mut sheet.rgba[d..d + 4],
                    [
                        thumb.rgba[s],
                        thumb.rgba[s + 1],
                        thumb.rgba[s + 2],
                        thumb.rgba[s + 3],
                    ],
                );
            }
        }
        if opts.numbers {
            let label = (i + 1).to_string();
            let sc = if cell >= 128 { 2 } else { 1 };
            let (tw, th) = (text_width(&label, sc) as i32, text_height(sc) as i32);
            let (bx, by) = (cx as i32 + 2, cy as i32 + 2);
            sheet.fill_rect(
                bx,
                by,
                tw + 4 * sc as i32,
                th + 4 * sc as i32,
                [0, 0, 0, 190],
            );
            draw_text(
                &mut sheet,
                bx + 2 * sc as i32,
                by + 2 * sc as i32,
                sc,
                [255, 255, 255, 255],
                &label,
            );
        }
    }
    let png = encode_png(&sheet);
    (sheet, png)
}

/// Fit into `inner`×`inner`: shrink with `fit`; small thumbnails are scaled up by `fit`'s rule.
fn fit_into(r: &Raster, inner: u32) -> Raster {
    if r.width == inner && r.height <= inner || r.height == inner && r.width <= inner {
        return r.clone();
    }
    fit(r, inner)
}
