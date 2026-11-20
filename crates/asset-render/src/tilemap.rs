//! Tiled maps and tilesets (contract v5 §19.25.3). Owner: WP-72A (analyzer-engineer).
//!
//! Orthogonal TMX maps (layers in order, visible/opacity, flip flags); other orientations give
//! the `TMX` placeholder. Tileset files and images only through `fetch`.
//!
//! The map is drawn straight at the output scale (nearest), never at full size first: every tile
//! is mapped to its output rectangle and each output pixel samples the tile's source pixel. A
//! tile taller or wider than the map grid is anchored bottom-left in its cell, as Tiled draws it.
//! The TMX/TSX parser is shared with `asset-analyze` (`#[path]`).

use crate::{Fetch, Raster, RenderError};

#[allow(dead_code)]
#[path = "../../asset-analyze/src/parse/tiled.rs"]
mod tiled_parse;

use tiled_parse::{FLIP_D, FLIP_H, FLIP_V, GID_MASK};

/// Largest output side.
const MAX_OUTPUT_SIDE: u32 = 16_384;
/// Largest tileset image (pixels).
const MAX_IMAGE_PIXELS: u64 = 64 * 1024 * 1024;
/// Most output pixels written over all tiles (overlapping layers count each time).
const MAX_SAMPLES: u64 = 256 * 1024 * 1024;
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
        if map.orientation != "orthogonal" {
            return Ok(crate::placeholder::placeholder("other", "TMX", max_side));
        }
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

        // Map bounds in cells (chunks of infinite maps can be anywhere).
        let (mut x0, mut y0, mut x1, mut y1) = (i64::MAX, i64::MAX, i64::MIN, i64::MIN);
        if map.infinite {
            for l in map.layers.iter().filter(|l| l.kind == "tile") {
                for c in &l.chunks {
                    x0 = x0.min(c.x);
                    y0 = y0.min(c.y);
                    x1 = x1.max(c.x + c.w as i64);
                    y1 = y1.max(c.y + c.h as i64);
                }
            }
        } else {
            (x0, y0, x1, y1) = (0, 0, map.width as i64, map.height as i64);
        }
        if x1 <= x0 || y1 <= y0 {
            return Err(RenderError::Empty);
        }
        let (pw, ph) = ((x1 - x0) * mtw, (y1 - y0) * mth);
        if pw as u64 > MAX_MAP_SIDE || ph as u64 > MAX_MAP_SIDE {
            return Err(RenderError::Limit("TMX map too large".into()));
        }
        let m = max_side.clamp(1, MAX_OUTPUT_SIDE) as f64;
        let s = m / pw.max(ph) as f64;
        let ow = ((pw as f64 * s).round() as u32).clamp(1, m as u32);
        let oh = ((ph as f64 * s).round() as u32).clamp(1, m as u32);
        let mut out = Raster::new(ow, oh);
        let mut samples = 0u64;
        let mut drawn = 0u64;
        for l in &map.layers {
            if l.kind != "tile" || !l.effective_visible || l.opacity <= 0.0 {
                continue;
            }
            for c in &l.chunks {
                for (i, &raw) in c.gids.iter().enumerate() {
                    let gid = raw & GID_MASK;
                    if gid == 0 {
                        continue;
                    }
                    let Some(sh) = sheets.iter().rev().find(|s| s.firstgid <= gid) else {
                        continue;
                    };
                    let Some((sx0, sy0)) = sh.origin(gid - sh.firstgid) else {
                        continue;
                    };
                    let diag = raw & FLIP_D != 0;
                    // Drawn size (swapped by the diagonal flip) and cell anchor (bottom-left).
                    let (dw, dh) = if diag { (sh.th, sh.tw) } else { (sh.tw, sh.th) };
                    let cx = c.x + (i as i64 % c.w as i64) - x0;
                    let cy = c.y + (i as i64 / c.w as i64) - y0;
                    let px0 = cx * mtw;
                    let py0 = (cy + 1) * mth - dh as i64;
                    // Output rectangle (pixel centres inside the tile).
                    let ox0 = ((px0 as f64 * s - 0.5).ceil() as i64).max(0);
                    let oy0 = ((py0 as f64 * s - 0.5).ceil() as i64).max(0);
                    let ox1 = (((px0 + dw as i64) as f64 * s - 0.5).ceil() as i64).min(ow as i64);
                    let oy1 = (((py0 + dh as i64) as f64 * s - 0.5).ceil() as i64).min(oh as i64);
                    if ox1 <= ox0 || oy1 <= oy0 {
                        continue;
                    }
                    samples += ((ox1 - ox0) * (oy1 - oy0)) as u64;
                    if samples > MAX_SAMPLES {
                        return Err(RenderError::Limit("TMX draw budget".into()));
                    }
                    drawn += 1;
                    for oy in oy0..oy1 {
                        // Source pixel of this output pixel's centre, in the drawn tile.
                        let ty = (((oy as f64 + 0.5) / s) - py0 as f64).floor() as i64;
                        let ty = ty.clamp(0, dh as i64 - 1) as u32;
                        for ox in ox0..ox1 {
                            let tx = (((ox as f64 + 0.5) / s) - px0 as f64).floor() as i64;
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
                }
            }
        }
        if drawn == 0 {
            return Err(RenderError::Empty);
        }
        Ok(out)
    })
}
