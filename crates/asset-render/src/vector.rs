//! SVG through resvg/usvg 0.48.1 (contract v5 §19.25.3). Owner: WP-72A (analyzer-engineer).
//!
//! `resources_dir = None`; the image href resolver accepts `data:` only (images over 16 Mpx or
//! 32 MiB dropped, checked from the header); external hrefs are never resolved. System fonts are
//! loaded once, lazily ([`SvgFonts::system`]); text is the only non-deterministic output.

use crate::{Raster, RenderError};

/// The font database SVG text is drawn with (§19.25.3).
#[derive(Clone, Debug)]
pub struct SvgFonts {
    _private: (),
}

impl SvgFonts {
    /// This machine's fonts: a process-wide `OnceLock`, loaded on first use.
    pub fn system() -> SvgFonts {
        todo!("WP-72A: §19.25.3 SvgFonts::system")
    }

    /// No fonts: text is not drawn (tests, determinism).
    pub fn none() -> SvgFonts {
        todo!("WP-72A: §19.25.3 SvgFonts::none")
    }
}

/// Rasterize an SVG so its longest side is `max_side`, transparent background (§19.25.3).
pub fn render_svg(_bytes: &[u8], _max_side: u32, _fonts: &SvgFonts) -> Result<Raster, RenderError> {
    todo!("WP-72A: §19.25.3 vector::render_svg")
}
