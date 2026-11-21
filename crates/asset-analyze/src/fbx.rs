//! FBX facts and texture references (§19.2.4, §19.2.7). Owner: WP-41; WP-76A1 (contract v5
//! §19.26.2) moved it onto the shared node reader `parse/fbxnode.rs` with byte-identical output.
//!
//! Binary FBX (`Kaydara FBX Binary  \0`, versions 7000–7999; 64-bit offsets from 7500) and ASCII
//! FBX: one bounded, iterative walk of the nodes (`fbxnode::walk`), with this file as its
//! visitor. Array properties are never decompressed here: element counts come from the array
//! header (`arrayLength`), and ASCII `a:` payload lines are never tokenized. Texture references:
//! `Texture`/`Video` objects' `RelativeFilename` (preferred) and `FileName` (absolute paths from
//! the artist's machine: only the final component is used, and it is matched in the FBX's own
//! folder).

use serde::{Deserialize, Serialize};

use std::collections::{HashMap, HashSet};

use crate::limits::{envelope, push_name};
use crate::{AnalysisEnvelope, AnalysisStatus, IndexFacts, Limits};

// The array decoders and accessors serve the renderer (`asset-render`, `#[path]`).
#[allow(dead_code)]
#[path = "parse/fbxnode.rs"]
pub(crate) mod node;

use node::{object_name, texture_name, Visit};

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

/// The texture URIs the renderer will request for an FBX (contract v5 §19.26.2):
/// `facts.textures[].lookup` in fact order, non-empty, first occurrence only.
pub fn deps(bytes: &[u8], limits: &Limits) -> Vec<String> {
    crate::limits::no_panic(|| {
        if bytes.len() as u64 > limits.max_file_bytes {
            return Vec::new();
        }
        let Ok(env) = run(bytes, limits) else {
            return Vec::new();
        };
        let mut seen = HashSet::new();
        env.facts
            .get("textures")
            .and_then(|t| t.as_array())
            .into_iter()
            .flatten()
            .filter_map(|t| t.get("lookup").and_then(|l| l.as_str()))
            .filter(|l| !l.is_empty() && seen.insert(l.to_string()))
            .map(str::to_owned)
            .collect()
    })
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
                    let file = kind == Kind::FileName;
                    if let Some(name) = texture_name(file, s, lim.max_name_chars) {
                        if file {
                            t.file_name = Some(name);
                        } else {
                            t.relative = Some(name);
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

// ------------------------------------------------------------------ the walk

/// The shared reader's properties in the shape the collector has always used: binary strings
/// cut and converted as before, `R` dropped, arrays reduced to their header (never inflated).
fn facts_props<'a>(list: &node::PropList<'a>, binary: bool, limits: &Limits) -> Vec<Prop<'a>> {
    list.items
        .iter()
        .filter_map(|p| match *p {
            node::Prop::Int(i) => Some(Prop::Int(i)),
            node::Prop::Float(f) => Some(Prop::Float(f)),
            node::Prop::Str(s) => Some(Prop::Str(node::prop_string(
                s,
                binary,
                limits.max_name_chars,
            ))),
            node::Prop::Raw(_) => None,
            node::Prop::Array(a) => Some(match a.data {
                node::ArrayData::Raw(data) => Prop::Array {
                    len: a.len,
                    compressed: false,
                    data,
                    elem: node_elem(a.kind),
                },
                node::ArrayData::Zlib(_) => Prop::Array {
                    len: a.len,
                    compressed: true,
                    data: &[],
                    elem: node_elem(a.kind),
                },
                node::ArrayData::Ascii(_) => Prop::Array {
                    len: a.len,
                    compressed: true,
                    data: &[],
                    elem: 0,
                },
            }),
        })
        .collect()
}

fn node_elem(kind: u8) -> u8 {
    match kind {
        b'b' => 1,
        b'f' | b'i' => 4,
        _ => 8,
    }
}

/// The collector as a visitor: each node's kind comes from its parent's kind and its name.
struct Facts<'l> {
    c: Collector<'l>,
    kinds: Vec<Kind>,
    binary: bool,
    warn_arrays: bool,
}

impl node::Visitor for Facts<'_> {
    fn open(&mut self, name: &[u8], _depth: usize, props: &node::Props<'_>) -> Visit {
        let parent = self.kinds.last().copied().unwrap_or(Kind::Root);
        let mut kind = classify(parent, name);
        if wants_props(kind) {
            let list = props.read(6);
            if list.fault {
                self.warn_arrays = true;
            }
            let props = facts_props(&list, self.binary, self.c.limits);
            kind = self.c.open(kind, &props);
        } else {
            kind = self.c.open(kind, &[]);
        }
        self.kinds.push(kind);
        Visit::Enter
    }

    fn close(&mut self, _name: &[u8], _depth: usize) {
        if let Some(k) = self.kinds.pop() {
            self.c.close(k);
        }
    }
}

fn run(bytes: &[u8], limits: &Limits) -> Result<AnalysisEnvelope, String> {
    let binary = bytes.starts_with(node::BINARY_MAGIC);
    let lim = node::NodeLimits {
        max_nodes: limits.max_fbx_nodes,
        max_depth: limits.max_fbx_depth,
        max_lines: limits.max_text_lines,
    };
    let mut v = Facts {
        c: Collector::new(limits),
        kinds: Vec::new(),
        binary,
        warn_arrays: false,
    };
    let w = node::walk(bytes, &lim, &mut v)?;
    let mut c = v.c;
    c.f.version = w.version;
    if binary {
        if w.node_limit {
            c.partial = true;
            c.warn("limit:nodes");
        }
        if v.warn_arrays {
            c.partial = true;
            c.warn("array_bounds");
        }
    } else {
        if w.line_limit {
            c.partial = true;
            c.warn("limit:text_lines");
        }
        if w.unterminated {
            c.partial = true;
            c.warn("unterminated");
        }
        if w.version == 0 {
            return Err("malformed".into());
        }
    }
    Ok(c.finish(binary))
}
