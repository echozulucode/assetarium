//! WP-15: `serve_pack_request` against the §3 S3 probe table.
use asset_core::paths::{serve_pack_request, Roots};
use asset_core::types::PackId;
use http::{header, Request, Response};
use std::path::{Path, PathBuf};

const ORIGIN: &str = "http://tauri.localhost";

struct Fx {
    roots: Roots,
    _td: tempfile::TempDir,
    pack_dir: PathBuf,
}

fn fixture() -> Fx {
    let td = tempfile::tempdir().unwrap();
    let base = td.path().canonicalize().unwrap();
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
    let roots = Roots::from_map([("p1".parse::<PackId>().unwrap(), pack.clone())]);
    Fx {
        roots,
        _td: td,
        pack_dir: pack,
    }
}

fn call(f: &Fx, method: &str, path: &str) -> Response<Vec<u8>> {
    let req = Request::builder()
        .method(method)
        .uri(format!("http://pack.localhost{path}"))
        .body(vec![])
        .unwrap();
    serve_pack_request(&f.roots, ORIGIN, req)
}
fn get(f: &Fx, path: &str) -> u16 {
    call(f, "GET", path).status().as_u16()
}

#[test]
fn probe_table_decode_400() {
    let f = fixture();
    for p in ["/p1/%zz", "/p1/%ff.png"] {
        assert_eq!(get(&f, p), 400, "{p}");
    }
}

#[test]
fn probe_table_relpath_403() {
    let f = fixture();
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
        assert_eq!(get(&f, p), 403, "{p}");
    }
}

#[test]
fn probe_table_lookup_and_canonicalize_404() {
    let f = fixture();
    for p in [
        "/etc/passwd",
        "/nope/x.bin",
        "/p1",
        "/p1/%252e%252e/secret.png",
        "/p1/Sub%20Dir%202.0",
        "/p1/missing.png",
    ] {
        assert_eq!(get(&f, p), 404, "{p}");
    }
}

#[test]
fn probe_table_mime_415() {
    let f = fixture();
    assert_eq!(get(&f, "/p1/raw.dat"), 415);
}

#[cfg(unix)]
#[test]
fn probe_table_symlink_escapes_403() {
    let f = fixture();
    assert_eq!(get(&f, "/p1/link.png"), 403);
    assert_eq!(get(&f, "/p1/linkdir/secret.png"), 403);
}

#[test]
fn never_200_for_any_probe() {
    let f = fixture();
    for p in [
        "/p1/..%2fsecret.png",
        "/p1/%5c..",
        "/p1/%2e%2e/secret.png",
        "/p1/x.bin::$DATA",
        "/p1/%252e%252e/secret.png",
        "/p1/a%2fb",
        "/p1/%+f",
    ] {
        assert!(!matches!(get(&f, p), 200), "{p}");
    }
}

#[test]
fn ok_with_spaces_dots_and_headers() {
    let f = fixture();
    let r = call(&f, "GET", "/p1/Sub%20Dir%202.0/a%20b.c.glb");
    assert_eq!(r.status(), 200);
    assert_eq!(r.body(), b"GLB!");
    let h = r.headers();
    assert_eq!(h[header::CONTENT_TYPE], "model/gltf-binary");
    assert_eq!(h[header::CONTENT_LENGTH], "4");
    assert_eq!(h[header::ACCESS_CONTROL_ALLOW_ORIGIN], ORIGIN);
    assert_eq!(h[header::VARY], "Origin");
    assert_eq!(h[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
    let r = call(&f, "GET", "/p1/x.bin?v=1");
    assert_eq!(r.status(), 200);
    assert_eq!(r.body(), b"BIN");
    assert_eq!(
        r.headers()[header::CONTENT_TYPE],
        "application/octet-stream"
    );
}

#[test]
fn bytes_identical_to_source() {
    let f = fixture();
    let data: Vec<u8> = (0..=255u8).cycle().take(70_000).collect();
    std::fs::write(f.pack_dir.join("big file.PNG"), &data).unwrap();
    let r = call(&f, "GET", "/p1/big%20file.PNG");
    assert_eq!(r.status(), 200);
    assert_eq!(r.body(), &data);
    assert_eq!(r.headers()[header::CONTENT_TYPE], "image/png");
    assert_eq!(r.headers()[header::CONTENT_LENGTH], "70000");
}

#[test]
fn mime_allow_list() {
    let f = fixture();
    for (name, mime) in [
        ("a.glb", "model/gltf-binary"),
        ("a.gltf", "model/gltf+json"),
        ("a.bin", "application/octet-stream"),
        ("a.fbx", "application/octet-stream"),
        ("a.obj", "text/plain; charset=utf-8"),
        ("a.mtl", "text/plain; charset=utf-8"),
        ("a.png", "image/png"),
        ("a.jpg", "image/jpeg"),
        ("a.JPEG", "image/jpeg"),
        ("a.webp", "image/webp"),
        ("a.wav", "audio/wav"),
        ("a.ogg", "audio/ogg"),
        ("a.mp3", "audio/mpeg"),
        ("a.ttf", "font/ttf"),
        ("a.xml", "text/plain; charset=utf-8"),
        ("a.json", "text/plain; charset=utf-8"),
    ] {
        std::fs::write(f.pack_dir.join(name), b"x").unwrap();
        let r = call(&f, "GET", &format!("/p1/{name}"));
        assert_eq!(r.status(), 200, "{name}");
        assert_eq!(r.headers()[header::CONTENT_TYPE], mime, "{name}");
    }
    for name in ["a.svg", "a.html", "a.js", "noext"] {
        std::fs::write(f.pack_dir.join(name), b"x").unwrap();
        assert_eq!(get(&f, &format!("/p1/{name}")), 415, "{name}");
    }
}

#[test]
fn head_and_methods() {
    let f = fixture();
    let r = call(&f, "HEAD", "/p1/x.bin");
    assert_eq!(r.status(), 200);
    assert!(r.body().is_empty());
    assert_eq!(r.headers()[header::CONTENT_LENGTH], "3");
    assert_eq!(
        r.headers()[header::CONTENT_TYPE],
        "application/octet-stream"
    );
    for m in ["POST", "PUT", "DELETE", "OPTIONS", "PATCH"] {
        let r = call(&f, m, "/p1/x.bin");
        assert_eq!(r.status(), 405, "{m}");
        assert_eq!(r.headers()[header::ALLOW], "GET, HEAD");
    }
}

#[test]
fn error_responses_carry_cors_and_nosniff() {
    let f = fixture();
    let r = call(&f, "GET", "/p1/..%2fsecret.png");
    assert_eq!(r.status(), 403);
    assert_eq!(r.headers()[header::ACCESS_CONTROL_ALLOW_ORIGIN], ORIGIN);
    assert_eq!(r.headers()[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
}

#[test]
fn vanished_root_is_404() {
    let td = tempfile::tempdir().unwrap();
    let gone = td.path().join("gone");
    let f = Fx {
        roots: Roots::from_map([("p1".parse().unwrap(), gone)]),
        _td: td,
        pack_dir: PathBuf::new(),
    };
    assert_eq!(get(&f, "/p1/x.bin"), 404);
    let _ = Path::new("");
}

#[cfg(windows)]
#[test]
fn windows_long_path_is_served() {
    let f = fixture();
    let mut d = f.pack_dir.clone();
    for _ in 0..12 {
        d.push("d".repeat(30));
    }
    // Verbatim prefix lifts the 260 limit.
    let verbatim = d; // fixture() already canonicalized the root.
    std::fs::create_dir_all(&verbatim).unwrap();
    std::fs::write(verbatim.join("deep.png"), b"DEEP").unwrap();
    let url = format!("/p1/{}/deep.png", vec!["d".repeat(30); 12].join("/"));
    let r = call(&f, "GET", &url);
    assert_eq!(r.status(), 200);
    assert_eq!(r.body(), b"DEEP");
}
