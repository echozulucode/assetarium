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

/// File of an SWF frame (contract v5 §19.26.5): `{h}-r{rv}-s{size}-f{frame}.png`, beside the
/// render key's thumbnails (`h` = BLAKE3 of the render key, as in [`thumb_path`]).
pub fn frame_path(dir: &Path, key: &str, renderer_version: u32, size: u32, frame: u32) -> PathBuf {
    let h = blake3::hash(key.as_bytes()).to_hex();
    dir.join(&h[..2])
        .join(format!("{h}-r{renderer_version}-s{size}-f{frame}.png"))
}

// ------------------------------------------------------------------------------------------
// `cache.sqlite3` access for thumbnails, failures and analysis rows.
//
// All SQL of this crate's Phase 4 code is here. `asset-catalog` has no `rusqlite` dependency, so
// numbers are bound as decimal text: the columns have INTEGER affinity and SQLite converts them
// on insert and on comparison. Each function opens the cache itself (cheap: WAL, a version
// check) unless the calling thread holds a [`Session`], which keeps one connection open for a
// worker's whole run. The cache is expendable (I6): callers treat any error here as a miss.
// ------------------------------------------------------------------------------------------

use std::any::Any;
use std::cell::RefCell;
use std::collections::HashMap;

use asset_core::index::schema;
use asset_core::CoreError;

fn now() -> String {
    schema::unix_now().to_string()
}

thread_local! {
    /// The calling thread's open cache connection while a [`Session`] is alive.
    static SESSION: RefCell<Option<(PathBuf, Box<dyn Any>)>> = const { RefCell::new(None) };
}

/// Keeps one `cache.sqlite3` connection open for the calling thread (FE-4 L1): a worker that
/// serves thousands of thumbnails opens the cache once, not once per lookup. The connection is
/// closed when the guard drops, so a cache file replaced between runs is never held stale. A
/// thread without a session opens the cache per call, as before.
pub(crate) struct Session;

impl Session {
    pub(crate) fn open(cache: &Path) -> Session {
        if let Ok(conn) = schema::open_cache(cache) {
            SESSION.with(|s| *s.borrow_mut() = Some((cache.to_path_buf(), Box::new(conn))));
        }
        Session
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        SESSION.with(|s| *s.borrow_mut() = None);
    }
}

/// Run `f` on the session connection for `cache`, or on a fresh one. `open` is
/// `schema::open_cache`; passing it is what names the connection type (this crate has no
/// `rusqlite` dependency), and it must come before the closure.
fn with_conn<C: 'static, R>(
    cache: &Path,
    open: fn(&Path) -> Result<C, CoreError>,
    f: impl FnOnce(&C) -> Result<R, CoreError>,
) -> Result<R, CoreError> {
    let taken = SESSION.with(|s| {
        let mut b = s.borrow_mut();
        if b.as_ref().is_some_and(|(p, _)| p == cache) {
            b.take()
        } else {
            None
        }
    });
    if let Some((path, boxed)) = taken {
        if let Ok(conn) = boxed.downcast::<C>() {
            let r = f(&conn);
            SESSION.with(|s| *s.borrow_mut() = Some((path, conn as Box<dyn Any>)));
            return r;
        }
    }
    let conn = open(cache)?;
    f(&conn)
}

/// The remembered failure reason of a render key, if any (§19.3.3).
pub(crate) fn failure_get(
    cache: &Path,
    key: &str,
    renderer_version: u32,
) -> Result<Option<String>, CoreError> {
    with_conn(cache, schema::open_cache, |conn| {
        let mut st = conn.prepare(
            "SELECT reason FROM thumb_failures WHERE key = ?1 AND renderer_version = ?2",
        )?;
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
    })
}

pub(crate) fn failure_put(
    cache: &Path,
    key: &str,
    renderer_version: u32,
    reason: &str,
) -> Result<(), CoreError> {
    with_conn(cache, schema::open_cache, |conn| {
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
    })
}

/// Forget the remembered failure of a key (`thumbs --force`).
pub(crate) fn failure_delete(
    cache: &Path,
    key: &str,
    renderer_version: u32,
) -> Result<(), CoreError> {
    with_conn(cache, schema::open_cache, |conn| {
        conn.execute(
            "DELETE FROM thumb_failures WHERE key = ?1 AND renderer_version = ?2",
            [key.to_owned(), renderer_version.to_string()],
        )?;
        Ok(())
    })
}

/// Forget the `thumbs` row of a cached file that turned out to be unreadable.
pub(crate) fn thumb_delete(
    cache: &Path,
    key: &str,
    renderer_version: u32,
    size: u32,
) -> Result<(), CoreError> {
    with_conn(cache, schema::open_cache, |conn| {
        conn.execute(
            "DELETE FROM thumbs WHERE blob = ?1 AND renderer_version = ?2 AND size = ?3",
            [
                key.to_owned(),
                renderer_version.to_string(),
                size.to_string(),
            ],
        )?;
        Ok(())
    })
}

/// Record one cached thumbnail file (`file` is relative to the thumbs folder).
pub(crate) fn thumb_put(
    cache: &Path,
    key: &str,
    renderer_version: u32,
    size: u32,
    file: &str,
) -> Result<(), CoreError> {
    with_conn(cache, schema::open_cache, |conn| {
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
    })
}

/// `(blob, analyzer) -> version` of every non-`refs` analysis row.
pub(crate) fn analysis_versions(cache: &Path) -> Result<HashMap<(String, String), i64>, CoreError> {
    with_conn(cache, schema::open_cache, |conn| {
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
    })
}

/// One analysis row to write: `(blob, analyzer, version, json)`.
pub(crate) type AnalysisRow = (String, String, u32, String);

/// Write rows in one transaction.
pub(crate) fn analysis_put_many(cache: &Path, rows: &[AnalysisRow]) -> Result<(), CoreError> {
    if rows.is_empty() {
        return Ok(());
    }
    with_conn(cache, schema::open_cache, |conn| {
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
    })
}

/// `(version, json)` of the `(blob, analyzer)` pairs, in order (`None` = no row).
pub(crate) fn analysis_get_many(
    cache: &Path,
    pairs: &[(String, String)],
) -> Result<Vec<Option<(i64, String)>>, CoreError> {
    with_conn(cache, schema::open_cache, |conn| {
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
    })
}

/// The analysis lookup statement (one row per `(blob, analyzer)`).
const ANALYSIS_GET: &str = "SELECT version, json FROM analysis WHERE blob = ?1 AND analyzer = ?2";

/// A cache connection kept by its owner across calls (contract v5 §19.26.9,
/// `preview::VersionLookup`), with its statements cached by the connection. The cache file is
/// never renamed over, so holding it blocks nothing.
pub(crate) struct HeldCache {
    conn: Box<dyn Any + Send>,
    pub(crate) path: PathBuf,
}

impl std::fmt::Debug for HeldCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HeldCache")
            .field("path", &self.path)
            .finish_non_exhaustive()
    }
}

/// The connection inside a box, typed by the function that opened it.
fn held<C: 'static>(
    _open: fn(&Path) -> Result<C, CoreError>,
    b: &(dyn Any + Send),
) -> Result<&C, CoreError> {
    b.downcast_ref::<C>()
        .ok_or_else(|| CoreError::Invalid("held cache connection of another type".into()))
}

impl HeldCache {
    pub(crate) fn open(cache: &Path) -> Result<HeldCache, CoreError> {
        Ok(HeldCache {
            conn: Box::new(schema::open_cache(cache)?),
            path: cache.to_path_buf(),
        })
    }

    /// [`analysis_get_many`] on this connection (a cached statement).
    pub(crate) fn analysis_get_many(
        &self,
        pairs: &[(String, String)],
    ) -> Result<Vec<Option<(i64, String)>>, CoreError> {
        let conn = held(schema::open_cache, &*self.conn)?;
        let mut st = conn.prepare_cached(ANALYSIS_GET)?;
        let mut out = Vec::with_capacity(pairs.len());
        for (blob, analyzer) in pairs {
            let mut rows = st.query_map([blob.as_str(), analyzer.as_str()], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
            })?;
            out.push(match rows.next() {
                Some(r) => Some(r?),
                None => None,
            });
        }
        Ok(out)
    }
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
