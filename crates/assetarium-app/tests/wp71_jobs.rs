//! WP-71C (contract v5 §19.24.1): the app's `thumbs` job plans once and resumes at its cursor, so
//! its rate does not decay as the cache fills (QA brief A: 2,568 -> ~70 thumbnails/min on KayKit).
//!
//! The pack: 5,000 synthetic assets (4,000 distinct 16-64 px PNGs and 1,000 tiny glTF cubes with
//! data-URI buffers), every fifth a cube, so each 1,000-asset window holds the same mix.
//!
//! `thumbs_job_rate_does_not_decay` is the debug-build rate gate; it takes minutes on a small
//! machine, so it is `#[ignore]`d in the normal suite. Run it with:
//!
//! ```text
//! cargo test -p assetarium-app --test wp71_jobs -- --ignored --nocapture thumbs_job_rate_does_not_decay
//! ```

#[path = "fixtures/wp61/common.rs"]
mod common;
#[path = "../../asset-catalog/tests/fixtures/wp71/rigs.rs"]
mod rigs;
#[path = "../../asset-catalog/tests/fixtures/wp43/synth.rs"]
mod synth;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};

use asset_catalog::config::{Config, Flags};
use assetarium_app::commands::{self, Hooks};
use assetarium_app::dto::JobStatus;
use assetarium_app::{AppCore, AppEvent};
use common::*;

static HOOKS: StdMutex<()> = StdMutex::new(());

const ASSETS: usize = 5_000;

/// A machine with one 5,000-asset pack (`bulk`) and nothing else.
fn bulk() -> Fx {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let data = root.join("data");
    let flags = Flags {
        catalog: Some(root.join("catalog")),
        index: Some(data.join("index.sqlite3")),
        roots: Some(data.join("roots.toml")),
    };
    let cfg = Config::resolve_with(&flags, &data, &|_| None).unwrap();
    let v1 = root.join("src/bulk");
    let cube = rigs::base64(&synth::cube_bin());
    let uri = format!("data:application/octet-stream;base64,{cube}");
    let mut files: Vec<(String, Vec<u8>)> = Vec::with_capacity(ASSETS);
    for i in 0..ASSETS {
        if i % 5 == 4 {
            let json = synth::gltf_json(&synth::Gltf {
                buffer_uri: Some(&uri),
                material: &format!("m{i}"),
                ..Default::default()
            });
            files.push((format!("Items/item_{i:05}.gltf"), json.into_bytes()));
        } else {
            let (w, h) = (16 + (i % 49) as u32, 16 + ((i / 49) % 49) as u32);
            let (r, g) = ((i & 255) as u8, ((i >> 8) & 255) as u8);
            let bytes = synth::png(w, h, move |x, y| {
                [
                    r,
                    g,
                    ((x * 4) & 255) as u8,
                    if (x + y) % 7 == 0 { 0 } else { 255 },
                ]
            });
            files.push((format!("Items/item_{i:05}.png"), bytes));
        }
    }
    write_files(&v1, &files);
    add_pack(&cfg, "bulk", &v1, "1.0.0", 71);
    Fx {
        tmp,
        root,
        data,
        flags,
        cfg,
        v1,
    }
}

fn start(fx: &Fx, chunk: Option<Duration>, rec: Arc<Recorder>) -> Arc<AppCore> {
    fx.start(
        Hooks {
            thumbs: None,
            analysis: None,
            job_chunk: chunk,
            ..fx.hooks(Arc::new(FakeThumbs::default()))
        },
        rec,
    )
}

fn wait(core: &AppCore, job: &str, limit: Duration) -> JobStatus {
    let t = Instant::now();
    loop {
        let st = commands::get_app_state(core).unwrap();
        let j = st.jobs.into_iter().find(|j| j.job == job).unwrap();
        if j.state != "running" {
            return j;
        }
        assert!(t.elapsed() < limit, "{job} job hangs: {j:?}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// `(time, done, total)` of every `thumbs` progress event, in order.
fn progress_of(rec: &Recorder) -> Vec<(Instant, u64, u64, String)> {
    rec.events
        .lock()
        .iter()
        .filter_map(|(t, e)| match e {
            AppEvent::JobProgress(j) if j.job == "thumbs" => {
                Some((*t, j.done, j.total, j.state.clone()))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn warm_resumes_without_rescan() {
    let _g = HOOKS.lock().unwrap_or_else(|e| e.into_inner());
    let fx = bulk();
    let rec = Arc::new(Recorder::default());
    let core = start(&fx, Some(Duration::from_millis(200)), rec.clone());
    let counts: Arc<StdMutex<BTreeMap<String, u64>>> = Arc::default();
    let c = counts.clone();
    asset_catalog::analysis::set_job_hook(Some(Arc::new(move |e: &str| {
        *c.lock().unwrap().entry(e.to_owned()).or_default() += 1;
    })));
    let t = Instant::now();
    commands::start_job(&core, "thumbs").unwrap();
    let end = wait(&core, "thumbs", Duration::from_secs(1800));
    let took = t.elapsed();
    asset_catalog::analysis::set_job_hook(None);
    assert_eq!(end.state, "done", "{end:?}");
    let counts = counts.lock().unwrap().clone();
    eprintln!("warm_resumes_without_rescan: {took:?}, events {counts:?}, end {end:?}");
    // The pack searches run once (one plan), every asset is prepared once and each of its two
    // sizes looked up once, however many 200 ms chunks the job took.
    let pages = ASSETS.div_ceil(asset_core::search::catalog::MAX_LIMIT) as u64;
    assert_eq!(counts.get("search").copied(), Some(pages), "{counts:?}");
    assert_eq!(counts.get("prepare").copied(), Some(ASSETS as u64));
    assert_eq!(counts.get("thumb_lookup").copied(), Some(2 * ASSETS as u64));
    // Progress is cumulative over the whole job: monotone, one total, ending at it.
    let p = progress_of(&rec);
    assert!(p.len() > 2, "{p:?}");
    assert!(
        p.windows(2).all(|w| w[0].1 <= w[1].1),
        "done went back: {p:?}"
    );
    assert!(p.iter().skip(1).all(|x| x.2 == ASSETS as u64), "{p:?}");
    assert_eq!(end.done, ASSETS as u64);
    assert_eq!(end.total, ASSETS as u64);
    assert!(end.message.unwrap().contains("0 failed"));
    core.shutdown();
}

#[test]
#[ignore = "debug-build rate gate (minutes); run with --ignored, see the module docs"]
fn thumbs_job_rate_does_not_decay() {
    let _g = HOOKS.lock().unwrap_or_else(|e| e.into_inner());
    if !cfg!(debug_assertions) {
        panic!("the rate gate is defined on a debug build");
    }
    let fx = bulk();
    let rec = Arc::new(Recorder::default());
    // The app's own chunk (2 s): no hook.
    let core = start(&fx, None, rec.clone());
    let t0 = Instant::now();
    commands::start_job(&core, "thumbs").unwrap();
    let end = wait(&core, "thumbs", Duration::from_secs(3600));
    assert_eq!(end.state, "done", "{end:?}");
    let p = progress_of(&rec);
    // Window k ends at the first event with done >= 1000 k (the last at the terminal event).
    let mut marks: Vec<(Instant, u64)> = vec![(p.first().map_or(t0, |x| x.0), 0)];
    for k in 1..=5u64 {
        let want = k * 1_000;
        let at = p
            .iter()
            .find(|x| x.1 >= want)
            .unwrap_or_else(|| panic!("no event reached {want}: {p:?}"));
        marks.push((at.0, at.1));
    }
    let rates: Vec<f64> = marks
        .windows(2)
        .map(|w| {
            let secs = w[1].0.duration_since(w[0].0).as_secs_f64().max(1e-3);
            (w[1].1 - w[0].1) as f64 / secs * 60.0
        })
        .collect();
    let mut sorted = rates.clone();
    sorted.sort_by(f64::total_cmp);
    let median = sorted[2];
    let total = t0.elapsed();
    for (i, r) in rates.iter().enumerate() {
        eprintln!(
            "window {} (assets {}..{}): {:.0} assets/min",
            i + 1,
            marks[i].1,
            marks[i + 1].1,
            r
        );
    }
    eprintln!(
        "median {median:.0}/min; last/first {:.3}; min/median {:.3}; job {:.1} s",
        rates[4] / rates[0],
        sorted[0] / median,
        total.as_secs_f64()
    );
    assert!(
        rates[4] >= 0.8 * rates[0],
        "last window {:.0}/min < 0.8 x first {:.0}/min",
        rates[4],
        rates[0]
    );
    assert!(
        rates.iter().all(|r| *r >= 0.7 * median),
        "a window under 0.7 x median: {rates:?}"
    );
    core.shutdown();
}
