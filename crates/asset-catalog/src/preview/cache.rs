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

// ------------------------------------------------------------------------------------------
// `cache.sqlite3` access for thumbnails, failures and analysis rows.
//
// All SQL of this crate's Phase 4 code is here. `asset-catalog` has no `rusqlite` dependency, so
// numbers are bound as decimal text: the columns have INTEGER affinity and SQLite converts them
// on insert and on comparison. Each function opens the cache itself (cheap: WAL, a version
// check), so no connection type has to be named or shared between threads. The cache is
// expendable (I6): callers treat any error here as a miss.
// ------------------------------------------------------------------------------------------

use std::collections::HashMap;

use asset_core::index::schema;
use asset_core::CoreError;

fn now() -> String {
    schema::unix_now().to_string()
}

/// The remembered failure reason of a render key, if any (§19.3.3).
pub(crate) fn failure_get(
    cache: &Path,
    key: &str,
    renderer_version: u32,
) -> Result<Option<String>, CoreError> {
    let conn = schema::open_cache(cache)?;
    let mut st =
        conn.prepare("SELECT reason FROM thumb_failures WHERE key = ?1 AND renderer_version = ?2")?;
    let mut rows = st.query_map([key.to_owned(), renderer_version.to_string()], |r| {
        r.get::<_, String>(0)
    })?;
    let out = match rows.next() {
        Some(r) => Some(r?),
        None => None,
    };
    drop(rows);
    drop(st);
    Ok(out)
}

pub(crate) fn failure_put(
    cache: &Path,
    key: &str,
    renderer_version: u32,
    reason: &str,
) -> Result<(), CoreError> {
    let conn = schema::open_cache(cache)?;
    conn.execute(
        "INSERT OR REPLACE INTO thumb_failures (key, renderer_version, reason, created_at) VALUES (?1, ?2, ?3, ?4)",
        [
            key.to_owned(),
            renderer_version.to_string(),
            reason.to_owned(),
            now(),
        ],
    )?;
    Ok(())
}

/// Record one cached thumbnail file (`file` is relative to the thumbs folder).
pub(crate) fn thumb_put(
    cache: &Path,
    key: &str,
    renderer_version: u32,
    size: u32,
    file: &str,
) -> Result<(), CoreError> {
    let conn = schema::open_cache(cache)?;
    conn.execute(
        "INSERT OR REPLACE INTO thumbs (blob, renderer_version, size, file, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
        [
            key.to_owned(),
            renderer_version.to_string(),
            size.to_string(),
            file.to_owned(),
            now(),
        ],
    )?;
    Ok(())
}

/// `(blob, analyzer) -> version` of every non-`refs` analysis row.
pub(crate) fn analysis_versions(cache: &Path) -> Result<HashMap<(String, String), i64>, CoreError> {
    let conn = schema::open_cache(cache)?;
    let mut st =
        conn.prepare("SELECT blob, analyzer, version FROM analysis WHERE analyzer <> ?1")?;
    let rows = st.query_map([schema::REFS_ANALYZER.to_owned()], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, i64>(2)?,
        ))
    })?;
    let mut out = HashMap::new();
    for r in rows {
        let (b, a, v) = r?;
        out.insert((b, a), v);
    }
    Ok(out)
}

/// One analysis row to write: `(blob, analyzer, version, json)`.
pub(crate) type AnalysisRow = (String, String, u32, String);

/// Write rows in one transaction.
pub(crate) fn analysis_put_many(cache: &Path, rows: &[AnalysisRow]) -> Result<(), CoreError> {
    if rows.is_empty() {
        return Ok(());
    }
    let conn = schema::open_cache(cache)?;
    conn.execute_batch("BEGIN IMMEDIATE")?;
    let created = now();
    let res: Result<(), CoreError> = (|| {
        let mut st = conn.prepare(
            "INSERT OR REPLACE INTO analysis (blob, analyzer, version, json, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
        )?;
        for (blob, analyzer, version, json) in rows {
            st.execute([
                blob.clone(),
                analyzer.clone(),
                version.to_string(),
                json.clone(),
                created.clone(),
            ])?;
        }
        Ok(())
    })();
    match res {
        Ok(()) => {
            conn.execute_batch("COMMIT")?;
            Ok(())
        }
        Err(e) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(e)
        }
    }
}

/// `(version, json)` of the `(blob, analyzer)` pairs, in order (`None` = no row).
pub(crate) fn analysis_get_many(
    cache: &Path,
    pairs: &[(String, String)],
) -> Result<Vec<Option<(i64, String)>>, CoreError> {
    let conn = schema::open_cache(cache)?;
    let mut st =
        conn.prepare("SELECT version, json FROM analysis WHERE blob = ?1 AND analyzer = ?2")?;
    let mut out = Vec::with_capacity(pairs.len());
    for (blob, analyzer) in pairs {
        let mut rows = st.query_map([blob.clone(), analyzer.clone()], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
        })?;
        out.push(match rows.next() {
            Some(r) => Some(r?),
            None => None,
        });
    }
    drop(st);
    Ok(out)
}

/// Write `bytes` to `path` atomically (temp file in the same folder, then rename). A lost race
/// against another writer of the same key is fine: both wrote the same bytes.
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension(format!(
        "tmp{}-{}",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::write(&tmp, bytes)?;
    match std::fs::rename(&tmp, path) {
        Ok(()) => Ok(()),
        Err(_) if path.is_file() => {
            let _ = std::fs::remove_file(&tmp);
            Ok(())
        }
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            Err(e)
        }
    }
}
