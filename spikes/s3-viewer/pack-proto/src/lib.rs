//! WP-S3 spike: `pack` protocol handler.
//!
//! URL contract: `http://pack.localhost/{pack_id}/{pack-relative path, percent-encoded per segment}`
//! (Linux/macOS Tauri: `pack://localhost/...`). Same code runs in Tauri and in the emulator.
//!
//! Steps: (1) split on raw `/`, percent-decode each segment once; (2) reject bad segments;
//! (3) join to the pack root, canonicalize, require prefix of canonical root (403), missing (404);
//! (4) MIME by extension; (5) GET and HEAD only; (6) CORS header = configured page origin.

use http::{header, Method, Request, Response, StatusCode};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub struct PackRoots {
    roots: HashMap<String, PathBuf>, // id -> canonical root
    origin: String,                  // value for Access-Control-Allow-Origin
}

impl PackRoots {
    /// Roots are canonicalized once here; a root that does not exist is an error.
    pub fn new<I, S>(roots: I, origin: &str) -> std::io::Result<Self>
    where
        I: IntoIterator<Item = (S, PathBuf)>,
        S: Into<String>,
    {
        let mut m = HashMap::new();
        for (id, p) in roots {
            m.insert(id.into(), p.canonicalize()?);
        }
        Ok(Self { roots: m, origin: origin.to_string() })
    }

    pub fn serve(&self, req: Request<Vec<u8>>) -> Response<Vec<u8>> {
        let head = match *req.method() {
            Method::GET => false,
            Method::HEAD => true,
            _ => return self.err(StatusCode::METHOD_NOT_ALLOWED, "method not allowed"),
        };
        let (status, body, mime) = match self.resolve_and_read(req.uri().path(), head) {
            Ok(x) => x,
            Err((s, m)) => return self.err(s, m),
        };
        let len = body.1;
        // No Cross-Origin-Resource-Policy header: the CORS header covers the cross-origin fetch.
        // (Playwright still reports some streamed fetches as net::ERR_ABORTED with or without CORP; see report.)
        Response::builder()
            .status(status)
            .header(header::CONTENT_TYPE, mime)
            .header(header::CONTENT_LENGTH, len.to_string())
            .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, &self.origin)
            .header(header::VARY, "Origin")
            .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
            .header(header::CACHE_CONTROL, "no-store")
            .body(body.0)
            .unwrap()
    }

    #[allow(clippy::type_complexity)]
    fn resolve_and_read(
        &self,
        path: &str,
        head: bool,
    ) -> Result<(StatusCode, (Vec<u8>, usize), &'static str), (StatusCode, &'static str)> {
        let rest = path.strip_prefix('/').ok_or((StatusCode::FORBIDDEN, "bad path"))?;
        let mut segs: Vec<String> = Vec::new();
        for raw in rest.split('/') {
            let s = percent_decode_once(raw).ok_or((StatusCode::BAD_REQUEST, "bad percent-encoding"))?;
            check_segment(&s).map_err(|m| (StatusCode::FORBIDDEN, m))?;
            segs.push(s);
        }
        if segs.len() < 2 {
            return Err((StatusCode::NOT_FOUND, "no file"));
        }
        let root = self.roots.get(&segs[0]).ok_or((StatusCode::NOT_FOUND, "unknown pack"))?;
        let mut target = root.clone();
        for s in &segs[1..] {
            target.push(s);
        }
        let canon = match target.canonicalize() {
            Ok(c) => c,
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                return Err((StatusCode::FORBIDDEN, "denied"))
            }
            Err(_) => return Err((StatusCode::NOT_FOUND, "not found")),
        };
        if !canon.starts_with(root) {
            return Err((StatusCode::FORBIDDEN, "outside pack"));
        }
        let md = std::fs::metadata(&canon).map_err(|_| (StatusCode::NOT_FOUND, "not found"))?;
        if !md.is_file() {
            return Err((StatusCode::NOT_FOUND, "not a file"));
        }
        let mime = mime_for(&canon).ok_or((StatusCode::UNSUPPORTED_MEDIA_TYPE, "unsupported type"))?;
        let len = md.len() as usize;
        let data = if head { Vec::new() } else { std::fs::read(&canon).map_err(|_| (StatusCode::NOT_FOUND, "read failed"))? };
        Ok((StatusCode::OK, (data, len), mime))
    }

    fn err(&self, s: StatusCode, msg: &'static str) -> Response<Vec<u8>> {
        let mut b = Response::builder()
            .status(s)
            .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
            .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, &self.origin)
            .header(header::CACHE_CONTROL, "no-store");
        if s == StatusCode::METHOD_NOT_ALLOWED {
            b = b.header(header::ALLOW, "GET, HEAD");
        }
        b.body(msg.as_bytes().to_vec()).unwrap()
    }
}

/// Decode `%XX` once. Returns None on malformed escapes or non-UTF-8 result.
pub fn percent_decode_once(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let h = u8::from_str_radix(s.get(i + 1..i + 3)?, 16).ok()?;
            out.push(h);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

const WIN_RESERVED: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9", "LPT1", "LPT2",
    "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Step 2. WP list: empty, `.`, `..`, `\`, `:`, NUL. Extras (cheap, cross-platform):
/// `/` after decoding, other control chars, `<>"|?*`, trailing dot or space, Windows device names.
pub fn check_segment(s: &str) -> Result<(), &'static str> {
    if s.is_empty() {
        return Err("empty segment");
    }
    if s == "." || s == ".." {
        return Err("dot segment");
    }
    for c in s.chars() {
        match c {
            '\\' => return Err("backslash"),
            ':' => return Err("colon"),
            '/' => return Err("encoded slash"),
            '\0' => return Err("NUL"),
            c if (c as u32) < 0x20 => return Err("control char"),
            '<' | '>' | '"' | '|' | '?' | '*' => return Err("reserved char"),
            _ => {}
        }
    }
    if s.ends_with('.') || s.ends_with(' ') {
        return Err("trailing dot or space");
    }
    let stem = s.split('.').next().unwrap_or("").to_ascii_uppercase();
    if WIN_RESERVED.contains(&stem.as_str()) {
        return Err("windows device name");
    }
    Ok(())
}

pub fn mime_for(p: &Path) -> Option<&'static str> {
    let ext = p.extension()?.to_str()?.to_ascii_lowercase();
    Some(match ext.as_str() {
        "glb" => "model/gltf-binary",
        "gltf" => "model/gltf+json",
        "bin" => "application/octet-stream",
        "fbx" => "application/octet-stream",
        "obj" => "text/plain; charset=utf-8",
        "mtl" => "text/plain; charset=utf-8",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmpdir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("packproto-{}-{}", tag, std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    struct Fx {
        h: PackRoots,
        base: PathBuf,
    }
    fn fixture(tag: &str) -> Fx {
        let base = tmpdir(tag);
        let pack = base.join("pack one v1.0");
        std::fs::create_dir_all(pack.join("Sub Dir 2.0")).unwrap();
        std::fs::write(pack.join("Sub Dir 2.0/a b.c.glb"), b"GLB!").unwrap();
        std::fs::write(pack.join("x.bin"), b"BIN").unwrap();
        std::fs::write(pack.join("raw.dat"), b"?").unwrap();
        std::fs::write(base.join("secret.png"), b"SECRET").unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(base.join("secret.png"), pack.join("link.png")).unwrap();
            std::os::unix::fs::symlink(&base, pack.join("linkdir")).unwrap();
        }
        let h = PackRoots::new([("p1", pack)], "http://tauri.localhost").unwrap();
        Fx { h, base }
    }
    fn get(f: &Fx, path: &str) -> Response<Vec<u8>> {
        f.h.serve(Request::builder().method("GET").uri(format!("http://pack.localhost{path}")).body(vec![]).unwrap())
    }

    #[test]
    fn ok_with_spaces_dots_and_cors() {
        let f = fixture("ok");
        let r = get(&f, "/p1/Sub%20Dir%202.0/a%20b.c.glb");
        assert_eq!(r.status(), 200);
        assert_eq!(r.body(), b"GLB!");
        assert_eq!(r.headers()[header::CONTENT_TYPE], "model/gltf-binary");
        assert_eq!(r.headers()[header::ACCESS_CONTROL_ALLOW_ORIGIN], "http://tauri.localhost");
        assert_eq!(get(&f, "/p1/x.bin").status(), 200);
        assert_eq!(get(&f, "/p1/x.bin?v=1").status(), 200);
    }

    #[test]
    fn head_and_methods() {
        let f = fixture("head");
        let r = f.h.serve(Request::builder().method("HEAD").uri("http://pack.localhost/p1/x.bin").body(vec![]).unwrap());
        assert_eq!(r.status(), 200);
        assert!(r.body().is_empty());
        assert_eq!(r.headers()[header::CONTENT_LENGTH], "3");
        let r = f.h.serve(Request::builder().method("POST").uri("http://pack.localhost/p1/x.bin").body(vec![]).unwrap());
        assert_eq!(r.status(), 405);
    }

    #[test]
    fn traversal_and_hostile_paths_are_never_200() {
        let f = fixture("sec");
        let cases = [
            "/p1/..%2fsecret.png", "/p1/../secret.png", "/p1/%2e%2e/secret.png", "/p1/%2E%2e/secret.png",
            "/p1/%5c..%5csecret.png", "/p1/%5c..", "/etc/passwd", "/p1/C:%5cWindows", "/p1/C:/Windows/win.ini",
            "/p1/%5c%5cserver%5cshare", "//x/y", "/p1//x.bin", "/p1/x.bin%00.png", "/p1/%00", "/nope/x.bin", "/p1/",
            "/p1", "/", "/p1/x.bin/", "/p1/x.bin.", "/p1/x.bin%20", "/p1/CON", "/p1/nul.png", "/p1/x.bin::$DATA",
            "/p1/%252e%252e/secret.png", "/p1/a%2fb", "/p1/%zz", "/p1/%ff.png", "/p1/raw.dat", "/p1/Sub%20Dir%202.0",
        ];
        for c in cases {
            let s = get(&f, c).status().as_u16();
            assert!(matches!(s, 400 | 403 | 404 | 415), "{c} -> {s}");
        }
        assert_eq!(get(&f, "/p1/..%2fsecret.png").status(), 403);
        assert_eq!(get(&f, "/nope/x.bin").status(), 404);
        assert_eq!(get(&f, "/p1/raw.dat").status(), 415);
    }

    #[cfg(unix)]
    #[test]
    fn symlink_escape_is_403() {
        let f = fixture("sym");
        assert_eq!(get(&f, "/p1/link.png").status(), 403);
        assert_eq!(get(&f, "/p1/linkdir/secret.png").status(), 403);
        let _ = &f.base;
    }

    #[test]
    fn decode_once() {
        assert_eq!(percent_decode_once("a%20b").as_deref(), Some("a b"));
        assert_eq!(percent_decode_once("%252e").as_deref(), Some("%2e"));
        assert_eq!(percent_decode_once("%"), None);
        assert_eq!(percent_decode_once("%ff"), None);
    }
}
