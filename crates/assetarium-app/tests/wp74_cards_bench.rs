//! WP-74C (FE-7 M4): `get_cards` timing on a large synthetic catalog. Ignored by default; run
//! with `--release -- --ignored --nocapture` and these variables:
//!
//! * `WP74_BENCH_DIR`: a folder with `src/<pack>/` (files from a generator such as
//!   `docs/evidence/phase6/qa-6/scripts/genbig.py`); the catalog, roots and data folders are
//!   created beside it.
//! * `WP74_BENCH_LABEL`: names the data folder (`data-<label>`), so builds of different commits
//!   keep their own index and cache over one catalog.
//! * `WP74_BENCH_PACK` (default `big`), `WP74_BENCH_ROWS` (default 2000), `WP74_BENCH_RUNS`
//!   (default 30).
//!
//! The setup test adds the pack once (shared catalog) and analyzes it in the label's cache; the
//! bench test times `get_cards` over rows spread evenly through an unfiltered search and prints
//! p50 / p95 / max. Only public commands are used, so the file builds at older commits too.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use asset_catalog::config::{Config, Flags};
use assetarium_app::commands::{self, Hooks};
use assetarium_app::dto::{FilterSpec, SearchQuery};
use assetarium_app::{AppEvent, EventSink, StartOptions};

struct Quiet;
impl EventSink for Quiet {
    fn emit(&self, _: &AppEvent) {}
}

struct Bench {
    dir: PathBuf,
    data: PathBuf,
    flags: Flags,
    pack: String,
}

fn bench() -> Option<Bench> {
    let dir = PathBuf::from(std::env::var("WP74_BENCH_DIR").ok()?);
    let label = std::env::var("WP74_BENCH_LABEL").unwrap_or_else(|_| "head".into());
    let pack = std::env::var("WP74_BENCH_PACK").unwrap_or_else(|_| "big".into());
    let data = dir.join(format!("data-{label}"));
    std::fs::create_dir_all(&data).unwrap();
    let flags = Flags {
        catalog: Some(dir.join("catalog")),
        index: Some(data.join("index.sqlite3")),
        roots: Some(dir.join("roots.toml")),
    };
    Some(Bench {
        dir,
        data,
        flags,
        pack,
    })
}

fn cfg(b: &Bench) -> Config {
    Config::resolve_with(&b.flags, &b.data, &|_| None).unwrap()
}

#[test]
#[ignore]
fn wp74_bench_setup() {
    let Some(b) = bench() else { return };
    let cfg = cfg(&b);
    if !b.dir.join("catalog").join("packs").join(&b.pack).exists() {
        let t = Instant::now();
        asset_catalog::ingest::pack_add_with(
            &cfg,
            &asset_catalog::ingest::PackAddRequest {
                pack: b.pack.parse().unwrap(),
                from: b.dir.join("src").join(&b.pack),
                version: "1.0.0".parse().unwrap(),
                title: Some("bench".into()),
                publisher: None,
                license: Some("CC0-1.0".into()),
                rules: None,
                sha256: false,
                ignore: vec![],
            },
            &asset_core::clock::FixedClock("2026-01-01T00:00:00Z".into()),
            &mut asset_core::id::IdMinter::seeded(7),
        )
        .unwrap();
        eprintln!("pack add: {:.1} s", t.elapsed().as_secs_f64());
    }
    use asset_catalog::analysis::{analyze_finish, analyze_plan, analyze_step, AnalyzeRequest};
    let t = Instant::now();
    let mut job = analyze_plan(
        &cfg,
        &AnalyzeRequest {
            packs: vec![b.pack.clone()],
            budget: None,
            threads: 4,
            force: false,
            limits: Default::default(),
        },
    )
    .unwrap();
    while !job.complete() {
        analyze_step(&cfg, &mut job, Some(Duration::from_secs(5)), &|_| {}).unwrap();
    }
    let r = analyze_finish(&cfg, job);
    eprintln!(
        "analyze: {:.1} s, complete {}",
        t.elapsed().as_secs_f64(),
        r.complete
    );
}

fn pct(sorted: &[f64], p: f64) -> f64 {
    let i = ((sorted.len() as f64 - 1.0) * p).round() as usize;
    sorted[i]
}

#[test]
#[ignore]
fn wp74_bench_get_cards() {
    let Some(b) = bench() else { return };
    let rows_wanted: usize = std::env::var("WP74_BENCH_ROWS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(2000);
    let runs: usize = std::env::var("WP74_BENCH_RUNS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(30);
    let core = commands::start_with(
        StartOptions {
            flags: b.flags.clone(),
            ..StartOptions::default()
        },
        Arc::new(Quiet),
        Hooks {
            data_dir: Some(b.data.clone()),
            env: Some(Arc::new(|_: &str| None)),
            refresh_interval: Some(Duration::ZERO),
            thumb_workers: Some(1),
            ..Hooks::default()
        },
    )
    .unwrap();
    let bytes = commands::search(
        &core,
        &SearchQuery {
            query: String::new(),
            filters: FilterSpec {
                status: Some("any".into()),
                ..Default::default()
            },
        },
    )
    .unwrap();
    let n = u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize;
    let generation = i64::from_le_bytes(bytes[8..16].try_into().unwrap());
    let all: Vec<u32> = (0..n)
        .map(|i| u32::from_le_bytes(bytes[16 + 4 * i..20 + 4 * i].try_into().unwrap()))
        .collect();
    let step = (all.len() / rows_wanted).max(1);
    let rows: Vec<u32> = all
        .iter()
        .step_by(step)
        .take(rows_wanted)
        .copied()
        .collect();
    let mut times = Vec::with_capacity(runs);
    let mut versions = 0usize;
    for k in 0..runs + 3 {
        let t = Instant::now();
        let r = commands::get_cards(&core, generation, &rows, None).unwrap();
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(r.cards.len(), rows.len());
        versions = r
            .cards
            .iter()
            .filter(|c| !c.thumb_version.is_empty())
            .count();
        if k >= 3 {
            times.push(ms);
        }
    }
    times.sort_by(f64::total_cmp);
    let tmx = {
        let r = commands::get_cards(&core, generation, &rows, None).unwrap();
        r.cards
            .iter()
            .filter(|c| c.formats.iter().any(|f| f == "tmx"))
            .count()
    };
    println!(
        "WP74_BENCH catalog_assets={} rows={} tmx_cards={} cards_with_version={} runs={} p50_ms={:.1} p95_ms={:.1} max_ms={:.1}",
        all.len(),
        rows.len(),
        tmx,
        versions,
        times.len(),
        pct(&times, 0.5),
        pct(&times, 0.95),
        times.last().unwrap()
    );
}
