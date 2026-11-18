//! Dev bridge (§19.5.9): the app's commands and protocols over HTTP on 127.0.0.1 so the React UI
//! runs against a real catalog in a plain browser (Linux container, Playwright screenshots, the
//! VM). Not shipped in the installer. Owner: WP-61.
//!
//! Routes: `POST /api/{command}` (JSON args -> JSON, or bytes for `search`);
//! `GET /api/events?after=N` (long-poll, 25 s, returns `{next, events}`);
//! `GET /pack/{pack}/{rel}`; `GET /thumb/{id}/{size}`. CORS: only `allow_origin`. Binds loopback
//! only; refuses any other host. Write commands (`set_catalog`, `import_into_project`,
//! `tag_assets`, `update_settings`) only with `allow_writes`.

use std::sync::Arc;

use crate::{AppCore, AppError};

#[derive(Clone, Debug)]
pub struct BridgeOptions {
    /// `127.0.0.1:1430`
    pub addr: String,
    /// Vite dev origin, `http://localhost:1420`.
    pub allow_origin: String,
    pub allow_writes: bool,
}

/// Blocks until the process ends.
pub fn serve(core: Arc<AppCore>, opts: &BridgeOptions) -> Result<(), AppError> {
    let _ = (core, opts);
    todo!("WP-61")
}
