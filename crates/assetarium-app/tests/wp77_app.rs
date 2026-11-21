//! WP-77C (FE-8 L4): the background card-version pass lets go of the index's read lock between
//! batches, so a rebuild (here: the exclusive lock a `scan --rebuild` in another process takes)
//! waits for at most the batch in hand, never for the whole pass. Measured with
//! `asset_catalog::preview::version_index_rows`, a process-wide counter: this file holds this
//! one test only.

#[path = "fixtures/wp61/common.rs"]
mod common;
#[path = "../../asset-catalog/tests/fixtures/wp72/formats.rs"]
mod formats;

use std::sync::Arc;
use std::time::{Duration, Instant};

use asset_catalog::preview::version_index_rows;
use assetarium_app::commands::Hooks;
use common::*;

/// Dependency cards (3DS) whose version needs an index read once analysed.
const N: usize = 400;
/// Rows per batch of the pass: one row, so a batch is one index read at most.
const CHUNK: usize = 1;

#[test]
fn a_rebuild_waits_for_one_batch_at_most() {
    let fx = Fx::new();
    let src = fx.root.join("src/deps");
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    for k in 0..N {
        files.push((
            format!("Mesh/b{k:03}/barrel.3ds"),
            formats::tds("BARREL~1.PNG"),
        ));
        files.push((
            format!("Mesh/b{k:03}/barrel_diffuse.png"),
            formats::flat(4, 4, [k as u8, (k / 256) as u8, 9, 255]),
        ));
    }
    write_files(&src, &files);
    add_pack(&fx.cfg, "deps", &src, "1.0.0", 41);
    asset_catalog::analysis::analyze(
        &fx.cfg,
        &asset_catalog::analysis::AnalyzeRequest {
            packs: vec!["deps".into()],
            budget: None,
            threads: 2,
            force: false,
            limits: Default::default(),
        },
        &|_| {},
    )
    .unwrap();

    let rows0 = version_index_rows();
    let core = fx.start(
        Hooks {
            thumbs: None,
            analysis: None,
            version_warm_chunk: Some(CHUNK),
            ..fx.hooks(Arc::new(FakeThumbs::default()))
        },
        Arc::new(Quiet),
    );
    // The session's own card lookup (opened with it) lets go of the index: a sync with the
    // lookups released (nothing to apply).
    core.refresh_now().unwrap();
    // The pass is running.
    let t = Instant::now();
    while version_index_rows() < rows0 + 20 {
        assert!(
            t.elapsed() < Duration::from_secs(60),
            "the pass never started"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    let index = fx.cfg.index.clone();
    let before = version_index_rows();
    let waited = Instant::now();
    let lock = asset_core::index::build::lock_exclusive(&index).unwrap();
    let waited = waited.elapsed();
    let during = version_index_rows() - before;
    // Hold the lock a while: the pass waits for it instead of reading.
    std::thread::sleep(Duration::from_millis(200));
    assert!(
        version_index_rows() - before - during <= CHUNK as u64,
        "the pass read the index while the rebuild held it"
    );
    drop(lock);
    // The pass goes on after the rebuild (it was not over when the lock was granted).
    let t = Instant::now();
    let mut last = version_index_rows();
    let mut quiet = Instant::now();
    while quiet.elapsed() < Duration::from_millis(500) {
        assert!(t.elapsed() < Duration::from_secs(120), "never settled");
        std::thread::sleep(Duration::from_millis(10));
        let now = version_index_rows();
        if now != last {
            last = now;
            quiet = Instant::now();
        }
    }
    assert!(
        during <= CHUNK as u64,
        "the rebuild waited {waited:?} while the pass read {during} rows (one batch is {CHUNK})"
    );
    let after = last - before - during;
    assert!(
        after > 0,
        "the pass ended before the lock was asked for (inconclusive): {during} rows during"
    );
}
