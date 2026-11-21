//! FBX geometry (contract v5 §19.26.2). Owner: WP-76A1 (analyzer-engineer).
//!
//! Binary FBX 7000–7999 and ASCII FBX 7.x through the node reader shared with `asset-analyze`
//! (`parse/fbxnode.rs`, `#[path]`): `Objects/Model` meshes with their connected geometry, layer
//! elements (normals, UVs, materials), the model transform chain, `GlobalSettings` axes,
//! materials and textures (embedded `Video` content, else `fetch` of the `lookup` names).
//! Skinned meshes in bind pose. The §19.3.1 camera, shading, supersampling and coverage retry.
//!
//! Notes on choices the contract leaves open:
//! - a textured material multiplies the texture by its diffuse colour (as three.js FBXLoader,
//!   which the 3D viewer uses);
//! - an array that fails to decode fails the render (`Limit` for the element budget, else
//!   `Malformed`), so a file never renders half-read;
//! - a layer element that cannot be resolved for every corner is dropped for that geometry
//!   (flat normals, no UVs);
//! - the lookups `fetch` may see are rebuilt here exactly as the facts build
//!   `textures[].lookup` (the default limits: 512 entries, names cut at 128 chars).

use crate::model::ModelOptions;
use crate::raster::{render_best, Img, Mat, Prim, Scene, TexBudget, TexRef, V3};
use crate::{Fetch, Raster, RenderError};
use std::collections::{HashMap, HashSet};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Arc;

#[allow(dead_code)]
#[path = "../../asset-analyze/src/parse/fbxnode.rs"]
mod node;

use node::{ArrayRef, ElementBudget, Prop, Props, Visit};

/// Most models and geometries read.
pub const MAX_MODELS: usize = 100_000;
pub const MAX_GEOMETRIES: usize = 100_000;
/// Most triangles drawn; more is `Limit`. FE-8 H2: 1,000,000, not the 4,000,000 of contract v5
/// §19.26.2. The draw lists cost ~50 bytes per corner (position, normal, UV, index and the
/// rasterizer's projection), so 4M triangles of one 94 KB file (zlib index array, `AllSame`
/// layers) peaked at 780 MB and took 2.5 s before the first sample, past the §19.25.4 bar
/// (512 MB, 2 s) whatever the fill budget does. 1M triangles is plenty for a 512 px thumbnail.
pub const MAX_TRIANGLES: u64 = 1_000_000;
/// Longest model parent chain followed.
pub const MAX_CHAIN: usize = 256;
/// Vertex transforms one render may make (FE-8 H1): each (model, geometry) pair transforms the
/// vertices its polygons use, once. Drawn corners are at most 3 per triangle, so within the
/// triangle cap this is never reached; it bounds the work if that ever changes.
pub const MAX_TRANSFORMS: u64 = 3 * MAX_TRIANGLES;
/// Most `fetch` calls one render makes.
const MAX_FETCH_CALLS: usize = 256;
/// Largest embedded `Video` `Content` decoded, and all embedded content kept, in bytes.
const MAX_CONTENT: usize = 16 * 1024 * 1024;
const MAX_CONTENT_TOTAL: usize = 64 * 1024 * 1024;
/// The facts' defaults (`asset_analyze::Limits`): texture entries and name length.
const FACT_MAX_NAMES: usize = 512;
const FACT_MAX_NAME_CHARS: usize = 128;
/// Grey of faces without a material (linear).
const GREY: [f32; 4] = [0.8, 0.8, 0.8, 1.0];
/// Longest supersampled side (as `mesh.rs`).
const MAX_SUPERSAMPLED_SIDE: u32 = 2048;

/// What one render read and drew (tests and diagnostics).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FbxReport {
    pub triangles: usize,
    /// Mesh models drawn (a geometry shared by several models counts once per model).
    pub models_drawn: usize,
    /// Polygons dropped: fewer than 3 vertices, or an index out of range.
    pub polygons_dropped: u64,
    /// Parent chains cut at a repeated model (cycles) or at [`MAX_CHAIN`].
    pub chains_cut: u64,
    /// `fetch` calls, in order.
    pub fetched: Vec<String>,
    /// Textures decoded from embedded `Video` content.
    pub embedded: usize,
    /// Vertex transforms made (FE-8 H1: the used vertices of each (model, geometry) pair).
    pub transforms: u64,
    /// Texture decodes saved by equal content, textures reduced to fit, textures left out for
    /// want of room (FE-8 H3, `raster::TexBudget`).
    pub textures_reused: usize,
    pub textures_reduced: usize,
    pub textures_refused: usize,
}

/// Draw an FBX (§19.26.2). Textures only through `fetch`, called only with the
/// `asset_analyze::deps("fbx", ..)` strings; ASCII 6.x is `Unsupported` (placeholder).
pub fn render_fbx(
    bytes: &[u8],
    fetch: Fetch<'_>,
    opts: &ModelOptions,
) -> Result<Raster, RenderError> {
    render_fbx_report(bytes, fetch, opts).map(|(r, _)| r)
}

/// [`render_fbx`] with what was read and drawn.
pub fn render_fbx_report(
    bytes: &[u8],
    fetch: Fetch<'_>,
    opts: &ModelOptions,
) -> Result<(Raster, FbxReport), RenderError> {
    match catch_unwind(AssertUnwindSafe(|| render_inner(bytes, fetch, opts))) {
        Ok(r) => r,
        Err(_) => Err(RenderError::Malformed(
            "renderer panicked on this file".into(),
        )),
    }
}

fn render_inner(
    bytes: &[u8],
    fetch: Fetch<'_>,
    opts: &ModelOptions,
) -> Result<(Raster, FbxReport), RenderError> {
    if bytes.len() as u64 > opts.max_fetch_bytes {
        return Err(RenderError::Limit(
            "model file exceeds the byte limit".into(),
        ));
    }
    let mut c = Collect::new(opts.max_elements);
    let walked =
        node::walk(bytes, &node::DEFAULT_NODE_LIMITS, &mut c).map_err(|e| match e.as_str() {
            "unsupported:version" => RenderError::Unsupported("FBX version".into()),
            x if x.starts_with("limit:") => RenderError::Limit(format!("FBX {x}")),
            x => RenderError::Malformed(format!("FBX {x}")),
        })?;
    if let Some(e) = c.error.take() {
        return Err(e);
    }
    if walked.node_limit {
        return Err(RenderError::Limit("FBX limit:nodes".into()));
    }
    if walked.line_limit {
        return Err(RenderError::Limit("FBX limit:text_lines".into()));
    }
    if !walked.binary && walked.version < 7000 {
        return Err(if walked.version == 0 {
            RenderError::Malformed("FBX without a version".into())
        } else {
            RenderError::Unsupported("ASCII FBX before 7.0".into())
        });
    }
    let mut report = FbxReport::default();
    let ss = opts
        .ss
        .min((MAX_SUPERSAMPLED_SIDE / opts.size.max(1)).max(1));
    let sc = build(&c, fetch, opts, ss, &mut report)?;
    report.triangles = sc.tris;
    let r = render_best(&sc, opts.size, ss, opts.textures)?;
    Ok((r, report))
}

// ------------------------------------------------------------------ collection

#[derive(Default)]
struct ModelRec {
    id: i64,
    mesh: bool,
    vecs: HashMap<String, [f64; 3]>,
    rotation_order: i64,
}

#[derive(Default)]
struct LayerRec {
    mapping: String,
    reference: String,
    data: Option<Vec<f32>>,
    index: Option<Vec<i32>>,
}

#[derive(Default)]
struct GeomRec {
    verts: Option<Vec<f64>>,
    poly: Option<Vec<i32>>,
    normals: Option<LayerRec>,
    uvs: Option<LayerRec>,
    mats: Option<LayerRec>,
}

#[derive(Default)]
struct MatRec {
    diffuse_color: Option<[f64; 3]>,
    diffuse: Option<[f64; 3]>,
    factor: Option<f64>,
}

#[derive(Default)]
struct TexRec {
    relative: Option<String>,
    file_name: Option<String>,
    content: Option<Vec<u8>>,
}

impl TexRec {
    fn lookup(&self) -> String {
        self.relative
            .clone()
            .or_else(|| self.file_name.clone())
            .unwrap_or_default()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LayerKind {
    Normal,
    Uv,
    Material,
}

#[derive(Clone, Copy)]
enum Ctx {
    Other,
    Global,
    GlobalP70,
    Objects,
    Conns,
    Model(usize),
    ModelP70(usize),
    Geom(i64),
    Layer(i64, LayerKind),
    Material(i64),
    MaterialP70(i64),
    /// A `Texture` (false) or `Video` (true) with its id.
    Tex(i64, bool),
}

struct Collect {
    stack: Vec<Ctx>,
    budget: ElementBudget,
    error: Option<RenderError>,
    up_axis: i64,
    up_sign: i64,
    models: Vec<ModelRec>,
    model_ix: HashMap<i64, usize>,
    geoms: HashMap<i64, GeomRec>,
    geom_order: Vec<i64>,
    materials: HashMap<i64, MatRec>,
    textures: HashMap<i64, TexRec>,
    videos: HashMap<i64, TexRec>,
    cur_tex: Option<TexRec>,
    content_total: usize,
    /// `(kind is OO, child, parent, property)` in file order.
    conns: Vec<(bool, i64, i64, Option<String>)>,
    /// The facts' `textures[].lookup` set (what `fetch` may be asked for).
    allowed: HashSet<String>,
    pairs: HashSet<(Option<String>, Option<String>)>,
}

impl Collect {
    fn new(max_elements: u64) -> Collect {
        Collect {
            stack: Vec::new(),
            budget: ElementBudget::new(max_elements),
            error: None,
            up_axis: 1,
            up_sign: 1,
            models: Vec::new(),
            model_ix: HashMap::new(),
            geoms: HashMap::new(),
            geom_order: Vec::new(),
            materials: HashMap::new(),
            textures: HashMap::new(),
            videos: HashMap::new(),
            cur_tex: None,
            content_total: 0,
            conns: Vec::new(),
            allowed: HashSet::new(),
            pairs: HashSet::new(),
        }
    }

    fn fail(&mut self, e: String) {
        if self.error.is_none() {
            self.error = Some(if e.starts_with("limit:") {
                RenderError::Limit(format!("FBX {e}"))
            } else {
                RenderError::Malformed(format!("FBX {e}"))
            });
        }
    }

    fn f64s(&mut self, a: &ArrayRef<'_>) -> Option<Vec<f64>> {
        match node::read_f64s(a, &mut self.budget) {
            Ok(v) => Some(v),
            Err(e) => {
                self.fail(e);
                None
            }
        }
    }

    fn f32s(&mut self, a: &ArrayRef<'_>) -> Option<Vec<f32>> {
        match node::read_f32s(a, &mut self.budget) {
            Ok(v) => Some(v),
            Err(e) => {
                self.fail(e);
                None
            }
        }
    }

    fn i32s(&mut self, a: &ArrayRef<'_>) -> Option<Vec<i32>> {
        match node::read_i32s(a, &mut self.budget) {
            Ok(v) => Some(v),
            Err(e) => {
                self.fail(e);
                None
            }
        }
    }

    /// The `Texture`/`Video` just closed: kept by id, and its lookup allowed as the facts list
    /// it (non-empty, first occurrence of the (relative, file name) pair, at most 512 pairs).
    fn close_tex(&mut self, id: i64, video: bool) {
        let Some(t) = self.cur_tex.take() else { return };
        let lookup = t.lookup();
        if !lookup.is_empty()
            && self.pairs.len() < FACT_MAX_NAMES
            && self.pairs.insert((t.relative.clone(), t.file_name.clone()))
        {
            self.allowed.insert(lookup);
        }
        let map = if video {
            &mut self.videos
        } else {
            &mut self.textures
        };
        map.entry(id).or_insert(t);
    }
}

fn first_array<'a>(props: &Props<'a>) -> Option<ArrayRef<'a>> {
    match props.read(1).items.first() {
        Some(Prop::Array(a)) => Some(*a),
        _ => None,
    }
}

fn str_eq(p: Option<&Prop<'_>>, s: &[u8]) -> bool {
    matches!(p, Some(Prop::Str(x)) if *x == s)
}

fn string_of(p: Option<&Prop<'_>>, binary: bool) -> Option<String> {
    match p {
        Some(Prop::Str(s)) => Some(node::prop_string(s, binary, FACT_MAX_NAME_CHARS)),
        _ => None,
    }
}

/// `P: "name", type, label, flags, values...`: the name and the numbers after the flags.
fn p70(props: &Props<'_>) -> Option<(Vec<u8>, Vec<f64>)> {
    let l = props.read(8);
    let name = l.items.first()?.as_str_bytes()?.to_vec();
    let nums = l.items.iter().skip(4).filter_map(|p| p.as_f64()).collect();
    Some((name, nums))
}

fn vec3(n: &[f64]) -> Option<[f64; 3]> {
    (n.len() >= 3 && n[..3].iter().all(|x| x.is_finite())).then(|| [n[0], n[1], n[2]])
}

impl node::Visitor for Collect {
    fn open(&mut self, name: &[u8], _depth: usize, props: &Props<'_>) -> Visit {
        if self.error.is_some() {
            return Visit::Skip;
        }
        let parent = self.stack.last().copied();
        let binary = props.is_binary();
        let ctx = match (parent, name) {
            (None, b"GlobalSettings") => Ctx::Global,
            (None, b"Objects") => Ctx::Objects,
            (None, b"Connections") => Ctx::Conns,
            (None, _) => return Visit::Skip,
            (Some(Ctx::Global), b"Properties70") => Ctx::GlobalP70,
            (Some(Ctx::GlobalP70), b"P") => {
                if let Some((n, v)) = p70(props) {
                    match (n.as_slice(), v.first()) {
                        (b"UpAxis", Some(x)) => self.up_axis = *x as i64,
                        (b"UpAxisSign", Some(x)) => self.up_sign = *x as i64,
                        _ => {}
                    }
                }
                Ctx::Other
            }
            (Some(Ctx::Objects), b"Model") => {
                let l = props.read(3);
                let Some(id) = l.items.first().and_then(|p| p.as_i64()) else {
                    return Visit::Skip;
                };
                if self.models.len() >= MAX_MODELS {
                    self.fail("limit:models".into());
                    return Visit::Skip;
                }
                if self.model_ix.contains_key(&id) {
                    return Visit::Skip;
                }
                self.model_ix.insert(id, self.models.len());
                self.models.push(ModelRec {
                    id,
                    mesh: str_eq(l.items.get(2), b"Mesh"),
                    ..Default::default()
                });
                Ctx::Model(self.models.len() - 1)
            }
            (Some(Ctx::Objects), b"Geometry") => {
                let l = props.read(3);
                let Some(id) = l.items.first().and_then(|p| p.as_i64()) else {
                    return Visit::Skip;
                };
                if !str_eq(l.items.get(2), b"Mesh") || self.geoms.contains_key(&id) {
                    return Visit::Skip;
                }
                if self.geoms.len() >= MAX_GEOMETRIES {
                    self.fail("limit:geometries".into());
                    return Visit::Skip;
                }
                self.geoms.insert(id, GeomRec::default());
                self.geom_order.push(id);
                Ctx::Geom(id)
            }
            (Some(Ctx::Objects), b"Material") => {
                let Some(id) = props.read(1).items.first().and_then(|p| p.as_i64()) else {
                    return Visit::Skip;
                };
                self.materials.entry(id).or_default();
                Ctx::Material(id)
            }
            (Some(Ctx::Objects), b"Texture") | (Some(Ctx::Objects), b"Video") => {
                let id = props
                    .read(1)
                    .items
                    .first()
                    .and_then(|p| p.as_i64())
                    .unwrap_or(i64::MIN);
                self.cur_tex = Some(TexRec::default());
                Ctx::Tex(id, name == b"Video")
            }
            (Some(Ctx::Objects), _) => return Visit::Skip,
            (Some(Ctx::Model(i)), b"Properties70") => Ctx::ModelP70(i),
            (Some(Ctx::ModelP70(i)), b"P") => {
                if let Some((n, v)) = p70(props) {
                    let m = &mut self.models[i];
                    if n == b"RotationOrder" {
                        m.rotation_order = v.first().map(|x| *x as i64).unwrap_or(0);
                    } else if let Some(x) = vec3(&v) {
                        m.vecs.insert(String::from_utf8_lossy(&n).into_owned(), x);
                    }
                }
                Ctx::Other
            }
            (Some(Ctx::Geom(id)), b"Vertices") => {
                if let Some(a) = first_array(props) {
                    let v = self.f64s(&a);
                    if let Some(g) = self.geoms.get_mut(&id) {
                        g.verts = v;
                    }
                }
                Ctx::Other
            }
            (Some(Ctx::Geom(id)), b"PolygonVertexIndex") => {
                if let Some(a) = first_array(props) {
                    let v = self.i32s(&a);
                    if let Some(g) = self.geoms.get_mut(&id) {
                        g.poly = v;
                    }
                }
                Ctx::Other
            }
            (Some(Ctx::Geom(id)), b"LayerElementNormal")
            | (Some(Ctx::Geom(id)), b"LayerElementUV")
            | (Some(Ctx::Geom(id)), b"LayerElementMaterial") => {
                let kind = match name {
                    b"LayerElementNormal" => LayerKind::Normal,
                    b"LayerElementUV" => LayerKind::Uv,
                    _ => LayerKind::Material,
                };
                let layer = props.read(1).items.first().and_then(|p| p.as_i64());
                let Some(g) = self.geoms.get_mut(&id) else {
                    return Visit::Skip;
                };
                let slot = match kind {
                    LayerKind::Normal => &mut g.normals,
                    LayerKind::Uv => &mut g.uvs,
                    LayerKind::Material => &mut g.mats,
                };
                if layer != Some(0) || slot.is_some() {
                    return Visit::Skip;
                }
                *slot = Some(LayerRec::default());
                Ctx::Layer(id, kind)
            }
            (Some(Ctx::Geom(_)), _) => return Visit::Skip,
            (Some(Ctx::Layer(id, kind)), _) => {
                enum What {
                    Mapping,
                    Reference,
                    Data,
                    Index,
                }
                let what = match (kind, name) {
                    (_, b"MappingInformationType") => What::Mapping,
                    (_, b"ReferenceInformationType") => What::Reference,
                    (LayerKind::Normal, b"Normals")
                    | (LayerKind::Uv, b"UV")
                    | (LayerKind::Material, b"Materials") => What::Data,
                    (LayerKind::Normal, b"NormalsIndex") | (LayerKind::Uv, b"UVIndex") => {
                        What::Index
                    }
                    _ => return Visit::Skip,
                };
                match what {
                    What::Mapping | What::Reference => {
                        let s = string_of(props.read(1).items.first(), binary);
                        if let Some(l) = self.layer(id, kind) {
                            let s = s.unwrap_or_default();
                            if matches!(what, What::Mapping) {
                                l.mapping = s;
                            } else {
                                l.reference = s;
                            }
                        }
                    }
                    What::Data if kind != LayerKind::Material => {
                        if let Some(a) = first_array(props) {
                            let v = self.f32s(&a);
                            if let Some(l) = self.layer(id, kind) {
                                l.data = v;
                            }
                        }
                    }
                    What::Data | What::Index => {
                        if let Some(a) = first_array(props) {
                            let v = self.i32s(&a);
                            if let Some(l) = self.layer(id, kind) {
                                l.index = v;
                            }
                        }
                    }
                }
                Ctx::Other
            }
            (Some(Ctx::Material(id)), b"Properties70") => Ctx::MaterialP70(id),
            (Some(Ctx::MaterialP70(id)), b"P") => {
                if let (Some((n, v)), Some(m)) = (p70(props), self.materials.get_mut(&id)) {
                    match n.as_slice() {
                        b"DiffuseColor" => m.diffuse_color = vec3(&v),
                        b"Diffuse" => m.diffuse = vec3(&v),
                        b"DiffuseFactor" => m.factor = v.first().copied().filter(|x| x.is_finite()),
                        _ => {}
                    }
                }
                Ctx::Other
            }
            (Some(Ctx::Tex(_, video)), _) => {
                let file = name.eq_ignore_ascii_case(b"FileName");
                if file || name.eq_ignore_ascii_case(b"RelativeFilename") {
                    let s = string_of(props.read(1).items.first(), binary);
                    if let (Some(s), Some(t)) = (s, self.cur_tex.as_mut()) {
                        if let Some(n) = node::texture_name(file, &s, FACT_MAX_NAME_CHARS) {
                            if file {
                                t.file_name = Some(n);
                            } else {
                                t.relative = Some(n);
                            }
                        }
                    }
                } else if video && name == b"Content" {
                    if let Some(Prop::Raw(r)) = props.read(1).items.first() {
                        if !r.is_empty()
                            && r.len() <= MAX_CONTENT
                            && self.content_total + r.len() <= MAX_CONTENT_TOTAL
                        {
                            self.content_total += r.len();
                            if let Some(t) = self.cur_tex.as_mut() {
                                t.content = Some(r.to_vec());
                            }
                        }
                    }
                }
                Ctx::Other
            }
            (Some(Ctx::Conns), b"C") => {
                let l = props.read(4);
                let oo = str_eq(l.items.first(), b"OO");
                let op = str_eq(l.items.first(), b"OP");
                if let (true, Some(c), Some(p)) = (
                    oo || op,
                    l.items.get(1).and_then(|p| p.as_i64()),
                    l.items.get(2).and_then(|p| p.as_i64()),
                ) {
                    if self.conns.len() < 4_000_000 {
                        let prop = string_of(l.items.get(3), binary);
                        self.conns.push((oo, c, p, prop));
                    }
                }
                Ctx::Other
            }
            _ => return Visit::Skip,
        };
        self.stack.push(ctx);
        Visit::Enter
    }

    fn close(&mut self, _name: &[u8], _depth: usize) {
        if let Some(Ctx::Tex(id, video)) = self.stack.pop() {
            self.close_tex(id, video);
        }
    }
}

impl Collect {
    fn layer(&mut self, id: i64, kind: LayerKind) -> Option<&mut LayerRec> {
        let g = self.geoms.get_mut(&id)?;
        match kind {
            LayerKind::Normal => g.normals.as_mut(),
            LayerKind::Uv => g.uvs.as_mut(),
            LayerKind::Material => g.mats.as_mut(),
        }
    }
}

// ------------------------------------------------------------------ transforms (f64)

type D4 = [[f64; 4]; 4]; // column-major: m[col][row]

fn d_ident() -> D4 {
    let mut m = [[0.0; 4]; 4];
    for (i, c) in m.iter_mut().enumerate() {
        c[i] = 1.0;
    }
    m
}

fn d_mul(a: &D4, b: &D4) -> D4 {
    let mut r = [[0.0; 4]; 4];
    for c in 0..4 {
        for rw in 0..4 {
            let mut s = 0.0;
            for k in 0..4 {
                s += a[k][rw] * b[c][k];
            }
            r[c][rw] = s;
        }
    }
    r
}

fn d_translate(t: [f64; 3]) -> D4 {
    let mut m = d_ident();
    m[3][0] = t[0];
    m[3][1] = t[1];
    m[3][2] = t[2];
    m
}

fn d_scale(s: [f64; 3]) -> D4 {
    let mut m = d_ident();
    m[0][0] = s[0];
    m[1][1] = s[1];
    m[2][2] = s[2];
    m
}

fn d_rot_axis(axis: usize, deg: f64) -> D4 {
    let (s, c) = deg.to_radians().sin_cos();
    let mut m = d_ident();
    let (i, j) = match axis {
        0 => (1, 2),
        1 => (2, 0),
        _ => (0, 1),
    };
    // column-major: rotate i toward j
    m[i][i] = c;
    m[i][j] = s;
    m[j][i] = -s;
    m[j][j] = c;
    m
}

/// Euler angles (degrees) in an FBX rotation order: 0-5 = XYZ, XZY, YZX, YXZ, ZXY, ZYX, the
/// first axis applied first (column vectors: `R = R_third * R_second * R_first`).
fn d_euler(a: [f64; 3], order: i64) -> D4 {
    let seq: [usize; 3] = match order {
        1 => [0, 2, 1],
        2 => [1, 2, 0],
        3 => [1, 0, 2],
        4 => [2, 0, 1],
        5 => [2, 1, 0],
        _ => [0, 1, 2],
    };
    let mut m = d_ident();
    for ax in seq {
        m = d_mul(&d_rot_axis(ax, a[ax]), &m);
    }
    m
}

fn d_transpose3(m: &D4) -> D4 {
    let mut r = d_ident();
    for c in 0..3 {
        for rw in 0..3 {
            r[c][rw] = m[rw][c];
        }
    }
    r
}

fn neg(v: [f64; 3]) -> [f64; 3] {
    [-v[0], -v[1], -v[2]]
}

impl ModelRec {
    fn v(&self, k: &str, def: [f64; 3]) -> [f64; 3] {
        self.vecs.get(k).copied().unwrap_or(def)
    }

    /// T · Roff · Rp · Rpre · R · Rpost⁻¹ · Rp⁻¹ · Soff · Sp · S · Sp⁻¹.
    fn local(&self) -> D4 {
        let z = [0.0; 3];
        let t = d_translate(self.v("Lcl Translation", z));
        let roff = d_translate(self.v("RotationOffset", z));
        let rp = self.v("RotationPivot", z);
        let rpre = d_euler(self.v("PreRotation", z), 0);
        let r = d_euler(self.v("Lcl Rotation", z), self.rotation_order);
        let rpost_inv = d_transpose3(&d_euler(self.v("PostRotation", z), 0));
        let soff = d_translate(self.v("ScalingOffset", z));
        let sp = self.v("ScalingPivot", z);
        let s = d_scale(self.v("Lcl Scaling", [1.0; 3]));
        let chain = [
            t,
            roff,
            d_translate(rp),
            rpre,
            r,
            rpost_inv,
            d_translate(neg(rp)),
            soff,
            d_translate(sp),
            s,
            d_translate(neg(sp)),
        ];
        chain.iter().fold(d_ident(), |acc, m| d_mul(&acc, m))
    }

    /// Geometric T · R · S (applied to this model's geometry only).
    fn geometric(&self) -> D4 {
        let t = d_translate(self.v("GeometricTranslation", [0.0; 3]));
        let r = d_euler(self.v("GeometricRotation", [0.0; 3]), 0);
        let s = d_scale(self.v("GeometricScaling", [1.0; 3]));
        d_mul(&d_mul(&t, &r), &s)
    }
}

/// `GlobalSettings` up axis turned to +Y (a rotation).
fn axis_matrix(axis: i64, sign: i64) -> D4 {
    let mut m = d_ident();
    match axis {
        // (x, y, z) -> (x, z, -y)
        2 => {
            m[0] = [1.0, 0.0, 0.0, 0.0];
            m[1] = [0.0, 0.0, -1.0, 0.0];
            m[2] = [0.0, 1.0, 0.0, 0.0];
        }
        // (x, y, z) -> (-y, x, z)
        0 => {
            m[0] = [0.0, 1.0, 0.0, 0.0];
            m[1] = [-1.0, 0.0, 0.0, 0.0];
            m[2] = [0.0, 0.0, 1.0, 0.0];
        }
        _ => {}
    }
    if sign == -1 {
        m = d_mul(&d_rot_axis(2, 180.0), &m);
    }
    m
}

fn d_det3(m: &D4) -> f64 {
    m[0][0] * (m[1][1] * m[2][2] - m[2][1] * m[1][2])
        - m[1][0] * (m[0][1] * m[2][2] - m[2][1] * m[0][2])
        + m[2][0] * (m[0][1] * m[1][2] - m[1][1] * m[0][2])
}

/// Inverse-transpose of the upper 3x3 (row-major result: `n[row][col]`).
fn d_normal(m: &D4) -> [[f64; 3]; 3] {
    let a = |r: usize, c: usize| m[c][r];
    let d = d_det3(m);
    let id = if d.abs() < 1e-300 { 0.0 } else { 1.0 / d };
    let mut n = [[0.0; 3]; 3];
    for (r, row) in n.iter_mut().enumerate() {
        for (c, x) in row.iter_mut().enumerate() {
            // inverse-transpose = cofactor / det
            let (r1, r2) = ((r + 1) % 3, (r + 2) % 3);
            let (c1, c2) = ((c + 1) % 3, (c + 2) % 3);
            *x = (a(r1, c1) * a(r2, c2) - a(r1, c2) * a(r2, c1)) * id;
        }
    }
    n
}

// ------------------------------------------------------------------ scene

struct Links {
    parent: HashMap<i64, i64>,
    geoms_of: HashMap<i64, Vec<i64>>,
    mats_of: HashMap<i64, Vec<i64>>,
    tex_of_mat: HashMap<i64, i64>,
    video_of_tex: HashMap<i64, i64>,
}

fn links(c: &Collect) -> Links {
    let mut l = Links {
        parent: HashMap::new(),
        geoms_of: HashMap::new(),
        mats_of: HashMap::new(),
        tex_of_mat: HashMap::new(),
        video_of_tex: HashMap::new(),
    };
    let mut tex_oo: HashMap<i64, i64> = HashMap::new();
    for (oo, ch, pa, prop) in &c.conns {
        let (ch, pa) = (*ch, *pa);
        let parent_model = c.model_ix.contains_key(&pa);
        if *oo && c.model_ix.contains_key(&ch) && (pa == 0 || parent_model) {
            l.parent.entry(ch).or_insert(pa);
        } else if *oo && c.geoms.contains_key(&ch) && parent_model {
            l.geoms_of.entry(pa).or_default().push(ch);
        } else if *oo && c.materials.contains_key(&ch) && parent_model {
            l.mats_of.entry(pa).or_default().push(ch);
        } else if c.textures.contains_key(&ch) && c.materials.contains_key(&pa) {
            if !*oo && prop.as_deref() == Some("DiffuseColor") {
                l.tex_of_mat.entry(pa).or_insert(ch);
            } else if *oo {
                tex_oo.entry(pa).or_insert(ch);
            }
        } else if *oo && c.videos.contains_key(&ch) && c.textures.contains_key(&pa) {
            l.video_of_tex.entry(pa).or_insert(ch);
        }
    }
    for (m, t) in tex_oo {
        l.tex_of_mat.entry(m).or_insert(t);
    }
    l
}

/// Global matrix of every mesh model with geometry; chains memoized when acyclic and uncut.
fn globals(c: &Collect, l: &Links, report: &mut FbxReport) -> HashMap<i64, D4> {
    let mut memo: HashMap<i64, D4> = HashMap::new();
    let mut out = HashMap::new();
    for m in &c.models {
        if !m.mesh || !l.geoms_of.contains_key(&m.id) {
            continue;
        }
        // Walk up: [m, p1, p2, ...] until the root, a memoized node, a repeat or the cap.
        let mut chain = vec![m.id];
        let mut seen = HashSet::from([m.id]);
        let mut base = d_ident();
        let mut clean = true;
        loop {
            let cur = *chain.last().unwrap();
            if chain.len() > 1 {
                if let Some(g) = memo.get(&cur) {
                    base = *g;
                    chain.pop();
                    break;
                }
            }
            let Some(&p) = l.parent.get(&cur) else { break };
            if p == 0 {
                break;
            }
            if !seen.insert(p) || chain.len() >= MAX_CHAIN {
                report.chains_cut += 1;
                clean = false;
                break;
            }
            chain.push(p);
        }
        let mut g = base;
        for id in chain.iter().rev() {
            let rec = &c.models[c.model_ix[id]];
            g = d_mul(&g, &rec.local());
            if clean {
                memo.insert(*id, g);
            }
        }
        out.insert(m.id, g);
    }
    out
}

/// Fan triangles of a polygon index list: `(corner positions of each polygon)` and the triangle
/// count, or `None` as soon as the count passes `max_tris` (nothing larger is built).
fn polygons(
    poly: &[i32],
    nverts: usize,
    dropped: &mut u64,
    max_tris: u64,
) -> Option<(Vec<(usize, usize)>, u64)> {
    // (first corner, corner count) of each valid polygon
    let mut out = Vec::new();
    let mut tris = 0u64;
    let mut start = 0usize;
    let mut ok = true;
    for (k, &raw) in poly.iter().enumerate() {
        let vi = if raw < 0 {
            -(raw as i64) - 1
        } else {
            raw as i64
        };
        if vi < 0 || vi as usize >= nverts {
            ok = false;
        }
        if raw < 0 || k + 1 == poly.len() {
            let n = k + 1 - start;
            if ok && n >= 3 {
                tris += (n - 2) as u64;
                if tris > max_tris {
                    return None;
                }
                out.push((start, n));
            } else {
                *dropped += 1;
            }
            start = k + 1;
            ok = true;
        }
    }
    Some((out, tris))
}

/// The vertices the polygons of `list` use, in first-use order, and each vertex's place in that
/// list (`u32::MAX`: unused) (FE-8 H1).
fn used_vertices(poly: &[i32], list: &[(usize, usize)], nverts: usize) -> (Vec<u32>, Vec<u32>) {
    let mut slot = vec![u32::MAX; nverts];
    let mut used = Vec::new();
    for (start, n) in list {
        for &raw in &poly[*start..*start + *n] {
            let vi = vidx(raw);
            if slot[vi] == u32::MAX {
                slot[vi] = used.len() as u32;
                used.push(vi as u32);
            }
        }
    }
    (used, slot)
}

fn vidx(raw: i32) -> usize {
    if raw < 0 {
        (-(raw as i64) - 1) as usize
    } else {
        raw as usize
    }
}

/// The element index of layer `l` for corner `k` (vertex `vi`, polygon `pi`), after the
/// reference mode.
fn layer_index(l: &LayerRec, k: usize, vi: usize, pi: usize) -> Option<usize> {
    let i = match l.mapping.as_str() {
        "ByPolygonVertex" => k,
        "ByVertice" | "ByVertex" => vi,
        "ByPolygon" => pi,
        "AllSame" => 0,
        _ => return None,
    };
    match l.reference.as_str() {
        "Direct" => Some(i),
        "IndexToDirect" | "Index" => {
            let x = *l.index.as_ref()?.get(i)?;
            usize::try_from(x).ok()
        }
        _ => None,
    }
}

fn material_index(l: Option<&LayerRec>, pi: usize) -> usize {
    let Some(l) = l else { return 0 };
    let Some(m) = l.index.as_ref() else { return 0 };
    let i = if l.mapping == "ByPolygon" { pi } else { 0 };
    m.get(i)
        .and_then(|x| usize::try_from(*x).ok())
        .unwrap_or(usize::MAX)
}

struct Textures<'f> {
    fetch: Fetch<'f>,
    by_lookup: HashMap<String, Option<usize>>,
    by_video: HashMap<i64, Option<usize>>,
    fetches: usize,
    fetch_bytes: u64,
    /// Decoded pixels of this render, one decode per distinct content (FE-8 H3).
    budget: TexBudget,
}

impl Textures<'_> {
    fn decode_img(&mut self, b: &[u8], opts: &ModelOptions, sc: &mut Scene) -> Option<usize> {
        let img = self
            .budget
            .decode(b, |b| {
                let r = crate::image2d::decode_rgba(b, "", opts.max_texture_pixels)?;
                Ok(Arc::new(Img {
                    w: r.width as usize,
                    h: r.height as usize,
                    rgba: r.rgba,
                }))
            })
            .ok()?;
        sc.imgs.push(Some(img));
        Some(sc.imgs.len() - 1)
    }
}

impl Textures<'_> {
    /// The image of a material's texture: embedded `Video` content first, else `fetch` of the
    /// lookup (only a lookup the facts list).
    fn image(
        &mut self,
        c: &Collect,
        l: &Links,
        mat: i64,
        opts: &ModelOptions,
        sc: &mut Scene,
        report: &mut FbxReport,
    ) -> Option<usize> {
        let tex_id = *l.tex_of_mat.get(&mat)?;
        let tex = c.textures.get(&tex_id)?;
        let video_id = l.video_of_tex.get(&tex_id).copied();
        let video = video_id.and_then(|v| c.videos.get(&v));
        if let (Some(vid), Some(v)) = (video_id, video) {
            if let Some(content) = &v.content {
                let img = match self.by_video.get(&vid) {
                    Some(i) => *i,
                    None => {
                        let i = self.decode_img(content, opts, sc);
                        self.by_video.insert(vid, i);
                        i
                    }
                };
                if img.is_some() {
                    report.embedded += 1;
                    return img;
                }
            }
        }
        let lookup = video
            .map(TexRec::lookup)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| tex.lookup());
        if lookup.is_empty() || lookup.contains('\0') || !c.allowed.contains(&lookup) {
            return None;
        }
        if let Some(i) = self.by_lookup.get(&lookup) {
            return *i;
        }
        let mut img = None;
        if self.fetches < MAX_FETCH_CALLS {
            self.fetches += 1;
            report.fetched.push(lookup.clone());
            if let Ok(b) = (self.fetch)(&lookup) {
                self.fetch_bytes += b.len() as u64;
                if self.fetch_bytes <= opts.max_fetch_bytes {
                    img = self.decode_img(&b, opts, sc);
                }
            }
        }
        self.by_lookup.insert(lookup, img);
        img
    }
}

fn build(
    c: &Collect,
    fetch: Fetch<'_>,
    opts: &ModelOptions,
    ss: u32,
    report: &mut FbxReport,
) -> Result<Scene, RenderError> {
    let l = links(c);
    let world = globals(c, &l, report);
    let axis = axis_matrix(c.up_axis, c.up_sign);

    // Triangle count first, so nothing large is built past the limit.
    let mut dropped = 0u64;
    let mut polys: HashMap<i64, Vec<(usize, usize)>> = HashMap::new();
    let mut tris_of: HashMap<i64, u64> = HashMap::new();
    let mut total: u64 = 0;
    for m in &c.models {
        let Some(gs) = l.geoms_of.get(&m.id).filter(|_| world.contains_key(&m.id)) else {
            continue;
        };
        for gid in gs {
            let g = &c.geoms[gid];
            let (Some(v), Some(p)) = (&g.verts, &g.poly) else {
                continue;
            };
            let limit = || RenderError::Limit("FBX exceeds the triangle limit".into());
            let n = match tris_of.get(gid) {
                Some(n) => *n,
                None => {
                    let (list, n) =
                        polygons(p, v.len() / 3, &mut dropped, MAX_TRIANGLES).ok_or_else(limit)?;
                    polys.insert(*gid, list);
                    tris_of.insert(*gid, n);
                    n
                }
            };
            total += n;
            if total > MAX_TRIANGLES {
                return Err(RenderError::Limit("FBX exceeds the triangle limit".into()));
            }
        }
    }
    report.polygons_dropped = dropped;

    let mut sc = Scene::default();
    let mut texs = Textures {
        fetch,
        by_lookup: HashMap::new(),
        by_video: HashMap::new(),
        fetches: 0,
        fetch_bytes: 0,
        budget: TexBudget::new(opts.size, ss, opts.max_texture_pixels),
    };
    // The used vertices of each geometry, found once (FE-8 H1).
    let mut used_of: HashMap<i64, (Vec<u32>, Vec<u32>)> = HashMap::new();
    let mut mat_of: HashMap<Option<i64>, usize> = HashMap::new();
    for m in &c.models {
        let (Some(gs), Some(w)) = (l.geoms_of.get(&m.id), world.get(&m.id)) else {
            continue;
        };
        let mats = l.mats_of.get(&m.id).cloned().unwrap_or_default();
        let base = d_mul(&axis, w);
        let geometric = m.geometric();
        let full = d_mul(&base, &geometric);
        let nm = d_normal(&full);
        let flip = d_det3(&full) < 0.0;
        let mut drew = false;
        for gid in gs {
            let g = &c.geoms[gid];
            let (Some(verts), Some(poly), Some(list)) = (&g.verts, &g.poly, polys.get(gid)) else {
                continue;
            };
            if list.is_empty() {
                continue;
            }
            // Only the vertices the polygons use are transformed, once per (model, geometry)
            // pair (FE-8 H1: one geometry shared by many models was transformed whole for each).
            let (used, slot) = used_of
                .entry(*gid)
                .or_insert_with(|| used_vertices(poly, list, verts.len() / 3));
            report.transforms += used.len() as u64;
            if report.transforms > MAX_TRANSFORMS {
                return Err(RenderError::Limit("FBX transform budget".into()));
            }
            let pos: Vec<V3> = used
                .iter()
                .map(|&vi| {
                    let p = &verts[vi as usize * 3..vi as usize * 3 + 3];
                    let q = [
                        full[0][0] * p[0] + full[1][0] * p[1] + full[2][0] * p[2] + full[3][0],
                        full[0][1] * p[0] + full[1][1] * p[1] + full[2][1] * p[2] + full[3][1],
                        full[0][2] * p[0] + full[1][2] * p[1] + full[2][2] * p[2] + full[3][2],
                    ];
                    [q[0] as f32, q[1] as f32, q[2] as f32]
                })
                .collect();
            // Per scene material: positions, normals, uvs, indices.
            struct B {
                pos: Vec<V3>,
                nrm: Vec<V3>,
                uv: Vec<[f32; 2]>,
                idx: Vec<u32>,
            }
            let mut groups: Vec<(usize, B)> = Vec::new();
            let mut group_ix: HashMap<usize, usize> = HashMap::new();
            let (mut nrm_ok, mut uv_ok) = (g.normals.is_some(), g.uvs.is_some());
            for (pi, (start, n)) in list.iter().enumerate() {
                let mi = material_index(g.mats.as_ref(), pi);
                let mat_id = mats.get(mi).copied();
                let smat = match mat_of.get(&mat_id) {
                    Some(i) => *i,
                    None => {
                        let mut mat = Mat::plain(GREY, true);
                        if let Some(id) = mat_id {
                            let r = &c.materials[&id];
                            let col = r.diffuse_color.or(r.diffuse).unwrap_or([0.8; 3]);
                            let f = r.factor.unwrap_or(1.0);
                            mat.base = [
                                (col[0] * f).clamp(0.0, 1.0) as f32,
                                (col[1] * f).clamp(0.0, 1.0) as f32,
                                (col[2] * f).clamp(0.0, 1.0) as f32,
                                1.0,
                            ];
                            if opts.textures {
                                if let Some(img) = texs.image(c, &l, id, opts, &mut sc, report) {
                                    mat.tex = Some(TexRef {
                                        img,
                                        nearest: false,
                                        wrap_s: 2,
                                        wrap_t: 2,
                                        tt: None,
                                        tex_coord: 0,
                                    });
                                }
                            }
                        }
                        sc.mats.push(mat);
                        mat_of.insert(mat_id, sc.mats.len() - 1);
                        sc.mats.len() - 1
                    }
                };
                let gi = *group_ix.entry(smat).or_insert_with(|| {
                    groups.push((
                        smat,
                        B {
                            pos: Vec::new(),
                            nrm: Vec::new(),
                            uv: Vec::new(),
                            idx: Vec::new(),
                        },
                    ));
                    groups.len() - 1
                });
                let b = &mut groups[gi].1;
                let first = b.pos.len() as u32;
                for (k, &raw) in poly.iter().enumerate().skip(*start).take(*n) {
                    let vi = vidx(raw);
                    b.pos.push(pos[slot[vi] as usize]);
                    if nrm_ok {
                        let nl = g.normals.as_ref().unwrap();
                        match layer_index(nl, k, vi, pi)
                            .and_then(|i| nl.data.as_ref()?.get(i * 3..i * 3 + 3))
                        {
                            Some(v) => {
                                let (x, y, z) = (v[0] as f64, v[1] as f64, v[2] as f64);
                                let t = [
                                    nm[0][0] * x + nm[0][1] * y + nm[0][2] * z,
                                    nm[1][0] * x + nm[1][1] * y + nm[1][2] * z,
                                    nm[2][0] * x + nm[2][1] * y + nm[2][2] * z,
                                ];
                                b.nrm.push([t[0] as f32, t[1] as f32, t[2] as f32]);
                            }
                            None => nrm_ok = false,
                        }
                    }
                    if uv_ok {
                        let ul = g.uvs.as_ref().unwrap();
                        match layer_index(ul, k, vi, pi)
                            .and_then(|i| ul.data.as_ref()?.get(i * 2..i * 2 + 2))
                        {
                            Some(v) => b.uv.push([v[0], 1.0 - v[1]]),
                            None => uv_ok = false,
                        }
                    }
                }
                for t in 1..(*n as u32 - 1) {
                    b.idx.extend([first, first + t, first + t + 1]);
                }
            }
            for (smat, b) in groups {
                sc.tris += b.idx.len() / 3;
                sc.prims.push(Prim {
                    nrm: (nrm_ok && b.nrm.len() == b.pos.len()).then_some(b.nrm),
                    uv: [(uv_ok && b.uv.len() == b.pos.len()).then_some(b.uv), None],
                    pos: b.pos,
                    col: None,
                    idx: b.idx,
                    mat: smat,
                    flip: flip && nrm_ok,
                });
                drew = true;
            }
        }
        if drew {
            report.models_drawn += 1;
        }
    }
    report.textures_reused = texs.budget.reused;
    report.textures_reduced = texs.budget.reduced;
    report.textures_refused = texs.budget.refused;
    Ok(sc)
}
