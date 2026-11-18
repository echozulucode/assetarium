//! Dev bridge (§19.5.9): the app's commands and protocols over HTTP on 127.0.0.1 so the React UI
//! runs against a real catalog in a plain browser (Linux container, Playwright screenshots, the
//! VM). Not shipped in the installer. Owner: WP-61.
//!
//! Routes: `POST /api/{command}` (JSON args -> JSON, or bytes for `search`);
//! `GET /api/events?after=N` (long-poll, 25 s, returns `{next, events}`);
//! `GET /pack/{pack}/{rel}`; `GET /thumb/{id}/{size}`. CORS: only `allow_origin`. Binds loopback
//! only; refuses any other host. Write commands (`set_catalog`, `import_into_project`,
//! `tag_assets`, `update_settings`) only with `allow_writes`.
//!
//! Errors are `{kind, message}` JSON with a status per kind (400 invalid, 403 denied, 404
//! not_found, 409 stale, 415 a POST without `Content-Type: application/json`, 501 unsupported, 503 no_catalog/unavailable, 500 otherwise). A request
//! whose `Host` is not this loopback address (DNS rebinding) or whose `Origin` is not the allowed
//! one gets 403 before anything else runs, and so does (WP-65 L4) a browser request marked
//! `Sec-Fetch-Site: cross-site` without the allowed `Origin` (a foreign page's `<img>` or
//! `<audio>`), and any `/api/*` request without the allowed `Origin` (the UI's `fetch` always
//! sends it: the dev page and the bridge are different origins). `/pack` forwards `Range`.

use std::io::{Cursor, Read, Write};
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use crate::commands::{dispatch, Reply, WRITE_COMMANDS};
use crate::{AppCore, AppError};

#[derive(Clone, Debug)]
pub struct BridgeOptions {
    /// `127.0.0.1:1430`
    pub addr: String,
    /// Vite dev origin, `http://localhost:1420`.
    pub allow_origin: String,
    pub allow_writes: bool,
}

/// Request bodies above this are refused (the largest real one is a 200-row `get_cards`).
const MAX_BODY: u64 = 8 << 20;
/// Long-poll wait (§19.5.8).
pub const EVENTS_WAIT: Duration = Duration::from_secs(25);
/// Request threads (thumbnail misses answer from the pool; a long-poll holds one thread).
const WORKERS: usize = 16;

/// A bound bridge, not yet serving (tests read the ephemeral port first).
pub struct Bridge {
    server: Arc<tiny_http::Server>,
    core: Arc<AppCore>,
    opts: BridgeOptions,
    addr: SocketAddr,
}

/// Stops a running bridge (`run` returns).
#[derive(Clone)]
pub struct BridgeStop {
    server: Arc<tiny_http::Server>,
}

impl BridgeStop {
    pub fn stop(&self) {
        for _ in 0..WORKERS {
            self.server.unblock();
        }
    }
}

/// Check the options and bind. Only an IPv4 loopback literal is accepted (`127.0.0.1:1430`,
/// port 0 for an ephemeral port); a host name or any other interface is `denied`.
pub fn bind(core: Arc<AppCore>, opts: &BridgeOptions) -> Result<Bridge, AppError> {
    let addr: SocketAddr = opts.addr.parse().map_err(|_| {
        AppError::new(
            "invalid",
            format!(
                "--addr must be an IP address and port such as 127.0.0.1:1430 (got `{}`)",
                opts.addr.chars().take(64).collect::<String>()
            ),
        )
    })?;
    match addr.ip() {
        IpAddr::V4(ip) if ip.is_loopback() => {}
        other => {
            return Err(AppError::new(
                "denied",
                format!("the bridge binds the loopback address 127.0.0.1 only, not {other}"),
            ))
        }
    }
    let o = &opts.allow_origin;
    if !(o.starts_with("http://") || o.starts_with("https://"))
        || o.ends_with('/')
        || o.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(AppError::new(
            "invalid",
            "--origin must look like http://localhost:1420 (scheme, host, port; no path)",
        ));
    }
    let server = tiny_http::Server::http(addr)
        .map_err(|e| AppError::new("io", format!("cannot listen on {addr}: {e}")))?;
    let addr = server
        .server_addr()
        .to_ip()
        .ok_or_else(|| AppError::new("io", "not an IP listener"))?;
    Ok(Bridge {
        server: Arc::new(server),
        core,
        opts: opts.clone(),
        addr,
    })
}

impl Bridge {
    pub fn local_addr(&self) -> SocketAddr {
        self.addr
    }

    pub fn stopper(&self) -> BridgeStop {
        BridgeStop {
            server: self.server.clone(),
        }
    }

    /// Serve until stopped.
    pub fn run(self) {
        let ctx = Arc::new(Ctx {
            core: self.core,
            opts: self.opts,
            port: self.addr.port(),
        });
        let mut threads = Vec::new();
        for i in 0..WORKERS {
            let (server, ctx) = (self.server.clone(), ctx.clone());
            if let Ok(h) = std::thread::Builder::new()
                .name(format!("bridge-{i}"))
                .spawn(move || {
                    while let Ok(rq) = server.recv() {
                        handle(&ctx, rq);
                    }
                })
            {
                threads.push(h);
            }
        }
        for h in threads {
            let _ = h.join();
        }
    }
}

/// Blocks until the process ends.
pub fn serve(core: Arc<AppCore>, opts: &BridgeOptions) -> Result<(), AppError> {
    bind(core, opts)?.run();
    Ok(())
}

struct Ctx {
    core: Arc<AppCore>,
    opts: BridgeOptions,
    port: u16,
}

fn header(rq: &tiny_http::Request, name: &str) -> Option<String> {
    rq.headers()
        .iter()
        .find(|h| h.field.as_str().as_str().eq_ignore_ascii_case(name))
        .map(|h| h.value.as_str().to_owned())
}

fn hdr(name: &str, value: &str) -> Option<tiny_http::Header> {
    tiny_http::Header::from_bytes(name.as_bytes(), value.as_bytes()).ok()
}

/// Send `resp`; with `cors`, `Access-Control-Allow-Origin` is the allowed origin.
fn send(rq: tiny_http::Request, resp: http::Response<Vec<u8>>, cors: Option<&str>) {
    let head = rq.method() == &tiny_http::Method::Head;
    let status = resp.status().as_u16();
    let mut len = resp.body().len();
    let mut headers = Vec::new();
    for (k, v) in resp.headers() {
        let name = k.as_str();
        if name == "content-length" {
            if head {
                len = v.to_str().ok().and_then(|s| s.parse().ok()).unwrap_or(0);
            }
            continue;
        }
        if cors.is_some() && (name == "access-control-allow-origin" || name == "vary") {
            continue;
        }
        if let Ok(s) = v.to_str() {
            headers.extend(hdr(name, s));
        }
    }
    if let Some(o) = cors {
        headers.extend(hdr("Access-Control-Allow-Origin", o));
        headers.extend(hdr("Vary", "Origin"));
    }
    let r = tiny_http::Response::new(
        tiny_http::StatusCode(status),
        headers,
        Cursor::new(resp.into_body()),
        Some(len),
        None,
    );
    // One write per response (WP-66): `respond` writes the head through tiny_http's 1 KiB buffer
    // and then the body as a second small segment, which Nagle holds until the client's delayed
    // ACK (40 ms on Linux, up to 200 ms on Windows): every other call through the bridge took
    // 40 ms longer than the command. Head and body are buffered here and leave in one write.
    let version = rq.http_version().clone();
    let request_headers = rq.headers().to_vec();
    let cap = len.saturating_add(4096).min(SEND_BUFFER);
    let mut w = std::io::BufWriter::with_capacity(cap, rq.into_writer());
    if r.raw_print(&mut w, version, &request_headers, head, None)
        .is_ok()
    {
        let _ = w.flush();
    }
}

/// Largest response buffered whole before the first write (bigger `pack` files go in pieces of
/// this size, each far above a TCP segment, so Nagle does not hold them).
const SEND_BUFFER: usize = 1 << 20;

fn simple(status: u16, content_type: &str, body: Vec<u8>) -> http::Response<Vec<u8>> {
    let mut r = http::Response::new(body);
    *r.status_mut() = http::StatusCode::from_u16(status).unwrap_or(http::StatusCode::OK);
    if let Ok(v) = http::HeaderValue::from_str(content_type) {
        r.headers_mut().insert(http::header::CONTENT_TYPE, v);
    }
    r.headers_mut().insert(
        http::header::CACHE_CONTROL,
        http::HeaderValue::from_static("no-store"),
    );
    r.headers_mut().insert(
        http::header::X_CONTENT_TYPE_OPTIONS,
        http::HeaderValue::from_static("nosniff"),
    );
    r
}

fn status_of(kind: &str) -> u16 {
    match kind {
        "invalid" => 400,
        "denied" => 403,
        "not_found" => 404,
        "stale" => 409,
        "unsupported" => 501,
        "no_catalog" | "unavailable" => 503,
        _ => 500,
    }
}

fn error_json(e: &AppError) -> http::Response<Vec<u8>> {
    simple(
        status_of(&e.kind),
        "application/json",
        serde_json::to_vec(e).unwrap_or_default(),
    )
}

fn host_ok(host: Option<&str>, port: u16) -> bool {
    let Some(h) = host else { return false };
    let h = h.trim().to_ascii_lowercase();
    h == format!("127.0.0.1:{port}") || h == format!("localhost:{port}")
}

/// `http::Request` for the protocol handlers: the raw (still percent-encoded) path after the
/// route prefix, on the protocol's own host.
fn proto_request(
    method: &tiny_http::Method,
    host: &str,
    rest: &str,
    range: Option<&str>,
) -> Option<http::Request<Vec<u8>>> {
    let m = http::Method::from_bytes(method.as_str().as_bytes()).ok()?;
    let mut b = http::Request::builder()
        .method(m)
        .uri(format!("http://{host}/{rest}"));
    if let Some(r) = range {
        b = b.header(http::header::RANGE, r);
    }
    b.body(Vec::new()).ok()
}

fn handle(ctx: &Ctx, mut rq: tiny_http::Request) {
    let method = rq.method().clone();
    let url = rq.url().to_owned();
    if !host_ok(header(&rq, "Host").as_deref(), ctx.port) {
        return send(rq, simple(403, "text/plain", b"bad host".to_vec()), None);
    }
    let origin = header(&rq, "Origin");
    if origin
        .as_deref()
        .is_some_and(|o| o != ctx.opts.allow_origin)
    {
        return send(
            rq,
            simple(403, "text/plain", b"origin not allowed".to_vec()),
            None,
        );
    }
    let cors = origin.as_ref().map(|_| ctx.opts.allow_origin.as_str());
    let (path, query) = match url.split_once('?') {
        Some((p, q)) => (p.to_owned(), Some(q.to_owned())),
        None => (url.clone(), None),
    };
    // Past the check above, an `Origin` header is the allowed one.
    let cross_site =
        header(&rq, "Sec-Fetch-Site").is_some_and(|v| v.trim().eq_ignore_ascii_case("cross-site"));
    if cross_site && origin.is_none() {
        return send(
            rq,
            simple(403, "text/plain", b"cross-site request refused".to_vec()),
            None,
        );
    }
    if path.starts_with("/api/") && origin.is_none() {
        return send(
            rq,
            simple(
                403,
                "text/plain",
                b"/api needs the Origin header of the allowed page".to_vec(),
            ),
            None,
        );
    }

    if method == tiny_http::Method::Options {
        let mut r = simple(204, "text/plain", Vec::new());
        let h = r.headers_mut();
        h.insert(
            "access-control-allow-methods",
            http::HeaderValue::from_static("GET, HEAD, POST, OPTIONS"),
        );
        h.insert(
            "access-control-allow-headers",
            http::HeaderValue::from_static("content-type"),
        );
        h.insert(
            "access-control-max-age",
            http::HeaderValue::from_static("600"),
        );
        return send(rq, r, cors);
    }

    if path == "/api/events" {
        if method != tiny_http::Method::Get {
            return send(rq, simple(405, "text/plain", b"GET only".to_vec()), cors);
        }
        let after = query
            .as_deref()
            .and_then(|q| q.split('&').find_map(|kv| kv.strip_prefix("after=")))
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(0);
        let (next, events) = ctx.core.events_after(after, EVENTS_WAIT);
        let body = serde_json::json!({ "next": next, "events": events });
        return send(
            rq,
            simple(
                200,
                "application/json",
                serde_json::to_vec(&body).unwrap_or_default(),
            ),
            cors,
        );
    }

    if let Some(name) = path.strip_prefix("/api/") {
        if method != tiny_http::Method::Post {
            return send(rq, simple(405, "text/plain", b"POST only".to_vec()), cors);
        }
        let name = name.to_owned();
        // A cross-site form can send a POST without a preflight only with a simple content type:
        // requiring JSON closes that door even for a request with no Origin (WP-55 L8).
        let json_type = header(&rq, "Content-Type").is_some_and(|v| {
            v.split(';')
                .next()
                .is_some_and(|m| m.trim().eq_ignore_ascii_case("application/json"))
        });
        if !json_type {
            return send(
                rq,
                simple(
                    415,
                    "text/plain",
                    b"POST needs Content-Type: application/json".to_vec(),
                ),
                cors,
            );
        }
        if WRITE_COMMANDS.contains(&name.as_str()) && !ctx.opts.allow_writes {
            let e = AppError::new(
                "denied",
                format!("{name} writes files; start the bridge with --allow-writes"),
            );
            return send(rq, error_json(&e), cors);
        }
        let mut body = Vec::new();
        if rq
            .as_reader()
            .take(MAX_BODY + 1)
            .read_to_end(&mut body)
            .is_err()
            || body.len() as u64 > MAX_BODY
        {
            let e = AppError::new("invalid", "request body unreadable or too large");
            return send(rq, error_json(&e), cors);
        }
        let args: serde_json::Value = if body.iter().all(u8::is_ascii_whitespace) {
            serde_json::Value::Null
        } else {
            match serde_json::from_slice(&body) {
                Ok(v) => v,
                Err(e) => {
                    let e = AppError::new("invalid", format!("request body is not JSON: {e}"));
                    return send(rq, error_json(&e), cors);
                }
            }
        };
        let resp = match crate::commands::guarded(&name, || dispatch(&ctx.core, &name, &args)) {
            Ok(Reply::Json(v)) => simple(
                200,
                "application/json",
                serde_json::to_vec(&v).unwrap_or_default(),
            ),
            Ok(Reply::Bytes(b, mime)) => simple(200, mime, b),
            Err(e) => error_json(&e),
        };
        return send(rq, resp, cors);
    }

    if let Some(rest) = path.strip_prefix("/pack/") {
        let full = match &query {
            Some(q) => format!("{rest}?{q}"),
            None => rest.to_owned(),
        };
        let range = header(&rq, "Range");
        let resp = match proto_request(&method, "pack.localhost", &full, range.as_deref()) {
            Some(req) => crate::protocol::serve_pack(&ctx.core, &ctx.opts.allow_origin, req),
            None => simple(400, "text/plain", b"bad request".to_vec()),
        };
        return send(rq, resp, cors);
    }

    if let Some(rest) = path.strip_prefix("/thumb/") {
        let full = match &query {
            Some(q) => format!("{rest}?{q}"),
            None => rest.to_owned(),
        };
        let Some(req) = proto_request(&method, "thumb.localhost", &full, None) else {
            return send(rq, simple(400, "text/plain", b"bad request".to_vec()), cors);
        };
        let cors = cors.map(str::to_owned);
        crate::protocol::serve_thumb(
            &ctx.core,
            req,
            Box::new(move |resp| send(rq, resp, cors.as_deref())),
        );
        return;
    }

    send(
        rq,
        simple(404, "text/plain", b"no such route".to_vec()),
        cors,
    )
}
