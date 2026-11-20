//! SVG through resvg/usvg 0.48.1 (contract v5 §19.25.3). Owner: WP-72A (analyzer-engineer).
//!
//! `resources_dir = None`; the image href resolver accepts `data:` only (images over 16 Mpx or
//! 32 MiB dropped, checked from the header); external hrefs are never resolved. System fonts are
//! loaded once, lazily ([`SvgFonts::system`]); text is the only non-deterministic output.
//!
//! Before usvg sees the bytes, the pre-scan shared with `asset-analyze` refuses a DTD internal
//! subset or any `<!ENTITY`, nesting over 256, more than 500,000 elements or 20,000 `<use>`.
//! Nested SVG documents in `data:` images are dropped (only PNG, JPEG, GIF and WebP are kept).

use std::sync::{Arc, OnceLock};

use resvg::tiny_skia;
use resvg::usvg;
use usvg::fontdb;

use crate::{Raster, RenderError};

#[allow(dead_code)]
#[path = "../../asset-analyze/src/parse/svgscan.rs"]
mod svgscan;

/// Largest `data:` image accepted (decoded bytes).
const MAX_IMAGE_BYTES: usize = 32 * 1024 * 1024;
/// Largest `data:` image accepted (pixels, from its header).
const MAX_IMAGE_PIXELS: u64 = 16 * 1024 * 1024;
/// Largest output side.
const MAX_OUTPUT_SIDE: u32 = 16_384;

/// The font database SVG text is drawn with (§19.25.3).
#[derive(Clone)]
pub struct SvgFonts {
    db: Arc<fontdb::Database>,
}

impl std::fmt::Debug for SvgFonts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "SvgFonts({} faces)", self.db.len())
    }
}

impl SvgFonts {
    /// This machine's fonts: a process-wide `OnceLock`, loaded on first use.
    pub fn system() -> SvgFonts {
        static DB: OnceLock<Arc<fontdb::Database>> = OnceLock::new();
        let db = DB.get_or_init(|| {
            let mut db = fontdb::Database::new();
            db.load_system_fonts();
            Arc::new(db)
        });
        SvgFonts { db: db.clone() }
    }

    /// No fonts: text is not drawn (tests, determinism).
    pub fn none() -> SvgFonts {
        static DB: OnceLock<Arc<fontdb::Database>> = OnceLock::new();
        let db = DB.get_or_init(|| Arc::new(fontdb::Database::new()));
        SvgFonts { db: db.clone() }
    }

    /// Number of font faces loaded.
    pub fn faces(&self) -> usize {
        self.db.len()
    }
}

/// The pre-scan refusal for `bytes`, as an analyzer reason (`refused:dtd`, `limit:depth`, ...);
/// `None` when the file may be handed to usvg.
pub fn refusal(bytes: &[u8]) -> Option<String> {
    svgscan::scan(bytes).err().map(|e| e.reason())
}

fn image_kind(mime: &str, data: Arc<Vec<u8>>) -> Option<usvg::ImageKind> {
    if data.len() > MAX_IMAGE_BYTES {
        return None;
    }
    let fmt = match mime {
        "image/png" => image::ImageFormat::Png,
        "image/jpeg" | "image/jpg" => image::ImageFormat::Jpeg,
        "image/gif" => image::ImageFormat::Gif,
        "image/webp" => image::ImageFormat::WebP,
        _ => image::guess_format(&data).ok()?,
    };
    // The header only: dimensions before anything is decoded.
    let (w, h) = image::ImageReader::with_format(std::io::Cursor::new(data.as_slice()), fmt)
        .into_dimensions()
        .ok()?;
    if w == 0 || h == 0 || (w as u64) * (h as u64) > MAX_IMAGE_PIXELS {
        return None;
    }
    match fmt {
        image::ImageFormat::Png => Some(usvg::ImageKind::PNG(data)),
        image::ImageFormat::Jpeg => Some(usvg::ImageKind::JPEG(data)),
        image::ImageFormat::Gif => Some(usvg::ImageKind::GIF(data)),
        image::ImageFormat::WebP => Some(usvg::ImageKind::WEBP(data)),
        _ => None,
    }
}

fn options(fonts: &SvgFonts) -> usvg::Options<'static> {
    usvg::Options {
        resources_dir: None,
        fontdb: fonts.db.clone(),
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_data: Box::new(|mime, data, _| image_kind(mime, data)),
            resolve_string: Box::new(|_, _| None),
        },
        ..usvg::Options::default()
    }
}

/// Premultiplied tiny-skia pixels to a straight-alpha [`Raster`].
pub(crate) fn from_pixmap(p: &tiny_skia::Pixmap) -> Raster {
    let mut r = Raster::new(p.width(), p.height());
    for (o, px) in r.rgba.chunks_exact_mut(4).zip(p.pixels()) {
        let c = px.demultiply();
        o.copy_from_slice(&[c.red(), c.green(), c.blue(), c.alpha()]);
    }
    r
}

/// Output size for an intrinsic `w` x `h` with the longest side `max_side`.
pub(crate) fn fit_size(w: f64, h: f64, max_side: u32) -> (u32, u32, f64) {
    let m = max_side.clamp(1, MAX_OUTPUT_SIDE) as f64;
    let s = m / w.max(h);
    let ow = (w * s).round().clamp(1.0, m) as u32;
    let oh = (h * s).round().clamp(1.0, m) as u32;
    (ow, oh, s)
}

/// Rasterize an SVG so its longest side is `max_side`, transparent background (§19.25.3).
pub fn render_svg(bytes: &[u8], max_side: u32, fonts: &SvgFonts) -> Result<Raster, RenderError> {
    if let Err(e) = svgscan::scan(bytes) {
        return Err(match e {
            svgscan::ScanError::Limit(l) => RenderError::Limit(format!("SVG {l}")),
            svgscan::ScanError::Dtd => RenderError::Unsupported("SVG with a DTD".into()),
            svgscan::ScanError::Svgz => RenderError::Unsupported("SVGZ".into()),
            svgscan::ScanError::Malformed(m) => RenderError::Malformed(format!("SVG {m}")),
        });
    }
    let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let opt = options(fonts);
        let tree = usvg::Tree::from_data(bytes, &opt)
            .map_err(|e| RenderError::Malformed(format!("SVG: {e}")))?;
        let size = tree.size();
        let (w, h) = (size.width() as f64, size.height() as f64);
        if !(w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0) {
            return Err(RenderError::Malformed("SVG without a size".into()));
        }
        let (ow, oh, s) = fit_size(w, h, max_side);
        let mut pix = tiny_skia::Pixmap::new(ow, oh)
            .ok_or_else(|| RenderError::Limit("SVG output size".into()))?;
        let t = tiny_skia::Transform::from_scale(s as f32, s as f32);
        resvg::render(&tree, t, &mut pix.as_mut());
        Ok(from_pixmap(&pix))
    }));
    match run {
        Ok(r) => r,
        Err(_) => Err(RenderError::Malformed(
            "renderer panicked on this file".into(),
        )),
    }
}
