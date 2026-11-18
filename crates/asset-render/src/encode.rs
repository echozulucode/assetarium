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
    let _ = r;
    todo!("WP-42")
}

/// PNG, fast compression (S2). Ancillary chunks: none.
pub fn encode_png(r: &Raster) -> Vec<u8> {
    let _ = r;
    todo!("WP-42")
}

/// Decode a cached thumbnail back to RGBA (contact sheets are built from cached thumbs).
pub fn decode_thumb(bytes: &[u8]) -> Result<Raster, String> {
    let _ = bytes;
    todo!("WP-42")
}
