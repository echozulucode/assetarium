//! DDL and migrations. Owner: WP-17. Contract: implementation-plan §6.
//!
//! `index.sqlite3` is a rebuildable cache (I6); `cache.sqlite3` is expendable and has its own
//! migrations. Migrations are append-only (Iconarium `migrations.rs`): entry `i` brings
//! `PRAGMA user_version` from `i` to `i + 1`; a database with a higher version than this build
//! knows is refused (`GuardError::NewerFormat`). A migration may be declared `rebuild`: the data
//! cannot be carried over in place and the index is rebuilt from the catalog instead.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{params, Connection, OpenFlags, OptionalExtension};

use crate::error::{CoreError, GuardError};
use crate::refs::RefsResult;
use crate::types::BlobHash;

/// File names inside the machine-local data folder (§4.7).
pub const INDEX_FILE: &str = "index.sqlite3";
pub const CACHE_FILE: &str = "cache.sqlite3";

/// `busy_timeout` in milliseconds (§6).
pub const BUSY_TIMEOUT_MS: u64 = 5000;

/// Analyzer name and version of the reference cache rows (`analysis.analyzer`, `analysis.version`).
pub const REFS_ANALYZER: &str = "refs";
pub const REFS_VERSION: i64 = 1;

/// One append-only migration.
#[derive(Clone, Copy, Debug)]
pub struct Migration {
    pub name: &'static str,
    pub sql: &'static str,
    /// The data cannot be migrated in place: rebuild the index from the catalog.
    pub rebuild: bool,
}

/// §6 `index.sqlite3`, verbatim.
const INDEX_V1: &str = "
CREATE TABLE meta (id INTEGER PRIMARY KEY CHECK (id = 1), epoch TEXT NOT NULL,
  generation INTEGER NOT NULL, taxonomy_sig TEXT NOT NULL, taxonomy_version TEXT, built_at INTEGER NOT NULL);
CREATE TABLE packs (id INTEGER PRIMARY KEY, slug TEXT NOT NULL UNIQUE, title TEXT NOT NULL,
  publisher TEXT, license_id TEXT, commit_to_repo INTEGER NOT NULL DEFAULT 0, rules TEXT,
  current_release TEXT, current_seq INTEGER, catalog_sig TEXT NOT NULL);
CREATE TABLE subpacks (id INTEGER PRIMARY KEY, pack_id INTEGER NOT NULL REFERENCES packs(id) ON DELETE CASCADE,
  slug TEXT NOT NULL, alias TEXT NOT NULL, title TEXT, folder TEXT NOT NULL, UNIQUE (pack_id, slug));
CREATE TABLE releases (id INTEGER PRIMARY KEY, pack_id INTEGER NOT NULL REFERENCES packs(id) ON DELETE CASCADE,
  version TEXT NOT NULL, seq INTEGER NOT NULL, manifest_b3 TEXT NOT NULL, files INTEGER NOT NULL,
  bytes INTEGER NOT NULL, UNIQUE (pack_id, version), UNIQUE (pack_id, seq));
CREATE TABLE files (id INTEGER PRIMARY KEY, pack_id INTEGER NOT NULL REFERENCES packs(id) ON DELETE CASCADE,
  subpack_id INTEGER REFERENCES subpacks(id), rel_path TEXT NOT NULL, path_key TEXT NOT NULL,
  size INTEGER NOT NULL, hash TEXT NOT NULL, sha256 TEXT, media TEXT NOT NULL, ext TEXT,
  asset_id TEXT REFERENCES assets(id),
  roles INTEGER NOT NULL CHECK (roles BETWEEN 1 AND 7),
  mtime_ns INTEGER,
  UNIQUE (pack_id, rel_path));
CREATE INDEX idx_files_hash ON files(hash);
CREATE INDEX idx_files_asset ON files(asset_id) WHERE asset_id IS NOT NULL;
CREATE INDEX idx_files_key ON files(pack_id, path_key);
CREATE TABLE assets (id TEXT PRIMARY KEY, pack_id INTEGER NOT NULL REFERENCES packs(id) ON DELETE CASCADE,
  subpack_id INTEGER REFERENCES subpacks(id), handle TEXT NOT NULL UNIQUE, name TEXT NOT NULL,
  logical_key TEXT NOT NULL, media TEXT NOT NULL, kind TEXT NOT NULL, category TEXT,
  status TEXT NOT NULL CHECK (status IN ('active','tombstoned')), first_seen TEXT NOT NULL,
  last_seen TEXT NOT NULL, changed_in TEXT, parent_id TEXT REFERENCES assets(id), rig TEXT,
  path_rank INTEGER NOT NULL);
CREATE INDEX idx_assets_pack ON assets(pack_id, status);
CREATE INDEX idx_assets_parent ON assets(parent_id) WHERE parent_id IS NOT NULL;
CREATE TABLE handles (handle TEXT PRIMARY KEY, asset_id TEXT NOT NULL REFERENCES assets(id),
  current INTEGER NOT NULL);
CREATE TABLE representations (asset_id TEXT NOT NULL REFERENCES assets(id) ON DELETE CASCADE,
  format TEXT NOT NULL, file_id INTEGER NOT NULL REFERENCES files(id), PRIMARY KEY (asset_id, format));
CREATE TABLE companions (asset_id TEXT NOT NULL REFERENCES assets(id) ON DELETE CASCADE, format TEXT NOT NULL,
  file_id INTEGER NOT NULL REFERENCES files(id), via TEXT NOT NULL, PRIMARY KEY (asset_id, format, file_id));
CREATE INDEX idx_companions_file ON companions(file_id);
CREATE TABLE file_refs (file_id INTEGER NOT NULL REFERENCES files(id) ON DELETE CASCADE, ord INTEGER NOT NULL,
  rel TEXT NOT NULL, raw TEXT NOT NULL, target_file_id INTEGER REFERENCES files(id),
  embedded INTEGER NOT NULL DEFAULT 0, unresolved_reason TEXT, PRIMARY KEY (file_id, ord));
CREATE TABLE regions (asset_id TEXT PRIMARY KEY REFERENCES assets(id) ON DELETE CASCADE,
  parent_id TEXT NOT NULL REFERENCES assets(id), x INTEGER, y INTEGER, w INTEGER, h INTEGER,
  col INTEGER, row INTEGER, tile_w INTEGER, tile_h INTEGER);
CREATE TABLE tags (asset_id TEXT NOT NULL REFERENCES assets(id) ON DELETE CASCADE, tag TEXT NOT NULL,
  source TEXT NOT NULL CHECK (source IN ('fact','publisher','rules','llm','override','folder')),
  rule TEXT, confidence REAL, provisional INTEGER NOT NULL DEFAULT 0, PRIMARY KEY (asset_id, tag, source));
CREATE INDEX idx_tags_tag ON tags(tag);
CREATE TABLE facets (asset_id TEXT NOT NULL REFERENCES assets(id) ON DELETE CASCADE, name TEXT NOT NULL,
  value TEXT NOT NULL, source TEXT NOT NULL, PRIMARY KEY (asset_id, name, value));
CREATE INDEX idx_facets_nv ON facets(name, value);
";

/// §6 `cache.sqlite3`, verbatim.
const CACHE_V1: &str = "
CREATE TABLE analysis (blob TEXT NOT NULL, analyzer TEXT NOT NULL, version INTEGER NOT NULL,
  json TEXT NOT NULL, created_at INTEGER NOT NULL, PRIMARY KEY (blob, analyzer));
CREATE TABLE thumbs (blob TEXT NOT NULL, renderer_version INTEGER NOT NULL, size INTEGER NOT NULL,
  file TEXT NOT NULL, created_at INTEGER NOT NULL, PRIMARY KEY (blob, renderer_version, size));
CREATE TABLE llm_cache (blob TEXT NOT NULL, taxonomy_version TEXT NOT NULL, prompt_version TEXT NOT NULL,
  model TEXT NOT NULL, json TEXT NOT NULL, PRIMARY KEY (blob, taxonomy_version, prompt_version, model));
";

/// Child-column indexes of the index's foreign keys that `INDEX_V1` lacks (contract v5 §19.25.9
/// item 2, QA-8 N1). Without them every parent row deleted with foreign keys on scans the child
/// table, so deleting or replacing a large pack is quadratic. They are created with `IF NOT
/// EXISTS` whenever a writer opens the index ([`ensure_fk_indexes`]) and at build, not by a
/// migration: they change no row and no query result, so `user_version` stays 1, a reader of any
/// build still opens the file, and an index built before them gains them at the next sync.
pub const FK_CHILD_INDEXES: &[(&str, &str)] = &[
    ("idx_representations_file", "representations(file_id)"),
    ("idx_file_refs_target", "file_refs(target_file_id)"),
    ("idx_handles_asset", "handles(asset_id)"),
    ("idx_regions_parent", "regions(parent_id)"),
];

/// Create the [`FK_CHILD_INDEXES`] that are missing. Idempotent and cheap when they exist; on an
/// index without them it builds each once (a sort of the child table).
pub fn ensure_fk_indexes(conn: &Connection) -> Result<(), CoreError> {
    for (name, on) in FK_CHILD_INDEXES {
        conn.execute_batch(&format!("CREATE INDEX IF NOT EXISTS {name} ON {on};"))?;
    }
    Ok(())
}

/// Index migrations. Append only; never edit an entry that has shipped.
pub const INDEX_MIGRATIONS: &[Migration] = &[Migration {
    name: "0001_initial",
    sql: INDEX_V1,
    rebuild: false,
}];

/// Cache migrations (separate `user_version`; never rebuilt by an index migration).
pub const CACHE_MIGRATIONS: &[Migration] = &[
    Migration {
        name: "0001_initial",
        sql: CACHE_V1,
        rebuild: false,
    },
    Migration {
        name: "0002_previews",
        sql: CACHE_V2,
        rebuild: false,
    },
];

/// Contract v5 §19.3.3: failed renders are remembered per key and renderer version, so a hostile
/// file is not re-rendered on every scroll; `analysis` gains an index by analyzer for `analyze`
/// progress counts. `thumbs.blob` holds the render key (§19.3.2), which is the file's `b3:` hash
/// for single-file sources.
const CACHE_V2: &str = "
CREATE TABLE thumb_failures (key TEXT NOT NULL, renderer_version INTEGER NOT NULL,
  reason TEXT NOT NULL, created_at INTEGER NOT NULL, PRIMARY KEY (key, renderer_version));
CREATE INDEX idx_analysis_analyzer ON analysis(analyzer, version);
";

/// `cache.sqlite3` beside `index.sqlite3`.
pub fn cache_path_for(index_db: &Path) -> PathBuf {
    index_db.with_file_name(CACHE_FILE)
}

/// What `migrate` would do for a database at version `current`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plan {
    pub current: u32,
    pub target: u32,
    /// Some pending migration is `rebuild`: the caller rebuilds from the catalog instead.
    pub rebuild: bool,
}

/// Refuses a database newer than `migrations`.
pub fn plan(current: u32, migrations: &[Migration], file: &str) -> Result<Plan, CoreError> {
    let target = migrations.len() as u32;
    if current > target {
        return Err(GuardError::NewerFormat {
            file: file.to_owned(),
            found: current,
            supported: target,
        }
        .into());
    }
    let rebuild = migrations[current as usize..].iter().any(|m| m.rebuild);
    Ok(Plan {
        current,
        target,
        rebuild,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MigrateReport {
    pub from: u32,
    pub to: u32,
    /// A `rebuild` migration ran: the tables are new and empty, the caller must refill them.
    pub rebuild_needed: bool,
}

pub fn user_version(conn: &Connection) -> Result<u32, CoreError> {
    let v: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    Ok(u32::try_from(v).unwrap_or(0))
}

/// Apply pending migrations, each in its own transaction, then set `user_version`.
/// Idempotent: a current database is untouched. A newer one is refused.
pub fn migrate(
    conn: &mut Connection,
    migrations: &[Migration],
    file: &str,
) -> Result<MigrateReport, CoreError> {
    let from = user_version(conn)?;
    let p = plan(from, migrations, file)?;
    let mut rebuild_needed = false;
    for (i, m) in migrations.iter().enumerate().skip(from as usize) {
        let tx = conn.transaction()?;
        tx.execute_batch(m.sql)?;
        tx.pragma_update(None, "user_version", i as u32 + 1)?;
        tx.commit()?;
        rebuild_needed |= m.rebuild;
    }
    Ok(MigrateReport {
        from,
        to: p.target,
        rebuild_needed,
    })
}

/// Connection pragmas (§6): WAL, `synchronous=NORMAL`, `foreign_keys=ON`, `temp_store=MEMORY`,
/// `busy_timeout=5000`.
pub fn configure(conn: &Connection) -> Result<(), CoreError> {
    conn.busy_timeout(std::time::Duration::from_millis(BUSY_TIMEOUT_MS))?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    conn.pragma_update(None, "temp_store", "MEMORY")?;
    Ok(())
}

/// Read-write connection, created if absent, configured, **not** migrated.
pub fn open_writer(path: &Path) -> Result<Connection, CoreError> {
    let conn = Connection::open(path)?;
    configure(&conn)?;
    Ok(conn)
}

/// `query_only` reader. The file must exist and must not be newer than this build; an older
/// schema is reported as `Invalid` (run a sync, which migrates or rebuilds it).
pub fn open_reader(path: &Path) -> Result<Connection, CoreError> {
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    conn.busy_timeout(std::time::Duration::from_millis(BUSY_TIMEOUT_MS))?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    conn.pragma_update(None, "temp_store", "MEMORY")?;
    conn.pragma_update(None, "query_only", "ON")?;
    let file = path.display().to_string();
    let v = user_version(&conn)?;
    let p = plan(v, INDEX_MIGRATIONS, &file)?;
    if p.current < p.target {
        return Err(CoreError::Invalid(format!(
            "{file}: index schema {} is older than {}; run a sync to migrate it",
            p.current, p.target
        )));
    }
    Ok(conn)
}

/// The cache connection: created and migrated on demand. It is expendable: a caller that cannot
/// open it may delete the file.
pub fn open_cache(path: &Path) -> Result<Connection, CoreError> {
    let mut conn = Connection::open(path)?;
    conn.busy_timeout(std::time::Duration::from_millis(BUSY_TIMEOUT_MS))?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    migrate(&mut conn, CACHE_MIGRATIONS, &path.display().to_string())?;
    Ok(conn)
}

// ---------------------------------------------------------------- meta

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Meta {
    pub epoch: String,
    pub generation: i64,
    pub taxonomy_sig: String,
    pub taxonomy_version: Option<String>,
    pub built_at: i64,
}

pub fn read_meta(conn: &Connection) -> Result<Option<Meta>, CoreError> {
    Ok(conn
        .query_row(
            "SELECT epoch, generation, taxonomy_sig, taxonomy_version, built_at FROM meta WHERE id = 1",
            [],
            |r| {
                Ok(Meta {
                    epoch: r.get(0)?,
                    generation: r.get(1)?,
                    taxonomy_sig: r.get(2)?,
                    taxonomy_version: r.get(3)?,
                    built_at: r.get(4)?,
                })
            },
        )
        .optional()?)
}

/// 8 random lowercase hex characters, new per database file (§6).
pub fn new_epoch() -> Result<String, CoreError> {
    let mut b = [0u8; 4];
    getrandom::fill(&mut b).map_err(|e| CoreError::other(format!("no randomness: {e}")))?;
    Ok(b.iter().map(|x| format!("{x:02x}")).collect())
}

pub fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

// ---------------------------------------------------------------- refs cache

/// Cache parsed references for the source file whose content hash is `blob`
/// (`analysis`, analyzer `"refs"`). The pack-add path calls this while it still has the bytes,
/// so the index can later rebuild `file_refs` without reading asset files.
pub fn put_refs(cache: &Connection, blob: &BlobHash, refs: &RefsResult) -> Result<(), CoreError> {
    let json = serde_json::to_string(refs).map_err(|e| CoreError::other(e.to_string()))?;
    cache.execute(
        "INSERT OR REPLACE INTO analysis (blob, analyzer, version, json, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![blob.to_string(), REFS_ANALYZER, REFS_VERSION, json, unix_now()],
    )?;
    Ok(())
}

/// The cached references of `blob`, or `None` when absent, written by another analyzer version,
/// or unreadable (the cache is expendable, so a bad row is a miss).
pub fn get_refs(cache: &Connection, blob: &BlobHash) -> Result<Option<RefsResult>, CoreError> {
    let row: Option<(i64, String)> = cache
        .query_row(
            "SELECT version, json FROM analysis WHERE blob = ?1 AND analyzer = ?2",
            params![blob.to_string(), REFS_ANALYZER],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    Ok(match row {
        Some((v, json)) if v == REFS_VERSION => serde_json::from_str(&json).ok(),
        _ => None,
    })
}

/// Whether the cache holds usable (current analyzer version) references for `blob`
/// (its `b3:` text form).
pub fn has_refs(cache: &Connection, blob: &str) -> Result<bool, CoreError> {
    let v: Option<i64> = cache
        .query_row(
            "SELECT version FROM analysis WHERE blob = ?1 AND analyzer = ?2",
            params![blob, REFS_ANALYZER],
            |r| r.get(0),
        )
        .optional()?;
    Ok(v == Some(REFS_VERSION))
}
