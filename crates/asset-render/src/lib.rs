//! CPU thumbnail renderer and contact sheets (Phase 4). Owner: analyzer-engineer (WP-42).
//! Contract: `docs/implementation-plan.md` §19.3 (contract v5). Only the lead edits this file.
//!
//! Pure functions: bytes (and a fetch for referenced files) in, pixels out. No file I/O, no
//! fonts from the system, no GPU, no threads. Identical input gives identical pixels. One
//! exception (contract v5 §19.25.3): SVG text uses the machine's fonts through
//! `vector::SvgFonts::system()`, loaded once by fontdb; nothing else here reads a file.

pub mod encode;
pub mod font_sample;
pub mod glyphs;
pub mod image2d;
pub mod model;
pub mod placeholder;
pub mod raster;
pub mod sheet;
pub mod waveform;
// WP-72A (contract v5 §19.25.3)
pub mod drawing;
pub mod material;
pub mod mesh;
pub mod swf;
pub mod tilemap;
pub mod vector;
// WP-76A1 (contract v5 §19.26.2, §19.26.3)
pub mod blend;
pub mod fbx;

pub use raster::Raster;

/// Bump when any renderer's pixels change; part of every thumbnail cache key (§19.3.2).
pub const RENDERER_VERSION: u32 = 1;

/// Thumbnail sizes the cache holds (longest side, px). Requests snap up to the next size.
pub const THUMB_SIZES: [u32; 4] = [64, 128, 256, 512];

/// View sizes (longest side, px) for the raster viewer (contract v5 §19.25.3): rendered on
/// demand, never by `thumbs` jobs, encoded as PNG and served only for viewer kind `raster`.
pub const VIEW_SIZES: [u32; 2] = [1024, 2048];

/// SWF frame sizes (longest side, px) for the raster viewer's scrubber (contract v5 §19.26.5):
/// rendered on demand on the thumbnail pool, never by `thumbs` jobs, encoded as PNG; a frame
/// request must name one of these exactly (no snapping).
pub const FRAME_SIZES: [u32; 2] = [512, 1024];

/// Same contract as `asset_analyze::Fetch`.
pub type Fetch<'a> = &'a dyn Fn(&str) -> Result<Vec<u8>, String>;

#[derive(Debug, thiserror::Error, Clone, PartialEq, Eq)]
pub enum RenderError {
    #[error("limit: {0}")]
    Limit(String),
    #[error("malformed: {0}")]
    Malformed(String),
    #[error("unsupported: {0}")]
    Unsupported(String),
    #[error("empty: nothing visible to render")]
    Empty,
}

/// `size` snapped up to a [`THUMB_SIZES`] entry (512 for anything larger).
pub fn snap_size(size: u32) -> u32 {
    THUMB_SIZES
        .iter()
        .copied()
        .find(|s| *s >= size)
        .unwrap_or(512)
}
