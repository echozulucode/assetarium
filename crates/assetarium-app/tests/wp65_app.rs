//! WP-65: FE-6 review fixes in the app core and the dev bridge (synthetic fixtures only).
//!
//! * H1: while a job runs, the background refresh waits `JOB_REFRESH_INTERVAL`; the job's end
//!   still refreshes once (one `catalog-changed` per job on this fixture).
//! * M3: the rig lookup reads each candidate's analysis once per generation, not per selection.
//! * L10: TGA and BMFont `.fnt` get no viewer (thumbnail only).
//! * L4 / L5 / L3: the bridge refuses cross-site requests without the allowed Origin and `/api`
//!   without an Origin, gates `start_job` behind `--allow-writes`, and forwards `Range`.

#[path = "fixtures/wp61/common.rs"]
mod common;

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use asset_catalog::analysis::Progress;
use assetarium_app::bridge::{bind, BridgeOptions};
use assetarium_app::commands::{self, Hooks};
use assetarium_app::dto::JobStatus;
use assetarium_app::jobs::JobCtx;
use assetarium_app::AppEvent;
use common::*;

const ORIGIN: &str = "http://localhost:1420";

fn wait_end(core: &assetarium_app::AppCore, job: &str) -> JobStatus {
    let t = Instant::now();
    loop {
        let st = commands::get_app_state(core).unwrap();
        let j = st.jobs.into_iter().find(|j| j.job == job).unwrap();
        if j.state != "running" {
            return j;
        }
        assert!(t.elapsed() < Duration::from_secs(60), "job did not end");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn changed(rec: &Recorder) -> usize {
    rec.events
        .lock()
        .iter()
        .filter(|(_, e)| matches!(e, AppEvent::CatalogChanged { .. }))
        .count()
}

/// H1: a job that moves the index generation three times while it runs produces one
/// `catalog-changed` (from its end), although the refresher would otherwise run every 20 ms.
#[test]
fn job_refreshes_once_not_per_commit() {
    let fx = Fx::new();
    for i in 0..4 {
        write_files(
            &fx.root.join(format!("src/extra{i}")),
            &[(format!("Extra{i}/x{i}.gltf"), b"{}".to_vec())],
        );
    }
    let cfg = fx.cfg.clone();
    let root = fx.root.clone();
    let commits = Arc::new(AtomicU64::new(0));
    let c2 = commits.clone();
    let runner: assetarium_app::jobs::JobRunner = Arc::new(move |job: &str, ctx: &JobCtx| {
        for i in 1..4u64 {
            // Each "commit" moves the generation the next refresh would see.
            add_pack(
                &cfg,
                &format!("extra{i}"),
                &root.join(format!("src/extra{i}")),
                "1.0.0",
                10 + i,
            );
            c2.fetch_add(1, Ordering::Relaxed);
            std::thread::sleep(Duration::from_millis(250));
            ctx.progress(&Progress {
                job: job.to_owned(),
                stage: "analyze".into(),
                pack: None,
                done: i,
                total: 3,
            });
        }
        Ok(Some("3 analyzed".into()))
    });
    let rec = Arc::new(Recorder::default());
    let core = fx.start(
        Hooks {
            refresh_interval: Some(Duration::from_millis(20)),
            job_runner: Some(runner),
            ..fx.hooks(Arc::new(FakeThumbs::default()))
        },
        rec.clone(),
    );

    // Control: without a job the refresher picks a change up within its interval.
    add_pack(&fx.cfg, "extra0", &fx.root.join("src/extra0"), "1.0.0", 9);
    let t = Instant::now();
    while changed(&rec) == 0 {
        assert!(t.elapsed() < Duration::from_secs(5), "refresher idle");
        std::thread::sleep(Duration::from_millis(10));
    }
    let before = changed(&rec);

    let t0 = Instant::now();
    commands::start_job(&core, "analyze").unwrap();
    let end = wait_end(&core, "analyze");
    assert_eq!(end.state, "done", "{end:?}");
    assert_eq!(commits.load(Ordering::Relaxed), 3);
    assert!(
        t0.elapsed() < commands::JOB_REFRESH_INTERVAL,
        "the job must end inside one job interval for this test"
    );
    let events = rec.events.lock().clone();
    let during = changed(&rec) - before;
    assert_eq!(during, 1, "one catalog-changed per job: {events:?}");
    let last_changed = events
        .iter()
        .rposition(|(_, e)| matches!(e, AppEvent::CatalogChanged { .. }))
        .unwrap();
    let terminal = events
        .iter()
        .rposition(|(_, e)| matches!(e, AppEvent::JobProgress(s) if s.state == "done"))
        .unwrap();
    assert!(
        last_changed < terminal,
        "refreshed before the terminal event"
    );
    assert_eq!(
        commands::get_app_state(&core)
            .unwrap()
            .catalog
            .unwrap()
            .packs
            .len(),
        5
    );

    // After the job the normal interval applies again.
    write_files(
        &fx.root.join("src/late"),
        &[("Late/y.gltf".into(), b"{}".to_vec())],
    );
    // The refresher can observe the new generation before add_pack returns.
    let n = changed(&rec);
    add_pack(&fx.cfg, "late", &fx.root.join("src/late"), "1.0.0", 30);
    let t = Instant::now();
    while changed(&rec) == n {
        assert!(
            t.elapsed() < Duration::from_secs(5),
            "refresher did not resume"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    let state = commands::get_app_state(&core).unwrap();
    assert_eq!(state.catalog.unwrap().packs.len(), 6);
    core.shutdown();
}

/// M3: candidates' analyses are read once per generation; later selections read only their own.
#[test]
fn rig_lookup_reads_candidates_once_per_generation() {
    let fx = Fx::new();
    let calls = Arc::new(AtomicU64::new(0));
    let c2 = calls.clone();
    let core = fx.start(
        Hooks {
            thumbs: None,
            analysis: Some(Arc::new(move |r, id| {
                c2.fetch_add(1, Ordering::Relaxed);
                asset_catalog::analysis::asset_analysis(r, id)
            })),
            ..fx.hooks(Arc::new(FakeThumbs::default()))
        },
        Arc::new(Quiet),
    );
    let (_, cards) = all_cards(&core);
    let id_of = |n: &str| cards.iter().find(|c| c.name == n).unwrap().id.clone();
    let (hero, anim) = (id_of("hero"), id_of("hero_anim"));
    commands::start_job(&core, "analyze").unwrap();
    assert_eq!(wait_end(&core, "analyze").state, "done");

    let n = || calls.load(Ordering::Relaxed);
    let c0 = n();
    let clips = commands::compatible_clips(&core, &hero).unwrap();
    assert_eq!(
        clips.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(),
        vec!["hero_anim"]
    );
    let c1 = n();
    assert!(c1 - c0 >= 3, "built: own + candidates ({})", c1 - c0);
    // Same generation: only the selected asset's own analysis is read.
    assert_eq!(commands::compatible_clips(&core, &hero).unwrap().len(), 1);
    assert_eq!(n() - c1, 1);
    assert!(commands::compatible_clips(&core, &anim).unwrap().is_empty());
    assert_eq!(n() - c1, 2);
    let rel = commands::list_related(&core, &hero, "rig", 10).unwrap();
    assert_eq!(rel.related.len(), 1, "{rel:?}");
    assert_eq!(rel.related[0].hit.name, "hero_anim");
    assert_eq!(
        n() - c1,
        3,
        "list_related reads only the asset's own analysis"
    );

    // A new generation rebuilds the index.
    write_files(
        &fx.root.join("src/more"),
        &[("More/z.gltf".into(), b"{}".to_vec())],
    );
    add_pack(&fx.cfg, "more", &fx.root.join("src/more"), "1.0.0", 5);
    assert!(core.refresh_now().unwrap());
    let c2 = n();
    assert_eq!(commands::compatible_clips(&core, &hero).unwrap().len(), 1);
    assert!(n() - c2 >= 3, "rebuilt after the generation moved");
    core.shutdown();
}

/// L10: a TGA image and a BMFont `.fnt` open no viewer (their thumbnail is shown instead).
#[test]
fn tga_and_fnt_have_no_viewer() {
    let fx = Fx::new();
    let src = fx.root.join("src/twod");
    write_files(
        &src,
        &[
            ("Art/rock.tga".into(), tga_2x2()),
            (
                "Fonts/pixel.fnt".into(),
                b"info face=\"Pixel\" size=8\n".to_vec(),
            ),
            ("Art/leaf.png".into(), png("leaf")),
        ],
    );
    add_pack(&fx.cfg, "twod", &src, "1.0.0", 4);
    let core = fx.start(fx.hooks(Arc::new(FakeThumbs::default())), Arc::new(Quiet));
    let (_, cards) = all_cards(&core);
    let mut seen = Vec::new();
    for c in cards.iter().filter(|c| c.pack == "twod") {
        let v = commands::get_asset_view(&core, &c.id).unwrap();
        seen.push((c.name.clone(), c.formats.clone(), v.viewer.kind.clone()));
        if c.formats.iter().any(|f| f == "png") {
            assert_eq!(v.viewer.kind, "image", "{}", c.name);
        } else if c.formats.iter().any(|f| f == "tga" || f == "fnt") {
            assert_eq!(v.viewer.kind, "none", "{}: {:?}", c.name, v.viewer);
            assert!(v.viewer.main.is_none());
            let p = v.viewer.problem.unwrap_or_default();
            assert!(
                p.contains("no viewer for") && p.contains("thumbnail"),
                "{p}"
            );
        }
    }
    assert!(
        seen.iter().any(|(_, f, _)| f.iter().any(|x| x == "tga")),
        "{seen:?}"
    );
    assert!(
        seen.iter().any(|(_, f, _)| f.iter().any(|x| x == "fnt")),
        "{seen:?}"
    );
    for media in ["image", "font"] {
        let (_, order) = commands::viewer_order(media).unwrap();
        assert!(
            !order.contains(&"tga") && !order.contains(&"fnt"),
            "{media}"
        );
    }
}

/// An uncompressed 2x2 TGA (type 2, 24 bit).
fn tga_2x2() -> Vec<u8> {
    let mut v = vec![0u8, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 0, 2, 0, 24, 0];
    v.extend_from_slice(&[0x20; 12]);
    v
}

// ------------------------------------------------------------------ bridge

struct Resp {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Resp {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

fn http(addr: SocketAddr, method: &str, path: &str, headers: &[(&str, &str)], body: &[u8]) -> Resp {
    let mut s = TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
    let mut req = format!("{method} {path} HTTP/1.1\r\nConnection: close\r\nHost: {addr}\r\n");
    for (k, v) in headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    req.push_str(&format!("Content-Length: {}\r\n\r\n", body.len()));
    s.write_all(req.as_bytes()).unwrap();
    s.write_all(body).unwrap();
    let mut raw = Vec::new();
    s.read_to_end(&mut raw).unwrap();
    let split = raw.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    let head = String::from_utf8_lossy(&raw[..split]).into_owned();
    let mut lines = head.split("\r\n");
    let status = lines
        .next()
        .unwrap()
        .split(' ')
        .nth(1)
        .unwrap()
        .parse()
        .unwrap();
    let headers = lines
        .filter_map(|l| l.split_once(": "))
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
    Resp {
        status,
        headers,
        body: raw[split + 4..].to_vec(),
    }
}

#[test]
fn bridge_origin_rules_write_gate_and_range() {
    let fx = Fx::new();
    let fake = Arc::new(FakeThumbs::default());
    let core = fx.start(fx.hooks(fake.clone()), Arc::new(Quiet));
    let bridge = bind(
        core.clone(),
        &BridgeOptions {
            addr: "127.0.0.1:0".into(),
            allow_origin: ORIGIN.into(),
            allow_writes: false,
        },
    )
    .unwrap();
    let addr = bridge.local_addr();
    let stop = bridge.stopper();
    let th = std::thread::spawn(move || bridge.run());
    let json = ("Content-Type", "application/json");
    let chest = card(&core, "chest").id;
    let thumb = format!("/thumb/{chest}/128");
    let tiles = format!(
        "/pack/{}",
        assetarium_app::protocol::pack_path(PACK, &format!("{SUB}/Sprites/tiles_16x16.png"))
    );

    // L4: a foreign page's <img> (cross-site, no Origin) is refused on every route.
    for p in [thumb.as_str(), tiles.as_str(), "/api/events?after=0"] {
        let r = http(addr, "GET", p, &[("Sec-Fetch-Site", "cross-site")], b"");
        assert_eq!(r.status, 403, "{p}");
        assert_eq!(r.header("Access-Control-Allow-Origin"), None);
    }
    // The dev page: same-site without Origin (its <img>), or any site with the allowed Origin.
    assert_eq!(
        http(addr, "GET", &thumb, &[("Sec-Fetch-Site", "same-site")], b"").status,
        200
    );
    assert_eq!(
        http(
            addr,
            "GET",
            &tiles,
            &[("Sec-Fetch-Site", "cross-site"), ("Origin", ORIGIN)],
            b""
        )
        .status,
        200
    );
    // /api needs the allowed Origin, also for the long-poll (which answers at once).
    let t = Instant::now();
    assert_eq!(
        http(addr, "GET", "/api/events?after=1", &[], b"").status,
        403
    );
    assert!(t.elapsed() < Duration::from_secs(5), "no worker held");
    assert_eq!(
        http(addr, "POST", "/api/get_app_state", &[json], b"{}").status,
        403
    );
    assert_eq!(
        http(
            addr,
            "POST",
            "/api/get_app_state",
            &[json, ("Origin", ORIGIN), ("Sec-Fetch-Site", "same-site")],
            b"{}"
        )
        .status,
        200
    );

    // L5: start_job writes the cache and the index: refused without --allow-writes.
    let r = http(
        addr,
        "POST",
        "/api/start_job",
        &[json, ("Origin", ORIGIN)],
        br#"{"job":"analyze"}"#,
    );
    assert_eq!(r.status, 403);
    assert!(String::from_utf8_lossy(&r.body).contains("--allow-writes"));
    assert_eq!(
        http(
            addr,
            "POST",
            "/api/cancel_job",
            &[json, ("Origin", ORIGIN)],
            br#"{"job":"analyze"}"#
        )
        .status,
        200
    );
    assert!(commands::WRITE_COMMANDS.contains(&"start_job"));

    // L3: Range is forwarded to the pack protocol.
    let full = http(addr, "GET", &tiles, &[], b"");
    assert_eq!(full.status, 200);
    assert_eq!(full.header("Accept-Ranges"), Some("bytes"));
    let r = http(addr, "GET", &tiles, &[("Range", "bytes=1-3")], b"");
    assert_eq!(r.status, 206);
    assert_eq!(r.body, full.body[1..4].to_vec());
    let total = full.body.len();
    assert_eq!(
        r.header("Content-Range"),
        Some(format!("bytes 1-3/{total}").as_str())
    );

    stop.stop();
    th.join().unwrap();
    core.shutdown();
}
