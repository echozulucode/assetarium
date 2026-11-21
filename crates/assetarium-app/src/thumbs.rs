//! Thumbnail worker pool (§19.5.5): Iconarium's priority queue reduced to two lanes (visible,
//! nearby) plus waiters per (asset, size, frame); N = max(1, cores - 1) workers, each with a 16 MiB
//! stack. A request for something already queued joins its waiters. Owner: WP-61.
//!
//! Lanes: `visible`, then `nearby`, then `other` (a request that arrived for an asset the last
//! `set_viewport` did not name: usually a card that just mounted, whose viewport update is still
//! on its way). `set_viewport` replaces the lanes: named assets move to their lane in the order
//! given; a pending request not named moves to `other` once, and is dropped at the next update
//! that still does not name it (its waiters get `Err("dropped: ...")`, which the protocol answers
//! with 503 + `Retry-After`). Lazy deletion as in Iconarium `preview/queue.rs`: lane entries carry
//! a sequence number and a popped entry whose number is no longer current is skipped.
//!
//! SWF frames (contract v5 §19.26.5; FE-8 M2) have a lane of their own, `frames`, right below
//! `visible` (above `nearby` and `other`), whatever the viewport says of their asset, so a slider
//! drag never queues renders ahead of the grid's visible thumbnails. Per asset at most
//! [`FRAMES_PER_ASSET`] frame requests are queued or running: at most one runs, and a new frame
//! request ("latest wins") drops the asset's frame request that has not started yet (`dropped:
//! superseded`, 503). The web view cannot tell the pool that it aborted an `<img>`, but the client
//! aborts a frame only for a newer one of the same asset, so an aborted frame that has not started
//! is dropped when the newer request arrives; one that has started is finished and cached.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

use asset_catalog::preview::{
    CardVersion, PreviewService, Thumb, ThumbsReport, ThumbsRequest, VersionLookup,
};
use asset_catalog::reader::CatalogReader;
use asset_catalog::CatalogError;
use asset_core::search::catalog::Catalog;
use parking_lot::{Condvar, Mutex};

pub type Waiter = Box<dyn FnOnce(Result<Thumb, String>) + Send>;

/// Renders one thumbnail on a pool thread. The app's renderer looks up the current catalog and
/// calls [`ThumbSource::render`]; tests pass instrumented functions.
pub type RenderFn = Arc<dyn Fn(&str, u32) -> Result<Thumb, String> + Send + Sync>;

/// [`RenderFn`] with the SWF frame (contract v5 §19.26.5): `(asset, size, frame)`, frame 0
/// meaning a thumbnail or view, not a frame.
pub type FrameRenderFn = Arc<dyn Fn(&str, u32, u32) -> Result<Thumb, String> + Send + Sync>;

/// Prefix of the error a waiter receives when its request was dropped by `set_viewport`, or (a
/// frame) superseded by a newer frame request of the same asset.
pub const DROPPED: &str = "dropped";

/// Frame requests of one asset that may be queued or running at once (FE-8 M2): one running and
/// one waiting, the newest.
pub const FRAMES_PER_ASSET: usize = 2;

/// Where thumbnails come from: `asset_catalog::preview::PreviewService` in the app (WP-43), a
/// fake in tests. `cached` must never read asset files (it runs on the protocol thread).
pub trait ThumbSource: Send + Sync {
    fn cached(
        &self,
        reader: &CatalogReader,
        asset: &str,
        size: u32,
    ) -> Result<Option<Thumb>, CatalogError>;
    fn render(&self, reader: &CatalogReader, asset: &str, size: u32)
        -> Result<Thumb, CatalogError>;
    /// The `thumbs` job (warm the cache for whole packs, budgeted and resumable).
    fn warm(
        &self,
        reader: &CatalogReader,
        req: &ThumbsRequest,
        progress: &(dyn Fn(&asset_catalog::analysis::Progress) + Sync),
    ) -> Result<ThumbsReport, CatalogError>;
    /// A view size (1024 / 2048 PNG) of a `raster`-viewer asset from the cache only (contract v5
    /// §19.25.3); `NotFound` for any other asset. Never reads asset files.
    fn cached_view(
        &self,
        _reader: &CatalogReader,
        _asset: &str,
        _size: u32,
    ) -> Result<Option<Thumb>, CatalogError> {
        Err(CatalogError::NotFound("no view sizes here".into()))
    }
    /// The `thumbVersion` a card carries (contract v5 §19.25.8 item 4 as narrowed by §19.25.9
    /// item 1): the render key's 12-hex version, from the catalog and the cache only (runs for
    /// every card of a `get_cards` call; never reads asset files). `None`: not known without
    /// reading (a dependency format before its analysis row); the card falls back to the token of
    /// the last thumbnail served, and is empty until one is.
    fn version(&self, _reader: &CatalogReader, _asset: &str) -> Option<String> {
        None
    }
    /// The version of the card at `row` from the in-memory snapshot alone (FE-7 M4): a
    /// single-file source needs no index or cache read. `None` when the snapshot cannot say
    /// (ask [`Self::versions`]); the default knows nothing.
    fn snapshot_version(&self, _snap: &Catalog, _row: u32) -> Option<String> {
        None
    }
    /// [`Self::version`] of many rows of `snap` with their asset IDs (FE-7 M4, contract v5
    /// §19.26.9): `PreviewService` reads them in one batch through `lookup`, whose index session
    /// and cache connection stay open between calls (a pending dependency card needs no index
    /// read). Same order as `rows`. The default asks [`Self::version`]: `None` is `Pending`.
    fn versions(
        &self,
        _lookup: &mut VersionLookup,
        reader: &CatalogReader,
        _snap: &Catalog,
        rows: &[(u32, &str)],
    ) -> Vec<CardVersion> {
        rows.iter()
            .map(|(_, a)| match self.version(reader, a) {
                Some(v) => CardVersion::Known(v),
                None => CardVersion::Pending,
            })
            .collect()
    }
    /// An SWF frame from the cache only (contract v5 §19.26.5); never reads asset files.
    /// `NotFound` for any other asset, size or frame.
    fn cached_frame(
        &self,
        _reader: &CatalogReader,
        _asset: &str,
        _size: u32,
        _frame: u32,
    ) -> Result<Option<Thumb>, CatalogError> {
        Err(CatalogError::NotFound("no frames here".into()))
    }
    /// An SWF frame rendered on demand on the pool (never by `thumbs` jobs, §19.26.5).
    fn frame(
        &self,
        _reader: &CatalogReader,
        _asset: &str,
        _size: u32,
        _frame: u32,
    ) -> Result<Thumb, CatalogError> {
        Err(CatalogError::NotFound("no frames here".into()))
    }
    /// A view size rendered on demand (never by `thumbs` jobs, §19.25.3).
    fn view(
        &self,
        _reader: &CatalogReader,
        _asset: &str,
        _size: u32,
    ) -> Result<Thumb, CatalogError> {
        Err(CatalogError::NotFound("no view sizes here".into()))
    }
}

/// [`ThumbSource`] over `PreviewService`, created on first use so that starting the app never
/// depends on the preview cache being openable.
pub struct PreviewThumbs {
    cfg: asset_catalog::config::Config,
    svc: Mutex<Option<PreviewService>>,
}

impl PreviewThumbs {
    pub fn new(cfg: &asset_catalog::config::Config) -> PreviewThumbs {
        PreviewThumbs {
            cfg: cfg.clone(),
            svc: Mutex::new(None),
        }
    }

    fn svc(&self) -> Result<PreviewService, CatalogError> {
        let mut g = self.svc.lock();
        if let Some(s) = g.as_ref() {
            return Ok(s.clone());
        }
        let s = PreviewService::new(&self.cfg)?;
        *g = Some(s.clone());
        Ok(s)
    }
}

impl ThumbSource for PreviewThumbs {
    fn cached(
        &self,
        reader: &CatalogReader,
        asset: &str,
        size: u32,
    ) -> Result<Option<Thumb>, CatalogError> {
        self.svc()?.cached(reader, asset, size)
    }
    fn render(
        &self,
        reader: &CatalogReader,
        asset: &str,
        size: u32,
    ) -> Result<Thumb, CatalogError> {
        self.svc()?.thumb(reader, asset, size)
    }
    fn warm(
        &self,
        reader: &CatalogReader,
        req: &ThumbsRequest,
        progress: &(dyn Fn(&asset_catalog::analysis::Progress) + Sync),
    ) -> Result<ThumbsReport, CatalogError> {
        self.svc()?.warm(reader, req, progress)
    }
    fn cached_view(
        &self,
        reader: &CatalogReader,
        asset: &str,
        size: u32,
    ) -> Result<Option<Thumb>, CatalogError> {
        self.svc()?.cached_view(reader, asset, size)
    }
    fn view(&self, reader: &CatalogReader, asset: &str, size: u32) -> Result<Thumb, CatalogError> {
        self.svc()?.view(reader, asset, size)
    }
    fn versions(
        &self,
        lookup: &mut VersionLookup,
        reader: &CatalogReader,
        snap: &Catalog,
        rows: &[(u32, &str)],
    ) -> Vec<CardVersion> {
        lookup.versions_rows(reader, snap, rows)
    }
    fn cached_frame(
        &self,
        reader: &CatalogReader,
        asset: &str,
        size: u32,
        frame: u32,
    ) -> Result<Option<Thumb>, CatalogError> {
        self.svc()?.cached_frame(reader, asset, size, frame)
    }
    fn frame(
        &self,
        reader: &CatalogReader,
        asset: &str,
        size: u32,
        frame: u32,
    ) -> Result<Thumb, CatalogError> {
        self.svc()?.frame(reader, asset, size, frame)
    }
    fn snapshot_version(&self, snap: &Catalog, row: u32) -> Option<String> {
        match asset_catalog::preview::snapshot_thumb_version(&snap.asset_reps(row)?) {
            asset_catalog::preview::SnapshotVersion::Known(v) => Some(v),
            asset_catalog::preview::SnapshotVersion::NeedsIndex => None,
        }
    }
    fn version(&self, reader: &CatalogReader, asset: &str) -> Option<String> {
        match asset_catalog::preview::thumb_version(reader, asset) {
            Ok(v) => v,
            Err(e) => {
                tracing::debug!("no thumbnail version for {asset}: {e}");
                None
            }
        }
    }
}

/// (asset, size, frame); frame 0 is a thumbnail or view (contract v5 §19.26.5).
type Key = (String, u32, u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Lane {
    Visible = 0,
    /// SWF frames (FE-8 M2): below the visible thumbnails, above prefetch.
    Frames = 1,
    Nearby = 2,
    Other = 3,
}

const LANES: usize = 4;

/// The key is an SWF frame (frame 0 is a thumbnail or view).
fn is_frame(key: &Key) -> bool {
    key.2 > 0
}

/// The lane of `key` when its asset is in `lane`: frames always go to [`Lane::Frames`].
fn lane_of(key: &Key, lane: Lane) -> Lane {
    if is_frame(key) {
        Lane::Frames
    } else {
        lane
    }
}

struct Pending {
    lane: Lane,
    seq: u64,
    waiters: Vec<Waiter>,
    /// `set_viewport` updates survived without being named.
    strikes: u8,
}

#[derive(Default)]
struct State {
    pending: HashMap<Key, Pending>,
    inflight: HashMap<Key, Vec<Waiter>>,
    lanes: [VecDeque<(Key, u64)>; LANES],
    seq: u64,
    visible: HashSet<String>,
    nearby: HashSet<String>,
    shutdown: bool,
}

impl State {
    fn lane_for(&self, asset: &str) -> Lane {
        if self.visible.contains(asset) {
            Lane::Visible
        } else if self.nearby.contains(asset) {
            Lane::Nearby
        } else {
            Lane::Other
        }
    }

    fn place(&mut self, key: &Key, lane: Lane) {
        let lane = lane_of(key, lane);
        self.seq += 1;
        let seq = self.seq;
        if let Some(p) = self.pending.get_mut(key) {
            p.lane = lane;
            p.seq = seq;
            self.lanes[lane as usize].push_back((key.clone(), seq));
        }
    }

    fn pop(&mut self) -> Option<(Key, Vec<Waiter>)> {
        for lane in 0..LANES {
            if lane == Lane::Frames as usize {
                if let Some(got) = self.pop_frame() {
                    return Some(got);
                }
                continue;
            }
            while let Some((key, seq)) = self.lanes[lane].pop_front() {
                if self.pending.get(&key).is_some_and(|p| p.seq == seq) {
                    let p = self.pending.remove(&key).expect("checked above");
                    return Some((key, p.waiters));
                }
            }
        }
        None
    }

    /// The first frame request whose asset has no frame running (FE-8 M2); stale entries met on
    /// the way are dropped, waiting ones stay in order.
    fn pop_frame(&mut self) -> Option<(Key, Vec<Waiter>)> {
        let lane = Lane::Frames as usize;
        let mut i = 0;
        while i < self.lanes[lane].len() {
            let (key, seq) = &self.lanes[lane][i];
            if !self.pending.get(key).is_some_and(|p| p.seq == *seq) {
                self.lanes[lane].remove(i);
                continue;
            }
            if self.frames_running(&key.0) > 0 {
                i += 1;
                continue;
            }
            let (key, _) = self.lanes[lane].remove(i).expect("index checked");
            let p = self.pending.remove(&key).expect("checked above");
            return Some((key, p.waiters));
        }
        None
    }

    /// Frame renders of `asset` on the workers now.
    fn frames_running(&self, asset: &str) -> usize {
        self.inflight
            .keys()
            .filter(|k| is_frame(k) && k.0 == asset)
            .count()
    }

    /// Remove the frame requests of `asset` that have not started (FE-8 M2); their waiters.
    fn take_queued_frames(&mut self, asset: &str) -> Vec<Waiter> {
        let keys: Vec<Key> = self
            .pending
            .keys()
            .filter(|k| is_frame(k) && k.0 == asset)
            .cloned()
            .collect();
        keys.into_iter()
            .filter_map(|k| self.pending.remove(&k))
            .flat_map(|p| p.waiters)
            .collect()
    }

    fn compact(&mut self) {
        let total: usize = self.lanes.iter().map(VecDeque::len).sum();
        if total <= 4 * self.pending.len() + 1024 {
            return;
        }
        let mut lanes: [VecDeque<(Key, u64)>; LANES] = Default::default();
        for lane in &self.lanes {
            for (k, s) in lane {
                if let Some(p) = self.pending.get(k).filter(|p| p.seq == *s) {
                    lanes[p.lane as usize].push_back((k.clone(), *s));
                }
            }
        }
        self.lanes = lanes;
    }
}

struct Shared {
    st: Mutex<State>,
    cv: Condvar,
    render: FrameRenderFn,
}

pub struct ThumbPool {
    shared: Arc<Shared>,
    workers: Mutex<Vec<std::thread::JoinHandle<()>>>,
}

/// `max(1, cores - 1)`: one core stays free for the UI and the IPC threads.
pub fn default_workers() -> usize {
    std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(2)
        .saturating_sub(1)
        .max(1)
}

impl ThumbPool {
    /// Start `workers` threads (16 MiB stacks, as Iconarium's render workers). Frame requests
    /// are answered `not_found` (see [`ThumbPool::with_frames`]).
    pub fn new(workers: usize, render: RenderFn) -> ThumbPool {
        ThumbPool::with_frames(
            workers,
            Arc::new(move |asset: &str, size: u32, frame: u32| {
                if frame == 0 {
                    render(asset, size)
                } else {
                    Err("not_found: no frames here".to_owned())
                }
            }),
        )
    }

    /// [`ThumbPool::new`] with a renderer that also draws SWF frames (contract v5 §19.26.5).
    pub fn with_frames(workers: usize, render: FrameRenderFn) -> ThumbPool {
        let shared = Arc::new(Shared {
            st: Mutex::new(State::default()),
            cv: Condvar::new(),
            render,
        });
        let mut handles = Vec::new();
        for i in 0..workers.max(1) {
            let sh = shared.clone();
            let h = std::thread::Builder::new()
                .name(format!("thumb-{i}"))
                .stack_size(16 << 20)
                .spawn(move || worker(&sh))
                .expect("spawn thumbnail worker");
            handles.push(h);
        }
        ThumbPool {
            shared,
            workers: Mutex::new(handles),
        }
    }

    pub fn request(&self, asset: &str, size: u32, waiter: Waiter) {
        self.request_frame(asset, size, 0, waiter);
    }

    /// [`ThumbPool::request`] for an SWF frame (frame 0: none). Requests coalesce on
    /// (asset, size, frame). A new frame request drops the asset's frame requests that have not
    /// started (FE-8 M2: at most [`FRAMES_PER_ASSET`] queued or running per asset; their waiters
    /// get `Err("dropped: superseded ...")`).
    pub fn request_frame(&self, asset: &str, size: u32, frame: u32, waiter: Waiter) {
        let key = (asset.to_owned(), size, frame);
        let mut st = self.shared.st.lock();
        if st.shutdown {
            drop(st);
            waiter(Err("unavailable: shutting down".into()));
            return;
        }
        if let Some(w) = st.inflight.get_mut(&key) {
            w.push(waiter);
            return;
        }
        if let Some(p) = st.pending.get_mut(&key) {
            p.waiters.push(waiter);
            return;
        }
        let superseded = if is_frame(&key) {
            st.take_queued_frames(asset)
        } else {
            Vec::new()
        };
        let lane = st.lane_for(asset);
        st.pending.insert(
            key.clone(),
            Pending {
                lane,
                seq: 0,
                waiters: vec![waiter],
                strikes: 0,
            },
        );
        st.place(&key, lane);
        drop(st);
        self.shared.cv.notify_one();
        for w in superseded {
            w(Err(format!(
                "{DROPPED}: superseded by a newer frame of this asset"
            )));
        }
    }

    pub fn set_viewport(&self, visible: &[String], nearby: &[String]) {
        let mut dropped: Vec<Waiter> = Vec::new();
        {
            let mut st = self.shared.st.lock();
            st.visible = visible.iter().cloned().collect();
            st.nearby = nearby
                .iter()
                .filter(|a| !st.visible.contains(*a))
                .cloned()
                .collect();
            // Pending requests per asset (any size).
            let mut by_asset: HashMap<String, Vec<Key>> = HashMap::new();
            for k in st.pending.keys() {
                by_asset.entry(k.0.clone()).or_default().push(k.clone());
            }
            let mut named: HashSet<Key> = HashSet::new();
            for (list, lane) in [(visible, Lane::Visible), (nearby, Lane::Nearby)] {
                for a in list {
                    for k in by_asset.get(a).into_iter().flatten() {
                        if named.insert(k.clone()) {
                            if let Some(p) = st.pending.get_mut(k) {
                                p.strikes = 0;
                            }
                            st.place(k, lane);
                        }
                    }
                }
            }
            let rest: Vec<Key> = st
                .pending
                .keys()
                .filter(|k| !named.contains(*k))
                .cloned()
                .collect();
            for k in rest {
                let strike = {
                    let p = st.pending.get_mut(&k).expect("listed above");
                    p.strikes += 1;
                    p.strikes
                };
                if strike >= 2 {
                    if let Some(p) = st.pending.remove(&k) {
                        dropped.extend(p.waiters);
                    }
                } else {
                    st.place(&k, Lane::Other);
                }
            }
            st.compact();
        }
        self.shared.cv.notify_all();
        for w in dropped {
            w(Err(format!("{DROPPED}: not in the viewport")));
        }
    }

    /// Requests not started yet (tests, status).
    pub fn pending(&self) -> usize {
        self.shared.st.lock().pending.len()
    }

    /// Frame requests of `asset` queued and running now (tests, status).
    pub fn frames_of(&self, asset: &str) -> (usize, usize) {
        let st = self.shared.st.lock();
        let queued = st
            .pending
            .keys()
            .filter(|k| is_frame(k) && k.0 == asset)
            .count();
        (queued, st.frames_running(asset))
    }

    pub fn shutdown(&self) {
        self.shutdown_until(Instant::now() + Duration::from_secs(2));
    }

    /// [`ThumbPool::shutdown`] that waits for the workers until `deadline` (the app shares one
    /// 2 s deadline between jobs and the pool).
    pub fn shutdown_until(&self, deadline: Instant) {
        let waiters: Vec<Waiter> = {
            let mut st = self.shared.st.lock();
            st.shutdown = true;
            let p: Vec<Waiter> = st.pending.drain().flat_map(|(_, p)| p.waiters).collect();
            st.lanes = Default::default();
            p
        };
        self.shared.cv.notify_all();
        for w in waiters {
            w(Err("unavailable: shutting down".into()));
        }
        // Workers finish the render in hand; wait until the deadline, then leave them detached.
        let handles: Vec<_> = std::mem::take(&mut *self.workers.lock());
        for h in handles {
            while !h.is_finished() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(10));
            }
            if h.is_finished() {
                let _ = h.join();
            }
        }
    }
}

impl Drop for ThumbPool {
    fn drop(&mut self) {
        let mut st = self.shared.st.lock();
        if !st.shutdown {
            st.shutdown = true;
            drop(st);
            self.shared.cv.notify_all();
        }
    }
}

fn worker(sh: &Shared) {
    loop {
        // Waiters move to `inflight`, where later requests for the same key join them.
        let key = {
            let mut st = sh.st.lock();
            loop {
                if st.shutdown {
                    return;
                }
                if let Some((key, waiters)) = st.pop() {
                    st.inflight.insert(key.clone(), waiters);
                    break key;
                }
                sh.cv.wait(&mut st);
            }
        };
        let render = sh.render.clone();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            render(&key.0, key.1, key.2)
        }))
        .unwrap_or_else(|p| Err(format!("render panicked: {}", panic_text(&p))));
        let waiters = sh.st.lock().inflight.remove(&key).unwrap_or_default();
        for w in waiters {
            w(result.clone());
        }
    }
}

pub(crate) fn panic_text(p: &Box<dyn std::any::Any + Send>) -> String {
    if let Some(s) = p.downcast_ref::<&str>() {
        (*s).to_owned()
    } else if let Some(s) = p.downcast_ref::<String>() {
        s.clone()
    } else {
        "panic".to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    fn thumb(a: &str) -> Thumb {
        Thumb {
            bytes: a.as_bytes().to_vec(),
            mime: "image/webp",
            key: format!("b3:{a}"),
            placeholder: false,
            problem: None,
            cacheable: true,
        }
    }

    #[test]
    fn waiters_join_and_all_answered() {
        let calls = Arc::new(Mutex::new(0usize));
        let c = calls.clone();
        let (gate_tx, gate_rx) = mpsc::channel::<()>();
        let gate = Mutex::new(gate_rx);
        let pool = ThumbPool::new(
            1,
            Arc::new(move |a: &str, _| {
                let _ = gate.lock().recv_timeout(Duration::from_secs(5));
                *c.lock() += 1;
                Ok(thumb(a))
            }),
        );
        let (tx, rx) = mpsc::channel();
        for _ in 0..3 {
            let tx = tx.clone();
            pool.request("a", 128, Box::new(move |r| tx.send(r).unwrap()));
        }
        gate_tx.send(()).unwrap();
        for _ in 0..3 {
            let r = rx.recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
            assert_eq!(r.bytes, b"a");
        }
        assert_eq!(*calls.lock(), 1, "one render for three waiters");
        pool.shutdown();
    }

    #[test]
    fn unnamed_requests_are_dropped_after_two_updates() {
        let (gate_tx, gate_rx) = mpsc::channel::<()>();
        let gate = Mutex::new(gate_rx);
        let pool = ThumbPool::new(
            1,
            Arc::new(move |a: &str, _| {
                let _ = gate.lock().recv_timeout(Duration::from_secs(5));
                Ok(thumb(a))
            }),
        );
        let (tx, rx) = mpsc::channel();
        // `blocker` occupies the only worker.
        for a in ["blocker", "x"] {
            let tx = tx.clone();
            let a2 = a.to_owned();
            pool.request(a, 64, Box::new(move |r| tx.send((a2, r)).unwrap()));
        }
        std::thread::sleep(Duration::from_millis(50));
        pool.set_viewport(&[], &[]);
        assert_eq!(pool.pending(), 1, "first strike keeps it");
        pool.set_viewport(&[], &[]);
        let (a, r) = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(a, "x");
        assert!(r.unwrap_err().starts_with(DROPPED));
        gate_tx.send(()).unwrap();
        let (a, r) = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(a, "blocker");
        assert!(r.is_ok());
        pool.shutdown();
    }

    /// Wait until no request is pending (the worker took the last one).
    fn until_started(pool: &ThumbPool) {
        let t = Instant::now();
        while pool.pending() > 0 {
            assert!(t.elapsed() < Duration::from_secs(5), "never started");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// Contract v5 §19.26.5: requests coalesce on (asset, size, frame); frame 0 is the
    /// thumbnail, and a pool built without frames answers `not_found` for one. FE-8 M2: a newer
    /// frame of the same asset drops the one still waiting.
    #[test]
    fn frames_coalesce_per_asset_size_and_frame() {
        let calls = Arc::new(Mutex::new(Vec::<(String, u32, u32)>::new()));
        let c = calls.clone();
        let (gate_tx, gate_rx) = mpsc::channel::<()>();
        let gate = Mutex::new(gate_rx);
        let pool = ThumbPool::with_frames(
            1,
            Arc::new(move |a: &str, size, frame| {
                let _ = gate.lock().recv_timeout(Duration::from_secs(5));
                c.lock().push((a.to_owned(), size, frame));
                Ok(thumb(a))
            }),
        );
        let (tx, rx) = mpsc::channel();
        let ask = |size: u32, frame: u32| {
            let tx = tx.clone();
            pool.request_frame(
                "a",
                size,
                frame,
                Box::new(move |r| tx.send((size, frame, r)).unwrap()),
            );
        };
        ask(512, 3);
        until_started(&pool);
        // Joins the running (512, 3); (512, 4) waits; (1024, 3) supersedes it; the thumbnail
        // (frame 0) is not a frame; the last (512, 3) joins the running one again.
        for (size, frame) in [(512, 3), (512, 4), (1024, 3), (512, 0), (512, 3)] {
            ask(size, frame);
        }
        for _ in 0..3 {
            gate_tx.send(()).unwrap();
        }
        let mut answers: Vec<(u32, u32, bool)> = (0..6)
            .map(|_| {
                let (size, frame, r) = rx.recv_timeout(Duration::from_secs(5)).unwrap();
                if let Err(e) = &r {
                    assert!(e.starts_with(DROPPED), "{e}");
                }
                (size, frame, r.is_ok())
            })
            .collect();
        answers.sort();
        assert_eq!(
            answers,
            vec![
                (512, 0, true),
                (512, 3, true),
                (512, 3, true),
                (512, 3, true),
                (512, 4, false),
                (1024, 3, true)
            ]
        );
        let mut got = calls.lock().clone();
        got.sort();
        assert_eq!(
            got,
            vec![
                ("a".to_owned(), 512, 0),
                ("a".to_owned(), 512, 3),
                ("a".to_owned(), 1024, 3)
            ],
            "one render per (asset, size, frame); the superseded frame is never drawn"
        );
        pool.shutdown();

        let plain = ThumbPool::new(1, Arc::new(|a: &str, _| Ok(thumb(a))));
        let (tx, rx) = mpsc::channel();
        plain.request_frame("a", 512, 2, Box::new(move |r| tx.send(r).unwrap()));
        let e = rx
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .unwrap_err();
        assert!(e.starts_with("not_found"), "{e}");
        plain.shutdown();
    }

    /// FE-8 M2: a slider drag over 120 frames of the shown asset (listed as visible) neither
    /// starves the grid's visible thumbnails nor renders the frames nobody waits for: each new
    /// frame supersedes the one still queued, frames run below visible thumbnails, and per asset
    /// at most one frame is queued and one running.
    #[test]
    fn slider_drag_does_not_starve_visible_thumbnails() {
        let order = Arc::new(Mutex::new(Vec::<(String, u32)>::new()));
        let o = order.clone();
        let (gate_tx, gate_rx) = mpsc::channel::<()>();
        let gate = Mutex::new(gate_rx);
        let pool = Arc::new(ThumbPool::with_frames(
            1,
            Arc::new(move |a: &str, _size, frame| {
                let _ = gate.lock().recv_timeout(Duration::from_secs(5));
                o.lock().push((a.to_owned(), frame));
                Ok(thumb(a))
            }),
        ));
        let grid: Vec<String> = (0..12).map(|k| format!("g{k}")).collect();
        let mut visible = grid.clone();
        visible.push("swf".into());
        pool.set_viewport(&visible, &[]);
        let (tx, rx) = mpsc::channel::<(String, u32, Result<Thumb, String>)>();
        let ask = |a: &str, frame: u32| {
            let tx = tx.clone();
            let a2 = a.to_owned();
            pool.request_frame(
                a,
                if frame == 0 { 128 } else { 1024 },
                frame,
                Box::new(move |r| tx.send((a2, frame, r)).unwrap()),
            );
        };
        // The drag starts: frame 1 takes the only worker.
        ask("swf", 1);
        until_started(&pool);
        // Half the grid asks, the drag goes on (frames 2..=120), the rest of the grid asks.
        for (k, g) in grid.iter().enumerate() {
            if k == 6 {
                for f in 2..=120 {
                    ask("swf", f);
                    let (queued, running) = pool.frames_of("swf");
                    assert!(
                        queued <= 1 && running <= 1,
                        "{queued} queued, {running} running"
                    );
                    assert!(queued + running <= FRAMES_PER_ASSET);
                }
            }
            ask(g, 0);
        }
        // Frames 2..=119 were superseded at once, without a render.
        let mut dropped = 0;
        while let Ok((a, f, r)) = rx.recv_timeout(Duration::from_millis(200)) {
            assert_eq!(a, "swf");
            assert!((2..=119).contains(&f), "{f}");
            assert!(r.unwrap_err().starts_with(DROPPED));
            dropped += 1;
        }
        assert_eq!(dropped, 118);
        for _ in 0..14 {
            gate_tx.send(()).unwrap();
        }
        let mut done = 0;
        while done < 14 {
            let (_, _, r) = rx.recv_timeout(Duration::from_secs(5)).unwrap();
            assert!(r.is_ok());
            done += 1;
        }
        let order = order.lock().clone();
        let names: Vec<String> = order.iter().map(|(a, f)| format!("{a}:{f}")).collect();
        // The frame in hand finishes; then every visible thumbnail, then the newest frame.
        let mut want = vec!["swf:1".to_owned()];
        want.extend(grid.iter().map(|g| format!("{g}:0")));
        want.push("swf:120".into());
        assert_eq!(names, want);
        pool.shutdown();
    }

    /// FE-8 M2: with workers to spare, one asset's frames still run one at a time; another
    /// asset's frame or a thumbnail takes the free worker.
    #[test]
    fn one_frame_runs_per_asset() {
        let running = Arc::new(Mutex::new(HashMap::<String, usize>::new()));
        let most = Arc::new(Mutex::new(0usize));
        let (r2, m2) = (running.clone(), most.clone());
        let (gate_tx, gate_rx) = mpsc::channel::<()>();
        let gate = Arc::new(Mutex::new(gate_rx));
        let pool = ThumbPool::with_frames(
            3,
            Arc::new(move |a: &str, _size, frame| {
                if frame > 0 {
                    let mut r = r2.lock();
                    let n = r.entry(a.to_owned()).or_default();
                    *n += 1;
                    let mut m = m2.lock();
                    *m = (*m).max(*n);
                }
                let _ = gate.lock().recv_timeout(Duration::from_secs(5));
                if frame > 0 {
                    *r2.lock().get_mut(a).unwrap() -= 1;
                }
                Ok(thumb(a))
            }),
        );
        let (tx, rx) = mpsc::channel();
        let ask = |a: &str, frame: u32| {
            let tx = tx.clone();
            pool.request_frame(a, 512, frame, Box::new(move |r| tx.send(r).unwrap()));
        };
        ask("s", 1);
        until_started(&pool);
        ask("s", 2);
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(pool.frames_of("s"), (1, 1), "frame 2 waits for frame 1");
        ask("t", 1);
        ask("u", 0);
        let t = Instant::now();
        while pool.pending() > 1 {
            assert!(t.elapsed() < Duration::from_secs(5), "never started");
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(pool.frames_of("t"), (0, 1));
        assert_eq!(
            pool.frames_of("s"),
            (1, 1),
            "still waiting with a worker free"
        );
        for _ in 0..4 {
            gate_tx.send(()).unwrap();
        }
        for _ in 0..4 {
            assert!(rx.recv_timeout(Duration::from_secs(5)).unwrap().is_ok());
        }
        assert_eq!(*most.lock(), 1, "one frame of an asset at a time");
        pool.shutdown();
    }

    #[test]
    fn panic_in_render_is_an_error() {
        let pool = ThumbPool::new(1, Arc::new(|_: &str, _| panic!("boom")));
        let (tx, rx) = mpsc::channel();
        pool.request("a", 64, Box::new(move |r| tx.send(r).unwrap()));
        let e = rx
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .unwrap_err();
        assert!(e.contains("boom"), "{e}");
        pool.shutdown();
    }
}
