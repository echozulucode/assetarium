//! WP-34 (QA-4 defects 1 and 2): a tombstoned asset has a fixed placeholder code, and the
//! `thumbs` summary counts reconcile with the asset count.

#[path = "fixtures/wp43/env.rs"]
mod env;
#[path = "fixtures/wp43/synth.rs"]
mod synth;

use asset_catalog::preview::{PreviewService, ThumbsRequest};
use asset_catalog::update::apply::{self, ApplyRequest};
use asset_catalog::update::report::ReportKind;
use asset_catalog::update::stage::{
    self, ReleaseInput, StageEnv, StageOutcome, StageRequest, STAGED_REPORT,
};
use asset_core::clock::FixedClock;
use asset_core::id::IdMinter;
use env::Env;

#[test]
fn a_tombstoned_asset_has_the_fixed_code_tombstoned() {
    let e = Env::new();
    e.add_pack(
        "pk",
        &[
            ("Art/a.png", synth::swatch(1)),
            ("Art/b.png", synth::swatch(2)),
        ],
    );
    let r = e.reader();
    let id = e.id_of(&r, "pk", "b");
    drop(r);
    // Release 2.0.0 no longer has b.png.
    std::fs::remove_file(e.pack_dir("pk").join("Art/b.png")).unwrap();
    let clock = FixedClock("2026-01-02T00:00:00Z".into());
    let mut minter = IdMinter::seeded(7);
    let StageOutcome::Staged(staged) = stage::stage_update(
        &e.cfg,
        StageRequest {
            pack: "pk".parse().unwrap(),
            version: "2.0.0".parse().unwrap(),
            seq: None,
            input: ReleaseInput::Folder {
                dir: e.pack_dir("pk"),
                budget: None,
                rescan: false,
            },
        },
        StageEnv {
            clock: &clock,
            minter: &mut minter,
        },
    )
    .unwrap() else {
        panic!("incomplete")
    };
    let accept: Vec<_> = staged
        .report
        .attention
        .iter()
        .filter(|a| a.blocking)
        .filter_map(|a| a.subpack.as_deref())
        .map(|s| s.parse().unwrap())
        .collect();
    apply::apply(
        &e.cfg,
        &ApplyRequest {
            pack: "pk".parse().unwrap(),
            report: staged.dir.join(STAGED_REPORT),
            accept_tombstones: accept,
            relink: false,
            kind: ReportKind::Update,
        },
    )
    .unwrap();

    let r = e.reader();
    let svc = PreviewService::new(&e.cfg).unwrap();
    let t = svc.thumb(&r, &id, 128).unwrap();
    assert!(t.placeholder);
    assert_eq!(t.problem.as_deref(), Some("tombstoned"));
}

#[test]
fn thumbs_counts_are_per_asset_and_reconcile() {
    let e = Env::new();
    e.add_pack(
        "pk",
        &[
            ("Art/a.png", synth::swatch(1)),
            ("Art/b.png", synth::swatch(2)),
            ("Art/c.png", synth::swatch(3)),
        ],
    );
    let r = e.reader();
    let svc = PreviewService::new(&e.cfg).unwrap();
    let req = ThumbsRequest {
        sizes: vec![128, 256],
        threads: 1,
        ..Default::default()
    };
    let a = svc.warm(&r, &req, &|_| {}).unwrap();
    assert_eq!(a.assets, 3);
    assert_eq!(
        a.rendered + a.cached + a.placeholders + a.failed,
        a.assets,
        "{a:?}"
    );
    assert_eq!((a.rendered, a.cached), (3, 0));
    let b = svc.warm(&r, &req, &|_| {}).unwrap();
    assert_eq!((b.rendered, b.cached, b.assets), (0, 3, 3), "{b:?}");
}
