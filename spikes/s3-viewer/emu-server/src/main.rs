//! WP-S3 emulator: Host-routed tiny_http server.
//!   Host tauri.localhost -> static files from --viewer (CSP header on html)
//!   Host pack.localhost  -> pack_proto::PackRoots::serve (the code Tauri will run)
//!   /__mark/<label> on the tauri host appends a marker line to the NDJSON log.
//! usage: emu-server --port N --viewer DIR --origin http://tauri.localhost --pack id=DIR ... --log FILE [--csp STR]
use pack_proto::PackRoots;
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

const DEFAULT_CSP: &str = "default-src 'self'; script-src 'self' 'sha256-LISC2v1R94i6G5TO2ZfX7kL9O6LzktVbLzzZapzId28='; connect-src 'self' blob: http://pack.localhost; img-src 'self' blob: data: http://pack.localhost; style-src 'self'";

fn esc(s: &str) -> String {
    let mut o = String::new();
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o
}

fn main() {
    let mut port = 8123u16;
    let mut viewer = PathBuf::from("viewer");
    let mut origin = "http://tauri.localhost".to_string();
    let mut packs: Vec<(String, PathBuf)> = vec![];
    let mut log = PathBuf::from("requests.ndjson");
    let mut csp = DEFAULT_CSP.to_string();
    let a: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    while i < a.len() {
        match a[i].as_str() {
            "--port" => { port = a[i + 1].parse().unwrap(); i += 2 }
            "--viewer" => { viewer = a[i + 1].clone().into(); i += 2 }
            "--origin" => { origin = a[i + 1].clone(); i += 2 }
            "--log" => { log = a[i + 1].clone().into(); i += 2 }
            "--csp" => { csp = a[i + 1].clone(); i += 2 }
            "--pack" => {
                let (k, v) = a[i + 1].split_once('=').expect("--pack id=dir");
                packs.push((k.to_string(), v.into()));
                i += 2
            }
            x => panic!("unknown arg {x}"),
        }
    }
    let viewer = viewer.canonicalize().expect("viewer dir");
    let roots = Arc::new(PackRoots::new(packs, &origin).expect("pack roots"));
    let logf = Arc::new(Mutex::new(std::fs::File::create(&log).expect("log")));
    let server = Arc::new(tiny_http::Server::http(format!("127.0.0.1:{port}")).expect("bind"));
    eprintln!("emu-server listening on 127.0.0.1:{port}");
    let mut hs = vec![];
    for _ in 0..4 {
        let (server, roots, logf, viewer, csp) = (server.clone(), roots.clone(), logf.clone(), viewer.clone(), csp.clone());
        hs.push(std::thread::spawn(move || {
            for rq in server.incoming_requests() {
                let host = rq.headers().iter().find(|h| h.field.equiv("Host")).map(|h| h.value.as_str().to_string()).unwrap_or_default();
                let host = host.split(':').next().unwrap_or("").to_ascii_lowercase();
                let hdr = |n: &str| rq.headers().iter().find(|h| h.field.as_str().as_str().eq_ignore_ascii_case(n)).map(|h| h.value.as_str().to_string());
                let range = hdr("Range");
                let origin_h = hdr("Origin");
                let method = rq.method().as_str().to_string();
                let raw = rq.url().to_string();
                let ts = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis();
                let (status, bytes);
                if host == "pack.localhost" {
                    let uri = format!("http://pack.localhost{raw}");
                    let resp = match http::Request::builder().method(method.as_str()).uri(uri).body(Vec::new()) {
                        Ok(req) => roots.serve(req),
                        Err(_) => http::Response::builder().status(400).body(b"bad uri".to_vec()).unwrap(),
                    };
                    status = resp.status().as_u16();
                    bytes = resp.body().len();
                    let mut r = tiny_http::Response::from_data(resp.body().clone()).with_status_code(status);
                    for (k, v) in resp.headers() {
                        if k.as_str() == "content-length" { continue; }
                        r.add_header(tiny_http::Header::from_bytes(k.as_str().as_bytes(), v.as_bytes()).unwrap());
                    }
                    let _ = if method == "HEAD" {
                        // tiny_http drops the body for HEAD itself
                        rq.respond(r)
                    } else { rq.respond(r) };
                } else if host == "tauri.localhost" {
                    if let Some(label) = raw.strip_prefix("/__mark/") {
                        let _ = writeln!(logf.lock().unwrap(), "{{\"ts\":{ts},\"mark\":\"{}\"}}", esc(label));
                        let _ = rq.respond(tiny_http::Response::from_string("ok"));
                        continue;
                    }
                    let p = raw.split('?').next().unwrap();
                    let p = if p == "/" { "/index.html" } else { p };
                    let rel = p.trim_start_matches('/');
                    let f = viewer.join(rel).canonicalize();
                    let (st, data, ct) = match f {
                        Ok(f) if f.starts_with(&viewer) && f.is_file() => {
                            let ct = match f.extension().and_then(|e| e.to_str()) {
                                Some("html") => "text/html; charset=utf-8", Some("js") | Some("mjs") => "text/javascript",
                                Some("css") => "text/css", Some("json") => "application/json", _ => "application/octet-stream" };
                            (200, std::fs::read(&f).unwrap(), ct)
                        }
                        _ => (404, b"not found".to_vec(), "text/plain"),
                    };
                    status = st;
                    bytes = data.len();
                    let mut r = tiny_http::Response::from_data(data).with_status_code(st);
                    r.add_header(tiny_http::Header::from_bytes("Content-Type", ct).unwrap());
                    r.add_header(tiny_http::Header::from_bytes("Cache-Control", "no-store").unwrap());
                    if ct.starts_with("text/html") {
                        r.add_header(tiny_http::Header::from_bytes("Content-Security-Policy", csp.as_str()).unwrap());
                    }
                    let _ = rq.respond(r);
                } else {
                    status = 404;
                    bytes = 0;
                    let _ = rq.respond(tiny_http::Response::from_string("unknown host").with_status_code(404));
                }
                let _ = writeln!(
                    logf.lock().unwrap(),
                    "{{\"ts\":{ts},\"host\":\"{}\",\"method\":\"{}\",\"path\":\"{}\",\"status\":{status},\"bytes\":{bytes},\"range\":{},\"origin\":{}}}",
                    esc(&host), esc(&method), esc(&raw),
                    range.map(|r| format!("\"{}\"", esc(&r))).unwrap_or("null".into()),
                    origin_h.map(|r| format!("\"{}\"", esc(&r))).unwrap_or("null".into())
                );
            }
        }));
    }
    for h in hs { let _ = h.join(); }
}
