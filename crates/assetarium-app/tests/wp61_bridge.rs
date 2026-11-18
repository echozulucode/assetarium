//! WP-61 acceptance: the dev bridge (contract v5 §19.5.9) on an ephemeral loopback port.

#[path = "fixtures/wp61/common.rs"]
mod common;

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::Arc;
use std::time::Duration;

use assetarium_app::bridge::{bind, BridgeOptions};
use assetarium_app::protocol::thumb_token;
use common::*;

const ORIGIN: &str = "http://localhost:1420";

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
    fn json(&self) -> serde_json::Value {
        serde_json::from_slice(&self.body).unwrap()
    }
}

/// One HTTP/1.1 request with `Connection: close`; `host` overrides the Host header.
fn http(addr: SocketAddr, method: &str, path: &str, headers: &[(&str, &str)], body: &[u8]) -> Resp {
    let mut s = TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
    let mut req = format!("{method} {path} HTTP/1.1\r\nConnection: close\r\n");
    if !headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("host")) {
        req.push_str(&format!("Host: {addr}\r\n"));
    }
    for (k, v) in headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    req.push_str(&format!("Content-Length: {}\r\n\r\n", body.len()));
    s.write_all(req.as_bytes()).unwrap();
    s.write_all(body).unwrap();
    let mut raw = Vec::new();
    s.read_to_end(&mut raw).unwrap();
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .expect("header end");
    let head = String::from_utf8_lossy(&raw[..split]).into_owned();
    let mut lines = head.split("\r\n");
    let status: u16 = lines
        .next()
        .unwrap()
        .split(' ')
        .nth(1)
        .unwrap()
        .parse()
        .unwrap();
    let headers: Vec<(String, String)> = lines
        .filter_map(|l| l.split_once(": "))
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
    let mut body = raw[split + 4..].to_vec();
    if headers
        .iter()
        .any(|(k, v)| k.eq_ignore_ascii_case("transfer-encoding") && v.contains("chunked"))
    {
        body = dechunk(&body);
    }
    Resp {
        status,
        headers,
        body,
    }
}

fn dechunk(mut b: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        let eol = b.windows(2).position(|w| w == b"\r\n").unwrap();
        let n = usize::from_str_radix(std::str::from_utf8(&b[..eol]).unwrap().trim(), 16).unwrap();
        if n == 0 {
            return out;
        }
        out.extend_from_slice(&b[eol + 2..eol + 2 + n]);
        b = &b[eol + 2 + n + 2..];
    }
}

fn post(addr: SocketAddr, cmd: &str, body: serde_json::Value) -> Resp {
    http(
        addr,
        "POST",
        &format!("/api/{cmd}"),
        &[("Origin", ORIGIN), ("Content-Type", "application/json")],
        body.to_string().as_bytes(),
    )
}

#[test]
fn bridge_routes() {
    let fx = Fx::new();
    let fake = Arc::new(FakeThumbs::default());
    let core = fx.start(
        assetarium_app::commands::Hooks {
            platform: Some("bridge".into()),
            ..fx.hooks(fake.clone())
        },
        Arc::new(Quiet),
    );
    let opts = BridgeOptions {
        addr: "127.0.0.1:0".into(),
        allow_origin: ORIGIN.into(),
        allow_writes: false,
    };
    let bridge = bind(core.clone(), &opts).unwrap();
    let addr = bridge.local_addr();
    assert!(addr.ip().is_loopback() && addr.port() != 0);
    let stop = bridge.stopper();
    let th = std::thread::spawn(move || bridge.run());

    // Commands.
    let r = post(addr, "get_app_state", serde_json::json!({}));
    assert_eq!(r.status, 200);
    assert_eq!(r.header("Access-Control-Allow-Origin"), Some(ORIGIN));
    assert_eq!(r.header("Vary"), Some("Origin"));
    let st = r.json();
    assert_eq!(st["platform"], "bridge");
    assert_eq!(st["setupNeeded"], false);
    assert_eq!(st["catalog"]["packs"][0]["pack"], PACK);
    // An empty body is no arguments.
    assert_eq!(
        http(
            addr,
            "POST",
            "/api/get_app_state",
            &[("Origin", ORIGIN), ("Content-Type", "application/json")],
            b""
        )
        .status,
        200
    );

    let r = post(
        addr,
        "search",
        serde_json::json!({"q": {"query": "chest", "filters": {}}}),
    );
    assert_eq!(r.status, 200);
    assert_eq!(r.header("Content-Type"), Some("application/octet-stream"));
    let (generation, rows) = decode(&r.body);
    assert!(!rows.is_empty());
    let r = post(
        addr,
        "get_cards",
        serde_json::json!({"generation": generation, "rows": rows, "query": "chest"}),
    );
    assert_eq!(r.status, 200);
    let cards = r.json();
    let chest = cards["cards"][0]["id"].as_str().unwrap().to_owned();
    // Errors carry {kind, message} and a status per kind.
    let r = post(
        addr,
        "get_cards",
        serde_json::json!({"generation": generation - 1, "rows": rows}),
    );
    assert_eq!((r.status, r.json()["kind"].clone()), (409, "stale".into()));
    let r = post(
        addr,
        "search",
        serde_json::json!({"q": {"query": "re:(", "filters": {}}}),
    );
    assert_eq!(
        (r.status, r.json()["kind"].clone()),
        (400, "invalid".into())
    );
    let r = post(addr, "start_drag", serde_json::json!({"ids": [chest]}));
    assert_eq!(
        (r.status, r.json()["kind"].clone()),
        (501, "unsupported".into())
    );
    let r = post(addr, "no_such_command", serde_json::json!({}));
    assert_eq!(r.status, 404);
    let r = http(
        addr,
        "POST",
        "/api/get_app_state",
        &[("Origin", ORIGIN), ("Content-Type", "application/json")],
        b"{not json",
    );
    assert_eq!(r.status, 400);
    let r = post(
        addr,
        "set_viewport",
        serde_json::json!({"visible": [chest], "nearby": []}),
    );
    assert_eq!((r.status, r.body.as_slice()), (200, &b"null"[..]));
    let r = post(
        addr,
        "copy_paths",
        serde_json::json!({"ids": [chest], "format": null}),
    );
    assert_eq!(r.status, 200);
    assert!(r.json().as_str().unwrap().contains("chest.gltf"));

    // Write commands need --allow-writes.
    for (cmd, args) in [
        ("set_catalog", serde_json::json!({"dir": fx.catalog()})),
        (
            "update_settings",
            serde_json::json!({"patch": {"cellSize": 200}}),
        ),
        (
            "import_into_project",
            serde_json::json!({"project": "/tmp", "items": []}),
        ),
        ("tag_assets", serde_json::json!({"req": {"ids": [chest]}})),
    ] {
        let r = post(addr, cmd, args);
        assert_eq!(r.status, 403, "{cmd}");
        assert_eq!(r.json()["kind"], "denied", "{cmd}");
    }
    assert!(!fx.data.join("app-settings.json").exists());

    // Pack files.
    let r = http(
        addr,
        "GET",
        "/pack/dungeon/Dungeon%20Pack%201.0/gltf/chest.gltf",
        &[],
        b"",
    );
    assert_eq!(r.status, 200);
    assert_eq!(r.header("Content-Type"), Some("model/gltf+json"));
    assert!(r.body.starts_with(b"{\"asset\""));
    assert_eq!(r.header("X-Content-Type-Options"), Some("nosniff"));
    let r = http(
        addr,
        "HEAD",
        "/pack/dungeon/Dungeon%20Pack%201.0/gltf/chest.bin",
        &[],
        b"",
    );
    assert_eq!(r.status, 200);
    assert_eq!(r.header("Content-Length"), Some("9"));
    assert_eq!(
        http(addr, "GET", "/pack/dungeon/..%2f..%2fsecret", &[], b"").status,
        403
    );
    assert_eq!(
        http(addr, "GET", "/pack/dungeon/nope.png", &[], b"").status,
        404
    );

    // Thumbnails (cached, then a miss rendered by the pool).
    fake.cached.lock().insert((chest.clone(), 128));
    let token = thumb_token(&fake_thumb(&chest));
    let r = http(
        addr,
        "GET",
        &format!("/thumb/{chest}/128?v={token}"),
        &[("Origin", ORIGIN)],
        b"",
    );
    assert_eq!(r.status, 200);
    assert_eq!(r.header("Content-Type"), Some("image/webp"));
    assert_eq!(r.header("Access-Control-Allow-Origin"), Some(ORIGIN));
    assert!(r.header("Cache-Control").unwrap().contains("immutable"));
    let r = http(addr, "GET", &format!("/thumb/{chest}/512"), &[], b"");
    assert_eq!(r.status, 200);
    assert_eq!(
        r.header("Access-Control-Allow-Origin"),
        None,
        "no Origin, no CORS"
    );
    assert_eq!(
        http(addr, "GET", "/thumb/ast_zzzzzzzz/128", &[], b"").status,
        404
    );

    // CORS and host checks.
    let r = http(
        addr,
        "POST",
        "/api/get_app_state",
        &[("Origin", "http://evil.example")],
        b"{}",
    );
    assert_eq!(r.status, 403);
    assert_eq!(r.header("Access-Control-Allow-Origin"), None);
    let r = http(
        addr,
        "GET",
        &format!("/thumb/{chest}/128"),
        &[("Origin", "null")],
        b"",
    );
    assert_eq!(r.status, 403);
    let r = http(addr, "OPTIONS", "/api/search", &[("Origin", ORIGIN)], b"");
    assert_eq!(r.status, 204);
    assert_eq!(r.header("Access-Control-Allow-Origin"), Some(ORIGIN));
    assert!(r
        .header("Access-Control-Allow-Headers")
        .unwrap()
        .contains("content-type"));
    let r = http(
        addr,
        "POST",
        "/api/get_app_state",
        &[("Host", "attacker.example:1430")],
        b"{}",
    );
    assert_eq!(r.status, 403, "DNS rebinding");
    let host = format!("localhost:{}", addr.port());
    assert_eq!(
        http(
            addr,
            "POST",
            "/api/get_app_state",
            &[
                ("Host", &host),
                ("Origin", ORIGIN),
                ("Content-Type", "application/json")
            ],
            b"{}"
        )
        .status,
        200
    );
    assert_eq!(http(addr, "GET", "/index.html", &[], b"").status, 404);

    // Events: a new client gets the current number at once; then the long-poll sees an event.
    let r = http(
        addr,
        "GET",
        "/api/events?after=0",
        &[("Origin", ORIGIN)],
        b"",
    );
    assert_eq!(r.status, 200);
    let next = r.json()["next"].as_u64().unwrap();
    assert_eq!(r.json()["events"], serde_json::json!([]));
    let c2 = core.clone();
    let fx_cfg = fx.cfg.clone();
    let root = fx.root.clone();
    let t = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        let src = root.join("src/more");
        write_files(&src, &[("More/y.gltf".into(), b"{}".to_vec())]);
        add_pack(&fx_cfg, "more", &src, "1.0.0", 5);
        c2.refresh_now().unwrap();
    });
    let r = http(
        addr,
        "GET",
        &format!("/api/events?after={next}"),
        &[("Origin", ORIGIN)],
        b"",
    );
    t.join().unwrap();
    let ev = r.json();
    assert!(ev["next"].as_u64().unwrap() > next);
    assert_eq!(ev["events"][0]["type"], "catalog-changed");
    assert!(ev["events"][0]["generation"].as_i64().unwrap() > generation);

    stop.stop();
    th.join().unwrap();

    // Loopback only; the origin must be an origin.
    for (a, kind) in [
        ("0.0.0.0:0", "denied"),
        ("192.168.1.10:0", "denied"),
        ("[::1]:0", "denied"),
        ("localhost:1430", "invalid"),
        ("1430", "invalid"),
    ] {
        let e = bind(
            core.clone(),
            &BridgeOptions {
                addr: a.into(),
                ..opts.clone()
            },
        )
        .err()
        .unwrap();
        assert_eq!(e.kind, kind, "{a}");
    }
    for o in ["*", "http://localhost:1420/", "localhost:1420", ""] {
        let e = bind(
            core.clone(),
            &BridgeOptions {
                allow_origin: o.into(),
                ..opts.clone()
            },
        )
        .err()
        .unwrap();
        assert_eq!(e.kind, "invalid", "{o}");
    }

    // With --allow-writes the write commands run.
    let bridge = bind(
        core.clone(),
        &BridgeOptions {
            allow_writes: true,
            ..opts.clone()
        },
    )
    .unwrap();
    let addr = bridge.local_addr();
    let stop = bridge.stopper();
    let th = std::thread::spawn(move || bridge.run());
    let r = post(
        addr,
        "update_settings",
        serde_json::json!({"patch": {"cellSize": 200}}),
    );
    assert_eq!(r.status, 200);
    assert_eq!(r.json()["cellSize"], 200);
    stop.stop();
    th.join().unwrap();
}
