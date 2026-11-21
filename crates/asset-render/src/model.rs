//! 3D thumbnails: spike S2 A′ (`spikes/s2-thumbnails/render-cpu/src/main.rs`) as a library
//! (§19.3.1). Owner: WP-42.
//!
//! Camera: yaw 45°, pitch 30°, FOV 30°, fitted to projected vertices (S2 "fit-verts"), margin 8%.
//! Lambert + ambient 0.35, base colour × texture × vertex colour, KHR_texture_transform, alpha
//! mask/blend, double-sided flag, bind pose, supersampling 2×. If coverage < 3 %, render once more
//! from yaw 225° and keep the higher coverage. Transparent background.

use crate::raster::{
    det3, ident, mat_mul, norm3, normal_matrix, render_best, xform_pt, AlphaMode, Img, Mat, Prim,
    Scene, TexBudget, TexRef, M4, V3,
};
use crate::{Fetch, Raster, RenderError};
use asset_core::{refs, RelPath};
use base64::Engine;
use std::collections::{BTreeSet, HashMap};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Arc;

/// Node visits allowed in one glTF scene walk (instancing can fan out exponentially).
const MAX_NODE_VISITS: usize = 200_000;
const MAX_NODE_DEPTH: usize = 256;

#[derive(Clone, Debug, PartialEq)]
pub struct ModelOptions {
    pub size: u32,
    /// Supersampling factor (1 or 2).
    pub ss: u32,
    pub textures: bool,
    /// Same as `asset_analyze::Limits` (elements, fetch bytes, pixels of decoded textures).
    pub max_elements: u64,
    pub max_fetch_bytes: u64,
    pub max_texture_pixels: u64,
    /// Pack-relative path of the file being rendered. References inside it are checked as
    /// `asset_core::refs::resolve_target` checks them (joined to this file's folder, `..` only
    /// while inside the pack). `None`: the pack root.
    pub source: Option<String>,
}

impl Default for ModelOptions {
    fn default() -> Self {
        ModelOptions {
            size: 256,
            ss: 2,
            textures: true,
            max_elements: 20_000_000,
            max_fetch_bytes: 256 * 1024 * 1024,
            max_texture_pixels: 16 * 1024 * 1024,
            source: None,
        }
    }
}

/// glTF or GLB. External buffers and images come only through `fetch` (data: URIs are decoded
/// here). A missing texture renders untextured with the base colour; a missing buffer is
/// `Malformed`.
pub fn render_gltf(
    bytes: &[u8],
    fetch: Fetch<'_>,
    opts: &ModelOptions,
) -> Result<Raster, RenderError> {
    render_gltf_report(bytes, fetch, opts).map(|(r, _)| r)
}

/// OBJ with its MTL (`mtllib` through `fetch`) and `map_Kd` textures; same camera and shading.
pub fn render_obj(
    bytes: &[u8],
    fetch: Fetch<'_>,
    opts: &ModelOptions,
) -> Result<Raster, RenderError> {
    render_obj_report(bytes, fetch, opts).map(|(r, _)| r)
}

/// Like [`render_gltf`], plus the non-fatal problems met (untextured materials and why).
pub fn render_gltf_report(
    bytes: &[u8],
    fetch: Fetch<'_>,
    opts: &ModelOptions,
) -> Result<(Raster, Vec<String>), RenderError> {
    guarded(|warn| {
        let sc = load_gltf(bytes, fetch, opts, warn)?;
        render_best(&sc, opts.size, opts.ss, opts.textures)
    })
}

/// Like [`render_obj`], plus the non-fatal problems met.
pub fn render_obj_report(
    bytes: &[u8],
    fetch: Fetch<'_>,
    opts: &ModelOptions,
) -> Result<(Raster, Vec<String>), RenderError> {
    guarded(|warn| {
        let sc = load_obj(bytes, fetch, opts, warn)?;
        render_best(&sc, opts.size, opts.ss, opts.textures)
    })
}

/// A parser panic on hostile input becomes `Malformed`, never a dead process (invariant I-bad-file).
fn guarded(
    f: impl FnOnce(&mut Vec<String>) -> Result<Raster, RenderError>,
) -> Result<(Raster, Vec<String>), RenderError> {
    let mut warn = Vec::new();
    match catch_unwind(AssertUnwindSafe(|| f(&mut warn))) {
        Ok(Ok(r)) => Ok((r, warn)),
        Ok(Err(e)) => Err(e),
        Err(_) => Err(RenderError::Malformed(
            "renderer panicked on this file".into(),
        )),
    }
}

// ---------------------------------------------------------------------------------------
// references

/// Reference rules shared with `asset_core::refs` and the analyzers (FE-4 L2). glTF URIs lose
/// `?` / `#` parts and are percent-decoded once; OBJ and MTL names are literal. What passes is
/// handed to `fetch` as written: the fetcher resolves it against the source file's folder. Here
/// it is only checked (no absolute path, drive letter, URL scheme, or `..` leaving the pack), so
/// a hostile name never reaches `fetch`. The error is a fixed code: names are data.
fn reference(uri: &str, budget: &Budget) -> Result<String, String> {
    let text = if budget.gltf {
        let cut = uri.find(['?', '#']).unwrap_or(uri.len());
        percent_decode_once(&uri[..cut]).ok_or_else(|| "bad_percent_encoding".to_owned())?
    } else {
        uri.to_owned()
    };
    if text.trim().is_empty() || text.len() > 2048 || text.contains('\0') {
        return Err("bad_reference".into());
    }
    let source = RelPath::parse(&budget.source).unwrap_or_else(|_| RelPath::parse("x").expect("x"));
    match refs::resolve_target(&source, &text, &|k| RelPath::parse(k).ok()) {
        Ok(_) | Err(refs::Unresolved::NotFound) => Ok(text),
        Err(u) => Err(format!("unresolved:{}", u.as_str())),
    }
}

/// Percent-decode once; `None` when the result is not UTF-8 (same as the analyzers).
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

/// At most this many warnings are kept, each cut short: they can echo names from the file.
const MAX_WARNINGS: usize = 32;

fn warn_push(warn: &mut Vec<String>, msg: String) {
    match warn.len() {
        n if n < MAX_WARNINGS => warn.push(msg.chars().take(200).collect()),
        n if n == MAX_WARNINGS => warn.push("further warnings omitted".into()),
        _ => {}
    }
}

/// Most `fetch` calls one render makes (a glTF can list a million buffers).
const MAX_FETCH_CALLS: u32 = 4096;
/// `mtllib` lines read, as the analyzer reads.
const MAX_MTLLIBS: usize = 16;
/// Distinct material groups of one OBJ.
const MAX_GROUPS: usize = 4096;

/// Byte budget shared by every fetch and data-URI decode of one render, plus how references
/// are spelled and how many fetches were made.
struct Budget {
    left: u64,
    calls: u32,
    gltf: bool,
    source: String,
}
impl Budget {
    fn new(opts: &ModelOptions, gltf: bool) -> Budget {
        Budget {
            left: opts.max_fetch_bytes,
            calls: 0,
            gltf,
            source: opts.source.clone().unwrap_or_else(|| "x".to_owned()),
        }
    }

    fn take(&mut self, n: u64) -> Result<(), RenderError> {
        if n > self.left {
            return Err(RenderError::Limit(
                "referenced data exceeds the fetch byte limit".into(),
            ));
        }
        self.left -= n;
        Ok(())
    }
}

fn decode_data_uri(uri: &str, budget: &mut Budget) -> Result<Vec<u8>, RenderError> {
    let (head, data) = uri
        .split_once(',')
        .ok_or_else(|| RenderError::Malformed("bad data URI".into()))?;
    if !head.ends_with(";base64") {
        return Err(RenderError::Unsupported("non-base64 data URI".into()));
    }
    budget.take((data.len() as u64) / 4 * 3)?;
    base64::engine::general_purpose::STANDARD
        .decode(data.trim())
        .map_err(|e| RenderError::Malformed(format!("base64: {e}")))
}

/// A data: URI is decoded locally; anything else goes through `fetch`.
fn load_uri(uri: &str, fetch: Fetch<'_>, budget: &mut Budget) -> Result<Vec<u8>, RenderError> {
    if uri.len() > 5 && uri.as_bytes()[..5].eq_ignore_ascii_case(b"data:") {
        return decode_data_uri(uri, budget);
    }
    let rel = reference(uri, budget).map_err(RenderError::Malformed)?;
    budget.calls += 1;
    if budget.calls > MAX_FETCH_CALLS {
        return Err(RenderError::Limit("too many referenced files".into()));
    }
    let data = fetch(&rel).map_err(|e| RenderError::Malformed(format!("fetch: {e}")))?;
    budget.take(data.len() as u64)?;
    Ok(data)
}

type TexCacheEntry = (u64, Vec<u8>, Arc<Img>);

/// Decoded-texture memo. Models of one pack usually share one colour map, and a PNG decode costs
/// more than the rest of a thumbnail; a batch decodes each distinct texture once. Entries are
/// matched on the exact encoded bytes, so a hit gives the same pixels a decode would.
fn decode_texture(bytes: &[u8], opts: &ModelOptions) -> Result<Arc<Img>, RenderError> {
    use std::hash::{Hash, Hasher};
    use std::sync::Mutex;
    static CACHE: Mutex<Vec<TexCacheEntry>> = Mutex::new(Vec::new());
    const MAX_ENTRIES: usize = 6;
    const MAX_PIXEL_BYTES: usize = 32 * 1024 * 1024;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut h);
    opts.max_texture_pixels.hash(&mut h);
    let key = h.finish();
    if let Ok(c) = CACHE.lock() {
        if let Some((_, _, img)) = c
            .iter()
            .find(|(k, b, _)| *k == key && b.as_slice() == bytes)
        {
            return Ok(img.clone());
        }
    }
    let r = crate::image2d::decode_rgba(bytes, "", opts.max_texture_pixels)?;
    let img = Arc::new(Img {
        w: r.width as usize,
        h: r.height as usize,
        rgba: r.rgba,
    });
    if img.rgba.len() <= MAX_PIXEL_BYTES {
        if let Ok(mut c) = CACHE.lock() {
            if c.len() >= MAX_ENTRIES {
                c.remove(0);
            }
            c.push((key, bytes.to_vec(), img.clone()));
        }
    }
    Ok(img)
}

// ---------------------------------------------------------------------------------------
// glTF

fn wrap_code(w: gltf::texture::WrappingMode) -> u8 {
    match w {
        gltf::texture::WrappingMode::ClampToEdge => 0,
        gltf::texture::WrappingMode::MirroredRepeat => 1,
        gltf::texture::WrappingMode::Repeat => 2,
    }
}

fn load_gltf(
    bytes: &[u8],
    fetch: Fetch<'_>,
    opts: &ModelOptions,
    warn: &mut Vec<String>,
) -> Result<Scene, RenderError> {
    if bytes.len() as u64 > opts.max_fetch_bytes {
        return Err(RenderError::Limit(
            "model file exceeds the byte limit".into(),
        ));
    }
    // No validation pass: limits are checked below and every access is bounds-checked or caught.
    let gltf = gltf::Gltf::from_slice_without_validation(bytes)
        .map_err(|e| RenderError::Malformed(format!("gltf: {e}")))?;
    let doc = &gltf.document;
    for a in doc.accessors() {
        if a.count() as u64 > opts.max_elements {
            return Err(RenderError::Limit(format!(
                "accessor {} has {} elements",
                a.index(),
                a.count()
            )));
        }
    }

    // Which buffers and images does a render need? Only those referenced by mesh primitives.
    let mut used_buffers: BTreeSet<usize> = BTreeSet::new();
    let mut used_mats: BTreeSet<usize> = BTreeSet::new();
    for mesh in doc.meshes() {
        for p in mesh.primitives() {
            for (_, acc) in p.attributes() {
                if let Some(v) = acc.view() {
                    used_buffers.insert(v.buffer().index());
                }
            }
            if let Some(v) = p.indices().and_then(|a| a.view()) {
                used_buffers.insert(v.buffer().index());
            }
            if let Some(i) = p.material().index() {
                used_mats.insert(i);
            }
        }
    }
    let mut used_images: BTreeSet<usize> = BTreeSet::new();
    if opts.textures {
        for m in doc.materials() {
            if !used_mats.contains(&m.index().unwrap_or(usize::MAX)) {
                continue;
            }
            if let Some(info) = m.pbr_metallic_roughness().base_color_texture() {
                let img = info.texture().source();
                if let gltf::image::Source::View { view, .. } = img.source() {
                    used_buffers.insert(view.buffer().index());
                }
                used_images.insert(img.index());
            }
        }
    }

    let mut budget = Budget::new(opts, true);
    let mut buffers: Vec<Option<Vec<u8>>> = vec![None; doc.buffers().len()];
    for b in doc.buffers() {
        if !used_buffers.contains(&b.index()) {
            continue;
        }
        let data = match b.source() {
            gltf::buffer::Source::Bin => gltf
                .blob
                .clone()
                .ok_or_else(|| RenderError::Malformed("GLB has no binary chunk".into()))?,
            gltf::buffer::Source::Uri(u) => load_uri(u, fetch, &mut budget)?,
        };
        buffers[b.index()] = Some(data);
    }

    // Materials.
    let mut mats: Vec<Mat> = Vec::new();
    for m in doc.materials() {
        let pbr = m.pbr_metallic_roughness();
        let tex = pbr.base_color_texture().map(|info| {
            let t = info.texture();
            let s = t.sampler();
            let tt = info.texture_transform().map(|x| {
                (
                    x.offset(),
                    x.rotation(),
                    x.scale(),
                    x.tex_coord().unwrap_or(info.tex_coord()) as usize,
                )
            });
            TexRef {
                img: t.source().index(),
                nearest: matches!(s.mag_filter(), Some(gltf::texture::MagFilter::Nearest)),
                wrap_s: wrap_code(s.wrap_s()),
                wrap_t: wrap_code(s.wrap_t()),
                tt,
                tex_coord: info.tex_coord() as usize,
            }
        });
        mats.push(Mat {
            base: pbr.base_color_factor(),
            tex,
            double: m.double_sided(),
            alpha: match m.alpha_mode() {
                gltf::material::AlphaMode::Opaque => AlphaMode::Opaque,
                gltf::material::AlphaMode::Mask => AlphaMode::Mask,
                gltf::material::AlphaMode::Blend => AlphaMode::Blend,
            },
            cutoff: m.alpha_cutoff().unwrap_or(0.5),
            unlit: m.unlit(),
        });
    }
    let default_mat = mats.len();
    mats.push(Mat::plain([1.0; 4], false));

    // Images: failures leave the slot empty (untextured), never fail the render.
    let mut imgs: Vec<Option<Arc<Img>>> = (0..doc.images().len()).map(|_| None).collect();
    // FE-8 H3: decoded pixels of this render, one decode per distinct content.
    let mut tex_budget = TexBudget::new(opts.size, opts.ss, opts.max_texture_pixels);
    for image in doc.images() {
        if !used_images.contains(&image.index()) {
            continue;
        }
        let res: Result<Arc<Img>, RenderError> = (|| {
            let data = match image.source() {
                gltf::image::Source::Uri { uri, .. } => load_uri(uri, fetch, &mut budget)?,
                gltf::image::Source::View { view, .. } => {
                    let buf = buffers[view.buffer().index()]
                        .as_deref()
                        .ok_or_else(|| RenderError::Malformed("image buffer missing".into()))?;
                    let (o, l) = (view.offset(), view.length());
                    buf.get(
                        o..o.checked_add(l)
                            .ok_or_else(|| RenderError::Malformed("view".into()))?,
                    )
                    .ok_or_else(|| RenderError::Malformed("image view out of range".into()))?
                    .to_vec()
                }
            };
            tex_budget.decode(&data, |b| decode_texture(b, opts))
        })();
        match res {
            Ok(i) => imgs[image.index()] = Some(i),
            Err(e) => warn_push(warn, format!("image {} not used: {e}", image.index())),
        }
    }

    let mut sc = Scene {
        prims: vec![],
        mats,
        imgs,
        tris: 0,
    };

    // Scene walk.
    let roots: Vec<gltf::Node> =
        if let Some(s) = doc.default_scene().or_else(|| doc.scenes().next()) {
            s.nodes().collect()
        } else {
            let mut child = std::collections::HashSet::new();
            for n in doc.nodes() {
                for c in n.children() {
                    child.insert(c.index());
                }
            }
            doc.nodes()
                .filter(|n| !child.contains(&n.index()))
                .collect()
        };
    let mut st = Walk {
        buffers: &buffers,
        default_mat,
        visits: 0,
        elements: 0,
        max_elements: opts.max_elements,
    };
    let id = ident();
    for r in roots {
        st.visit(r, &id, &mut sc, 0)?;
    }
    Ok(sc)
}

struct Walk<'a> {
    buffers: &'a [Option<Vec<u8>>],
    default_mat: usize,
    visits: usize,
    elements: u64,
    max_elements: u64,
}

impl Walk<'_> {
    fn visit(
        &mut self,
        n: gltf::Node,
        parent: &M4,
        sc: &mut Scene,
        depth: usize,
    ) -> Result<(), RenderError> {
        if depth > MAX_NODE_DEPTH {
            return Err(RenderError::Limit("node hierarchy too deep".into()));
        }
        self.visits += 1;
        if self.visits > MAX_NODE_VISITS {
            return Err(RenderError::Limit("too many node visits".into()));
        }
        let w = mat_mul(parent, &n.transform().matrix());
        if let Some(mesh) = n.mesh() {
            let nm = normal_matrix(&w);
            let flip = det3(&w) < 0.0;
            for p in mesh.primitives() {
                let reader = p.reader(|b| self.buffers.get(b.index()).and_then(|x| x.as_deref()));
                // An attribute that is declared but cannot be read (buffer too short) is damage,
                // not "absent": refuse instead of drawing a half model.
                let declared = |sem: gltf::Semantic| p.get(&sem).is_some();
                let Some(pos_it) = reader.read_positions() else {
                    if declared(gltf::Semantic::Positions) {
                        return Err(RenderError::Malformed("position data out of range".into()));
                    }
                    continue;
                };
                if (p.indices().is_some() && reader.read_indices().is_none())
                    || (declared(gltf::Semantic::Normals) && reader.read_normals().is_none())
                    || (declared(gltf::Semantic::TexCoords(0))
                        && reader.read_tex_coords(0).is_none())
                    || (declared(gltf::Semantic::Colors(0)) && reader.read_colors(0).is_none())
                {
                    return Err(RenderError::Malformed("accessor data out of range".into()));
                }
                let pos: Vec<V3> = pos_it.map(|v| xform_pt(&w, v)).collect();
                let raw: Vec<u32> = match reader.read_indices() {
                    Some(i) => i.into_u32().collect(),
                    None => (0..pos.len() as u32).collect(),
                };
                self.elements += pos.len() as u64 + raw.len() as u64;
                if self.elements > self.max_elements {
                    return Err(RenderError::Limit("scene exceeds the element limit".into()));
                }
                let nrm = reader.read_normals().map(|it| {
                    it.map(|v| {
                        norm3([
                            nm[0][0] * v[0] + nm[0][1] * v[1] + nm[0][2] * v[2],
                            nm[1][0] * v[0] + nm[1][1] * v[1] + nm[1][2] * v[2],
                            nm[2][0] * v[0] + nm[2][1] * v[1] + nm[2][2] * v[2],
                        ])
                    })
                    .collect::<Vec<_>>()
                });
                let uv = [
                    reader
                        .read_tex_coords(0)
                        .map(|t| t.into_f32().collect::<Vec<_>>()),
                    reader
                        .read_tex_coords(1)
                        .map(|t| t.into_f32().collect::<Vec<_>>()),
                ];
                let col = reader
                    .read_colors(0)
                    .map(|c| c.into_rgba_f32().collect::<Vec<_>>());
                let idx: Vec<u32> = match p.mode() {
                    gltf::mesh::Mode::Triangles => raw,
                    gltf::mesh::Mode::TriangleStrip => {
                        let mut o = vec![];
                        for i in 2..raw.len() {
                            if i % 2 == 0 {
                                o.extend([raw[i - 2], raw[i - 1], raw[i]])
                            } else {
                                o.extend([raw[i - 1], raw[i - 2], raw[i]])
                            }
                        }
                        o
                    }
                    gltf::mesh::Mode::TriangleFan => {
                        let mut o = vec![];
                        for i in 2..raw.len() {
                            o.extend([raw[0], raw[i - 1], raw[i]])
                        }
                        o
                    }
                    _ => continue,
                };
                let nvert = pos.len() as u32;
                let mut idx = idx;
                idx.truncate(idx.len() / 3 * 3);
                if idx.iter().any(|&i| i >= nvert) {
                    return Err(RenderError::Malformed("index out of range".into()));
                }
                // Attribute arrays shorter than the positions would panic in the rasterizer.
                let short = |len: Option<usize>| len.is_some_and(|l| l < pos.len());
                if short(nrm.as_ref().map(|v| v.len()))
                    || short(uv[0].as_ref().map(|v| v.len()))
                    || short(uv[1].as_ref().map(|v| v.len()))
                    || short(col.as_ref().map(|v| v.len()))
                {
                    return Err(RenderError::Malformed("attribute count mismatch".into()));
                }
                sc.tris += idx.len() / 3;
                sc.prims.push(Prim {
                    pos,
                    nrm,
                    uv,
                    col,
                    idx,
                    mat: p.material().index().unwrap_or(self.default_mat),
                    flip,
                });
            }
        }
        for c in n.children() {
            self.visit(c, &w, sc, depth + 1)?;
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------------------
// OBJ

/// One OBJ face corner: position, texcoord and normal indices.
type Corner = (usize, Option<usize>, Option<usize>);

#[derive(Default)]
struct MtlEntry {
    kd: Option<[f32; 3]>,
    map_kd: Option<String>,
}

fn parse_mtl(text: &str) -> HashMap<String, MtlEntry> {
    let mut out: HashMap<String, MtlEntry> = HashMap::new();
    let mut cur: Option<String> = None;
    for line in text.lines().take(100_000) {
        let line = line.trim();
        let (key, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        let rest = rest.trim();
        match key.to_ascii_lowercase().as_str() {
            "newmtl" => {
                cur = Some(rest.to_string());
                out.entry(rest.to_string()).or_default();
            }
            "kd" => {
                let v: Vec<f32> = rest
                    .split_whitespace()
                    .filter_map(|t| t.parse().ok())
                    .collect();
                if let (Some(c), true) = (&cur, v.len() >= 3 && v.iter().all(|x| x.is_finite())) {
                    out.entry(c.clone()).or_default().kd = Some([v[0], v[1], v[2]]);
                }
            }
            "map_kd" => {
                // Options come first (`-s 1 1 1 file.png`); the file name is the last token.
                // A name with spaces is handled when there are no options.
                let name = if rest.starts_with('-') {
                    rest.split_whitespace().last().unwrap_or("")
                } else {
                    rest
                };
                if let (Some(c), false) = (&cur, name.is_empty()) {
                    out.entry(c.clone()).or_default().map_kd = Some(name.to_string());
                }
            }
            _ => {}
        }
    }
    out
}

fn load_obj(
    bytes: &[u8],
    fetch: Fetch<'_>,
    opts: &ModelOptions,
    warn: &mut Vec<String>,
) -> Result<Scene, RenderError> {
    if bytes.len() as u64 > opts.max_fetch_bytes {
        return Err(RenderError::Limit(
            "model file exceeds the byte limit".into(),
        ));
    }
    let text = String::from_utf8_lossy(bytes);
    let mut budget = Budget::new(opts, false);
    let mut pos: Vec<V3> = vec![];
    let mut uvs: Vec<[f32; 2]> = vec![];
    let mut nrms: Vec<V3> = vec![];
    let mut mtl_names: Vec<String> = vec![];
    // groups keyed by material name (insertion order kept for determinism)
    struct Group {
        name: String,
        faces: Vec<[Corner; 3]>,
    }
    let mut groups: Vec<Group> = vec![Group {
        name: String::new(),
        faces: vec![],
    }];
    let mut group_ix: HashMap<String, usize> = HashMap::from([(String::new(), 0)]);
    let mut cur = 0usize;
    let mut elements = 0u64;
    let fnum = |t: &str| -> Result<f32, RenderError> {
        t.parse::<f32>()
            .ok()
            .filter(|v| v.is_finite())
            .ok_or_else(|| RenderError::Malformed(format!("bad number {t:?}")))
    };
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (key, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        let rest = rest.trim();
        match key {
            "v" | "vt" | "vn" => {
                elements += 1;
                if elements > opts.max_elements {
                    return Err(RenderError::Limit("OBJ exceeds the element limit".into()));
                }
                let t: Vec<&str> = rest.split_whitespace().collect();
                match key {
                    "v" if t.len() >= 3 => pos.push([fnum(t[0])?, fnum(t[1])?, fnum(t[2])?]),
                    "vt" if !t.is_empty() => {
                        let v = if t.len() > 1 { fnum(t[1])? } else { 0.0 };
                        uvs.push([fnum(t[0])?, 1.0 - v]);
                    }
                    "vn" if t.len() >= 3 => nrms.push([fnum(t[0])?, fnum(t[1])?, fnum(t[2])?]),
                    _ => return Err(RenderError::Malformed(format!("bad {key} line"))),
                }
            }
            "f" => {
                let mut corners = vec![];
                for tok in rest.split_whitespace() {
                    let mut it = tok.split('/');
                    let rel = |s: Option<&str>, n: usize| -> Result<Option<usize>, RenderError> {
                        match s {
                            None | Some("") => Ok(None),
                            Some(s) => {
                                let v: i64 = s.parse().map_err(|_| {
                                    RenderError::Malformed(format!("bad index {s:?}"))
                                })?;
                                let i = if v < 0 { n as i64 + v } else { v - 1 };
                                if i < 0 || i as usize >= n {
                                    return Err(RenderError::Malformed(
                                        "OBJ index out of range".into(),
                                    ));
                                }
                                Ok(Some(i as usize))
                            }
                        }
                    };
                    let v = rel(it.next(), pos.len())?
                        .ok_or_else(|| RenderError::Malformed("face without position".into()))?;
                    let t = rel(it.next(), uvs.len())?;
                    let n = rel(it.next(), nrms.len())?;
                    corners.push((v, t, n));
                }
                if corners.len() < 3 {
                    continue;
                }
                elements += corners.len() as u64;
                if elements > opts.max_elements {
                    return Err(RenderError::Limit("OBJ exceeds the element limit".into()));
                }
                let g = &mut groups[cur];
                for i in 2..corners.len() {
                    g.faces.push([corners[0], corners[i - 1], corners[i]]);
                }
            }
            "usemtl" => {
                // One group per distinct material name, however often it is switched back to
                // (a file alternating two names must not make a group per line).
                if let Some(&ix) = group_ix.get(rest) {
                    cur = ix;
                } else if groups[cur].faces.is_empty() {
                    let old = std::mem::replace(&mut groups[cur].name, rest.to_string());
                    if group_ix.get(&old) == Some(&cur) {
                        group_ix.remove(&old);
                    }
                    group_ix.insert(rest.to_string(), cur);
                } else {
                    if groups.len() >= MAX_GROUPS {
                        return Err(RenderError::Limit("OBJ has too many materials".into()));
                    }
                    groups.push(Group {
                        name: rest.to_string(),
                        faces: vec![],
                    });
                    cur = groups.len() - 1;
                    group_ix.insert(rest.to_string(), cur);
                }
            }
            "mtllib" if mtl_names.len() < MAX_MTLLIBS => mtl_names.push(rest.to_string()),
            _ => {}
        }
    }

    // Materials from the MTL files (best effort).
    let mut mtl: HashMap<String, MtlEntry> = HashMap::new();
    for name in &mtl_names {
        match load_uri(name, fetch, &mut budget) {
            Ok(b) => {
                for (k, v) in parse_mtl(&String::from_utf8_lossy(&b)) {
                    mtl.entry(k).or_insert(v);
                }
            }
            Err(e) => warn_push(warn, format!("mtllib {name} not used: {e}")),
        }
    }

    let mut sc = Scene::default();
    let mut mat_of: HashMap<String, usize> = HashMap::new();
    let mut img_of: HashMap<String, usize> = HashMap::new();
    // FE-8 H3: decoded pixels of this render, one decode per distinct content.
    let mut tex_budget = TexBudget::new(opts.size, opts.ss, opts.max_texture_pixels);
    for g in &groups {
        if g.faces.is_empty() {
            continue;
        }
        let mi = match mat_of.get(&g.name) {
            Some(i) => *i,
            None => {
                let e = mtl.get(&g.name);
                let kd = e.and_then(|e| e.kd).unwrap_or([0.8, 0.8, 0.8]);
                let mut m = Mat::plain([kd[0], kd[1], kd[2], 1.0], true);
                if let (true, Some(tex)) = (opts.textures, e.and_then(|e| e.map_kd.clone())) {
                    let img = match img_of.get(&tex) {
                        Some(i) => Some(*i),
                        None => {
                            let r = load_uri(&tex, fetch, &mut budget)
                                .and_then(|b| tex_budget.decode(&b, |b| decode_texture(b, opts)));
                            match r {
                                Ok(i) => {
                                    sc.imgs.push(Some(i));
                                    img_of.insert(tex.clone(), sc.imgs.len() - 1);
                                    Some(sc.imgs.len() - 1)
                                }
                                Err(e) => {
                                    warn_push(warn, format!("texture {tex} not used: {e}"));
                                    None
                                }
                            }
                        }
                    };
                    if let Some(img) = img {
                        m.tex = Some(TexRef {
                            img,
                            nearest: false,
                            wrap_s: 2,
                            wrap_t: 2,
                            tt: None,
                            tex_coord: 0,
                        });
                    }
                }
                sc.mats.push(m);
                mat_of.insert(g.name.clone(), sc.mats.len() - 1);
                sc.mats.len() - 1
            }
        };
        // Expand (v, vt, vn) corners to vertices, de-duplicated in first-seen order.
        let mut map: HashMap<(usize, Option<usize>, Option<usize>), u32> = HashMap::new();
        let mut verts: Vec<(usize, Option<usize>, Option<usize>)> = vec![];
        let mut idx: Vec<u32> = Vec::with_capacity(g.faces.len() * 3);
        for f in &g.faces {
            for c in f {
                let id = *map.entry(*c).or_insert_with(|| {
                    verts.push(*c);
                    (verts.len() - 1) as u32
                });
                idx.push(id);
            }
        }
        let all_n = verts.iter().all(|v| v.2.is_some());
        let all_t = verts.iter().all(|v| v.1.is_some());
        sc.tris += idx.len() / 3;
        sc.prims.push(Prim {
            pos: verts.iter().map(|v| pos[v.0]).collect(),
            nrm: all_n.then(|| {
                verts
                    .iter()
                    .map(|v| norm3(nrms[v.2.expect("checked")]))
                    .collect()
            }),
            uv: [
                all_t.then(|| verts.iter().map(|v| uvs[v.1.expect("checked")]).collect()),
                None,
            ],
            col: None,
            idx,
            mat: mi,
            flip: false,
        });
    }
    Ok(sc)
}
