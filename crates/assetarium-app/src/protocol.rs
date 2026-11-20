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
//! The `v` token is [`thumb_token`]: a digest of the render key and the served bytes, so it is
//! content-addressed and also changes when the renderer version changes (the key does not carry
//! it). A request whose `v` is not the token of what is served (an empty `v` from a card whose
//! token is not known yet, or an old one) gets the bytes with `Cache-Control: no-cache`, and so
//! does a placeholder for a transient problem (`unavailable`, `changed_on_disk`, `no_hash`:
//! the file may come back), so a WebView never pins a thumbnail under a URL that later means
//! different content.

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
/// card's `thumbVersion`, contract v5 §19.25.8 item 4). The key covers every input of the
/// pixels and the version the renderer, so a URL with this token always means the same bytes;
/// what was drawn without a passing input is never cacheable (see [`cacheable`]).
pub fn thumb_token(t: &Thumb) -> String {
    asset_catalog::preview::key_version(&t.key)
}

/// Problems of WP-43 placeholders that are not stored and may resolve on the next request.
pub const TRANSIENT_PROBLEMS: [&str; 3] = ["unavailable", "changed_on_disk", "no_hash"];

/// A thumbnail whose URL may be cached for good: a render, an unsupported-format placeholder or
/// a remembered render failure (stable until the renderer changes, which changes the token).
/// Not a placeholder for a transient problem, and not a picture drawn while a companion was
/// unavailable (`unavailable:companion`): the token names the key, not the bytes, so such a
/// picture must never be pinned under it.
pub fn cacheable(t: &Thumb) -> bool {
    !t.problem
        .as_deref()
        .is_some_and(|p| TRANSIENT_PROBLEMS.contains(&p) || p.starts_with("unavailable"))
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

/// `/{asset_id}/{size}` and the `v` query parameter.
fn parse_thumb(req: &Request<Vec<u8>>) -> Option<(String, u32, Option<String>)> {
    let path = req.uri().path().strip_prefix('/')?;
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
    // Tokens are hex digits, so the raw query value needs no decoding.
    let v = req
        .uri()
        .query()
        .and_then(|q| q.split('&').find_map(|kv| kv.strip_prefix("v=")))
        .map(str::to_owned);
    Some((id.to_owned(), request_size(size), v))
}

pub(crate) fn thumb_response(t: &Thumb, v: Option<&str>, head: bool) -> Response<Vec<u8>> {
    let token = thumb_token(t);
    let len = t.bytes.len();
    let mut r = Response::new(if head { Vec::new() } else { t.bytes.clone() });
    let h = r.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static(t.mime));
    h.insert(header::CONTENT_LENGTH, HeaderValue::from(len));
    h.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(if cacheable(t) && v == Some(token.as_str()) {
            IMMUTABLE
        } else {
            "no-cache"
        }),
    );
    if let Ok(e) = HeaderValue::from_str(&format!("\"{token}\"")) {
        h.insert(header::ETAG, e);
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
    let Some((id, size, v)) = parse_thumb(&req) else {
        return respond(plain(StatusCode::BAD_REQUEST, "bad thumbnail request"));
    };
    let Some(s) = core.inner.session() else {
        return respond(plain(StatusCode::SERVICE_UNAVAILABLE, "no catalog"));
    };
    if s.reader.snapshot().row_of(&id).is_none() {
        return respond(plain(StatusCode::NOT_FOUND, "unknown asset"));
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

#[cfg(test)]
mod tests {
    use super::*;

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
        // A picture drawn without a companion is shown, never pinned.
        let mut partial = t("rk:1", b"x", None);
        partial.problem = Some("unavailable:companion".into());
        assert!(!cacheable(&partial));
        assert!(cacheable(&a));
        assert!(cacheable(&t("ph:model:FBX", b"x", Some("no_preview:fbx"))));
        assert!(cacheable(&t("rk:1", b"x", Some("decode: bad accessor"))));
        for p in TRANSIENT_PROBLEMS {
            assert!(!cacheable(&t("rk:1", b"x", Some(p))), "{p}");
            let r = thumb_response(
                &t("rk:1", b"x", Some(p)),
                Some(&thumb_token(&t("rk:1", b"x", Some(p)))),
                false,
            );
            assert_eq!(r.headers()[header::CACHE_CONTROL], "no-cache");
        }
    }
}
