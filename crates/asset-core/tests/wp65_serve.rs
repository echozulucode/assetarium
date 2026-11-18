//! WP-65 L3: the `pack` protocol refuses files above `MAX_SERVE_BYTES` (413) and answers one
//! `Range: bytes=` range with 206 (416 when unsatisfiable). Synthetic files only.
use asset_core::paths::{parse_range, serve_pack_request, ByteRange, Roots, MAX_SERVE_BYTES};
use asset_core::types::PackId;
use http::{header, Request, Response};

const ORIGIN: &str = "http://tauri.localhost";

struct Fx {
    roots: Roots,
    _td: tempfile::TempDir,
}

fn fixture() -> Fx {
    let td = tempfile::tempdir().unwrap();
    let pack = td.path().canonicalize().unwrap().join("pack");
    std::fs::create_dir_all(&pack).unwrap();
    std::fs::write(pack.join("clip.ogg"), b"0123456789").unwrap();
    // Sparse: no disk space is used for the length.
    let big = std::fs::File::create(pack.join("huge.wav")).unwrap();
    big.set_len(MAX_SERVE_BYTES + 1).unwrap();
    let edge = std::fs::File::create(pack.join("edge.wav")).unwrap();
    edge.set_len(MAX_SERVE_BYTES).unwrap();
    Fx {
        roots: Roots::from_map([("p1".parse::<PackId>().unwrap(), pack)]),
        _td: td,
    }
}

fn call(f: &Fx, method: &str, path: &str, range: Option<&str>) -> Response<Vec<u8>> {
    let mut b = Request::builder()
        .method(method)
        .uri(format!("http://pack.localhost{path}"));
    if let Some(r) = range {
        b = b.header(header::RANGE, r);
    }
    serve_pack_request(&f.roots, ORIGIN, b.body(vec![]).unwrap())
}

fn h(r: &Response<Vec<u8>>, name: header::HeaderName) -> Option<&str> {
    r.headers().get(name).and_then(|v| v.to_str().ok())
}

#[test]
fn files_above_the_cap_are_413() {
    let f = fixture();
    for m in ["GET", "HEAD"] {
        let r = call(&f, m, "/p1/huge.wav", None);
        assert_eq!(r.status().as_u16(), 413, "{m}");
        assert_eq!(h(&r, header::ACCESS_CONTROL_ALLOW_ORIGIN), Some(ORIGIN));
        assert_eq!(h(&r, header::X_CONTENT_TYPE_OPTIONS), Some("nosniff"));
    }
    // A range of a refused file is refused too (the cap is per file, not per response).
    assert_eq!(
        call(&f, "GET", "/p1/huge.wav", Some("bytes=0-9"))
            .status()
            .as_u16(),
        413
    );
    // Exactly the cap is served (HEAD only: the body would be 512 MiB).
    let r = call(&f, "HEAD", "/p1/edge.wav", None);
    assert_eq!(r.status().as_u16(), 200);
    assert_eq!(
        h(&r, header::CONTENT_LENGTH),
        Some(MAX_SERVE_BYTES.to_string().as_str())
    );
}

#[test]
fn whole_file_says_accept_ranges() {
    let f = fixture();
    let r = call(&f, "GET", "/p1/clip.ogg", None);
    assert_eq!(r.status().as_u16(), 200);
    assert_eq!(r.body(), b"0123456789");
    assert_eq!(h(&r, header::ACCEPT_RANGES), Some("bytes"));
    assert_eq!(h(&r, header::CONTENT_RANGE), None);
    let r = call(&f, "HEAD", "/p1/clip.ogg", Some("bytes=0-1"));
    assert_eq!(r.status().as_u16(), 200, "HEAD ignores Range");
    assert_eq!(h(&r, header::CONTENT_LENGTH), Some("10"));
}

#[test]
fn single_ranges_are_206() {
    let f = fixture();
    for (range, body, cr) in [
        ("bytes=2-5", &b"2345"[..], "bytes 2-5/10"),
        ("bytes=7-", b"789", "bytes 7-9/10"),
        ("bytes=-3", b"789", "bytes 7-9/10"),
        ("bytes=-50", b"0123456789", "bytes 0-9/10"),
        ("bytes=8-100", b"89", "bytes 8-9/10"),
        ("bytes=0-0", b"0", "bytes 0-0/10"),
    ] {
        let r = call(&f, "GET", "/p1/clip.ogg", Some(range));
        assert_eq!(r.status().as_u16(), 206, "{range}");
        assert_eq!(r.body(), body, "{range}");
        assert_eq!(h(&r, header::CONTENT_RANGE), Some(cr), "{range}");
        assert_eq!(
            h(&r, header::CONTENT_LENGTH),
            Some(body.len().to_string().as_str()),
            "{range}"
        );
        assert_eq!(h(&r, header::CONTENT_TYPE), Some("audio/ogg"));
        assert_eq!(h(&r, header::ACCESS_CONTROL_ALLOW_ORIGIN), Some(ORIGIN));
    }
}

#[test]
fn unsatisfiable_is_416_and_odd_ranges_are_ignored() {
    let f = fixture();
    for range in ["bytes=10-", "bytes=99-100", "bytes=-0"] {
        let r = call(&f, "GET", "/p1/clip.ogg", Some(range));
        assert_eq!(r.status().as_u16(), 416, "{range}");
        assert_eq!(h(&r, header::CONTENT_RANGE), Some("bytes */10"), "{range}");
    }
    for range in [
        "bytes=0-1,4-5",
        "bytes=5-2",
        "items=0-1",
        "bytes=a-b",
        "bytes=-",
        "bytes=+1-2",
        "bytes=99999999999999999999-",
    ] {
        let r = call(&f, "GET", "/p1/clip.ogg", Some(range));
        assert_eq!(r.status().as_u16(), 200, "{range}");
        assert_eq!(r.body(), b"0123456789", "{range}");
    }
    // Error statuses are unchanged by a Range header.
    assert_eq!(
        call(&f, "GET", "/p1/missing.ogg", Some("bytes=0-1"))
            .status()
            .as_u16(),
        404
    );
}

#[test]
fn parse_range_table() {
    assert_eq!(parse_range("bytes=0-", 0), Some(ByteRange::Unsatisfiable));
    assert_eq!(parse_range("bytes=-5", 0), Some(ByteRange::Unsatisfiable));
    assert_eq!(
        parse_range(" bytes= 1 - 2 ", 5),
        Some(ByteRange::Span(1, 2))
    );
    assert_eq!(parse_range("bytes=1-2", 5), Some(ByteRange::Span(1, 2)));
    assert_eq!(parse_range("bytes=1-2, 3-4", 5), None);
}
