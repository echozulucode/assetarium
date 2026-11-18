//! Atlas sidecars (§19.2.8): TexturePacker / Starling XML (`<TextureAtlas imagePath>` with
//! `<SubTexture name x y width height>`, Kenney) and TexturePacker JSON (hash or array). Owner:
//! WP-41. Only a file that parses as an atlas gets `status: ok`; any other XML/JSON is `failed`
//! with reason `not_an_atlas` (cheap, cached once per blob).

use serde::{Deserialize, Serialize};

use crate::limits::{cut, envelope};
use crate::{AnalysisEnvelope, AnalysisStatus, IndexFacts, Limits};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AtlasFacts {
    /// `imagePath` / `meta.image` as written (untrusted; matched in the sidecar's folder).
    pub image: String,
    pub frames: Vec<AtlasFrame>,
    pub truncated: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AtlasFrame {
    pub name: String,
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

/// One scanned XML start tag: element name and its attributes (values with the five predefined
/// entities decoded; anything else, including `&external;`, stays literal text).
pub(crate) struct XmlTag {
    pub name: String,
    pub attrs: Vec<(String, String)>,
}

impl XmlTag {
    pub fn attr(&self, key: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }
}

fn decode_entities(v: &str) -> String {
    if !v.contains('&') {
        return v.to_owned();
    }
    let mut out = String::with_capacity(v.len());
    let mut rest = v;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let rep = [
            ("&amp;", '&'),
            ("&lt;", '<'),
            ("&gt;", '>'),
            ("&quot;", '"'),
            ("&apos;", '\''),
        ]
        .iter()
        .find(|(e, _)| rest.starts_with(e));
        match rep {
            Some((e, c)) => {
                out.push(*c);
                rest = &rest[e.len()..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Minimal, non-validating start-tag scanner. Skips comments, processing instructions, CDATA and
/// the DOCTYPE (never interpreted: no entity definition or external reference is honoured).
/// Calls `on_tag` for every start/empty-element tag; returns false when `on_tag` asked to stop
/// or `max_tags` was exceeded (the second value tells which).
pub(crate) fn scan_xml(
    bytes: &[u8],
    max_tags: u64,
    max_attr_chars: usize,
    mut on_tag: impl FnMut(XmlTag) -> bool,
) -> (bool, bool) {
    let b = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF][..]).unwrap_or(bytes);
    let mut i = 0usize;
    let mut tags = 0u64;
    while i < b.len() {
        let Some(off) = memchr::memchr(b'<', &b[i..]) else {
            break;
        };
        i += off;
        let rest = &b[i..];
        if rest.starts_with(b"<!--") {
            match memchr::memmem::find(&rest[4..], b"-->") {
                Some(e) => i += 4 + e + 3,
                None => break,
            }
            continue;
        }
        if rest.starts_with(b"<![CDATA[") {
            match memchr::memmem::find(&rest[9..], b"]]>") {
                Some(e) => i += 9 + e + 3,
                None => break,
            }
            continue;
        }
        if rest.starts_with(b"<?") {
            match memchr::memmem::find(rest, b"?>") {
                Some(e) => i += e + 2,
                None => break,
            }
            continue;
        }
        if rest.starts_with(b"<!") {
            // DOCTYPE (with an optional [internal subset]): skipped whole, never expanded.
            let (mut depth, mut j, mut q) = (0i32, 2usize, 0u8);
            while j < rest.len() {
                let c = rest[j];
                if q != 0 {
                    if c == q {
                        q = 0;
                    }
                } else if c == b'"' || c == b'\'' {
                    q = c;
                } else if c == b'[' {
                    depth += 1;
                } else if c == b']' {
                    depth -= 1;
                } else if c == b'>' && depth <= 0 {
                    break;
                }
                j += 1;
            }
            i += j + 1;
            continue;
        }
        if rest.get(1) == Some(&b'/') {
            match memchr::memchr(b'>', rest) {
                Some(e) => i += e + 1,
                None => break,
            }
            continue;
        }
        // Start tag.
        tags += 1;
        if tags > max_tags {
            return (false, true);
        }
        let mut j = 1usize;
        let name_start = j;
        while j < rest.len() && !rest[j].is_ascii_whitespace() && rest[j] != b'/' && rest[j] != b'>'
        {
            j += 1;
        }
        let name = String::from_utf8_lossy(&rest[name_start..j]).into_owned();
        let mut attrs = Vec::new();
        loop {
            while j < rest.len() && (rest[j].is_ascii_whitespace() || rest[j] == b'/') {
                j += 1;
            }
            if j >= rest.len() || rest[j] == b'>' {
                break;
            }
            let ks = j;
            while j < rest.len()
                && !rest[j].is_ascii_whitespace()
                && rest[j] != b'='
                && rest[j] != b'>'
                && rest[j] != b'/'
            {
                j += 1;
            }
            let key = String::from_utf8_lossy(&rest[ks..j]).into_owned();
            while j < rest.len() && rest[j].is_ascii_whitespace() {
                j += 1;
            }
            if j < rest.len() && rest[j] == b'=' {
                j += 1;
                while j < rest.len() && rest[j].is_ascii_whitespace() {
                    j += 1;
                }
                if j < rest.len() && (rest[j] == b'"' || rest[j] == b'\'') {
                    let q = rest[j];
                    let vs = j + 1;
                    let ve = memchr::memchr(q, &rest[vs..])
                        .map(|e| vs + e)
                        .unwrap_or(rest.len());
                    let raw =
                        String::from_utf8_lossy(&rest[vs..ve.min(vs + 4 * max_attr_chars + 64)]);
                    let val: String = decode_entities(&raw).chars().take(max_attr_chars).collect();
                    if attrs.len() < 32 {
                        attrs.push((key, val));
                    }
                    j = (ve + 1).min(rest.len());
                } else {
                    while j < rest.len() && !rest[j].is_ascii_whitespace() && rest[j] != b'>' {
                        j += 1;
                    }
                }
            }
        }
        i += j.min(rest.len().saturating_sub(1)) + 1;
        if !on_tag(XmlTag { name, attrs }) {
            return (false, false);
        }
    }
    (true, false)
}

fn num(v: Option<&str>) -> u32 {
    v.and_then(|s| s.trim().parse::<f64>().ok())
        .filter(|f| f.is_finite() && *f >= 0.0)
        .map(|f| f.min(u32::MAX as f64) as u32)
        .unwrap_or(0)
}

fn not_an_atlas() -> AnalysisEnvelope {
    crate::failed("atlas", crate::versions::ATLAS, "not_an_atlas")
}

fn finish(a: AtlasFacts) -> AnalysisEnvelope {
    let n = a.frames.len() as u32;
    let mut tile = None;
    if let Some(f0) = a.frames.first() {
        if f0.w == f0.h && f0.w > 0 && a.frames.iter().all(|f| f.w == f0.w && f.h == f0.h) {
            tile = Some(f0.w);
        }
    }
    let index = IndexFacts {
        cells: Some(n),
        tile_size: tile,
        ..Default::default()
    };
    let (status, reason) = if a.truncated {
        (AnalysisStatus::Partial, Some("limit:cells".to_owned()))
    } else {
        (AnalysisStatus::Ok, None)
    };
    envelope("atlas", crate::versions::ATLAS, status, reason, index, &a)
}

fn analyze_xml(bytes: &[u8], limits: &Limits) -> AnalysisEnvelope {
    let mut atlas = AtlasFacts::default();
    let mut is_atlas = false;
    let mut first = true;
    let (_, over) = scan_xml(bytes, limits.max_text_lines, limits.max_name_chars, |t| {
        if first {
            first = false;
            if t.name != "TextureAtlas" {
                return false;
            }
            is_atlas = true;
            atlas.image = cut(t.attr("imagePath").unwrap_or(""), limits);
            return true;
        }
        let (name, w, h) = match t.name.as_str() {
            "SubTexture" => (t.attr("name"), t.attr("width"), t.attr("height")),
            "sprite" => (t.attr("n"), t.attr("w"), t.attr("h")),
            _ => return true,
        };
        if atlas.frames.len() >= limits.max_cells as usize {
            atlas.truncated = true;
            return false;
        }
        atlas.frames.push(AtlasFrame {
            name: cut(name.unwrap_or(""), limits),
            x: num(t.attr("x")),
            y: num(t.attr("y")),
            w: num(w),
            h: num(h),
        });
        true
    });
    if !is_atlas {
        return not_an_atlas();
    }
    if over {
        atlas.truncated = true;
    }
    finish(atlas)
}

fn rect(v: &serde_json::Value) -> Option<(u32, u32, u32, u32)> {
    let f = v.get("frame").unwrap_or(v);
    let g = |k: &str| {
        f.get(k)
            .and_then(|x| x.as_f64())
            .filter(|x| x.is_finite() && *x >= 0.0)
    };
    Some((
        g("x")? as u32,
        g("y")? as u32,
        g("w")? as u32,
        g("h")? as u32,
    ))
}

fn analyze_json(bytes: &[u8], limits: &Limits) -> AnalysisEnvelope {
    if bytes.len() as u64 > limits.max_json_bytes {
        return crate::failed("atlas", crate::versions::ATLAS, "limit:json_bytes");
    }
    let b = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF][..]).unwrap_or(bytes);
    if crate::limits::json_depth_exceeds(b, limits.max_json_depth) {
        return crate::failed("atlas", crate::versions::ATLAS, "limit:depth");
    }
    let Ok(root) = serde_json::from_slice::<serde_json::Value>(b) else {
        return not_an_atlas();
    };
    // TexturePacker: {"frames": {name: {frame}} | [{filename, frame}], "meta": {"image"}};
    // the multipack form wraps these in {"textures": [{"image", "frames"}]}.
    let (frames, image) = if let Some(t) = root.get("textures").and_then(|t| t.get(0)) {
        (t.get("frames"), t.get("image").and_then(|v| v.as_str()))
    } else {
        (
            root.get("frames"),
            root.get("meta")
                .and_then(|m| m.get("image"))
                .and_then(|v| v.as_str()),
        )
    };
    let mut atlas = AtlasFacts {
        image: cut(image.unwrap_or(""), limits),
        ..Default::default()
    };
    let mut push = |name: &str, v: &serde_json::Value| -> bool {
        let Some((x, y, w, h)) = rect(v) else {
            return true;
        };
        if atlas.frames.len() >= limits.max_cells as usize {
            atlas.truncated = true;
            return false;
        }
        atlas.frames.push(AtlasFrame {
            name: cut(name, limits),
            x,
            y,
            w,
            h,
        });
        true
    };
    match frames {
        Some(serde_json::Value::Object(m)) => {
            for (k, v) in m {
                if !push(k, v) {
                    break;
                }
            }
        }
        Some(serde_json::Value::Array(a)) => {
            for v in a {
                let n = v
                    .get("filename")
                    .or_else(|| v.get("name"))
                    .and_then(|n| n.as_str())
                    .unwrap_or("");
                if !push(n, v) {
                    break;
                }
            }
        }
        _ => return not_an_atlas(),
    }
    if atlas.frames.is_empty() {
        return not_an_atlas();
    }
    finish(atlas)
}

/// XML is read with a minimal, non-validating attribute scanner (no DTD, no entities beyond the
/// five predefined, no external references).
pub fn analyze_atlas(bytes: &[u8], ext: &str, limits: &Limits) -> AnalysisEnvelope {
    if bytes.len() as u64 > limits.max_file_bytes {
        return crate::failed("atlas", crate::versions::ATLAS, "limit:file_bytes");
    }
    let head = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF][..]).unwrap_or(bytes);
    let first = head.iter().find(|c| !c.is_ascii_whitespace()).copied();
    let kind = match (ext.to_ascii_lowercase().as_str(), first) {
        (_, Some(b'{')) | (_, Some(b'[')) => "json",
        (_, Some(b'<')) => "xml",
        ("json", _) => "json",
        ("xml", _) => "xml",
        _ => return not_an_atlas(),
    };
    if kind == "json" {
        analyze_json(bytes, limits)
    } else {
        analyze_xml(bytes, limits)
    }
}
