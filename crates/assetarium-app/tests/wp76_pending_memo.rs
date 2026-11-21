//! WP-76C2 `pending_memo` (contract v5 §19.26.9): a card whose version is pending (a dependency
//! source without its analysis row) is remembered for the snapshot, so repeated `get_cards` calls
//! over unanalyzed dependency cards read the index at most once per generation for those rows.
//! Counted with `asset_catalog::preview::version_index_rows`, a process-wide counter: this file
//! holds this one test only, so no other test reads rows meanwhile.

#[path = "fixtures/wp61/common.rs"]
mod common;
#[path = "../../asset-catalog/tests/fixtures/wp72/formats.rs"]
mod formats;

use std::sync::Arc;
use std::time::{Duration, Instant};

use asset_catalog::preview::version_index_rows;
use assetarium_app::commands::{self, Hooks};
use assetarium_app::dto::{FilterSpec, SearchQuery};
use common::*;

const N: usize = 300;

/// Wait until the counter has not moved for 300 ms (the background pass is over).
fn settle() -> u64 {
    let mut last = version_index_rows();
    let mut quiet = Instant::now();
    let start = Instant::now();
    while quiet.elapsed() < Duration::from_millis(300) {
        assert!(start.elapsed() < Duration::from_secs(60), "never settled");
        std::thread::sleep(Duration::from_millis(20));
        let now = version_index_rows();
        if now != last {
            last = now;
            quiet = Instant::now();
        }
    }
    last
}

#[test]
fn pending_memo() {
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
            formats::flat(4, 4, [k as u8, 9, 9, 255]),
        ));
    }
    write_files(&src, &files);
    add_pack(&fx.cfg, "deps", &src, "1.0.0", 41);
    let core = fx.start(
        Hooks {
            thumbs: None,
            analysis: None,
            ..fx.hooks(Arc::new(FakeThumbs::default()))
        },
        Arc::new(Quiet),
    );
    let bytes = commands::search(
        &core,
        &SearchQuery {
            query: String::new(),
            filters: FilterSpec {
                packs: vec!["deps".into()],
                formats: vec!["3ds".into()],
                ..Default::default()
            },
        },
    )
    .unwrap();
    let (generation, rows) = decode(&bytes);
    assert_eq!(rows.len(), N);
    let base = settle();
    // State (b): only unanalyzed dependency cards, pending; asked again and again.
    for k in 0..40 {
        let win: Vec<u32> = rows
            .iter()
            .cycle()
            .skip(k * 37)
            .take(200)
            .copied()
            .collect();
        let cards = commands::get_cards(&core, generation, &win, None)
            .unwrap()
            .cards;
        assert_eq!(cards.len(), 200);
        assert!(cards.iter().all(|c| c.thumb_version.is_empty()), "pending");
    }
    assert_eq!(
        version_index_rows(),
        base,
        "pending rows are remembered for the generation"
    );
    // Over the whole generation (open, background pass, cards): each of the pack's rows was read
    // at most once by each of the two lookups.
    let total_assets = all_cards(&core).1.len() as u64;
    assert!(
        base <= 2 * total_assets,
        "{base} reads for {total_assets} assets"
    );

    // A new generation (the analysis rows land): the rows are read again, once, and known.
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
    assert!(core.refresh_now().unwrap(), "the generation moved");
    let bytes = commands::search(
        &core,
        &SearchQuery {
            query: String::new(),
            filters: FilterSpec {
                packs: vec!["deps".into()],
                formats: vec!["3ds".into()],
                ..Default::default()
            },
        },
    )
    .unwrap();
    let (generation, rows) = decode(&bytes);
    let before = settle();
    for _ in 0..10 {
        let cards = commands::get_cards(&core, generation, &rows[..200], None)
            .unwrap()
            .cards;
        assert!(cards.iter().all(|c| c.thumb_version.len() == 12), "known");
    }
    assert_eq!(version_index_rows(), before);
}
