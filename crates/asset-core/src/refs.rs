//! Bounded reference extraction: glTF/GLB URIs, OBJ mtllib, MTL map_*. Owner: WP-13.
//! Contract: implementation-plan §5.1 (References). Everything parsed here is untrusted.

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

use serde::de::IgnoredAny;
use serde::{Deserialize, Serialize};

use crate::relpath::RelPath;

/// glTF files larger than this are rejected; OBJ/MTL are read only up to this prefix; a GLB is
/// bounded by its JSON chunk, not by its size.
pub const MAX_BYTES: usize = 64 * 1024 * 1024;
/// glTF JSON nesting deeper than this is rejected before parsing.
pub const MAX_JSON_DEPTH: usize = 128;
/// References kept per file; more set `truncated`.
pub const MAX_REFS: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RefKind {
    GltfBuffer,
    GltfImage,
    ObjMtllib,
    MtlMap,
}

impl RefKind {
    /// Value of `file_refs.rel`.
    pub fn as_str(self) -> &'static str {
        match self {
            RefKind::GltfBuffer => "gltf-buffer",
            RefKind::GltfImage => "gltf-image",
            RefKind::ObjMtllib => "obj-mtllib",
            RefKind::MtlMap => "mtl-map",
        }
    }
}

/// One occurrence in a source file, before target resolution.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtractedRef {
    pub kind: RefKind,
    /// The text as written (bounded; `data:` URIs are cut short).
    pub raw: String,
    /// Path text after glTF URI decoding (query/fragment stripped, percent-decoded once);
    /// OBJ/MTL: the rest of the line, unsplit. `None` for embedded or undecodable URIs.
    pub target: Option<String>,
    pub embedded: bool,
    pub bad_encoding: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RefsError {
    TooLarge,
    TooDeep,
    Malformed,
    Unsupported,
}

impl RefsError {
    pub fn as_str(self) -> &'static str {
        match self {
            RefsError::TooLarge => "too_large",
            RefsError::TooDeep => "too_deep",
            RefsError::Malformed => "malformed",
            RefsError::Unsupported => "unsupported",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RefsResult {
    pub refs: Vec<ExtractedRef>,
    pub truncated: bool,
    /// glTF only: `animations.length` / `skins.length` (Tier-0 facts).
    pub animations: Option<u32>,
    pub skins: Option<u32>,
    pub error: Option<RefsError>,
    /// The extension class [`extract`] dispatched on (`gltf`, `glb`, `obj`, `mtl`). The same bytes
    /// parse differently under another class, so a cached result is only valid for a file of this
    /// class (WP-33 L3, see [`RefsResult::is_for`]). `None` in rows written before this field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub class: Option<String>,
}

impl RefsResult {
    /// True when this result was extracted under the class of `source`'s extension.
    pub fn is_for(&self, source: &RelPath) -> bool {
        self.class.is_some() && self.class.as_deref() == class_of(source)
    }
    pub fn failed(e: RefsError) -> Self {
        Self {
            error: Some(e),
            ..Self::default()
        }
    }
}

/// Whether grouping needs to read this extension for references.
pub fn is_ref_bearing_ext(ext: &str) -> bool {
    matches!(ext, "gltf" | "glb" | "obj" | "mtl")
}

/// Extract references from the bytes of `source` (kind chosen by its extension).
pub fn extract(source: &RelPath, bytes: &[u8]) -> RefsResult {
    let mut r = match source.ext_lower().as_deref() {
        Some("gltf") => gltf(bytes, false),
        Some("glb") => gltf(bytes, true),
        Some("obj") => obj(bytes),
        Some("mtl") => mtl(bytes),
        _ => RefsResult::failed(RefsError::Unsupported),
    };
    r.class = class_of(source).map(str::to_owned);
    r
}

/// The extraction class of a path: its lowercase extension when [`extract`] has a parser for it.
pub fn class_of(source: &RelPath) -> Option<&'static str> {
    match source.ext_lower().as_deref() {
        Some("gltf") => Some("gltf"),
        Some("glb") => Some("glb"),
        Some("obj") => Some("obj"),
        Some("mtl") => Some("mtl"),
        _ => None,
    }
}

// ---------------------------------------------------------------- bounded reads

/// Read the 20-byte GLB header and the JSON chunk that follows it, nothing else. The result is a
/// prefix of the file that [`extract`] accepts for a `.glb`: the BIN chunk (usually most of the
/// file) is never read. A JSON chunk longer than [`MAX_BYTES`] is not read; only the header is
/// returned and `extract` reports `too_large`. A short or non-GLB file returns what it has, and
/// `extract` reports `malformed`.
pub fn read_glb_json_prefix(path: &Path) -> io::Result<Vec<u8>> {
    let mut f = File::open(path)?;
    let mut head = Vec::with_capacity(20);
    (&mut f).take(20).read_to_end(&mut head)?;
    if head.len() < 20 || &head[0..4] != b"glTF" || &head[16..20] != b"JSON" {
        return Ok(head);
    }
    let len = u32::from_le_bytes([head[12], head[13], head[14], head[15]]) as usize;
    if len > MAX_BYTES {
        return Ok(head);
    }
    (&mut f).take(len as u64).read_to_end(&mut head)?;
    Ok(head)
}

/// The bytes [`extract`] needs for `source`: the JSON chunk prefix for a `.glb`
/// ([`read_glb_json_prefix`]); otherwise the file up to `MAX_BYTES + 1` bytes (so a `.gltf` over
/// the cap is seen as too large, and OBJ/MTL are cut at the cap).
pub fn read_for_extract(path: &Path, source: &RelPath) -> io::Result<Vec<u8>> {
    if source.ext_lower().as_deref() == Some("glb") {
        return read_glb_json_prefix(path);
    }
    let mut buf = Vec::new();
    File::open(path)?
        .take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut buf)?;
    Ok(buf)
}

/// What [`read_for_extract`] would return, computed from the first bytes of a file that were read
/// for another purpose (hashing): `prefix` must hold at least the first
/// [`extract_prefix_len`] bytes of the file, or the whole file when it is shorter. Lets a caller
/// hash and parse the same bytes in one read.
pub fn extract_bytes_from_prefix<'a>(source: &RelPath, prefix: &'a [u8]) -> &'a [u8] {
    if source.ext_lower().as_deref() == Some("glb") {
        if prefix.len() < 20 || &prefix[0..4] != b"glTF" || &prefix[16..20] != b"JSON" {
            return &prefix[..prefix.len().min(20)];
        }
        let len = u32::from_le_bytes([prefix[12], prefix[13], prefix[14], prefix[15]]) as usize;
        if len > MAX_BYTES {
            return &prefix[..20];
        }
        return &prefix[..prefix.len().min(20 + len)];
    }
    &prefix[..prefix.len().min(MAX_BYTES + 1)]
}

/// How many leading bytes of a file [`extract_bytes_from_prefix`] may need.
pub const fn extract_prefix_len() -> usize {
    MAX_BYTES + 21
}

// ---------------------------------------------------------------- glTF

/// True when `[`/`{` nesting outside strings exceeds `max`. Runs on raw bytes, before parsing.
pub fn json_depth_exceeds(b: &[u8], max: usize) -> bool {
    let (mut depth, mut in_str, mut esc) = (0usize, false, false);
    for &c in b {
        if in_str {
            if esc {
                esc = false;
            } else if c == b'\\' {
                esc = true;
            } else if c == b'"' {
                in_str = false;
            }
        } else {
            match c {
                b'"' => in_str = true,
                b'[' | b'{' => {
                    depth += 1;
                    if depth > max {
                        return true;
                    }
                }
                b']' | b'}' => depth = depth.saturating_sub(1),
                _ => {}
            }
        }
    }
    false
}

#[derive(Deserialize)]
struct Item {
    #[serde(default)]
    uri: Option<String>,
}

#[derive(Deserialize)]
struct Gltf {
    #[serde(default)]
    buffers: Option<Vec<Item>>,
    #[serde(default)]
    images: Option<Vec<Item>>,
    #[serde(default)]
    animations: Option<Vec<IgnoredAny>>,
    #[serde(default)]
    skins: Option<Vec<IgnoredAny>>,
}

fn glb_json_chunk(b: &[u8]) -> Result<&[u8], RefsError> {
    if b.len() < 20 || &b[0..4] != b"glTF" {
        return Err(RefsError::Malformed);
    }
    let len = u32::from_le_bytes([b[12], b[13], b[14], b[15]]) as usize;
    if &b[16..20] != b"JSON" {
        return Err(RefsError::Malformed);
    }
    if len > MAX_BYTES {
        return Err(RefsError::TooLarge);
    }
    b.get(20..20 + len).ok_or(RefsError::Malformed)
}

fn percent_decode_once(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            let h = (b[i + 1] as char).to_digit(16);
            let l = (b[i + 2] as char).to_digit(16);
            if let (Some(h), Some(l)) = (h, l) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8(out).ok()
}

fn bound(s: &str, max_chars: usize) -> String {
    s.chars().take(max_chars).collect()
}

fn gltf_ref(kind: RefKind, uri: &str) -> ExtractedRef {
    let head: String = uri.chars().take(5).collect();
    if head.eq_ignore_ascii_case("data:") {
        return ExtractedRef {
            kind,
            raw: bound(uri, 64),
            target: None,
            embedded: true,
            bad_encoding: false,
        };
    }
    let cut = uri.find(['?', '#']).unwrap_or(uri.len());
    let decoded = percent_decode_once(&uri[..cut]);
    ExtractedRef {
        kind,
        raw: bound(uri, 1024),
        bad_encoding: decoded.is_none(),
        target: decoded.map(|d| d.replace('\\', "/")),
        embedded: false,
    }
}

fn gltf(bytes: &[u8], glb: bool) -> RefsResult {
    // A GLB is bounded by its JSON chunk (`glb_json_chunk`), not by the file: the BIN chunk is
    // never read, so a large GLB is fine.
    if !glb && bytes.len() > MAX_BYTES {
        return RefsResult::failed(RefsError::TooLarge);
    }
    let json = if glb {
        match glb_json_chunk(bytes) {
            Ok(j) => j,
            Err(e) => return RefsResult::failed(e),
        }
    } else {
        bytes
    };
    let end = json
        .iter()
        .rposition(|&c| !(c == 0 || c.is_ascii_whitespace()))
        .map_or(0, |p| p + 1);
    let json = &json[..end];
    if json_depth_exceeds(json, MAX_JSON_DEPTH) {
        return RefsResult::failed(RefsError::TooDeep);
    }
    let g: Gltf = match serde_json::from_slice(json) {
        Ok(g) => g,
        Err(_) => return RefsResult::failed(RefsError::Malformed),
    };
    let mut r = RefsResult {
        animations: Some(g.animations.as_ref().map_or(0, |a| a.len() as u32)),
        skins: Some(g.skins.as_ref().map_or(0, |a| a.len() as u32)),
        ..RefsResult::default()
    };
    let groups = [
        (RefKind::GltfBuffer, g.buffers),
        (RefKind::GltfImage, g.images),
    ];
    for (kind, items) in groups {
        for uri in items.into_iter().flatten().filter_map(|i| i.uri) {
            if uri.is_empty() {
                continue;
            }
            if r.refs.len() >= MAX_REFS {
                r.truncated = true;
                return r;
            }
            r.refs.push(gltf_ref(kind, &uri));
        }
    }
    r
}

// ---------------------------------------------------------------- OBJ / MTL

fn text_of(bytes: &[u8]) -> String {
    let b = &bytes[..bytes.len().min(MAX_BYTES)];
    let b = b.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(b);
    String::from_utf8_lossy(b).into_owned()
}

fn plain_ref(kind: RefKind, name: &str) -> ExtractedRef {
    ExtractedRef {
        kind,
        raw: bound(name, 1024),
        target: Some(name.to_owned()),
        embedded: false,
        bad_encoding: false,
    }
}

fn obj(bytes: &[u8]) -> RefsResult {
    let text = text_of(bytes);
    let mut r = RefsResult::default();
    for line in text.lines() {
        let line = line.trim();
        let Some(rest) = line.strip_prefix("mtllib") else {
            continue;
        };
        if !rest.starts_with(char::is_whitespace) {
            continue;
        }
        let name = rest.trim();
        if name.is_empty() {
            continue;
        }
        if r.refs.len() >= MAX_REFS {
            r.truncated = true;
            break;
        }
        r.refs.push(plain_ref(RefKind::ObjMtllib, name));
    }
    r
}

fn token_spans(s: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut start = None;
    for (i, c) in s.char_indices() {
        match (c.is_whitespace(), start) {
            (false, None) => start = Some(i),
            (true, Some(st)) => {
                out.push((st, i));
                start = None;
            }
            _ => {}
        }
    }
    if let Some(st) = start {
        out.push((st, s.len()));
    }
    out
}

/// The texture name of a `map_*` line: known options skipped by arity, remainder is the name.
fn mtl_map_name(args: &str) -> Option<&str> {
    let toks = token_spans(args);
    let mut i = 0;
    while i < toks.len() {
        let t = &args[toks[i].0..toks[i].1];
        let n = match t {
            "-blendu" | "-blendv" | "-cc" | "-clamp" | "-bm" | "-boost" | "-texres"
            | "-imfchan" => 1,
            "-mm" => 2,
            "-o" | "-s" | "-t" => toks[i + 1..]
                .iter()
                .take(3)
                .take_while(|(a, b)| args[*a..*b].parse::<f64>().is_ok())
                .count(),
            _ => break,
        };
        i += 1 + n;
    }
    let (start, _) = *toks.get(i)?;
    let name = args[start..].trim_end();
    (!name.is_empty()).then_some(name)
}

fn mtl(bytes: &[u8]) -> RefsResult {
    let text = text_of(bytes);
    let mut r = RefsResult::default();
    let mut in_block = false;
    for line in text.lines() {
        let line = line.trim();
        let (key, args) = match line.find(char::is_whitespace) {
            Some(i) => (&line[..i], line[i..].trim_start()),
            None => (line, ""),
        };
        if key == "newmtl" {
            in_block = true;
        } else if in_block && key.starts_with("map_") {
            if let Some(name) = mtl_map_name(args) {
                if r.refs.len() >= MAX_REFS {
                    r.truncated = true;
                    break;
                }
                r.refs.push(plain_ref(RefKind::MtlMap, name));
            }
        }
    }
    r
}

// ---------------------------------------------------------------- resolution

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Unresolved {
    Empty,
    BadEncoding,
    Absolute,
    ExternalUri,
    EscapesPack,
    InvalidPath,
    NotFound,
}

impl Unresolved {
    /// Value of `file_refs.unresolved_reason`.
    pub fn as_str(self) -> &'static str {
        match self {
            Unresolved::Empty => "empty",
            Unresolved::BadEncoding => "bad_encoding",
            Unresolved::Absolute => "absolute",
            Unresolved::ExternalUri => "external_uri",
            Unresolved::EscapesPack => "escapes_pack",
            Unresolved::InvalidPath => "invalid_path",
            Unresolved::NotFound => "not_found",
        }
    }
}

fn has_scheme(t: &str) -> bool {
    // Two or more characters before ':' (a single letter is a drive letter, handled as absolute).
    match t.find(':') {
        Some(i) if i >= 2 => {
            let s = &t[..i];
            s.starts_with(|c: char| c.is_ascii_alphabetic())
                && s.chars()
                    .all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c))
        }
        _ => false,
    }
}

/// Join `target` to the folder of `source`, normalize, and look it up. `find` receives
/// `RelPath::key()` of the candidate and returns the manifest file's path when one matches.
/// Absolute paths, drive letters, URL schemes and `..` escaping the pack are never followed.
/// `\` is treated as `/`.
pub fn resolve_target(
    source: &RelPath,
    target: &str,
    find: &impl Fn(&str) -> Option<RelPath>,
) -> Result<RelPath, Unresolved> {
    let t = target.replace('\\', "/");
    if t.trim().is_empty() {
        return Err(Unresolved::Empty);
    }
    if t.starts_with('/')
        || t.as_bytes().get(1) == Some(&b':') && t.as_bytes()[0].is_ascii_alphabetic()
    {
        return Err(Unresolved::Absolute);
    }
    if has_scheme(&t) {
        return Err(Unresolved::ExternalUri);
    }
    let mut stack: Vec<&str> = match source.as_str().rsplit_once('/') {
        Some((dir, _)) => dir.split('/').collect(),
        None => Vec::new(),
    };
    for seg in t.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                if stack.pop().is_none() {
                    return Err(Unresolved::EscapesPack);
                }
            }
            s => stack.push(s),
        }
    }
    if stack.is_empty() {
        return Err(Unresolved::InvalidPath);
    }
    let rel = RelPath::parse(&stack.join("/")).map_err(|_| Unresolved::InvalidPath)?;
    find(&rel.key()).ok_or(Unresolved::NotFound)
}
