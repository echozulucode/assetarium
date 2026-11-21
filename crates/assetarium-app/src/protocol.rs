//! Custom protocols as plain functions over `http` types (§19.5.5). Owner: WP-61.
//!
//! * `pack`: `http://pack.localhost/{pack}/{rel}` on Windows, `pack://localhost/...` elsewhere;
//!   `asset_core::paths::serve_pack_request` with the current roots (S3 contract, §3 probe table).
//! * `thumb`: `http://thumb.localhost/{asset_id}/{size}?v=...` -> WebP/PNG from `PreviewService`.
//!   Cached thumbs answer at once; misses go to the thumbnail pool and answer when rendered.
//!   `Cache-Control: max-age=31536000, immutable` (the `v` token changes with the content).
//!
//!   View sizes 1024 and 2048 (contract v5 §19.25.3) answer PNG for `raster`-viewer assets only
//!   (any other asset: 404); they are rendered on demand, never by `thumbs` jobs.
//!
//!   SWF frames (contract v5 §19.26.5): `/{asset_id}/{size}?f={frame}&v=...`, `size` exactly 512
//!   or 1024 (anything else with `f`: 400, never snapped); 404 unless the asset is an SWF of at
//!   least 2 frames and `frame` is in its sample. PNG, cached per frame, rendered on demand on the
//!   pool (requests coalesce on asset, size and frame), never by `thumbs` jobs.
//!
//! The `v` token is [`thumb_token`]: a digest of the render key and the served bytes, so it is
//! content-addressed and also changes when the renderer version changes (the key does not carry
//! it). A request whose `v` is not the token of what is served (an empty `v` from a card whose
//! token is not known yet, or an old one) gets the bytes with `Cache-Control: no-cache`, and so
//! does every placeholder that marks a problem (FE-7 M2: only renders and `no_preview`
//! placeholders are [`cacheable`]), so a WebView never pins a thumbnail under a URL that later
//! means different content.

use http::{header, HeaderValue, Method, Request, Response, StatusCode};

use asset_catalog::preview::Thumb;

use crate::thumbs::DROPPED;
use crate::AppCore;

/// Thumbnail sizes (§19.3.2); a request snaps up, anything above 512 is 512.
pub const THUMB_SIZES: [u32; 4] = [64, 128, 256, 512];

pub const IMMUTABLE: &str = "max-age=31536000, immutable";

/// View sizes of the `raster` viewer (`asset_render::VIEW_SIZES`, contract v5 §19.25.3): exact
/// values only, never snapped to.
pub const VIEW_SIZES: [u32; 2] = asset_catalog::preview::VIEW_SIZES;

/// A request size: a view size as it is, anything else snapped to a thumbnail size.
pub fn request_size(px: u32) -> u32 {
    if VIEW_SIZES.contains(&px) {
        px
    } else {
        snap_size(px)
    }
}

pub fn snap_size(px: u32) -> u32 {
    THUMB_SIZES
        .iter()
        .copied()
        .find(|s| *s >= px)
        .unwrap_or(512)
}

/// Cache-busting token of a thumbnail: the render key's 12-hex version
/// (`asset_catalog::preview::key_version`, the same value as `RasterViewDto.version` and a
/// card's `thumbVersion`, contract v5 §19.25.8 item 4 and §19.25.9 item 1). The key covers every input of the
/// pixels and the version the renderer, so a URL with this token always means the same bytes;
/// what was drawn without a passing input is never cacheable (see [`cacheable`]).
pub fn thumb_token(t: &Thumb) -> String {
    asset_catalog::preview::key_version(&t.key)
}

/// A thumbnail whose URL may be cached for good: the flag `PreviewService` sets (FE-7 M2). Only
/// a render and the `no_preview` placeholder of a source without a renderer are fixed by the
/// render key; every placeholder that marks a problem (`io_error`, `refused`, `unavailable`, a
/// failed render, remembered or not, a tombstone) and a picture drawn while a companion was
/// unavailable can change under the same key and token, so they are served `no-cache`. After
/// `thumbs --force` turns a failure into a picture, the WebView therefore fetches again.
pub fn cacheable(t: &Thumb) -> bool {
    t.cacheable
}

/// `{pack}/{rel}` with each segment percent-encoded (RFC 3986 unreserved characters kept), the
/// form `PackFile.packPath` carries and `serve_pack_request` decodes once.
pub fn pack_path(pack: &str, rel: &str) -> String {
    std::iter::once(pack)
        .chain(rel.split('/'))
        .map(encode_segment)
        .collect::<Vec<_>>()
        .join("/")
}

pub fn encode_segment(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn plain(status: StatusCode, msg: &str) -> Response<Vec<u8>> {
    let body = msg.as_bytes().to_vec();
    let mut r = Response::new(body);
    *r.status_mut() = status;
    let h = r.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/plain; charset=utf-8"),
    );
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    if status == StatusCode::METHOD_NOT_ALLOWED {
        h.insert(header::ALLOW, HeaderValue::from_static("GET, HEAD"));
    }
    if status == StatusCode::SERVICE_UNAVAILABLE {
        h.insert(header::RETRY_AFTER, HeaderValue::from_static("1"));
    }
    r
}

/// `origin` is the page origin the shell saw (for `Access-Control-Allow-Origin`).
pub fn serve_pack(
    core: &AppCore,
    origin: &str,
    req: http::Request<Vec<u8>>,
) -> http::Response<Vec<u8>> {
    match core.inner.session() {
        Some(s) => asset_core::paths::serve_pack_request(&s.reader.roots(), origin, req),
        None => {
            let mut r = plain(StatusCode::SERVICE_UNAVAILABLE, "no catalog");
            let h = r.headers_mut();
            if let Ok(v) = HeaderValue::from_str(origin) {
                h.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, v);
            }
            h.insert(header::VARY, HeaderValue::from_static("Origin"));
            r
        }
    }
}

/// Frame sizes of the SWF scrubber (`asset_render::FRAME_SIZES`, contract v5 §19.26.5): exact
/// values only, never snapped to.
pub const FRAME_SIZES: [u32; 2] = [512, 1024];

/// A parsed `thumb` request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThumbRequest {
    pub id: String,
    /// Snapped thumbnail size, view size, or (with `frame`) the exact frame size.
    pub size: u32,
    /// The `v` token as sent.
    pub v: Option<String>,
    /// `f`: an SWF frame (1-based).
    pub frame: Option<u32>,
}

/// `/{asset_id}/{size}` with the `v` and `f` query parameters; `None` is a bad request (400).
/// With `f`, `size` must be one of [`FRAME_SIZES`] exactly and `f` a decimal number in its one
/// canonical form: no sign and no leading zero (`f=0001` is refused, QA-10; `f=0` parses and the
/// service answers 404), so one frame has one URL.
pub fn parse_thumb_request(path: &str, query: Option<&str>) -> Option<ThumbRequest> {
    let path = path.strip_prefix('/')?;
    let mut it = path.split('/');
    let id = it.next()?;
    let size: u32 = it.next()?.parse().ok()?;
    if it.next().is_some() || id.is_empty() || id.len() > 64 || size == 0 {
        return None;
    }
    // IDs and handles never need escaping in a URL; anything else is not ours.
    if !id
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    {
        return None;
    }
    let param = |name: &str| {
        query.and_then(|q| {
            q.split('&')
                .find_map(|kv| kv.strip_prefix(name).and_then(|r| r.strip_prefix('=')))
        })
    };
    // Tokens are hex digits, so the raw query value needs no decoding.
    let v = param("v").map(str::to_owned);
    let frame = match param("f") {
        None => None,
        Some(f) => {
            if f.is_empty() || f.len() > 9 || !f.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            if f.len() > 1 && f.starts_with('0') {
                return None;
            }
            if !FRAME_SIZES.contains(&size) {
                return None;
            }
            Some(f.parse().ok()?)
        }
    };
    Some(ThumbRequest {
        id: id.to_owned(),
        size: if frame.is_some() {
            size
        } else {
            request_size(size)
        },
        v,
        frame,
    })
}

fn parse_thumb(req: &Request<Vec<u8>>) -> Option<ThumbRequest> {
    parse_thumb_request(req.uri().path(), req.uri().query())
}

pub(crate) fn thumb_response(t: &Thumb, v: Option<&str>, head: bool) -> Response<Vec<u8>> {
    let token = thumb_token(t);
    let len = t.bytes.len();
    let mut r = Response::new(if head { Vec::new() } else { t.bytes.clone() });
    let h = r.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static(t.mime));
    h.insert(header::CONTENT_LENGTH, HeaderValue::from(len));
    let pinned_ok = cacheable(t);
    h.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(if pinned_ok && v == Some(token.as_str()) {
            IMMUTABLE
        } else {
            "no-cache"
        }),
    );
    // The token names the key, not the bytes: a problem placeholder and the picture that later
    // replaces it share it, so only a pinned response carries it as an entity tag.
    if pinned_ok {
        if let Ok(e) = HeaderValue::from_str(&format!("\"{token}\"")) {
            h.insert(header::ETAG, e);
        }
    }
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    r
}

/// Error text from the pool or the source (`<kind>: <message>`) to a status.
fn error_status(e: &str) -> StatusCode {
    if e.starts_with(DROPPED) || e.starts_with("unavailable") || e.starts_with("no_catalog") {
        StatusCode::SERVICE_UNAVAILABLE
    } else if e.starts_with("not_found") {
        StatusCode::NOT_FOUND
    } else {
        StatusCode::INTERNAL_SERVER_ERROR
    }
}

/// Answer through `respond` exactly once, possibly from a pool thread.
pub fn serve_thumb(
    core: &AppCore,
    req: http::Request<Vec<u8>>,
    respond: Box<dyn FnOnce(http::Response<Vec<u8>>) + Send>,
) {
    let head = match *req.method() {
        Method::GET => false,
        Method::HEAD => true,
        _ => return respond(plain(StatusCode::METHOD_NOT_ALLOWED, "method not allowed")),
    };
    let Some(ThumbRequest { id, size, v, frame }) = parse_thumb(&req) else {
        return respond(plain(StatusCode::BAD_REQUEST, "bad thumbnail request"));
    };
    let Some(s) = core.inner.session() else {
        return respond(plain(StatusCode::SERVICE_UNAVAILABLE, "no catalog"));
    };
    if s.reader.snapshot().row_of(&id).is_none() {
        return respond(plain(StatusCode::NOT_FOUND, "unknown asset"));
    }
    if let Some(frame) = frame {
        return serve_frame(core, &s, id, size, frame, v, head, respond);
    }
    let view = VIEW_SIZES.contains(&size);
    let cached = crate::commands::guarded("thumbnail cache", || {
        if view {
            s.thumbs.cached_view(&s.reader, &id, size)
        } else {
            s.thumbs.cached(&s.reader, &id, size)
        }
        .map_err(crate::commands::cat_err)
    });
    match cached {
        Ok(Some(t)) => {
            if !view {
                core.inner.remember_token(&id, &t);
            }
            respond(thumb_response(&t, v.as_deref(), head))
        }
        Ok(None) => core.inner.pool.request(
            &id,
            size,
            Box::new(move |r| match r {
                Ok(t) => respond(thumb_response(&t, v.as_deref(), head)),
                Err(e) => respond(plain(error_status(&e), &e)),
            }),
        ),
        Err(e) => {
            let text = e.to_string();
            respond(plain(error_status(&text), &text))
        }
    }
}

/// An SWF frame (contract v5 §19.26.5): from the cache on this thread, else from the pool.
#[allow(clippy::too_many_arguments)]
fn serve_frame(
    core: &AppCore,
    s: &crate::commands::Session,
    id: String,
    size: u32,
    frame: u32,
    v: Option<String>,
    head: bool,
    respond: Box<dyn FnOnce(http::Response<Vec<u8>>) + Send>,
) {
    // Frames are 1-based; 0 is in no sample (and is the pool's "no frame").
    if frame == 0 {
        return respond(plain(StatusCode::NOT_FOUND, "not_found: frames start at 1"));
    }
    let cached = crate::commands::guarded("frame cache", || {
        s.thumbs
            .cached_frame(&s.reader, &id, size, frame)
            .map_err(crate::commands::cat_err)
    });
    match cached {
        Ok(Some(t)) => respond(thumb_response(&t, v.as_deref(), head)),
        Ok(None) => core.inner.pool.request_frame(
            &id,
            size,
            frame,
            Box::new(move |r| match r {
                Ok(t) => respond(thumb_response(&t, v.as_deref(), head)),
                Err(e) => respond(plain(error_status(&e), &e)),
            }),
        ),
        Err(e) => {
            let text = e.to_string();
            respond(plain(error_status(&text), &text))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_requests_parse() {
        let p = |path: &str, q: Option<&str>| parse_thumb_request(path, q);
        let r = p("/ast_aaaaaaaa/512", Some("f=7&v=abc")).unwrap();
        assert_eq!(
            (r.size, r.frame, r.v.as_deref()),
            (512, Some(7), Some("abc"))
        );
        assert_eq!(
            p("/ast_aaaaaaaa/1024", Some("v=x&f=1")).unwrap().frame,
            Some(1)
        );
        for size in [256, 2048, 1000, 64, 513] {
            assert_eq!(
                p(&format!("/ast_aaaaaaaa/{size}"), Some("f=3")),
                None,
                "{size}"
            );
        }
        for f in [
            "",
            "x",
            "-1",
            "1.5",
            "1234567890",
            "+3",
            "0001",
            "01",
            "00",
            "007",
        ] {
            assert_eq!(
                p("/ast_aaaaaaaa/512", Some(&format!("f={f}"))),
                None,
                "{f:?}"
            );
        }
        // Without `f` sizes snap as before, and a parameter that only starts with `f` is not it.
        let r = p("/ast_aaaaaaaa/1000", Some("fx=3")).unwrap();
        assert_eq!((r.size, r.frame), (512, None));
        assert_eq!(p("/ast_aaaaaaaa/1024", None).unwrap().size, 1024);
        // Frame 0 parses; the service answers 404 (it is in no sample).
        assert_eq!(p("/ast_aaaaaaaa/512", Some("f=0")).unwrap().frame, Some(0));
    }

    #[test]
    fn sizes_snap_up() {
        assert_eq!(snap_size(1), 64);
        assert_eq!(snap_size(64), 64);
        assert_eq!(snap_size(65), 128);
        assert_eq!(snap_size(200), 256);
        assert_eq!(snap_size(4000), 512);
    }

    #[test]
    fn view_sizes_pass_unsnapped() {
        assert_eq!(request_size(1024), 1024);
        assert_eq!(request_size(2048), 2048);
        assert_eq!(request_size(1000), 512);
        assert_eq!(request_size(4096), 512);
        assert_eq!(request_size(100), 128);
    }

    #[test]
    fn pack_paths_encode_each_segment() {
        assert_eq!(
            pack_path("dungeon", "Dungeon Pack/a b%c/x#y?.glb"),
            "dungeon/Dungeon%20Pack/a%20b%25c/x%23y%3F.glb"
        );
        assert_eq!(pack_path("p", "é.png"), "p/%C3%A9.png");
    }

    #[test]
    fn tokens_are_stable_and_short() {
        let t = |key: &str, bytes: &[u8], problem: Option<&str>| Thumb {
            bytes: bytes.to_vec(),
            mime: "image/webp",
            key: key.into(),
            placeholder: problem.is_some(),
            problem: problem.map(str::to_owned),
            cacheable: problem.is_none(),
        };
        let a = t("b3:abc", b"x", None);
        assert_eq!(thumb_token(&a), thumb_token(&a.clone()));
        assert_ne!(thumb_token(&a), thumb_token(&t("b3:abd", b"x", None)));
        // The token is the key's version (§19.25.8 item 4): the same for any bytes of one key.
        assert_eq!(
            thumb_token(&a),
            asset_catalog::preview::key_version("b3:abc")
        );
        assert_eq!(thumb_token(&a), thumb_token(&t("b3:abc", b"y", None)));
        assert_eq!(thumb_token(&a).len(), 12);
    }

    /// FE-7 M2: the header follows the service's flag, never a list of problem names. Only a
    /// render or a `no_preview` placeholder is pinned; every problem placeholder is `no-cache`
    /// and carries no entity tag, even when `v` is the key's token.
    #[test]
    fn only_cacheable_thumbs_are_pinned() {
        let t = |problem: Option<&str>, cacheable: bool| Thumb {
            bytes: b"x".to_vec(),
            mime: "image/webp",
            key: "rk:1".into(),
            placeholder: problem.is_some(),
            problem: problem.map(str::to_owned),
            cacheable,
        };
        let token = thumb_token(&t(None, true));
        let cc = |th: &Thumb| {
            let r = thumb_response(th, Some(&token), false);
            (
                r.headers()[header::CACHE_CONTROL]
                    .to_str()
                    .unwrap()
                    .to_owned(),
                r.headers().contains_key(header::ETAG),
            )
        };
        assert_eq!(cc(&t(None, true)), (IMMUTABLE.to_owned(), true));
        assert_eq!(
            cc(&t(Some("no_preview:fbx"), true)),
            (IMMUTABLE.to_owned(), true)
        );
        for p in [
            "io_error",
            "refused",
            "unavailable",
            "unavailable:companion",
            "changed_on_disk",
            "no_hash",
            "limit:file_bytes",
            "decode: bad accessor",
            "tombstoned",
        ] {
            let th = t(Some(p), false);
            assert!(!cacheable(&th), "{p}");
            assert_eq!(cc(&th), ("no-cache".to_owned(), false), "{p}");
        }
    }
}
