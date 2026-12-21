//! App commands as plain functions (§19.5.4). Owner: WP-61. `src-tauri` wraps each in a
//! `#[tauri::command]` of the same name (snake_case) run on the blocking pool; the bridge maps
//! `POST /api/{name}` to [`dispatch`]. Arguments are camelCase JSON objects named as below.
//!
//! This file also holds the core's state ([`Inner`]) and [`start_with`], which takes [`Hooks`]:
//! the seams tests use for a temporary data folder and for fakes of the WP-43 functions
//! (thumbnail source, asset analysis, job runner). The app passes `Hooks::default()`.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use asset_catalog::config::{Config, Flags};
use asset_catalog::dto::ResolvedFile;
use asset_catalog::preview::{CardVersion, Thumb, VersionLookup};
use asset_catalog::reader::{map_core, CatalogReader};
use asset_catalog::CatalogError;
use asset_core::search::catalog::{Catalog, Filters, StatusFilter};
use asset_core::search::related::RelatedMode;
use asset_core::types::PackId;
use asset_core::CoreError;
use parking_lot::{Condvar, Mutex, RwLock};
use serde_json::Value;

use crate::dto::*;
use crate::jobs::{JobCtx, JobEmit, JobRunner, Jobs};
use crate::thumbs::{default_workers, FrameRenderFn, PreviewThumbs, ThumbPool, ThumbSource};
use crate::{AppCore, AppEvent, EventSink, StartOptions};

mod catalog_admin;
pub use catalog_admin::{
    add_pack, detect_git, detect_licenses, edit_pack, folder_path, init_catalog, list_packs,
    list_removed_packs, locate_pack, pack_folder, preflight_pack, refresh_pack, remove_pack,
    restore_pack, rule_pack_names, PREFLIGHT_MAX_ENTRIES, PREFLIGHT_TIME_CAP,
};
mod pack_update;
pub use pack_update::{
    add_pack_listing, apply_update, cli_info, discard_update, get_staged_update, preflight_listing,
    preflight_update, stage_update, LISTING_MAX_BYTES,
};

// ------------------------------------------------------------------------------- names

/// Every command [`dispatch`] serves (the Tauri names, §19.5.4).
pub const COMMANDS: [&str; 43] = [
    "get_app_state",
    "set_catalog",
    "update_settings",
    "search",
    "facet_counts",
    "get_cards",
    "get_asset_view",
    "list_related",
    "compatible_clips",
    "list_taxonomy",
    "list_kits",
    "list_folders",
    "set_viewport",
    "copy_paths",
    "list_projects",
    "import_into_project",
    "tag_assets",
    "start_job",
    "cancel_job",
    // Catalog management (WP-68).
    "preflight_pack",
    "add_pack",
    "list_packs",
    "locate_pack",
    "detect_git",
    "init_catalog",
    // Pack update, listings, CLI (WP-69).
    "preflight_update",
    "stage_update",
    "get_staged_update",
    "apply_update",
    "discard_update",
    "preflight_listing",
    "add_pack_listing",
    "cli_info",
    // Licence and hidden formats (contract v5 §19.24.3, §19.25.6).
    "get_pack_license",
    "set_pack_license",
    "set_hidden_formats",
    // Pack management and licence detection (contract v5 §19.27, WP-78).
    "remove_pack",
    "restore_pack",
    "edit_pack",
    "list_removed_packs",
    "detect_licenses",
    "refresh_pack",
    "folder_path",
];

/// Commands that need a window; [`dispatch`] answers `unsupported`.
pub const WINDOW_ONLY: [&str; 7] = [
    "pick_catalog",
    "pick_folder",
    "pick_file",
    "start_drag",
    "reveal",
    "reveal_folder",
    "toggle_fullscreen",
];

/// Commands that write files (config, settings, a project, the catalog's tag files, and through
/// the `analyze` / `thumbs` jobs the analysis cache, the thumbnail cache and the index). The bridge
/// serves them only with `--allow-writes`; the app is not affected (WP-65 L5).
///
/// Catalog management (WP-68) is gated the same way: `add_pack`, `locate_pack` and `init_catalog`
/// write the catalog, `roots.toml` and the index; `preflight_pack` writes nothing but walks any
/// folder the caller names, so it is only served where adding is.
///
/// Pack update and listings (WP-69): `stage_update` writes the machine-local staging folder and
/// hash cache, `apply_update` and `add_pack_listing` the catalog, `discard_update` deletes a
/// staging folder; `preflight_update` and `preflight_listing` write nothing but read any folder or
/// file the caller names, so they are gated like `preflight_pack`.
///
/// Licence and hidden formats (contract v5 §19.24.3, §19.25.6): `set_pack_license` writes the
/// catalog's `pack.yaml` and the index, `set_hidden_formats` the machine-local `config.toml`.
pub const WRITE_COMMANDS: [&str; 22] = [
    "set_catalog",
    "import_into_project",
    "tag_assets",
    "update_settings",
    "start_job",
    "preflight_pack",
    "add_pack",
    "locate_pack",
    "init_catalog",
    "preflight_update",
    "stage_update",
    "apply_update",
    "discard_update",
    "preflight_listing",
    "add_pack_listing",
    "set_pack_license",
    "set_hidden_formats",
    "remove_pack",
    "restore_pack",
    "edit_pack",
    "detect_licenses",
    "refresh_pack",
];

/// Gallery card windows are 200 rows; anything far beyond that is a client bug.
const MAX_CARD_ROWS: usize = 2_000;
/// Values listed per facet (the rest is `other`, §19.5.6 "top 50").
const MAX_FACET_VALUES: usize = 50;
/// Assets per `list_folders` call: the core's own maximum (WP-66 D1: 500 here against 200 in
/// asset-core made every call fail).
pub const MAX_FOLDER_ASSETS: usize = asset_core::search::lists::MAX_FOLDER_ASSETS;
/// IDs per `copy_paths` / drag-out.
const MAX_IDS: usize = 500;
/// Background index refresh (the reader's throttle, §6).
const REFRESH_INTERVAL: Duration = Duration::from_secs(2);
/// Background refresh while a job runs (WP-65 H1): `analyze` commits every 256 files, and each
/// refresh that sees a new generation makes the UI search again. The job's end still refreshes.
pub const JOB_REFRESH_INTERVAL: Duration = Duration::from_secs(30);
/// One budgeted call of `analyze` / `warm` inside a job: the cancellation granularity. A job
/// plans once and steps through its plan in chunks of this length (contract v5 §19.24.1).
const JOB_CHUNK: Duration = Duration::from_secs(2);
/// Events kept for the bridge's long-poll.
const EVENT_LOG: usize = 512;

// ------------------------------------------------------------------------------- state

pub type AnalysisFn =
    Arc<dyn Fn(&CatalogReader, &str) -> Result<AssetAnalysis, CatalogError> + Send + Sync>;
pub type EnvFn = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

/// Seams for tests (and the bridge's platform name). `Hooks::default()` is the app.
#[derive(Clone, Default)]
pub struct Hooks {
    /// Data folder instead of `%LOCALAPPDATA%\com.echozed.assetarium`.
    pub data_dir: Option<PathBuf>,
    /// Environment lookup for `ASSETARIUM_*` (default: the process environment).
    pub env: Option<EnvFn>,
    /// `AppState.platform` (the bridge says `bridge`).
    pub platform: Option<String>,
    /// Thumbnail source (default: `PreviewService`, WP-43).
    pub thumbs: Option<Arc<dyn ThumbSource>>,
    /// Asset analysis (default: `asset_catalog::analysis::asset_analysis`, WP-43).
    pub analysis: Option<AnalysisFn>,
    /// Job runner (default: chunked `analysis::analyze` / `PreviewService::warm`).
    pub job_runner: Option<JobRunner>,
    /// Background index refresh period (default 2 s; at least [`JOB_REFRESH_INTERVAL`] while a
    /// job runs); `Some(Duration::ZERO)` turns it off.
    pub refresh_interval: Option<Duration>,
    /// Thumbnail workers (default `max(1, cores - 1)`).
    pub thumb_workers: Option<usize>,
    /// Wall time of one chunk of the `pack` job (default 2 s, as `analyze`); `Some(ZERO)` makes
    /// every chunk the minimum the resumable hasher does (tests of cancel and resume, WP-68).
    pub pack_chunk: Option<Duration>,
    /// Time cap of the `preflight_pack` walk (default [`PREFLIGHT_TIME_CAP`]).
    pub preflight_cap: Option<Duration>,
    /// The running app's executable (default `std::env::current_exe()`): `cli_info` looks for
    /// `assetarium-cli` beside it (WP-69).
    pub exe_path: Option<PathBuf>,
    /// Wall time of one step of an `analyze` / `thumbs` job, also in the chain after a pack add
    /// or update (default [`JOB_CHUNK`], 2 s; contract v5 §19.24.1).
    pub job_chunk: Option<Duration>,
    /// Rows per batch of the background card-version pass (default [`VERSION_WARM_CHUNK`]).
    pub version_warm_chunk: Option<usize>,
}

/// The open catalog.
pub(crate) struct Session {
    pub(crate) cfg: Config,
    pub(crate) reader: CatalogReader,
    pub(crate) thumbs: Arc<dyn ThumbSource>,
    flags: Mutex<Option<Arc<FlagSets>>>,
    /// A background computation of `flags` is running (rapid searches start only one).
    warming: AtomicBool,
    /// Rig signature -> assets of this snapshot (M3), built on the first rig lookup.
    rigs: Mutex<Option<Arc<RigIndex>>>,
    /// Held while `rigs` is built, so concurrent lookups build it once.
    rigs_build: Mutex<()>,
    /// Card `thumbVersion`s of this snapshot by row (FE-7 M4), filled by `get_cards` and by a
    /// background pass after a search.
    versions: Mutex<Option<VersionMemo>>,
    /// The card-version lookup of `get_cards` (contract v5 §19.26.9), opened with the session.
    fg: Mutex<VersionLookup>,
    /// The card-version lookup of the background pass: its own lock, so a card call never
    /// waits for a background batch.
    bg: Mutex<VersionLookup>,
    /// While non-zero (an index sync is running), the lookups close their index session after
    /// each call, so a rebuild's exclusive lock is never held up by them (see
    /// [`Session::with_lookups_released`]).
    lookups_paused: AtomicU32,
    /// The background pass over every row of the snapshot is running.
    versions_warming: AtomicBool,
    /// (epoch, generation) of the last snapshot the background pass finished.
    versions_warmed: Mutex<Option<(String, i64)>>,
    /// Rows per batch of the background pass ([`Hooks::version_warm_chunk`]).
    warm_chunk: usize,
}

/// `thumbVersion`s of one snapshot, by row (contract v5 §19.26.9). `Known` and `Pending` are
/// remembered for the snapshot (epoch, generation): a dependency card without its analysis row
/// (or a MAT whose GUIDs need a read) is not asked again until the generation moves (an
/// `analyze` that writes its row moves it) or its first thumbnail is served (its token then
/// stands in). `Unknown` (an error) is asked again. Every other input of a version is in the
/// index (generation) or a committed manifest (release).
struct VersionMemo {
    epoch: String,
    generation: i64,
    by_row: Vec<Slot>,
}

/// One row of a [`VersionMemo`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Slot {
    #[default]
    Unset,
    Known([u8; VERSION_LEN]),
    Pending,
}

/// `asset_catalog::preview::key_version` is 12 hex digits.
const VERSION_LEN: usize = 12;
/// A card-version lookup unused this long closes its index session (§19.26.9).
const LOOKUP_IDLE: Duration = Duration::from_secs(1);
/// Rows per batch of the background version pass.
const VERSION_WARM_CHUNK: usize = 2000;

impl VersionMemo {
    fn fits(&self, snap: &Catalog) -> bool {
        self.generation == snap.generation() && self.epoch == snap.epoch()
    }

    /// The remembered version of `row`; `None` when it was never asked (or was `Unknown`).
    fn get(&self, row: u32) -> Option<CardVersion> {
        match self.by_row.get(row as usize).copied().unwrap_or_default() {
            Slot::Unset => None,
            Slot::Pending => Some(CardVersion::Pending),
            Slot::Known(v) => std::str::from_utf8(&v)
                .ok()
                .map(|v| CardVersion::Known(v.to_owned())),
        }
    }

    fn put(&mut self, row: u32, v: &CardVersion) {
        let Some(slot) = self.by_row.get_mut(row as usize) else {
            return;
        };
        match v {
            CardVersion::Known(v) => {
                if let Ok(b) = <[u8; VERSION_LEN]>::try_from(v.as_bytes()) {
                    *slot = Slot::Known(b);
                }
            }
            CardVersion::Pending => *slot = Slot::Pending,
            CardVersion::Unknown => {}
        }
    }
}

/// Active rigged or animated assets of one snapshot by ID (from the cached analysis), so a
/// selection does not read up to [`MAX_CLIP_CANDIDATES`] analyses each time (WP-65 M3). Which
/// of them relate to a selection comes from `asset_catalog::rig` (contract v5 §19.24.2).
struct RigIndex {
    epoch: String,
    generation: i64,
    by_id: HashMap<String, Arc<RigMember>>,
}

/// One asset of a [`RigIndex`]: its detail and the clip names of each representation.
struct RigMember {
    detail: asset_catalog::dto::AssetDetail,
    clips: Vec<(String, Vec<String>)>,
}

/// Per-row `rigged` / `animated` of one snapshot (the core's `AssetHit` does not carry them).
struct FlagSets {
    epoch: String,
    generation: i64,
    rigged: Vec<bool>,
    animated: Vec<bool>,
}

struct EventLog {
    last: u64,
    buf: VecDeque<(u64, AppEvent)>,
}

/// The core's state (the one field of `AppCore`).
pub(crate) struct Inner {
    me: Weak<AppCore>,
    data_dir: PathBuf,
    env: EnvFn,
    flags: RwLock<Flags>,
    settings_file: PathBuf,
    settings: RwLock<Settings>,
    sink: Arc<dyn EventSink>,
    hooks: Hooks,
    platform: String,
    session: RwLock<Option<Arc<Session>>>,
    setup_problem: RwLock<Option<String>>,
    pub(crate) pool: ThumbPool,
    pub(crate) jobs: Jobs,
    /// asset id -> `thumb_token` of the last cacheable thumbnail served (cleared when the
    /// generation moves).
    tokens: Mutex<HashMap<String, String>>,
    last_generation: Mutex<Option<i64>>,
    events: Mutex<EventLog>,
    events_cv: Condvar,
    stop: AtomicBool,
    refresher: Mutex<Option<std::thread::JoinHandle<()>>>,
    /// Serializes catalog switches.
    open_lock: Mutex<()>,
    /// Formats hidden on this machine (`config.toml` `[search] hidden_formats`, contract v5
    /// §19.25.6), normalized; read at start, replaced by `set_hidden_formats`.
    hidden_formats: RwLock<Vec<String>>,
}

fn os_platform() -> &'static str {
    if cfg!(windows) {
        "windows"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else {
        "linux"
    }
}

/// [`AppCore::start`] with seams. Never fails on a missing or broken catalog (setup mode).
pub fn start_with(
    opts: StartOptions,
    sink: Arc<dyn EventSink>,
    hooks: Hooks,
) -> Result<Arc<AppCore>, AppError> {
    let env: EnvFn = hooks
        .env
        .clone()
        .unwrap_or_else(|| Arc::new(|k: &str| std::env::var(k).ok()));
    let (data_dir, data_problem) = match &hooks.data_dir {
        Some(d) => (d.clone(), None),
        None => match asset_catalog::config::default_data_dir() {
            Ok(d) => (d, None),
            Err(e) => (PathBuf::from("."), Some(e.to_string())),
        },
    };
    let settings_file = opts
        .settings_file
        .clone()
        .unwrap_or_else(|| data_dir.join("app-settings.json"));
    let settings = crate::settings::load(&settings_file);
    let platform = hooks
        .platform
        .clone()
        .unwrap_or_else(|| os_platform().to_owned());
    let workers = hooks.thumb_workers.unwrap_or_else(default_workers);
    let interval = hooks.refresh_interval.unwrap_or(REFRESH_INTERVAL);
    let hidden_formats = asset_catalog::config::read_hidden_formats(
        &data_dir.join(asset_catalog::config::CONFIG_FILE),
    );

    let core = Arc::new_cyclic(|me: &Weak<AppCore>| {
        let w = me.clone();
        let render: FrameRenderFn = Arc::new(move |asset: &str, size: u32, frame: u32| {
            let core = w
                .upgrade()
                .ok_or_else(|| "unavailable: shutting down".to_owned())?;
            if frame == 0 {
                render_thumb(&core, asset, size)
            } else {
                render_frame(&core, asset, size, frame)
            }
        });
        AppCore {
            inner: Inner {
                me: me.clone(),
                data_dir,
                env,
                flags: RwLock::new(opts.flags.clone()),
                settings_file,
                settings: RwLock::new(settings),
                sink,
                hooks,
                platform,
                session: RwLock::new(None),
                setup_problem: RwLock::new(None),
                pool: ThumbPool::with_frames(workers, render),
                jobs: Jobs::new(),
                tokens: Mutex::new(HashMap::new()),
                last_generation: Mutex::new(None),
                // Numbers start at 1 so the `next` a new client receives is never 0 (which
                // would read as "new client" again and turn the long-poll into a busy loop).
                events: Mutex::new(EventLog {
                    last: 1,
                    buf: VecDeque::new(),
                }),
                events_cv: Condvar::new(),
                stop: AtomicBool::new(false),
                refresher: Mutex::new(None),
                open_lock: Mutex::new(()),
                hidden_formats: RwLock::new(hidden_formats),
            },
        }
    });

    {
        let _g = core.inner.open_lock.lock();
        let opened = core.inner.open_session();
        core.inner.install(opened);
    }
    if let Some(p) = data_problem {
        *core.inner.setup_problem.write() = Some(p);
    }
    tracing::info!(
        "Assetarium {} core started ({})",
        env!("CARGO_PKG_VERSION"),
        if core.inner.session().is_some() {
            "catalog open"
        } else {
            "setup mode"
        }
    );

    if !interval.is_zero() {
        let w = Arc::downgrade(&core);
        let h = std::thread::Builder::new()
            .name("index-refresh".into())
            .spawn(move || refresher(w, interval))
            .map_err(|e| AppError::new("error", format!("cannot start refresher: {e}")))?;
        *core.inner.refresher.lock() = Some(h);
    }

    if opts.background_jobs && core.inner.settings.read().auto_analyze {
        if let Some(s) = core.inner.session() {
            let w = Arc::downgrade(&core);
            let _ = std::thread::Builder::new()
                .name("auto-analyze".into())
                .spawn(move || {
                    let pending = guarded("analysis", || {
                        asset_catalog::analysis::pending(&s.cfg).map_err(cat_err)
                    });
                    match pending {
                        Ok(p) if p.values().sum::<u64>() > 0 => {
                            if let Some(core) = w.upgrade() {
                                let _ = start_job(&core, "analyze");
                            }
                        }
                        Ok(_) => {}
                        Err(e) => tracing::info!("auto-analyze skipped: {e}"),
                    }
                });
        }
    }
    Ok(core)
}

fn refresher(w: Weak<AppCore>, interval: Duration) {
    let tick = Duration::from_millis(50).min(interval);
    let mut last = Instant::now();
    loop {
        std::thread::sleep(tick);
        let Some(core) = w.upgrade() else { return };
        if core.inner.stop.load(Ordering::Relaxed) {
            return;
        }
        // An idle card lookup lets go of the index's read lock (§19.26.9), so a rebuild that
        // another process or a job starts never waits on it for long.
        if let Some(s) = core.inner.session() {
            s.release_idle_lookups();
        }
        // While a job runs, at most every 30 s (H1); the job refreshes once more when it ends.
        let due = if core.inner.jobs.any_running() {
            interval.max(JOB_REFRESH_INTERVAL)
        } else {
            interval
        };
        if last.elapsed() < due {
            continue;
        }
        last = Instant::now();
        if let Err(e) = core.refresh_now() {
            tracing::warn!("index refresh failed: {e}");
        }
    }
}

pub(crate) fn shutdown(core: &AppCore) {
    let inner = &core.inner;
    if inner.stop.swap(true, Ordering::Relaxed) {
        return;
    }
    let deadline = Instant::now() + Duration::from_secs(2);
    inner.events_cv.notify_all();
    inner.jobs.shutdown(deadline);
    inner.pool.shutdown_until(deadline);
    if let Some(h) = inner.refresher.lock().take() {
        while !h.is_finished() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        if h.is_finished() {
            let _ = h.join();
        }
    }
}

impl Inner {
    pub(crate) fn session(&self) -> Option<Arc<Session>> {
        self.session.read().clone()
    }

    fn need_session(&self) -> Result<Arc<Session>, AppError> {
        self.session().ok_or_else(|| {
            AppError::new(
                "no_catalog",
                "no catalog is open: choose the catalog folder first",
            )
        })
    }

    fn config(&self) -> Result<Config, AppError> {
        let flags = self.flags.read().clone();
        Config::resolve_with(&flags, &self.data_dir, &*self.env).map_err(cat_err)
    }

    /// `Ok(None)`: no catalog configured.
    fn open_session(&self) -> Result<Option<Arc<Session>>, AppError> {
        let cfg = self.config()?;
        if cfg.catalog.is_none() {
            return Ok(None);
        }
        Ok(Some(self.open_at(cfg)?))
    }

    fn open_at(&self, cfg: Config) -> Result<Arc<Session>, AppError> {
        // The reader would open a missing folder as an empty catalog; the app shows setup
        // instead (a moved catalog or an unplugged drive must not look like "no assets").
        let dir = cfg.catalog().map_err(cat_err)?;
        if !dir.is_dir() {
            return Err(AppError::new(
                "unavailable",
                format!("the catalog folder {} does not exist", dir.display()),
            ));
        }
        // The app refreshes on its own schedule (`refresher`), so the reader's throttle is off.
        let reader = CatalogReader::open_with_interval(&cfg, Duration::ZERO).map_err(cat_err)?;
        let thumbs: Arc<dyn ThumbSource> = match &self.hooks.thumbs {
            Some(t) => t.clone(),
            None => Arc::new(PreviewThumbs::new(&cfg)),
        };
        // The card lookup is opened with the session (§19.26.9); a failure only means the first
        // card call opens it.
        let mut fg = VersionLookup::new();
        if let Err(e) = fg.open(&reader) {
            tracing::debug!("card versions: lookup not opened: {e}");
        }
        Ok(Arc::new(Session {
            cfg,
            reader,
            thumbs,
            flags: Mutex::new(None),
            warming: AtomicBool::new(false),
            rigs: Mutex::new(None),
            rigs_build: Mutex::new(()),
            versions: Mutex::new(None),
            fg: Mutex::new(fg),
            bg: Mutex::new(VersionLookup::new()),
            lookups_paused: AtomicU32::new(0),
            versions_warming: AtomicBool::new(false),
            versions_warmed: Mutex::new(None),
            warm_chunk: self
                .hooks
                .version_warm_chunk
                .unwrap_or(VERSION_WARM_CHUNK)
                .max(1),
        }))
    }

    fn install(&self, opened: Result<Option<Arc<Session>>, AppError>) {
        let generation = match &opened {
            Ok(Some(s)) => Some(s.reader.generation()),
            _ => None,
        };
        match opened {
            Ok(s) => {
                // Card versions of the new snapshot are made in the background from the start,
                // so the first gallery pages are lookups (FE-7 M4).
                if let Some(s) = &s {
                    s.warm_versions();
                }
                *self.session.write() = s;
                *self.setup_problem.write() = None;
            }
            Err(e) => {
                tracing::warn!("catalog not opened: {e}");
                *self.session.write() = None;
                *self.setup_problem.write() = Some(e.message);
            }
        }
        self.tokens.lock().clear();
        *self.last_generation.lock() = generation;
    }

    pub(crate) fn emit(&self, event: AppEvent) {
        self.sink.emit(&event);
        let mut log = self.events.lock();
        log.last += 1;
        let seq = log.last;
        log.buf.push_back((seq, event));
        while log.buf.len() > EVENT_LOG {
            log.buf.pop_front();
        }
        drop(log);
        self.events_cv.notify_all();
    }

    /// Cards carry the token of the last cacheable thumbnail served for the asset; a transient
    /// placeholder forgets it, so no card points at a URL pinned to a temporary error.
    pub(crate) fn remember_token(&self, asset: &str, t: &Thumb) {
        if !crate::protocol::cacheable(t) {
            self.tokens.lock().remove(asset);
            return;
        }
        let token = crate::protocol::thumb_token(t);
        let mut t = self.tokens.lock();
        if t.get(asset) != Some(&token) {
            t.insert(asset.to_owned(), token);
        }
    }

    fn analysis(&self, s: &Session, id: &str) -> Option<AssetAnalysis> {
        let r = guarded("analysis", || match &self.hooks.analysis {
            Some(f) => f(&s.reader, id).map_err(cat_err),
            None => asset_catalog::analysis::asset_analysis(&s.reader, id).map_err(cat_err),
        });
        match r {
            Ok(a) => Some(a),
            Err(e) => {
                tracing::debug!("no analysis for {id}: {e}");
                None
            }
        }
    }

    /// `CatalogChanged` when the snapshot generation moved since the last check.
    fn check_generation(&self, s: &Session) -> bool {
        let g = s.reader.generation();
        let mut last = self.last_generation.lock();
        if *last == Some(g) {
            return false;
        }
        *last = Some(g);
        drop(last);
        self.tokens.lock().clear();
        self.emit(AppEvent::CatalogChanged { generation: g });
        true
    }
}

impl Session {
    /// `thumbVersion`s of `rows` (with their asset IDs) of `snap` (FE-7 M4, contract v5
    /// §19.26.9): remembered versions (known or pending) from the memo; then a single-file
    /// source from the snapshot itself; the rest from the thumbnail source in one batch through
    /// `lookup` (its index session and cache connection stay open between calls). New known and
    /// pending versions are remembered for the snapshot.
    fn card_versions(
        &self,
        snap: &Catalog,
        rows: &[(u32, &str)],
        lookup: &Mutex<VersionLookup>,
    ) -> Vec<CardVersion> {
        let mut out: Vec<CardVersion> = vec![CardVersion::Unknown; rows.len()];
        let mut miss: Vec<usize> = Vec::new();
        {
            let memo = self.versions.lock();
            let m = memo.as_ref().filter(|m| m.fits(snap));
            for (i, (row, _)) in rows.iter().enumerate() {
                match m.and_then(|m| m.get(*row)) {
                    Some(v) => out[i] = v,
                    None => miss.push(i),
                }
            }
        }
        if miss.is_empty() {
            return out;
        }
        let mut fresh: Vec<usize> = Vec::new();
        let mut need: Vec<usize> = Vec::new();
        for i in miss {
            match self.thumbs.snapshot_version(snap, rows[i].0) {
                Some(v) => {
                    out[i] = CardVersion::Known(v);
                    fresh.push(i);
                }
                None => need.push(i),
            }
        }
        if !need.is_empty() {
            let asked: Vec<(u32, &str)> = need.iter().map(|&i| rows[i]).collect();
            let got = {
                let mut l = lookup.lock();
                let got = guarded("thumbnail version", || {
                    Ok(self.thumbs.versions(&mut l, &self.reader, snap, &asked))
                })
                .unwrap_or_default();
                if self.lookups_paused.load(Ordering::Acquire) > 0 {
                    l.release();
                }
                got
            };
            for (&i, v) in need.iter().zip(got) {
                if v != CardVersion::Unknown {
                    fresh.push(i);
                }
                out[i] = v;
            }
        }
        if !fresh.is_empty() {
            let mut memo = self.versions.lock();
            if !memo.as_ref().is_some_and(|m| m.fits(snap)) {
                *memo = Some(VersionMemo {
                    epoch: snap.epoch().to_owned(),
                    generation: snap.generation(),
                    by_row: vec![Slot::Unset; snap.asset_count()],
                });
            }
            let m = memo.as_mut().expect("set above");
            for i in fresh {
                m.put(rows[i].0, &out[i]);
            }
        }
        out
    }

    /// Close a card-version lookup that has not been used for [`LOOKUP_IDLE`] (never waits for
    /// one that is in use).
    pub(crate) fn release_idle_lookups(&self) {
        for l in [&self.fg, &self.bg] {
            if let Some(mut g) = l.try_lock() {
                g.release_if_idle(LOOKUP_IDLE);
            }
        }
    }

    /// Run `f` (an index sync) with both card-version lookups closed, and keep them from holding
    /// the index's read lock until it returns (contract v5 §19.26.9): a rebuild that the sync
    /// starts must never wait for a lookup that is only reopened by the next card call.
    pub(crate) fn with_lookups_released<R>(&self, f: impl FnOnce() -> R) -> R {
        self.lookups_paused.fetch_add(1, Ordering::AcqRel);
        self.fg.lock().release();
        self.bg.lock().release();
        let r = f();
        self.lookups_paused.fetch_sub(1, Ordering::AcqRel);
        r
    }

    /// Fill the version memo for every row of the current snapshot on a background thread, in
    /// batches, stopping when the snapshot moves on (FE-7 M4); then a card costs one lookup. At
    /// most one pass per snapshot; each batch is followed by a pause as long as the batch took,
    /// so the pass uses at most half a core. The pass closes its index session after each batch
    /// (FE-8 L4): it holds the index's read lock only while a batch runs, so a rebuild (another
    /// process's `scan --rebuild`, or a sync that rebuilds) waits for at most one batch, never for
    /// the whole pass. Reopening costs one connection per batch.
    fn warm_versions(self: &Arc<Self>) {
        let snap = self.reader.snapshot();
        let done = self
            .versions_warmed
            .lock()
            .as_ref()
            .is_some_and(|(e, g)| *g == snap.generation() && *e == snap.epoch());
        if done || self.versions_warming.swap(true, Ordering::AcqRel) {
            return;
        }
        let s = self.clone();
        let spawned = std::thread::Builder::new()
            .name("card-versions".into())
            .spawn(move || {
                let snap = s.reader.snapshot();
                let n = snap.asset_count() as u32;
                let mut start = 0u32;
                let mut complete = true;
                while start < n {
                    let now = s.reader.snapshot();
                    if now.generation() != snap.generation() || now.epoch() != snap.epoch() {
                        complete = false;
                        break;
                    }
                    let t = Instant::now();
                    let end = (start + s.warm_chunk as u32).min(n);
                    let pairs: Vec<(u32, &str)> = {
                        let memo = s.versions.lock();
                        let m = memo.as_ref().filter(|m| m.fits(&snap));
                        (start..end)
                            .filter(|r| m.is_none_or(|m| m.get(*r).is_none()))
                            .filter_map(|r| snap.asset_id(r).map(|id| (r, id)))
                            .collect()
                    };
                    if !pairs.is_empty() {
                        s.card_versions(&snap, &pairs, &s.bg);
                        s.bg.lock().release();
                    }
                    start = end;
                    std::thread::sleep(t.elapsed().max(Duration::from_millis(1)));
                }
                if complete {
                    *s.versions_warmed.lock() = Some((snap.epoch().to_owned(), snap.generation()));
                }
                // The pass is over: its index session must not hold the read lock meanwhile.
                s.bg.lock().release();
                s.versions_warming.store(false, Ordering::Release);
            });
        if spawned.is_err() {
            self.versions_warming.store(false, Ordering::Release);
        }
    }

    fn flag_sets(&self, snap: &Catalog) -> Arc<FlagSets> {
        if let Some(f) = self.flags.lock().as_ref() {
            if f.epoch == snap.epoch() && f.generation == snap.generation() {
                return f.clone();
            }
        }
        let n = snap.asset_count();
        let rows_of = |f: Filters| -> Vec<bool> {
            let mut v = vec![false; n];
            if let Ok(r) = snap.ranked_rows("", &f) {
                for i in r.rows {
                    if let Some(x) = v.get_mut(i as usize) {
                        *x = true;
                    }
                }
            }
            v
        };
        let sets = Arc::new(FlagSets {
            epoch: snap.epoch().to_owned(),
            generation: snap.generation(),
            rigged: rows_of(Filters {
                rigged: Some(true),
                status: StatusFilter::Any,
                ..Default::default()
            }),
            animated: rows_of(Filters {
                animated: Some(true),
                status: StatusFilter::Any,
                ..Default::default()
            }),
        });
        *self.flags.lock() = Some(sets.clone());
        sets
    }
}

impl AppCore {
    /// Sync the index and reload the snapshot now; `true` when the generation moved (then
    /// `CatalogChanged` was emitted). The background refresher calls this every 2 s.
    pub fn refresh_now(&self) -> Result<bool, AppError> {
        let Some(s) = self.inner.session() else {
            return Ok(false);
        };
        s.with_lookups_released(|| s.reader.refresh_now())
            .map_err(cat_err)?;
        Ok(self.inner.check_generation(&s))
    }

    /// Bridge long-poll: events after `after`, waiting up to `timeout` for one. Returns the
    /// number to pass next time. `after = 0` (a new client) returns at once with the current
    /// number and no events; a number from before a restart is treated as new.
    pub fn events_after(&self, after: u64, timeout: Duration) -> (u64, Vec<AppEvent>) {
        let deadline = Instant::now() + timeout;
        let mut log = self.inner.events.lock();
        if after == 0 || after > log.last {
            return (log.last, Vec::new());
        }
        loop {
            if log.last > after {
                let events: Vec<AppEvent> = log
                    .buf
                    .iter()
                    .filter(|(n, _)| *n > after)
                    .map(|(_, e)| e.clone())
                    .collect();
                return (log.last, events);
            }
            if self.inner.stop.load(Ordering::Relaxed)
                || self
                    .inner
                    .events_cv
                    .wait_until(&mut log, deadline)
                    .timed_out()
            {
                return (log.last, Vec::new());
            }
        }
    }

    pub fn platform(&self) -> &str {
        &self.inner.platform
    }
}

// ------------------------------------------------------------------------------- errors

/// Catalog error classes to the IPC error kinds (§19.5.4 `AppError`).
pub(crate) fn cat_err(e: CatalogError) -> AppError {
    match e {
        CatalogError::NotFound(m) => AppError::new("not_found", m),
        CatalogError::Invalid(m) => AppError::new("invalid", m),
        CatalogError::Denied(m) => AppError::new("denied", m),
        CatalogError::StaleCursor => AppError::new("stale", e.to_string()),
        CatalogError::Unavailable(m) => AppError::new("unavailable", m),
        CatalogError::Conflict(m) => AppError::new("error", format!("conflict: {m}")),
        CatalogError::Io(e) => AppError::new("io", e.to_string()),
        CatalogError::Core(c) => match map_core(c) {
            CatalogError::Core(CoreError::Io(e)) => AppError::new("io", e.to_string()),
            CatalogError::Core(other) => AppError::new("error", other.to_string()),
            mapped => cat_err(mapped),
        },
    }
}

/// Run `f`, turning a panic into an error. Functions of other work packages that are still
/// stubs (`todo!()`) answer `unavailable` instead of taking a thread down.
pub(crate) fn guarded<T>(
    what: &str,
    f: impl FnOnce() -> Result<T, AppError>,
) -> Result<T, AppError> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Ok(r) => r,
        Err(p) => {
            let text = crate::thumbs::panic_text(&p);
            if text.contains("not yet implemented") {
                Err(AppError::new(
                    "unavailable",
                    format!("{what} is not available in this build ({text})"),
                ))
            } else {
                Err(AppError::new("error", format!("{what} failed: {text}")))
            }
        }
    }
}

fn render_thumb(core: &AppCore, asset: &str, size: u32) -> Result<Thumb, String> {
    let s = core
        .inner
        .session()
        .ok_or_else(|| "no_catalog: no catalog is open".to_owned())?;
    // View sizes (contract v5 §19.25.3) render through `view`, which refuses non-raster assets.
    if crate::protocol::VIEW_SIZES.contains(&size) {
        return guarded("view rendering", || {
            s.thumbs.view(&s.reader, asset, size).map_err(cat_err)
        })
        .map_err(|e| e.to_string());
    }
    let t = guarded("thumbnail rendering", || {
        s.thumbs.render(&s.reader, asset, size).map_err(cat_err)
    })
    .map_err(|e| e.to_string())?;
    core.inner.remember_token(asset, &t);
    Ok(t)
}

/// An SWF frame on a pool thread (contract v5 §19.26.5): rendered on demand, never by jobs.
fn render_frame(core: &AppCore, asset: &str, size: u32, frame: u32) -> Result<Thumb, String> {
    let s = core
        .inner
        .session()
        .ok_or_else(|| "no_catalog: no catalog is open".to_owned())?;
    guarded("frame rendering", || {
        s.thumbs
            .frame(&s.reader, asset, size, frame)
            .map_err(cat_err)
    })
    .map_err(|e| e.to_string())
}

// ------------------------------------------------------------------------------- commands

pub fn get_app_state(core: &AppCore) -> Result<AppState, AppError> {
    let inner = &core.inner;
    let catalog = inner.session().map(|s| catalog_info(&s));
    Ok(AppState {
        version: env!("CARGO_PKG_VERSION").to_owned(),
        platform: inner.platform.clone(),
        setup_needed: catalog.is_none(),
        catalog,
        setup_problem: inner.setup_problem.read().clone(),
        settings: inner.settings.read().clone(),
        jobs: inner.jobs.status(),
        hidden_formats: inner.hidden_formats.read().clone(),
    })
}

fn catalog_info(s: &Session) -> CatalogInfo {
    let snap = s.reader.snapshot();
    let mut warnings = s.reader.index_warnings();
    let packs = s.reader.packs().unwrap_or_else(|e| {
        warnings.push(format!("packs could not be listed: {e}"));
        Vec::new()
    });
    CatalogInfo {
        path: asset_core::paths::display_path(s.reader.catalog_dir()),
        generation: snap.generation(),
        packs,
        assets: snap.asset_count() as u64,
        warnings,
    }
}

/// Write `config.toml` `catalog = '<dir>'` (machine-local) and reopen. `dir` must exist and
/// contain `packs/` or be empty (a new catalog); refused when inside a pack root (I5).
pub fn set_catalog(core: &AppCore, dir: &str) -> Result<AppState, AppError> {
    let inner = &core.inner;
    let dir = dir.trim();
    if dir.is_empty() {
        return Err(AppError::new("invalid", "choose a catalog folder"));
    }
    let path = PathBuf::from(dir);
    if !path.is_dir() {
        return Err(AppError::new(
            "not_found",
            format!("{} is not a folder", path.display()),
        ));
    }
    let canon = path
        .canonicalize()
        .map_err(|e| AppError::new("io", format!("{}: {e}", path.display())))?;

    let _g = inner.open_lock.lock();
    let base = inner.config()?;
    // I5: a catalog never lives inside a pack folder (its writers would write into the pack).
    if let Ok(roots) = asset_core::paths::Roots::load(&base.roots) {
        for pack in roots.packs() {
            let Some(root) = roots.configured(pack) else {
                continue;
            };
            let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
            if canon.starts_with(&root) {
                return Err(AppError::new(
                    "denied",
                    format!("{} is inside the folder of pack {pack}; a catalog must live outside every pack folder", path.display()),
                ));
            }
        }
    }
    let empty = std::fs::read_dir(&canon)
        .map_err(|e| AppError::new("io", format!("{}: {e}", path.display())))?
        .next()
        .is_none();
    if !empty && !canon.join("packs").is_dir() {
        return Err(AppError::new(
            "invalid",
            format!(
                "{} is not an Assetarium catalog (no packs/ folder) and is not empty",
                path.display()
            ),
        ));
    }

    // Open first: a folder that cannot be opened leaves config.toml unchanged.
    let mut flags = inner.flags.read().clone();
    flags.catalog = Some(canon.clone());
    let cfg = Config::resolve_with(&flags, &inner.data_dir, &*inner.env).map_err(cat_err)?;
    let session = inner.open_at(cfg)?;
    let file = inner.data_dir.join(asset_catalog::config::CONFIG_FILE);
    std::fs::create_dir_all(&inner.data_dir)
        .map_err(|e| AppError::new("io", format!("{}: {e}", inner.data_dir.display())))?;
    let shown = asset_core::paths::display_path(&canon);
    asset_core::yamlio::update_toml(&file, |doc| {
        doc["catalog"] = shown.into();
    })
    .map_err(|e| cat_err(CatalogError::Core(e)))?;
    // The flag wins over env and config.toml, so the choice holds for this run whatever they say.
    *inner.flags.write() = flags;
    inner.install(Ok(Some(session)));
    drop(_g);
    get_app_state(core)
}

pub fn update_settings(core: &AppCore, patch: &serde_json::Value) -> Result<Settings, AppError> {
    let inner = &core.inner;
    let mut cur = inner.settings.write();
    let next = crate::settings::update(&inner.settings_file, &cur, patch)?;
    *cur = next.clone();
    Ok(next)
}

/// The hidden formats a query applies (contract v5 §19.25.6): this machine's minus the formats
/// the query names.
fn effective_hidden(core: &AppCore, spec: &FilterSpec) -> Vec<String> {
    asset_catalog::reader::effective_hidden(&core.inner.hidden_formats.read(), &spec.formats)
}

/// [`filters`] with the hidden-format exclusion (`search`, `facet_counts`; §19.25.6).
fn filters_hiding(core: &AppCore, spec: &FilterSpec) -> Result<(Filters, Vec<String>), AppError> {
    let hidden = effective_hidden(core, spec);
    let mut f = filters(spec)?;
    f.exclude_formats = hidden.clone();
    Ok((f, hidden))
}

fn filters(spec: &FilterSpec) -> Result<Filters, AppError> {
    let status = match spec.status.as_deref() {
        None | Some("active") => StatusFilter::Active,
        Some("tombstoned") => StatusFilter::Tombstoned,
        Some("any") => StatusFilter::Any,
        Some(other) => {
            return Err(AppError::new(
                "invalid",
                format!(
                    "status must be active, tombstoned or any (got `{}`)",
                    other.chars().take(32).collect::<String>()
                ),
            ))
        }
    };
    Ok(Filters {
        packs: spec.packs.clone(),
        subpacks: spec.subpacks.clone(),
        kinds: spec.kinds.clone(),
        categories: spec.categories.clone(),
        tags: spec.tags.clone(),
        formats: spec.formats.clone(),
        rigged: spec.rigged,
        animated: spec.animated,
        folder: spec.folder.clone().filter(|f| !f.is_empty()),
        licenses: spec.licenses.clone(),
        tile_size: spec.tile_size,
        facets: spec
            .facets
            .iter()
            .map(|[n, v]| (n.clone(), v.clone()))
            .collect(),
        status,
        exclude_formats: Vec::new(),
    })
}

/// Ranked rows, encoded with [`encode_rows`]. Errors: `invalid` for a bad glob or regex.
pub fn search(core: &AppCore, q: &SearchQuery) -> Result<Vec<u8>, AppError> {
    let s = core.inner.need_session()?;
    let snap = s.reader.snapshot();
    let ranked = snap
        .ranked_rows(&q.query, &filters_hiding(core, &q.filters)?.0)
        .map_err(|e| cat_err(map_core(e)))?;
    // Cards follow: have the rigged/animated sets of this snapshot ready.
    if s.flags
        .lock()
        .as_ref()
        .is_none_or(|f| f.generation != snap.generation() || f.epoch != snap.epoch())
        && !s.warming.swap(true, Ordering::AcqRel)
    {
        let s2 = s.clone();
        let spawned = std::thread::Builder::new()
            .name("card-flags".into())
            .spawn(move || {
                let snap = s2.reader.snapshot();
                s2.flag_sets(&snap);
                s2.warming.store(false, Ordering::Release);
            });
        if spawned.is_err() {
            s.warming.store(false, Ordering::Release);
        }
    }
    // ... and their `thumbVersion`s (FE-7 M4).
    s.warm_versions();
    Ok(encode_rows(ranked.generation, &ranked.rows))
}

pub fn facet_counts(core: &AppCore, q: &SearchQuery) -> Result<FacetCountsDto, AppError> {
    let s = core.inner.need_session()?;
    let snap = s.reader.snapshot();
    let (f, hidden) = filters_hiding(core, &q.filters)?;
    let fc = snap
        .facet_counts(&q.query, &f, MAX_FACET_VALUES)
        .map_err(|e| cat_err(map_core(e)))?;
    let other: HashMap<&str, usize> = fc.other.iter().map(|(n, c)| (n.as_str(), *c)).collect();
    let groups = fc
        .facets
        .iter()
        .map(|(name, values)| FacetGroup {
            // Wire names are the core's (`tile_size`); the UI maps them for display (§19.13).
            name: name.clone(),
            values: values
                .iter()
                .map(|(v, c)| FacetValue {
                    value: v.clone(),
                    count: *c as u64,
                })
                .collect(),
            other: other.get(name.as_str()).copied().unwrap_or(0) as u64,
        })
        .collect();
    Ok(FacetCountsDto {
        generation: snap.generation(),
        total: fc.total as u64,
        groups,
        hidden_excluded: fc.hidden_excluded as u64,
        hidden_formats: hidden,
    })
}

/// Cards for rows of `generation`; `stale` when the snapshot moved on (the UI searches again).
pub fn get_cards(
    core: &AppCore,
    generation: i64,
    rows: &[u32],
    query: Option<&str>,
) -> Result<CardsResponse, AppError> {
    let s = core.inner.need_session()?;
    let snap = s.reader.snapshot();
    if snap.generation() != generation {
        return Err(AppError::new(
            "stale",
            format!(
                "the catalog changed (generation {} -> {}); search again",
                generation,
                snap.generation()
            ),
        ));
    }
    if rows.len() > MAX_CARD_ROWS {
        return Err(AppError::new(
            "invalid",
            format!("at most {MAX_CARD_ROWS} rows per call"),
        ));
    }
    let flags = s.flag_sets(&snap);
    let hits = snap.hits_for_rows(rows, query.filter(|q| !q.trim().is_empty()));
    // `thumbVersion` (contract v5 §19.25.8 item 4 as narrowed by §19.25.9 item 1): the render
    // key's version, known from the catalog and the cache; `get_cards` never reads pack files.
    // A dependency format (3DS, TMX, TSX, MAT, FBX) whose key needs a read is pending: it has
    // the token of the last thumbnail served, and an empty version until the first generation
    // after its analysis row exists or its first thumbnail is served (§19.26.9). The token is
    // the same version once served (`protocol::thumb_token`), so the two never disagree.
    // FE-7 M4 and §19.26.9: from the per-snapshot memo (known and pending), the rest in one
    // batch over the session's card lookup (connections kept open between calls).
    let wanted: Vec<(usize, (u32, &str))> = rows
        .iter()
        .zip(&hits)
        .enumerate()
        .filter_map(|(i, (&row, h))| h.as_ref().map(|h| (i, (row, h.id.as_str()))))
        .collect();
    let pairs: Vec<(u32, &str)> = wanted.iter().map(|(_, p)| *p).collect();
    let mut versions: Vec<Option<String>> = vec![None; hits.len()];
    for ((i, _), v) in wanted.iter().zip(s.card_versions(&snap, &pairs, &s.fg)) {
        versions[*i] = v.known();
    }
    let tokens = core.inner.tokens.lock();
    let cards = rows
        .iter()
        .zip(hits)
        .zip(versions)
        .filter_map(|((&row, hit), version)| {
            let h = hit?;
            let i = row as usize;
            Some(AssetCard {
                row,
                thumb_version: version
                    .or_else(|| tokens.get(&h.id).cloned())
                    .unwrap_or_default(),
                rigged: flags.rigged.get(i).copied().unwrap_or(false),
                animated: flags.animated.get(i).copied().unwrap_or(false),
                status: match h.status {
                    asset_core::types::Status::Active => "active",
                    asset_core::types::Status::Tombstoned => "tombstoned",
                }
                .to_owned(),
                match_field: h.matched.map(|m| m.field.as_str().to_owned()),
                tags: h.tags.into_iter().take(6).collect(),
                id: h.id,
                handle: h.handle,
                name: h.name,
                kind: h.kind,
                media: h.media,
                pack: h.pack,
                subpack: h.subpack,
                category: h.category,
                formats: h.formats,
            })
        })
        .collect();
    Ok(CardsResponse { generation, cards })
}

// ----------------------------------------------------------------- asset view

/// Analyzer facts are snake_case in the cache (§19.11); the UI types are camelCase. This is the
/// one place that converts. Only keys that look like identifiers change (facts carry no maps
/// keyed by data), values are untouched.
pub fn camel_keys(v: Value) -> Value {
    match v {
        Value::Object(m) => Value::Object(
            m.into_iter()
                .map(|(k, v)| (snake_to_camel(&k), camel_keys(v)))
                .collect(),
        ),
        Value::Array(a) => Value::Array(a.into_iter().map(camel_keys).collect()),
        other => other,
    }
}

fn snake_to_camel(k: &str) -> String {
    let ident = k.bytes().next().is_some_and(|b| b.is_ascii_lowercase())
        && k.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        && !k.ends_with('_')
        && !k.contains("__");
    if !ident || !k.contains('_') {
        return k.to_owned();
    }
    let mut out = String::with_capacity(k.len());
    let mut up = false;
    for c in k.chars() {
        if c == '_' {
            up = true;
        } else if up {
            out.push(c.to_ascii_uppercase());
            up = false;
        } else {
            out.push(c);
        }
    }
    out
}

fn camel_analysis(mut a: AssetAnalysis) -> AssetAnalysis {
    for r in &mut a.reps {
        r.facts = camel_keys(std::mem::take(&mut r.facts));
    }
    a
}

/// `facts.index.<k>` or `facts.facts.<k>` (or `facts.<k>`) of a representation, snake_case.
fn fact<'a>(r: &'a asset_catalog::analysis::RepAnalysis, k: &str) -> Option<&'a Value> {
    let f = &r.facts;
    f.get("index")
        .and_then(|i| i.get(k))
        .filter(|v| !v.is_null())
        .or_else(|| {
            f.get("facts")
                .and_then(|x| x.get(k))
                .filter(|v| !v.is_null())
        })
        .or_else(|| f.get(k).filter(|v| !v.is_null()))
}

fn facts_obj<'a>(r: &'a asset_catalog::analysis::RepAnalysis, k: &str) -> Option<&'a Value> {
    let f = &r.facts;
    f.get("facts")
        .and_then(|x| x.get(k))
        .or_else(|| f.get(k))
        .filter(|v| !v.is_null())
}

fn clip_names(r: &asset_catalog::analysis::RepAnalysis) -> Vec<String> {
    let Some(Value::Array(a)) = facts_obj(r, "clips") else {
        return Vec::new();
    };
    a.iter()
        .filter_map(|c| match c {
            Value::String(s) => Some(s.clone()),
            Value::Object(o) => o.get("name").and_then(Value::as_str).map(str::to_owned),
            _ => None,
        })
        .collect()
}

fn as_u32(v: Option<&Value>) -> Option<u32> {
    v.and_then(Value::as_u64)
        .and_then(|x| u32::try_from(x).ok())
}

fn grid_of(r: &asset_catalog::analysis::RepAnalysis) -> Option<SheetGridDto> {
    let g = facts_obj(r, "grid")?;
    let n = |k: &str| as_u32(g.get(k));
    Some(SheetGridDto {
        tile_w: n("tile_w")?,
        tile_h: n("tile_h")?,
        cols: n("cols")?,
        rows: n("rows")?,
        margin: n("margin").unwrap_or(0),
        spacing: n("spacing").unwrap_or(0),
        confidence: g.get("confidence").and_then(Value::as_f64).unwrap_or(0.0) as f32,
        method: g
            .get("method")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned(),
        frames: Vec::new(),
    })
}

fn atlas_frames(a: &AssetAnalysis) -> Vec<(String, u32, u32, u32, u32)> {
    let mut out = Vec::new();
    for r in a
        .reps
        .iter()
        .filter(|r| r.analyzer == "atlas" && r.status != "failed")
    {
        if let Some(Value::Array(frames)) = facts_obj(r, "frames") {
            for f in frames {
                let n = |k: &str| as_u32(f.get(k));
                if let (Some(name), Some(x), Some(y), Some(w), Some(h)) = (
                    f.get("name").and_then(Value::as_str),
                    n("x"),
                    n("y"),
                    n("w"),
                    n("h"),
                ) {
                    out.push((name.chars().take(128).collect(), x, y, w, h));
                }
            }
        }
    }
    out
}

fn pack_available(s: &Session, pack: &str) -> bool {
    pack.parse::<PackId>()
        .ok()
        .is_some_and(|p| s.reader.roots().root(&p).is_ok())
}

fn pack_file(pack: &str, f: &ResolvedFile) -> PackFile {
    PackFile {
        rel: f.rel.clone(),
        pack_path: crate::protocol::pack_path(pack, &f.rel),
        size: f.size,
        alias: None,
    }
}

/// Representation order the viewers prefer per media (glTF first for models, §19.5.6). Only
/// formats a viewer can decode are listed: TGA (no browser decodes it) and BMFont `.fnt` (a glyph
/// atlas description, not a font face) are shown by their thumbnail only (WP-65 L10).
pub fn viewer_order(media: &str) -> Option<(&'static str, &'static [&'static str])> {
    Some(match media {
        "model" => ("model", &["glb", "gltf", "fbx", "obj"][..]),
        "image" => ("image", &["png", "jpg", "jpeg", "webp", "gif", "bmp"][..]),
        "audio" => ("audio", &["ogg", "wav", "mp3", "flac"][..]),
        "font" => ("font", &["ttf", "otf", "woff2", "woff"][..]),
        _ => return None,
    })
}

fn none_view(problem: impl Into<String>) -> ViewerSource {
    ViewerSource {
        kind: "none".into(),
        format: None,
        main: None,
        files: Vec::new(),
        rig: None,
        clips: Vec::new(),
        width: None,
        height: None,
        grid: None,
        duration_ms: None,
        problem: Some(problem.into()),
        view: None,
    }
}

/// The detail panel's format chips: by lowercase form, then bytes (contract v5 §19.25.6).
fn sorted_formats(detail: &AssetDetail) -> Vec<String> {
    let mut f: Vec<String> = detail.reps.iter().map(|r| r.format.clone()).collect();
    asset_core::formats::sort_formats(&mut f);
    f.dedup();
    f
}

fn viewer_source(
    s: &Session,
    detail: &AssetDetail,
    analysis: Option<&AssetAnalysis>,
    available: bool,
) -> ViewerSource {
    if detail.status != "active" {
        return none_view("tombstoned: the asset has no files in the current release");
    }
    if !available {
        return none_view("pack root unavailable on this machine");
    }
    // Display formats (contract v5 §19.25.5) before the media rules, as the thumbnail chooses;
    // and a `.blend` source, shown by its embedded thumbnail (§19.26.3).
    let display = detail.reps.iter().any(|r| {
        asset_core::formats::ext_of(&r.path).is_some_and(|e| {
            asset_core::formats::display_format(&e).is_some()
                || (e == "blend" && detail.media == "source")
        })
    });
    if display {
        if let Some(v) = format_viewer(s, detail, analysis) {
            return v;
        }
    }
    let Some((kind, order)) = viewer_order(&detail.media) else {
        return none_view(format!("no viewer for {} assets", detail.media));
    };
    let formats = sorted_formats(detail);
    if formats.is_empty() {
        return none_view("the asset has no representation");
    }
    let Some(format) = order
        .iter()
        .find(|f| formats.iter().any(|x| x == *f))
        .map(|f| (*f).to_owned())
    else {
        let shown = formats
            .iter()
            .map(|f| f.chars().take(12).collect::<String>().to_uppercase())
            .collect::<Vec<_>>()
            .join(", ");
        return none_view(format!("no viewer for {shown}; showing the thumbnail"));
    };
    let resolved = match s.reader.resolve_files(&detail.id, Some(&format), false) {
        Ok(r) => r,
        Err(e) => return none_view(cat_err(e).message),
    };
    let mut v = none_view("");
    v.problem = None;
    v.kind = kind.to_owned();
    v.format = Some(format.clone());
    for f in &resolved.files {
        if f.role == "representation" && v.main.is_none() {
            v.main = Some(pack_file(&detail.pack, f));
        } else {
            v.files.push(pack_file(&detail.pack, f));
        }
    }
    let main_rel = v.main.as_ref().map(|m| m.rel.clone()).unwrap_or_default();
    let rep = analysis.and_then(|a| {
        a.reps
            .iter()
            .find(|r| r.format == format && r.path == main_rel)
            .or_else(|| a.reps.iter().find(|r| r.format == format))
    });
    if let Some(r) = rep {
        match kind {
            "model" => {
                v.rig = fact(r, "rig").and_then(Value::as_str).map(str::to_owned);
                v.clips = clip_names(r);
            }
            "image" => {
                v.width = as_u32(fact(r, "width"));
                v.height = as_u32(fact(r, "height"));
                if let Some(mut g) = grid_of(r) {
                    if detail.kind == "sheet" || g.confidence >= 0.9 {
                        v.kind = "sheet".into();
                    }
                    g.frames = analysis.map(atlas_frames).unwrap_or_default();
                    v.grid = Some(g);
                }
            }
            "audio" => {
                v.duration_ms = fact(r, "duration_ms").and_then(Value::as_u64);
            }
            _ => {}
        }
    }
    // OBJ (contract v5 §19.26.8): an MTL map named by a DOS 8.3 alias that resolves to a file of
    // another name is listed as that file plus the alias it is asked for by.
    if format == "obj" && v.main.is_some() {
        match asset_catalog::preview::obj_aliases(&s.reader, &detail.id) {
            Ok(aliases) => {
                for (alias, e) in aliases {
                    let rel = e.rel.as_str();
                    v.files.push(PackFile {
                        rel: rel.to_owned(),
                        pack_path: crate::protocol::pack_path(&detail.pack, rel),
                        size: e.size,
                        alias: Some(alias),
                    });
                }
            }
            Err(e) => tracing::debug!("OBJ aliases of {}: {e}", detail.id),
        }
    }
    if v.main.is_none() {
        v.problem = Some("the representation file is not in the current release".into());
    }
    v
}

/// The viewer of a §19.25.1 display format (contract v5 §19.25.5): `model` for STL and 3DS (3DS
/// textures from the resolved dependencies), `sheet` for a TSX (its resolved tileset image and
/// grid), `raster` with `view` for SVG, SWF, TMX, DXF and MAT. `None`: the asset has no display
/// representation after all (the media rules apply).
fn format_viewer(
    s: &Session,
    detail: &AssetDetail,
    analysis: Option<&AssetAnalysis>,
) -> Option<ViewerSource> {
    let fv = match guarded("format view", || {
        asset_catalog::preview::format_view(&s.reader, &detail.id).map_err(cat_err)
    }) {
        Ok(Some(fv)) => fv,
        Ok(None) => return None,
        Err(e) => return Some(none_view(e.message)),
    };
    let pack = detail.pack.as_str();
    let rep = analysis.and_then(|a| a.reps.iter().find(|r| r.path == fv.path));
    let size = detail
        .reps
        .iter()
        .find(|r| r.path == fv.path)
        .and_then(|r| r.size)
        .unwrap_or(0);
    let packfile = |rel: &str, size: u64| PackFile {
        rel: rel.to_owned(),
        pack_path: crate::protocol::pack_path(pack, rel),
        size,
        alias: None,
    };
    let mut v = none_view("");
    v.problem = None;
    match fv.ext.as_str() {
        "stl" | "3ds" => {
            // FE-7 H2: the WebView parses these bytes itself (three.js), so the 3D viewer is
            // offered only when the analysis says the file is within limits; otherwise the
            // thumbnail stays, with a note.
            if let Err(why) = mesh_viewable(rep) {
                return Some(none_view(format!("{why}; showing the thumbnail")));
            }
            v.kind = "model".into();
            v.format = Some(fv.ext.clone());
            v.main = Some(packfile(&fv.path, size));
            // 3DS textures: only resolved dependencies, each once (§19.25.4); the viewer maps a
            // requested texture to these `packPath`s and nothing else.
            for d in &fv.deps {
                if let Some(rel) = &d.rel {
                    if !v.files.iter().any(|f| &f.rel == rel) {
                        v.files.push(packfile(rel, d.size));
                    }
                    // A DOS 8.3 name (`BARREL~1.PNG`, §19.25.8 item 1) resolved to a file of
                    // another name: the viewer matches the requested name's basename, so the
                    // name as written is listed too, beside the file, with that file's
                    // `packPath` (never a path of its own).
                    if fv.ext == "3ds" {
                        if let Some(alias) = alias_rel(rel, &d.uri) {
                            if !v.files.iter().any(|f| f.rel == alias) {
                                v.files.push(PackFile {
                                    rel: alias,
                                    ..packfile(rel, d.size)
                                });
                            }
                        }
                    }
                }
            }
        }
        "tsx" => {
            let Some(img) = fv
                .deps
                .iter()
                .find_map(|d| d.rel.as_ref().map(|rel| packfile(rel, d.size)))
            else {
                return Some(none_view(
                    "the tileset image is not in the current release; showing the thumbnail",
                ));
            };
            v.kind = "sheet".into();
            v.main = Some(img);
            if let Some(r) = rep {
                v.width = as_u32(fact(r, "width"));
                v.height = as_u32(fact(r, "height"));
                v.grid = tsx_grid(r);
            }
        }
        "blend" => {
            // Contract v5 §19.26.3: the embedded `TEST` thumbnail at one view size; a current
            // row that found none says so instead.
            let thumb = rep
                .filter(|r| matches!(r.status.as_str(), "ok" | "partial"))
                .map(|r| facts_obj(r, "thumbnail"));
            if let Some(None) = thumb {
                return Some(none_view("no embedded thumbnail"));
            }
            let t = thumb.flatten();
            v.kind = "raster".into();
            v.view = Some(RasterViewDto {
                sizes: vec![BLEND_VIEW_SIZE],
                version: fv.version(),
                width: t.and_then(|t| as_u32(t.get("width"))),
                height: t.and_then(|t| as_u32(t.get("height"))),
                timeline: None,
            });
        }
        _ => {
            v.kind = "raster".into();
            // Intrinsic px: SVG size, SWF stage, TMX map px (`map_rect`, §19.26.6); none for
            // DXF (and MAT).
            let (width, height) = match (fv.ext.as_str(), rep) {
                ("svg" | "swf" | "tmx", Some(r)) => {
                    (as_u32(fact(r, "width")), as_u32(fact(r, "height")))
                }
                _ => (None, None),
            };
            // SWF frames (§19.26.5): the scrubber's timeline for N >= 2, from the current row
            // or the file.
            let timeline = if fv.ext == "swf" {
                match asset_catalog::preview::swf_view_timeline(&s.reader, &detail.id) {
                    Ok(t) => t.map(|t| TimelineDto {
                        frames: t.frames,
                        frame_rate: t.frame_rate,
                        sample: t.sample,
                        sizes: crate::protocol::FRAME_SIZES.to_vec(),
                    }),
                    Err(e) => {
                        tracing::debug!("SWF timeline of {}: {e}", detail.id);
                        None
                    }
                }
            } else {
                None
            };
            v.view = Some(RasterViewDto {
                sizes: asset_catalog::preview::VIEW_SIZES.to_vec(),
                version: fv.version(),
                width,
                height,
                timeline,
            });
        }
    }
    Some(v)
}

/// The one view size of a `.blend`'s embedded thumbnail (contract v5 §19.26.3).
const BLEND_VIEW_SIZE: u32 = 1024;

/// Most triangles an STL or 3DS may have to open in the 3D viewer (FE-7 H2).
pub const MAX_VIEWER_TRIANGLES: u64 = 2_000_000;
/// Most meshes a 3DS may have to open in the 3D viewer (three.js builds one per mesh chunk).
pub const MAX_VIEWER_MESHES: u64 = 4_096;

/// Whether an STL or 3DS may open in the WebView's 3D viewer (FE-7 H2): only with a current
/// analysis that parsed it whole (`ok`, not truncated) and within [`MAX_VIEWER_TRIANGLES`] and
/// [`MAX_VIEWER_MESHES`]. The error says why not.
fn mesh_viewable(rep: Option<&asset_catalog::analysis::RepAnalysis>) -> Result<(), String> {
    let Some(r) = rep else {
        return Err("the 3D view needs the file's analysis (run analyze)".into());
    };
    if r.status != "ok" {
        return Err(format!(
            "the analysis of this file is {} (limits reached or not parsed)",
            r.status
        ));
    }
    if facts_obj(r, "truncated").and_then(Value::as_bool) == Some(true) {
        return Err("the analysis of this file was cut at a limit".into());
    }
    let n = |k: &str| fact(r, k).and_then(Value::as_u64);
    match n("triangles") {
        None => return Err("the analysis gives no triangle count".into()),
        Some(t) if t > MAX_VIEWER_TRIANGLES => {
            return Err(format!(
                "{t} triangles is more than the 3D view opens ({MAX_VIEWER_TRIANGLES})"
            ))
        }
        Some(_) => {}
    }
    if let Some(m) = n("meshes").filter(|m| *m > MAX_VIEWER_MESHES) {
        return Err(format!(
            "{m} meshes is more than the 3D view opens ({MAX_VIEWER_MESHES})"
        ));
    }
    Ok(())
}

/// The name a 3DS asks for, in the folder of the file it resolved to, when its basename differs
/// from that file's (case aside): `Mesh/barrel_diffuse.png` asked for as `BARREL~1.PNG` gives
/// `Mesh/BARREL~1.PNG`. `None` when the names agree or the request has no usable basename.
fn alias_rel(rel: &str, uri: &str) -> Option<String> {
    let asked = uri.rsplit(['/', '\\']).next()?.trim();
    let have = rel.rsplit('/').next().unwrap_or(rel);
    if asked.is_empty() || asked.len() > 255 || asked.to_lowercase() == have.to_lowercase() {
        return None;
    }
    Some(match rel.rsplit_once('/') {
        Some((dir, _)) => format!("{dir}/{asked}"),
        None => asked.to_owned(),
    })
}

/// The sheet grid of a TSX (`tiled` facts, contract v5 §19.25.2): tile size, columns, rows from
/// the tile count, margin and spacing as written.
fn tsx_grid(r: &asset_catalog::analysis::RepAnalysis) -> Option<SheetGridDto> {
    let n = |k: &str| as_u32(facts_obj(r, k));
    let (tile_w, tile_h) = (n("tileWidth")?, n("tileHeight")?);
    let cols = n("columns").filter(|c| *c > 0)?;
    let count = n("tileCount").unwrap_or(0);
    if tile_w == 0 || tile_h == 0 {
        return None;
    }
    Some(SheetGridDto {
        tile_w,
        tile_h,
        cols,
        rows: count.div_ceil(cols).max(1),
        margin: n("margin").unwrap_or(0),
        spacing: n("spacing").unwrap_or(0),
        confidence: 1.0,
        method: "tiled".into(),
        frames: Vec::new(),
    })
}

pub fn get_asset_view(core: &AppCore, id: &str) -> Result<AssetView, AppError> {
    let s = core.inner.need_session()?;
    let mut detail = s.reader.asset(id).map_err(cat_err)?;
    let available = detail.status == "active" && pack_available(&s, &detail.pack);
    let raw = core.inner.analysis(&s, &detail.id);
    let viewer = viewer_source(&s, &detail, raw.as_ref(), available);
    detail.analysis = None; // carried once, in `analysis`
                            // The rig and its matches (contract v5 §19.24.2); a failure only leaves it out.
    detail.rig = match guarded("rig", || s.reader.asset_rig(&detail.id).map_err(cat_err)) {
        Ok(r) => r,
        Err(e) => {
            tracing::debug!("no rig summary for {}: {e}", detail.id);
            None
        }
    };
    Ok(AssetView {
        formats: sorted_formats(&detail),
        detail,
        analysis: raw.map(camel_analysis),
        viewer,
        available,
    })
}

/// `mode`: `family` | `kit` | `subpack` | `rig`.
///
/// Mode `rig` (contract v5 §19.24.2) lists the assets whose rig is `exact` or `compatible` with
/// the asset's, from `asset_catalog::rig`; an asset whose analysis (as the detail panel sees it)
/// has no rig signature lists none.
pub fn list_related(
    core: &AppCore,
    id: &str,
    mode: &str,
    limit: u32,
) -> Result<RelatedResponse, AppError> {
    let s = core.inner.need_session()?;
    let mode: RelatedMode = mode.parse().map_err(|e| cat_err(map_core(e)))?;
    let limit = limit.clamp(1, 500) as usize;
    if mode == RelatedMode::Rig {
        let detail = s.reader.asset(id).map_err(cat_err)?;
        if core
            .inner
            .analysis(&s, &detail.id)
            .as_ref()
            .and_then(rig_of)
            .is_none()
        {
            return Ok(RelatedResponse {
                id: detail.id,
                mode: "rig".into(),
                related: Vec::new(),
                total: 0,
            });
        }
        return guarded("rig", || {
            asset_catalog::rig::related(&s.reader, &detail.id, limit).map_err(cat_err)
        });
    }
    s.reader.related(id, mode, limit).map_err(cat_err)
}

/// The index entry of asset `id` when it is active and its cached analysis has a rig signature.
fn rig_member(core: &AppCore, s: &Session, id: &str) -> Option<RigMember> {
    let detail = s.reader.asset(id).ok()?;
    if detail.status != "active" {
        return None;
    }
    let analysis = core.inner.analysis(s, &detail.id)?;
    rig_of(&analysis)?;
    let clips = analysis
        .reps
        .iter()
        .map(|r| (r.format.clone(), clip_names(r)))
        .collect();
    Some(RigMember { detail, clips })
}

impl Session {
    /// The [`RigIndex`] of the current snapshot, built on first use: the snapshot's rigged and
    /// animated assets (at most [`MAX_CLIP_CANDIDATES`]) with their cached analysis, read once per
    /// generation instead of once per selection.
    fn rig_index(&self, core: &AppCore) -> Arc<RigIndex> {
        let snap = self.reader.snapshot();
        let current = |slot: &Option<Arc<RigIndex>>| {
            slot.as_ref()
                .filter(|r| r.epoch == snap.epoch() && r.generation == snap.generation())
                .cloned()
        };
        if let Some(r) = current(&self.rigs.lock()) {
            return r;
        }
        let _building = self.rigs_build.lock();
        if let Some(r) = current(&self.rigs.lock()) {
            return r;
        }
        let mut rows: Vec<u32> = Vec::new();
        for f in [
            Filters {
                animated: Some(true),
                ..Default::default()
            },
            Filters {
                rigged: Some(true),
                ..Default::default()
            },
        ] {
            rows.extend(snap.ranked_rows("", &f).map(|r| r.rows).unwrap_or_default());
        }
        rows.sort_unstable();
        rows.dedup();
        rows.truncate(MAX_CLIP_CANDIDATES);
        let mut by_id: HashMap<String, Arc<RigMember>> = HashMap::new();
        for h in snap.hits_for_rows(&rows, None).into_iter().flatten() {
            if let Some(m) = rig_member(core, self, &h.id) {
                by_id.insert(m.detail.id.clone(), Arc::new(m));
            }
        }
        let idx = Arc::new(RigIndex {
            epoch: snap.epoch().to_owned(),
            generation: snap.generation(),
            by_id,
        });
        *self.rigs.lock() = Some(idx.clone());
        idx
    }
}

/// Rig signature of an asset from its cached analysis (`index.rig` of any representation).
fn rig_of(a: &AssetAnalysis) -> Option<String> {
    a.reps
        .iter()
        .find_map(|r| fact(r, "rig").and_then(Value::as_str).map(str::to_owned))
}

/// At most this many candidates go into a [`RigIndex`].
const MAX_CLIP_CANDIDATES: usize = 2_000;

/// Clips the asset's skeleton can play (for the 3D viewer's clip picker): animations whose rig is
/// `exact` or `compatible` with the asset's (contract v5 §19.24.2). `missingOnModel` lists the
/// joints a compatible clip animates that the model lacks (those tracks are dropped).
///
/// Candidates and relations come from `asset_catalog::rig`; their clip names from the session's
/// rig index (built once per generation). A candidate is kept when it has at least one clip in a
/// glb, gltf or fbx representation. Exact clips first, then by name and ID.
pub fn compatible_clips(core: &AppCore, id: &str) -> Result<Vec<ClipSource>, AppError> {
    let s = core.inner.need_session()?;
    let detail = s.reader.asset(id).map_err(cat_err)?;
    if core
        .inner
        .analysis(&s, &detail.id)
        .as_ref()
        .and_then(rig_of)
        .is_none()
    {
        return Ok(Vec::new()); // not analyzed or not rigged
    }
    let related = guarded("rig", || {
        asset_catalog::rig::related(&s.reader, &detail.id, asset_catalog::rig::MAX_RELATED)
            .map_err(cat_err)
    })?;
    if related.related.is_empty() {
        return Ok(Vec::new());
    }
    let index = s.rig_index(core);
    let mut out = Vec::new();
    for r in related.related {
        let Some(rig) = r.rig else { continue };
        let m = match index.by_id.get(&r.hit.id) {
            Some(m) => Arc::clone(m),
            None => match rig_member(core, &s, &r.hit.id) {
                Some(m) => Arc::new(m),
                None => continue,
            },
        };
        let d = &m.detail;
        let formats = sorted_formats(d);
        let Some(format) = ["glb", "gltf", "fbx"]
            .iter()
            .find(|f| formats.iter().any(|x| x == *f))
        else {
            continue;
        };
        let clips = m
            .clips
            .iter()
            .find(|(f, _)| f == format)
            .map(|(_, c)| c.clone())
            .unwrap_or_default();
        if clips.is_empty() {
            continue;
        }
        let Ok(files) = s.reader.resolve_files(&d.id, Some(format), false) else {
            continue;
        };
        let mut main = None;
        let mut rest = Vec::new();
        for f in &files.files {
            if f.role == "representation" && main.is_none() {
                main = Some(pack_file(&d.pack, f));
            } else {
                rest.push(pack_file(&d.pack, f));
            }
        }
        let Some(main) = main else { continue };
        out.push(ClipSource {
            asset_id: d.id.clone(),
            name: d.name.clone(),
            format: (*format).to_owned(),
            main,
            files: rest,
            clips,
            relation: rig.relation,
            missing_on_model: rig.missing_here,
        });
    }
    out.sort_by(|a, b| {
        (a.relation != "exact")
            .cmp(&(b.relation != "exact"))
            .then_with(|| a.name.cmp(&b.name))
            .then_with(|| a.asset_id.cmp(&b.asset_id))
    });
    Ok(out)
}

pub fn list_taxonomy(core: &AppCore) -> Result<asset_catalog::dto::TaxonomyResponse, AppError> {
    let s = core.inner.need_session()?;
    let mut t = s.reader.taxonomy(None).map_err(cat_err)?;
    // The marks follow this app's hidden list (it may have changed since the reader opened).
    let hidden = core.inner.hidden_formats.read();
    for f in &mut t.formats {
        f.hidden = hidden.contains(&f.name.to_lowercase());
    }
    Ok(t)
}

pub fn list_kits(
    core: &AppCore,
    pack: Option<&str>,
) -> Result<asset_catalog::dto::KitsResponse, AppError> {
    let s = core.inner.need_session()?;
    s.reader.kits(pack).map_err(cat_err)
}

pub fn list_folders(
    core: &AppCore,
    pack: &str,
    folder: Option<&str>,
) -> Result<asset_catalog::dto::FolderListingDto, AppError> {
    let s = core.inner.need_session()?;
    s.reader
        .folders(pack, folder.filter(|f| !f.is_empty()), MAX_FOLDER_ASSETS)
        .map_err(cat_err)
}

/// Thumbnail priority: visible first, then nearby; everything else pending is dropped.
pub fn set_viewport(core: &AppCore, visible: &[String], nearby: &[String]) -> Result<(), AppError> {
    if visible.len() + nearby.len() > 10_000 {
        return Err(AppError::new("invalid", "viewport too large"));
    }
    core.inner.pool.set_viewport(visible, nearby);
    Ok(())
}

/// The files of each asset in `format` (or the preferred one, falling back to §10's order),
/// representation first. Assets that cannot be resolved are skipped; if none resolves, the first
/// error is returned.
fn resolve_many(
    core: &AppCore,
    ids: &[String],
    format: Option<&str>,
) -> Result<Vec<ResolvedFile>, AppError> {
    if ids.is_empty() {
        return Err(AppError::new("invalid", "no asset given"));
    }
    if ids.len() > MAX_IDS {
        return Err(AppError::new(
            "invalid",
            format!("at most {MAX_IDS} assets at once"),
        ));
    }
    let s = core.inner.need_session()?;
    let preferred = core.inner.settings.read().preferred_format.clone();
    let mut out = Vec::new();
    let mut first_err = None;
    for id in ids {
        let r = match format {
            Some(f) => s.reader.resolve_files(id, Some(f), false),
            None => match s.reader.resolve_files(id, Some(&preferred), false) {
                Err(CatalogError::NotFound(_)) => s.reader.resolve_files(id, None, false),
                other => other,
            },
        };
        match r {
            Ok(r) => out.extend(r.files),
            Err(e) => {
                first_err.get_or_insert(cat_err(e));
            }
        }
    }
    if out.is_empty() {
        return Err(first_err.unwrap_or_else(|| AppError::new("not_found", "no files")));
    }
    Ok(out)
}

/// Absolute paths (display form) of the chosen representation and its companions, one per line,
/// for the clipboard. `format` default: settings `preferredFormat`, else §10's default order.
pub fn copy_paths(
    core: &AppCore,
    ids: &[String],
    format: Option<&str>,
) -> Result<String, AppError> {
    let files = resolve_many(core, ids, format)?;
    let sep = if cfg!(windows) { "\r\n" } else { "\n" };
    Ok(files
        .iter()
        .map(|f| f.abs.as_str())
        .collect::<Vec<_>>()
        .join(sep))
}

/// Files for a native drag-out (the shell starts the OS drag; §19.5.7). Representation first.
pub fn drag_files(
    core: &AppCore,
    ids: &[String],
    format: Option<&str>,
) -> Result<Vec<std::path::PathBuf>, AppError> {
    let files: Vec<PathBuf> = resolve_many(core, ids, format)?
        .into_iter()
        .filter(|f| f.exists)
        .map(|f| PathBuf::from(f.abs))
        .collect();
    if files.is_empty() {
        return Err(AppError::new(
            "unavailable",
            "none of the files exists on this machine",
        ));
    }
    Ok(files)
}

pub fn list_projects(core: &AppCore) -> Result<Vec<ProjectDto>, AppError> {
    let cfg = match core.inner.session() {
        Some(s) => s.cfg.clone(),
        None => core.inner.config()?,
    };
    let list = asset_catalog::update::impact::list(&cfg).map_err(cat_err)?;
    Ok(list
        .projects
        .into_iter()
        .map(|p| {
            let engine =
                asset_catalog::project::toml::read(&Path::new(&p.path).join("assets.toml"))
                    .ok()
                    .map(|t| t.project.engine);
            ProjectDto {
                path: p.path,
                exists: p.exists,
                engine,
            }
        })
        .collect())
}

/// Import into a registered project (`projects add`), through
/// `asset_catalog::project::sync::import_assets` with the registered projects as the allowed set.
pub fn import_into_project(
    core: &AppCore,
    project: &str,
    items: &[ImportItemDto],
) -> Result<asset_catalog::project::sync::SyncResult, AppError> {
    let s = core.inner.need_session()?;
    if items.is_empty() {
        return Err(AppError::new("invalid", "no asset to import"));
    }
    let list = asset_catalog::update::impact::list(&s.cfg).map_err(cat_err)?;
    let allowed: Vec<PathBuf> = list
        .projects
        .iter()
        .filter(|p| p.exists)
        .filter_map(|p| Path::new(&p.path).canonicalize().ok())
        .collect();
    let target = Path::new(project).canonicalize().map_err(|_| {
        AppError::new(
            "denied",
            "that folder is not a registered project; run `assetarium-cli projects add <dir>`",
        )
    })?;
    if !allowed.contains(&target) {
        return Err(AppError::new(
            "denied",
            "that folder is not a registered project; run `assetarium-cli projects add <dir>`",
        ));
    }
    let req = asset_catalog::project::sync::ImportRequest {
        project: project.to_owned(),
        assets: items
            .iter()
            .map(|i| asset_catalog::project::sync::ImportItem {
                id: i.id.clone(),
                format: i.format.clone(),
                dest: i.dest.clone(),
            })
            .collect(),
        overwrite: false,
    };
    asset_catalog::project::sync::import_assets(&s.reader, &allowed, &req).map_err(cat_err)
}

/// Overlay tag edit from the detail panel (Phase 5 `tagging::tag`).
pub fn tag_assets(
    core: &AppCore,
    req: &asset_catalog::tagging::TagRequest,
) -> Result<asset_catalog::tagging::TagResult, AppError> {
    let s = core.inner.need_session()?;
    let r = guarded("tagging", || {
        asset_catalog::tagging::tag(&s.cfg, req).map_err(cat_err)
    })?;
    let _ = core.refresh_now();
    Ok(r)
}

/// `analyze` | `thumbs` (the `pack` job is started by `add_pack`).
pub fn start_job(core: &AppCore, job: &str) -> Result<JobStatus, AppError> {
    let inner = &core.inner;
    if job == crate::jobs::PACK_JOB || job == crate::jobs::UPDATE_JOB {
        return Err(AppError::new(
            "invalid",
            format!(
                "the {} job is started by {}",
                job,
                if job == crate::jobs::PACK_JOB {
                    "add_pack"
                } else {
                    "stage_update or apply_update"
                }
            ),
        ));
    }
    let runner: JobRunner = match &inner.hooks.job_runner {
        Some(r) => r.clone(),
        None => {
            inner.need_session()?;
            let w = inner.me.clone();
            Arc::new(move |job: &str, ctx: &JobCtx| {
                let core = w
                    .upgrade()
                    .ok_or_else(|| AppError::new("unavailable", "shutting down"))?;
                default_runner(&core, job, ctx)
            })
        }
    };
    launch_job(core, job, runner)
}

/// Start `runner` as `job`: progress becomes `JobProgress` events, and the index is refreshed once
/// when it ends (which emits `CatalogChanged` if the generation moved).
pub(crate) fn launch_job(
    core: &AppCore,
    job: &str,
    runner: JobRunner,
) -> Result<JobStatus, AppError> {
    let inner = &core.inner;
    let w = inner.me.clone();
    let emit: JobEmit = Arc::new(move |st: &JobStatus| {
        if let Some(c) = w.upgrade() {
            c.inner.emit(AppEvent::JobProgress(st.clone()));
        }
    });
    let w = inner.me.clone();
    let after = Box::new(move || {
        if let Some(c) = w.upgrade() {
            if let Err(e) = c.refresh_now() {
                tracing::warn!("refresh after job failed: {e}");
            }
        }
    });
    inner.jobs.start(job, runner, emit, after)
}

/// The open catalog, or `no_catalog`.
pub(crate) fn need_open(core: &AppCore) -> Result<Arc<Session>, AppError> {
    core.inner.need_session()
}

pub fn cancel_job(core: &AppCore, job: &str) -> Result<JobStatus, AppError> {
    core.inner.jobs.cancel(job)
}

/// One step of an `analyze` / `thumbs` job (the [`Hooks::job_chunk`] test hook, else
/// [`JOB_CHUNK`]).
pub(crate) fn job_chunk(core: &AppCore) -> Duration {
    core.inner.hooks.job_chunk.unwrap_or(JOB_CHUNK)
}

/// An analysis job over `packs` (all when empty): one plan, then steps of `chunk` until it is
/// complete or `canceled()`. A canceled or failed job is still finished, so the index syncs once
/// for the rows written (contract v5 §19.24.1). `Ok(report)` with `report.complete == false`
/// when canceled.
pub(crate) fn analysis_job(
    s: &Session,
    packs: Vec<String>,
    chunk: Duration,
    canceled: &dyn Fn() -> bool,
    progress: &(dyn Fn(&asset_catalog::analysis::Progress) + Sync),
) -> Result<asset_catalog::analysis::AnalyzeReport, AppError> {
    use asset_catalog::analysis::{analyze_finish, analyze_plan, analyze_step, AnalyzeRequest};
    let req = AnalyzeRequest {
        packs,
        budget: None,
        threads: default_workers(),
        force: false,
        limits: Default::default(),
    };
    let mut job = guarded("analysis", || analyze_plan(&s.cfg, &req).map_err(cat_err))?;
    loop {
        if job.complete() || canceled() {
            break;
        }
        let step = guarded("analysis", || {
            analyze_step(&s.cfg, &mut job, Some(chunk), progress).map_err(cat_err)
        });
        if let Err(e) = step {
            // The finish syncs the index: the card lookups let go of it meanwhile (FE-8 L4).
            let _ =
                s.with_lookups_released(|| guarded("analysis", || Ok(analyze_finish(&s.cfg, job))));
            return Err(e);
        }
    }
    s.with_lookups_released(|| guarded("analysis", || Ok(analyze_finish(&s.cfg, job))))
}

/// A thumbnail job over `packs` (all when empty): one plan, then steps of `chunk` until it is
/// complete or `canceled()` (contract v5 §19.24.1). With a test [`ThumbSource`]
/// ([`Hooks::thumbs`]) the source's own `warm` runs in chunks instead.
pub(crate) fn thumbs_job(
    core: &AppCore,
    s: &Session,
    packs: Vec<String>,
    chunk: Duration,
    canceled: &dyn Fn() -> bool,
    progress: &(dyn Fn(&asset_catalog::analysis::Progress) + Sync),
) -> Result<asset_catalog::preview::ThumbsReport, AppError> {
    let req = asset_catalog::preview::ThumbsRequest {
        packs,
        sizes: Vec::new(),
        budget: Some(chunk),
        threads: default_workers(),
        force: false,
    };
    if core.inner.hooks.thumbs.is_some() {
        loop {
            let rep = guarded("thumbnails", || {
                s.thumbs.warm(&s.reader, &req, progress).map_err(cat_err)
            })?;
            if rep.complete || canceled() {
                return Ok(rep);
            }
        }
    }
    let svc = guarded("thumbnails", || {
        asset_catalog::preview::PreviewService::new(&s.cfg).map_err(cat_err)
    })?;
    let mut job = guarded("thumbnails", || {
        svc.warm_plan(&s.reader, &req).map_err(cat_err)
    })?;
    while !job.complete() && !canceled() {
        guarded("thumbnails", || {
            svc.warm_step(&s.reader, &mut job, Some(chunk), progress)
                .map_err(cat_err)
        })?;
    }
    Ok(job.report())
}

/// The app's jobs: `analyze` / `thumbs`, each planned once and stepped in budgeted chunks until
/// complete or canceled (contract v5 §19.24.1; the cancel check runs between chunks, §19.5.8
/// note in `jobs.rs`).
fn default_runner(core: &AppCore, job: &str, ctx: &JobCtx) -> Result<Option<String>, AppError> {
    let s = core.inner.need_session()?;
    let chunk = job_chunk(core);
    let progress = |p: &asset_catalog::analysis::Progress| ctx.progress(p);
    let canceled = || ctx.canceled();
    match job {
        "analyze" => {
            let rep = analysis_job(&s, Vec::new(), chunk, &canceled, &progress)?;
            if !rep.complete {
                return Ok(Some("canceled".into()));
            }
            let analyzed: u64 = rep.packs.iter().map(|p| p.analyzed).sum();
            let failed: u64 = rep.packs.iter().map(|p| p.failed).sum();
            Ok(Some(format!("{analyzed} analyzed, {failed} failed")))
        }
        "thumbs" => {
            let rep = thumbs_job(core, &s, Vec::new(), chunk, &canceled, &progress)?;
            if !rep.complete {
                return Ok(Some("canceled".into()));
            }
            Ok(Some(format!(
                "{} rendered, {} cached, {} failed",
                rep.rendered, rep.cached, rep.failed
            )))
        }
        other => Err(AppError::new(
            "invalid",
            format!("unknown job {}", other.chars().take(32).collect::<String>()),
        )),
    }
}

// ------------------------------------------------------------------------------- licence, hidden formats

/// `get_pack_license {pack}` (contract v5 §19.24.3): the recorded licence and, when the pack root
/// is available, what `asset_catalog::license::detect` finds. Read command.
pub fn get_pack_license(core: &AppCore, pack: &str) -> Result<PackLicenseReport, AppError> {
    let s = need_open(core)?;
    guarded("licence", || {
        asset_catalog::ingest::license_report(&s.cfg, pack).map_err(cat_err)
    })
}

/// `set_pack_license {req}` (contract v5 §19.24.3): `asset_catalog::ingest::set_license`. Write
/// command for the bridge. The app never runs git; the result says the catalog has an
/// uncommitted change.
pub fn set_pack_license(
    core: &AppCore,
    req: &SetLicenseRequest,
) -> Result<SetLicenseResult, AppError> {
    let s = need_open(core)?;
    catalog_admin::catalog_job_idle(core)?;
    let r = guarded("licence", || {
        asset_catalog::ingest::set_license(&s.cfg, req).map_err(cat_err)
    })?;
    if r.changed {
        catalog_admin::refresh_reader(core);
    }
    Ok(r)
}

/// `set_hidden_formats {formats}` (contract v5 §19.25.6): writes `[search] hidden_formats` to the
/// machine-local `config.toml` and returns the normalized list. Write command for the bridge.
///
/// Entries are trimmed and lowercased; invalid ones (not `^[a-z0-9][a-z0-9_-]{0,15}$`) and
/// duplicates are dropped; at most 64. `[]` hides nothing. `catalog` and every other key of the
/// file are kept. Searches and facet counts use the new list at once; the MCP server reads it at
/// start-up.
pub fn set_hidden_formats(core: &AppCore, formats: &[String]) -> Result<Vec<String>, AppError> {
    if formats.len() > 4 * asset_catalog::config::MAX_HIDDEN_FORMATS {
        return Err(AppError::new(
            "invalid",
            format!(
                "at most {} hidden formats",
                asset_catalog::config::MAX_HIDDEN_FORMATS
            ),
        ));
    }
    let inner = &core.inner;
    let list =
        asset_catalog::config::write_hidden_formats(&inner.data_dir, formats).map_err(cat_err)?;
    *inner.hidden_formats.write() = list.clone();
    Ok(list)
}

// ------------------------------------------------------------------------------- dispatch

/// Reply of [`dispatch`]: JSON, or bytes with a MIME type (only `search`).
pub enum Reply {
    Json(serde_json::Value),
    Bytes(Vec<u8>, &'static str),
}

fn arg<T: serde::de::DeserializeOwned>(args: &Value, key: &str) -> Result<T, AppError> {
    let v = args
        .get(key)
        .ok_or_else(|| AppError::new("invalid", format!("missing argument `{key}`")))?;
    serde_json::from_value(v.clone())
        .map_err(|e| AppError::new("invalid", format!("argument `{key}`: {e}")))
}

fn opt<T: serde::de::DeserializeOwned>(args: &Value, key: &str) -> Result<Option<T>, AppError> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => serde_json::from_value(v.clone())
            .map(Some)
            .map_err(|e| AppError::new("invalid", format!("argument `{key}`: {e}"))),
    }
}

fn json<T: serde::Serialize>(v: T) -> Result<Reply, AppError> {
    serde_json::to_value(v)
        .map(Reply::Json)
        .map_err(|e| AppError::new("error", e.to_string()))
}

/// Name -> command for the bridge. Names and argument keys exactly as the Tauri commands
/// (`get_cards` takes `{generation, rows, query}`). Commands that need a window (`pick_catalog`,
/// `start_drag`, `reveal`) answer `unsupported`.
pub fn dispatch(core: &AppCore, name: &str, args: &serde_json::Value) -> Result<Reply, AppError> {
    let empty = Value::Object(Default::default());
    let a = if args.is_null() { &empty } else { args };
    if !a.is_object() {
        return Err(AppError::new("invalid", "arguments must be a JSON object"));
    }
    match name {
        "get_app_state" => json(get_app_state(core)?),
        "set_catalog" => json(set_catalog(core, &arg::<String>(a, "dir")?)?),
        "update_settings" => json(update_settings(core, &arg::<Value>(a, "patch")?)?),
        "search" => Ok(Reply::Bytes(
            search(core, &arg::<SearchQuery>(a, "q")?)?,
            "application/octet-stream",
        )),
        "facet_counts" => json(facet_counts(core, &arg::<SearchQuery>(a, "q")?)?),
        "get_cards" => json(get_cards(
            core,
            arg(a, "generation")?,
            &arg::<Vec<u32>>(a, "rows")?,
            opt::<String>(a, "query")?.as_deref(),
        )?),
        "get_asset_view" => json(get_asset_view(core, &arg::<String>(a, "id")?)?),
        "list_related" => json(list_related(
            core,
            &arg::<String>(a, "id")?,
            &arg::<String>(a, "mode")?,
            opt::<u32>(a, "limit")?.unwrap_or(50),
        )?),
        "compatible_clips" => json(compatible_clips(core, &arg::<String>(a, "id")?)?),
        "list_taxonomy" => json(list_taxonomy(core)?),
        "list_kits" => json(list_kits(core, opt::<String>(a, "pack")?.as_deref())?),
        "list_folders" => json(list_folders(
            core,
            &arg::<String>(a, "pack")?,
            opt::<String>(a, "folder")?.as_deref(),
        )?),
        "set_viewport" => json(set_viewport(
            core,
            &opt::<Vec<String>>(a, "visible")?.unwrap_or_default(),
            &opt::<Vec<String>>(a, "nearby")?.unwrap_or_default(),
        )?),
        "copy_paths" => json(copy_paths(
            core,
            &arg::<Vec<String>>(a, "ids")?,
            opt::<String>(a, "format")?.as_deref(),
        )?),
        "list_projects" => json(list_projects(core)?),
        "import_into_project" => json(import_into_project(
            core,
            &arg::<String>(a, "project")?,
            &arg::<Vec<ImportItemDto>>(a, "items")?,
        )?),
        "tag_assets" => json(tag_assets(
            core,
            &arg::<asset_catalog::tagging::TagRequest>(a, "req")?,
        )?),
        "start_job" => json(start_job(core, &arg::<String>(a, "job")?)?),
        "cancel_job" => json(cancel_job(core, &arg::<String>(a, "job")?)?),
        "preflight_pack" => json(preflight_pack(core, &arg::<String>(a, "dir")?)?),
        "add_pack" => json(add_pack(core, &arg::<AddPackRequest>(a, "req")?)?),
        "list_packs" => json(list_packs(core)?),
        "locate_pack" => json(locate_pack(
            core,
            &arg::<String>(a, "pack")?,
            &arg::<String>(a, "dir")?,
        )?),
        "detect_git" => json(detect_git(core)),
        "init_catalog" => json(init_catalog(
            core,
            &arg::<String>(a, "dir")?,
            opt::<bool>(a, "git")?.unwrap_or(false),
        )?),
        "preflight_update" => json(preflight_update(
            core,
            &arg::<String>(a, "pack")?,
            &arg::<String>(a, "dir")?,
        )?),
        "stage_update" => json(stage_update(core, &arg::<StageUpdateRequest>(a, "req")?)?),
        "get_staged_update" => json(get_staged_update(core, &arg::<String>(a, "pack")?)?),
        "apply_update" => json(apply_update(core, &arg::<ApplyUpdateRequest>(a, "req")?)?),
        "discard_update" => json(discard_update(
            core,
            &arg::<String>(a, "pack")?,
            &arg::<String>(a, "version")?,
        )?),
        "preflight_listing" => json(preflight_listing(
            core,
            &arg::<ListingPreflightRequest>(a, "req")?,
        )?),
        "add_pack_listing" => json(add_pack_listing(
            core,
            &arg::<AddListingRequest>(a, "req")?,
        )?),
        "cli_info" => json(cli_info(core)?),
        "get_pack_license" => json(get_pack_license(core, &arg::<String>(a, "pack")?)?),
        "set_pack_license" => json(set_pack_license(
            core,
            &arg::<SetLicenseRequest>(a, "req")?,
        )?),
        "set_hidden_formats" => json(set_hidden_formats(
            core,
            &arg::<Vec<String>>(a, "formats")?,
        )?),
        "remove_pack" => json(remove_pack(
            core,
            &arg::<asset_catalog::packs::RemovePackRequest>(a, "req")?,
        )?),
        "restore_pack" => json(restore_pack(
            core,
            &arg::<asset_catalog::packs::RestorePackRequest>(a, "req")?,
        )?),
        "edit_pack" => json(edit_pack(
            core,
            &arg::<asset_catalog::packs::EditPackRequest>(a, "req")?,
        )?),
        "list_removed_packs" => json(list_removed_packs(core)?),
        "detect_licenses" => json(detect_licenses(
            core,
            opt::<bool>(a, "apply")?.unwrap_or(false),
            opt::<bool>(a, "missingOnly")?.unwrap_or(false),
        )?),
        "refresh_pack" => json(refresh_pack(core, &arg::<String>(a, "pack")?)?),
        "folder_path" => json(folder_path(
            core,
            &arg::<String>(a, "pack")?,
            &opt::<String>(a, "folder")?.unwrap_or_default(),
        )?),
        n if WINDOW_ONLY.contains(&n) => Err(AppError::new(
            "unsupported",
            format!("{n} needs the desktop app window"),
        )),
        other => Err(AppError::new(
            "not_found",
            format!(
                "unknown command `{}`",
                other.chars().take(64).collect::<String>()
            ),
        )),
    }
}

#[cfg(test)]
mod tests {

    /// FE-7 H2: STL and 3DS open in the 3D viewer only with an analysis within limits.
    #[test]
    fn mesh_viewer_needs_an_analysis_within_limits() {
        let rep = |status: &str, facts: Value| asset_catalog::analysis::RepAnalysis {
            format: "3ds".into(),
            path: "m.3ds".into(),
            analyzer: "3ds".into(),
            status: status.into(),
            reason: None,
            facts,
        };
        let ok = |t: u64, m: u64, trunc: bool| {
            rep(
                "ok",
                serde_json::json!({"index": {"triangles": t}, "facts": {"triangles": t, "meshes": m, "truncated": trunc}}),
            )
        };
        assert!(mesh_viewable(Some(&ok(12, 1, false))).is_ok());
        assert!(mesh_viewable(Some(&ok(MAX_VIEWER_TRIANGLES, 1, false))).is_ok());
        assert!(mesh_viewable(None).is_err(), "no analysis yet");
        assert!(mesh_viewable(Some(&ok(MAX_VIEWER_TRIANGLES + 1, 1, false))).is_err());
        assert!(mesh_viewable(Some(&ok(12, MAX_VIEWER_MESHES + 1, false))).is_err());
        assert!(mesh_viewable(Some(&ok(12, 1, true))).is_err(), "truncated");
        for st in ["partial", "failed", "missing"] {
            assert!(
                mesh_viewable(Some(&rep(
                    st,
                    serde_json::json!({"index": {"triangles": 1}})
                )))
                .is_err(),
                "{st}"
            );
        }
        assert!(
            mesh_viewable(Some(&rep("ok", serde_json::json!({"facts": {}})))).is_err(),
            "no triangle count"
        );
    }

    use super::*;
    use serde_json::json;

    #[test]
    fn camel_case_conversion() {
        let v = json!({"index": {"tile_size": 16, "duration_ms": 5},
                       "facts": {"grid": {"tile_w": 16, "non_empty": 3},
                                 "clips": [{"name": "Run_Fast", "duration_s": 1.0}],
                                 "$analysis": 1, "alreadyCamel": 1, "x__y": 1, "_lead": 1}});
        let c = camel_keys(v);
        assert_eq!(c["index"]["tileSize"], 16);
        assert_eq!(c["index"]["durationMs"], 5);
        assert_eq!(c["facts"]["grid"]["tileW"], 16);
        assert_eq!(c["facts"]["grid"]["nonEmpty"], 3);
        assert_eq!(c["facts"]["clips"][0]["durationS"], 1.0);
        assert_eq!(
            c["facts"]["clips"][0]["name"], "Run_Fast",
            "values are data"
        );
        for k in ["$analysis", "alreadyCamel", "x__y", "_lead"] {
            assert!(c["facts"].get(k).is_some(), "{k} unchanged");
        }
    }

    #[test]
    fn every_command_is_named_once() {
        let mut all: Vec<&str> = COMMANDS.iter().chain(WINDOW_ONLY.iter()).copied().collect();
        all.sort();
        let n = all.len();
        all.dedup();
        assert_eq!(all.len(), n);
        for w in WRITE_COMMANDS {
            assert!(COMMANDS.contains(&w));
        }
    }
}
