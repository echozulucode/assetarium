//! WP-71C in the app (contract v5 §19.24): licence detection in the three preflights,
//! `get_pack_license` / `set_pack_license`, `AddPackRequest.licenseFile`, the rig relation in the
//! detail view, `list_related` mode `rig` and `compatible_clips`, and an analysis job that is
//! canceled still syncing the index once.

#[path = "fixtures/wp61/common.rs"]
mod common;
#[path = "../../asset-catalog/tests/fixtures/wp71/rigs.rs"]
mod rigs;

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};

use asset_catalog::dto::{LicenseSpec, SetLicenseRequest};
use assetarium_app::commands::{self, Hooks};
use assetarium_app::dto::{AddPackRequest, JobStatus, ListingPreflightRequest};
use assetarium_app::AppCore;
use common::*;

/// The job hook and the read hook are process-wide: tests that use them run one at a time.
static HOOKS: StdMutex<()> = StdMutex::new(());

const CC0: &str = "CC0 1.0 Universal\nhttps://creativecommons.org/publicdomain/zero/1.0/\n";
const MIT: &str = "MIT License\nPermission is hereby granted, free of charge, to any person obtaining a copy.\nThe above copyright notice and this permission notice shall be included in all copies.\n";

fn wait(core: &AppCore, job: &str) -> JobStatus {
    let t = Instant::now();
    loop {
        let st = commands::get_app_state(core).unwrap();
        if let Some(j) = st.jobs.into_iter().find(|j| j.job == job) {
            if j.state != "running" {
                return j;
            }
        }
        assert!(t.elapsed() < Duration::from_secs(120), "{job} job hangs");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn real_hooks(fx: &Fx) -> Hooks {
    Hooks {
        thumbs: None,
        analysis: None,
        ..fx.hooks(Arc::new(FakeThumbs::default()))
    }
}

#[test]
fn preflights_carry_license() {
    let fx = Fx::new();
    let core = fx.start(fx.hooks(Arc::new(FakeThumbs::default())), Arc::new(Quiet));

    // Add pack: the folder's licence file and the id it suggests; nothing is recorded.
    let dir = fx.root.join("src/newpack");
    write_files(
        &dir,
        &[
            ("License.txt".into(), CC0.as_bytes().to_vec()),
            ("Art/a.png".into(), png("a")),
        ],
    );
    let pf = commands::preflight_pack(&core, dir.to_str().unwrap()).unwrap();
    let l = pf.license.expect("license detection");
    assert_eq!(l.suggested.as_deref(), Some("CC0-1.0"));
    assert_eq!(l.suggested_file.as_deref(), Some("License.txt"));
    assert!(!l.ambiguous);

    // Update: a suggestion that differs from the recorded id (CC0-1.0) is a non-blocking note.
    let v2 = fx.root.join("src/v2");
    write_files(&v2, &files());
    std::fs::write(v2.join("License.txt"), MIT).unwrap();
    let up = commands::preflight_update(&core, PACK, v2.to_str().unwrap()).unwrap();
    assert_eq!(
        up.license.as_ref().unwrap().suggested.as_deref(),
        Some("MIT")
    );
    let n = up
        .notes
        .iter()
        .find(|n| n.code == "license_changed")
        .expect("license_changed note");
    assert!(!n.blocking);
    assert!(!up.blocked);
    // The same id: no note.
    std::fs::write(v2.join("License.txt"), CC0).unwrap();
    let up = commands::preflight_update(&core, PACK, v2.to_str().unwrap()).unwrap();
    assert!(up.notes.iter().all(|n| n.code != "license_changed"));
    assert_eq!(up.license.unwrap().suggested.as_deref(), Some("CC0-1.0"));

    // Listing: names only, never a suggestion.
    let listing = fx.root.join("list.ndjson");
    let line =
        |p: &str| serde_json::json!({"path": p, "size": 3, "sha256": "cd".repeat(32)}).to_string();
    std::fs::write(
        &listing,
        [
            line("License.txt"),
            line("Docs/Asset License.pdf"),
            line("Art/a.png"),
        ]
        .join("\n")
            + "\n",
    )
    .unwrap();
    let lp = commands::preflight_listing(
        &core,
        &ListingPreflightRequest {
            file: listing.to_string_lossy().into_owned(),
            format: "hashlist".into(),
            refs_from: None,
            ignore: vec![],
        },
    )
    .unwrap();
    let l = lp.license.expect("listing license");
    let got: Vec<(&str, &str)> = l
        .candidates
        .iter()
        .map(|c| (c.path.as_str(), c.kind.as_str()))
        .collect();
    assert_eq!(
        got,
        vec![
            ("License.txt", "license"),
            ("Docs/Asset License.pdf", "pdf")
        ]
    );
    assert!(l.suggested.is_none() && l.candidates.iter().all(|c| c.suggested.is_none()));
}

#[test]
fn pack_license_commands() {
    let fx = Fx::new();
    let core = fx.start(fx.hooks(Arc::new(FakeThumbs::default())), Arc::new(Quiet));
    let rep = commands::get_pack_license(&core, PACK).unwrap();
    assert_eq!(rep.current.as_ref().unwrap().id, "CC0-1.0");
    let det = rep.detection.expect("the root is available");
    assert_eq!(det.candidates[0].path, "License.txt");
    assert!(
        det.suggested.is_none(),
        "the fixture's text is no known licence"
    );

    let req = SetLicenseRequest {
        pack: PACK.into(),
        license: Some(LicenseSpec {
            id: "LicenseRef-Dungeon".into(),
            file: Some("License.txt".into()),
            commit_to_repo: None,
        }),
    };
    let r = commands::set_pack_license(&core, &req).unwrap();
    assert!(r.changed);
    assert!(r.warnings.iter().any(|w| w.contains("uncommitted")));
    // The index (and the packs list) follow at once.
    let packs = commands::list_packs(&core).unwrap();
    let p = packs.iter().find(|p| p.pack == PACK).unwrap();
    assert_eq!(p.license.as_deref(), Some("LicenseRef-Dungeon"));
    // Through dispatch, as the bridge calls it.
    let v = match commands::dispatch(
        &core,
        "get_pack_license",
        &serde_json::json!({"pack": PACK}),
    )
    .unwrap()
    {
        commands::Reply::Json(v) => v,
        commands::Reply::Bytes(..) => panic!("json expected"),
    };
    assert_eq!(v["current"]["file"], "License.txt");
    assert_eq!(v["current"]["commitToRepo"], "forbidden");
    let cleared = commands::dispatch(
        &core,
        "set_pack_license",
        &serde_json::json!({"req": {"pack": PACK}}),
    )
    .unwrap();
    let commands::Reply::Json(cleared) = cleared else {
        panic!("json expected")
    };
    assert_eq!(cleared["changed"], true);
    assert!(cleared.get("after").is_none());
    // Errors keep their kinds.
    let bad = SetLicenseRequest {
        pack: PACK.into(),
        license: Some(LicenseSpec {
            id: "not an id".into(),
            file: None,
            commit_to_repo: None,
        }),
    };
    assert_eq!(kind(commands::set_pack_license(&core, &bad)), "invalid");
    let ghost = SetLicenseRequest {
        pack: "ghost".into(),
        license: None,
    };
    assert_eq!(kind(commands::set_pack_license(&core, &ghost)), "not_found");
    assert_eq!(
        kind(commands::get_pack_license(&core, "ghost")),
        "not_found"
    );
    assert!(commands::WRITE_COMMANDS.contains(&"set_pack_license"));
    assert!(!commands::WRITE_COMMANDS.contains(&"get_pack_license"));
}

fn add_req(dir: &Path, license: Option<&str>, file: Option<&str>) -> AddPackRequest {
    AddPackRequest {
        dir: dir.to_string_lossy().into_owned(),
        pack: "extra".into(),
        version: "1.0".into(),
        title: Some("Extra".into()),
        license: license.map(str::to_owned),
        rules: None,
        sha256: false,
        ignore: vec![],
        chain: false,
        license_file: file.map(str::to_owned),
        ..Default::default()
    }
}

#[test]
fn add_pack_records_the_licence_file() {
    let fx = Fx::new();
    let core = fx.start(fx.hooks(Arc::new(FakeThumbs::default())), Arc::new(Quiet));
    let dir = fx.root.join("src/extra");
    write_files(
        &dir,
        &[
            ("Docs/LICENSE.md".into(), CC0.as_bytes().to_vec()),
            ("Art/a.png".into(), png("extra-a")),
        ],
    );
    // A file without an id, and a path that leaves the pack, are refused before the job.
    assert_eq!(
        kind(commands::add_pack(
            &core,
            &add_req(&dir, None, Some("Docs/LICENSE.md"))
        )),
        "invalid"
    );
    assert_eq!(
        kind(commands::add_pack(
            &core,
            &add_req(&dir, Some("CC0-1.0"), Some("../x.txt"))
        )),
        "invalid"
    );
    commands::add_pack(
        &core,
        &add_req(&dir, Some("CC0-1.0"), Some("Docs/LICENSE.md")),
    )
    .unwrap();
    let st = wait(&core, "pack");
    assert_eq!(st.state, "done", "{:?}", st.message);
    let rep = commands::get_pack_license(&core, "extra").unwrap();
    let cur = rep.current.unwrap();
    assert_eq!(
        (
            cur.id.as_str(),
            cur.file.as_deref(),
            cur.commit_to_repo.as_str()
        ),
        ("CC0-1.0", Some("Docs/LICENSE.md"), "forbidden")
    );
    assert_eq!(
        rep.detection.unwrap().suggested_file.as_deref(),
        Some("Docs/LICENSE.md")
    );
}

#[test]
fn rig_relation_in_the_app() {
    let _g = HOOKS.lock().unwrap_or_else(|e| e.into_inner());
    let fx = Fx::new();
    let src = fx.root.join("src/kk");
    let kk = rigs::kaykit_like();
    write_files(&src, &kk);
    add_pack(&fx.cfg, "kk", &src, "1.0.0", 31);
    let core = fx.start(real_hooks(&fx), Arc::new(Quiet));
    let (_, cards) = all_cards(&core);
    let id_of = |n: &str| cards.iter().find(|c| c.name == n).unwrap().id.clone();
    let (medium, large, anim) = (
        id_of("Mannequin_Medium"),
        id_of("Mannequin_Large"),
        id_of("Rig_Medium_General"),
    );
    assert!(commands::compatible_clips(&core, &medium)
        .unwrap()
        .is_empty());
    commands::start_job(&core, "analyze").unwrap();
    assert_eq!(wait(&core, "analyze").state, "done");

    // Detail view: the rig and its matches.
    let view = commands::get_asset_view(&core, &medium).unwrap();
    let rig = view.detail.rig.expect("rig summary");
    assert_eq!(rig.joints, 21);
    assert_eq!(rig.matches[0].relation, "compatible");
    assert_eq!(
        rig.matches[0].missing_here,
        vec!["handslot.l", "handslot.r"]
    );
    let v = serde_json::to_value(commands::get_asset_view(&core, &large).unwrap()).unwrap();
    assert_eq!(v["detail"]["rig"]["matches"][0]["relation"], "exact");
    // The one-bone root rig relates to no mannequin (only to the fixture's one-joint hero rig).
    let root = id_of("Root_Only");
    let rr = commands::get_asset_view(&core, &root)
        .unwrap()
        .detail
        .rig
        .unwrap();
    assert!(
        rr.matches
            .iter()
            .all(|m| m.relation == "exact" && m.joints == 1),
        "{rr:?}"
    );

    // Clip picker: the medium model gets the compatible animation, with the dropped joints.
    let clips = commands::compatible_clips(&core, &medium).unwrap();
    assert_eq!(clips.len(), 1, "{clips:?}");
    assert_eq!(clips[0].asset_id, anim);
    assert_eq!(clips[0].relation, "compatible");
    assert_eq!(clips[0].missing_on_model, vec!["handslot.l", "handslot.r"]);
    assert_eq!(clips[0].clips, vec!["Idle"]);
    // The large model plays it exactly.
    let clips = commands::compatible_clips(&core, &large).unwrap();
    assert_eq!(clips.len(), 1);
    assert_eq!(
        (clips[0].relation.as_str(), clips[0].missing_on_model.len()),
        ("exact", 0)
    );
    // Neither the mannequins' clip nor the snake's fits the one-bone rig.
    let names: Vec<String> = commands::compatible_clips(&core, &root)
        .unwrap()
        .into_iter()
        .map(|c| c.name)
        .collect();
    assert!(
        !names
            .iter()
            .any(|n| n == "Rig_Medium_General" || n == "Snake"),
        "{names:?}"
    );

    // list_related mode rig: exact first, then compatible, with the relation.
    let rel = commands::list_related(&core, &large, "rig", 12).unwrap();
    let got: Vec<(&str, &str)> = rel
        .related
        .iter()
        .map(|r| {
            (
                r.hit.name.as_str(),
                r.rig.as_ref().unwrap().relation.as_str(),
            )
        })
        .collect();
    assert_eq!(
        got,
        vec![
            ("Rig_Medium_General", "exact"),
            ("Mannequin_Medium", "compatible")
        ]
    );
    core.shutdown();
}

#[test]
fn a_canceled_analysis_job_still_syncs_once() {
    let _g = HOOKS.lock().unwrap_or_else(|e| e.into_inner());
    let fx = Fx::new();
    let src = fx.root.join("src/many");
    let many: Vec<(String, Vec<u8>)> = (0..200)
        .map(|i| (format!("Art/p{i:03}.png"), png(&format!("many-{i}"))))
        .collect();
    write_files(&src, &many);
    add_pack(&fx.cfg, "many", &src, "1.0.0", 41);
    let core = fx.start(
        Hooks {
            job_chunk: Some(Duration::from_millis(20)),
            ..real_hooks(&fx)
        },
        Arc::new(Quiet),
    );
    let counts: Arc<StdMutex<BTreeMap<String, u64>>> = Arc::default();
    let c = counts.clone();
    asset_catalog::analysis::set_job_hook(Some(Arc::new(move |e: &str| {
        *c.lock().unwrap().entry(e.to_owned()).or_default() += 1;
    })));
    asset_catalog::analysis::set_read_hook(Some(Arc::new(|_: &Path| {
        std::thread::sleep(Duration::from_millis(5))
    })));
    commands::start_job(&core, "analyze").unwrap();
    // Cancel once some files are done.
    let t = Instant::now();
    loop {
        let j = commands::get_app_state(&core)
            .unwrap()
            .jobs
            .into_iter()
            .find(|j| j.job == "analyze")
            .unwrap();
        if j.done > 0 || j.state != "running" {
            break;
        }
        assert!(t.elapsed() < Duration::from_secs(60));
        std::thread::sleep(Duration::from_millis(5));
    }
    commands::cancel_job(&core, "analyze").unwrap();
    let end = wait(&core, "analyze");
    asset_catalog::analysis::set_read_hook(None);
    asset_catalog::analysis::set_job_hook(None);
    assert_eq!(end.state, "canceled", "{end:?}");
    assert!(end.done > 0 && end.done < end.total, "{end:?}");
    let counts = counts.lock().unwrap().clone();
    assert_eq!(counts.get("analysis_versions"), Some(&1), "{counts:?}");
    assert_eq!(counts.get("sync_index"), Some(&1), "{counts:?}");
    // What was analyzed before the cancel stays: fewer files are pending now.
    let pending: u64 = asset_catalog::analysis::pending(&fx.cfg)
        .unwrap()
        .values()
        .sum();
    assert!(pending < end.total, "{pending} pending of {}", end.total);
    core.shutdown();
}
