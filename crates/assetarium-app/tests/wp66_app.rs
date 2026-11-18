//! WP-66: QA-6 fixes in the app core (synthetic fixtures only).
//!
//! * D1: `list_folders` asked asset-core for 500 assets while the core allows at most 200, so
//!   every call failed and the folder tree stayed empty. These tests call the real catalog
//!   reader (no fake) through the app command.
//! * Search latency: the bridge sends each response in one write, so Nagle does not hold the body
//!   behind the head until the client's delayed ACK (every other call took 40 ms longer).

#[path = "fixtures/wp61/common.rs"]
mod common;

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::sync::Arc;
use std::time::{Duration, Instant};

use assetarium_app::bridge::{bind, BridgeOptions};
use assetarium_app::commands;
use assetarium_app::dto::SearchQuery;
use common::*;

const ORIGIN: &str = "http://localhost:1420";

fn core_of(fx: &Fx) -> Arc<assetarium_app::AppCore> {
    fx.start(fx.hooks(Arc::new(FakeThumbs::default())), Arc::new(Quiet))
}

#[test]
fn folder_limit_is_the_core_limit() {
    assert_eq!(
        commands::MAX_FOLDER_ASSETS,
        asset_core::search::lists::MAX_FOLDER_ASSETS
    );
}

/// D1: the pack root and a subfolder list through the real core.
#[test]
fn list_folders_works_on_the_real_core() {
    let fx = Fx::new();
    let core = core_of(&fx);
    let root = commands::list_folders(&core, PACK, None).expect("root listing");
    assert_eq!(root.pack, PACK);
    assert_eq!(root.folder, "");
    let sub = root
        .subfolders
        .iter()
        .find(|s| s.name == SUB)
        .expect("the pack's top folder");
    assert!(sub.assets > 0);
    // Empty folder means the root, like `None`.
    let again = commands::list_folders(&core, PACK, Some("")).unwrap();
    assert_eq!(again.subfolders.len(), root.subfolders.len());

    let gltf = commands::list_folders(&core, PACK, Some(&format!("{SUB}/gltf"))).unwrap();
    assert!(gltf.assets.iter().any(|a| a.name.contains("chest")));
    assert!(!gltf.assets_truncated);

    // Unknown pack: a clean error, not a panic.
    assert!(commands::list_folders(&core, "no-such-pack", None).is_err());
}

/// D1: a folder with more assets than the limit answers the first 200, flagged truncated.
#[test]
fn list_folders_truncates_a_big_folder_at_the_core_limit() {
    let fx = Fx::new();
    let n = asset_core::search::lists::MAX_FOLDER_ASSETS + 15;
    let files: Vec<(String, Vec<u8>)> = (0..n)
        .map(|i| (format!("Big/sprite_{i:04}.png"), png(&format!("s{i}"))))
        .collect();
    let src = fx.root.join("src/big");
    write_files(&src, &files);
    add_pack(&fx.cfg, "bigpack", &src, "1.0.0", 11);
    let core = core_of(&fx);
    let l = commands::list_folders(&core, "bigpack", Some("Big")).expect("big folder");
    assert_eq!(l.assets.len(), asset_core::search::lists::MAX_FOLDER_ASSETS);
    assert_eq!(l.assets_total, n);
    assert!(l.assets_truncated);
}

/// One request on a kept-alive connection; returns (status, body).
fn keep_alive_post(s: &mut BufReader<TcpStream>, path: &str, body: &str) -> (u16, Vec<u8>) {
    let host = s.get_ref().peer_addr().unwrap();
    let req = format!(
        "POST {path} HTTP/1.1\r\nHost: {host}\r\nOrigin: {ORIGIN}\r\n\
         Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    s.get_mut().write_all(req.as_bytes()).unwrap();
    let mut status = 0;
    let mut len = 0usize;
    loop {
        let mut line = String::new();
        s.read_line(&mut line).unwrap();
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some(rest) = line.strip_prefix("HTTP/1.1 ") {
            status = rest[..3].parse().unwrap();
        } else if let Some((k, v)) = line.split_once(": ") {
            if k.eq_ignore_ascii_case("content-length") {
                len = v.parse().unwrap();
            }
        }
    }
    let mut out = vec![0; len];
    s.read_exact(&mut out).unwrap();
    (status, out)
}

/// Responses larger than tiny_http's 1 KiB head buffer used to leave in two writes; the second
/// waited for the client's delayed ACK (40 ms on Linux, 200 ms on Windows) on every other call.
/// Twenty `get_cards` calls on one connection: with the stall about half take 40 ms or more.
#[test]
fn bridge_answers_kept_alive_calls_without_ack_stalls() {
    let fx = Fx::new();
    let core = core_of(&fx);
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

    let bytes = commands::search(
        &core,
        &SearchQuery {
            query: String::new(),
            filters: Default::default(),
        },
    )
    .unwrap();
    let (generation, rows) = decode(&bytes);
    let body =
        serde_json::json!({ "generation": generation, "rows": rows, "query": null }).to_string();

    let stream = TcpStream::connect(addr).unwrap();
    stream.set_nodelay(true).unwrap(); // as browsers do
    stream
        .set_read_timeout(Some(Duration::from_secs(30)))
        .unwrap();
    let mut s = BufReader::new(stream);
    // Warm-up (first card flags, first connection work).
    let (status, first) = keep_alive_post(&mut s, "/api/get_cards", &body);
    assert_eq!(status, 200);
    assert!(
        first.len() > 2048,
        "the response must exceed the 1 KiB head buffer"
    );
    let mut slow = 0;
    for _ in 0..20 {
        let t = Instant::now();
        let (status, out) = keep_alive_post(&mut s, "/api/get_cards", &body);
        assert_eq!(status, 200);
        assert_eq!(out, first);
        if t.elapsed() >= Duration::from_millis(35) {
            slow += 1;
        }
    }
    assert!(
        slow <= 4,
        "{slow} of 20 kept-alive calls took 35 ms or more"
    );
    let v: serde_json::Value = serde_json::from_slice(&first).unwrap();
    assert_eq!(v["cards"].as_array().unwrap().len(), rows.len());

    drop(s);
    stop.stop();
    th.join().unwrap();
}
