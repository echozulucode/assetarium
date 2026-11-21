//! The FBX node reader (contract v5 §19.26.2), shared by the facts (`fbx.rs`) and the renderer
//! (`asset-render`, `#[path]`). std and flate2 only. Owner: WP-76A1.
//!
//! Binary FBX 7000-7999 (13-byte node records below 7500, 25-byte from 7500) and ASCII FBX 7.x.
//! Both walks are iterative with an explicit stack and bounded by [`NodeLimits`]. A [`Visitor`]
//! receives `open(name, depth, props) -> Visit` and `close(name, depth)`; `close` follows only an
//! `open` that returned [`Visit::Enter`]. Properties are read lazily ([`Props::read`]), and an
//! array is never decoded by the walk: [`read_f64s`], [`read_f32s`], [`read_i32s`] and
//! [`read_i64s`] decode one under an [`ElementBudget`], checking sizes before allocating.
//!
//! Everything read here is untrusted data. The ASCII `a:` payload lines are never tokenized by the
//! walk; [`Props::read`] only locates them (the renderer decodes them on demand).

use std::io::Read;

pub const BINARY_MAGIC: &[u8] = b"Kaydara FBX Binary  \0";

/// What the visitor wants after `open`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Visit {
    /// Do not walk the node's children (and do not call `close`).
    Skip,
    Enter,
}

/// Bounds of a walk.
#[derive(Clone, Copy, Debug)]
pub struct NodeLimits {
    /// Node records visited (binary); past it the walk stops with [`Walked::node_limit`].
    pub max_nodes: u64,
    /// Nesting depth; past it the walk fails with `limit:depth`.
    pub max_depth: usize,
    /// ASCII lines; past it the walk stops with [`Walked::line_limit`].
    pub max_lines: u64,
}

/// Elements a zlib array reserves before any has inflated (FE-8 L6); it grows from there.
const ZLIB_FIRST_RESERVE: usize = 1 << 16;

/// `asset_analyze::Limits` defaults (2M nodes, depth 64, 4M lines).
pub const DEFAULT_NODE_LIMITS: NodeLimits = NodeLimits {
    max_nodes: 2_000_000,
    max_depth: 64,
    max_lines: 4_000_000,
};

/// How a walk ended (an `Err` is a file that could not be walked at all).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Walked {
    pub binary: bool,
    /// Binary: the header version. ASCII: `FBXVersion`, else the `; FBX a.b` comment, else 0.
    pub version: u32,
    pub node_limit: bool,
    pub line_limit: bool,
    /// ASCII: nodes still open at the end of the text.
    pub unterminated: bool,
}

pub trait Visitor {
    fn open(&mut self, name: &[u8], depth: usize, props: &Props<'_>) -> Visit;
    fn close(&mut self, name: &[u8], depth: usize);
}

/// Where an array's elements are.
#[derive(Clone, Copy, Debug)]
pub enum ArrayData<'a> {
    /// Binary, encoding 0: the `len * elem` bytes the record holds.
    Raw(&'a [u8]),
    /// Binary, encoding 1: the compressed bytes (`clen` of them).
    Zlib(&'a [u8]),
    /// ASCII: the text after `a:` up to the closing `}` (empty when there is none).
    Ascii(&'a str),
}

#[derive(Clone, Copy, Debug)]
pub struct ArrayRef<'a> {
    /// `f d l i b`; 0 for ASCII (untyped).
    pub kind: u8,
    /// Declared element count (ASCII: the `*N` count, 0 when it does not parse).
    pub len: u64,
    /// Binary: the compressed-length field as written (for raw arrays it must equal
    /// `len * elem`, checked when decoding).
    pub clen: u64,
    pub data: ArrayData<'a>,
}

#[derive(Clone, Copy, Debug)]
pub enum Prop<'a> {
    /// `Y C B I L` (and ASCII integers).
    Int(i64),
    /// `F D` (and ASCII non-integers).
    Float(f64),
    /// `S` (binary: the raw bytes; ASCII: the quoted text).
    Str(&'a [u8]),
    /// `R` (binary only).
    Raw(&'a [u8]),
    Array(ArrayRef<'a>),
}

impl Prop<'_> {
    pub fn as_f64(&self) -> Option<f64> {
        match *self {
            Prop::Int(i) => Some(i as f64),
            Prop::Float(f) => Some(f),
            _ => None,
        }
    }
    pub fn as_i64(&self) -> Option<i64> {
        match *self {
            Prop::Int(i) => Some(i),
            Prop::Float(f) if f.is_finite() && f.fract() == 0.0 => Some(f as i64),
            _ => None,
        }
    }
    pub fn as_str_bytes(&self) -> Option<&[u8]> {
        match self {
            Prop::Str(s) => Some(s),
            _ => None,
        }
    }
}

/// The properties read from one node.
#[derive(Debug, Default)]
pub struct PropList<'a> {
    pub items: Vec<Prop<'a>>,
    /// Binary: an array header was out of bounds or a decompression bomb (reading stopped there).
    pub fault: bool,
}

/// A node's properties, read on demand.
#[derive(Clone, Copy, Debug)]
pub enum Props<'a> {
    Binary {
        b: &'a [u8],
        start: u64,
        end: u64,
        count: u64,
    },
    Ascii {
        /// The text after the colon, trimmed, without a trailing `{`.
        body: &'a str,
        /// The text after this node's line (for an array's `a:` payload).
        after: &'a str,
    },
}

impl<'a> Props<'a> {
    pub fn is_binary(&self) -> bool {
        matches!(self, Props::Binary { .. })
    }

    /// The first `max` properties (binary: `max` records, `R` included; ASCII: `max` values).
    /// Binary reading stops quietly at the first malformed property (`fault` set when it is an
    /// array header).
    pub fn read(&self, max: usize) -> PropList<'a> {
        match *self {
            Props::Binary {
                b,
                start,
                end,
                count,
            } => read_binary(b, start, end, count, max),
            Props::Ascii { body, after } => read_ascii(body, after, max),
        }
    }
}

// ------------------------------------------------------------------ walk

/// Walk an FBX file. `Err` reasons: `malformed`, `unsupported:version`, `limit:depth`.
pub fn walk(bytes: &[u8], lim: &NodeLimits, v: &mut dyn Visitor) -> Result<Walked, String> {
    if bytes.starts_with(BINARY_MAGIC) {
        walk_binary(bytes, lim, v)
    } else {
        walk_ascii(bytes, lim, v)
    }
}

fn rd_u32(b: &[u8], at: u64) -> Option<u32> {
    let at = usize::try_from(at).ok()?;
    let s = b.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn rd_u64(b: &[u8], at: u64) -> Option<u64> {
    let at = usize::try_from(at).ok()?;
    let s = b.get(at..at.checked_add(8)?)?;
    Some(u64::from_le_bytes([
        s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7],
    ]))
}

fn walk_binary(b: &[u8], lim: &NodeLimits, v: &mut dyn Visitor) -> Result<Walked, String> {
    if b.len() < 27 {
        return Err("malformed".into());
    }
    let version = rd_u32(b, 23).unwrap_or(0);
    if !(7000..=7999).contains(&version) {
        return Err("unsupported:version".into());
    }
    let mut out = Walked {
        binary: true,
        version,
        ..Default::default()
    };
    let wide = version >= 7500;
    let hdr: u64 = if wide { 25 } else { 13 };
    let file_len = b.len() as u64;
    // (end offset, name start, name end) of each open node
    let mut stack: Vec<(u64, usize, usize)> = Vec::new();
    let mut pos: u64 = 27;
    let mut nodes: u64 = 0;
    loop {
        let cend = stack.last().map(|s| s.0).unwrap_or(file_len);
        if pos >= cend {
            match stack.pop() {
                None => break,
                Some((_, ns, ne)) => {
                    v.close(&b[ns..ne], stack.len());
                    continue;
                }
            }
        }
        if pos + hdr > cend {
            return Err("malformed".into());
        }
        let (end, nprops, plen) = if wide {
            (
                rd_u64(b, pos).ok_or("malformed")?,
                rd_u64(b, pos + 8).ok_or("malformed")?,
                rd_u64(b, pos + 16).ok_or("malformed")?,
            )
        } else {
            (
                rd_u32(b, pos).ok_or("malformed")? as u64,
                rd_u32(b, pos + 4).ok_or("malformed")? as u64,
                rd_u32(b, pos + 8).ok_or("malformed")? as u64,
            )
        };
        let name_len = *b.get((pos + hdr - 1) as usize).ok_or("malformed")? as u64;
        if end == 0 {
            // Null record: ends the children of the enclosing node.
            match stack.pop() {
                None => break,
                Some((e, ns, ne)) => {
                    v.close(&b[ns..ne], stack.len());
                    pos = e;
                    continue;
                }
            }
        }
        let props_start = pos + hdr + name_len;
        if end < props_start || end > cend {
            return Err("malformed".into());
        }
        let props_end = props_start.checked_add(plen).ok_or("malformed")?;
        if props_end > end {
            return Err("malformed".into());
        }
        nodes += 1;
        if nodes > lim.max_nodes {
            out.node_limit = true;
            break;
        }
        let (ns, ne) = ((pos + hdr) as usize, props_start as usize);
        let depth = stack.len();
        let props = Props::Binary {
            b,
            start: props_start,
            end: props_end,
            count: nprops,
        };
        let visit = v.open(&b[ns..ne], depth, &props);
        if props_end < end {
            if visit == Visit::Skip {
                pos = end;
                continue;
            }
            if stack.len() + 1 > lim.max_depth {
                return Err("limit:depth".into());
            }
            stack.push((end, ns, ne));
            pos = props_end;
        } else {
            if visit == Visit::Enter {
                v.close(&b[ns..ne], depth);
            }
            pos = end;
        }
    }
    Ok(out)
}

fn read_binary(b: &[u8], start: u64, end: u64, count: u64, max: usize) -> PropList<'_> {
    let mut out = PropList::default();
    let mut p = start;
    let n = count.min(max as u64);
    for _ in 0..n {
        if p >= end {
            break;
        }
        let Some(&t) = b.get(p as usize) else { break };
        p += 1;
        let fixed = match t {
            b'C' | b'B' => 1,
            b'Y' => 2,
            b'I' | b'F' => 4,
            b'D' | b'L' => 8,
            _ => 0,
        };
        if fixed > 0 {
            if p + fixed > end {
                break;
            }
            let s = &b[p as usize..(p + fixed) as usize];
            let prop = match t {
                b'C' | b'B' => Prop::Int(s[0] as i64),
                b'Y' => Prop::Int(i16::from_le_bytes([s[0], s[1]]) as i64),
                b'I' => Prop::Int(i32::from_le_bytes([s[0], s[1], s[2], s[3]]) as i64),
                b'F' => Prop::Float(f32::from_le_bytes([s[0], s[1], s[2], s[3]]) as f64),
                b'D' => Prop::Float(f64::from_le_bytes([
                    s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7],
                ])),
                _ => Prop::Int(i64::from_le_bytes([
                    s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7],
                ])),
            };
            out.items.push(prop);
            p += fixed;
        } else if t == b'S' || t == b'R' {
            let Some(len) = rd_u32(b, p) else { break };
            p += 4;
            if p + len as u64 > end {
                break;
            }
            let s = &b[p as usize..(p + len as u64) as usize];
            out.items.push(if t == b'S' {
                Prop::Str(s)
            } else {
                Prop::Raw(s)
            });
            p += len as u64;
        } else if matches!(t, b'f' | b'd' | b'l' | b'i' | b'b') {
            let elem = elem_size(t);
            let (Some(len), Some(enc), Some(clen)) =
                (rd_u32(b, p), rd_u32(b, p + 4), rd_u32(b, p + 8))
            else {
                break;
            };
            p += 12;
            let (len, clen) = (len as u64, clen as u64);
            let compressed = enc == 1;
            let data_len = if compressed { clen } else { len * elem };
            let ok = (enc == 0 || enc == 1)
                && p + data_len <= end
                // zlib cannot expand more than ~1032:1; a larger claim is a decompression bomb
                && (!compressed || len * elem <= clen.saturating_mul(1100) + 64);
            if !ok {
                out.fault = true;
                break;
            }
            let data = &b[p as usize..(p + data_len) as usize];
            out.items.push(Prop::Array(ArrayRef {
                kind: t,
                len,
                clen,
                data: if compressed {
                    ArrayData::Zlib(data)
                } else {
                    ArrayData::Raw(data)
                },
            }));
            p += data_len;
        } else {
            break;
        }
    }
    out
}

fn elem_size(kind: u8) -> u64 {
    match kind {
        b'b' => 1,
        b'f' | b'i' => 4,
        _ => 8,
    }
}

// ------------------------------------------------------------------ ASCII

fn walk_ascii(bytes: &[u8], lim: &NodeLimits, v: &mut dyn Visitor) -> Result<Walked, String> {
    let head = &bytes[..bytes.len().min(4096)];
    let head_s = String::from_utf8_lossy(head);
    if !(head_s.trim_start().starts_with("; FBX") || head_s.contains("FBXHeaderExtension")) {
        return Err("malformed".into());
    }
    // Lossy conversion of the whole text equals per-line conversion: `\n` never belongs to a
    // multi-byte sequence.
    let owned;
    let text: &str = match std::str::from_utf8(bytes) {
        Ok(s) => s,
        Err(_) => {
            owned = String::from_utf8_lossy(bytes).into_owned();
            &owned
        }
    };
    let mut out = Walked::default();
    let mut stack: Vec<&str> = Vec::new();
    let mut skip_depth = 0usize;
    let mut version = 0u32;
    let mut lines = 0u64;
    let mut off = 0usize;
    for raw in text.split('\n') {
        let after = &text[(off + raw.len() + 1).min(text.len())..];
        off += raw.len() + 1;
        lines += 1;
        if lines > lim.max_lines {
            out.line_limit = true;
            break;
        }
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix(';') {
            // The comment sets the version only while it is 0; `FBXVersion` always sets it.
            if version == 0 {
                if let Some(ver) = rest.trim().strip_prefix("FBX ") {
                    let mut it = ver.split(|ch: char| !ch.is_ascii_digit());
                    let (a, b2) = (
                        it.next().and_then(|x| x.parse::<u32>().ok()),
                        it.next().and_then(|x| x.parse::<u32>().ok()),
                    );
                    if let (Some(a), Some(b2)) = (a, b2) {
                        version = a.wrapping_mul(1000).wrapping_add(b2.wrapping_mul(100));
                    }
                }
            }
            continue;
        }
        if line.starts_with('}') {
            if skip_depth > 0 {
                skip_depth -= 1;
            } else if let Some(name) = stack.pop() {
                v.close(name.as_bytes(), stack.len());
            }
            continue;
        }
        let Some(colon) = line.find(':') else {
            continue;
        };
        let name = line[..colon].trim();
        if name.is_empty() || name.contains([' ', '"', ',']) {
            continue;
        }
        if name == "a" {
            continue; // array payload line: never tokenized
        }
        let rest = line[colon + 1..].trim();
        if name == "FBXVersion" {
            if let Ok(x) = rest.parse::<u32>() {
                version = x;
            }
        }
        let opens = rest.ends_with('{');
        if skip_depth > 0 {
            if opens {
                skip_depth += 1;
            }
            continue;
        }
        let body = if opens {
            rest[..rest.len() - 1].trim_end()
        } else {
            rest
        };
        let depth = stack.len();
        let visit = v.open(name.as_bytes(), depth, &Props::Ascii { body, after });
        if opens {
            if visit == Visit::Skip {
                skip_depth = 1;
                continue;
            }
            if stack.len() + 1 > lim.max_depth {
                return Err("limit:depth".into());
            }
            stack.push(name);
        } else if visit == Visit::Enter {
            v.close(name.as_bytes(), depth);
        }
    }
    out.unterminated = !stack.is_empty() || skip_depth > 0;
    out.version = version;
    Ok(out)
}

fn read_ascii<'a>(body: &'a str, after: &'a str, max: usize) -> PropList<'a> {
    let mut out = PropList::default();
    let b = body.as_bytes();
    let mut i = 0;
    while i < b.len() && out.items.len() < max {
        while i < b.len() && (b[i] == b' ' || b[i] == b'\t' || b[i] == b',') {
            i += 1;
        }
        if i >= b.len() {
            break;
        }
        if b[i] == b'"' {
            let st = i + 1;
            let mut j = st;
            while j < b.len() && b[j] != b'"' {
                j += 1;
            }
            out.items.push(Prop::Str(&b[st..j.min(b.len())]));
            i = j + 1;
        } else {
            let st = i;
            while i < b.len() && b[i] != b',' {
                i += 1;
            }
            let tok = body[st..i].trim();
            if let Some(n) = tok.strip_prefix('*') {
                out.items.push(Prop::Array(ArrayRef {
                    kind: 0,
                    len: n.trim().parse().unwrap_or(0),
                    clen: 0,
                    data: ArrayData::Ascii(ascii_payload(after)),
                }));
            } else if let Ok(v) = tok.parse::<i64>() {
                out.items.push(Prop::Int(v));
            } else if let Ok(v) = tok.parse::<f64>() {
                out.items.push(Prop::Float(v));
            }
        }
    }
    out
}

/// The `a:` payload that follows an array node's line: the first non-empty line must be `a:`;
/// continuation lines run up to a line that starts with `}` or `;` or holds a `:`.
fn ascii_payload(after: &str) -> &str {
    let mut off = 0usize;
    let mut start: Option<usize> = None;
    let mut end = 0usize;
    for line in after.split('\n') {
        let line_start = off;
        off += line.len() + 1;
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        match start {
            None => {
                let Some(colon) = line.find(':') else {
                    return "";
                };
                if line[..colon].trim() != "a" {
                    return "";
                }
                start = Some(line_start + colon + 1);
                end = line_start + line.len();
            }
            Some(_) => {
                if t.starts_with('}') || t.starts_with(';') || t.contains(':') {
                    break;
                }
                end = line_start + line.len();
            }
        }
    }
    match start {
        Some(s) if s <= end && end <= after.len() => &after[s..end],
        _ => "",
    }
}

// ------------------------------------------------------------------ arrays

/// Elements that may still be decoded (over every array of one file).
#[derive(Clone, Copy, Debug)]
pub struct ElementBudget {
    pub remaining: u64,
}

impl ElementBudget {
    pub fn new(max_elements: u64) -> ElementBudget {
        ElementBudget {
            remaining: max_elements,
        }
    }

    fn take(&mut self, n: u64) -> Result<(), String> {
        if n > self.remaining {
            return Err("limit:elements".into());
        }
        self.remaining -= n;
        Ok(())
    }
}

/// One decoded element type.
trait Elem: Copy {
    fn from_kind(kind: u8, b: &[u8]) -> Option<Self>;
    fn from_token(tok: &str) -> Option<Self>;
}

fn le8(b: &[u8]) -> [u8; 8] {
    [b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]
}

fn le4(b: &[u8]) -> [u8; 4] {
    [b[0], b[1], b[2], b[3]]
}

fn num_of(kind: u8, b: &[u8]) -> Option<f64> {
    Some(match kind {
        b'd' => f64::from_le_bytes(le8(b)),
        b'f' => f32::from_le_bytes(le4(b)) as f64,
        b'i' => i32::from_le_bytes(le4(b)) as f64,
        b'l' => i64::from_le_bytes(le8(b)) as f64,
        b'b' => b[0] as f64,
        _ => return None,
    })
}

fn int_of(kind: u8, b: &[u8]) -> Option<i64> {
    Some(match kind {
        b'i' => i32::from_le_bytes(le4(b)) as i64,
        b'l' => i64::from_le_bytes(le8(b)),
        b'b' => b[0] as i64,
        _ => return None,
    })
}

impl Elem for f64 {
    fn from_kind(kind: u8, b: &[u8]) -> Option<f64> {
        num_of(kind, b)
    }
    fn from_token(tok: &str) -> Option<f64> {
        tok.parse::<f64>().ok()
    }
}

impl Elem for f32 {
    fn from_kind(kind: u8, b: &[u8]) -> Option<f32> {
        num_of(kind, b).map(|x| x as f32)
    }
    fn from_token(tok: &str) -> Option<f32> {
        tok.parse::<f64>().ok().map(|x| x as f32)
    }
}

impl Elem for i64 {
    fn from_kind(kind: u8, b: &[u8]) -> Option<i64> {
        int_of(kind, b)
    }
    fn from_token(tok: &str) -> Option<i64> {
        tok.parse::<i64>().ok()
    }
}

impl Elem for i32 {
    fn from_kind(kind: u8, b: &[u8]) -> Option<i32> {
        int_of(kind, b).and_then(|x| i32::try_from(x).ok())
    }
    fn from_token(tok: &str) -> Option<i32> {
        tok.parse::<i64>().ok().and_then(|x| i32::try_from(x).ok())
    }
}

fn decode<T: Elem>(a: &ArrayRef<'_>, budget: &mut ElementBudget) -> Result<Vec<T>, String> {
    let bad = || "malformed:array".to_string();
    match a.data {
        ArrayData::Ascii(text) => {
            budget.take(a.len)?;
            // At most one number per two payload bytes ("0,"): never allocate past the text.
            let cap = (a.len as usize).min(text.len() / 2 + 1);
            let mut out = Vec::with_capacity(cap);
            for tok in text.split(',') {
                let tok = tok.trim();
                if tok.is_empty() {
                    continue;
                }
                if out.len() as u64 >= a.len {
                    return Err(bad());
                }
                out.push(T::from_token(tok).ok_or_else(bad)?);
            }
            Ok(out)
        }
        ArrayData::Raw(data) => {
            if T::from_kind(a.kind, &[0u8; 8]).is_none() {
                return Err(bad());
            }
            let elem = elem_size(a.kind);
            let n = a.len.checked_mul(elem).ok_or_else(bad)?;
            if data.len() as u64 != n || a.clen != n {
                return Err(bad());
            }
            budget.take(a.len)?;
            data.chunks_exact(elem as usize)
                .map(|c| T::from_kind(a.kind, c).ok_or_else(bad))
                .collect()
        }
        ArrayData::Zlib(data) => {
            if T::from_kind(a.kind, &[0u8; 8]).is_none() {
                return Err(bad());
            }
            let elem = elem_size(a.kind) as usize;
            let n = a.len.checked_mul(elem as u64).ok_or_else(bad)?;
            if n > (data.len() as u64).saturating_mul(1100) + 64 {
                return Err(bad());
            }
            budget.take(a.len)?;
            let mut z = flate2::read::ZlibDecoder::new(data).take(n + 1);
            // FE-8 L6: nothing is reserved on the header's word. The vector starts small and
            // grows (at most doubling, never past `len`) as elements actually inflate, so a
            // garbage stream claiming the whole element budget costs one small block.
            let len = a.len as usize;
            let mut out: Vec<T> = Vec::with_capacity(len.min(ZLIB_FIRST_RESERVE));
            let mut buf = vec![0u8; 64 * 1024];
            let mut carry: Vec<u8> = Vec::with_capacity(elem);
            let mut got = 0u64;
            loop {
                let k = z.read(&mut buf).map_err(|_| bad())?;
                if k == 0 {
                    break;
                }
                got += k as u64;
                if got > n {
                    return Err(bad());
                }
                let mut chunk = &buf[..k];
                if !carry.is_empty() {
                    let need = elem - carry.len();
                    let take = need.min(chunk.len());
                    carry.extend_from_slice(&chunk[..take]);
                    chunk = &chunk[take..];
                    if carry.len() == elem {
                        out.push(T::from_kind(a.kind, &carry).ok_or_else(bad)?);
                        carry.clear();
                    }
                }
                let whole = chunk.len() / elem * elem;
                let more = whole / elem;
                if out.capacity() - out.len() < more {
                    let want = (out.len() + more).max(out.capacity() * 2).min(len);
                    out.reserve_exact(want.saturating_sub(out.len()));
                }
                for c in chunk[..whole].chunks_exact(elem) {
                    out.push(T::from_kind(a.kind, c).ok_or_else(bad)?);
                }
                carry.extend_from_slice(&chunk[whole..]);
            }
            if got != n {
                return Err(bad());
            }
            Ok(out)
        }
    }
}

/// Decode a numeric array (`d f i l b`, or ASCII numbers) as `f64`.
pub fn read_f64s(a: &ArrayRef<'_>, budget: &mut ElementBudget) -> Result<Vec<f64>, String> {
    decode(a, budget)
}

/// As [`read_f64s`], narrowed to `f32` while decoding (no `f64` copy is held).
pub fn read_f32s(a: &ArrayRef<'_>, budget: &mut ElementBudget) -> Result<Vec<f32>, String> {
    decode(a, budget)
}

/// Decode an integer array (`i l b`, or ASCII integers); a value outside `i32` is
/// `malformed:array`.
pub fn read_i32s(a: &ArrayRef<'_>, budget: &mut ElementBudget) -> Result<Vec<i32>, String> {
    decode(a, budget)
}

/// Decode an integer array (`i l b`, or ASCII integers) as `i64`.
pub fn read_i64s(a: &ArrayRef<'_>, budget: &mut ElementBudget) -> Result<Vec<i64>, String> {
    decode(a, budget)
}

// ------------------------------------------------------------------ names (facts and renderer)

/// A string property as text. Binary strings are cut to `max_chars * 4 + 64` bytes before the
/// lossy conversion (as the WP-41 facts did); ASCII strings are already text.
pub fn prop_string(s: &[u8], binary: bool, max_chars: usize) -> String {
    let take = if binary {
        s.len().min(max_chars * 4 + 64)
    } else {
        s.len()
    };
    String::from_utf8_lossy(&s[..take]).into_owned()
}

/// `Name` of a binary `Name\0\x01Class` or ASCII `Class::Name` object name.
pub fn object_name(raw: &str) -> &str {
    if let Some(i) = raw.find('\0') {
        &raw[..i]
    } else if let Some(i) = raw.find("::") {
        &raw[i + 2..]
    } else {
        raw
    }
}

pub fn final_component(p: &str) -> &str {
    p.rsplit(['/', '\\']).next().unwrap_or(p)
}

pub fn looks_absolute(p: &str) -> bool {
    p.starts_with('/') || p.starts_with('\\') || p.as_bytes().get(1) == Some(&b':')
}

fn cut(s: &str, max_chars: usize) -> String {
    s.chars().take(max_chars).collect()
}

/// A `Texture`/`Video` file name as the facts record it: `FileName` keeps only its final
/// component; `RelativeFilename` is kept unless it looks absolute (then its final component).
/// Both are cut to `max_chars`. `None` for an empty string.
pub fn texture_name(file_name_node: bool, s: &str, max_chars: usize) -> Option<String> {
    if s.is_empty() {
        None
    } else if file_name_node || looks_absolute(s) {
        Some(cut(final_component(s), max_chars))
    } else {
        Some(cut(s, max_chars))
    }
}
