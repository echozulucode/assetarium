//! FBX facts and texture references (§19.2.4, §19.2.7). Owner: WP-41.
//!
//! Binary FBX (`Kaydara FBX Binary  \0`, versions 7100–7700; 64-bit offsets from 7500): a bounded,
//! iterative walk of the node records. Array properties are never decompressed: element counts
//! come from the array header (`arrayLength`), so no zlib is needed. ASCII FBX: line scan for the
//! same nodes. Texture references: `Texture`/`Video` objects' `RelativeFilename` (preferred) and
//! `FileName` (absolute paths from the artist's machine: only the final component is used, and it
//! is matched in the FBX's own folder).

use serde::{Deserialize, Serialize};

use std::collections::{HashMap, HashSet};

use crate::limits::{envelope, push_name};
use crate::{AnalysisEnvelope, AnalysisStatus, IndexFacts, Limits};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FbxFacts {
    pub version: u32,
    pub binary: bool,
    pub geometries: u32,
    /// Sum of `Vertices` array lengths / 3.
    pub vertices: u64,
    /// From `PolygonVertexIndex` lengths (fan-triangulated estimate).
    pub triangles_est: u64,
    pub materials: Vec<String>,
    pub textures: Vec<FbxTexture>,
    /// `Model` nodes of type `LimbNode` (joint names, untrusted, cut per Limits).
    pub bones: Vec<String>,
    /// `AnimationStack` names with at least one `AnimationCurve` reachable.
    pub clips: Vec<String>,
    /// `GlobalSettings` UpAxis / UnitScaleFactor when present.
    pub up_axis: Option<i32>,
    pub unit_scale: Option<f64>,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FbxTexture {
    pub relative: Option<String>,
    /// Final path component of `FileName` (never the full absolute path: it names the artist's
    /// machine and is not needed).
    pub file_name: Option<String>,
    /// The name used for matching: `relative` if present, else `file_name`.
    pub lookup: String,
}

const BINARY_MAGIC: &[u8] = b"Kaydara FBX Binary  \0";

/// The texture URIs the renderer will request for an FBX (contract v5 §19.26.2):
/// `facts.textures[].lookup` in fact order, non-empty, first occurrence only.
pub fn deps(_bytes: &[u8], _limits: &Limits) -> Vec<String> {
    todo!("WP-76A1: §19.26.2 fbx::deps")
}

pub fn analyze_fbx(bytes: &[u8], limits: &Limits) -> AnalysisEnvelope {
    match run(bytes, limits) {
        Ok(env) => env,
        Err(reason) => crate::failed("fbx", crate::versions::FBX, reason),
    }
}

// ------------------------------------------------------------------ shared model

/// What a node means to the fact collector; decided from the parent kind and the node name only.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Root,
    Objects,
    GlobalSettings,
    Props70,
    Connections,
    Geometry,
    GeometryOther,
    Material,
    Texture,
    Video,
    Model,
    AnimStack,
    AnimCurve,
    Vertices,
    PolyIdx,
    FileName,
    RelFileName,
    SettingP,
    Conn,
    Other,
}

fn classify(parent: Kind, name: &[u8]) -> Kind {
    match parent {
        Kind::Root => match name {
            b"Objects" => Kind::Objects,
            b"GlobalSettings" => Kind::GlobalSettings,
            b"Connections" => Kind::Connections,
            _ => Kind::Other,
        },
        Kind::Objects => match name {
            b"Geometry" => Kind::Geometry,
            b"Material" => Kind::Material,
            b"Texture" => Kind::Texture,
            b"Video" => Kind::Video,
            b"Model" => Kind::Model,
            b"AnimationStack" => Kind::AnimStack,
            b"AnimationCurve" => Kind::AnimCurve,
            _ => Kind::Other,
        },
        Kind::Geometry => match name {
            b"Vertices" => Kind::Vertices,
            b"PolygonVertexIndex" => Kind::PolyIdx,
            _ => Kind::Other,
        },
        Kind::Texture | Kind::Video => {
            if name.eq_ignore_ascii_case(b"FileName") {
                Kind::FileName
            } else if name.eq_ignore_ascii_case(b"RelativeFilename") {
                Kind::RelFileName
            } else {
                Kind::Other
            }
        }
        Kind::GlobalSettings if name == b"Properties70" => Kind::Props70,
        Kind::Props70 if name == b"P" => Kind::SettingP,
        Kind::Connections if name == b"C" => Kind::Conn,
        _ => Kind::Other,
    }
}

/// Does the collector read this node's properties?
fn wants_props(k: Kind) -> bool {
    matches!(
        k,
        Kind::Geometry
            | Kind::Material
            | Kind::Model
            | Kind::AnimStack
            | Kind::AnimCurve
            | Kind::Vertices
            | Kind::PolyIdx
            | Kind::FileName
            | Kind::RelFileName
            | Kind::SettingP
            | Kind::Conn
    )
}

#[derive(Debug)]
enum Prop<'a> {
    Str(String),
    Int(i64),
    Float(f64),
    /// Array header: element count, whether the data is compressed (never inflated), and the raw
    /// data when stored uncompressed.
    Array {
        len: u64,
        compressed: bool,
        data: &'a [u8],
        elem: u8,
    },
}

fn object_name(raw: &str) -> &str {
    // Binary: `Name\0\x01Class`; ASCII: `Class::Name`.
    if let Some(i) = raw.find('\0') {
        &raw[..i]
    } else if let Some(i) = raw.find("::") {
        &raw[i + 2..]
    } else {
        raw
    }
}

fn final_component(p: &str) -> &str {
    p.rsplit(['/', '\\']).next().unwrap_or(p)
}

fn looks_absolute(p: &str) -> bool {
    p.starts_with('/') || p.starts_with('\\') || p.as_bytes().get(1) == Some(&b':')
}

struct Collector<'l> {
    limits: &'l Limits,
    f: FbxFacts,
    partial: bool,
    trunc: bool,
    poly_exact_tris: u64,
    elements: u64,
    stacks: Vec<(i64, String)>,
    curves: Vec<i64>,
    edges: HashMap<i64, Vec<i64>>,
    n_edges: usize,
    cur_tex: Option<FbxTexture>,
    tex_seen: HashSet<(Option<String>, Option<String>)>,
    pending_poly_len: u64,
}

impl<'l> Collector<'l> {
    fn new(limits: &'l Limits) -> Self {
        Collector {
            limits,
            f: FbxFacts::default(),
            partial: false,
            trunc: false,
            poly_exact_tris: 0,
            elements: 0,
            stacks: Vec::new(),
            curves: Vec::new(),
            edges: HashMap::new(),
            n_edges: 0,
            cur_tex: None,
            tex_seen: HashSet::new(),
            pending_poly_len: 0,
        }
    }

    fn warn(&mut self, w: &str) {
        if self.f.warnings.len() < self.limits.max_names && !self.f.warnings.iter().any(|x| x == w)
        {
            self.f.warnings.push(w.to_owned());
        }
    }

    fn open(&mut self, kind: Kind, props: &[Prop<'_>]) -> Kind {
        let lim = self.limits;
        match kind {
            Kind::Geometry => {
                let is_mesh = match props.get(2) {
                    Some(Prop::Str(s)) => s == "Mesh",
                    _ => true,
                };
                if is_mesh {
                    self.f.geometries = self.f.geometries.saturating_add(1);
                    Kind::Geometry
                } else {
                    Kind::GeometryOther
                }
            }
            Kind::Material => {
                if let Some(Prop::Str(s)) = props.get(1) {
                    push_name(&mut self.f.materials, object_name(s), lim, &mut self.trunc);
                }
                kind
            }
            Kind::Texture | Kind::Video => {
                self.cur_tex = Some(FbxTexture::default());
                kind
            }
            Kind::Model => {
                if let (Some(Prop::Str(n)), Some(Prop::Str(t))) = (props.get(1), props.get(2)) {
                    if t == "LimbNode" {
                        push_name(&mut self.f.bones, object_name(n), lim, &mut self.trunc);
                    }
                }
                kind
            }
            Kind::AnimStack => {
                let id = match props.first() {
                    Some(Prop::Int(i)) => *i,
                    _ => 0,
                };
                let name = match props.get(1) {
                    Some(Prop::Str(s)) => object_name(s).to_owned(),
                    _ => String::new(),
                };
                if self.stacks.len() < 100_000 {
                    self.stacks.push((id, name));
                }
                kind
            }
            Kind::AnimCurve => {
                if let Some(Prop::Int(i)) = props.first() {
                    if self.curves.len() < 2_000_000 {
                        self.curves.push(*i);
                    }
                }
                kind
            }
            Kind::Vertices => {
                if let Some(Prop::Array { len, .. }) = props.first() {
                    self.f.vertices = self.f.vertices.saturating_add(*len / 3);
                }
                kind
            }
            Kind::PolyIdx => {
                if let Some(Prop::Array {
                    len,
                    compressed,
                    data,
                    elem,
                }) = props.first()
                {
                    // Uncompressed i32 arrays give the exact fan-triangulated count.
                    if !*compressed
                        && *elem == 4
                        && self.elements + *len <= self.limits.max_elements
                    {
                        self.elements += *len;
                        let mut n = 0u64;
                        let mut tris = 0u64;
                        for c in data.chunks_exact(4) {
                            n += 1;
                            if i32::from_le_bytes([c[0], c[1], c[2], c[3]]) < 0 {
                                tris += n.saturating_sub(2);
                                n = 0;
                            }
                        }
                        if n > 0 {
                            tris += n.saturating_sub(2);
                        }
                        self.poly_exact_tris += tris;
                    } else {
                        // Compressed (never inflated): assume triangles.
                        self.pending_poly_len += *len;
                    }
                }
                kind
            }
            Kind::FileName | Kind::RelFileName => {
                if let (Some(Prop::Str(s)), Some(t)) = (props.first(), self.cur_tex.as_mut()) {
                    if !s.is_empty() {
                        if kind == Kind::FileName {
                            t.file_name = Some(crate::limits::cut(final_component(s), lim));
                        } else if looks_absolute(s) {
                            t.relative = Some(crate::limits::cut(final_component(s), lim));
                        } else {
                            t.relative = Some(crate::limits::cut(s, lim));
                        }
                    }
                }
                kind
            }
            Kind::SettingP => {
                if let Some(Prop::Str(n)) = props.first() {
                    let v = props.last();
                    match (n.as_str(), v) {
                        ("UpAxis", Some(Prop::Int(i))) => self.f.up_axis = Some(*i as i32),
                        ("UnitScaleFactor", Some(Prop::Float(x))) if x.is_finite() => {
                            self.f.unit_scale = Some(*x)
                        }
                        ("UnitScaleFactor", Some(Prop::Int(i))) => {
                            self.f.unit_scale = Some(*i as f64)
                        }
                        _ => {}
                    }
                }
                kind
            }
            Kind::Conn => {
                if let (Some(Prop::Int(c)), Some(Prop::Int(p))) = (props.get(1), props.get(2)) {
                    if self.n_edges < 4_000_000 {
                        self.n_edges += 1;
                        self.edges.entry(*c).or_default().push(*p);
                    } else {
                        self.partial = true;
                        self.warn("limit:connections");
                    }
                }
                kind
            }
            _ => kind,
        }
    }

    fn close(&mut self, kind: Kind) {
        if matches!(kind, Kind::Texture | Kind::Video) {
            if let Some(mut t) = self.cur_tex.take() {
                t.lookup = t
                    .relative
                    .clone()
                    .or_else(|| t.file_name.clone())
                    .unwrap_or_default();
                if !t.lookup.is_empty()
                    && self
                        .tex_seen
                        .insert((t.relative.clone(), t.file_name.clone()))
                {
                    if self.f.textures.len() < self.limits.max_names {
                        self.f.textures.push(t);
                    } else {
                        self.trunc = true;
                    }
                }
            }
        }
    }

    fn finish(mut self, binary: bool) -> AnalysisEnvelope {
        self.f.binary = binary;
        // Stacks with at least one AnimationCurve reachable upwards through the connections.
        let mut visited: HashSet<i64> = HashSet::new();
        let mut queue: Vec<i64> = Vec::new();
        for c in &self.curves {
            if visited.insert(*c) {
                queue.push(*c);
            }
        }
        while let Some(id) = queue.pop() {
            if let Some(ps) = self.edges.get(&id) {
                for p in ps {
                    if visited.insert(*p) {
                        queue.push(*p);
                    }
                }
            }
        }
        let mut clip_count = 0u32;
        let stacks = std::mem::take(&mut self.stacks);
        for (id, name) in &stacks {
            if visited.contains(id) {
                clip_count += 1;
                push_name(&mut self.f.clips, name, self.limits, &mut self.trunc);
            }
        }
        self.f.triangles_est = self.poly_exact_tris + self.pending_poly_len / 3;
        if self.trunc {
            self.warn("truncated");
        }
        let index = IndexFacts {
            rig: crate::rig::rig_signature(self.f.bones.iter().map(String::as_str)),
            clips: Some(clip_count),
            triangles: Some(self.f.triangles_est),
            ..Default::default()
        };
        let (status, reason) = if self.partial {
            (AnalysisStatus::Partial, Some("limit".to_owned()))
        } else {
            (AnalysisStatus::Ok, None)
        };
        envelope("fbx", crate::versions::FBX, status, reason, index, &self.f)
    }
}

// ------------------------------------------------------------------ binary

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

/// Read up to `max` properties of one node; stops quietly at the first malformed one.
fn read_props<'a>(
    b: &'a [u8],
    start: u64,
    end: u64,
    count: u64,
    max: usize,
    limits: &Limits,
    warn: &mut bool,
) -> Vec<Prop<'a>> {
    let mut out = Vec::new();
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
            out.push(prop);
            p += fixed;
        } else if t == b'S' || t == b'R' {
            let Some(len) = rd_u32(b, p) else { break };
            p += 4;
            if p + len as u64 > end {
                break;
            }
            if t == b'S' {
                let take = (len as usize).min(limits.max_name_chars * 4 + 64);
                let raw = &b[p as usize..p as usize + take];
                out.push(Prop::Str(String::from_utf8_lossy(raw).into_owned()));
            }
            p += len as u64;
        } else if matches!(t, b'f' | b'd' | b'l' | b'i' | b'b') {
            let elem: u64 = match t {
                b'b' => 1,
                b'f' | b'i' => 4,
                _ => 8,
            };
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
                *warn = true;
                break;
            }
            let data = if compressed {
                &b[0..0]
            } else {
                &b[p as usize..(p + data_len) as usize]
            };
            out.push(Prop::Array {
                len,
                compressed,
                data,
                elem: elem as u8,
            });
            p += data_len;
        } else {
            break;
        }
    }
    out
}

fn run_binary(bytes: &[u8], limits: &Limits) -> Result<AnalysisEnvelope, String> {
    if bytes.len() < 27 {
        return Err("malformed".into());
    }
    let version = rd_u32(bytes, 23).unwrap_or(0);
    if !(7000..=7999).contains(&version) {
        return Err("unsupported:version".into());
    }
    let wide = version >= 7500;
    let hdr: u64 = if wide { 25 } else { 13 };
    let file_len = bytes.len() as u64;
    let mut c = Collector::new(limits);
    c.f.version = version;

    let mut stack: Vec<(u64, Kind)> = Vec::new();
    let mut pos: u64 = 27;
    let mut nodes: u64 = 0;
    let mut warn_arrays = false;
    loop {
        let (cend, parent) = stack
            .last()
            .map(|(e, k)| (*e, *k))
            .unwrap_or((file_len, Kind::Root));
        if pos >= cend {
            match stack.pop() {
                None => break,
                Some((_, k)) => {
                    c.close(k);
                    continue;
                }
            }
        }
        if pos + hdr > cend {
            return Err("malformed".into());
        }
        let (end, nprops, plen) = if wide {
            (
                rd_u64(bytes, pos).ok_or("malformed")?,
                rd_u64(bytes, pos + 8).ok_or("malformed")?,
                rd_u64(bytes, pos + 16).ok_or("malformed")?,
            )
        } else {
            (
                rd_u32(bytes, pos).ok_or("malformed")? as u64,
                rd_u32(bytes, pos + 4).ok_or("malformed")? as u64,
                rd_u32(bytes, pos + 8).ok_or("malformed")? as u64,
            )
        };
        let name_len = *bytes.get((pos + hdr - 1) as usize).ok_or("malformed")? as u64;
        if end == 0 {
            // Null record: ends the children of the enclosing node.
            match stack.pop() {
                None => break,
                Some((e, k)) => {
                    c.close(k);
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
        if nodes > limits.max_fbx_nodes {
            c.partial = true;
            c.warn("limit:nodes");
            break;
        }
        let name = &bytes[(pos + hdr) as usize..props_start as usize];
        let mut kind = classify(parent, name);
        if wants_props(kind) {
            let props = read_props(
                bytes,
                props_start,
                props_end,
                nprops,
                6,
                limits,
                &mut warn_arrays,
            );
            kind = c.open(kind, &props);
        } else {
            kind = c.open(kind, &[]);
        }
        if props_end < end {
            if stack.len() + 1 > limits.max_fbx_depth {
                return Err("limit:depth".into());
            }
            stack.push((end, kind));
            pos = props_end;
        } else {
            c.close(kind);
            pos = end;
        }
    }
    if warn_arrays {
        c.partial = true;
        c.warn("array_bounds");
    }
    Ok(c.finish(true))
}

// ------------------------------------------------------------------ ASCII

fn ascii_props(s: &str, max: usize) -> Vec<Prop<'static>> {
    let mut out = Vec::new();
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() && out.len() < max {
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
            out.push(Prop::Str(s[st..j.min(b.len())].to_owned()));
            i = j + 1;
        } else {
            let st = i;
            while i < b.len() && b[i] != b',' {
                i += 1;
            }
            let tok = s[st..i].trim();
            if let Some(n) = tok.strip_prefix('*') {
                out.push(Prop::Array {
                    len: n.trim().parse().unwrap_or(0),
                    compressed: true,
                    data: &[],
                    elem: 0,
                });
            } else if let Ok(v) = tok.parse::<i64>() {
                out.push(Prop::Int(v));
            } else if let Ok(v) = tok.parse::<f64>() {
                out.push(Prop::Float(v));
            }
        }
    }
    out
}

fn run_ascii(bytes: &[u8], limits: &Limits) -> Result<AnalysisEnvelope, String> {
    let head = &bytes[..bytes.len().min(4096)];
    let head_s = String::from_utf8_lossy(head);
    if !(head_s.trim_start().starts_with("; FBX") || head_s.contains("FBXHeaderExtension")) {
        return Err("malformed".into());
    }
    let mut c = Collector::new(limits);
    let mut stack: Vec<Kind> = Vec::new();
    let mut lines = 0u64;
    for raw in bytes.split(|b| *b == b'\n') {
        lines += 1;
        if lines > limits.max_text_lines {
            c.partial = true;
            c.warn("limit:text_lines");
            break;
        }
        let line = String::from_utf8_lossy(raw);
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix(';') {
            if c.f.version == 0 {
                if let Some(v) = rest.trim().strip_prefix("FBX ") {
                    let mut it = v.split(|ch: char| !ch.is_ascii_digit());
                    let (a, b2) = (
                        it.next().and_then(|x| x.parse::<u32>().ok()),
                        it.next().and_then(|x| x.parse::<u32>().ok()),
                    );
                    if let (Some(a), Some(b2)) = (a, b2) {
                        c.f.version = a * 1000 + b2 * 100;
                    }
                }
            }
            continue;
        }
        if line.starts_with('}') {
            if let Some(k) = stack.pop() {
                c.close(k);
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
            if let Ok(v) = rest.parse::<u32>() {
                c.f.version = v;
            }
        }
        let opens = rest.ends_with('{');
        let body = if opens {
            rest[..rest.len() - 1].trim_end()
        } else {
            rest
        };
        let parent = stack.last().copied().unwrap_or(Kind::Root);
        let mut kind = classify(parent, name.as_bytes());
        if wants_props(kind) {
            let props = ascii_props(body, 6);
            kind = c.open(kind, &props);
        } else {
            kind = c.open(kind, &[]);
        }
        if opens {
            if stack.len() + 1 > limits.max_fbx_depth {
                return Err("limit:depth".into());
            }
            stack.push(kind);
        } else {
            c.close(kind);
        }
    }
    if !stack.is_empty() {
        c.partial = true;
        c.warn("unterminated");
    }
    if c.f.version == 0 {
        return Err("malformed".into());
    }
    Ok(c.finish(false))
}

fn run(bytes: &[u8], limits: &Limits) -> Result<AnalysisEnvelope, String> {
    if bytes.starts_with(BINARY_MAGIC) {
        run_binary(bytes, limits)
    } else {
        run_ascii(bytes, limits)
    }
}
