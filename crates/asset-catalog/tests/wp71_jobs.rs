//! WP-71C (contract v5 §19.24.1): `analyze` and `thumbs` jobs plan once and resume at a cursor.
//! The job hook is process-wide, so these tests run one at a time.

#[path = "fixtures/wp43/env.rs"]
mod env;
#[path = "fixtures/wp43/synth.rs"]
mod synth;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use asset_catalog::analysis::{
    self, analyze_finish, analyze_plan, analyze_step, set_job_hook, AnalyzeRequest, Progress,
};
use asset_catalog::preview::{PreviewService, ThumbsRequest};
use env::Env;

static LOCK: Mutex<()> = Mutex::new(());

/// Counts of the job hook's events while `f` runs.
fn counted<T>(f: impl FnOnce() -> T) -> (T, BTreeMap<String, u64>) {
    let counts: Arc<Mutex<BTreeMap<String, u64>>> = Arc::default();
    let c = counts.clone();
    set_job_hook(Some(Arc::new(move |e: &str| {
        *c.lock().unwrap().entry(e.to_owned()).or_default() += 1;
    })));
    let out = f();
    set_job_hook(None);
    let m = counts.lock().unwrap().clone();
    (out, m)
}

/// Every pack file read takes 2 ms while `f` runs (so a 1 ms step does a few items, not all).
fn slow_reads<T>(f: impl FnOnce() -> T) -> T {
    analysis::set_read_hook(Some(Arc::new(|_: &std::path::Path| {
        std::thread::sleep(Duration::from_millis(2))
    })));
    let out = f();
    analysis::set_read_hook(None);
    out
}

fn n(m: &BTreeMap<String, u64>, k: &str) -> u64 {
    m.get(k).copied().unwrap_or(0)
}

/// `count` distinct swatches and `count / 4` cubes.
fn pack_files(prefix: &str, count: u32) -> Vec<(String, Vec<u8>)> {
    let mut v = Vec::new();
    for i in 0..count {
        v.push((format!("{prefix}/img_{i:03}.png"), synth::swatch(i + 1000)));
        if i % 4 == 0 {
            v.push((
                format!("{prefix}/cube_{i:03}.glb"),
                synth::model_glb(&format!("{prefix}{i}"), 0),
            ));
        }
    }
    v
}

fn add(e: &Env, pack: &str, files: &[(String, Vec<u8>)]) {
    let refs: Vec<(&str, Vec<u8>)> = files.iter().map(|(p, b)| (p.as_str(), b.clone())).collect();
    e.add_pack(pack, &refs);
}

fn req(packs: Vec<String>) -> AnalyzeRequest {
    AnalyzeRequest {
        packs,
        budget: None,
        threads: 2,
        force: false,
        limits: Default::default(),
    }
}

#[test]
fn analyze_job_plans_once() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let e = Env::new();
    add(&e, "aa", &pack_files("A", 24));
    // A second catalog pack in the same catalog: another seed so IDs do not collide.
    let files = pack_files("B", 24);
    for (rel, bytes) in &files {
        e.write("bb", rel, bytes);
    }
    asset_catalog::ingest::pack_add_with(
        &e.cfg,
        &asset_catalog::ingest::PackAddRequest {
            pack: "bb".parse().unwrap(),
            from: e.pack_dir("bb"),
            version: "1.0.0".parse().unwrap(),
            title: None,
            publisher: None,
            license: None,
            rules: None,
            sha256: false,
            ignore: vec![],
        },
        &asset_core::clock::FixedClock("2026-01-01T00:00:00Z".into()),
        &mut asset_core::id::IdMinter::seeded(8),
    )
    .unwrap();

    let seen: Mutex<Vec<Progress>> = Mutex::new(Vec::new());
    let progress = |p: &Progress| seen.lock().unwrap().push(p.clone());
    let ((rep, steps, total), counts) = counted(|| {
        slow_reads(|| {
            let mut job = analyze_plan(&e.cfg, &req(vec!["aa".into(), "bb".into()])).unwrap();
            let total = job.total();
            assert_eq!(job.done(), 0);
            let mut steps = 0;
            let mut last = 0;
            while !job.complete() {
                steps += 1;
                assert!(steps < 10_000, "never completes");
                analyze_step(&e.cfg, &mut job, Some(Duration::from_millis(1)), &progress).unwrap();
                assert!(job.done() >= last, "done went back");
                last = job.done();
            }
            // A step after completion is a no-op.
            analyze_step(&e.cfg, &mut job, Some(Duration::from_secs(1)), &progress).unwrap();
            assert_eq!(job.done(), total);
            (analyze_finish(&e.cfg, job), steps, total)
        })
    });
    // 2 packs x (24 PNG + 6 GLB) blobs, one item per (blob, analyzer).
    assert_eq!(total, 60);
    assert!(steps > 1, "the 1 ms budget should take several steps");
    assert_eq!(n(&counts, "analysis_versions"), 1, "{counts:?}");
    assert_eq!(n(&counts, "manifest"), 2, "{counts:?}");
    assert_eq!(n(&counts, "sync_index"), 1, "{counts:?}");
    assert!(rep.complete, "{rep:?}");
    assert_eq!(rep.packs.len(), 2);
    for p in &rep.packs {
        assert_eq!((p.blobs, p.analyzed, p.cached), (30, 30, 0), "{p:?}");
    }
    // Progress: cumulative, monotone, one total; packs in selection order.
    let seen = seen.into_inner().unwrap();
    assert!(seen.windows(2).all(|w| w[0].done <= w[1].done), "{seen:?}");
    assert!(seen.iter().all(|p| p.total == 60 && p.job == "analyze"));
    assert_eq!(seen.last().unwrap().done, 60);
    let packs: Vec<&str> = seen.iter().filter_map(|p| p.pack.as_deref()).collect();
    let first_b = packs.iter().position(|p| *p == "bb").unwrap();
    assert!(packs[first_b..].iter().all(|p| *p == "bb"), "{packs:?}");

    // Everything is cached now: the next job plans nothing and writes nothing (no sync).
    let (rep, counts) = counted(|| analysis::analyze(&e.cfg, &req(vec![]), &|_| {}).unwrap());
    assert!(rep.complete);
    assert!(rep.packs.iter().all(|p| p.analyzed == 0 && p.cached == 30));
    assert_eq!(n(&counts, "sync_index"), 0, "{counts:?}");
}

#[test]
fn a_canceled_analysis_job_syncs_once() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let e = Env::new();
    add(&e, "aa", &pack_files("A", 40));
    let r = e.reader();
    let (rep, counts) = counted(|| {
        slow_reads(|| {
            let mut job = analyze_plan(&e.cfg, &req(vec![])).unwrap();
            // A few small steps, then the job is "canceled": it is finished without completing.
            for _ in 0..3 {
                analyze_step(&e.cfg, &mut job, Some(Duration::from_millis(1)), &|_| {}).unwrap();
            }
            assert!(job.done() > 0 && !job.complete(), "{job:?}");
            analyze_finish(&e.cfg, job)
        })
    });
    assert!(!rep.complete);
    assert_eq!(n(&counts, "sync_index"), 1, "{counts:?}");
    assert_eq!(n(&counts, "analysis_versions"), 1);
    let written: u64 = rep.packs.iter().map(|p| p.analyzed).sum();
    assert!(written > 0);
    // The rows written before the cancel are kept: the next job only does the rest.
    let rest = analysis::analyze(&e.cfg, &req(vec![]), &|_| {}).unwrap();
    assert!(rest.complete);
    assert_eq!(rest.packs[0].cached, written);
    assert_eq!(rest.packs[0].analyzed + written, rest.packs[0].blobs);
    drop(r);
}

#[test]
fn warm_job_resumes_at_its_cursor() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let e = Env::new();
    add(&e, "aa", &pack_files("A", 40)); // 40 PNG + 10 GLB assets
    let r = e.reader();
    let svc = PreviewService::new(&e.cfg).unwrap();
    let request = ThumbsRequest {
        packs: vec![],
        sizes: vec![64, 128],
        budget: None,
        threads: 2,
        force: false,
    };
    let seen: Mutex<Vec<Progress>> = Mutex::new(Vec::new());
    let progress = |p: &Progress| seen.lock().unwrap().push(p.clone());
    let (report, counts) = counted(|| {
        let mut job = svc.warm_plan(&r, &request).unwrap();
        assert_eq!((job.done(), job.total()), (0, 50));
        // A zero budget claims nothing.
        svc.warm_step(&r, &mut job, Some(Duration::ZERO), &progress)
            .unwrap();
        assert_eq!(job.done(), 0);
        let mut steps = 0;
        while !job.complete() {
            steps += 1;
            assert!(steps < 10_000);
            svc.warm_step(&r, &mut job, Some(Duration::from_millis(5)), &progress)
                .unwrap();
        }
        assert!(steps > 1, "several steps");
        svc.warm_step(&r, &mut job, None, &progress).unwrap();
        job.report()
    });
    // One search per pack page at plan time; each asset prepared once, each size looked up once.
    assert_eq!(n(&counts, "search"), 1, "{counts:?}");
    assert_eq!(n(&counts, "prepare"), 50, "{counts:?}");
    assert_eq!(n(&counts, "thumb_lookup"), 100, "{counts:?}");
    assert!(report.complete);
    assert_eq!(report.assets, 50);
    assert_eq!(report.rendered, 50, "{report:?}");
    assert_eq!(
        report.rendered + report.cached + report.placeholders + report.failed + report.skipped,
        report.assets
    );
    let seen = seen.into_inner().unwrap();
    assert!(seen.windows(2).all(|w| w[0].done <= w[1].done));
    assert!(seen.iter().all(|p| p.total == 50));
    assert_eq!(seen.last().unwrap().done, 50);

    // `warm` (the CLI) is plan + one step: a zero budget stops at once, no budget completes.
    let z = svc
        .warm(
            &r,
            &ThumbsRequest {
                budget: Some(Duration::ZERO),
                ..request.clone()
            },
            &|_| {},
        )
        .unwrap();
    assert!(!z.complete);
    assert_eq!(z.assets, 0);
    let all = svc.warm(&r, &request, &|_| {}).unwrap();
    assert!(all.complete);
    assert_eq!((all.cached, all.rendered), (50, 0));
}

#[test]
fn a_planned_id_that_no_longer_resolves_is_skipped() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let e = Env::new();
    add(&e, "aa", &pack_files("A", 8)); // 8 PNG + 2 GLB
    let r = e.reader();
    let svc = PreviewService::new(&e.cfg).unwrap();
    let request = ThumbsRequest {
        packs: vec![],
        sizes: vec![64],
        budget: None,
        threads: 1,
        force: false,
    };
    let mut job = svc.warm_plan(&r, &request).unwrap();
    assert_eq!(job.total(), 10);
    // The pack leaves the catalog after the plan: its IDs no longer resolve.
    std::fs::remove_dir_all(e.base().join("catalog/packs/aa")).unwrap();
    r.refresh_now().unwrap();
    svc.warm_step(&r, &mut job, None, &|_| {}).unwrap();
    let rep = job.report();
    assert!(rep.complete);
    assert_eq!((rep.assets, rep.skipped), (10, 10), "{rep:?}");
    assert_eq!(
        rep.rendered + rep.cached + rep.placeholders + rep.failed + rep.skipped,
        rep.assets
    );
}
