//! 2D thumbnails (§19.3.4). Owner: WP-42.
//!
//! Fit inside `size`×`size`, keep aspect, never upscale beyond 8×. Nearest-neighbour when the
//! scale factor is an integer >= 1 or the source is <= 64 px on its longest side (pixel art);
//! otherwise a triangle (bilinear) filter when shrinking. Animated GIF/WebP: first frame.

use crate::{Raster, RenderError};
use image::{imageops, ImageBuffer, ImageFormat, Rgba};
use std::io::Cursor;

const MAX_UPSCALE: f64 = 8.0;

/// Images above this many pixels are decoded one at a time per process (FE-4 M4): a decode of a
/// 32 Mpx image peaks near 0.5 GB, and a batch runs one per worker thread.
pub const BIG_DECODE_PIXELS: u64 = 8 * 1024 * 1024;
/// Big decodes allowed at once, process-wide.
const BIG_DECODE_PERMITS: usize = 1;

/// A counting semaphore (std has none).
pub(crate) struct Gate {
    free: std::sync::Mutex<usize>,
    cv: std::sync::Condvar,
}

pub(crate) struct Permit<'a>(&'a Gate);

impl Gate {
    pub(crate) const fn new(permits: usize) -> Gate {
        Gate {
            free: std::sync::Mutex::new(permits),
            cv: std::sync::Condvar::new(),
        }
    }

    pub(crate) fn acquire(&self) -> Permit<'_> {
        let mut free = self.free.lock().unwrap_or_else(|p| p.into_inner());
        while *free == 0 {
            free = self.cv.wait(free).unwrap_or_else(|p| p.into_inner());
        }
        *free -= 1;
        Permit(self)
    }
}

impl Drop for Permit<'_> {
    fn drop(&mut self) {
        let mut free = self.0.free.lock().unwrap_or_else(|p| p.into_inner());
        *free += 1;
        self.0.cv.notify_one();
    }
}

static BIG_DECODES: Gate = Gate::new(BIG_DECODE_PERMITS);

fn format_for(bytes: &[u8], ext: &str) -> Option<ImageFormat> {
    let by_ext = match ext.trim_start_matches('.').to_ascii_lowercase().as_str() {
        "png" => Some(ImageFormat::Png),
        "jpg" | "jpeg" | "jpe" => Some(ImageFormat::Jpeg),
        "gif" => Some(ImageFormat::Gif),
        "webp" => Some(ImageFormat::WebP),
        "bmp" => Some(ImageFormat::Bmp),
        "tga" => Some(ImageFormat::Tga),
        _ => None,
    };
    // Trust content over a wrong extension when the content is recognisable.
    match image::guess_format(bytes) {
        Ok(f)
            if matches!(
                f,
                ImageFormat::Png
                    | ImageFormat::Jpeg
                    | ImageFormat::Gif
                    | ImageFormat::WebP
                    | ImageFormat::Bmp
            ) =>
        {
            Some(f)
        }
        _ => by_ext,
    }
}

fn reader(bytes: &[u8], fmt: ImageFormat, max_pixels: u64) -> image::ImageReader<Cursor<&[u8]>> {
    let mut r = image::ImageReader::with_format(Cursor::new(bytes), fmt);
    let mut limits = image::Limits::default();
    // Decoder allocation cap: the RGBA8 size of the largest image we accept, plus slack.
    limits.max_alloc = Some(max_pixels.saturating_mul(8).max(1 << 20));
    r.limits(limits);
    r
}

/// `max_pixels` is checked from the header before decoding.
pub fn thumb_image(
    bytes: &[u8],
    ext: &str,
    size: u32,
    max_pixels: u64,
) -> Result<Raster, RenderError> {
    let (full, _permit) = decode_guarded(bytes, ext, max_pixels)?;
    // The permit is held through the resize, which copies the image again.
    Ok(fit(&full, size))
}

/// Full decode to RGBA8 (for the app's sheet slicer previews and grid detection callers).
pub fn decode_rgba(bytes: &[u8], ext: &str, max_pixels: u64) -> Result<Raster, RenderError> {
    decode_guarded(bytes, ext, max_pixels).map(|(r, _)| r)
}

fn decode_guarded(
    bytes: &[u8],
    ext: &str,
    max_pixels: u64,
) -> Result<(Raster, Option<Permit<'static>>), RenderError> {
    let fmt = format_for(bytes, ext)
        .ok_or_else(|| RenderError::Unsupported(format!("image format .{ext}")))?;
    let (w, h) = reader(bytes, fmt, max_pixels)
        .into_dimensions()
        .map_err(|e| RenderError::Malformed(e.to_string()))?;
    if w == 0 || h == 0 {
        return Err(RenderError::Malformed("empty image".into()));
    }
    let pixels = (w as u64).saturating_mul(h as u64);
    if pixels > max_pixels {
        return Err(RenderError::Limit(format!(
            "image {w}x{h} exceeds {max_pixels} pixels"
        )));
    }
    let permit = (pixels > BIG_DECODE_PIXELS).then(|| BIG_DECODES.acquire());
    let img = reader(bytes, fmt, max_pixels)
        .decode()
        .map_err(|e| RenderError::Malformed(e.to_string()))?
        // `into_rgba8` moves an RGBA8 decode instead of copying it (FE-8 H3: the copy doubled
        // the transient peak of a 16 Mpx texture); other layouts convert exactly as before.
        .into_rgba8();
    Ok((
        Raster {
            width: img.width(),
            height: img.height(),
            rgba: img.into_raw(),
        },
        permit,
    ))
}

/// Width and height from the header only (nothing is decoded), with the same format rule and
/// decoder limits as [`decode_rgba`].
pub(crate) fn dimensions(bytes: &[u8], max_pixels: u64) -> Result<(u32, u32), RenderError> {
    let fmt =
        format_for(bytes, "").ok_or_else(|| RenderError::Unsupported("image format".into()))?;
    reader(bytes, fmt, max_pixels)
        .into_dimensions()
        .map_err(|e| RenderError::Malformed(e.to_string()))
}

/// Scale an existing raster to fit `size` with the same filter rule.
pub fn fit(src: &Raster, size: u32) -> Raster {
    let (w, h) = (src.width, src.height);
    if w == 0 || h == 0 || size == 0 || src.rgba.len() != w as usize * h as usize * 4 {
        return Raster::new(0, 0);
    }
    let scale = (size as f64 / w as f64).min(size as f64 / h as f64);
    let longest = w.max(h);
    let integer_up = scale >= 1.0 && (scale - scale.round()).abs() < 1e-9;
    if scale >= 1.0 {
        let s = scale.min(MAX_UPSCALE);
        if integer_up || longest <= 64 {
            // Pixel art: whole-number block scale, nearest.
            let f = (s.floor() as u32).max(1);
            return nearest_up(src, f);
        }
        // Non-integer upscale of a larger image: bilinear, capped at 8x.
        let (nw, nh) = (
            ((w as f64 * s).round() as u32).max(1),
            ((h as f64 * s).round() as u32).max(1),
        );
        return triangle(src, nw, nh);
    }
    let (nw, nh) = (
        ((w as f64 * scale).round() as u32).max(1),
        ((h as f64 * scale).round() as u32).max(1),
    );
    if longest <= 64 {
        // Tiny source and a smaller target (size < 64 never happens for cached sizes); keep it crisp.
        return nearest_to(src, nw, nh);
    }
    triangle(src, nw, nh)
}

fn nearest_up(src: &Raster, f: u32) -> Raster {
    let (w, h) = (src.width as usize, src.height as usize);
    let f = f as usize;
    let mut out = Raster::new((w * f) as u32, (h * f) as u32);
    let ow = w * f;
    for y in 0..h * f {
        let sy = y / f;
        for x in 0..ow {
            let s = (sy * w + x / f) * 4;
            let o = (y * ow + x) * 4;
            out.rgba[o..o + 4].copy_from_slice(&src.rgba[s..s + 4]);
        }
    }
    out
}

fn nearest_to(src: &Raster, nw: u32, nh: u32) -> Raster {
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

/// Triangle filter on premultiplied alpha (no dark fringes around transparent pixels).
fn triangle(src: &Raster, nw: u32, nh: u32) -> Raster {
    let mut pm = src.rgba.clone();
    for p in pm.chunks_exact_mut(4) {
        let a = p[3] as u32;
        if a != 255 {
            for c in p.iter_mut().take(3) {
                *c = ((*c as u32 * a + 127) / 255) as u8;
            }
        }
    }
    let buf: ImageBuffer<Rgba<u8>, Vec<u8>> =
        ImageBuffer::from_raw(src.width, src.height, pm).expect("sized above");
    let res = imageops::resize(&buf, nw, nh, imageops::FilterType::Triangle);
    let mut out = res.into_raw();
    for p in out.chunks_exact_mut(4) {
        let a = p[3] as u32;
        if a == 0 {
            p[0] = 0;
            p[1] = 0;
            p[2] = 0;
        } else if a != 255 {
            for c in p.iter_mut().take(3) {
                *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    Raster {
        width: nw,
        height: nh,
        rgba: out,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn gate_admits_at_most_its_permits() {
        static G: Gate = Gate::new(2);
        let (now, peak) = (AtomicUsize::new(0), AtomicUsize::new(0));
        std::thread::scope(|s| {
            for _ in 0..8 {
                s.spawn(|| {
                    for _ in 0..20 {
                        let _p = G.acquire();
                        let n = now.fetch_add(1, Ordering::SeqCst) + 1;
                        peak.fetch_max(n, Ordering::SeqCst);
                        std::thread::sleep(std::time::Duration::from_micros(200));
                        now.fetch_sub(1, Ordering::SeqCst);
                    }
                });
            }
        });
        assert_eq!(peak.load(Ordering::SeqCst), 2);
        assert_eq!(now.load(Ordering::SeqCst), 0);
    }
}
