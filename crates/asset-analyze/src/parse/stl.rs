//! STL parser shared by `asset-analyze` (facts) and `asset-render` (mesh) (contract v5 §19.25.2).
//! Owner: WP-72A. Self-contained (std only): `asset-render` includes this file with `#[path]`,
//! because the two crates do not depend on each other.
//!
//! Binary iff the size is exactly `84 + 50 * n` (n from the header); anything else must be ASCII
//! (`solid ... endsolid`). Limits are checked before allocating.

/// Most triangles of one file (binary header count or ASCII facets).
pub const MAX_TRIANGLES: u64 = 6_666_666;
/// Most ASCII lines read.
pub const MAX_LINES: u64 = 4_000_000;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stl {
    pub binary: bool,
    /// `solid <name>` (ASCII) or the header text after `solid` (binary), as written (untrusted).
    pub name: String,
    pub triangles: u64,
    /// `[min, max]` of every vertex; `None` without triangles.
    pub bounds: Option<[[f32; 3]; 2]>,
    /// Binary colour: a `COLOR=` header (Materialise) or any facet attribute with bit 15 set.
    pub has_colour: bool,
    /// Vertices, three per triangle, as written (Z up). Empty unless asked for.
    pub tris: Vec<[[f32; 3]; 3]>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StlError {
    /// A limit (`triangles`, `lines`).
    Limit(&'static str),
    Malformed(&'static str),
}

impl StlError {
    pub fn reason(&self) -> String {
        match self {
            StlError::Limit(l) => format!("limit:{l}"),
            StlError::Malformed(m) => format!("malformed:{m}"),
        }
    }
}

fn grow(b: &mut Option<[[f32; 3]; 2]>, p: [f32; 3]) {
    match b {
        None => *b = Some([p, p]),
        Some([mn, mx]) => {
            for k in 0..3 {
                mn[k] = mn[k].min(p[k]);
                mx[k] = mx[k].max(p[k]);
            }
        }
    }
}

fn f32_at(b: &[u8], at: usize) -> f32 {
    f32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// True when the file is a binary STL by the size rule.
pub fn is_binary(bytes: &[u8]) -> bool {
    if bytes.len() < 84 {
        return false;
    }
    let n = u32::from_le_bytes([bytes[80], bytes[81], bytes[82], bytes[83]]) as u64;
    bytes.len() as u64 == 84 + 50 * n
}

/// Parse `bytes`. With `keep`, the triangles are returned in `tris`.
pub fn parse(bytes: &[u8], keep: bool) -> Result<Stl, StlError> {
    if !keep {
        return parse_with(bytes, &mut |_| {});
    }
    let mut tris: Vec<[[f32; 3]; 3]> = Vec::new();
    if is_binary(bytes) {
        let n = u32::from_le_bytes([bytes[80], bytes[81], bytes[82], bytes[83]]) as u64;
        if n <= MAX_TRIANGLES {
            tris.reserve_exact(n as usize);
        }
    }
    let mut out = parse_with(bytes, &mut |t| tris.push(t))?;
    out.tris = tris;
    Ok(out)
}

/// Parse `bytes`, handing every triangle (as written, Z up) to `sink` instead of keeping them
/// (WP-74A, FE-7 L3: the renderer builds its own arrays without a second copy). `tris` stays
/// empty.
pub fn parse_with(bytes: &[u8], sink: &mut dyn FnMut([[f32; 3]; 3])) -> Result<Stl, StlError> {
    if is_binary(bytes) {
        parse_binary(bytes, sink)
    } else {
        parse_ascii(bytes, sink)
    }
}

fn header_name(h: &[u8]) -> String {
    let text: String = h
        .iter()
        .take_while(|c| **c != 0)
        .map(|&c| {
            if (0x20..0x7f).contains(&c) {
                c as char
            } else {
                ' '
            }
        })
        .collect();
    let t = text.trim();
    let t = t.strip_prefix("solid").map(str::trim).unwrap_or(t);
    t.chars().take(128).collect()
}

fn parse_binary(bytes: &[u8], sink: &mut dyn FnMut([[f32; 3]; 3])) -> Result<Stl, StlError> {
    let n = u32::from_le_bytes([bytes[80], bytes[81], bytes[82], bytes[83]]) as u64;
    if n > MAX_TRIANGLES {
        return Err(StlError::Limit("triangles"));
    }
    let header = &bytes[..80];
    let mut out = Stl {
        binary: true,
        name: header_name(header),
        triangles: n,
        has_colour: header.windows(6).any(|w| w == b"COLOR="),
        ..Stl::default()
    };
    for i in 0..n as usize {
        let o = 84 + 50 * i;
        let mut t = [[0.0f32; 3]; 3];
        for (v, tv) in t.iter_mut().enumerate() {
            for (k, c) in tv.iter_mut().enumerate() {
                *c = f32_at(bytes, o + 12 + 12 * v + 4 * k);
            }
            if tv.iter().any(|c| !c.is_finite()) {
                return Err(StlError::Malformed("non_finite"));
            }
            grow(&mut out.bounds, *tv);
        }
        let attr = u16::from_le_bytes([bytes[o + 48], bytes[o + 49]]);
        if attr & 0x8000 != 0 {
            out.has_colour = true;
        }
        sink(t);
    }
    Ok(out)
}

fn parse_ascii(bytes: &[u8], sink: &mut dyn FnMut([[f32; 3]; 3])) -> Result<Stl, StlError> {
    let b = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF][..]).unwrap_or(bytes);
    let start = b
        .iter()
        .position(|c| !c.is_ascii_whitespace())
        .unwrap_or(b.len());
    if !b[start..].starts_with(b"solid") {
        return Err(StlError::Malformed("not_stl"));
    }
    let mut out = Stl::default();
    let mut lines = 0u64;
    let mut poly: Vec<[f32; 3]> = Vec::new();
    let mut in_loop = false;
    let mut first = true;
    let mut seen_facet = false;
    for raw in b[start..].split(|c| *c == b'\n') {
        lines += 1;
        if lines > MAX_LINES {
            return Err(StlError::Limit("lines"));
        }
        let line = String::from_utf8_lossy(raw);
        let line = line.trim();
        if first {
            first = false;
            out.name = line
                .strip_prefix("solid")
                .unwrap_or("")
                .trim()
                .chars()
                .take(128)
                .collect();
            continue;
        }
        let mut it = line.split_ascii_whitespace();
        match it.next() {
            Some("facet") => seen_facet = true,
            Some("outer") => {
                in_loop = true;
                poly.clear();
            }
            Some("vertex") => {
                if !in_loop {
                    return Err(StlError::Malformed("vertex_outside_loop"));
                }
                if poly.len() >= 1024 {
                    return Err(StlError::Limit("loop_vertices"));
                }
                let mut p = [0.0f32; 3];
                for c in &mut p {
                    *c = it
                        .next()
                        .and_then(|t| t.parse::<f32>().ok())
                        .filter(|v| v.is_finite())
                        .ok_or(StlError::Malformed("vertex"))?;
                }
                poly.push(p);
            }
            Some("endloop") => {
                in_loop = false;
                // A loop of more than three vertices is fanned (non-standard but seen).
                for i in 2..poly.len() {
                    out.triangles += 1;
                    if out.triangles > MAX_TRIANGLES {
                        return Err(StlError::Limit("triangles"));
                    }
                    let t = [poly[0], poly[i - 1], poly[i]];
                    for v in t {
                        grow(&mut out.bounds, v);
                    }
                    sink(t);
                }
            }
            Some("endsolid") => break,
            _ => {}
        }
    }
    if !seen_facet && out.triangles == 0 && !b[start..].windows(8).any(|w| w == b"endsolid") {
        return Err(StlError::Malformed("not_stl"));
    }
    Ok(out)
}
