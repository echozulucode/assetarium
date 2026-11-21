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

/// Prefix of the error a waiter receives when its request was dropped by `set_viewport`.
pub const DROPPED: &str = "dropped";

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
    Nearby = 1,
    Other = 2,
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
    lanes: [VecDeque<(Key, u64)>; 3],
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
        self.seq += 1;
        let seq = self.seq;
        if let Some(p) = self.pending.get_mut(key) {
            p.lane = lane;
            p.seq = seq;
            self.lanes[lane as usize].push_back((key.clone(), seq));
        }
    }

    fn pop(&mut self) -> Option<(Key, Vec<Waiter>)> {
        for lane in 0..3 {
            while let Some((key, seq)) = self.lanes[lane].pop_front() {
                if self.pending.get(&key).is_some_and(|p| p.seq == seq) {
                    let p = self.pending.remove(&key).expect("checked above");
                    return Some((key, p.waiters));
                }
            }
        }
        None
    }

    fn compact(&mut self) {
        let total: usize = self.lanes.iter().map(VecDeque::len).sum();
        if total <= 4 * self.pending.len() + 1024 {
            return;
        }
        let mut lanes: [VecDeque<(Key, u64)>; 3] = Default::default();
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
    /// (asset, size, frame).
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

    /// Contract v5 §19.26.5: requests coalesce on (asset, size, frame); frame 0 is the
    /// thumbnail, and a pool built without frames answers `not_found` for one.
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
        for (size, frame) in [(512, 3), (512, 3), (512, 4), (1024, 3), (512, 0), (512, 3)] {
            let tx = tx.clone();
            pool.request_frame("a", size, frame, Box::new(move |r| tx.send(r).unwrap()));
        }
        for _ in 0..4 {
            gate_tx.send(()).unwrap();
        }
        for _ in 0..6 {
            assert!(rx.recv_timeout(Duration::from_secs(5)).unwrap().is_ok());
        }
        let mut got = calls.lock().clone();
        got.sort();
        assert_eq!(
            got,
            vec![
                ("a".to_owned(), 512, 0),
                ("a".to_owned(), 512, 3),
                ("a".to_owned(), 512, 4),
                ("a".to_owned(), 1024, 3)
            ],
            "one render per (asset, size, frame)"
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
