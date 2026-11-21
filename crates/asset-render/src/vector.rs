//! SVG through resvg/usvg 0.48.1 (contract v5 §19.25.3). Owner: WP-72A (analyzer-engineer).
//!
//! `resources_dir = None`; the image href resolver accepts `data:` only (images over 16 Mpx or
//! 32 MiB dropped, checked from the header); external hrefs are never resolved. System fonts are
//! loaded once, lazily ([`SvgFonts::system`]); text is the only non-deterministic output.
//!
//! Before usvg sees the bytes, the pre-scan shared with `asset-analyze` refuses a DTD internal
//! subset or any `<!ENTITY`, nesting over 256, more than 500,000 elements or 20,000 `<use>`.
//! Nested SVG documents in `data:` images are dropped (only PNG, JPEG, GIF and WebP are kept).
//!
//! Image budget per render (WP-74A, FE-7 H3): usvg resolves an image once per instantiation
//! (every `<use>` that reaches it), and resvg decodes it at every draw. So each distinct
//! `data:` href of an `<image>` or `<feImage>` is decoded here once and replaced by a short
//! token before usvg parses the file; the resolver hands out the shared bytes for a token. At
//! most [`MAX_IMAGE_DECODES`] instantiations and [`MAX_TOTAL_IMAGE_PIXELS`] header pixels are
//! accepted per render, and at most [`MAX_TOTAL_IMAGE_BYTES`] of distinct decoded data; images
//! past the budget are dropped (the rest of the drawing stays). Drawing an image costs the
//! output pixels it covers (a bicubic fill), so the parsed tree's images may cover at most
//! [`MAX_IMAGE_DRAW_PIXELS`] output pixels: past that the file is parsed again keeping only the
//! images that fit, and refused if it still does not fit.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use base64::Engine as _;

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
/// Most image instantiations drawn per render (each is decoded when drawn).
pub const MAX_IMAGE_DECODES: u32 = 64;
/// Most header pixels over all image instantiations of one render (two 16 Mpx images).
pub const MAX_TOTAL_IMAGE_PIXELS: u64 = 32 * 1024 * 1024;
/// Most output pixels covered by the images of one render (one and a half 2048 px views).
pub const MAX_IMAGE_DRAW_PIXELS: f64 = 6.0 * 1024.0 * 1024.0;
/// Most distinct decoded `data:` bytes of one render.
pub const MAX_TOTAL_IMAGE_BYTES: usize = 32 * 1024 * 1024;
/// MIME type of the tokens that stand for pre-decoded images (`data:<this>;base64,<index>`).
const TOKEN_MIME: &str = "application/x-assetarium-image";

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

/// The image usvg may draw and its header pixels, or `None` (dropped).
fn image_kind(mime: &str, data: Arc<Vec<u8>>) -> Option<(usvg::ImageKind, u64)> {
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
    let kind = match fmt {
        image::ImageFormat::Png => usvg::ImageKind::PNG(data),
        image::ImageFormat::Jpeg => usvg::ImageKind::JPEG(data),
        image::ImageFormat::Gif => usvg::ImageKind::GIF(data),
        image::ImageFormat::WebP => usvg::ImageKind::WEBP(data),
        _ => return None,
    };
    Some((kind, (w as u64) * (h as u64)))
}

type Resolved = Option<(usvg::ImageKind, u64)>;

/// Images of one render: the pre-decoded `data:` hrefs (by token index), the ones usvg still
/// decodes itself (keyed by their bytes), and what has been spent.
#[derive(Clone)]
struct Images {
    /// Most instantiations accepted ([`MAX_IMAGE_DECODES`], lower on a second parse).
    cap: u32,
    tokens: Vec<Resolved>,
    other: HashMap<Arc<Vec<u8>>, Resolved>,
    bytes: usize,
    decodes: u32,
    pixels: u64,
    /// An image href was left for usvg to read (not UTF-8, or a malformed reference).
    untokenized: bool,
}

impl Default for Images {
    fn default() -> Self {
        Images {
            cap: MAX_IMAGE_DECODES,
            tokens: Vec::new(),
            other: HashMap::new(),
            bytes: 0,
            decodes: 0,
            pixels: 0,
            untokenized: false,
        }
    }
}

impl Images {
    /// Decode a `data:` URL as usvg does (attribute value after XML normalization), within the
    /// distinct-bytes budget.
    fn decode(&mut self, href: &str) -> Resolved {
        let url = data_url::DataUrl::process(href).ok()?;
        let (data, _) = url.decode_to_vec().ok()?;
        let mime = format!(
            "{}/{}",
            url.mime_type().type_.as_str(),
            url.mime_type().subtype.as_str()
        );
        self.admit(&mime, Arc::new(data))
    }

    fn admit(&mut self, mime: &str, data: Arc<Vec<u8>>) -> Resolved {
        if self.bytes.saturating_add(data.len()) > MAX_TOTAL_IMAGE_BYTES {
            return None;
        }
        let r = image_kind(mime, data.clone())?;
        self.bytes += data.len();
        Some(r)
    }

    /// One instantiation: the shared image while the budget lasts.
    fn resolve(&mut self, mime: &str, data: Arc<Vec<u8>>) -> Option<usvg::ImageKind> {
        let hit = if mime == TOKEN_MIME {
            let i = <[u8; 4]>::try_from(data.as_slice()).ok()?;
            self.tokens.get(u32::from_le_bytes(i) as usize)?.clone()
        } else if let Some(r) = self.other.get(&data) {
            r.clone()
        } else {
            let r = self.admit(mime, data.clone());
            self.other.insert(data, r.clone());
            r
        };
        let (kind, px) = hit?;
        if self.decodes >= self.cap || self.pixels.saturating_add(px) > MAX_TOTAL_IMAGE_PIXELS {
            return None;
        }
        self.decodes += 1;
        self.pixels += px;
        Some(kind)
    }
}

/// An attribute value as an XML parser hands it over: line ends normalized, tab, CR and LF as
/// spaces, then the five predefined entities and character references replaced (a DTD is
/// refused by the pre-scan, so there are no others). `None` when it is not UTF-8 or a
/// reference is malformed.
fn attribute_value(raw: &[u8]) -> Option<String> {
    let s = std::str::from_utf8(raw).ok()?;
    let s = s.replace("\r\n", " ").replace(['\t', '\n', '\r'], " ");
    if !s.contains('&') {
        return Some(s);
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s.as_str();
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let tail = &rest[i + 1..];
        let end = tail.find(';')?;
        let name = &tail[..end];
        let c = match name {
            "lt" => '<',
            "gt" => '>',
            "amp" => '&',
            "apos" => '\'',
            "quot" => '"',
            _ => {
                let n = if let Some(h) = name.strip_prefix("#x") {
                    u32::from_str_radix(h, 16).ok()?
                } else {
                    name.strip_prefix('#')?.parse::<u32>().ok()?
                };
                char::from_u32(n)?
            }
        };
        out.push(c);
        rest = &tail[end + 1..];
    }
    out.push_str(rest);
    Some(out)
}

/// True when `v` (an attribute value as parsed) is a `data:` URL for usvg.
fn is_data_url(v: &str) -> bool {
    let t = v.trim_start_matches(|c: char| c <= ' ');
    t.len() >= 5 && t.as_bytes()[..5].eq_ignore_ascii_case(b"data:")
}

/// `bytes` with every `data:` href found by the pre-scan replaced by a token, and the decoded
/// images the tokens stand for (each distinct href decoded once).
fn tokenize(bytes: &[u8], hrefs: &[(usize, usize)]) -> (Vec<u8>, Images) {
    let mut imgs = Images::default();
    let mut index: HashMap<&[u8], usize> = HashMap::new();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0usize;
    for &(s, e) in hrefs {
        if s < at || e > bytes.len() || s > e {
            continue;
        }
        let raw = &bytes[s..e];
        let i = match index.get(raw) {
            Some(i) => *i,
            None => {
                let Some(v) = attribute_value(raw) else {
                    imgs.untokenized = true;
                    continue;
                };
                if !is_data_url(&v) {
                    // an external href spelled with a reference: never resolved
                    continue;
                }
                let r = imgs.decode(&v);
                imgs.tokens.push(r);
                index.insert(raw, imgs.tokens.len() - 1);
                imgs.tokens.len() - 1
            }
        };
        out.extend_from_slice(&bytes[at..s]);
        out.extend_from_slice(b"data:");
        out.extend_from_slice(TOKEN_MIME.as_bytes());
        out.extend_from_slice(b";base64,");
        let token = base64::engine::general_purpose::STANDARD.encode((i as u32).to_le_bytes());
        out.extend_from_slice(token.as_bytes());
        at = e;
    }
    out.extend_from_slice(&bytes[at..]);
    (out, imgs)
}

/// Output pixels each image of `g` covers when drawn at scale `s` on a `w` x `h` output, in
/// tree order. Images under a clip path, mask, pattern or filter count the whole output.
fn image_areas(g: &usvg::Group, s: f64, w: f64, h: f64, sub: bool, out: &mut Vec<f64>) {
    for n in g.children() {
        match n {
            usvg::Node::Image(img) => {
                let a = if sub {
                    w * h
                } else {
                    let r = img.abs_bounding_box();
                    let x0 = (f64::from(r.left()) * s).clamp(0.0, w);
                    let x1 = (f64::from(r.right()) * s).clamp(0.0, w);
                    let y0 = (f64::from(r.top()) * s).clamp(0.0, h);
                    let y1 = (f64::from(r.bottom()) * s).clamp(0.0, h);
                    // a NaN edge counts the whole output
                    if [x0, x1, y0, y1].iter().all(|v| v.is_finite()) {
                        (x1 - x0) * (y1 - y0)
                    } else {
                        w * h
                    }
                };
                out.push(a);
            }
            usvg::Node::Group(c) => image_areas(c, s, w, h, sub, out),
            _ => {}
        }
        n.subroots(|r| image_areas(r, s, w, h, true, out));
    }
}

fn options(fonts: &SvgFonts, imgs: Images) -> usvg::Options<'static> {
    let imgs = Mutex::new(imgs);
    usvg::Options {
        resources_dir: None,
        fontdb: fonts.db.clone(),
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_data: Box::new(move |mime, data, _| {
                imgs.lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .resolve(mime, data)
            }),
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
    let scan = match svgscan::scan(bytes) {
        Ok(s) => s,
        Err(e) => {
            return Err(match e {
                svgscan::ScanError::Limit(l) => RenderError::Limit(format!("SVG {l}")),
                svgscan::ScanError::Dtd => RenderError::Unsupported("SVG with a DTD".into()),
                svgscan::ScanError::Svgz => RenderError::Unsupported("SVGZ".into()),
                svgscan::ScanError::Malformed(m) => RenderError::Malformed(format!("SVG {m}")),
            })
        }
    };
    let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let (bytes, imgs) = tokenize(bytes, &scan.data_hrefs);
        if imgs.untokenized && scan.uses > 0 {
            // usvg would decode such an image again for every instantiation.
            return Err(RenderError::Unsupported(
                "SVG image href that cannot be read, with <use>".into(),
            ));
        }
        let parse = |imgs: Images| {
            let opt = options(fonts, imgs);
            usvg::Tree::from_data(&bytes, &opt)
                .map_err(|e| RenderError::Malformed(format!("SVG: {e}")))
        };
        let mut tree = parse(imgs.clone())?;
        let size = tree.size();
        let (w, h) = (size.width() as f64, size.height() as f64);
        if !(w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0) {
            return Err(RenderError::Malformed("SVG without a size".into()));
        }
        let (ow, oh, s) = fit_size(w, h, max_side);
        let covered = |tree: &usvg::Tree| {
            let mut a = Vec::new();
            image_areas(tree.root(), s, f64::from(ow), f64::from(oh), false, &mut a);
            a
        };
        let areas = covered(&tree);
        if areas.iter().sum::<f64>() > MAX_IMAGE_DRAW_PIXELS {
            // Keep the leading images that fit (resolver order is document order) and check.
            let mut sum = 0.0;
            let fit = areas
                .iter()
                .take_while(|a| {
                    sum += **a;
                    sum <= MAX_IMAGE_DRAW_PIXELS
                })
                .count();
            tree = parse(Images {
                cap: fit as u32,
                ..imgs
            })?;
            if covered(&tree).iter().sum::<f64>() > MAX_IMAGE_DRAW_PIXELS {
                return Err(RenderError::Limit(
                    "SVG images cover too many output pixels".into(),
                ));
            }
        }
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
