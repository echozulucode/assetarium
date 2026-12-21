//! WP-61 acceptance: app commands over a fixture catalog built with `pack add` (contract v5
//! §19.5.4, §19.5.7, §19.5.8). WP-43 functions are replaced by the fakes in `common.rs`.

#[path = "fixtures/wp61/common.rs"]
mod common;

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use asset_catalog::analysis::Progress;
use asset_catalog::reader::CatalogReader;
use asset_core::search::catalog::Filters;
use assetarium_app::commands::{self, Hooks, COMMANDS, WINDOW_ONLY};
use assetarium_app::dto::*;
use assetarium_app::jobs::JobCtx;
use assetarium_app::AppEvent;
use common::*;

fn core_of(fx: &Fx) -> Arc<assetarium_app::AppCore> {
    fx.start(fx.hooks(Arc::new(FakeThumbs::default())), Arc::new(Quiet))
}

#[test]
fn start_without_catalog_is_setup_mode() {
    let fx = Fx::new();
    // Same data folder, no catalog flag, no environment, no config.toml.
    let core = commands::start_with(
        assetarium_app::StartOptions::default(),
        Arc::new(Quiet),
        fx.hooks(Arc::new(FakeThumbs::default())),
    )
    .unwrap();
    let st = commands::get_app_state(&core).unwrap();
    assert!(st.setup_needed);
    assert!(st.catalog.is_none());
    assert_eq!(st.setup_problem, None);
    assert_eq!(st.jobs.len(), 2);
    assert!(st.jobs.iter().all(|j| j.state == "idle"));
    // Commands that need a catalog say so.
    assert_eq!(
        kind(commands::get_asset_view(&core, "ast_00000000")),
        "no_catalog"
    );
    assert_eq!(
        kind(commands::search(&core, &SearchQuery::default())),
        "no_catalog"
    );
    assert!(!fx.data.join("config.toml").exists());

    let st = commands::set_catalog(&core, fx.catalog().to_str().unwrap()).unwrap();
    assert!(!st.setup_needed);
    let cat = st.catalog.expect("catalog info");
    assert_eq!(cat.packs.len(), 1);
    assert_eq!(cat.packs[0].pack, PACK);
    assert!(cat.assets >= 11, "{}", cat.assets);
    assert_eq!(
        Path::new(&cat.path).canonicalize().unwrap(),
        fx.catalog().canonicalize().unwrap()
    );
    let text = std::fs::read_to_string(fx.data.join("config.toml")).unwrap();
    assert!(text.contains("assetarium = 1"), "{text}");
    assert!(text.contains("catalog = "), "{text}");

    // A second start reads config.toml: the catalog opens without flags.
    core.shutdown();
    let core = commands::start_with(
        assetarium_app::StartOptions::default(),
        Arc::new(Quiet),
        fx.hooks(Arc::new(FakeThumbs::default())),
    )
    .unwrap();
    assert!(!commands::get_app_state(&core).unwrap().setup_needed);

    // A broken catalog path is setup mode with the reason, never a failed start.
    let core = commands::start_with(
        assetarium_app::StartOptions {
            flags: asset_catalog::config::Flags {
                catalog: Some(fx.root.join("does-not-exist")),
                ..Default::default()
            },
            ..Default::default()
        },
        Arc::new(Quiet),
        fx.hooks(Arc::new(FakeThumbs::default())),
    )
    .unwrap();
    let st = commands::get_app_state(&core).unwrap();
    assert!(st.setup_needed);
    assert!(st.setup_problem.is_some());
}

#[test]
fn set_catalog_refuses_pack_root() {
    let fx = Fx::new();
    let core = core_of(&fx);
    let inside = fx.v1.join(SUB);
    assert_eq!(
        kind(commands::set_catalog(&core, inside.to_str().unwrap())),
        "denied"
    );
    assert_eq!(
        kind(commands::set_catalog(&core, fx.v1.to_str().unwrap())),
        "denied"
    );
    // Not a catalog and not empty; a missing folder; an empty string.
    let other = fx.root.join("other");
    std::fs::create_dir_all(other.join("x")).unwrap();
    assert_eq!(
        kind(commands::set_catalog(&core, other.to_str().unwrap())),
        "invalid"
    );
    assert_eq!(
        kind(commands::set_catalog(
            &core,
            fx.root.join("nope").to_str().unwrap()
        )),
        "not_found"
    );
    assert_eq!(kind(commands::set_catalog(&core, "  ")), "invalid");
    // Nothing was written and the open catalog is unchanged.
    assert!(!fx.data.join("config.toml").exists());
    assert!(!commands::get_app_state(&core).unwrap().setup_needed);
    // An empty folder is a new catalog.
    let fresh = fx.root.join("fresh");
    std::fs::create_dir_all(&fresh).unwrap();
    let st = commands::set_catalog(&core, fresh.to_str().unwrap()).unwrap();
    assert_eq!(st.catalog.unwrap().assets, 0);
}

#[test]
fn search_rows_encoding() {
    let fx = Fx::new();
    let core = core_of(&fx);
    let reader = CatalogReader::open(&fx.cfg).unwrap();
    let snap = reader.snapshot();
    // The app leaves out the machine's hidden formats (the default list since §19.26.1 includes
    // `txt`, which the fixture has).
    let hidden: Vec<String> = asset_catalog::config::DEFAULT_HIDDEN_FORMATS
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
    let plain = Filters {
        exclude_formats: hidden.clone(),
        ..Default::default()
    };
    for (q, f, spec) in [
        ("", plain.clone(), FilterSpec::default()),
        ("chest", plain.clone(), FilterSpec::default()),
        (
            "",
            Filters {
                formats: vec!["fbx".into()],
                exclude_formats: hidden.clone(),
                ..Default::default()
            },
            FilterSpec {
                formats: vec!["fbx".into()],
                ..Default::default()
            },
        ),
    ] {
        let bytes = commands::search(
            &core,
            &SearchQuery {
                query: q.into(),
                filters: spec,
            },
        )
        .unwrap();
        let (g, rows) = decode(&bytes);
        let want = snap.ranked_rows(q, &f).unwrap();
        assert_eq!(g, want.generation, "{q}");
        assert_eq!(rows, want.rows, "{q}");
        assert!(!rows.is_empty(), "{q}");
    }
    // The header: magic, count, generation.
    let bytes = commands::search(&core, &SearchQuery::default()).unwrap();
    assert_eq!(&bytes[..4], SEARCH_MAGIC);
    assert_eq!(
        u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize,
        (bytes.len() - 16) / 4
    );
    // Bad regex and bad status are `invalid`.
    let bad = SearchQuery {
        query: "re:(".into(),
        ..Default::default()
    };
    assert_eq!(kind(commands::search(&core, &bad)), "invalid");
    let bad = SearchQuery {
        query: String::new(),
        filters: FilterSpec {
            status: Some("gone".into()),
            ..Default::default()
        },
    };
    assert_eq!(kind(commands::search(&core, &bad)), "invalid");
    // Facet counts agree with the result size.
    let fc = commands::facet_counts(&core, &SearchQuery::default()).unwrap();
    assert_eq!(
        fc.total as usize,
        decode(&commands::search(&core, &SearchQuery::default()).unwrap())
            .1
            .len()
    );
    assert!(fc.groups.iter().any(|g| g.name == "format"));
    assert!(
        fc.groups.iter().all(|g| g.name != "tileSize"),
        "core names (§19.13)"
    );
}

#[test]
fn cards_stale_generation() {
    let fx = Fx::new();
    let rec = Arc::new(Recorder::default());
    let core = fx.start(fx.hooks(Arc::new(FakeThumbs::default())), rec.clone());
    let (g1, cards) = all_cards(&core);
    let rows: Vec<u32> = cards.iter().map(|c| c.row).collect();
    let chest = cards.iter().find(|c| c.name.contains("chest")).unwrap();
    assert_eq!(chest.formats, vec!["gltf", "obj"]);
    assert_eq!(chest.status, "active");
    assert!(chest.tags.len() <= 6);
    assert_eq!(chest.thumb_version, "", "no thumbnail served yet");
    // Out-of-range rows are skipped, not an error.
    let r = commands::get_cards(&core, g1, &[u32::MAX], None).unwrap();
    assert!(r.cards.is_empty());
    // With a query, the match field is filled.
    let (g, rows_q) = decode(
        &commands::search(
            &core,
            &SearchQuery {
                query: "chest".into(),
                ..Default::default()
            },
        )
        .unwrap(),
    );
    let c = commands::get_cards(&core, g, &rows_q, Some("chest")).unwrap();
    assert!(c.cards.iter().all(|c| c.match_field.is_some()));

    assert!(!core.refresh_now().unwrap(), "nothing changed yet");
    fx.update_without_barrel();
    assert!(core.refresh_now().unwrap(), "the generation moved");
    assert_eq!(kind(commands::get_cards(&core, g1, &rows, None)), "stale");
    let g2 = match rec.events.lock().last().map(|e| e.1.clone()) {
        Some(AppEvent::CatalogChanged { generation }) => generation,
        other => panic!("expected CatalogChanged, got {other:?}"),
    };
    assert!(g2 > g1);
    let (g, cards) = all_cards(&core);
    assert_eq!(g, g2);
    let barrel = cards.iter().find(|c| c.name.contains("barrel")).unwrap();
    assert_eq!(barrel.status, "tombstoned");
}

#[test]
fn asset_view_viewer_source() {
    let fx = Fx::new();
    let core = core_of(&fx);

    let chest = commands::get_asset_view(&core, &card(&core, "chest").id).unwrap();
    assert!(chest.available);
    assert_eq!(chest.formats, vec!["gltf", "obj"]);
    let v = &chest.viewer;
    assert_eq!(v.kind, "model");
    assert_eq!(v.format.as_deref(), Some("gltf"));
    let main = v.main.as_ref().unwrap();
    assert_eq!(main.rel, format!("{SUB}/gltf/chest.gltf"));
    assert_eq!(
        main.pack_path,
        "dungeon/Dungeon%20Pack%201.0/gltf/chest.gltf"
    );
    assert!(main.size > 0);
    let comp: Vec<&str> = v.files.iter().map(|f| f.pack_path.as_str()).collect();
    assert!(
        comp.contains(&"dungeon/Dungeon%20Pack%201.0/gltf/chest.bin"),
        "{comp:?}"
    );
    assert!(
        comp.contains(&"dungeon/Dungeon%20Pack%201.0/gltf/chest_tex.png"),
        "{comp:?}"
    );
    assert_eq!(v.rig.as_deref(), Some("rig:abc123"));
    assert_eq!(v.clips, vec!["Open_Lid"]);
    assert!(v.problem.is_none());
    // Facts reach the UI in camelCase (§19.11), values untouched.
    let facts = &chest.analysis.as_ref().unwrap().reps[0].facts;
    assert_eq!(facts["facts"]["clips"][0]["durationS"], 1.5);
    assert_eq!(facts["facts"]["morphTargets"], 0);
    assert!(facts["facts"].get("morph_targets").is_none());
    assert!(chest.detail.analysis.is_none(), "analysis is carried once");
    // The packPath is served by the pack protocol.
    let r = assetarium_app::protocol::serve_pack(
        &core,
        "http://tauri.localhost",
        http::Request::get(format!("http://pack.localhost/{}", main.pack_path))
            .body(vec![])
            .unwrap(),
    );
    assert_eq!(r.status(), 200);

    let torch = commands::get_asset_view(&core, &card(&core, "torch").id).unwrap();
    assert_eq!(torch.viewer.kind, "model");
    assert_eq!(torch.viewer.format.as_deref(), Some("fbx"));
    assert!(torch.viewer.main.unwrap().rel.ends_with("torch.fbx"));
    assert!(torch.analysis.is_none());

    let tiles = commands::get_asset_view(&core, &card(&core, "tiles").id).unwrap();
    let v = &tiles.viewer;
    assert_eq!(v.kind, "sheet");
    assert_eq!(v.format.as_deref(), Some("png"));
    assert_eq!((v.width, v.height), (Some(64), Some(32)));
    let g = v.grid.as_ref().unwrap();
    assert_eq!((g.tile_w, g.tile_h, g.cols, g.rows), (16, 16, 4, 2));
    assert_eq!(g.method, "name");

    fx.update_without_barrel();
    core.refresh_now().unwrap();
    let barrel = commands::get_asset_view(&core, &card(&core, "barrel").id).unwrap();
    assert!(!barrel.available);
    assert_eq!(barrel.viewer.kind, "none");
    assert!(barrel.viewer.main.is_none());
    assert!(barrel.viewer.problem.unwrap().contains("tombstoned"));

    assert_eq!(
        kind(commands::get_asset_view(&core, "ast_zzzzzzzz")),
        "not_found"
    );
    assert_eq!(
        kind(commands::get_asset_view(&core, "not an id")),
        "invalid"
    );
}

#[test]
fn copy_paths_display_form() {
    let fx = Fx::new();
    let core = core_of(&fx);
    let chest = card(&core, "chest").id;
    let torch = card(&core, "torch").id;

    let text = commands::copy_paths(&core, std::slice::from_ref(&chest), None).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert!(lines[0].ends_with("chest.gltf"), "{lines:?}");
    assert_eq!(lines.len(), 3, "{lines:?}");
    for l in &lines {
        assert!(Path::new(l).is_absolute(), "{l}");
        assert!(!l.starts_with(r"\\?\"), "{l}");
        assert!(Path::new(l).exists(), "{l}");
        assert!(
            Path::new(l).canonicalize().unwrap().starts_with(&fx.v1),
            "{l}"
        );
    }
    let text = commands::copy_paths(&core, std::slice::from_ref(&chest), Some("obj")).unwrap();
    assert!(text.lines().next().unwrap().ends_with("chest.obj"));
    // Preferred format missing (torch has only FBX): §10's order picks fbx.
    let text = commands::copy_paths(&core, &[chest.clone(), torch.clone()], None).unwrap();
    assert!(text.lines().any(|l| l.ends_with("torch.fbx")), "{text}");
    // Settings change the default.
    commands::update_settings(&core, &serde_json::json!({"preferredFormat": "obj"})).unwrap();
    let text = commands::copy_paths(&core, std::slice::from_ref(&chest), None).unwrap();
    assert!(text.lines().next().unwrap().ends_with("chest.obj"));
    // Drag-out gets the same files as paths.
    let files = commands::drag_files(&core, std::slice::from_ref(&chest), Some("gltf")).unwrap();
    assert!(files[0].ends_with(format!("{SUB}/gltf/chest.gltf")));
    assert_eq!(files.len(), 3);
    // Asked for a format the asset lacks; nothing given.
    assert_eq!(
        kind(commands::copy_paths(
            &core,
            std::slice::from_ref(&chest),
            Some("glb")
        )),
        "not_found"
    );
    assert_eq!(kind(commands::copy_paths(&core, &[], None)), "invalid");
}

#[test]
fn import_into_registered_project_only() {
    let fx = Fx::new();
    let core = core_of(&fx);
    let chest = card(&core, "chest").id;
    let proj = fx.root.join("proj/game");
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::write(proj.join("project.godot"), "config_version=5\n").unwrap();
    asset_catalog::project::toml::create(&proj.join("assets.toml"), "godot4").unwrap();
    let items = vec![ImportItemDto {
        id: chest.clone(),
        format: Some("gltf".into()),
        dest: None,
    }];
    assert_eq!(
        kind(commands::import_into_project(
            &core,
            proj.to_str().unwrap(),
            &items
        )),
        "denied"
    );
    assert!(!proj.join(".gitignore").exists(), "nothing written");
    assert!(commands::list_projects(&core).unwrap().is_empty());

    asset_catalog::update::impact::add(&fx.cfg, &proj).unwrap();
    let projects = commands::list_projects(&core).unwrap();
    assert_eq!(projects.len(), 1);
    assert!(projects[0].exists);
    assert_eq!(projects[0].engine.as_deref(), Some("godot4"));

    let r = commands::import_into_project(&core, proj.to_str().unwrap(), &items).unwrap();
    assert_eq!(r.written.len(), 3, "{r:?}");
    assert!(r.lock_updated);
    for w in &r.written {
        assert!(proj.join(&w.dest).is_file(), "{}", w.dest);
        assert!(w.dest.starts_with("assets/vendor/"), "{}", w.dest);
    }
    let gi = std::fs::read_to_string(proj.join(".gitignore")).unwrap();
    assert!(
        gi.contains(asset_catalog::project::gitignore::BEGIN),
        "{gi}"
    );
    assert!(gi.contains(asset_catalog::project::gitignore::END), "{gi}");
    let toml = std::fs::read_to_string(proj.join("assets.toml")).unwrap();
    assert!(toml.contains(&chest), "{toml}");
    // A subfolder of a registered project is not the project.
    assert_eq!(
        kind(commands::import_into_project(
            &core,
            proj.join("assets").to_str().unwrap(),
            &items
        )),
        "denied"
    );
    assert_eq!(
        kind(commands::import_into_project(
            &core,
            proj.to_str().unwrap(),
            &[]
        )),
        "invalid"
    );
}

/// A runner that "analyzes" `files` fake files of 20 ms each, checking cancel between files.
/// On its first run it also adds a second pack, so the index generation moves.
fn fake_runner(fx: &Fx, files: Arc<AtomicU64>) -> assetarium_app::jobs::JobRunner {
    let cfg = fx.cfg.clone();
    let src = fx.root.join("src/extra");
    common::write_files(&src, &[("Extra/x.gltf".into(), b"{}".to_vec())]);
    let added = Arc::new(std::sync::atomic::AtomicBool::new(false));
    Arc::new(move |job: &str, ctx: &JobCtx| {
        let n = files.load(Ordering::Relaxed);
        if !added.swap(true, Ordering::Relaxed) {
            common::add_pack(&cfg, "extra", &src, "1.0.0", 3);
        }
        for i in 0..n {
            if ctx.canceled() {
                return Ok(Some(format!("stopped after {i}")));
            }
            std::thread::sleep(Duration::from_millis(20));
            ctx.progress(&Progress {
                job: job.to_owned(),
                stage: "analyze".into(),
                pack: Some(PACK.into()),
                done: i + 1,
                total: n,
            });
        }
        Ok(Some(format!("{n} analyzed")))
    })
}

fn wait_end(core: &assetarium_app::AppCore, job: &str) -> JobStatus {
    let t = Instant::now();
    loop {
        let st = commands::get_app_state(core).unwrap();
        let j = st.jobs.into_iter().find(|j| j.job == job).unwrap();
        if j.state != "running" {
            return j;
        }
        assert!(t.elapsed() < Duration::from_secs(10), "job did not end");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn jobs_progress_and_cancel() {
    let fx = Fx::new();
    let rec = Arc::new(Recorder::default());
    let files = Arc::new(AtomicU64::new(50));
    let hooks = Hooks {
        job_runner: Some(fake_runner(&fx, files.clone())),
        ..fx.hooks(Arc::new(FakeThumbs::default()))
    };
    let core = fx.start(hooks, rec.clone());
    let g0 = commands::get_app_state(&core)
        .unwrap()
        .catalog
        .unwrap()
        .generation;

    let t0 = Instant::now();
    let st = commands::start_job(&core, "analyze").unwrap();
    assert_eq!(st.state, "running");
    // A second start while running returns the running status, no second job.
    assert_eq!(
        commands::start_job(&core, "analyze").unwrap().state,
        "running"
    );
    let end = wait_end(&core, "analyze");
    let elapsed = t0.elapsed().as_secs_f64();
    assert_eq!(end.state, "done", "{end:?}");
    assert_eq!((end.done, end.total), (50, 50));

    let events = rec.events.lock().clone();
    let running: Vec<Instant> = events
        .iter()
        .filter_map(|(t, e)| match e {
            AppEvent::JobProgress(s) if s.state == "running" => Some(*t),
            _ => None,
        })
        .collect();
    assert!(running.len() >= 2, "{}", running.len());
    assert!(
        running.len() as f64 <= 4.0 * elapsed + 1.0,
        "{} events in {elapsed:.2}s",
        running.len()
    );
    for w in running.windows(2) {
        assert!(
            w[1] - w[0] >= Duration::from_millis(240),
            "events too close"
        );
    }
    let last_job = events
        .iter()
        .rposition(|(_, e)| matches!(e, AppEvent::JobProgress(s) if s.state == "done"))
        .expect("terminal event");
    let changed = events
        .iter()
        .position(|(_, e)| matches!(e, AppEvent::CatalogChanged { generation } if *generation > g0))
        .expect("CatalogChanged after the job");
    assert!(
        changed < last_job,
        "index refreshed before the terminal event"
    );
    assert_eq!(
        commands::get_app_state(&core)
            .unwrap()
            .catalog
            .unwrap()
            .packs
            .len(),
        2
    );

    // Cancel between files.
    files.store(500, Ordering::Relaxed);
    commands::start_job(&core, "analyze").unwrap();
    std::thread::sleep(Duration::from_millis(150));
    let c = commands::cancel_job(&core, "analyze").unwrap();
    assert_eq!(c.state, "running", "cancel is a request");
    let end = wait_end(&core, "analyze");
    assert_eq!(end.state, "canceled", "{end:?}");
    assert!(end.done < 500 && end.done > 0, "{end:?}");
    // The other job is independent; unknown jobs are refused.
    assert_eq!(commands::cancel_job(&core, "thumbs").unwrap().state, "idle");
    assert_eq!(kind(commands::start_job(&core, "render")), "invalid");
    core.shutdown();
}

#[test]
fn dispatch_matches_tauri_names() {
    let lib = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../src-tauri/src/lib.rs");
    let text = std::fs::read_to_string(&lib).unwrap();
    let start = text
        .find("generate_handler![")
        .expect("generate_handler! list");
    let list = &text[start..start + text[start..].find(']').unwrap()];
    let names: Vec<&str> = list
        .split("commands::")
        .skip(1)
        .map(|s| {
            s.split(|c: char| !(c.is_alphanumeric() || c == '_'))
                .next()
                .unwrap()
        })
        .collect();
    assert_eq!(names.len(), COMMANDS.len() + WINDOW_ONLY.len(), "{names:?}");
    for n in &names {
        assert!(
            COMMANDS.contains(n) || WINDOW_ONLY.contains(n),
            "{n} is neither dispatched nor window-only"
        );
    }
    for n in COMMANDS.iter().chain(WINDOW_ONLY.iter()) {
        assert!(names.contains(n), "{n} is not registered with Tauri");
    }

    // Every name reaches its command through `dispatch` (setup mode: no side effects).
    let fx = Fx::new();
    let core = commands::start_with(
        assetarium_app::StartOptions::default(),
        Arc::new(Quiet),
        fx.hooks(Arc::new(FakeThumbs::default())),
    )
    .unwrap();
    for n in COMMANDS {
        if let Err(e) = commands::dispatch(&core, n, &serde_json::json!({})) {
            assert!(
                !(e.kind == "not_found" && e.message.contains("unknown command")),
                "{n}: {e}"
            );
        }
    }
    for n in WINDOW_ONLY {
        let e = commands::dispatch(&core, n, &serde_json::Value::Null)
            .err()
            .unwrap();
        assert_eq!(e.kind, "unsupported", "{n}");
    }
    let e = commands::dispatch(&core, "rm_rf", &serde_json::json!({}))
        .err()
        .unwrap();
    assert_eq!(e.kind, "not_found");
    let e = commands::dispatch(&core, "get_app_state", &serde_json::json!([1]))
        .err()
        .unwrap();
    assert_eq!(e.kind, "invalid");
}

/// The real jobs over WP-43 (no fakes): `analyze` fills the cache and moves the generation,
/// `get_asset_view` then carries real facts in camelCase; `thumbs` warms the cache.
#[test]
fn jobs_real_analyze_and_thumbs() {
    let fx = Fx::new();
    let rec = Arc::new(Recorder::default());
    let core = fx.start(
        Hooks {
            thumbs: None,
            analysis: None,
            ..fx.hooks(Arc::new(FakeThumbs::default()))
        },
        rec.clone(),
    );
    let tiles = card(&core, "tiles").id;
    assert!(
        commands::get_asset_view(&core, &tiles)
            .unwrap()
            .analysis
            .is_none_or(|a| a.reps.iter().all(|r| r.status == "missing")),
        "not analyzed yet"
    );
    let g0 = commands::get_app_state(&core)
        .unwrap()
        .catalog
        .unwrap()
        .generation;
    commands::start_job(&core, "analyze").unwrap();
    let end = wait_end(&core, "analyze");
    assert_eq!(end.state, "done", "{end:?}");
    assert!(rec
        .events
        .lock()
        .iter()
        .any(|(_, e)| matches!(e, AppEvent::CatalogChanged { generation } if *generation > g0)));
    let pending = asset_catalog::analysis::pending(&fx.cfg).unwrap();
    assert_eq!(pending.values().sum::<u64>(), 0, "{pending:?}");

    let view = commands::get_asset_view(&core, &tiles).unwrap();
    let a = view.analysis.expect("analysis");
    assert_eq!(a.reps[0].status, "ok");
    let f = &a.reps[0].facts["facts"];
    assert!(
        f.get("hasAlpha").is_some() && f.get("has_alpha").is_none(),
        "{f}"
    );
    assert_eq!((view.viewer.width, view.viewer.height), (Some(1), Some(1)));

    commands::start_job(&core, "thumbs").unwrap();
    let end = wait_end(&core, "thumbs");
    assert_eq!(end.state, "done", "{end:?}");
    core.shutdown();
}

/// `compatible_clips` over real analysis: the animation that shares the hero's skeleton is
/// offered with its clip; an unrigged asset gets none.
#[test]
fn compatible_clips_by_rig() {
    let fx = Fx::new();
    let core = fx.start(
        Hooks {
            thumbs: None,
            analysis: None,
            ..fx.hooks(Arc::new(FakeThumbs::default()))
        },
        Arc::new(Quiet),
    );
    let (_, cards) = all_cards(&core);
    let id_of = |n: &str| cards.iter().find(|c| c.name == n).unwrap().id.clone();
    let (hero, anim) = (id_of("hero"), id_of("hero_anim"));
    assert!(
        commands::compatible_clips(&core, &hero).unwrap().is_empty(),
        "not analyzed yet"
    );
    commands::start_job(&core, "analyze").unwrap();
    assert_eq!(wait_end(&core, "analyze").state, "done");
    let view = commands::get_asset_view(&core, &hero).unwrap();
    assert!(view.viewer.rig.is_some(), "{:?}", view.analysis);
    let clips = commands::compatible_clips(&core, &hero).unwrap();
    let names: Vec<&str> = clips.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, vec!["hero_anim"], "{clips:?}");
    assert_eq!(clips[0].clips, vec!["Wave"]);
    assert_eq!(clips[0].format, "gltf");
    assert!(clips[0]
        .main
        .pack_path
        .ends_with("Animations/hero_anim.gltf"));
    // The animation's own skeleton offers the hero, which has no clip: nothing.
    assert!(commands::compatible_clips(&core, &anim).unwrap().is_empty());
    let chest = card(&core, "chest").id;
    assert!(commands::compatible_clips(&core, &chest)
        .unwrap()
        .is_empty());
}
