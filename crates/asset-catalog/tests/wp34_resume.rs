//! WP-34 (QA-3b D10, D11, D12): bounded rounds on a slow mount, `--no-cache`, stage labels.
//! The stat hook and the no-cache switch are process-wide, so these tests run one at a time.

#[path = "fixtures/wp32/common.rs"]
mod common;

use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use asset_catalog::update::stage::{self, HashOutcome, HashRequest};
use asset_core::clock::FixedClock;
use asset_core::scan::{self, ScanOptions};
use asset_core::types::BlobHash;
use common::{Env, CLOCK};

static LOCK: Mutex<()> = Mutex::new(());

fn old_tree(n: usize, dir: &Path) {
    let t = SystemTime::now() - Duration::from_secs(7200);
    for i in 0..n {
        let f = dir.join(format!("Set {}/f{i:04}.png", i % 5));
        fs::create_dir_all(f.parent().unwrap()).unwrap();
        fs::write(&f, format!("file {i}")).unwrap();
        fs::OpenOptions::new()
            .write(true)
            .open(&f)
            .unwrap()
            .set_modified(t)
            .unwrap();
    }
}

fn req<'a>(
    dir: &'a Path,
    opts: &'a ScanOptions,
    budget: Option<Duration>,
    max: Option<usize>,
    scope: &'a str,
) -> HashRequest<'a> {
    HashRequest {
        dir,
        opts,
        sha256: opts.sha256,
        only: None,
        deadline: budget.map(|b| Instant::now() + b),
        max_files: max,
        rescan: false,
        scope,
    }
}

#[test]
fn d10_slow_stats_do_not_overshoot_the_budget_and_each_round_progresses() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let env = Env::new();
    let dir = env.dir("src/slow");
    let n = 600;
    old_tree(n, &dir);
    let opts = ScanOptions::default();
    let clock = FixedClock(CLOCK.into());
    // Round 0 hashes all but one file and leaves the saved walk and a full cache behind.
    let HashOutcome::Incomplete(_) =
        stage::hash_folder(&env.cfg, &req(&dir, &opts, None, Some(n - 1), "s"), &clock).unwrap()
    else {
        panic!("a partial run")
    };
    // A mount where one stat takes 20 ms.
    let stats = Arc::new(Mutex::new(0usize));
    let c = stats.clone();
    stage::set_stat_hook(Some(Arc::new(move |_| {
        std::thread::sleep(Duration::from_millis(20));
        *c.lock().unwrap() += 1;
    })));
    let budget = Duration::from_millis(150);
    let mut rounds = 0;
    let mut last_done = 0;
    let done = loop {
        rounds += 1;
        assert!(rounds < 40, "never finished");
        let t = Instant::now();
        let out = stage::hash_folder(&env.cfg, &req(&dir, &opts, Some(budget), None, "s"), &clock);
        let took = t.elapsed();
        stage::set_stat_hook(None);
        let out = out.unwrap();
        assert!(
            took < budget + Duration::from_millis(900),
            "round {rounds} took {took:?}"
        );
        match out {
            HashOutcome::Complete(s) => break s,
            HashOutcome::Incomplete(p) => {
                assert!(p.done > last_done, "round {rounds} made no progress: {p:?}");
                last_done = p.done;
            }
        }
        let c = stats.clone();
        stage::set_stat_hook(Some(Arc::new(move |_| {
            std::thread::sleep(Duration::from_millis(20));
            *c.lock().unwrap() += 1;
        })));
    };
    stage::set_stat_hook(None);
    assert!(
        rounds > 1,
        "a 150 ms budget cannot confirm 600 slow stats ({} stats)",
        stats.lock().unwrap()
    );
    assert_eq!(done.files.len(), n);
    let want = scan::scan(&dir, &opts, &clock).unwrap();
    let key = |s: &scan::ScanResult| {
        s.files
            .iter()
            .map(|f| (f.path.to_string(), f.blake3))
            .collect::<Vec<_>>()
    };
    assert_eq!(key(&done), key(&want));
}

#[test]
fn d11_no_cache_hashes_a_content_change_the_cache_cannot_see() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let env = Env::new();
    let dir = env.dir("src/nc");
    old_tree(5, &dir);
    let opts = ScanOptions::default();
    let clock = FixedClock(CLOCK.into());
    let run =
        |scope| match stage::hash_folder(&env.cfg, &req(&dir, &opts, None, None, scope), &clock)
            .unwrap()
        {
            HashOutcome::Complete(s) => s,
            HashOutcome::Incomplete(p) => panic!("{p:?}"),
        };
    let rel = "Set 0/f0000.png";
    let hash = |s: &scan::ScanResult| {
        s.files
            .iter()
            .find(|f| f.path.as_str() == rel)
            .map(|f| f.blake3)
            .unwrap()
    };
    let first = run("a");
    let target = dir.join(rel);
    let mtime = fs::metadata(&target).unwrap().modified().unwrap();
    fs::write(&target, "FILE 0").unwrap(); // same length
    fs::OpenOptions::new()
        .write(true)
        .open(&target)
        .unwrap()
        .set_modified(mtime)
        .unwrap();
    // Documented limit: the stat-keyed cache cannot see it.
    assert_eq!(hash(&run("b")), hash(&first));
    stage::set_no_cache(true);
    let third = run("c");
    stage::set_no_cache(false);
    assert_eq!(hash(&third), BlobHash::of(b"FILE 0"));
}

#[test]
fn d12_progress_of_the_refs_stage_says_refs() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let env = Env::new();
    let dir = env.dir("src/lbl");
    old_tree(20, &dir);
    let opts = ScanOptions::default();
    let clock = FixedClock(CLOCK.into());
    let seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let s2 = seen.clone();
    stage::set_progress_hook(Some(Box::new(move |p| {
        s2.lock().unwrap().push(p.stage.clone());
    })));
    let out = stage::hash_folder(
        &env.cfg,
        &req(&dir, &opts, None, Some(5), "refs-from"),
        &clock,
    )
    .unwrap();
    stage::set_progress_hook(None);
    let HashOutcome::Incomplete(p) = out else {
        panic!("partial")
    };
    assert_eq!(p.stage, "refs");
    let seen = seen.lock().unwrap();
    assert!(
        !seen.is_empty() && seen.iter().all(|s| s == "refs"),
        "{seen:?}"
    );
}
