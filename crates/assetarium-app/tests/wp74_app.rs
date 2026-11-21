//! WP-74C follow-up (FE-7 M4 with QA-7 D1): the per-snapshot `thumbVersion` memo never keeps a
//! version from before an `analyze` job that wrote new rows: the job's index sync moves the
//! generation, the memo is keyed by it, and the next cards carry the post-analysis version.
//! Synthetic packs only.

#[path = "fixtures/wp61/common.rs"]
mod common;
#[path = "../../asset-catalog/tests/fixtures/wp72/formats.rs"]
mod formats;

use std::sync::Arc;
use std::time::{Duration, Instant};

use assetarium_app::commands::{self, Hooks};
use assetarium_app::dto::JobStatus;
use common::*;

fn wait_end(core: &assetarium_app::AppCore, job: &str) -> JobStatus {
    let t = Instant::now();
    loop {
        let st = commands::get_app_state(core).unwrap();
        let j = st.jobs.into_iter().find(|j| j.job == job).unwrap();
        if j.state != "running" {
            return j;
        }
        assert!(t.elapsed() < Duration::from_secs(20), "job did not end");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn card_versions_follow_an_analyze_job_in_the_same_process() {
    let fx = Fx::new();
    let src = fx.root.join("src/maps");
    write_files(
        &src,
        &[
            ("Maps/level.tmx".into(), formats::tmx("tiles.tsx")),
            ("Maps/tiles.tsx".into(), formats::tsx("sheet.png")),
            (
                "Maps/sheet.png".into(),
                formats::tilesheet([200, 30, 30, 255], [30, 30, 200, 255]),
            ),
        ],
    );
    add_pack(&fx.cfg, "maps", &src, "1.0.0", 31);
    let core = fx.start(
        Hooks {
            thumbs: None,
            analysis: None,
            ..fx.hooks(Arc::new(FakeThumbs::default()))
        },
        Arc::new(Quiet),
    );
    let level = |core: &assetarium_app::AppCore| {
        all_cards(core)
            .1
            .into_iter()
            .find(|c| c.pack == "maps" && c.formats.iter().any(|f| f == "tmx"))
            .unwrap()
    };
    // Twice: the second call is served from the memo (and the background pass ran meanwhile).
    let before = level(&core);
    let g0 = commands::get_app_state(&core)
        .unwrap()
        .catalog
        .unwrap()
        .generation;
    assert_eq!(level(&core).thumb_version, before.thumb_version);
    assert_eq!(before.thumb_version, "", "a TMX key needs its analysis row");

    commands::start_job(&core, "analyze").unwrap();
    assert_eq!(wait_end(&core, "analyze").state, "done");
    let g1 = commands::get_app_state(&core)
        .unwrap()
        .catalog
        .unwrap()
        .generation;
    assert_ne!(g0, g1, "the rows written moved the generation");
    let after = level(&core);
    assert_eq!(after.thumb_version.len(), 12, "{:?}", after.thumb_version);
    let cfg = &fx.cfg;
    let reader = asset_catalog::reader::CatalogReader::open(cfg).unwrap();
    assert_eq!(
        asset_catalog::preview::thumb_version(&reader, &after.id)
            .unwrap()
            .as_deref(),
        Some(after.thumb_version.as_str()),
        "the card's version is the current key's"
    );
    core.shutdown();
}
