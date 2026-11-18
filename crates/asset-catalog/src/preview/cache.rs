//! Thumbnail cache layout (§19.3.2): `<data>/thumbs/<k0k1>/<key-hex>-r<rv>-s<size>.<ext>`, where
//! `<k0k1>` are the first two hex characters of the key's hash, plus one `cache.sqlite3` `thumbs`
//! row per file. Atomic writes (temp + rename; a lost race is fine). Owner: WP-43.

use std::path::{Path, PathBuf};

/// `<index dir>/thumbs` (moves with `--index`, like `staging/`, §18 4.7).
pub fn thumbs_dir(index_db: &Path) -> PathBuf {
    index_db
        .parent()
        .map(|p| p.join("thumbs"))
        .unwrap_or_else(|| PathBuf::from("thumbs"))
}

/// File name for a render key. `key` is `b3:<hex>`, `rk:<hex>` or `ph:<media>:<badge>`; the file
/// name uses BLAKE3(key) hex so it is always a safe name.
pub fn thumb_path(dir: &Path, key: &str, renderer_version: u32, size: u32, ext: &str) -> PathBuf {
    let h = blake3::hash(key.as_bytes()).to_hex();
    dir.join(&h[..2])
        .join(format!("{h}-r{renderer_version}-s{size}.{ext}"))
}
