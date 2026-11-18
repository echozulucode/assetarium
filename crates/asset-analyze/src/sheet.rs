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

const MAX_CELLS: u64 = 65_536;
const MIN_TILE: u32 = 4;

struct Img<'a> {
    px: &'a [u8],
    w: usize,
    h: usize,
    /// Some pixel has alpha < 255.
    transparent: bool,
    bg: [u8; 4],
}

impl Img<'_> {
    /// Pixel with every fully transparent pixel folded to one value.
    fn norm(&self, x: usize, y: usize) -> [u8; 4] {
        let i = (y * self.w + x) * 4;
        let p = [self.px[i], self.px[i + 1], self.px[i + 2], self.px[i + 3]];
        if p[3] == 0 {
            [0, 0, 0, 0]
        } else {
            p
        }
    }

    fn is_content(&self, x: usize, y: usize) -> bool {
        let p = self.norm(x, y);
        if self.transparent {
            p[3] > 0
        } else {
            p != self.bg
        }
    }

    /// Column `x` is transparent or one uniform colour over its whole height.
    fn col_clean(&self, x: usize) -> bool {
        let f = self.norm(x, 0);
        (1..self.h).all(|y| self.norm(x, y) == f)
    }

    fn row_clean(&self, y: usize) -> bool {
        let f = self.norm(0, y);
        (1..self.w).all(|x| self.norm(x, y) == f)
    }

    /// No content pixel pair straddles the line before column `x`.
    fn col_boundary_clear(&self, x: usize) -> bool {
        (0..self.h).all(|y| !(self.is_content(x - 1, y) && self.is_content(x, y)))
    }

    fn row_boundary_clear(&self, y: usize) -> bool {
        (0..self.w).all(|x| !(self.is_content(x, y - 1) && self.is_content(x, y)))
    }
}

/// Cells with content for a grid of `cols` x `rows` of `tw` x `th`, stepping by `tw + spacing`.
#[allow(clippy::too_many_arguments)]
fn count_non_empty(
    img: &Img<'_>,
    tw: usize,
    th: usize,
    cols: usize,
    rows: usize,
    margin: usize,
    spacing: usize,
) -> u32 {
    let mut n = 0u32;
    for r in 0..rows {
        for c in 0..cols {
            let x0 = margin + c * (tw + spacing);
            let y0 = margin + r * (th + spacing);
            let hit = (y0..(y0 + th).min(img.h))
                .any(|y| (x0..(x0 + tw).min(img.w)).any(|x| img.is_content(x, y)));
            if hit {
                n += 1;
            }
        }
    }
    n
}

#[allow(clippy::too_many_arguments)]
fn grid_result(
    img: &Img<'_>,
    tw: usize,
    th: usize,
    cols: usize,
    rows: usize,
    margin: usize,
    spacing: usize,
    confidence: f32,
    method: &str,
) -> SheetGrid {
    SheetGrid {
        tile_w: tw as u32,
        tile_h: th as u32,
        cols: cols as u32,
        rows: rows as u32,
        margin: margin as u32,
        spacing: spacing as u32,
        non_empty: count_non_empty(img, tw, th, cols, rows, margin, spacing),
        confidence,
        method: method.to_owned(),
    }
}

/// `NxM` tokens in the stem (not preceded by an alphanumeric, not followed by a digit).
fn name_tokens(name: &str) -> Vec<(u32, u32)> {
    let b = name.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i].is_ascii_digit() && (i == 0 || !b[i - 1].is_ascii_alphanumeric()) {
            let s = i;
            while i < b.len() && b[i].is_ascii_digit() {
                i += 1;
            }
            if i < b.len() && (b[i] == b'x' || b[i] == b'X') {
                let t = i + 1;
                let mut j = t;
                while j < b.len() && b[j].is_ascii_digit() {
                    j += 1;
                }
                if j > t && j - t <= 5 && i - s <= 5 {
                    if let (Ok(w), Ok(h)) = (name[s..i].parse::<u32>(), name[t..j].parse::<u32>()) {
                        out.push((w, h));
                    }
                }
                i = j;
                continue;
            }
        } else {
            i += 1;
            continue;
        }
    }
    out
}

fn divides_into_cells(w: usize, h: usize, tw: usize, th: usize) -> Option<(usize, usize)> {
    if tw < MIN_TILE as usize
        || th < MIN_TILE as usize
        || !w.is_multiple_of(tw)
        || !h.is_multiple_of(th)
    {
        return None;
    }
    let (c, r) = (w / tw, h / th);
    let cells = (c * r) as u64;
    (2..=MAX_CELLS).contains(&cells).then_some((c, r))
}

/// Share of the interior cell boundaries (columns, rows) that satisfy `ok`; 1.0 with no
/// boundaries.
fn share(n_lines: usize, ok: impl Fn(usize) -> bool, step: usize) -> f32 {
    if n_lines == 0 {
        return 1.0;
    }
    let good = (1..=n_lines).filter(|k| ok(k * step)).count();
    good as f32 / n_lines as f32
}

fn by_name(img: &Img<'_>, name: &str) -> Option<SheetGrid> {
    for (tw, th) in name_tokens(name) {
        let (tw, th) = (tw as usize, th as usize);
        let Some((c, r)) = divides_into_cells(img.w, img.h, tw, th) else {
            continue;
        };
        // Opaque images are aligned by construction; with transparency the non-empty cells'
        // edges must not run across the cell boundaries.
        let aligned = !img.transparent
            || (share(c - 1, |x| img.col_boundary_clear(x), tw) >= 0.5
                && share(r - 1, |y| img.row_boundary_clear(y), th) >= 0.5);
        let conf = if aligned { 0.95 } else { 0.6 };
        return Some(grid_result(img, tw, th, c, r, 0, 0, conf, "name"));
    }
    None
}

fn by_hint(img: &Img<'_>, sizes: &[u32]) -> Option<SheetGrid> {
    let mut best: Option<(usize, usize, usize)> = None;
    for &s in sizes {
        let s = s as usize;
        let Some((c, r)) = divides_into_cells(img.w, img.h, s, s) else {
            continue;
        };
        let cols_ok = share(c - 1, |x| img.col_clean(x - 1) && img.col_clean(x), s) >= 0.9;
        let rows_ok = share(r - 1, |y| img.row_clean(y - 1) && img.row_clean(y), s) >= 0.9;
        if cols_ok && rows_ok && best.map(|b| s > b.0).unwrap_or(true) {
            best = Some((s, c, r));
        }
    }
    best.map(|(s, c, r)| grid_result(img, s, s, c, r, 0, 0, 0.9, "hint"))
}

/// Content runs of an axis: (start, len) of maximal stretches of non-clean lines.
fn runs(clean: &[bool]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut start = None;
    for (i, c) in clean.iter().enumerate() {
        match (c, start) {
            (false, None) => start = Some(i),
            (true, Some(s)) => {
                out.push((s, i - s));
                start = None;
            }
            _ => {}
        }
    }
    if let Some(s) = start {
        out.push((s, clean.len() - s));
    }
    out
}

/// (tile, spacing, margin) when the runs have one width and one gap.
fn regular(runs: &[(usize, usize)]) -> Option<(usize, usize, usize)> {
    let (first, w) = *runs.first()?;
    if runs.iter().any(|r| r.1 != w) {
        return None;
    }
    let mut gap = None;
    for pair in runs.windows(2) {
        let g = pair[1].0 - (pair[0].0 + pair[0].1);
        if gap.map(|x| x != g).unwrap_or(false) {
            return None;
        }
        gap = Some(g);
    }
    Some((w, gap.unwrap_or(0), first))
}

fn by_gutter(img: &Img<'_>) -> Option<SheetGrid> {
    let cols_clean: Vec<bool> = (0..img.w).map(|x| img.col_clean(x)).collect();
    let rows_clean: Vec<bool> = (0..img.h).map(|y| img.row_clean(y)).collect();
    let (cr, rr) = (runs(&cols_clean), runs(&rows_clean));
    if cr.is_empty() || rr.is_empty() {
        return None;
    }
    let (tw, sx, mx) = regular(&cr)?;
    let (th, sy, my) = regular(&rr)?;
    let (cols, rows) = (cr.len(), rr.len());
    if (cols * rows) < 2 || (cols * rows) as u64 > MAX_CELLS || tw < 1 || th < 1 {
        return None;
    }
    // One margin and one spacing for the sheet: both axes must agree where both repeat.
    let spacing = if cols > 1 && rows > 1 {
        if sx != sy {
            return None;
        }
        sx
    } else if cols > 1 {
        sx
    } else {
        sy
    };
    let margin = if cols > 1 && rows > 1 {
        if mx != my {
            return None;
        }
        mx
    } else if cols > 1 {
        mx
    } else {
        my
    };
    if margin != mx && cols > 1 || margin != my && rows > 1 {
        return None;
    }
    Some(grid_result(
        img, tw, th, cols, rows, margin, spacing, 0.8, "gutter",
    ))
}

/// `None` when the image is not a sheet with confidence >= 0.5, or is smaller than 2 cells.
pub fn detect_grid(
    rgba: &[u8],
    width: u32,
    height: u32,
    hints: &GridHints<'_>,
) -> Option<SheetGrid> {
    let (w, h) = (width as usize, height as usize);
    if w == 0 || h == 0 || w.checked_mul(h)?.checked_mul(4)? != rgba.len() {
        return None;
    }
    let transparent = rgba.chunks_exact(4).any(|p| p[3] < 255);
    let bg = [rgba[0], rgba[1], rgba[2], rgba[3]];
    let img = Img {
        px: rgba,
        w,
        h,
        transparent,
        bg: if bg[3] == 0 { [0, 0, 0, 0] } else { bg },
    };
    let named = by_name(&img, hints.name);
    if let Some(g) = &named {
        if g.confidence >= 0.9 {
            return named;
        }
    }
    if let Some(g) = by_hint(&img, hints.sizes) {
        return Some(g);
    }
    if let Some(g) = by_gutter(&img) {
        return Some(g);
    }
    named
}
