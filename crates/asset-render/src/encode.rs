//! Encoders (§19.3.2). Owner: WP-42. Cache files are lossy WebP q80 (S2); contact sheets and MCP
//! images are PNG. If libwebp fails to build on Windows, `THUMB_FORMAT` becomes `Png` and
//! `RENDERER_VERSION` is bumped: nothing else changes.

use crate::Raster;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThumbFormat {
    Webp,
    Png,
}

pub const THUMB_FORMAT: ThumbFormat = ThumbFormat::Webp;
pub const WEBP_QUALITY: f32 = 80.0;
/// libwebp effort 0..6 (speed/size trade-off).
pub const WEBP_METHOD: i32 = 2;

impl ThumbFormat {
    pub fn ext(self) -> &'static str {
        match self {
            ThumbFormat::Webp => "webp",
            ThumbFormat::Png => "png",
        }
    }
    pub fn mime(self) -> &'static str {
        match self {
            ThumbFormat::Webp => "image/webp",
            ThumbFormat::Png => "image/png",
        }
    }
}

/// Encode for the thumbnail cache in [`THUMB_FORMAT`].
pub fn encode_thumb(r: &Raster) -> Vec<u8> {
    match THUMB_FORMAT {
        ThumbFormat::Png => encode_png(r),
        ThumbFormat::Webp => {
            if r.width == 0
                || r.height == 0
                || r.rgba.len() != r.width as usize * r.height as usize * 4
            {
                return encode_webp(&Raster::new(1, 1));
            }
            encode_webp(r)
        }
    }
}

fn encode_webp(r: &Raster) -> Vec<u8> {
    // Colour under fully transparent pixels is meaningless; zero it so the encoder does not
    // spend bits on it and decoded pixels compare equal.
    let mut rgba = r.rgba.clone();
    for p in rgba.chunks_exact_mut(4) {
        if p[3] == 0 {
            p[0] = 0;
            p[1] = 0;
            p[2] = 0;
        }
    }
    let enc = webp::Encoder::from_rgba(&rgba, r.width, r.height);
    // Method 2 (libwebp default is 4): about half the encode time for a visually equal thumbnail.
    match webp::WebPConfig::new() {
        Ok(mut cfg) => {
            cfg.quality = WEBP_QUALITY;
            cfg.method = WEBP_METHOD;
            match enc.encode_advanced(&cfg) {
                Ok(m) => m.to_vec(),
                Err(_) => enc.encode(WEBP_QUALITY).to_vec(),
            }
        }
        Err(_) => enc.encode(WEBP_QUALITY).to_vec(),
    }
}

/// PNG, fast compression (S2). Ancillary chunks: none.
pub fn encode_png(r: &Raster) -> Vec<u8> {
    use image::codecs::png::{CompressionType, FilterType, PngEncoder};
    use image::ImageEncoder;
    let mut out = Vec::new();
    let (w, h) = if r.rgba.len() == r.width as usize * r.height as usize * 4
        && r.width > 0
        && r.height > 0
    {
        (r.width, r.height)
    } else {
        (0, 0)
    };
    let blank = [0u8; 4];
    let (data, w, h): (&[u8], u32, u32) = if w == 0 {
        (&blank, 1, 1)
    } else {
        (&r.rgba, w, h)
    };
    let enc = PngEncoder::new_with_quality(&mut out, CompressionType::Fast, FilterType::Sub);
    if enc
        .write_image(data, w, h, image::ExtendedColorType::Rgba8)
        .is_err()
    {
        out.clear();
    }
    out
}

/// Cheap check that a cached thumbnail file is whole, without decoding it: a WebP's RIFF size
/// matches its length, a PNG ends in `IEND`. A truncated file (a crash or a full disk during
/// the write) fails it (FE-4 L3).
pub fn thumb_intact(bytes: &[u8]) -> bool {
    if bytes.starts_with(b"\x89PNG") {
        const IEND: &[u8] = b"\0\0\0\0IEND\xAE\x42\x60\x82";
        return bytes.len() >= 8 + IEND.len() && bytes.ends_with(IEND);
    }
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WEBP" {
        return false;
    }
    let declared = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]) as u64 + 8;
    // A RIFF body may carry one pad byte.
    bytes.len() as u64 == declared || bytes.len() as u64 == declared + 1
}

/// Decode a cached thumbnail back to RGBA (contact sheets are built from cached thumbs).
pub fn decode_thumb(bytes: &[u8]) -> Result<Raster, String> {
    let fmt = if bytes.starts_with(b"\x89PNG") {
        image::ImageFormat::Png
    } else {
        image::ImageFormat::WebP
    };
    let mut reader = image::ImageReader::with_format(std::io::Cursor::new(bytes), fmt);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    let img = reader.decode().map_err(|e| e.to_string())?.to_rgba8();
    Ok(Raster {
        width: img.width(),
        height: img.height(),
        rgba: img.into_raw(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncated_thumbnails_are_not_intact() {
        let mut r = Raster::new(32, 32);
        r.put(3, 3, [1, 2, 3, 255]);
        let webp = encode_thumb(&r);
        assert!(thumb_intact(&webp));
        let png = encode_png(&r);
        assert!(thumb_intact(&png));
        for cut in [0, 5, 11, webp.len() / 2, webp.len() - 1] {
            assert!(!thumb_intact(&webp[..cut]), "webp cut {cut}");
        }
        for cut in [0, 8, png.len() / 2, png.len() - 1] {
            assert!(!thumb_intact(&png[..cut]), "png cut {cut}");
        }
        assert!(!thumb_intact(b"not an image at all"));
    }
}
