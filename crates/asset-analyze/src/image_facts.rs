//! PNG / JPG / WebP / GIF / BMP / TGA facts (§19.2.4). Owner: WP-41. The header is read first;
//! `max_pixels` / `max_side` are checked before any decode.

use serde::{Deserialize, Serialize};

use crate::{AnalysisEnvelope, AnalysisStatus, IndexFacts, Limits};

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

fn format_of(bytes: &[u8], ext: &str) -> Option<image::ImageFormat> {
    use image::ImageFormat as F;
    if let Ok(f) = image::guess_format(bytes) {
        return Some(f);
    }
    // TGA has no magic number: the extension decides.
    match ext {
        "tga" => Some(F::Tga),
        _ => None,
    }
}

fn format_name(f: image::ImageFormat) -> &'static str {
    use image::ImageFormat as F;
    match f {
        F::Png => "png",
        F::Jpeg => "jpeg",
        F::WebP => "webp",
        F::Gif => "gif",
        F::Bmp => "bmp",
        F::Tga => "tga",
        _ => "other",
    }
}

/// GIF frames counted from the block structure, without decoding (bounded by `max`).
fn gif_frames(b: &[u8], max: u32) -> (u32, bool) {
    if b.len() < 13 {
        return (0, false);
    }
    let mut p = 13usize;
    if b[10] & 0x80 != 0 {
        p += 3 * (1usize << ((b[10] & 7) + 1));
    }
    let mut frames = 0u32;
    let skip_sub = |mut p: usize| -> Option<usize> {
        loop {
            let n = *b.get(p)? as usize;
            p += 1;
            if n == 0 {
                return Some(p);
            }
            p += n;
        }
    };
    while let Some(&t) = b.get(p) {
        match t {
            0x21 => match skip_sub(p + 2) {
                Some(n) => p = n,
                None => break,
            },
            0x2C => {
                frames += 1;
                if frames >= max {
                    return (frames, true);
                }
                let Some(&flags) = b.get(p + 9) else { break };
                p += 10;
                if flags & 0x80 != 0 {
                    p += 3 * (1usize << ((flags & 7) + 1));
                }
                p += 1; // LZW minimum code size
                match skip_sub(p) {
                    Some(n) => p = n,
                    None => break,
                }
            }
            _ => break,
        }
    }
    (frames, false)
}

/// Animated WebP frames: `ANMF` chunks at the top level of the RIFF container.
fn webp_frames(b: &[u8], max: u32) -> (u32, bool) {
    let mut p = 12usize;
    let mut frames = 0u32;
    while p + 8 <= b.len() {
        let size = u32::from_le_bytes([b[p + 4], b[p + 5], b[p + 6], b[p + 7]]) as usize;
        if &b[p..p + 4] == b"ANMF" {
            frames += 1;
            if frames >= max {
                return (frames, true);
            }
        }
        p = match p.checked_add(8 + size + (size & 1)) {
            Some(n) => n,
            None => break,
        };
    }
    (frames.max(1), false)
}

fn distinct_colours(rgba: &[u8]) -> Option<u32> {
    let mut set = std::collections::HashSet::new();
    for p in rgba.chunks_exact(4) {
        set.insert(u32::from_le_bytes([p[0], p[1], p[2], p[3]]));
        if set.len() > 256 {
            return None;
        }
    }
    Some(set.len() as u32)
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
    use image::ImageDecoder;
    let fail = |r: &str| crate::failed("image", crate::versions::IMAGE, r);
    if bytes.len() as u64 > limits.max_file_bytes {
        return fail("limit:file_bytes");
    }
    let ext = ext.to_ascii_lowercase();
    let Some(fmt) = format_of(bytes, &ext) else {
        return fail("unsupported");
    };
    if !matches!(
        fmt,
        image::ImageFormat::Png
            | image::ImageFormat::Jpeg
            | image::ImageFormat::WebP
            | image::ImageFormat::Gif
            | image::ImageFormat::Bmp
            | image::ImageFormat::Tga
    ) {
        return fail("unsupported");
    }
    let mut reader = image::ImageReader::with_format(std::io::Cursor::new(bytes), fmt);
    let mut ilim = image::Limits::default();
    ilim.max_image_width = Some(limits.max_side);
    ilim.max_image_height = Some(limits.max_side);
    ilim.max_alloc = Some(limits.max_pixels.saturating_mul(8));
    reader.limits(ilim);
    // Header only: dimensions and colour type, before anything is allocated for pixels.
    let mut decoder = match reader.into_decoder() {
        Ok(d) => d,
        Err(image::ImageError::Limits(_)) => return fail("limit:pixels"),
        Err(_) => return fail("malformed"),
    };
    let (w, h) = decoder.dimensions();
    if w == 0 || h == 0 {
        return fail("malformed");
    }
    if (w as u64) * (h as u64) > limits.max_pixels || w.max(h) > limits.max_side {
        return fail("limit:pixels");
    }
    let ct = decoder.color_type();
    let mut f = ImageFacts {
        format: format_name(fmt).into(),
        width: w,
        height: h,
        has_alpha: ct.has_alpha(),
        bit_depth: if fmt == image::ImageFormat::Png && bytes.len() > 24 {
            bytes[24]
        } else {
            (ct.bits_per_pixel() / ct.channel_count().max(1) as u16) as u8
        },
        frames: 1,
        ..Default::default()
    };
    let mut partial = false;
    match fmt {
        image::ImageFormat::Gif => {
            let (n, cut) = gif_frames(bytes, limits.max_frames);
            f.frames = n.max(1);
            partial |= cut;
        }
        image::ImageFormat::WebP => {
            let (n, cut) = webp_frames(bytes, limits.max_frames);
            f.frames = n;
            partial |= cut;
        }
        _ => {}
    }
    let _ = decoder.set_limits({
        let mut l = image::Limits::default();
        l.max_image_width = Some(limits.max_side);
        l.max_image_height = Some(limits.max_side);
        l.max_alloc = Some(limits.max_pixels.saturating_mul(8));
        l
    });
    let mut reason = None;
    let mut index = IndexFacts {
        width: Some(w),
        height: Some(h),
        ..Default::default()
    };
    match image::DynamicImage::from_decoder(decoder) {
        Ok(img) => {
            let rgba = img.to_rgba8();
            f.alpha_used = rgba.chunks_exact(4).any(|p| p[3] < 255);
            f.palette_colours = distinct_colours(&rgba);
            let hints = crate::sheet::GridHints {
                sizes: tile_hints,
                name,
            };
            f.grid = crate::sheet::detect_grid(&rgba, w, h, &hints);
            // The index sees a grid only at confidence >= 0.9 (WP-44's sheet rule); weaker
            // grids stay in `facts.grid` with their `confidence`.
            if let Some(g) = f.grid.as_ref().filter(|g| g.confidence >= 0.9) {
                index.cells = Some(g.cols.saturating_mul(g.rows));
                if g.tile_w == g.tile_h {
                    index.tile_size = Some(g.tile_w);
                }
            }
        }
        Err(_) => {
            // The header was fine, the pixel data was not: keep what the header gave.
            partial = true;
            reason = Some("decode_failed".to_owned());
        }
    }
    let status = if partial {
        if reason.is_none() {
            reason = Some("limit:frames".to_owned());
        }
        AnalysisStatus::Partial
    } else {
        AnalysisStatus::Ok
    };
    crate::limits::envelope("image", crate::versions::IMAGE, status, reason, index, &f)
}
