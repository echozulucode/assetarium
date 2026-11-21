//! WP-74C (FE-7 L7): `analyze_step` with no worker thread fails instead of returning without
//! progress (a caller looping until the job is complete would spin). Its own test binary: the
//! spawn hook is process-wide.

#[path = "fixtures/wp43/env.rs"]
mod env;
#[path = "fixtures/wp43/synth.rs"]
mod synth;

use std::time::Duration;

use asset_catalog::analysis::{
    analyze_finish, analyze_plan, analyze_step, set_fail_worker_spawns, AnalyzeRequest,
};
use env::Env;

#[test]
fn analyze_step_without_workers_errors() {
    let e = Env::new();
    e.add_pack(
        "pk",
        &[
            ("Art/a.png", synth::swatch(1)),
            ("Art/b.png", synth::swatch(2)),
        ],
    );
    let mut job = analyze_plan(
        &e.cfg,
        &AnalyzeRequest {
            packs: vec![],
            budget: None,
            threads: 2,
            force: false,
            limits: Default::default(),
        },
    )
    .unwrap();
    set_fail_worker_spawns(true);
    let step = analyze_step(&e.cfg, &mut job, Some(Duration::from_secs(5)), &|_| {});
    set_fail_worker_spawns(false);
    let err = step.expect_err("no worker: an error, not an empty step");
    assert!(err.to_string().contains("worker"), "{err}");
    assert_eq!(job.done(), 0);
    // With workers again the job completes.
    while !job.complete() {
        analyze_step(&e.cfg, &mut job, Some(Duration::from_secs(5)), &|_| {}).unwrap();
    }
    assert!(analyze_finish(&e.cfg, job).complete);
}
