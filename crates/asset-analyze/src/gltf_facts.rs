//! glTF 2.0 / GLB facts (§19.2.4). Owner: WP-41.

use serde::{Deserialize, Serialize};

use crate::{AnalysisEnvelope, Fetch, IndexFacts, Limits};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ModelFacts {
    pub container: String, // "gltf" | "glb" | "obj" | "fbx-binary" | "fbx-ascii"
    pub meshes: u32,
    pub primitives: u32,
    pub vertices: u64,
    pub triangles: u64,
    /// Axis-aligned bounds in model units, after node transforms (bind pose).
    pub bounds: Option<[[f32; 3]; 2]>,
    pub materials: Vec<String>,
    /// Texture references as written (untrusted) and whether each was found.
    pub textures: Vec<TextureRef>,
    pub skins: u32,
    pub joints: Vec<String>,
    pub clips: Vec<ClipFacts>,
    pub morph_targets: u32,
    pub vertex_colours: bool,
    pub extensions_used: Vec<String>,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TextureRef {
    pub uri: String,
    pub embedded: bool,
    pub found: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ClipFacts {
    pub name: String,
    pub duration_s: f32,
    pub channels: u32,
}

/// `glb` is decided by the 12-byte magic, not the extension.
pub fn analyze_gltf(bytes: &[u8], fetch: Fetch<'_>, limits: &Limits) -> AnalysisEnvelope {
    match run(bytes, fetch, limits) {
        Ok(env) => env,
        Err(reason) => crate::failed("gltf", crate::versions::GLTF, reason),
    }
}

const GLB_JSON: u32 = 0x4E4F_534A;
const GLB_BIN: u32 = 0x004E_4942;
/// Node visits and depth bound for the scene walk (a DAG can share subtrees exponentially).
const MAX_VISITS: usize = 1_000_000;
const MAX_NODE_DEPTH: usize = 1_024;

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    let s = b.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

type Chunks<'a> = (&'a [u8], Option<&'a [u8]>, bool);

/// JSON text, BIN chunk, "chunk length clamped to the file" flag.
fn split<'a>(bytes: &'a [u8], limits: &Limits) -> Result<(Chunks<'a>, bool), String> {
    if bytes.len() >= 4 && &bytes[0..4] == b"glTF" {
        if bytes.len() < 20 {
            return Err("malformed".into());
        }
        if u32_at(bytes, 4) != Some(2) {
            return Err("unsupported:glb_version".into());
        }
        let jl = u32_at(bytes, 12).unwrap_or(0) as u64;
        if u32_at(bytes, 16) != Some(GLB_JSON) {
            return Err("malformed".into());
        }
        if jl > limits.max_json_bytes {
            return Err("limit:json_bytes".into());
        }
        let jend = 20u64 + jl;
        if jend > bytes.len() as u64 {
            return Err("malformed".into());
        }
        let jend = jend as usize;
        let json = &bytes[20..jend];
        // Next chunk (4-byte aligned), if any, and only if it is BIN.
        let at = (jend + 3) & !3;
        let mut bin = None;
        let mut clamped = false;
        if let (Some(len), Some(ty)) = (u32_at(bytes, at), u32_at(bytes, at.saturating_add(4))) {
            if ty == GLB_BIN {
                let start = at + 8;
                let end = (start as u64 + len as u64).min(bytes.len() as u64) as usize;
                clamped = start as u64 + len as u64 > bytes.len() as u64;
                bin = Some(&bytes[start.min(end)..end]);
            }
        }
        Ok(((json, bin, clamped), true))
    } else {
        if bytes.len() as u64 > limits.max_json_bytes {
            return Err("limit:json_bytes".into());
        }
        let b = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF][..]).unwrap_or(bytes);
        Ok(((b, None, false), false))
    }
}

type Aabb = [[f32; 3]; 2];

struct Prim {
    /// Declared box (accessor min/max) or read box.
    aabb: Option<Aabb>,
    /// POSITION accessor index when a box must be read from the data.
    read: Option<usize>,
}

fn num3(v: &serde_json::Value) -> Option<[f32; 3]> {
    let a = v.as_array()?;
    if a.len() != 3 {
        return None;
    }
    let mut o = [0f32; 3];
    for (i, x) in a.iter().enumerate() {
        let f = x.as_f64()? as f32;
        if !f.is_finite() {
            return None;
        }
        o[i] = f;
    }
    Some(o)
}

/// The accessor's byte range lies inside its view and the view inside its buffer, by the
/// declared lengths (nothing is allocated from `count`).
fn accessor_in_range(acc: &gltf::Accessor<'_>) -> bool {
    let Some(view) = acc.view() else {
        return true; // zero-filled / sparse: nothing to read
    };
    let count = acc.count() as u128;
    if count == 0 {
        return true;
    }
    let size = acc.size() as u128;
    let stride = view.stride().map(|s| s as u128).unwrap_or(size);
    let need = acc.offset() as u128 + stride * (count - 1) + size;
    need <= view.length() as u128
        && view.offset() as u128 + view.length() as u128 <= view.buffer().length() as u128
}

fn mul(p: &[[f32; 4]; 4], l: &[[f32; 4]; 4]) -> [[f32; 4]; 4] {
    let mut o = [[0f32; 4]; 4];
    for (c, oc) in o.iter_mut().enumerate() {
        for (r, or) in oc.iter_mut().enumerate() {
            *or = (0..4).map(|k| p[k][r] * l[c][k]).sum();
        }
    }
    o
}

fn apply(m: &[[f32; 4]; 4], p: [f32; 3]) -> [f32; 3] {
    let mut o = [0f32; 3];
    for (r, or) in o.iter_mut().enumerate() {
        *or = m[0][r] * p[0] + m[1][r] * p[1] + m[2][r] * p[2] + m[3][r];
    }
    o
}

fn grow(b: &mut Option<Aabb>, p: [f32; 3]) {
    if p.iter().any(|x| !x.is_finite()) {
        return;
    }
    match b {
        None => *b = Some([p, p]),
        Some(bb) => {
            for i in 0..3 {
                bb[0][i] = bb[0][i].min(p[i]);
                bb[1][i] = bb[1][i].max(p[i]);
            }
        }
    }
}

fn grow_box(b: &mut Option<Aabb>, m: &[[f32; 4]; 4], bb: &Aabb) {
    for i in 0..8u8 {
        let p = [
            bb[(i & 1) as usize][0],
            bb[((i >> 1) & 1) as usize][1],
            bb[((i >> 2) & 1) as usize][2],
        ];
        grow(b, apply(m, p));
    }
}

const IDENTITY: [[f32; 4]; 4] = [
    [1., 0., 0., 0.],
    [0., 1., 0., 0.],
    [0., 0., 1., 0.],
    [0., 0., 0., 1.],
];

fn decode_data_uri(uri: &str, max: u64) -> Option<Vec<u8>> {
    use base64::Engine;
    let rest = uri.get(5..)?;
    let (head, data) = rest.split_once(',')?;
    if !head.to_ascii_lowercase().ends_with(";base64") {
        return None;
    }
    // Declared size before decoding: 4 chars -> 3 bytes.
    if (data.len() as u64 / 4) * 3 > max {
        return None;
    }
    base64::engine::general_purpose::STANDARD
        .decode(data.trim())
        .ok()
}

fn is_data_uri(uri: &str) -> bool {
    uri.get(..5)
        .is_some_and(|h| h.eq_ignore_ascii_case("data:"))
}

fn run(bytes: &[u8], fetch: Fetch<'_>, limits: &Limits) -> Result<AnalysisEnvelope, String> {
    let ((json, bin, clamped), glb) = split(bytes, limits)?;
    if crate::limits::json_depth_exceeds(json, limits.max_json_depth) {
        return Err("limit:depth".into());
    }
    let root = gltf::json::Root::from_slice(json).map_err(|_| "malformed".to_string())?;
    // The crate's own validation, except that a missing accessor `min`/`max` is tolerated (real
    // files omit them; the box is then read from the buffer). Every index is still checked, which
    // is what keeps the document wrappers from panicking.
    {
        use gltf::json::validation::{Error as VErr, Validate};
        let mut bad = false;
        root.validate(&root, gltf::json::Path::new, &mut |p, e| {
            if e == VErr::Missing {
                let path = p();
                let s = path.as_str();
                if s.ends_with(".min") || s.ends_with(".max") {
                    return;
                }
            }
            bad = true;
        });
        if bad {
            return Err("malformed:invalid".into());
        }
    }
    let doc = gltf::Document::from_json_without_validation(root);

    let mut f = ModelFacts {
        container: if glb { "glb" } else { "gltf" }.into(),
        ..Default::default()
    };
    let mut partial = false;
    let mut trunc = false;
    let warn = |f: &mut ModelFacts, w: &str| {
        if f.warnings.len() < limits.max_names {
            f.warnings.push(w.to_owned());
        }
    };
    if clamped {
        partial = true;
        warn(&mut f, "bin_chunk_truncated");
    }

    // ---- meshes: counts and declared boxes
    let mut elements: u64 = 0;
    let mut prims: Vec<Vec<Prim>> = Vec::new();
    let mut need_data = false;
    for mesh in doc.meshes() {
        f.meshes += 1;
        let mut mesh_prims = Vec::new();
        let mut mesh_targets = 0u32;
        for p in mesh.primitives() {
            f.primitives += 1;
            mesh_targets = mesh_targets.max(p.morph_targets().count() as u32);
            if p.attributes()
                .any(|(s, _)| matches!(s, gltf::Semantic::Colors(_)))
            {
                f.vertex_colours = true;
            }
            let mut pr = Prim {
                aabb: None,
                read: None,
            };
            let mut vcount = 0u64;
            if let Some(pos) = p.get(&gltf::Semantic::Positions) {
                let c = pos.count() as u64;
                if !accessor_in_range(&pos) {
                    partial = true;
                    warn(&mut f, "accessor_out_of_range");
                } else if elements + c > limits.max_elements {
                    partial = true;
                    warn(&mut f, "limit:elements");
                } else {
                    elements += c;
                    vcount = c;
                    let declared = match (pos.min(), pos.max()) {
                        (Some(a), Some(b)) => num3(&a).zip(num3(&b)).map(|(a, b)| [a, b]),
                        _ => None,
                    };
                    if declared.is_some() {
                        pr.aabb = declared;
                    } else if pos.view().is_some()
                        && pos.dimensions() == gltf::accessor::Dimensions::Vec3
                        && pos.data_type() == gltf::accessor::DataType::F32
                    {
                        pr.read = Some(pos.index());
                        need_data = true;
                    }
                }
            }
            f.vertices += vcount;
            let n = match p.indices() {
                Some(ia) => {
                    let c = ia.count() as u64;
                    if !accessor_in_range(&ia) {
                        partial = true;
                        warn(&mut f, "accessor_out_of_range");
                        0
                    } else if elements + c > limits.max_elements {
                        partial = true;
                        warn(&mut f, "limit:elements");
                        0
                    } else {
                        elements += c;
                        c
                    }
                }
                None => vcount,
            };
            f.triangles += match p.mode() {
                gltf::mesh::Mode::Triangles => n / 3,
                gltf::mesh::Mode::TriangleStrip | gltf::mesh::Mode::TriangleFan => {
                    n.saturating_sub(2)
                }
                _ => 0,
            };
            mesh_prims.push(pr);
        }
        f.morph_targets = f.morph_targets.saturating_add(mesh_targets);
        prims.push(mesh_prims);
    }

    // ---- buffers: every external buffer goes through fetch (kept only if data is needed)
    let mut fetched: u64 = 0;
    let mut fetch_ok = true;
    let mut buffers: Vec<Option<Vec<u8>>> = Vec::new();
    for b in doc.buffers() {
        let data = match b.source() {
            gltf::buffer::Source::Bin => bin.map(|x| x.to_vec()).filter(|_| need_data),
            gltf::buffer::Source::Uri(uri) => {
                if is_data_uri(uri) {
                    if need_data {
                        decode_data_uri(uri, limits.max_fetch_bytes.saturating_sub(fetched))
                    } else {
                        None
                    }
                } else if !fetch_ok {
                    None
                } else {
                    match fetch(uri) {
                        Ok(v) => {
                            fetched += v.len() as u64;
                            if fetched > limits.max_fetch_bytes {
                                fetch_ok = false;
                                partial = true;
                                warn(&mut f, "limit:fetch_bytes");
                                None
                            } else if need_data {
                                Some(v)
                            } else {
                                None
                            }
                        }
                        Err(_) => {
                            warn(&mut f, "buffer_not_found");
                            None
                        }
                    }
                }
            }
        };
        buffers.push(data);
    }

    // ---- read boxes the file did not declare
    if need_data {
        for (mi, mesh) in doc.meshes().enumerate() {
            for (pi, p) in mesh.primitives().enumerate() {
                let Some(ai) = prims[mi][pi].read else {
                    continue;
                };
                let Some(acc) = p.get(&gltf::Semantic::Positions) else {
                    continue;
                };
                debug_assert_eq!(acc.index(), ai);
                let Some(view) = acc.view() else { continue };
                let Some(Some(buf)) = buffers.get(view.buffer().index()) else {
                    partial = true;
                    warn(&mut f, "bounds_need_buffer");
                    continue;
                };
                let stride = view.stride().unwrap_or(12).max(1);
                let base = view.offset() + acc.offset();
                let mut bb: Option<Aabb> = None;
                for i in 0..acc.count() {
                    let at = base + i * stride;
                    let Some(s) = buf.get(at..at + 12) else {
                        partial = true;
                        warn(&mut f, "accessor_out_of_range");
                        break;
                    };
                    let v = |k: usize| f32::from_le_bytes([s[k], s[k + 1], s[k + 2], s[k + 3]]);
                    grow(&mut bb, [v(0), v(4), v(8)]);
                }
                prims[mi][pi].aabb = bb;
            }
        }
    }

    // ---- scene walk: bind-pose bounds after node transforms
    let nodes: Vec<gltf::Node<'_>> = doc.nodes().collect();
    let mut roots: Vec<usize> = Vec::new();
    if let Some(sc) = doc.default_scene().or_else(|| doc.scenes().next()) {
        roots.extend(sc.nodes().map(|n| n.index()));
    } else {
        let mut is_child = vec![false; nodes.len()];
        for n in &nodes {
            for c in n.children() {
                is_child[c.index()] = true;
            }
        }
        roots.extend((0..nodes.len()).filter(|i| !is_child[*i]));
    }
    let mut bounds: Option<Aabb> = None;
    let mut instances = 0usize;
    let mut stack: Vec<(usize, [[f32; 4]; 4], usize)> =
        roots.iter().rev().map(|r| (*r, IDENTITY, 0)).collect();
    let mut visits = 0usize;
    while let Some((ni, parent, depth)) = stack.pop() {
        visits += 1;
        if visits > MAX_VISITS || depth > MAX_NODE_DEPTH {
            partial = true;
            warn(&mut f, "limit:node_walk");
            break;
        }
        let Some(node) = nodes.get(ni) else { continue };
        let world = mul(&parent, &node.transform().matrix());
        if let Some(m) = node.mesh() {
            instances += 1;
            if let Some(mp) = prims.get(m.index()) {
                for pr in mp {
                    if let Some(bb) = &pr.aabb {
                        grow_box(&mut bounds, &world, bb);
                    }
                }
            }
        }
        for c in node.children() {
            stack.push((c.index(), world, depth + 1));
        }
    }
    if instances == 0 {
        for mp in &prims {
            for pr in mp {
                if let Some(bb) = &pr.aabb {
                    grow_box(&mut bounds, &IDENTITY, bb);
                }
            }
        }
    }
    f.bounds = bounds;

    // ---- materials
    for (i, m) in doc.materials().enumerate() {
        let name = m
            .name()
            .map(str::to_owned)
            .unwrap_or_else(|| format!("material{i}"));
        crate::limits::push_name(&mut f.materials, &name, limits, &mut trunc);
    }

    // ---- textures (images): fetch decides whether an external file exists
    let mut seen: std::collections::HashMap<String, bool> = std::collections::HashMap::new();
    for img in doc.images() {
        let (uri, embedded, found) = match img.source() {
            gltf::image::Source::View { .. } => (String::new(), true, true),
            gltf::image::Source::Uri { uri, .. } => {
                if is_data_uri(uri) {
                    (uri.chars().take(5).collect(), true, true)
                } else if let Some(v) = seen.get(uri) {
                    (uri.to_owned(), false, *v)
                } else if !fetch_ok {
                    (uri.to_owned(), false, false)
                } else {
                    let ok = match fetch(uri) {
                        Ok(v) => {
                            fetched += v.len() as u64;
                            if fetched > limits.max_fetch_bytes {
                                fetch_ok = false;
                                partial = true;
                                warn(&mut f, "limit:fetch_bytes");
                                false
                            } else {
                                true
                            }
                        }
                        Err(_) => false,
                    };
                    seen.insert(uri.to_owned(), ok);
                    (uri.to_owned(), false, ok)
                }
            }
        };
        if f.textures.len() >= limits.max_names {
            trunc = true;
            continue;
        }
        f.textures.push(TextureRef {
            uri: crate::limits::cut(&uri, limits),
            embedded,
            found,
        });
    }

    // ---- skins and joints
    let mut joint_all: Vec<String> = Vec::new();
    let mut joint_seen = std::collections::HashSet::new();
    for sk in doc.skins() {
        f.skins += 1;
        for j in sk.joints() {
            if let Some(n) = j.name() {
                if joint_seen.insert(n.to_owned()) {
                    joint_all.push(n.to_owned());
                }
            }
        }
    }
    for n in &joint_all {
        if f.joints.len() >= limits.max_names {
            trunc = true;
            break;
        }
        f.joints.push(crate::limits::cut(n, limits));
    }

    // ---- clips: animations with at least one channel
    let mut clips = 0u32;
    for (i, a) in doc.animations().enumerate() {
        let channels = a.channels().count() as u32;
        if channels == 0 {
            continue;
        }
        clips += 1;
        if f.clips.len() >= limits.max_names {
            trunc = true;
            continue;
        }
        let mut dur = 0f32;
        for s in a.samplers() {
            if let Some(v) = s.input().max() {
                if let Some(x) = v
                    .as_array()
                    .and_then(|a| a.first())
                    .and_then(|x| x.as_f64())
                {
                    if x.is_finite() {
                        dur = dur.max(x as f32);
                    }
                }
            }
        }
        let name = a
            .name()
            .map(str::to_owned)
            .unwrap_or_else(|| format!("clip{i}"));
        f.clips.push(ClipFacts {
            name: crate::limits::cut(&name, limits),
            duration_s: dur,
            channels,
        });
    }

    for e in doc.extensions_used() {
        crate::limits::push_name(&mut f.extensions_used, e, limits, &mut trunc);
    }
    if trunc {
        warn(&mut f, "truncated");
    }

    let index = IndexFacts {
        rig: crate::rig::rig_signature(joint_all.iter().map(String::as_str)),
        clips: Some(clips),
        triangles: Some(f.triangles),
        ..Default::default()
    };
    let (status, reason) = if partial {
        (crate::AnalysisStatus::Partial, Some("limit".to_owned()))
    } else {
        (crate::AnalysisStatus::Ok, None)
    };
    Ok(crate::limits::envelope(
        "gltf",
        crate::versions::GLTF,
        status,
        reason,
        index,
        &f,
    ))
}
