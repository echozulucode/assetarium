//! Tiled maps and tilesets (contract v5 §19.25.3, §19.26.6). Owner: WP-72A, WP-76A2
//! (analyzer-engineer).
//!
//! Orthogonal, isometric, staggered and hexagonal TMX maps (layers in order, visible/opacity,
//! flip flags, layer and group offsets, tileset `tileoffset`); oblique and other orientations give
//! the `TMX` placeholder. Tileset files and images only through `fetch`.
//!
//! The map is drawn straight at the output scale (nearest), never at full size first: every tile
//! is mapped to its output rectangle and each output pixel samples the tile's source pixel. A tile
//! image is anchored at the bottom-left of its cell box (`cell_box`), then shifted by its
//! tileset's `tileoffset` and its layer's offset; the output fits the map rectangle (`map_rect`)
//! and clips what lies outside it. Within a layer, orthogonal maps draw in `renderorder`,
//! isometric maps by (x + y, x) and staggered/hexagonal maps by box top, then box left.
//! `tilerendersize`, `fillmode`, image-collection tilesets and parallax are not supported (drawn as
//! if absent). The TMX/TSX parser is shared with `asset-analyze` (`#[path]`).

use crate::{Fetch, Raster, RenderError};

#[allow(dead_code)]
#[path = "../../asset-analyze/src/parse/tiled.rs"]
mod tiled_parse;

use tiled_parse::{Projection, FLIP_D, FLIP_H, FLIP_V, GID_MASK};

/// Largest output side.
const MAX_OUTPUT_SIDE: u32 = 16_384;
/// Largest tileset image (pixels).
const MAX_IMAGE_PIXELS: u64 = 64 * 1024 * 1024;
/// Draw budget (QA-10 D-3): output pixels written over all tiles (overlapping layers count each
/// time) plus one per tile drawn. Measured on the 2-core reference VM under load: ~26 ns per
/// pixel and ~30 ns per tile of 1 px, so 48M is about 1.2 s of drawing (it was 256M samples: a
/// map of tall tiles spent ~7 s before the limit). About 11 layers that each cover a 2048 x
/// 2048 view fit.
const DRAW_BUDGET: u64 = 48 * 1024 * 1024;
/// The estimate checked before anything is drawn may reach this many times [`DRAW_BUDGET`]:
/// [`draw_estimate`] ignores clipping and rounding (a tile smaller than a pixel often covers no
/// pixel centre), so it refuses only maps clearly past the budget, at once; the budget itself is
/// enforced as the tiles are drawn. (The tall-tile map: estimate 84M at 512 px against ~70M
/// drawn before the limit.)
const ESTIMATE_SLACK: f64 = 1.5;
/// Largest map in pixels on either side (before scaling).
const MAX_MAP_SIDE: u64 = 1 << 24;

fn guarded(f: impl FnOnce() -> Result<Raster, RenderError>) -> Result<Raster, RenderError> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Ok(r) => r,
        Err(_) => Err(RenderError::Malformed(
            "renderer panicked on this file".into(),
        )),
    }
}

fn err(e: String) -> RenderError {
    if e.starts_with("limit:") {
        RenderError::Limit(format!("Tiled {e}"))
    } else if e.starts_with("unsupported:") {
        RenderError::Unsupported(format!("Tiled {e}"))
    } else {
        RenderError::Malformed(format!("Tiled {e}"))
    }
}

/// Exact-size nearest scaling (the longest side becomes `max_side`).
fn scale_nearest(src: &Raster, max_side: u32) -> Raster {
    let m = max_side.clamp(1, MAX_OUTPUT_SIDE) as f64;
    let s = m / src.width.max(src.height) as f64;
    let nw = ((src.width as f64 * s).round() as u32).clamp(1, m as u32);
    let nh = ((src.height as f64 * s).round() as u32).clamp(1, m as u32);
    let mut out = Raster::new(nw, nh);
    for y in 0..nh as usize {
        let sy = (y as u64 * src.height as u64 / nh as u64) as usize;
        for x in 0..nw as usize {
            let sx = (x as u64 * src.width as u64 / nw as u64) as usize;
            let s = (sy * src.width as usize + sx) * 4;
            let o = (y * nw as usize + x) * 4;
            out.rgba[o..o + 4].copy_from_slice(&src.rgba[s..s + 4]);
        }
    }
    out
}

fn decode_image(bytes: &[u8], name: &str) -> Result<Raster, RenderError> {
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    crate::image2d::decode_rgba(bytes, &ext, MAX_IMAGE_PIXELS)
}

/// Draw a TSX tileset's image with the longest side `max_side` (§19.25.3).
pub fn render_tsx(bytes: &[u8], fetch: Fetch<'_>, max_side: u32) -> Result<Raster, RenderError> {
    guarded(|| {
        let ts = tiled_parse::parse_tsx(bytes).map_err(err)?;
        let img = ts
            .image
            .filter(|i| tiled_parse::ref_ok(&i.source))
            .ok_or_else(|| RenderError::Malformed("TSX without an image".into()))?;
        let data = fetch(img.source.trim())
            .map_err(|e| RenderError::Malformed(format!("tileset image: {e}")))?;
        let r = decode_image(&data, &img.source)?;
        Ok(scale_nearest(&r, max_side))
    })
}

/// One tileset ready to draw.
struct Sheet {
    firstgid: u32,
    tw: u32,
    th: u32,
    columns: u32,
    margin: u32,
    spacing: u32,
    count: u32,
    /// `<tileoffset>` in px.
    offset: (i32, i32),
    img: Raster,
}

impl Sheet {
    /// Source rectangle origin of local tile `id`, if inside the image.
    fn origin(&self, id: u32) -> Option<(u32, u32)> {
        if self.columns == 0 || (self.count > 0 && id >= self.count) {
            return None;
        }
        let (c, r) = (id % self.columns, id / self.columns);
        let x = self.margin as u64 + c as u64 * (self.tw + self.spacing) as u64;
        let y = self.margin as u64 + r as u64 * (self.th + self.spacing) as u64;
        (x + self.tw as u64 <= self.img.width as u64
            && y + self.th as u64 <= self.img.height as u64)
            .then_some((x as u32, y as u32))
    }
}

fn sheet_of(ts: &tiled_parse::Tileset, firstgid: u32, img: Raster) -> Option<Sheet> {
    let (tw, th) = (ts.tile_width, ts.tile_height);
    if tw == 0 || th == 0 {
        return None;
    }
    let columns = if ts.columns > 0 {
        ts.columns
    } else {
        let usable = img.width.saturating_sub(2 * ts.margin) + ts.spacing;
        usable / (tw + ts.spacing)
    };
    Some(Sheet {
        firstgid,
        tw,
        th,
        columns,
        margin: ts.margin,
        spacing: ts.spacing,
        count: ts.tile_count,
        offset: ts.tile_offset,
        img,
    })
}

fn blend(dst: &mut [u8], src: [u8; 4], opacity: f32) {
    let sa = (src[3] as f32 / 255.0) * opacity;
    if sa <= 0.0 {
        return;
    }
    let da = dst[3] as f32 / 255.0;
    let oa = sa + da * (1.0 - sa);
    for k in 0..3 {
        let c = (src[k] as f32 * sa + dst[k] as f32 * da * (1.0 - sa)) / oa;
        dst[k] = (c + 0.5).min(255.0) as u8;
    }
    dst[3] = (oa * 255.0 + 0.5).min(255.0) as u8;
}

/// Draw a TMX map with the longest side `max_side` (nearest downscale) (§19.25.3).
pub fn render_tmx(bytes: &[u8], fetch: Fetch<'_>, max_side: u32) -> Result<Raster, RenderError> {
    guarded(|| {
        let map =
            tiled_parse::parse_tmx(bytes, tiled_parse::DecodeOpts { keep: true }).map_err(err)?;
        let Some(proj) = tiled_parse::projection(&map) else {
            return Ok(crate::placeholder::placeholder("other", "TMX", max_side));
        };
        let (mtw, mth) = (map.tile_width as i64, map.tile_height as i64);
        if mtw <= 0 || mth <= 0 {
            return Err(RenderError::Malformed("TMX without a tile size".into()));
        }
        // Tilesets: external TSX and images through fetch, sorted by firstgid.
        let mut sheets: Vec<Sheet> = Vec::new();
        for r in &map.tilesets {
            let (ts, base): (tiled_parse::Tileset, String) = match (&r.source, &r.tileset) {
                (Some(src), _) => {
                    if !tiled_parse::ref_ok(src) {
                        continue;
                    }
                    let Ok(b) = fetch(src.trim()) else {
                        continue;
                    };
                    match tiled_parse::parse_tsx(&b) {
                        Ok(ts) => (ts, src.trim().to_owned()),
                        Err(_) => continue,
                    }
                }
                (None, Some(ts)) => (ts.clone(), String::new()),
                _ => continue,
            };
            let Some(img) = ts.image.as_ref().filter(|i| tiled_parse::ref_ok(&i.source)) else {
                continue;
            };
            let uri = if base.is_empty() {
                img.source.trim().to_owned()
            } else {
                tiled_parse::join(&base, &img.source)
            };
            let Ok(data) = fetch(&uri) else {
                continue;
            };
            let Ok(raster) = decode_image(&data, &uri) else {
                continue;
            };
            if let Some(s) = sheet_of(&ts, r.firstgid, raster) {
                sheets.push(s);
            }
        }
        sheets.sort_by_key(|s| s.firstgid);

        // The map rectangle in px (chunks of infinite maps can be anywhere).
        let Some((rx0, ry0, pw, ph)) = tiled_parse::map_rect(&map) else {
            return Err(RenderError::Empty);
        };
        if pw <= 0 || ph <= 0 {
            return Err(RenderError::Empty);
        }
        if pw as u64 > MAX_MAP_SIDE || ph as u64 > MAX_MAP_SIDE {
            return Err(RenderError::Limit("TMX map too large".into()));
        }
        let m = max_side.clamp(1, MAX_OUTPUT_SIDE) as f64;
        let s = m / pw.max(ph) as f64;
        let ow = ((pw as f64 * s).round() as u32).clamp(1, m as u32);
        let oh = ((ph as f64 * s).round() as u32).clamp(1, m as u32);
        // QA-10 D-3: the estimated draw cost at the output scale, before anything is drawn.
        if draw_estimate(&map, &sheets, s) > DRAW_BUDGET as f64 * ESTIMATE_SLACK {
            return Err(RenderError::Limit("TMX draw budget (estimate)".into()));
        }
        let mut out = Raster::new(ow, oh);
        let mut samples = 0u64;
        let mut drawn = 0u64;
        for l in &map.layers {
            if l.kind != "tile" || !l.effective_visible || l.opacity <= 0.0 {
                continue;
            }
            let mut draw = |cx: i64, cy: i64, raw: u32| -> Result<(), RenderError> {
                let gid = raw & GID_MASK;
                if gid == 0 {
                    return Ok(());
                }
                let Some(sh) = sheets.iter().rev().find(|s| s.firstgid <= gid) else {
                    return Ok(());
                };
                let Some((sx0, sy0)) = sh.origin(gid - sh.firstgid) else {
                    return Ok(());
                };
                let diag = raw & FLIP_D != 0;
                // Drawn size (swapped by the diagonal flip), anchored at the bottom-left of the
                // cell box, then shifted by the tile offset and the layer offset.
                let (dw, dh) = if diag { (sh.th, sh.tw) } else { (sh.tw, sh.th) };
                let (bx, by, _, bh) = tiled_parse::cell_box(&map, cx, cy);
                let px0 = (bx - rx0) as f64 + f64::from(sh.offset.0) + l.offset.0;
                let py0 =
                    (by + bh - i64::from(dh) - ry0) as f64 + f64::from(sh.offset.1) + l.offset.1;
                // Output rectangle (pixel centres inside the tile).
                let ox0 = ((px0 * s - 0.5).ceil() as i64).max(0);
                let oy0 = ((py0 * s - 0.5).ceil() as i64).max(0);
                let ox1 = (((px0 + f64::from(dw)) * s - 0.5).ceil() as i64).min(ow as i64);
                let oy1 = (((py0 + f64::from(dh)) * s - 0.5).ceil() as i64).min(oh as i64);
                if ox1 <= ox0 || oy1 <= oy0 {
                    return Ok(());
                }
                samples += ((ox1 - ox0) * (oy1 - oy0)) as u64 + 1;
                if samples > DRAW_BUDGET {
                    return Err(RenderError::Limit("TMX draw budget".into()));
                }
                drawn += 1;
                for oy in oy0..oy1 {
                    // Source pixel of this output pixel's centre, in the drawn tile.
                    let ty = (((oy as f64 + 0.5) / s) - py0).floor() as i64;
                    let ty = ty.clamp(0, dh as i64 - 1) as u32;
                    for ox in ox0..ox1 {
                        let tx = (((ox as f64 + 0.5) / s) - px0).floor() as i64;
                        let tx = tx.clamp(0, dw as i64 - 1) as u32;
                        // Undo the flips: H/V on the drawn tile, then the diagonal swap.
                        let mut x = tx;
                        let mut y = ty;
                        if raw & FLIP_H != 0 {
                            x = dw - 1 - x;
                        }
                        if raw & FLIP_V != 0 {
                            y = dh - 1 - y;
                        }
                        if diag {
                            std::mem::swap(&mut x, &mut y);
                        }
                        let so = (((sy0 + y) * sh.img.width + sx0 + x) * 4) as usize;
                        let px = [
                            sh.img.rgba[so],
                            sh.img.rgba[so + 1],
                            sh.img.rgba[so + 2],
                            sh.img.rgba[so + 3],
                        ];
                        let o = ((oy as u32 * ow + ox as u32) * 4) as usize;
                        blend(&mut out.rgba[o..o + 4], px, l.opacity);
                    }
                }
                Ok(())
            };
            for_each_cell(&map, proj, l, &mut draw)?;
        }
        if drawn == 0 {
            return Err(RenderError::Empty);
        }
        Ok(out)
    })
}

/// The draw cost of `map` at scale `s` as [`DRAW_BUDGET`] counts it, estimated before drawing
/// (QA-10 D-3): for every non-empty cell of a drawn layer, its tileset's tile area at the output
/// scale plus one for the tile (at most one when the tile is smaller than a pixel). Clipping is
/// ignored, so the estimate is high for tiles that leave the map rectangle. One pass over the
/// cells, counting per tileset.
fn draw_estimate(map: &tiled_parse::Map, sheets: &[Sheet], s: f64) -> f64 {
    if sheets.is_empty() {
        return 0.0;
    }
    let mut count = vec![0u64; sheets.len()];
    for l in &map.layers {
        if l.kind != "tile" || !l.effective_visible || l.opacity <= 0.0 {
            continue;
        }
        for c in &l.chunks {
            for &raw in &c.gids {
                let gid = raw & GID_MASK;
                if gid == 0 {
                    continue;
                }
                if let Some(k) = sheets.iter().rposition(|sh| sh.firstgid <= gid) {
                    count[k] += 1;
                }
            }
        }
    }
    sheets
        .iter()
        .zip(&count)
        .map(|(sh, n)| {
            let area = f64::from(sh.tw) * s * f64::from(sh.th) * s;
            *n as f64 * (area + area.min(1.0))
        })
        .sum()
}

/// The sort key of a cell within its layer (§19.26.6): orthogonal by `renderorder`, isometric by
/// (x + y, x), staggered and hexagonal by (box top, box left).
fn order_key(map: &tiled_parse::Map, proj: Projection, x: i64, y: i64) -> (i64, i64) {
    match proj {
        Projection::Orthogonal => match map.render_order.as_str() {
            "right-up" => (-y, x),
            "left-down" => (y, -x),
            "left-up" => (-y, -x),
            _ => (y, x),
        },
        Projection::Isometric => (x + y, x),
        Projection::Hex { .. } => {
            let (bx, by, _, _) = tiled_parse::cell_box(map, x, y);
            (by, bx)
        }
    }
}

/// Visit the cells of a tile layer in drawing order (§19.26.6). One chunk (every finite map) is
/// walked in place (orthogonal, isometric, and staggered/hexagonal whose boxes order rows
/// strictly); otherwise the non-empty cells are sorted by [`order_key`] (stable: ties in file
/// order).
fn for_each_cell(
    map: &tiled_parse::Map,
    proj: Projection,
    l: &tiled_parse::Layer,
    f: &mut dyn FnMut(i64, i64, u32) -> Result<(), RenderError>,
) -> Result<(), RenderError> {
    if let [c] = l.chunks.as_slice() {
        let (w, h) = (c.w as i64, c.h as i64);
        if (c.gids.len() as i64) < w * h {
            return Ok(());
        }
        let at = |x: i64, y: i64| c.gids[(y * w + x) as usize];
        match proj {
            Projection::Orthogonal => {
                let (rev_y, rev_x) = match map.render_order.as_str() {
                    "right-up" => (true, false),
                    "left-down" => (false, true),
                    "left-up" => (true, true),
                    _ => (false, false),
                };
                for j in 0..h {
                    let y = if rev_y { h - 1 - j } else { j };
                    for i in 0..w {
                        let x = if rev_x { w - 1 - i } else { i };
                        f(c.x + x, c.y + y, at(x, y))?;
                    }
                }
                return Ok(());
            }
            Projection::Isometric => {
                for d in 0..(w + h).saturating_sub(1) {
                    let x_lo = (d - h + 1).max(0);
                    let x_hi = d.min(w - 1);
                    for x in x_lo..=x_hi {
                        let y = d - x;
                        f(c.x + x, c.y + y, at(x, y))?;
                    }
                }
                return Ok(());
            }
            Projection::Hex { axis_x, .. } => {
                // In place when the boxes order rows strictly: axis y, rows `p` px apart (x
                // ascending within a row); axis x, rows `s` px apart with the shifted columns
                // `r` px lower (0 < r < s: the unshifted columns of a row first).
                let top = |x: i64, y: i64| tiled_parse::cell_box(map, x, y).1;
                let s = top(c.x, c.y + 1) - top(c.x, c.y);
                let (t0, t1) = (top(c.x, c.y), top(c.x + 1, c.y));
                let r = (t1 - t0).abs();
                let passes: &[Option<bool>] = if !axis_x || r == 0 {
                    &[None]
                } else {
                    &[Some(true), Some(false)]
                };
                if s > 0 && (!axis_x || r < s) {
                    // `Some(true)`: the columns as high as local column 0's parity says first
                    let col0_high = t0 <= t1;
                    for j in 0..h {
                        for pass in passes {
                            for i in 0..w {
                                let take = match pass {
                                    None => true,
                                    Some(first) => ((i % 2 == 0) == col0_high) == *first,
                                };
                                if take {
                                    f(c.x + i, c.y + j, at(i, j))?;
                                }
                            }
                        }
                    }
                    return Ok(());
                }
            }
        }
    }
    // (key, chunk, cell) in file order, then a stable sort by key (ties keep file order).
    let mut raw: Vec<((i64, i64), u32, u32)> = Vec::new();
    for (ci, c) in l.chunks.iter().enumerate() {
        let w = c.w as usize;
        if w == 0 {
            continue;
        }
        for (i, &g) in c.gids.iter().enumerate() {
            if g & GID_MASK == 0 {
                continue;
            }
            let (x, y) = (c.x + (i % w) as i64, c.y + (i / w) as i64);
            raw.push((order_key(map, proj, x, y), ci as u32, i as u32));
        }
    }
    let cells = sort_cells(raw);
    for (ci, i) in cells {
        let c = &l.chunks[ci as usize];
        let w = c.w as usize;
        let i = i as usize;
        f(c.x + (i % w) as i64, c.y + (i / w) as i64, c.gids[i])?;
    }
    Ok(())
}

/// The cells sorted by key, ties in their given (file) order. Keys whose ranges fit 31 and 32
/// bits (always, once the map rectangle is within 2^24 px) go through a stable LSD radix sort
/// (8-bit digits, constant digits skipped), linear in the cell count; others through a stable
/// comparison sort.
fn sort_cells(raw: Vec<((i64, i64), u32, u32)>) -> Vec<(u32, u32)> {
    let Some(a0) = raw.iter().map(|c| c.0 .0).min() else {
        return Vec::new();
    };
    let a1 = raw.iter().map(|c| c.0 .0).max().unwrap_or(a0);
    let b0 = raw.iter().map(|c| c.0 .1).min().unwrap_or(0);
    let b1 = raw.iter().map(|c| c.0 .1).max().unwrap_or(b0);
    let fits = a1.checked_sub(a0).is_some_and(|d| d < 1 << 31)
        && b1.checked_sub(b0).is_some_and(|d| d < 1 << 32);
    if !fits {
        let mut raw = raw;
        raw.sort_by_key(|c| c.0);
        return raw.into_iter().map(|(_, c, i)| (c, i)).collect();
    }
    let mut v: Vec<(u64, u32, u32)> = raw
        .into_iter()
        .map(|((a, b), c, i)| ((((a - a0) as u64) << 32) | (b - b0) as u64, c, i))
        .collect();
    let mut tmp = v.clone();
    for shift in (0..64).step_by(8) {
        let digit = |k: u64| ((k >> shift) & 0xFF) as usize;
        let first = digit(v[0].0);
        if v.iter().all(|e| digit(e.0) == first) {
            continue;
        }
        let mut count = [0usize; 256];
        for e in &v {
            count[digit(e.0)] += 1;
        }
        let mut sum = 0;
        for c in count.iter_mut() {
            let n = *c;
            *c = sum;
            sum += n;
        }
        for e in &v {
            let d = digit(e.0);
            tmp[count[d]] = *e;
            count[d] += 1;
        }
        std::mem::swap(&mut v, &mut tmp);
    }
    v.into_iter().map(|(_, c, i)| (c, i)).collect()
}
