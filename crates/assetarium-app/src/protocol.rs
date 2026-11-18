//! Custom protocols as plain functions over `http` types (§19.5.5). Owner: WP-61.
//!
//! * `pack`: `http://pack.localhost/{pack}/{rel}` on Windows, `pack://localhost/...` elsewhere;
//!   `asset_core::paths::serve_pack_request` with the current roots (S3 contract, §3 probe table).
//! * `thumb`: `http://thumb.localhost/{asset_id}/{size}?v=...` -> WebP/PNG from `PreviewService`.
//!   Cached thumbs answer at once; misses go to the thumbnail pool and answer when rendered.
//!   `Cache-Control: max-age=31536000, immutable` (the `v` token changes with the content).

use crate::AppCore;

/// `origin` is the page origin the shell saw (for `Access-Control-Allow-Origin`).
pub fn serve_pack(
    core: &AppCore,
    origin: &str,
    req: http::Request<Vec<u8>>,
) -> http::Response<Vec<u8>> {
    let _ = (core, origin, req);
    todo!("WP-61")
}

/// Answer through `respond` exactly once, possibly from a pool thread.
pub fn serve_thumb(
    core: &AppCore,
    req: http::Request<Vec<u8>>,
    respond: Box<dyn FnOnce(http::Response<Vec<u8>>) + Send>,
) {
    let _ = (core, req, respond);
    todo!("WP-61")
}
