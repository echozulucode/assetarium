//! WP-61 acceptance: the `pack` and `thumb` protocols and the thumbnail pool (contract v5
//! §19.5.5, S3 probe table of §3).

#[path = "fixtures/wp61/common.rs"]
mod common;

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;

use assetarium_app::commands;
use assetarium_app::protocol::{serve_pack, serve_thumb, thumb_token, IMMUTABLE};
use assetarium_app::thumbs::ThumbPool;
use assetarium_app::AppCore;
use common::*;
use http::{header, Request, Response};
use parking_lot::Mutex;

const ORIGIN: &str = "http://tauri.localhost";

/// The S3 probe pack `p1` (same layout as WP-15's fixture), registered in `roots.toml` beside
/// the catalog's own pack before the core starts.
fn probe_pack(fx: &Fx) -> PathBuf {
    let base = fx.root.join("probe");
    let pack = base.join("pack one v1.0");
    std::fs::create_dir_all(pack.join("Sub Dir 2.0")).unwrap();
    std::fs::write(pack.join("Sub Dir 2.0/a b.c.glb"), b"GLB!").unwrap();
    std::fs::write(pack.join("x.bin"), b"BIN").unwrap();
    std::fs::write(pack.join("raw.dat"), b"?").unwrap();
    std::fs::write(pack.join("%2e%2e"), b"literal").unwrap();
    std::fs::write(base.join("secret.png"), b"SECRET").unwrap();
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(base.join("secret.png"), pack.join("link.png")).unwrap();
        std::os::unix::fs::symlink(&base, pack.join("linkdir")).unwrap();
    }
    asset_core::paths::set_root(&fx.cfg.roots, &"p1".parse().unwrap(), &pack).unwrap();
    pack
}

fn call(core: &AppCore, method: &str, path: &str) -> Response<Vec<u8>> {
    let req = Request::builder()
        .method(method)
        .uri(format!("http://pack.localhost{path}"))
        .body(vec![])
        .unwrap();
    serve_pack(core, ORIGIN, req)
}

#[test]
fn pack_protocol_probe_table() {
    let fx = Fx::new();
    let _pack = probe_pack(&fx);
    let core = fx.start(fx.hooks(Arc::new(FakeThumbs::default())), Arc::new(Quiet));

    let mut table: Vec<(&str, u16)> = vec![("/p1/%zz", 400), ("/p1/%ff.png", 400)];
    for p in [
        "/p1/..%2fsecret.png",
        "/p1/a%2fb",
        "/p1/../secret.png",
        "/p1/%2e%2e/secret.png",
        "/p1/%2E%2e/secret.png",
        "/p1/%5c..%5csecret.png",
        "/p1/%5c..",
        "/p1/%5c%5cserver%5cshare",
        "/p1/C:%5cWindows",
        "/p1/C:/Windows/win.ini",
        "/p1/x.bin::$DATA",
        "//x/y",
        "/p1//x.bin",
        "/p1/",
        "/",
        "/p1/x.bin/",
        "/p1/x.bin%00.png",
        "/p1/%00",
        "/p1/x.bin.",
        "/p1/x.bin%20",
        "/p1/CON",
        "/p1/nul.png",
    ] {
        table.push((p, 403));
    }
    table.extend([
        ("/etc/passwd", 404),
        ("/nope/x.bin", 404),
        ("/p1", 404),
        ("/p1/%252e%252e/secret.png", 404),
        ("/p1/Sub%20Dir%202.0", 404),
        ("/p1/raw.dat", 415),
    ]);
    #[cfg(unix)]
    table.extend([("/p1/link.png", 403), ("/p1/linkdir/secret.png", 403)]);
    assert!(table.len() >= 30, "{}", table.len());

    for (p, want) in &table {
        let r = call(&core, "GET", p);
        assert_eq!(r.status().as_u16(), *want, "{p}");
        let h = r.headers();
        assert_eq!(h[header::ACCESS_CONTROL_ALLOW_ORIGIN], ORIGIN, "{p}");
        assert_eq!(h[header::VARY], "Origin", "{p}");
        assert_eq!(h[header::X_CONTENT_TYPE_OPTIONS], "nosniff", "{p}");
    }

    // 200s: spaces and dots, the catalog's own pack, HEAD with the length, query ignored.
    let r = call(&core, "GET", "/p1/Sub%20Dir%202.0/a%20b.c.glb");
    assert_eq!(r.status(), 200);
    assert_eq!(r.body(), b"GLB!");
    assert_eq!(r.headers()[header::CONTENT_TYPE], "model/gltf-binary");
    let r = call(
        &core,
        "GET",
        "/dungeon/Dungeon%20Pack%201.0/gltf/chest.gltf?v=1",
    );
    assert_eq!(r.status(), 200);
    assert_eq!(r.headers()[header::CONTENT_TYPE], "model/gltf+json");
    let r = call(&core, "HEAD", "/p1/x.bin");
    assert_eq!(r.status(), 200);
    assert!(r.body().is_empty());
    assert_eq!(r.headers()[header::CONTENT_LENGTH], "3");
    // GET and HEAD only.
    for m in ["POST", "PUT", "DELETE", "OPTIONS"] {
        let r = call(&core, m, "/p1/x.bin");
        assert_eq!(r.status(), 405, "{m}");
        assert_eq!(r.headers()[header::ALLOW], "GET, HEAD");
    }
    // The origin given is the one echoed.
    let r = serve_pack(
        &core,
        "http://localhost:1420",
        Request::get("http://pack.localhost/p1/x.bin")
            .body(vec![])
            .unwrap(),
    );
    assert_eq!(
        r.headers()[header::ACCESS_CONTROL_ALLOW_ORIGIN],
        "http://localhost:1420"
    );

    // No catalog: 503, same headers.
    let setup = commands::start_with(
        assetarium_app::StartOptions::default(),
        Arc::new(Quiet),
        fx.hooks(Arc::new(FakeThumbs::default())),
    )
    .unwrap();
    let r = call(&setup, "GET", "/p1/x.bin");
    assert_eq!(r.status(), 503);
    assert_eq!(r.headers()[header::VARY], "Origin");
}

/// `serve_thumb` with a respond callback that counts its calls.
fn thumb(
    core: &AppCore,
    method: &str,
    path: &str,
) -> (mpsc::Receiver<Response<Vec<u8>>>, Arc<AtomicUsize>) {
    let (tx, rx) = mpsc::channel();
    let calls = Arc::new(AtomicUsize::new(0));
    let c = calls.clone();
    let req = Request::builder()
        .method(method)
        .uri(format!("http://thumb.localhost{path}"))
        .body(vec![])
        .unwrap();
    serve_thumb(
        core,
        req,
        Box::new(move |r| {
            c.fetch_add(1, Ordering::SeqCst);
            tx.send(r).unwrap();
        }),
    );
    (rx, calls)
}

#[test]
fn thumb_protocol_cached_and_miss() {
    let fx = Fx::new();
    let fake = Arc::new(FakeThumbs::default());
    let core = fx.start(fx.hooks(fake.clone()), Arc::new(Quiet));
    let chest = card(&core, "chest").id;
    let torch = card(&core, "torch").id;
    let token = thumb_token(&fake_thumb(&chest));

    // Cached: answered before serve_thumb returns, immutable when `v` is the content's token.
    fake.cached.lock().insert((chest.clone(), 128));
    let (rx, calls) = thumb(&core, "GET", &format!("/{chest}/128?v={token}"));
    let r = rx.try_recv().expect("answered synchronously");
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(r.status(), 200);
    assert_eq!(r.headers()[header::CONTENT_TYPE], "image/webp");
    assert_eq!(r.headers()[header::CACHE_CONTROL], IMMUTABLE);
    assert_eq!(r.headers()[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
    assert_eq!(r.headers()[header::ETAG], format!("\"{token}\""));
    assert!(r.body().starts_with(b"RIFF"));
    // Sizes snap up (100 -> 128); an empty or old `v` is not cacheable.
    for q in ["", "?v=", "?v=0123456789ab"] {
        let (rx, _) = thumb(&core, "GET", &format!("/{chest}/100{q}"));
        let r = rx.try_recv().unwrap();
        assert_eq!(r.status(), 200, "{q}");
        assert_eq!(r.headers()[header::CACHE_CONTROL], "no-cache", "{q}");
    }
    // Cards now carry the token the URL needs.
    let c = card(&core, "chest");
    assert_eq!(c.thumb_version, token);

    // Miss: two concurrent requests, one render, each answered exactly once.
    *fake.delay.lock() = Duration::from_millis(200);
    let (rx1, c1) = thumb(&core, "GET", &format!("/{torch}/256"));
    let (rx2, c2) = thumb(&core, "HEAD", &format!("/{torch}/256"));
    assert!(rx1.try_recv().is_err(), "a miss waits for the pool");
    let r1 = rx1.recv_timeout(Duration::from_secs(5)).unwrap();
    let r2 = rx2.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!((r1.status().as_u16(), r2.status().as_u16()), (200, 200));
    assert!(r2.body().is_empty(), "HEAD");
    assert_eq!(
        r2.headers()[header::CONTENT_LENGTH],
        r1.body().len().to_string()
    );
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(
        (c1.load(Ordering::SeqCst), c2.load(Ordering::SeqCst)),
        (1, 1)
    );
    assert_eq!(*fake.renders.lock(), vec![(torch.clone(), 256)]);
    // Now cached: immediate, no second render.
    let (rx, _) = thumb(&core, "GET", &format!("/{torch}/256"));
    assert_eq!(rx.try_recv().unwrap().status(), 200);
    assert_eq!(fake.renders.lock().len(), 1);

    // Unknown asset, bad requests, methods.
    let (rx, _) = thumb(&core, "GET", "/ast_zzzzzzzz/128");
    assert_eq!(rx.try_recv().unwrap().status(), 404);
    for p in [
        "/",
        "/x",
        &format!("/{chest}"),
        &format!("/{chest}/0"),
        &format!("/{chest}/big"),
        &format!("/{chest}/128/x"),
        "/..%2f/128",
    ] {
        let (rx, _) = thumb(&core, "GET", p);
        assert_eq!(rx.try_recv().unwrap().status(), 400, "{p}");
    }
    let (rx, _) = thumb(&core, "POST", &format!("/{chest}/128"));
    assert_eq!(rx.try_recv().unwrap().status(), 405);

    // No catalog: 503.
    let setup = commands::start_with(
        assetarium_app::StartOptions::default(),
        Arc::new(Quiet),
        fx.hooks(Arc::new(FakeThumbs::default())),
    )
    .unwrap();
    let (rx, _) = thumb(&setup, "GET", &format!("/{chest}/128"));
    assert_eq!(rx.try_recv().unwrap().status(), 503);
}

/// The same protocol over WP-43's real `PreviewService` (no fakes): an image renders, an FBX-only
/// model is rendered (WP-76; the fixture's junk bytes fail), and a second request is a
/// synchronous, cacheable hit.
#[test]
fn thumb_protocol_real_service() {
    let fx = Fx::new();
    let core = fx.start(
        commands::Hooks {
            thumbs: None,
            analysis: None,
            ..fx.hooks(Arc::new(FakeThumbs::default()))
        },
        Arc::new(Quiet),
    );
    for needle in ["tiles", "torch", "chest", "crate_03"] {
        let id = card(&core, needle).id;
        let (rx, _) = thumb(&core, "GET", &format!("/{id}/128"));
        let r = rx.recv_timeout(Duration::from_secs(20)).unwrap();
        assert_eq!(r.status(), 200, "{needle}");
        let mime = r.headers()[header::CONTENT_TYPE]
            .to_str()
            .unwrap()
            .to_owned();
        assert!(
            mime == "image/webp" || mime == "image/png",
            "{needle}: {mime}"
        );
        assert!(!r.body().is_empty());
        // Second time: answered before serve_thumb returns, immutable under the card's token.
        // The chest's and the crates' glTF buffers are not buffers, so their thumbnails are
        // remembered render failures: never pinned (FE-7 M2), since `thumbs --force` may turn
        // one into a picture under the same token.
        let token = card(&core, needle).thumb_version;
        if needle == "torch" {
            // WP-76 (contract v5 §19.26.2, §19.26.9): the FBX-only torch is rendered, and its
            // junk bytes fail. Its key needs the FBX row, so the card stays pending (a failure
            // leaves no token) and the remembered failure is answered from the pool.
            assert_eq!(token, "", "torch: pending");
            let (rx, _) = thumb(&core, "GET", &format!("/{id}/128"));
            let r2 = rx.recv_timeout(Duration::from_secs(20)).unwrap();
            assert_eq!(r2.status(), 200);
            assert_eq!(r2.headers()[header::CACHE_CONTROL], "no-cache");
            assert_eq!(r2.body(), r.body(), "the remembered failure");
            continue;
        }
        assert_eq!(token.len(), 12, "{needle}: the card carries the token");
        let (rx, _) = thumb(&core, "GET", &format!("/{id}/128?v={token}"));
        let r2 = rx.try_recv().expect("cached hit is synchronous");
        assert_eq!(r2.status(), 200);
        let want = if matches!(needle, "chest" | "crate_03") {
            "no-cache"
        } else {
            IMMUTABLE
        };
        assert_eq!(r2.headers()[header::CACHE_CONTROL], want, "{needle}");
        assert_eq!(r2.body(), r.body(), "{needle}");
    }
    // Thumbnails live in the machine-local data folder, never in the pack (I5).
    assert!(fx.data.join("thumbs").is_dir());
    let pack_files: usize = walk(&fx.v1).len();
    assert_eq!(
        pack_files,
        common::files().len(),
        "nothing written into the pack folder"
    );
}

fn walk(dir: &std::path::Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            out.extend(walk(&p));
        } else {
            out.push(p);
        }
    }
    out
}

#[test]
fn thumb_pool_priorities() {
    let order = Arc::new(Mutex::new(Vec::<String>::new()));
    let (started_tx, started_rx) = mpsc::channel::<()>();
    let (gate_tx, gate_rx) = mpsc::channel::<()>();
    let (o, started, gate) = (order.clone(), Mutex::new(started_tx), Mutex::new(gate_rx));
    let pool = ThumbPool::new(
        1,
        Arc::new(move |a: &str, _s: u32| {
            if a == "blocker" {
                started.lock().send(()).unwrap();
                gate.lock().recv_timeout(Duration::from_secs(5)).unwrap();
            }
            o.lock().push(a.to_owned());
            Ok(fake_thumb(a))
        }),
    );
    let (done_tx, done_rx) = mpsc::channel::<String>();
    let req = |a: &str| {
        let tx = done_tx.clone();
        let name = a.to_owned();
        pool.request(
            a,
            128,
            Box::new(move |r| {
                assert!(r.is_ok());
                tx.send(name).unwrap();
            }),
        );
    };
    req("blocker");
    started_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    let nearby: Vec<String> = ["n1", "n2", "n3"].iter().map(|s| s.to_string()).collect();
    pool.set_viewport(&[], &nearby);
    for n in &nearby {
        req(n);
    }
    // A request that arrives later, for a card that just became visible.
    req("v1");
    pool.set_viewport(&["v1".to_string()], &nearby);
    gate_tx.send(()).unwrap();
    let got: Vec<String> = (0..5)
        .map(|_| done_rx.recv_timeout(Duration::from_secs(5)).unwrap())
        .collect();
    assert_eq!(got, vec!["blocker", "v1", "n1", "n2", "n3"]);
    assert_eq!(*order.lock(), got);
    pool.shutdown();
}
