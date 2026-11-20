//! Autodesk 3DS chunk parser shared by `asset-analyze` (facts) and `asset-render` (mesh)
//! (contract v5 §19.25.2). Owner: WP-72A. Self-contained (std only): `asset-render` includes this
//! file with `#[path]`.
//!
//! The chunk walk is iterative (an explicit stack, depth <= 16). A chunk must be at least 6 bytes
//! and fit its parent; counts are checked against the chunk length before anything is allocated.
//!
//! WP-74A (FE-7 H2): `0x4100` chunks are counted against [`MAX_MESHES`] before anything is
//! allocated, a mesh is created only when its first data chunk (`0x4110`, `0x4120`, `0x4140`)
//! arrives (an empty `0x4100` costs nothing), and a mesh stores its object's index, not a copy of
//! its name. Face-material groups are capped per file ([`MAX_FACE_GROUPS`]).

/// Deepest chunk nesting walked.
pub const MAX_DEPTH: usize = 16;
/// Most `0x4000` objects.
pub const MAX_OBJECTS: u32 = 4_096;
/// Most vertices of the whole file.
pub const MAX_VERTICES: u64 = 20_000_000;
/// Most `0x4100` (TriMesh) chunks of the whole file, empty ones included.
pub const MAX_MESHES: u32 = 65_536;
/// Most `0x4130` face-material groups of the whole file.
pub const MAX_FACE_GROUPS: u32 = 65_536;
/// Longest name read (material, object, texture file).
const MAX_NAME: usize = 256;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Material {
    pub name: String,
    /// Diffuse colour (8-bit RGB) when the material has one.
    pub diffuse: Option<[u8; 3]>,
    /// Texture map 1 file name as written (untrusted).
    pub texture: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mesh {
    /// Index (0-based, file order) of the `0x4000` object the mesh belongs to.
    pub object: u32,
    /// Vertex count (also when positions are not kept).
    pub vertex_count: usize,
    /// Positions as written (Z up); empty unless kept.
    pub pos: Vec<[f32; 3]>,
    /// Texture coordinates as written (v up); empty unless kept and present.
    pub uv: Vec<[f32; 2]>,
    pub faces: Vec<[u16; 3]>,
    /// Material name and the faces (indices into `faces`) that use it (`u16` as in the file).
    pub face_materials: Vec<(String, Vec<u16>)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tds {
    /// `0x0002` version in the main chunk.
    pub version: Option<u32>,
    pub objects: u32,
    /// `0x4100` chunks walked (meshes without data included; at most [`MAX_MESHES`]).
    pub mesh_chunks: u32,
    pub meshes: Vec<Mesh>,
    pub materials: Vec<Material>,
    pub vertices: u64,
    /// Faces kept (after dropping out-of-range ones).
    pub triangles: u64,
    /// Faces dropped for an index past the vertex list.
    pub dropped_faces: u64,
    pub bounds: Option<[[f32; 3]; 2]>,
    /// Why the walk stopped early (`limit:...` / `malformed:...`); what was read is kept.
    pub stopped: Option<String>,
}

#[derive(Clone, Copy, Debug)]
enum Ctx {
    Main,
    Editor,
    Object,
    /// The mesh index once a data chunk created it.
    TriMesh(Option<usize>),
    FaceList(usize),
    Material(usize),
    Colour(usize),
    Map(usize),
}

struct Frame {
    end: usize,
    depth: usize,
    ctx: Ctx,
}

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes([*b.get(at)?, *b.get(at + 1)?]))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    let s = b.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn f32_at(b: &[u8], at: usize) -> Option<f32> {
    u32_at(b, at).map(f32::from_bits)
}

/// A NUL-terminated name inside `data` and the bytes it used (NUL included).
fn cstr(data: &[u8]) -> (String, usize) {
    let n = data.iter().position(|c| *c == 0).unwrap_or(data.len());
    let s = String::from_utf8_lossy(&data[..n.min(MAX_NAME)])
        .chars()
        .filter(|c| !c.is_control())
        .collect();
    (s, (n + 1).min(data.len()))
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

/// True when the file starts with a main chunk (`0x4D4D`) of a plausible length.
pub fn is_3ds(b: &[u8]) -> bool {
    u16_at(b, 0) == Some(0x4D4D) && u32_at(b, 2).is_some_and(|l| l >= 6)
}

/// Parse `bytes`. With `keep`, positions and UVs are returned (the renderer); without, only
/// counts, bounds and faces (the analyzer).
pub fn parse(bytes: &[u8], keep: bool) -> Result<Tds, String> {
    if !is_3ds(bytes) {
        return Err("malformed:not_3ds".into());
    }
    let mut t = Tds::default();
    // The main chunk; a file cut short keeps what fits (and says so).
    let main_len = u32_at(bytes, 2).unwrap_or(0) as usize;
    if main_len > bytes.len() {
        t.stopped = Some("malformed:truncated".into());
    }
    let mut stack = vec![Frame {
        end: main_len.min(bytes.len()),
        depth: 1,
        ctx: Ctx::Main,
    }];
    let mut pos = 6usize;
    let mut face_groups = 0u32;
    'walk: while let Some(top) = stack.last() {
        if pos + 6 > top.end {
            pos = top.end;
            stack.pop();
            continue;
        }
        let (ctx, depth, parent_end) = (top.ctx, top.depth, top.end);
        let id = u16_at(bytes, pos).unwrap_or(0);
        let len = u32_at(bytes, pos + 2).unwrap_or(0) as usize;
        if len < 6 || len > parent_end - pos {
            if t.stopped.is_none() {
                t.stopped = Some("malformed:chunk".into());
            }
            break;
        }
        let end = pos + len;
        let data = &bytes[pos + 6..end];
        // A TriMesh gets its `Mesh` with its first data chunk.
        let ctx = match (ctx, id) {
            (Ctx::TriMesh(None), 0x4110 | 0x4120 | 0x4140) => {
                t.meshes.push(Mesh {
                    object: t.objects.saturating_sub(1),
                    ..Mesh::default()
                });
                let c = Ctx::TriMesh(Some(t.meshes.len() - 1));
                if let Some(top) = stack.last_mut() {
                    top.ctx = c;
                }
                c
            }
            _ => ctx,
        };
        // `Some((ctx, offset of the first sub-chunk within data))`: a container to enter.
        let enter: Option<(Ctx, usize)> = match (ctx, id) {
            (Ctx::Main, 0x0002) => {
                t.version = u32_at(data, 0);
                None
            }
            (Ctx::Main, 0x3D3D) => Some((Ctx::Editor, 0)),
            (Ctx::Editor, 0x4000) => {
                t.objects += 1;
                if t.objects > MAX_OBJECTS {
                    t.objects = MAX_OBJECTS;
                    t.stopped = Some("limit:objects".into());
                    break 'walk;
                }
                // The name is not kept; only where the sub-chunks start.
                let (_, used) = cstr(data);
                Some((Ctx::Object, used))
            }
            (Ctx::Object, 0x4100) => {
                t.mesh_chunks += 1;
                if t.mesh_chunks > MAX_MESHES {
                    t.mesh_chunks = MAX_MESHES;
                    t.stopped = Some("limit:meshes".into());
                    break 'walk;
                }
                Some((Ctx::TriMesh(None), 0))
            }
            (Ctx::TriMesh(Some(mi)), 0x4110) => {
                let n = u16_at(data, 0).unwrap_or(0) as usize;
                if 2 + 12 * n > data.len() {
                    t.stopped = Some("malformed:vertices".into());
                    break 'walk;
                }
                if t.vertices + n as u64 > MAX_VERTICES {
                    t.stopped = Some("limit:vertices".into());
                    break 'walk;
                }
                t.vertices += n as u64;
                let m = &mut t.meshes[mi];
                m.vertex_count = n;
                if keep {
                    m.pos = Vec::with_capacity(n);
                }
                for i in 0..n {
                    let o = 2 + 12 * i;
                    let p = [
                        f32_at(data, o).unwrap_or(0.0),
                        f32_at(data, o + 4).unwrap_or(0.0),
                        f32_at(data, o + 8).unwrap_or(0.0),
                    ];
                    let p = if p.iter().all(|c| c.is_finite()) {
                        p
                    } else {
                        [0.0; 3]
                    };
                    grow(&mut t.bounds, p);
                    if keep {
                        m.pos.push(p);
                    }
                }
                None
            }
            (Ctx::TriMesh(Some(mi)), 0x4120) => {
                let n = u16_at(data, 0).unwrap_or(0) as usize;
                if 2 + 8 * n > data.len() {
                    t.stopped = Some("malformed:faces".into());
                    break 'walk;
                }
                let m = &mut t.meshes[mi];
                m.faces = Vec::with_capacity(n);
                for i in 0..n {
                    let o = 2 + 8 * i;
                    m.faces.push([
                        u16_at(data, o).unwrap_or(0),
                        u16_at(data, o + 2).unwrap_or(0),
                        u16_at(data, o + 4).unwrap_or(0),
                    ]);
                }
                Some((Ctx::FaceList(mi), 2 + 8 * n))
            }
            (Ctx::FaceList(mi), 0x4130) => {
                let (name, used) = cstr(data);
                let rest = &data[used..];
                let m = &mut t.meshes[mi];
                if m.face_materials.len() < 4_096 {
                    face_groups += 1;
                    if face_groups > MAX_FACE_GROUPS {
                        t.stopped = Some("limit:face_groups".into());
                        break 'walk;
                    }
                    // No more entries than the mesh has faces (the rest could only repeat).
                    let n = u16_at(rest, 0).unwrap_or(0) as usize;
                    let n = n.min(rest.len().saturating_sub(2) / 2).min(m.faces.len());
                    let list: Vec<u16> = (0..n)
                        .map(|i| u16_at(rest, 2 + 2 * i).unwrap_or(0))
                        .collect();
                    m.face_materials.push((name, list));
                }
                None
            }
            (Ctx::TriMesh(Some(mi)), 0x4140) => {
                let n = u16_at(data, 0).unwrap_or(0) as usize;
                if keep && 2 + 8 * n <= data.len() {
                    t.meshes[mi].uv = (0..n)
                        .map(|i| {
                            let o = 2 + 8 * i;
                            let u = f32_at(data, o).unwrap_or(0.0);
                            let v = f32_at(data, o + 4).unwrap_or(0.0);
                            if u.is_finite() && v.is_finite() {
                                [u, v]
                            } else {
                                [0.0, 0.0]
                            }
                        })
                        .collect();
                }
                None
            }
            (Ctx::Editor, 0xAFFF) if t.materials.len() < 4_096 => {
                t.materials.push(Material::default());
                Some((Ctx::Material(t.materials.len() - 1), 0))
            }
            (Ctx::Material(i), 0xA000) => {
                t.materials[i].name = cstr(data).0;
                None
            }
            (Ctx::Material(i), 0xA020) => Some((Ctx::Colour(i), 0)),
            (Ctx::Colour(i), 0x0011 | 0x0012) => {
                if t.materials[i].diffuse.is_none() && data.len() >= 3 {
                    t.materials[i].diffuse = Some([data[0], data[1], data[2]]);
                }
                None
            }
            (Ctx::Colour(i), 0x0010 | 0x0013) => {
                if t.materials[i].diffuse.is_none() && data.len() >= 12 {
                    let c = |o| {
                        let v = f32_at(data, o).unwrap_or(0.0);
                        let v = if v.is_finite() {
                            v.clamp(0.0, 1.0)
                        } else {
                            0.0
                        };
                        (v * 255.0).round() as u8
                    };
                    t.materials[i].diffuse = Some([c(0), c(4), c(8)]);
                }
                None
            }
            (Ctx::Material(i), 0xA200) => Some((Ctx::Map(i), 0)),
            (Ctx::Map(i), 0xA300) => {
                let (name, _) = cstr(data);
                if !name.trim().is_empty() {
                    t.materials[i].texture = Some(name);
                }
                None
            }
            _ => None,
        };
        match enter {
            Some((c, off)) => {
                if depth + 1 > MAX_DEPTH {
                    t.stopped = Some("limit:depth".into());
                    break;
                }
                stack.push(Frame {
                    end,
                    depth: depth + 1,
                    ctx: c,
                });
                pos = pos + 6 + off;
            }
            None => pos = end,
        }
    }
    // Drop faces that point past their mesh's vertices; remap the material face lists.
    for m in &mut t.meshes {
        let nv = m.vertex_count;
        let mut remap: Vec<Option<u16>> = Vec::with_capacity(m.faces.len());
        let mut kept = Vec::with_capacity(m.faces.len());
        for f in &m.faces {
            if f.iter().all(|i| (*i as usize) < nv) {
                // at most 65,535 faces per mesh (a u16 count), so the new index fits
                remap.push(Some(kept.len() as u16));
                kept.push(*f);
            } else {
                remap.push(None);
                t.dropped_faces += 1;
            }
        }
        m.faces = kept;
        for (_, list) in &mut m.face_materials {
            *list = list
                .iter()
                .filter_map(|i| remap.get(*i as usize).copied().flatten())
                .collect();
        }
        t.triangles += m.faces.len() as u64;
    }
    Ok(t)
}

/// A texture name the renderer may ask for: no absolute path, drive letter, UNC path, URL scheme
/// or NUL; at most 1,024 bytes. `..` is left to the fetcher (allowed while inside the pack).
pub fn texture_ref_ok(name: &str) -> bool {
    let t = name.trim();
    if t.is_empty() || t.len() > 1024 || t.contains('\0') {
        return false;
    }
    let b = t.as_bytes();
    if b[0] == b'/' || b[0] == b'\\' {
        return false;
    }
    if b.len() >= 2 && b[1] == b':' {
        return false;
    }
    !has_scheme(t)
}

fn has_scheme(t: &str) -> bool {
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

/// Texture URIs in material order, de-duplicated, only those passing [`texture_ref_ok`].
pub fn texture_uris(t: &Tds) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for m in &t.materials {
        if let Some(tex) = &m.texture {
            let tex = tex.trim().to_owned();
            if texture_ref_ok(&tex) && !out.contains(&tex) {
                out.push(tex);
            }
        }
    }
    out
}
