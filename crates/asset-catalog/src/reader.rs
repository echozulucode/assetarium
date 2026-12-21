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
use asset_core::index::read::{self as core_read, AssetRecord, PackRecord};
use asset_core::index::{schema, sync};
use asset_core::ledger::write::{committed_release, manifest_path, pending_manifests};
use asset_core::ledger::{guard, Ledger};

use asset_core::lock::hash_file;
use asset_core::manifest::Manifest;
use asset_core::pack::PackYaml;
use asset_core::paths::{self, Roots};
use asset_core::rules::RulePacks;
use asset_core::scan::{self as scanner, ScanOptions};
use asset_core::search::catalog::{
    is_stale_cursor, Catalog, CatalogCell, Hit as CoreHit, SearchRequest, MAX_LIMIT,
};
use asset_core::search::lists::{self, Taxonomy};
use asset_core::search::related::{self, RelatedContext, RelatedMode};
use asset_core::types::{ContentHash, PackId, Status};
use asset_core::{CoreError, PathError, RelPath};
use parking_lot::Mutex;

use crate::config::Config;
use crate::dto::{
    AssetDetail, AssetHit, CategoryDto, CompanionDto, DoctorPack, DoctorReport, DriftDto,
    DriftExamples, FacetDto, FacetValueDto, FileHit, FolderAssetDto, FolderListingDto,
    FolderPathDto, FormatDto, Hit, KindDto, KitDto, KitMembership, KitsResponse, MatchDto, PackDto,
    Problem, RelatedAsset, RelatedResponse, RepDto, ScanPack, ScanReport, SearchResponse,
    SubfolderDto, TagCount, TagDto, TagsResponse, TaxonomyResponse,
};
use crate::CatalogError;

/// Open the index read-only under the shared advisory lock (so a rebuild's rename waits, M5) and
/// run `$body` with the connection bound to `$conn`. The connection drops before the lock. Use in
/// functions that return `Result<_, CoreError>`.
macro_rules! with_index {
    ($index:expr, |$conn:ident| $body:expr) => {{
        let _read_lock = build::lock_for_read($index)?;
        let $conn = schema::open_reader($index)?;
        $body
    }};
}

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

/// Errors of reading an asset by key: a malformed key is the caller's (usage), anything else is a
/// data problem. Same classes as before the core read API took over.
fn map_core_key(e: CoreError) -> CatalogError {
    match e {
        CoreError::Invalid(m) if m.contains("is neither an asset ID") => CatalogError::Invalid(m),
        other => map_data(other),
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
    /// Per-pack load failures and warnings of the latest sync (issue 14), reported with search.
    index_warnings: Mutex<Vec<String>>,
    /// A warm-up thread is running (at most one at a time).
    warming: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl CatalogReader {
    /// Sync the index from the catalog, load the snapshot and the roots.
    pub fn open(cfg: &Config) -> Result<Self, CatalogError> {
        Self::open_with_interval(cfg, REFRESH_INTERVAL)
    }

    /// [`CatalogReader::open`] with a different refresh throttle (tests use zero).
    pub fn open_with_interval(cfg: &Config, interval: Duration) -> Result<Self, CatalogError> {
        let catalog = cfg.catalog()?.to_path_buf();
        // A read command on a catalog folder that is not there is an error, not an empty
        // catalog (WP-34); `pack add` creates the folder and does not open a reader first.
        if !catalog.is_dir() {
            return Err(CatalogError::Io(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("catalog folder {} does not exist", catalog.display()),
            )));
        }
        cfg.ensure_dirs()?;
        let roots = Roots::load(&cfg.roots).map_err(map_data)?;
        let rep = sync_index(&catalog, cfg, roots.clone()).map_err(map_data)?;
        let cell = CatalogCell::open(&cfg.index).map_err(map_data)?;
        let reader = Self {
            cfg: cfg.clone(),
            catalog,
            cell,
            roots: Mutex::new(roots),
            last_refresh: Mutex::new(Instant::now()),
            interval,
            index_warnings: Mutex::new(Vec::new()),
            warming: std::sync::Arc::default(),
        };
        *reader.index_warnings.lock() = reader.agent_warnings(&rep.errors, &rep.warnings);
        reader.warm_lists();
        Ok(reader)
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
        *self.index_warnings.lock() = self.agent_warnings(&rep.errors, &rep.warnings);
        let snapshot_replaced = self.cell.refresh(&self.cfg.index).map_err(map_data)?;
        let roots_reloaded = self.roots.lock().reload_if_changed().map_err(map_data)?;
        if rep.applied || snapshot_replaced {
            self.warm_lists();
        }
        Ok(RefreshReport {
            ran: true,
            index_updated: rep.applied,
            snapshot_replaced,
            roots_reloaded,
        })
    }

    /// Warm the `list_taxonomy` / `list_folders` caches for the current index generation on a
    /// background thread (issue 27). Holds no reader lock, never blocks the caller, and a failure
    /// is only logged. A warm-up already running is not doubled; the next refresh warms again.
    fn warm_lists(&self) {
        use std::sync::atomic::Ordering::SeqCst;
        if self.warming.swap(true, SeqCst) {
            return;
        }
        let flag = std::sync::Arc::clone(&self.warming);
        let (index, catalog) = (self.cfg.index.clone(), self.catalog.clone());
        let spawned = std::thread::Builder::new()
            .name("lists-warm".into())
            .spawn(move || {
                let r = (|| -> Result<(), CoreError> {
                    let tax = Taxonomy::load(&catalog);
                    with_index!(&index, |conn| lists::warm(&conn, &tax))
                })();
                if let Err(e) = r {
                    tracing::warn!(error = %e, "list cache warm-up failed");
                }
                flag.store(false, SeqCst);
            });
        if spawned.is_err() {
            self.warming.store(false, SeqCst);
        }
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
            warnings.push("limit 0 clamped to 1".to_owned());
            req.limit = 1;
        }
        warnings.extend(self.index_warnings.lock().iter().take(20).cloned());
        let page = self.cell.search(&req).map_err(map_core)?;
        let hits: Vec<Hit> = page.hits.into_iter().map(hit_dto).collect();
        Ok(SearchResponse {
            total: page.total,
            returned: hits.len(),
            next_cursor: page.next_cursor,
            hits,
            warnings,
            hidden_excluded: page.hidden_excluded as u64,
            hidden_formats: effective_hidden(&req.filters.exclude_formats, &req.filters.formats),
        })
    }

    /// Index warnings as agents see them: the catalog folder (an absolute, machine-local path) is
    /// shown as `<catalog>` so no absolute path reaches search output (§7).
    fn agent_warnings(&self, errors: &[(String, String)], warnings: &[String]) -> Vec<String> {
        let cat = self.catalog.display().to_string();
        index_warnings(errors, warnings)
            .into_iter()
            .map(|w| w.replace(&cat, "<catalog>"))
            .collect()
    }

    /// Per-pack load failures and warnings of the latest index sync (issue 14).
    pub fn index_warnings(&self) -> Vec<String> {
        self.index_warnings.lock().clone()
    }

    // ------------------------------------------------------------------ lists (Phase 2)

    /// `list_taxonomy`: kinds and categories with counts, facet vocabularies; `facet` narrows to one.
    pub fn taxonomy(&self, facet: Option<&str>) -> Result<TaxonomyResponse, CatalogError> {
        let tax = Taxonomy::load(&self.catalog);
        let index = &self.cfg.index;
        let l = (|| -> Result<_, CoreError> {
            with_index!(index, |conn| lists::list_taxonomy(&conn, &tax, facet))
        })()
        .map_err(map_core)?;
        Ok(TaxonomyResponse {
            version: l.version,
            built_in: l.built_in,
            kinds: l
                .kinds
                .into_iter()
                .map(|k| KindDto {
                    name: k.name,
                    media: k.media,
                    parent: k.parent,
                    count: k.count,
                    total: k.total,
                    unlisted: k.unlisted,
                })
                .collect(),
            categories: l
                .categories
                .into_iter()
                .map(|c| CategoryDto {
                    name: c.name,
                    kinds: c.kinds,
                    count: c.count,
                    unlisted: c.unlisted,
                })
                .collect(),
            facets: l
                .facets
                .into_iter()
                .map(|f| FacetDto {
                    name: f.name,
                    ty: f.ty.as_str().to_owned(),
                    values: f
                        .values
                        .into_iter()
                        .map(|v| FacetValueDto {
                            value: v.value,
                            count: v.count,
                            in_taxonomy: v.in_taxonomy,
                        })
                        .collect(),
                    truncated: f.truncated,
                })
                .collect(),
            formats: l
                .formats
                .into_iter()
                .map(|f| FormatDto {
                    hidden: self.cfg.hidden_formats().contains(&f.name.to_lowercase()),
                    name: f.name,
                    count: f.count,
                })
                .collect(),
        })
    }

    /// `list_folders`: subfolders and the assets directly in one pack folder.
    pub fn folders(
        &self,
        pack: &str,
        folder: Option<&str>,
        max_assets: usize,
    ) -> Result<FolderListingDto, CatalogError> {
        let index = &self.cfg.index;
        let l = (|| -> Result<_, CoreError> {
            with_index!(index, |conn| lists::list_folders(
                &conn, pack, folder, max_assets
            ))
        })()
        .map_err(map_core)?;
        Ok(FolderListingDto {
            pack: l.pack,
            folder: l.folder,
            parent: l.parent,
            subfolders: l
                .subfolders
                .into_iter()
                .map(|s| SubfolderDto {
                    name: s.name,
                    path: s.path,
                    assets: s.assets,
                })
                .collect(),
            subfolders_total: l.subfolders_total,
            subfolders_truncated: l.subfolders_truncated,
            assets: l
                .assets
                .into_iter()
                .map(|a| FolderAssetDto {
                    id: a.id,
                    handle: a.handle,
                    name: a.name,
                    kind: a.kind,
                    media: a.media,
                    category: a.category,
                    formats: a.formats,
                    paths: a
                        .paths
                        .into_iter()
                        .map(|p| FolderPathDto {
                            format: p.format,
                            path: p.path,
                        })
                        .collect(),
                })
                .collect(),
            assets_total: l.assets_total,
            assets_truncated: l.assets_truncated,
        })
    }

    /// `list_kits`: kits of one pack, or of every pack.
    pub fn kits(&self, pack: Option<&str>) -> Result<KitsResponse, CatalogError> {
        let l = lists::list_kits(&self.catalog, pack).map_err(map_data_or_query)?;
        Ok(KitsResponse {
            kits: l
                .kits
                .into_iter()
                .map(|k| KitDto {
                    kit: k.kit,
                    pack: k.pack,
                    title: k.title,
                    members: k.members,
                })
                .collect(),
            total: l.total,
            truncated: l.truncated,
            warnings: {
                let cat = self.catalog.display().to_string();
                l.warnings
                    .into_iter()
                    .map(|w| w.replace(&cat, "<catalog>"))
                    .collect()
            },
        })
    }

    /// `find_related`: other variants of the same family, kit members, the rest of the sub-pack,
    /// or (mode `rig`, served here: contract v5 §19.24.2) assets whose rig is `exact` or
    /// `compatible` with the asset's. `limit` is 1..=`MAX_RELATED_LIMIT` for every mode.
    pub fn related(
        &self,
        id: &str,
        mode: RelatedMode,
        limit: usize,
    ) -> Result<RelatedResponse, CatalogError> {
        if mode == RelatedMode::Rig {
            if limit == 0 || limit > related::MAX_RELATED_LIMIT {
                return Err(CatalogError::Invalid(format!(
                    "limit must be 1..={}, got {limit}",
                    related::MAX_RELATED_LIMIT
                )));
            }
            return crate::rig::related(self, id, limit);
        }
        let mut rules = RulePacks::embedded();
        let dir = self.catalog.join("rules");
        if dir.is_dir() {
            if let Err(e) = rules.load_dir(&dir) {
                tracing::warn!("catalog rules folder not loaded: {e}");
            }
        }
        let ctx = RelatedContext {
            catalog_dir: &self.catalog,
            rules: &rules,
        };
        let index = &self.cfg.index;
        let r = (|| -> Result<_, CoreError> {
            with_index!(index, |conn| related::find_related(
                &conn, &ctx, id, mode, limit
            ))
        })()
        .map_err(map_data_or_query)?;
        Ok(RelatedResponse {
            id: r.id,
            mode: r.mode.as_str().to_owned(),
            total: r.total,
            related: r
                .related
                .into_iter()
                .map(|h| {
                    let Hit::Asset(hit) = hit_dto(CoreHit::Asset(h.hit)) else {
                        unreachable!("hit_dto maps an asset hit to an asset hit")
                    };
                    RelatedAsset {
                        hit,
                        why: h.why,
                        rig: None,
                    }
                })
                .collect(),
        })
    }

    /// `tags`: tags in use by active assets with counts, most used first. Aggregated from the
    /// in-memory snapshot (hits carry their effective tags), page by page.
    pub fn tags(
        &self,
        packs: &[String],
        prefix: Option<&str>,
        limit: usize,
    ) -> Result<TagsResponse, CatalogError> {
        let prefix = prefix.map(str::to_lowercase).filter(|p| !p.is_empty());
        let mut counts: BTreeMap<String, usize> = BTreeMap::new();
        let mut cursor = None;
        loop {
            let req = SearchRequest {
                filters: asset_core::search::catalog::Filters {
                    packs: packs.to_vec(),
                    ..Default::default()
                },
                limit: MAX_LIMIT,
                cursor: cursor.take(),
                ..Default::default()
            };
            let page = self.cell.search(&req).map_err(map_core)?;
            for h in page.hits {
                if let CoreHit::Asset(a) = h {
                    for t in a.tags {
                        if prefix
                            .as_ref()
                            .is_none_or(|p| t.to_lowercase().starts_with(p))
                        {
                            *counts.entry(t).or_default() += 1;
                        }
                    }
                }
            }
            match page.next_cursor {
                Some(c) => cursor = Some(c),
                None => break,
            }
        }
        let mut tags: Vec<TagCount> = counts
            .into_iter()
            .map(|(tag, count)| TagCount { tag, count })
            .collect();
        tags.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.tag.cmp(&b.tag)));
        let total = tags.len();
        tags.truncate(limit);
        Ok(TagsResponse {
            truncated: total > tags.len(),
            tags,
            total,
        })
    }

    // ------------------------------------------------------------------ packs

    /// `list_packs`: every pack with its committed release and whether this machine has its folder.
    pub fn packs(&self) -> Result<Vec<PackDto>, CatalogError> {
        let roots = self.roots.lock().clone();
        let rows = db_packs(&self.cfg.index, &roots).map_err(map_data)?;
        let catalog = self.cfg.catalog().ok().map(Path::to_path_buf);
        Ok(rows
            .into_iter()
            .map(|r| {
                // `own` and the detection date live only in pack.yaml (§19.27.2, §19.27.3).
                let yaml = catalog.as_ref().and_then(|c| {
                    let id: PackId = r.slug.parse().ok()?;
                    PackYaml::load(&PackYaml::path_in(c, &id)).ok()
                });
                PackDto {
                    own: yaml.as_ref().is_some_and(|y| y.own),
                    license_detected: yaml
                        .as_ref()
                        .and_then(|y| y.license.as_ref())
                        .and_then(|l| l.detected.clone()),
                    pack: r.slug,
                    title: r.title,
                    publisher: r.publisher,
                    license: r.license,
                    commit_to_repo: r.commit_to_repo,
                    release: r.release,
                    assets: r.assets,
                    available: r.available,
                }
            })
            .collect())
    }

    // ------------------------------------------------------------------ show

    /// The rig of asset `id` and its matches (contract v5 §19.24.2), computed by
    /// [`crate::rig`] from index `assets.rig` and cached analysis rows; `None` when the asset has
    /// no rig signature. Filled into [`AssetDetail::rig`] by MCP `get_asset`, CLI `show` and the
    /// app's `get_asset_view` only.
    pub fn asset_rig(&self, id: &str) -> Result<Option<crate::dto::RigSummary>, CatalogError> {
        crate::rig::summary(self, id)
    }

    /// `get_asset` for an ID or a handle (current or old; an old one reports `redirectedFrom`).
    pub fn asset(&self, key: &str) -> Result<AssetDetail, CatalogError> {
        let rec = self.asset_rows(key)?;
        let (mut reps_rec, mut comps_rec) = (rec.reps.clone(), rec.companions.clone());
        let mut from_ledger = false;
        if rec.status == Status::Tombstoned {
            // No file rows for a tombstoned asset: its last files come from the ledger line.
            if let Some((r, c)) =
                core_read::tombstone_files(&self.catalog, &rec).map_err(map_data)?
            {
                reps_rec = r;
                comps_rec = c;
                from_ledger = true;
            }
        }
        let reps: Vec<RepDto> = reps_rec
            .iter()
            .map(|r| RepDto {
                format: r.format.clone(),
                path: r.rel.clone(),
                // A tombstoned asset's sizes are unknown (the ledger has none).
                size: (!from_ledger).then_some(r.size),
                hash: r.hash.clone(),
            })
            .collect();
        let mut companions: BTreeMap<String, Vec<CompanionDto>> = BTreeMap::new();
        let mut companions_truncated = false;
        for c in &comps_rec {
            let v = companions.entry(c.format.clone()).or_default();
            if v.len() >= crate::resolve::MAX_COMPANIONS {
                companions_truncated = true;
                continue;
            }
            v.push(CompanionDto {
                path: c.rel.clone(),
                via: c.via.clone(),
            });
        }
        let kits = related::kit_memberships(&self.catalog, &rec.pack, &rec.id)
            .map_err(map_data)?
            .into_iter()
            .map(|k| KitMembership {
                kit: k.kit,
                role: k.role,
            })
            .collect();
        let facets = rec.facets_by_name();
        Ok(AssetDetail {
            id: rec.id,
            handle: rec.handle,
            redirected_from: rec.redirected_from,
            name: rec.name,
            kind: rec.kind,
            media: rec.media,
            category: rec.category,
            pack: rec.pack,
            subpack: rec.subpack,
            license: rec.license,
            status: status_name(rec.status).to_owned(),
            first_seen: rec.first_seen,
            last_seen: rec.last_seen,
            changed_in: rec.changed_in,
            reps,
            companions,
            companions_truncated,
            tags: rec
                .tags
                .into_iter()
                .map(|t| TagDto {
                    tag: t.tag,
                    source: t.source,
                    confidence: t.confidence,
                    provisional: t.provisional,
                })
                .collect(),
            facets,
            kits,
            analysis: None,
            rig: None,
        })
    }

    /// Everything the index holds for one asset, by ID or handle. `NotFound` when neither exists;
    /// a key of the wrong shape is `Invalid`.
    pub(crate) fn asset_rows(&self, key: &str) -> Result<AssetRecord, CatalogError> {
        db_asset(&self.cfg.index, key.trim())
            .map_err(map_core_key)?
            .ok_or_else(|| {
                let key = key.trim();
                // §19.27.1: an asset of a removed pack is named as such, not as unknown.
                let removed = self
                    .cfg
                    .catalog()
                    .ok()
                    .and_then(|c| crate::packs::removed_pack_of(c, key));
                match removed {
                    Some((pack, date)) => CatalogError::NotFound(
                        crate::packs::removed_asset_message(key, &pack, date.as_deref()),
                    ),
                    None => CatalogError::NotFound(format!("no asset {key}")),
                }
            })
    }

    /// [`core_read::unresolved_obj_maps`] over one index session (FE-7 D2). Many assets over a
    /// session kept between calls: [`HeldIndex`] (contract v5 §19.26.9).
    pub(crate) fn unresolved_obj_maps(
        &self,
        ids: &[&str],
    ) -> Result<HashMap<String, Vec<(String, String)>>, CatalogError> {
        db_unresolved_obj_maps(&self.cfg.index, ids).map_err(map_core)
    }
}

/// The hidden formats a search applies (contract v5 §19.25.6): `exclude` minus the formats named
/// in `formats`, lowercased, deduplicated, in the §19.25.6 order. Empty: nothing hidden.
pub fn effective_hidden(exclude: &[String], formats: &[String]) -> Vec<String> {
    let named: Vec<String> = formats.iter().map(|f| f.trim().to_lowercase()).collect();
    let mut out: Vec<String> = Vec::new();
    for e in exclude {
        let e = e.trim().to_lowercase();
        if !e.is_empty() && !named.contains(&e) && !out.contains(&e) {
            out.push(e);
        }
    }
    asset_core::formats::sort_formats(&mut out);
    out
}

pub(crate) fn hit_dto(h: CoreHit) -> Hit {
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

/// Core errors from the list and related queries: bad input (an unknown pack, a limit, a mode) is
/// the caller's; unreadable authored files are data problems.
fn map_data_or_query(e: CoreError) -> CatalogError {
    match e {
        CoreError::Yaml { .. } => CatalogError::Core(e),
        other => map_core(other),
    }
}

fn status_name(s: Status) -> &'static str {
    match s {
        Status::Active => "active",
        Status::Tombstoned => "tombstoned",
    }
}

// ---------------------------------------------------------------------------------------------
// Index reads. Issue 10: all SQL lives in `asset_core::index::read` and `asset_core::search::lists`;
// this crate does not depend on `rusqlite`, so the connection never leaves the macro below.
// ---------------------------------------------------------------------------------------------

fn db_packs(index: &Path, roots: &Roots) -> Result<Vec<PackRecord>, CoreError> {
    with_index!(index, |conn| core_read::list_packs(&conn, |slug| {
        slug.parse::<PackId>()
            .map(|p| roots.root(&p).is_ok())
            .unwrap_or(false)
    }))
}

fn db_asset(index: &Path, key: &str) -> Result<Option<AssetRecord>, CoreError> {
    with_index!(index, |conn| core_read::get_asset(&conn, key))
}

fn db_unresolved_obj_maps(
    index: &Path,
    ids: &[&str],
) -> Result<HashMap<String, Vec<(String, String)>>, CoreError> {
    with_index!(index, |conn| core_read::unresolved_obj_maps(&conn, ids))
}

// ---------------------------------------------------------------------------------------------
// A held index read session (contract v5 §19.26.9): the shared read lock and one connection,
// kept across calls by `preview::VersionLookup`. While it is held a rebuild (exclusive lock)
// waits, so the holder must release it on request (the app does before every refresh) and the
// file it reads is always the current one. The connection type is never named here (this crate
// has no `rusqlite` dependency): it is boxed and recovered through the opener's return type.
// ---------------------------------------------------------------------------------------------

/// The connection inside a box, typed by the function that opened it.
fn held<C: 'static>(
    _open: fn(&Path) -> Result<C, CoreError>,
    b: &(dyn std::any::Any + Send),
) -> Result<&C, CoreError> {
    b.downcast_ref::<C>()
        .ok_or_else(|| CoreError::Invalid("held index connection of another type".into()))
}

/// An open index read session: lock, connection, and the epoch it was opened at.
pub(crate) struct HeldIndex {
    /// Dropped before `_lock` (field order): the connection closes before the lock is released.
    conn: Box<dyn std::any::Any + Send>,
    _lock: Option<std::fs::File>,
    pub(crate) path: PathBuf,
    pub(crate) epoch: String,
    pub(crate) opened: Instant,
}

impl std::fmt::Debug for HeldIndex {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HeldIndex")
            .field("path", &self.path)
            .field("epoch", &self.epoch)
            .finish_non_exhaustive()
    }
}

impl HeldIndex {
    /// Take the shared read lock and open a reader on `index`.
    pub(crate) fn open(index: &Path) -> Result<HeldIndex, CoreError> {
        let lock = build::lock_for_read(index)?;
        let conn = schema::open_reader(index)?;
        let epoch = schema::read_meta(&conn)?
            .map(|m| m.epoch)
            .unwrap_or_default();
        Ok(HeldIndex {
            conn: Box::new(conn),
            _lock: lock,
            path: index.to_path_buf(),
            epoch,
            opened: Instant::now(),
        })
    }

    /// The head row, representations and companions of many assets by ID (FE-7 M4: batched
    /// statements; tags and facets are not read). `None` for an unknown ID; handles are not
    /// resolved.
    pub(crate) fn asset_rows_many(
        &self,
        ids: &[&str],
    ) -> Result<Vec<Option<AssetRecord>>, CoreError> {
        core_read::get_assets_files(held(schema::open_reader, &*self.conn)?, ids)
    }

    /// [`CatalogReader::unresolved_obj_maps`] on this session.
    pub(crate) fn unresolved_obj_maps(
        &self,
        ids: &[&str],
    ) -> Result<HashMap<String, Vec<(String, String)>>, CoreError> {
        core_read::unresolved_obj_maps(held(schema::open_reader, &*self.conn)?, ids)
    }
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

    // Every pack folder, removed ones included (§19.27.1): their files and IDs still count.
    let slugs = build::list_all_pack_slugs(&catalog).map_err(map_data)?;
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
