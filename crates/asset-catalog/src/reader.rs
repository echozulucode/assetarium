//! `CatalogReader`: snapshot + refresh (2 s), roots reload. Owner: WP-16. Contract: implementation-plan §7, §8, §9, §10.
//!
//! One reader serves the CLI, the MCP server and (Phase 6) the app. It holds the in-memory search
//! snapshot ([`CatalogCell`], swapped only forward), the machine-local [`Roots`], and answers
//! `search`, `packs`, `asset` (here) and `resolve_files` (`resolve.rs`). [`CatalogReader::refresh`]
//! runs `index::sync` at most every 2 s and reloads `roots.toml` when its mtime changed.
//!
//! `doctor` and `scan` (drift) live here too: they read catalog and index state and, for drift,
//! stat the pack folders; they never write into a pack folder.
//!
//! Everything that comes out of an asset file (names, paths) is data. Nothing here turns it into a
//! path except through `RelPath` and `asset_core::paths::resolve`.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use asset_core::index::build::{self, LEDGER_NAME};
use asset_core::index::{schema, sync};
use asset_core::ledger::write::{committed_release, manifest_path, pending_manifests};
use asset_core::ledger::{guard, Ledger};
use asset_core::lock::hash_file;
use asset_core::manifest::Manifest;
use asset_core::pack::PackYaml;
use asset_core::paths::{self, Roots};
use asset_core::scan::{self as scanner, ScanOptions};
use asset_core::search::catalog::{
    is_stale_cursor, Catalog, CatalogCell, Hit as CoreHit, SearchRequest, MAX_LIMIT,
};
use asset_core::types::{AssetId, ContentHash, Handle, PackId, Status};
use asset_core::{CoreError, PathError, RelPath};
use parking_lot::Mutex;

use crate::config::Config;
use crate::dto::{
    AssetDetail, AssetHit, CompanionDto, DoctorPack, DoctorReport, DriftDto, DriftExamples,
    FileHit, Hit, KitMembership, MatchDto, PackDto, Problem, RepDto, ScanPack, ScanReport,
    SearchResponse, TagDto,
};
use crate::CatalogError;

/// Refresh interval (§6, §8).
pub const REFRESH_INTERVAL: Duration = Duration::from_secs(2);

/// Examples of each drift class carried in a [`DriftDto`].
const DRIFT_EXAMPLES: usize = 10;

/// Map a core error to the catalog's error classes (§3): a stale cursor, bad input, a refusal by
/// a guard or by the path rules, an unavailable root; everything else stays a core error.
pub fn map_core(e: CoreError) -> CatalogError {
    if is_stale_cursor(&e) {
        return CatalogError::StaleCursor;
    }
    match e {
        CoreError::Query(m) | CoreError::Limit(m) | CoreError::Invalid(m) => {
            CatalogError::Invalid(m)
        }
        CoreError::Guard(g) => CatalogError::Denied(g.to_string()),
        CoreError::Path(p) => match p {
            PathError::UnknownPack(_) | PathError::RootMissing(_) => {
                CatalogError::Unavailable(p.to_string())
            }
            other => CatalogError::Denied(other.to_string()),
        },
        other => CatalogError::Core(other),
    }
}

/// [`map_core`] for errors raised while reading catalog or machine-local data files (ledgers,
/// manifests, `pack.yaml`, `roots.toml`, the index): a malformed file is an error (exit 1), never
/// a usage error (exit 2, which is for the caller's own flags and arguments).
pub fn map_data(e: CoreError) -> CatalogError {
    match e {
        CoreError::Invalid(_) => CatalogError::Core(e),
        other => map_core(other),
    }
}

/// Sync the index with the machine's roots, so a missing refs cache is re-filled from the pack
/// folders that are available (M3). Per-pack load failures and skipped inconsistencies are logged
/// as warnings (stderr); the sync itself still succeeds, as before.
pub(crate) fn sync_index(
    catalog: &Path,
    cfg: &Config,
    roots: Roots,
) -> Result<sync::SyncReport, CoreError> {
    let rep = sync::sync_with(
        catalog,
        &cfg.index,
        &sync::SyncOptions {
            roots: Some(roots),
            ..Default::default()
        },
    )?;
    log_index_report(&rep.errors, &rep.warnings);
    Ok(rep)
}

/// Issue 14: per-pack load failures (`errors`) and `warnings` of a sync or rebuild go to stderr.
pub(crate) fn log_index_report(errors: &[(String, String)], warnings: &[String]) {
    for (slug, msg) in errors {
        tracing::warn!(
            "index: pack {slug} could not be read, its stored rows are unchanged: {msg}"
        );
    }
    for w in warnings {
        tracing::warn!("index: {w}");
    }
}

/// What one refresh did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RefreshReport {
    /// The throttle let this call run (false = skipped, nothing was read).
    pub ran: bool,
    /// The sync wrote to the index.
    pub index_updated: bool,
    /// The in-memory snapshot moved to a newer generation or another epoch.
    pub snapshot_replaced: bool,
    /// `roots.toml` changed on disk and was reloaded.
    pub roots_reloaded: bool,
}

pub struct CatalogReader {
    pub(crate) cfg: Config,
    pub(crate) catalog: PathBuf,
    cell: CatalogCell,
    pub(crate) roots: Mutex<Roots>,
    last_refresh: Mutex<Instant>,
    interval: Duration,
}

impl CatalogReader {
    /// Sync the index from the catalog, load the snapshot and the roots.
    pub fn open(cfg: &Config) -> Result<Self, CatalogError> {
        Self::open_with_interval(cfg, REFRESH_INTERVAL)
    }

    /// [`CatalogReader::open`] with a different refresh throttle (tests use zero).
    pub fn open_with_interval(cfg: &Config, interval: Duration) -> Result<Self, CatalogError> {
        let catalog = cfg.catalog()?.to_path_buf();
        cfg.ensure_dirs()?;
        let roots = Roots::load(&cfg.roots).map_err(map_data)?;
        sync_index(&catalog, cfg, roots.clone()).map_err(map_data)?;
        let cell = CatalogCell::open(&cfg.index).map_err(map_data)?;
        Ok(Self {
            cfg: cfg.clone(),
            catalog,
            cell,
            roots: Mutex::new(roots),
            last_refresh: Mutex::new(Instant::now()),
            interval,
        })
    }

    pub fn config(&self) -> &Config {
        &self.cfg
    }

    pub fn catalog_dir(&self) -> &Path {
        &self.catalog
    }

    /// The current snapshot.
    pub fn snapshot(&self) -> std::sync::Arc<Catalog> {
        self.cell.current()
    }

    /// Generation of the current snapshot.
    pub fn generation(&self) -> i64 {
        self.cell.current().generation()
    }

    /// Sync and reload when the throttle allows (at most once per interval, 2 s by default).
    pub fn refresh(&self) -> Result<RefreshReport, CatalogError> {
        {
            let mut last = self.last_refresh.lock();
            if last.elapsed() < self.interval {
                return Ok(RefreshReport::default());
            }
            *last = Instant::now();
        }
        self.refresh_now()
    }

    /// [`CatalogReader::refresh`] without the throttle.
    pub fn refresh_now(&self) -> Result<RefreshReport, CatalogError> {
        let roots = self.roots.lock().clone();
        let rep = sync_index(&self.catalog, &self.cfg, roots).map_err(map_data)?;
        let snapshot_replaced = self.cell.refresh(&self.cfg.index).map_err(map_data)?;
        let roots_reloaded = self.roots.lock().reload_if_changed().map_err(map_data)?;
        Ok(RefreshReport {
            ran: true,
            index_updated: rep.applied,
            snapshot_replaced,
            roots_reloaded,
        })
    }

    /// A copy of the roots as last loaded.
    pub fn roots(&self) -> Roots {
        self.roots.lock().clone()
    }

    // ------------------------------------------------------------------ search

    /// Search the snapshot. A limit above 100 is clamped with a warning; a stale cursor is
    /// `StaleCursor`; a cursor of another search is `Invalid`.
    ///
    /// A cursor reused with a different `limit` is accepted by design: a cursor carries an
    /// absolute offset into the ordered result set (plus the epoch/generation and a query
    /// fingerprint that does not include the limit), so pages stay consistent and only their size
    /// changes. QA-1 observation, deliberately left as is.
    pub fn search(&self, req: &SearchRequest) -> Result<SearchResponse, CatalogError> {
        let mut warnings = Vec::new();
        let mut req = req.clone();
        if req.limit > MAX_LIMIT {
            warnings.push(format!("limit {} clamped to {MAX_LIMIT}", req.limit));
            req.limit = MAX_LIMIT;
        }
        if req.limit == 0 {
            req.limit = asset_core::search::catalog::DEFAULT_LIMIT;
        }
        let page = self.cell.search(&req).map_err(map_core)?;
        let hits: Vec<Hit> = page.hits.into_iter().map(hit_dto).collect();
        Ok(SearchResponse {
            total: page.total,
            returned: hits.len(),
            next_cursor: page.next_cursor,
            hits,
            warnings,
        })
    }

    // ------------------------------------------------------------------ packs

    /// `list_packs`: every pack with its committed release and whether this machine has its folder.
    pub fn packs(&self) -> Result<Vec<PackDto>, CatalogError> {
        let rows = db_packs(&self.cfg.index).map_err(map_data)?;
        let roots = self.roots.lock();
        Ok(rows
            .into_iter()
            .map(|r| {
                let available = r
                    .slug
                    .parse::<PackId>()
                    .map(|p| roots.root(&p).is_ok())
                    .unwrap_or(false);
                PackDto {
                    pack: r.slug,
                    title: r.title,
                    publisher: r.publisher,
                    license: r.license,
                    commit_to_repo: r.commit_to_repo,
                    release: r.release,
                    assets: r.assets,
                    available,
                }
            })
            .collect())
    }

    // ------------------------------------------------------------------ show

    /// `get_asset` for an ID or a handle (current or old; an old one reports `redirectedFrom`).
    pub fn asset(&self, key: &str) -> Result<AssetDetail, CatalogError> {
        let rows = self.asset_rows(key)?;
        let mut reps: Vec<RepDto> = rows
            .reps
            .iter()
            .map(|r| RepDto {
                format: r.format.clone(),
                path: r.rel.clone(),
                size: Some(r.size),
                hash: r.hash.clone(),
            })
            .collect();
        let mut companions: BTreeMap<String, Vec<CompanionDto>> = BTreeMap::new();
        for c in &rows.companions {
            companions
                .entry(c.format.clone())
                .or_default()
                .push(CompanionDto {
                    path: c.rel.clone(),
                    via: c.via.clone(),
                });
        }
        if rows.status == "tombstoned" {
            // No file rows for a tombstoned asset: its last files come from the ledger line.
            let path = build::packs_dir(&self.catalog)
                .join(&rows.pack)
                .join(LEDGER_NAME);
            let ledger = Ledger::read(&path).map_err(map_data)?;
            if let Some(e) = ledger.entries.iter().find(|e| e.id.as_str() == rows.id) {
                reps = e
                    .reps
                    .iter()
                    .map(|(f, lf)| RepDto {
                        format: f.clone(),
                        path: lf.p.clone(),
                        size: None,
                        hash: lf.h.to_string(),
                    })
                    .collect();
                companions = e
                    .companions
                    .iter()
                    .map(|(f, v)| {
                        (
                            f.clone(),
                            v.iter()
                                .map(|c| CompanionDto {
                                    path: c.p.clone(),
                                    via: c.via.clone(),
                                })
                                .collect(),
                        )
                    })
                    .collect();
            }
        }
        let mut facets: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (n, v) in &rows.facets {
            facets.entry(n.clone()).or_default().push(v.clone());
        }
        Ok(AssetDetail {
            id: rows.id,
            handle: rows.handle,
            redirected_from: rows.redirected_from,
            name: rows.name,
            kind: rows.kind,
            media: rows.media,
            category: rows.category,
            pack: rows.pack,
            subpack: rows.subpack,
            license: rows.license,
            status: rows.status,
            first_seen: rows.first_seen,
            last_seen: rows.last_seen,
            changed_in: rows.changed_in,
            reps,
            companions,
            tags: rows
                .tags
                .into_iter()
                .map(|(tag, source, confidence, provisional)| TagDto {
                    tag,
                    source,
                    confidence,
                    provisional,
                })
                .collect(),
            facets,
            kits: Vec::<KitMembership>::new(),
        })
    }

    /// Everything the index holds for one asset, by ID or handle. `NotFound` when neither exists.
    pub(crate) fn asset_rows(&self, key: &str) -> Result<AssetRows, CatalogError> {
        let key = key.trim();
        if key.parse::<AssetId>().is_err() && key.parse::<Handle>().is_err() {
            return Err(CatalogError::Invalid(format!(
                "{key:?} is neither an asset ID (ast_xxxxxxxx) nor a handle (pack/alias/name)"
            )));
        }
        db_asset(&self.cfg.index, key)
            .map_err(map_data)?
            .ok_or_else(|| CatalogError::NotFound(format!("no asset {key}")))
    }
}

fn hit_dto(h: CoreHit) -> Hit {
    let m = |m: Option<asset_core::search::catalog::MatchInfo>| {
        m.map(|m| MatchDto {
            field: m.field.as_str().to_owned(),
            snippet: m.snippet,
        })
    };
    match h {
        CoreHit::Asset(a) => Hit::Asset(AssetHit {
            id: a.id,
            handle: a.handle,
            name: a.name,
            kind: a.kind,
            media: a.media,
            pack: a.pack,
            subpack: a.subpack,
            category: a.category,
            tags: a.tags,
            formats: a.formats,
            status: status_name(a.status).to_owned(),
            matched: m(a.matched),
        }),
        CoreHit::File(f) => Hit::File(FileHit {
            pack: f.pack,
            path: f.path,
            hash: f.hash,
            size: f.size,
            media: f.media,
            roles: f.roles,
            asset_id: f.asset_id,
            matched: m(f.matched),
        }),
    }
}

fn status_name(s: Status) -> &'static str {
    match s {
        Status::Active => "active",
        Status::Tombstoned => "tombstoned",
    }
}

// ---------------------------------------------------------------------------------------------
// Index queries. The connection never leaves these functions: `asset-catalog` does not depend on
// `rusqlite` directly, so no function here can name its types.
// ---------------------------------------------------------------------------------------------

pub(crate) struct PackRowOut {
    pub slug: String,
    pub title: String,
    pub publisher: Option<String>,
    pub license: Option<String>,
    pub commit_to_repo: bool,
    pub release: String,
    pub assets: usize,
}

fn db_packs(index: &Path) -> Result<Vec<PackRowOut>, CoreError> {
    // Shared advisory lock while the connection is open, so a rebuild's rename waits (M5).
    let _read_lock = build::lock_for_read(index)?;
    let conn = schema::open_reader(index)?;
    let mut st = conn.prepare(
        "SELECT p.slug, p.title, p.publisher, p.license_id, p.commit_to_repo, \
                COALESCE(p.current_release, ''), \
                (SELECT count(*) FROM assets a WHERE a.pack_id = p.id AND a.status = 'active') \
         FROM packs p ORDER BY p.slug",
    )?;
    let rows = st.query_map([], |r| {
        Ok(PackRowOut {
            slug: r.get(0)?,
            title: r.get(1)?,
            publisher: r.get(2)?,
            license: r.get(3)?,
            commit_to_repo: r.get::<_, i64>(4)? != 0,
            release: r.get(5)?,
            assets: usize::try_from(r.get::<_, i64>(6)?).unwrap_or(0),
        })
    })?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

pub(crate) struct FileRowOut {
    pub format: String,
    pub rel: String,
    pub size: u64,
    pub hash: String,
    pub via: String,
}

/// One asset with its files, tags and facets, as the index holds them.
pub(crate) struct AssetRows {
    pub id: String,
    pub handle: String,
    pub redirected_from: Option<String>,
    pub name: String,
    pub kind: String,
    pub media: String,
    pub category: Option<String>,
    pub status: String,
    pub first_seen: String,
    pub last_seen: String,
    pub changed_in: Option<String>,
    pub pack: String,
    pub subpack: Option<String>,
    pub license: Option<String>,
    pub release: String,
    pub reps: Vec<FileRowOut>,
    pub companions: Vec<FileRowOut>,
    pub tags: Vec<(String, String, Option<f64>, bool)>,
    pub facets: Vec<(String, String)>,
}

fn db_asset(index: &Path, key: &str) -> Result<Option<AssetRows>, CoreError> {
    // Shared advisory lock while the connection is open, so a rebuild's rename waits (M5).
    let _read_lock = build::lock_for_read(index)?;
    let conn = schema::open_reader(index)?;
    // Resolve the key: an asset ID, or any handle ever issued (current or old).
    let (id, redirected_from) = if key.starts_with("ast_") {
        let mut st = conn.prepare("SELECT id FROM assets WHERE id = ?1")?;
        let found: Vec<String> = st
            .query_map([key], |r| r.get::<_, String>(0))?
            .collect::<Result<_, _>>()?;
        match found.into_iter().next() {
            Some(id) => (id, None),
            None => return Ok(None),
        }
    } else {
        let mut st = conn.prepare("SELECT asset_id, current FROM handles WHERE handle = ?1")?;
        let found: Vec<(String, i64)> = st
            .query_map([key], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?
            .collect::<Result<_, _>>()?;
        match found.into_iter().next() {
            Some((id, cur)) => (id, (cur == 0).then(|| key.to_owned())),
            None => return Ok(None),
        }
    };

    let mut st = conn.prepare(
        "SELECT a.handle, a.name, a.kind, a.media, a.category, a.status, a.first_seen, a.last_seen, \
                a.changed_in, p.slug, p.license_id, COALESCE(p.current_release, ''), s.slug \
         FROM assets a JOIN packs p ON p.id = a.pack_id LEFT JOIN subpacks s ON s.id = a.subpack_id \
         WHERE a.id = ?1",
    )?;
    let head: Vec<AssetRows> = st
        .query_map([id.as_str()], |r| {
            Ok(AssetRows {
                id: id.clone(),
                handle: r.get(0)?,
                redirected_from: redirected_from.clone(),
                name: r.get(1)?,
                kind: r.get(2)?,
                media: r.get(3)?,
                category: r.get(4)?,
                status: r.get(5)?,
                first_seen: r.get(6)?,
                last_seen: r.get(7)?,
                changed_in: r.get(8)?,
                pack: r.get(9)?,
                license: r.get(10)?,
                release: r.get(11)?,
                subpack: r.get(12)?,
                reps: Vec::new(),
                companions: Vec::new(),
                tags: Vec::new(),
                facets: Vec::new(),
            })
        })?
        .collect::<Result<_, _>>()?;
    let Some(mut row) = head.into_iter().next() else {
        return Ok(None);
    };

    let mut st = conn.prepare(
        "SELECT r.format, f.rel_path, f.size, f.hash FROM representations r \
         JOIN files f ON f.id = r.file_id WHERE r.asset_id = ?1 ORDER BY r.format",
    )?;
    let reps = st.query_map([id.as_str()], |r| {
        Ok(FileRowOut {
            format: r.get(0)?,
            rel: r.get(1)?,
            size: u64::try_from(r.get::<_, i64>(2)?).unwrap_or(0),
            hash: r.get(3)?,
            via: String::new(),
        })
    })?;
    for r in reps {
        row.reps.push(r?);
    }
    let mut st = conn.prepare(
        "SELECT c.format, f.rel_path, f.size, f.hash, c.via FROM companions c \
         JOIN files f ON f.id = c.file_id WHERE c.asset_id = ?1 ORDER BY c.format, f.rel_path",
    )?;
    let comps = st.query_map([id.as_str()], |r| {
        Ok(FileRowOut {
            format: r.get(0)?,
            rel: r.get(1)?,
            size: u64::try_from(r.get::<_, i64>(2)?).unwrap_or(0),
            hash: r.get(3)?,
            via: r.get(4)?,
        })
    })?;
    for c in comps {
        row.companions.push(c?);
    }
    let mut st = conn.prepare(
        "SELECT tag, source, confidence, provisional FROM tags WHERE asset_id = ?1 ORDER BY tag, source",
    )?;
    let tags = st.query_map([id.as_str()], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, Option<f64>>(2)?,
            r.get::<_, i64>(3)? != 0,
        ))
    })?;
    for t in tags {
        row.tags.push(t?);
    }
    let mut st =
        conn.prepare("SELECT name, value FROM facets WHERE asset_id = ?1 ORDER BY name, value")?;
    let facets = st.query_map([id.as_str()], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })?;
    for f in facets {
        row.facets.push(f?);
    }
    Ok(Some(row))
}

// ---------------------------------------------------------------------------------------------
// scan: index from catalog + stat-only drift
// ---------------------------------------------------------------------------------------------

/// Flags of `scan [PACK…] [--rebuild] [--verify]`.
#[derive(Clone, Debug, Default)]
pub struct ScanRequest {
    pub packs: Vec<String>,
    pub rebuild: bool,
    pub verify: bool,
}

fn examples(v: &[RelPath]) -> Vec<String> {
    v.iter()
        .take(DRIFT_EXAMPLES)
        .map(ToString::to_string)
        .collect()
}

/// Hash `files` (pack-relative, present on disk) on a few threads and return those whose content
/// differs from the manifest. Entries without a BLAKE3 (imported releases) are not checked.
fn rehash(root: &Path, manifest: &Manifest, present: &[usize]) -> Vec<RelPath> {
    let next = AtomicUsize::new(0);
    let bad: Mutex<Vec<RelPath>> = Mutex::new(Vec::new());
    let workers = std::thread::available_parallelism()
        .map(|n| n.get().min(8))
        .unwrap_or(2);
    std::thread::scope(|s| {
        for _ in 0..workers {
            s.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(&idx) = present.get(i) else { break };
                let e = &manifest.entries[idx];
                let Some(want) = e.blake3 else { continue };
                let mut p = root.to_path_buf();
                for seg in e.path.as_str().split('/') {
                    p.push(seg);
                }
                match hash_file(&p) {
                    Ok(Some(got)) if got == want => {}
                    _ => bad.lock().push(e.path.clone()),
                }
            });
        }
    });
    let mut v = bad.into_inner();
    v.sort();
    v
}

/// Build or refresh the index from the catalog, then check drift against the committed manifest of
/// every selected pack whose root is available (stat only; `verify` rehashes).
pub fn scan(cfg: &Config, req: &ScanRequest) -> Result<ScanReport, CatalogError> {
    let catalog = cfg.catalog()?.to_path_buf();
    cfg.ensure_dirs()?;
    let roots = Roots::load(&cfg.roots).map_err(map_data)?;
    let (generation, rebuilt, mut warnings) = if req.rebuild {
        let r = build::rebuild_with(&catalog, &cfg.index, Some(&roots)).map_err(map_data)?;
        log_index_report(&r.errors, &r.warnings);
        (r.generation, true, index_warnings(&r.errors, &r.warnings))
    } else {
        let r = sync_index(&catalog, cfg, roots.clone()).map_err(map_data)?;
        (r.generation, false, index_warnings(&r.errors, &r.warnings))
    };
    warnings.truncate(50);
    let all = build::list_pack_slugs(&catalog).map_err(map_data)?;
    let selected: Vec<String> = if req.packs.is_empty() {
        all.clone()
    } else {
        for p in &req.packs {
            if !all.contains(p) {
                return Err(CatalogError::NotFound(format!(
                    "no pack {p} in the catalog"
                )));
            }
        }
        let mut v = req.packs.clone();
        v.sort();
        v.dedup();
        v
    };
    let mut packs = Vec::new();
    for slug in selected {
        let pack: PackId = slug.parse().map_err(map_data)?;
        let pack_dir = build::packs_dir(&catalog).join(&slug);
        let Some((release, _)) =
            committed_release(&pack_dir.join(LEDGER_NAME)).map_err(map_data)?
        else {
            continue; // no committed release: nothing to compare
        };
        let manifest = Manifest::read(&manifest_path(&pack_dir, &release)).map_err(map_data)?;
        let Ok(root) = roots.root(&pack) else {
            packs.push(ScanPack {
                pack: slug,
                files: manifest.entries.len(),
                available: false,
                checked: None,
                drift: None,
            });
            continue;
        };
        let mut d = pack_drift(&catalog, &pack, root, &manifest).map_err(map_data)?;
        if req.verify {
            let missing: BTreeSet<&RelPath> = d.missing.iter().collect();
            let present: Vec<usize> = manifest
                .entries
                .iter()
                .enumerate()
                .filter(|(_, e)| !missing.contains(&e.path))
                .map(|(i, _)| i)
                .collect();
            let changed: BTreeSet<RelPath> = d.changed.iter().cloned().collect();
            let present: Vec<usize> = present
                .into_iter()
                .filter(|&i| !changed.contains(&manifest.entries[i].path))
                .collect();
            d.changed.extend(rehash(root, &manifest, &present));
            d.changed.sort();
            d.changed.dedup();
        }
        packs.push(ScanPack {
            pack: slug,
            files: manifest.entries.len(),
            available: true,
            checked: Some(if req.verify { "hash" } else { "stat" }.to_owned()),
            drift: Some(DriftDto {
                missing: d.missing.len(),
                changed: d.changed.len(),
                extra: d.extra.len(),
                examples: DriftExamples {
                    missing: examples(&d.missing),
                    changed: examples(&d.changed),
                    extra: examples(&d.extra),
                },
            }),
        });
    }
    Ok(ScanReport {
        packs,
        generation,
        rebuilt,
        warnings,
    })
}

fn index_warnings(errors: &[(String, String)], warnings: &[String]) -> Vec<String> {
    errors
        .iter()
        .map(|(s, m)| format!("pack {s} could not be read: {m}"))
        .chain(warnings.iter().cloned())
        .collect()
}

/// Stat-only drift of a pack folder against its committed manifest, with the pack's own ignore
/// rules. Shared by `scan` and `doctor`.
fn pack_drift(
    catalog: &Path,
    pack: &PackId,
    root: &Path,
    manifest: &Manifest,
) -> Result<scanner::Drift, CoreError> {
    let opts = PackYaml::load(&PackYaml::path_in(catalog, pack))
        .map(|p| p.scan_options())
        .unwrap_or_else(|_| ScanOptions::default());
    scanner::drift(root, manifest, None, &opts)
}

impl ScanReport {
    /// Any pack with missing, changed or extra files.
    pub fn has_drift(&self) -> bool {
        self.packs
            .iter()
            .filter_map(|p| p.drift.as_ref())
            .any(|d| d.missing + d.changed + d.extra > 0)
    }
}

// ---------------------------------------------------------------------------------------------
// doctor
// ---------------------------------------------------------------------------------------------

fn problem(problems: &mut Vec<Problem>, code: &str, detail: impl Into<String>) {
    problems.push(Problem {
        code: code.to_owned(),
        detail: detail.into(),
    });
}

/// Check the catalog, the index and the roots. Problem codes: `catalog_not_configured`,
/// `catalog_missing`, `roots_unreadable`, `index_error`, `index_warning`, `pack_unreadable`,
/// `pack_yaml_missing`, `pack_yaml_invalid`, `ledger_missing`, `ledger_invalid`,
/// `handle_invalid`, `manifest_invalid`, `manifest_mismatch`, `ledger_file_mismatch`,
/// `pending_manifest`, `id_collision`, `handle_collision`, `no_root`, `root_missing`,
/// `root_unknown_pack`, `root_shared`, `catalog_in_root`, `drift` (stat-only, packs whose root is
/// available), `drift_unchecked`.
/// Never writes to the catalog; it does sync the index (§6).
pub fn doctor(cfg: &Config) -> Result<DoctorReport, CatalogError> {
    let mut problems = Vec::new();
    let mut packs = Vec::new();
    let report = |catalog: String, packs, problems| DoctorReport {
        catalog,
        index: cfg.index.display().to_string(),
        roots: cfg.roots.display().to_string(),
        packs,
        problems,
    };
    let catalog = match cfg.catalog() {
        Ok(c) => c.to_path_buf(),
        Err(e) => {
            problem(&mut problems, "catalog_not_configured", e.to_string());
            return Ok(report(String::new(), packs, problems));
        }
    };
    if !catalog.is_dir() {
        problem(
            &mut problems,
            "catalog_missing",
            format!("{} is not a folder", catalog.display()),
        );
        return Ok(report(catalog.display().to_string(), packs, problems));
    }

    let roots = match Roots::load(&cfg.roots) {
        Ok(r) => r,
        Err(e) => {
            problem(&mut problems, "roots_unreadable", e.to_string());
            Roots::default()
        }
    };

    // Index: sync it (doctor is one of the commands that does, §6) and surface what it skipped.
    if let Err(e) = cfg.ensure_dirs() {
        problem(&mut problems, "index_error", e.to_string());
    } else {
        let opts = sync::SyncOptions {
            roots: Some(roots.clone()),
            ..Default::default()
        };
        match sync::sync_with(&catalog, &cfg.index, &opts) {
            Ok(rep) => {
                for (slug, msg) in &rep.errors {
                    problem(&mut problems, "pack_unreadable", format!("{slug}: {msg}"));
                }
                for w in &rep.warnings {
                    problem(&mut problems, "index_warning", w.clone());
                }
            }
            Err(e) => problem(&mut problems, "index_error", e.to_string()),
        }
    }

    let slugs = build::list_pack_slugs(&catalog).map_err(map_data)?;
    let mut ids: HashMap<String, String> = HashMap::new();
    let mut handles: HashMap<String, String> = HashMap::new();
    for slug in &slugs {
        let Ok(pack) = slug.parse::<PackId>() else {
            continue;
        };
        let pack_dir = build::packs_dir(&catalog).join(slug);
        let ypath = PackYaml::path_in(&catalog, &pack);
        if !ypath.exists() {
            problem(&mut problems, "pack_yaml_missing", slug.clone());
        } else {
            match PackYaml::load(&ypath) {
                Ok(y) if y.pack != pack => problem(
                    &mut problems,
                    "pack_yaml_invalid",
                    format!("{slug}: pack.yaml names {}", y.pack),
                ),
                Ok(_) => {}
                Err(e) => problem(&mut problems, "pack_yaml_invalid", format!("{slug}: {e}")),
            }
        }

        let snap = match Ledger::read_snapshot_opt(&pack_dir.join(LEDGER_NAME)) {
            Ok(s) => s,
            Err(e) => {
                problem(&mut problems, "ledger_invalid", format!("{slug}: {e}"));
                None
            }
        };
        let header = snap.as_ref().map(|s| s.ledger.header.clone());
        match pending_manifests(&pack_dir, header.as_ref()) {
            Ok(p) => {
                for (v, seq, _) in &p {
                    problem(
                        &mut problems,
                        "pending_manifest",
                        format!("{slug}: release {v} (seq {seq}) is written but not committed"),
                    );
                }
            }
            Err(e) => problem(&mut problems, "manifest_invalid", format!("{slug}: {e}")),
        }
        let pending = pending_manifests(&pack_dir, header.as_ref()).map_or(0, |p| p.len());

        let mut release = None;
        let mut asset_count = 0;
        if let Some(s) = &snap {
            let l = &s.ledger;
            release = Some(l.header.release.to_string());
            asset_count = l.header.active;
            if let Err(e) = guard::check_handles(l, &[]) {
                problem(&mut problems, "handle_invalid", format!("{slug}: {e}"));
            }
            for e in &l.entries {
                if let Some(other) = ids.insert(e.id.to_string(), slug.clone()) {
                    problem(
                        &mut problems,
                        "id_collision",
                        format!("{} is in the ledgers of {other} and {slug}", e.id),
                    );
                }
                for h in std::iter::once(&e.handle).chain(e.old_handles.iter()) {
                    if let Some(other) = handles.insert(h.to_string(), slug.clone()) {
                        problem(
                            &mut problems,
                            "handle_collision",
                            format!("{h} was issued in {other} and {slug}"),
                        );
                    }
                }
            }
            // The committed manifest must exist and agree with the ledger.
            let mpath = manifest_path(&pack_dir, &l.header.release);
            match Manifest::read(&mpath) {
                Err(e) => problem(&mut problems, "manifest_invalid", format!("{slug}: {e}")),
                Ok(m) => {
                    if m.header.seq != u64::from(l.header.seq) || m.header.pack != pack {
                        problem(
                            &mut problems,
                            "manifest_mismatch",
                            format!("{slug}: manifest and ledger header name different releases"),
                        );
                    }
                    // Drift (stat only): the same check `scan` runs, for a root on this machine.
                    if let Ok(root) = roots.root(&pack) {
                        match pack_drift(&catalog, &pack, root, &m) {
                            Ok(d) if d.is_clean() => {}
                            Ok(d) => problem(
                                &mut problems,
                                "drift",
                                format!(
                                    "{slug}: {} missing, {} changed, {} extra{}; run `scan {slug}` for the list",
                                    d.missing.len(),
                                    d.changed.len(),
                                    d.extra.len(),
                                    d.missing
                                        .first()
                                        .map(|p| format!(" (first missing: {p})"))
                                        .unwrap_or_default()
                                ),
                            ),
                            Err(e) => problem(
                                &mut problems,
                                "drift_unchecked",
                                format!("{slug}: {e}"),
                            ),
                        }
                    }
                    let mut bad = 0usize;
                    let mut first = None;
                    for e in l
                        .entries
                        .iter()
                        .filter(|e| e.status == asset_core::ledger::LedgerStatus::Active)
                    {
                        let files = e
                            .reps
                            .values()
                            .map(|f| (&f.p, &f.h))
                            .chain(e.companions.values().flatten().map(|c| (&c.p, &c.h)));
                        for (p, h) in files {
                            let ok = p.parse::<RelPath>().ok().and_then(|rp| {
                                m.get(&rp).map(|me| match (h, me.blake3) {
                                    (ContentHash::B3(a), Some(b)) => *a == b,
                                    _ => true,
                                })
                            });
                            if ok != Some(true) {
                                bad += 1;
                                first.get_or_insert_with(|| p.clone());
                            }
                        }
                    }
                    if bad > 0 {
                        problem(
                            &mut problems,
                            "ledger_file_mismatch",
                            format!(
                                "{slug}: {bad} ledger file(s) are not in the manifest or differ, first {}",
                                first.unwrap_or_default()
                            ),
                        );
                    }
                }
            }
        } else if pending == 0 {
            problem(
                &mut problems,
                "ledger_missing",
                format!("{slug}: no assets.ndjson"),
            );
        }

        let configured = roots.configured(&pack);
        let available = roots.root(&pack).is_ok();
        match (configured, available) {
            (None, _) => problem(
                &mut problems,
                "no_root",
                format!("{slug}: no root on this machine; run `pack locate {slug} DIR`"),
            ),
            (Some(c), false) => problem(
                &mut problems,
                "root_missing",
                format!("{slug}: root {} does not exist", c.display()),
            ),
            _ => {}
        }
        packs.push(DoctorPack {
            pack: slug.clone(),
            root: configured.map(|c| {
                roots
                    .root(&pack)
                    .map_or_else(|_| c.display().to_string(), paths::display_path)
            }),
            available,
            release,
            assets: asset_count,
            pending,
        });
    }

    // Roots: unknown packs, two packs on one folder, a catalog inside a root (I5).
    let cat_canon = catalog.canonicalize().ok();
    let mut by_root: BTreeMap<PathBuf, Vec<String>> = BTreeMap::new();
    for p in roots.packs() {
        if !slugs.iter().any(|s| s == p.as_str()) {
            problem(
                &mut problems,
                "root_unknown_pack",
                format!("roots.toml lists {p}, which is not in the catalog"),
            );
        }
        if let Ok(r) = roots.root(p) {
            by_root
                .entry(r.to_path_buf())
                .or_default()
                .push(p.to_string());
            if cat_canon.as_ref().is_some_and(|c| c.starts_with(r)) {
                problem(
                    &mut problems,
                    "catalog_in_root",
                    format!("the catalog is inside the root of {p}"),
                );
            }
        }
    }
    for (r, ps) in &by_root {
        if ps.len() > 1 {
            problem(
                &mut problems,
                "root_shared",
                format!(
                    "{} share the root {}",
                    ps.join(", "),
                    paths::display_path(r)
                ),
            );
        }
    }

    // Keep the order stable and the output small.
    problems.truncate(200);
    Ok(report(catalog.display().to_string(), packs, problems))
}

impl DoctorReport {
    pub fn is_clean(&self) -> bool {
        self.problems.is_empty()
    }
}
