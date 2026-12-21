//! Roots and resolve; shared with the `pack` protocol. Owner: WP-15. Contract: implementation-plan §8.
//!
//! `roots.toml` is machine-local: `assetarium = 1`, then `[packs.<pack>] path = '<folder>'`.
//! [`resolve`] is the single place a pack-relative path becomes a filesystem path; the `pack`
//! protocol handler [`serve_pack_request`] goes through it, so the two cannot drift.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::time::SystemTime;

use http::{header, HeaderValue, Method, Request, Response, StatusCode};
use serde::Deserialize;

use crate::error::{CoreError, PathError};
use crate::relpath::RelPath;
use crate::types::PackId;
use crate::yamlio;

#[derive(Debug, Clone)]
struct RootEntry {
    /// The path as written in `roots.toml`.
    configured: PathBuf,
    /// Canonical root, or `None` when the folder did not exist at load.
    canonical: Option<PathBuf>,
}

impl RootEntry {
    fn new(configured: PathBuf) -> Self {
        let canonical = configured.canonicalize().ok();
        Self {
            configured,
            canonical,
        }
    }
}

#[derive(Deserialize)]
struct RootsFile {
    #[serde(default)]
    packs: BTreeMap<String, PackEntry>,
}

#[derive(Deserialize)]
struct PackEntry {
    path: String,
}

/// Pack -> canonical root, from machine-local `roots.toml`.
#[derive(Debug, Clone, Default)]
pub struct Roots {
    packs: BTreeMap<PackId, RootEntry>,
    file: Option<PathBuf>,
    mtime: Option<SystemTime>,
}

fn file_mtime(file: &Path) -> Option<SystemTime> {
    std::fs::metadata(file).and_then(|m| m.modified()).ok()
}

impl Roots {
    /// Read `roots.toml`, refusing a newer `assetarium` version. Each root is canonicalized once;
    /// a root that is missing is recorded and reported as `RootMissing` on use. A `roots.toml`
    /// that does not exist yet loads as no roots (every pack is `UnknownPack`).
    pub fn load(file: &Path) -> Result<Self, CoreError> {
        let mtime = file_mtime(file);
        let parsed: RootsFile = match yamlio::load_toml(file) {
            Ok(p) => p,
            Err(CoreError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => RootsFile {
                packs: BTreeMap::new(),
            },
            Err(e) => return Err(e),
        };
        let mut packs = BTreeMap::new();
        for (k, v) in parsed.packs {
            let id = PackId::from_str(&k)
                .map_err(|e| CoreError::Invalid(format!("roots.toml: bad pack id {k:?}: {e}")))?;
            let path = PathBuf::from(&v.path);
            if !path.is_absolute() {
                // A relative root would resolve against whatever the working directory is.
                return Err(CoreError::Invalid(format!(
                    "roots.toml: root of pack {k} is not an absolute path: {:?}",
                    v.path.chars().take(200).collect::<String>()
                )));
            }
            packs.insert(id, RootEntry::new(path));
        }
        Ok(Self {
            packs,
            file: Some(file.to_path_buf()),
            mtime,
        })
    }

    /// Build roots in memory (tests, fixtures). Not backed by a file.
    pub fn from_map(map: impl IntoIterator<Item = (PackId, PathBuf)>) -> Self {
        Self {
            packs: map
                .into_iter()
                .map(|(k, v)| (k, RootEntry::new(v)))
                .collect(),
            file: None,
            mtime: None,
        }
    }

    /// Canonical root of `pack`. `UnknownPack` if not configured, `RootMissing` if the folder was
    /// not there at load.
    pub fn root(&self, pack: &PackId) -> Result<&Path, PathError> {
        let e = self
            .packs
            .get(pack)
            .ok_or_else(|| PathError::UnknownPack(pack.clone()))?;
        e.canonical
            .as_deref()
            .ok_or_else(|| PathError::RootMissing(pack.clone()))
    }

    /// The root as written in `roots.toml` (not canonicalized), if the pack is configured.
    pub fn configured(&self, pack: &PackId) -> Option<&Path> {
        self.packs.get(pack).map(|e| e.configured.as_path())
    }

    /// Configured pack ids, in order.
    pub fn packs(&self) -> impl Iterator<Item = &PackId> {
        self.packs.keys()
    }

    /// Modification time of `roots.toml` when this value was loaded.
    pub fn mtime(&self) -> Option<SystemTime> {
        self.mtime
    }

    /// True when the backing file's mtime differs from the one seen at load (or the file appeared
    /// or vanished). Always false for [`Roots::from_map`]. Callers throttle (at most every 2 s, §8).
    ///
    /// Also true when a root that was missing at load exists now (a drive that came back), so the
    /// refresh does not depend on `roots.toml` changing.
    pub fn is_stale(&self) -> bool {
        match &self.file {
            Some(f) => file_mtime(f) != self.mtime || self.missing_root_appeared(),
            None => false,
        }
    }

    fn missing_root_appeared(&self) -> bool {
        self.packs
            .values()
            .any(|e| e.canonical.is_none() && e.configured.exists())
    }

    /// Reload from the backing file when [`Roots::is_stale`]; for in-memory roots
    /// ([`Roots::from_map`]) re-check the roots that were missing. Returns whether anything
    /// changed. On error the previous roots are kept.
    pub fn reload_if_changed(&mut self) -> Result<bool, CoreError> {
        if self.file.is_none() {
            let mut changed = false;
            for e in self.packs.values_mut() {
                if e.canonical.is_none() {
                    if let Ok(c) = e.configured.canonicalize() {
                        e.canonical = Some(c);
                        changed = true;
                    }
                }
            }
            return Ok(changed);
        }
        if !self.is_stale() {
            return Ok(false);
        }
        let file = self.file.clone().expect("stale implies a backing file");
        *self = Roots::load(&file)?;
        Ok(true)
    }
}

/// Point `pack` at `path` in `roots.toml`, keeping comments and layout. Creates the file when
/// absent. The folder is not checked here (`pack locate` verifies it before calling this).
pub fn set_root(file: &Path, pack: &PackId, path: &Path) -> Result<(), CoreError> {
    let p = path
        .to_str()
        .ok_or_else(|| CoreError::Invalid("root path is not UTF-8".into()))?
        .to_owned();
    yamlio::update_toml(file, |doc| {
        let packs = doc
            .entry("packs")
            .or_insert_with(|| {
                let mut t = toml_edit::Table::new();
                t.set_implicit(true);
                toml_edit::Item::Table(t)
            })
            .as_table_mut();
        let Some(packs) = packs else { return };
        let entry = packs
            .entry(pack.as_str())
            .or_insert_with(|| toml_edit::Item::Table(toml_edit::Table::new()));
        let Some(entry) = entry.as_table_mut() else {
            return;
        };
        yamlio::toml_set(entry, "path", toml_edit::Value::from(p));
    })?;
    Ok(())
}

/// Forget `pack`'s folder in `roots.toml` (contract v5 §19.27.1), keeping comments and layout.
/// Returns whether an entry was removed. A missing file is not an error.
pub fn clear_root(file: &Path, pack: &PackId) -> Result<bool, CoreError> {
    if !file.exists() {
        return Ok(false);
    }
    let mut removed = false;
    yamlio::update_toml(file, |doc| {
        if let Some(packs) = doc.get_mut("packs").and_then(|i| i.as_table_mut()) {
            removed = packs.remove(pack.as_str()).is_some();
        }
    })?;
    Ok(removed)
}

#[derive(Debug, Clone)]
pub struct Resolved {
    pub path: PathBuf,
    pub exists: bool,
}

/// NotFound, or a path component that is a file where a directory was expected.
fn is_missing(e: &std::io::Error) -> bool {
    matches!(
        e.kind(),
        std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
    )
}

/// Map a pack-relative path to a filesystem path inside the pack's canonical root.
///
/// The full path is canonicalized and must have the canonical root as prefix (`OutsideRoot`;
/// this catches symlink and junction escapes). A path that does not exist is checked through its
/// deepest existing ancestor and returned with `exists: false`. A dangling symlink on the way is
/// refused as `OutsideRoot`, because its target cannot be checked.
pub fn resolve(roots: &Roots, pack: &PackId, rel: &RelPath) -> Result<Resolved, PathError> {
    let root = roots.root(pack)?;
    let mut target = root.to_path_buf();
    for seg in rel.as_str().split('/') {
        target.push(seg);
    }
    match target.canonicalize() {
        Ok(canon) => {
            if !canon.starts_with(root) {
                return Err(PathError::OutsideRoot);
            }
            Ok(Resolved {
                path: canon,
                exists: true,
            })
        }
        Err(e) if is_missing(&e) => {
            // Walk up to the deepest ancestor that canonicalizes.
            let mut tail: Vec<std::ffi::OsString> = Vec::new();
            let mut cur = target.clone();
            loop {
                if std::fs::symlink_metadata(&cur).is_ok() {
                    // Exists as a link whose target is missing.
                    return Err(PathError::OutsideRoot);
                }
                match (cur.file_name().map(ToOwned::to_owned), cur.parent()) {
                    (Some(name), Some(parent)) => {
                        tail.push(name);
                        cur = parent.to_path_buf();
                    }
                    _ => return Err(PathError::OutsideRoot),
                }
                match cur.canonicalize() {
                    Ok(anc) => {
                        if !anc.starts_with(root) {
                            return Err(PathError::OutsideRoot);
                        }
                        let mut p = anc;
                        for n in tail.iter().rev() {
                            p.push(n);
                        }
                        return Ok(Resolved {
                            path: p,
                            exists: false,
                        });
                    }
                    Err(e) if is_missing(&e) => continue,
                    Err(_) => return Err(PathError::OutsideRoot),
                }
            }
        }
        // Permission or other errors: the path cannot be proven inside the root.
        Err(_) => Err(PathError::OutsideRoot),
    }
}

/// Strip the Windows verbatim prefix for display: `\\?\C:\x` -> `C:\x`, `\\?\UNC\s\sh` -> `\\s\sh`.
/// Only when the result is shorter than 260 characters; longer paths keep the prefix, which is
/// what makes them usable. Pure string logic, testable on any platform.
pub fn strip_verbatim(s: &str) -> String {
    let stripped = if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        rest.to_owned()
    } else {
        return s.to_owned();
    };
    if stripped.chars().count() < 260 {
        stripped
    } else {
        s.to_owned()
    }
}

/// A path as shown to users. On Windows, de-verbatimized when shorter than 260 characters.
pub fn display_path(p: &Path) -> String {
    let s = p.to_string_lossy().into_owned();
    #[cfg(windows)]
    {
        strip_verbatim(&s)
    }
    #[cfg(not(windows))]
    {
        s
    }
}

// ---------------------------------------------------------------------------------------------
// `pack` protocol handler
// ---------------------------------------------------------------------------------------------

/// Decode `%XX` once. `None` on a malformed escape or a non-UTF-8 result.
fn percent_decode_once(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let h = b.get(i + 1..i + 3)?;
            if !h.iter().all(u8::is_ascii_hexdigit) {
                return None;
            }
            let v = u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok()?;
            out.push(v);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn mime_for_ext(ext: &str) -> Option<&'static str> {
    Some(match ext {
        "glb" => "model/gltf-binary",
        "gltf" => "model/gltf+json",
        "bin" | "fbx" => "application/octet-stream",
        "obj" | "mtl" => "text/plain; charset=utf-8",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        // Contract v5.1 (§19.14): viewers for 2D, audio and fonts. Text formats are served as
        // plain text only (never as markup or script); svg, html and js stay refused.
        "webp" => "image/webp",
        "gif" => "image/gif",
        "bmp" => "image/bmp",
        "tga" => "image/x-tga",
        "wav" => "audio/wav",
        "ogg" => "audio/ogg",
        "mp3" => "audio/mpeg",
        "flac" => "audio/flac",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "fnt" | "xml" | "json" | "atlas" => "text/plain; charset=utf-8",
        // Contract v5 §19.25 (WP-72): the 3D viewer loads STL and 3DS bytes. SVG, SWF, TMX, TSX,
        // MAT and DXF are never served (415); viewers show their rasterizations.
        "stl" => "model/stl",
        "3ds" => "application/octet-stream",
        _ => return None,
    })
}

fn base_response(
    status: StatusCode,
    origin: &str,
    content_type: &str,
    body: Vec<u8>,
    len: usize,
) -> Response<Vec<u8>> {
    let mut resp = Response::new(body);
    *resp.status_mut() = status;
    let h = resp.headers_mut();
    if let Ok(v) = HeaderValue::from_str(content_type) {
        h.insert(header::CONTENT_TYPE, v);
    }
    h.insert(header::CONTENT_LENGTH, HeaderValue::from(len));
    if let Ok(v) = HeaderValue::from_str(origin) {
        h.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, v);
    }
    h.insert(header::VARY, HeaderValue::from_static("Origin"));
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    resp
}

fn error_response(status: StatusCode, origin: &str, msg: &str) -> Response<Vec<u8>> {
    let body = msg.as_bytes().to_vec();
    let len = body.len();
    let mut r = base_response(status, origin, "text/plain; charset=utf-8", body, len);
    if status == StatusCode::METHOD_NOT_ALLOWED {
        r.headers_mut()
            .insert(header::ALLOW, HeaderValue::from_static("GET, HEAD"));
    }
    r
}

/// Files above this are not served by the `pack` protocol (413): a response is held in memory
/// whole (WP-65 L3). The largest real assets are tens of MiB.
pub const MAX_SERVE_BYTES: u64 = 512 << 20;

/// What a `Range` header asks of a file (RFC 9110 §14.1.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ByteRange {
    /// Bytes `start..=end` (206).
    Span(u64, u64),
    /// No byte of the file (416).
    Unsatisfiable,
}

/// One `bytes=` range of a `len`-byte file; `None` to ignore the header and answer 200
/// (malformed, several ranges, or another unit).
pub fn parse_range(value: &str, len: u64) -> Option<ByteRange> {
    let spec = value.trim().strip_prefix("bytes=")?.trim();
    if spec.contains(',') {
        return None;
    }
    let (a, b) = spec.split_once('-')?;
    let (a, b) = (a.trim(), b.trim());
    let digits = |x: &str| !x.is_empty() && x.len() <= 19 && x.bytes().all(|c| c.is_ascii_digit());
    if a.is_empty() {
        // Suffix: the last `b` bytes.
        if !digits(b) {
            return None;
        }
        let n: u64 = b.parse().ok()?;
        if n == 0 || len == 0 {
            return Some(ByteRange::Unsatisfiable);
        }
        return Some(ByteRange::Span(len.saturating_sub(n), len - 1));
    }
    if !digits(a) || !(b.is_empty() || digits(b)) {
        return None;
    }
    let start: u64 = a.parse().ok()?;
    let end: Option<u64> = if b.is_empty() { None } else { b.parse().ok() };
    if end.is_some_and(|e| e < start) {
        return None;
    }
    if start >= len {
        return Some(ByteRange::Unsatisfiable);
    }
    Some(ByteRange::Span(
        start,
        end.map_or(len - 1, |e| e.min(len - 1)),
    ))
}

fn read_span(path: &Path, start: u64, n: u64) -> std::io::Result<Vec<u8>> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(path)?;
    f.seek(SeekFrom::Start(start))?;
    let mut buf = Vec::with_capacity(n as usize);
    f.take(n).read_to_end(&mut buf)?;
    if (buf.len() as u64) < n {
        return Err(std::io::ErrorKind::UnexpectedEof.into());
    }
    Ok(buf)
}

/// `pack` protocol handler (S3 contract). URL path: `/{pack}/{pack-relative path}`, each segment
/// percent-encoded. Statuses: 400 bad percent-encoding; 403 any `RelPath` rule, an encoded `/`,
/// or a path outside the root; 404 unknown pack, no file segment, missing file, directory;
/// 405 methods other than GET and HEAD; 413 a file above [`MAX_SERVE_BYTES`]; 415 extension
/// outside the allow-list. A GET with one `Range: bytes=` range answers 206 with
/// `Content-Range` (416 when unsatisfiable); every 200 says `Accept-Ranges: bytes` (WP-65 L3).
pub fn serve_pack_request(roots: &Roots, origin: &str, req: Request<Vec<u8>>) -> Response<Vec<u8>> {
    use StatusCode as S;
    let err = |s: S, m: &str| error_response(s, origin, m);
    let head = match *req.method() {
        Method::GET => false,
        Method::HEAD => true,
        _ => return err(S::METHOD_NOT_ALLOWED, "method not allowed"),
    };
    let Some(rest) = req.uri().path().strip_prefix('/') else {
        return err(S::FORBIDDEN, "bad path");
    };
    // 1. Decode each raw segment exactly once.
    let mut segs: Vec<String> = Vec::new();
    for raw in rest.split('/') {
        match percent_decode_once(raw) {
            Some(s) => segs.push(s),
            None => return err(S::BAD_REQUEST, "bad percent-encoding"),
        }
    }
    // 2. A decoded segment is never a path: `/` inside one is refused, then RelPath rules per segment.
    for s in &segs {
        if s.contains('/') {
            return err(S::FORBIDDEN, "encoded slash");
        }
        if RelPath::parse(s).is_err() {
            return err(S::FORBIDDEN, "bad path segment");
        }
    }
    // 3. Pack lookup and file segment.
    if segs.len() < 2 {
        return err(S::NOT_FOUND, "no file");
    }
    let Ok(pack) = PackId::from_str(&segs[0]) else {
        return err(S::NOT_FOUND, "unknown pack");
    };
    let Ok(rel) = RelPath::parse(&segs[1..].join("/")) else {
        return err(S::FORBIDDEN, "bad path");
    };
    // 4. Canonicalize and prefix.
    let resolved = match resolve(roots, &pack, &rel) {
        Ok(r) => r,
        Err(PathError::UnknownPack(_)) => return err(S::NOT_FOUND, "unknown pack"),
        Err(PathError::RootMissing(_)) => return err(S::NOT_FOUND, "pack root missing"),
        Err(_) => return err(S::FORBIDDEN, "outside pack"),
    };
    if !resolved.exists {
        return err(S::NOT_FOUND, "not found");
    }
    // 5. File check, then MIME.
    let Ok(md) = std::fs::metadata(&resolved.path) else {
        return err(S::NOT_FOUND, "not found");
    };
    if !md.is_file() {
        return err(S::NOT_FOUND, "not a file");
    }
    let Some(mime) = rel.ext_lower().as_deref().and_then(mime_for_ext) else {
        return err(S::UNSUPPORTED_MEDIA_TYPE, "unsupported type");
    };
    let size = md.len();
    if size > MAX_SERVE_BYTES {
        return err(S::PAYLOAD_TOO_LARGE, "file too large to serve");
    }
    let range = if head {
        None
    } else {
        req.headers()
            .get(header::RANGE)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| parse_range(v, size))
    };
    let (status, start, n) = match range {
        None => (S::OK, 0, size),
        Some(ByteRange::Span(a, b)) => (S::PARTIAL_CONTENT, a, b - a + 1),
        Some(ByteRange::Unsatisfiable) => {
            let mut r = err(S::RANGE_NOT_SATISFIABLE, "range not satisfiable");
            if let Ok(v) = HeaderValue::from_str(&format!("bytes */{size}")) {
                r.headers_mut().insert(header::CONTENT_RANGE, v);
            }
            return r;
        }
    };
    let body = if head {
        Vec::new()
    } else {
        match read_span(&resolved.path, start, n) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                return err(S::FORBIDDEN, "denied")
            }
            Err(_) => return err(S::NOT_FOUND, "read failed"),
        }
    };
    let len = if head { size as usize } else { body.len() };
    let mut r = base_response(status, origin, mime, body, len);
    let h = r.headers_mut();
    h.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    if status == S::PARTIAL_CONTENT {
        if let Ok(v) = HeaderValue::from_str(&format!("bytes {start}-{}/{size}", start + n - 1)) {
            h.insert(header::CONTENT_RANGE, v);
        }
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_once() {
        assert_eq!(percent_decode_once("a%20b").as_deref(), Some("a b"));
        assert_eq!(percent_decode_once("%252e").as_deref(), Some("%2e"));
        assert_eq!(percent_decode_once("%"), None);
        assert_eq!(percent_decode_once("%ff"), None);
        assert_eq!(percent_decode_once("%+f"), None);
        assert_eq!(percent_decode_once("%é"), None);
    }

    #[test]
    fn verbatim() {
        assert_eq!(strip_verbatim(r"\\?\C:\a\b"), r"C:\a\b");
        assert_eq!(strip_verbatim(r"\\?\UNC\srv\sh\a"), r"\\srv\sh\a");
        assert_eq!(strip_verbatim(r"C:\a"), r"C:\a");
        let long = format!(r"\\?\C:\{}", "a".repeat(300));
        assert_eq!(strip_verbatim(&long), long);
        let edge = format!(r"\\?\C:\{}", "a".repeat(259 - 3));
        assert_eq!(strip_verbatim(&edge).chars().count(), 259);
        let edge = format!(r"\\?\C:\{}", "a".repeat(260 - 3));
        assert_eq!(strip_verbatim(&edge), edge);
    }
}
