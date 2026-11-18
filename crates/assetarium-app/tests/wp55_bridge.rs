//! WP-55 L8: the dev bridge refuses a POST that is not JSON, and a cross-origin one.

#[path = "fixtures/wp61/common.rs"]
mod common;

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::Arc;
use std::time::Duration;

use assetarium_app::bridge::{bind, BridgeOptions};
use common::*;

const ORIGIN: &str = "http://localhost:1420";

fn status(addr: SocketAddr, headers: &[(&str, &str)], body: &str) -> u16 {
    let mut s = TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
    let mut req =
        format!("POST /api/get_app_state HTTP/1.1\r\nConnection: close\r\nHost: {addr}\r\n");
    for (k, v) in headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    req.push_str(&format!("Content-Length: {}\r\n\r\n{body}", body.len()));
    s.write_all(req.as_bytes()).unwrap();
    let mut raw = Vec::new();
    s.read_to_end(&mut raw).unwrap();
    String::from_utf8_lossy(&raw)
        .split(' ')
        .nth(1)
        .unwrap()
        .parse()
        .unwrap()
}

#[test]
fn post_needs_json_content_type() {
    let fx = Fx::new();
    let fake = Arc::new(FakeThumbs::default());
    let core = fx.start(fx.hooks(fake), Arc::new(Quiet));
    let bridge = bind(
        core,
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

    // No Content-Type, a form type and a text type are all refused.
    assert_eq!(status(addr, &[("Origin", ORIGIN)], "{}"), 415);
    assert_eq!(
        status(
            addr,
            &[("Origin", ORIGIN), ("Content-Type", "text/plain")],
            "{}"
        ),
        415
    );
    assert_eq!(
        status(
            addr,
            &[
                ("Origin", ORIGIN),
                ("Content-Type", "application/x-www-form-urlencoded")
            ],
            "a=b"
        ),
        415
    );
    // JSON passes, with a parameter and in any case.
    assert_eq!(
        status(
            addr,
            &[("Origin", ORIGIN), ("Content-Type", "application/json")],
            "{}"
        ),
        200
    );
    assert_eq!(
        status(
            addr,
            &[
                ("Origin", ORIGIN),
                ("Content-Type", "Application/JSON; charset=utf-8")
            ],
            "{}"
        ),
        200
    );
    // WP-65 L4: without an Origin, /api is refused whatever the type.
    assert_eq!(
        status(addr, &[("Content-Type", "application/json")], "{}"),
        403
    );
    assert_eq!(status(addr, &[], "{}"), 403);
    // A foreign Origin is refused even with the right type.
    assert_eq!(
        status(
            addr,
            &[
                ("Origin", "http://evil.example"),
                ("Content-Type", "application/json")
            ],
            "{}"
        ),
        403
    );
    stop.stop();
    th.join().unwrap();
}
