//! STL and 3DS meshes with the §19.3.1 camera and shading (contract v5 §19.25.3). Owner: WP-72A
//! (analyzer-engineer). STL: flat normals. 3DS: diffuse colour plus texture through `fetch`.
//!
//! Both formats are Z up; they are turned to Y up (x, z, -y), a rotation, so the §19.3.1 camera
//! sees them upright and the winding is kept. Faces are drawn double-sided (exported STL and 3DS
//! winding is often inconsistent). The parsers are shared with `asset-analyze` (`#[path]`), so a
//! file's facts and its thumbnail come from the same reading.

use crate::model::ModelOptions;
use crate::raster::{render_best, Img, Mat, Prim, Scene, TexBudget, TexRef, V3};
use crate::{Fetch, Raster, RenderError};
use std::collections::HashMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Arc;

#[allow(dead_code)]
#[path = "../../asset-analyze/src/parse/stl.rs"]
mod stl_parse;

#[allow(dead_code)]
#[path = "../../asset-analyze/src/parse/tds.rs"]
mod tds_parse;

/// Most STL triangles drawn (WP-74A, FE-7 L3). A file with more is thinned while it is read:
/// every second kept triangle is dropped each time the cap is reached, so an even sample (every
/// 2^k-th triangle) is drawn and memory stays bounded. More cannot show at thumbnail sizes.
pub const MAX_STL_DRAWN: usize = 1_000_000;

/// Longest supersampled side of an STL or 3DS render (WP-74A): the 2048 px view draws with
/// `ss` 1 (an 84 MB frame buffer instead of 335 MB); thumbnails up to 1024 keep `ss` 2.
const MAX_SUPERSAMPLED_SIDE: u32 = 2048;

fn mesh_ss(opts: &ModelOptions) -> u32 {
    opts.ss
        .min((MAX_SUPERSAMPLED_SIDE / opts.size.max(1)).max(1))
}

/// Most `fetch` calls one 3DS render makes.
const MAX_FETCH_CALLS: usize = 256;
/// Grey of untextured, uncoloured faces (linear).
const GREY: [f32; 4] = [0.8, 0.8, 0.8, 1.0];

fn guarded(f: impl FnOnce() -> Result<Raster, RenderError>) -> Result<Raster, RenderError> {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(r) => r,
        Err(_) => Err(RenderError::Malformed(
            "renderer panicked on this file".into(),
        )),
    }
}

fn z_up(p: [f32; 3]) -> V3 {
    [p[0], p[2], -p[1]]
}

fn srgb_to_linear(c: u8) -> f32 {
    let v = c as f32 / 255.0;
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

/// Render an STL mesh (binary or ASCII) (§19.25.3).
pub fn render_stl(bytes: &[u8], opts: &ModelOptions) -> Result<Raster, RenderError> {
    guarded(|| {
        if bytes.len() as u64 > opts.max_fetch_bytes {
            return Err(RenderError::Limit(
                "model file exceeds the byte limit".into(),
            ));
        }
        if stl_parse::is_binary(bytes) {
            let n = u32::from_le_bytes([bytes[80], bytes[81], bytes[82], bytes[83]]) as u64;
            if n.saturating_mul(3) > opts.max_elements {
                return Err(RenderError::Limit("STL exceeds the element limit".into()));
            }
        }
        // Straight into the scene's positions (no second copy of the triangles), thinned past
        // MAX_STL_DRAWN.
        let mut pos: Vec<V3> = Vec::new();
        if stl_parse::is_binary(bytes) {
            let n = u32::from_le_bytes([bytes[80], bytes[81], bytes[82], bytes[83]]) as usize;
            pos.reserve_exact(n.min(MAX_STL_DRAWN) * 3);
        }
        let (mut seen, mut stride) = (0usize, 1usize);
        let stl = stl_parse::parse_with(bytes, &mut |t| {
            let i = seen;
            seen += 1;
            if i % stride != 0 {
                return;
            }
            if pos.len() / 3 >= MAX_STL_DRAWN {
                // keep every second kept triangle (index a multiple of the doubled stride)
                let kept = pos.len() / 3;
                for k in 0..kept.div_ceil(2) {
                    pos.copy_within(6 * k..6 * k + 3, 3 * k);
                }
                pos.truncate(kept.div_ceil(2) * 3);
                stride *= 2;
                if i % stride != 0 {
                    return;
                }
            }
            pos.extend(t.map(z_up));
        })
        .map_err(|e| match e {
            stl_parse::StlError::Limit(l) => RenderError::Limit(format!("STL {l}")),
            stl_parse::StlError::Malformed(m) => RenderError::Malformed(format!("STL {m}")),
        })?;
        if stl.triangles.saturating_mul(3) > opts.max_elements {
            return Err(RenderError::Limit("STL exceeds the element limit".into()));
        }
        let mut sc = Scene::default();
        sc.mats.push(Mat::plain(GREY, true));
        let idx: Vec<u32> = (0..pos.len() as u32).collect();
        sc.tris = pos.len() / 3;
        sc.prims.push(Prim {
            pos,
            nrm: None,
            uv: [None, None],
            col: None,
            idx,
            mat: 0,
            flip: false,
        });
        render_best(&sc, opts.size, mesh_ss(opts), opts.textures)
    })
}

/// Render a 3DS file; textures only through `fetch` (§19.25.3, §19.25.4).
pub fn render_3ds(
    bytes: &[u8],
    fetch: Fetch<'_>,
    opts: &ModelOptions,
) -> Result<Raster, RenderError> {
    guarded(|| {
        if bytes.len() as u64 > opts.max_fetch_bytes {
            return Err(RenderError::Limit(
                "model file exceeds the byte limit".into(),
            ));
        }
        let t = tds_parse::parse(bytes, true).map_err(RenderError::Malformed)?;
        if t.triangles == 0 {
            if let Some(why) = &t.stopped {
                return Err(if why.starts_with("limit:") {
                    RenderError::Limit(format!("3DS {why}"))
                } else {
                    RenderError::Malformed(format!("3DS {why}"))
                });
            }
        }
        if t.vertices > opts.max_elements {
            return Err(RenderError::Limit("3DS exceeds the element limit".into()));
        }
        let sc = build_3ds(&t, fetch, opts);
        render_best(&sc, opts.size, mesh_ss(opts), opts.textures)
    })
}

/// A texture name that may be handed to `fetch`: the shared rules, plus (with a source path)
/// `asset_core::refs::resolve_target`'s rules, as `model.rs` checks glTF and OBJ references.
fn texture_ok(name: &str, opts: &ModelOptions) -> bool {
    if !tds_parse::texture_ref_ok(name) {
        return false;
    }
    let Some(src) = &opts.source else {
        return true;
    };
    let Ok(source) = asset_core::RelPath::parse(src) else {
        return true;
    };
    matches!(
        asset_core::refs::resolve_target(&source, name, &|k| asset_core::RelPath::parse(k).ok()),
        Ok(_) | Err(asset_core::refs::Unresolved::NotFound)
    )
}

fn build_3ds(t: &tds_parse::Tds, fetch: Fetch<'_>, opts: &ModelOptions) -> Scene {
    let mut sc = Scene::default();
    // Material name -> scene material index (materials are created on first use).
    let mut mat_of: HashMap<String, usize> = HashMap::new();
    let mut img_of: HashMap<String, Option<usize>> = HashMap::new();
    let mut fetch_bytes = 0u64;
    let mut fetches = 0usize;
    // FE-8 H3: decoded pixels of this render, one decode per distinct content.
    let mut tex_budget = TexBudget::new(opts.size, mesh_ss(opts), opts.max_texture_pixels);
    let mut scene_mat = |name: &str, sc: &mut Scene| -> usize {
        if let Some(i) = mat_of.get(name) {
            return *i;
        }
        let m = t.materials.iter().find(|m| m.name == name);
        let base = match m.and_then(|m| m.diffuse) {
            Some(c) => [
                srgb_to_linear(c[0]),
                srgb_to_linear(c[1]),
                srgb_to_linear(c[2]),
                1.0,
            ],
            None => GREY,
        };
        let mut mat = Mat::plain(base, true);
        if let (true, Some(tex)) = (opts.textures, m.and_then(|m| m.texture.clone())) {
            let tex = tex.trim().to_owned();
            let img = match img_of.get(&tex) {
                Some(i) => *i,
                None => {
                    let mut loaded = None;
                    if texture_ok(&tex, opts) && fetches < MAX_FETCH_CALLS {
                        fetches += 1;
                        if let Ok(b) = fetch(&tex) {
                            fetch_bytes += b.len() as u64;
                            if fetch_bytes <= opts.max_fetch_bytes {
                                if let Ok(img) = tex_budget.decode(&b, |b| {
                                    let r = crate::image2d::decode_rgba(
                                        b,
                                        "",
                                        opts.max_texture_pixels,
                                    )?;
                                    Ok(Arc::new(Img {
                                        w: r.width as usize,
                                        h: r.height as usize,
                                        rgba: r.rgba,
                                    }))
                                }) {
                                    sc.imgs.push(Some(img));
                                    loaded = Some(sc.imgs.len() - 1);
                                }
                            }
                        }
                    }
                    img_of.insert(tex.clone(), loaded);
                    loaded
                }
            };
            if let Some(img) = img {
                // The texture carries the colour; the diffuse colour of a textured 3DS
                // material is usually a modelling-time grey and would only darken it.
                mat.base = [1.0, 1.0, 1.0, 1.0];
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
        sc.mats.push(mat);
        mat_of.insert(name.to_owned(), sc.mats.len() - 1);
        sc.mats.len() - 1
    };
    for m in &t.meshes {
        if m.faces.is_empty() || m.pos.len() != m.vertex_count {
            continue;
        }
        // Faces per material name, in first-listed order; unassigned faces use "".
        let mut owner: Vec<Option<usize>> = vec![None; m.faces.len()];
        for (gi, (_, list)) in m.face_materials.iter().enumerate() {
            for f in list {
                if let Some(o) = owner.get_mut(*f as usize) {
                    if o.is_none() {
                        *o = Some(gi);
                    }
                }
            }
        }
        let mut groups: Vec<(String, Vec<usize>)> = Vec::new();
        let mut group_ix: HashMap<String, usize> = HashMap::new();
        for (fi, o) in owner.iter().enumerate() {
            let name = o.map(|g| m.face_materials[g].0.clone()).unwrap_or_default();
            let gi = *group_ix.entry(name.clone()).or_insert_with(|| {
                groups.push((name, Vec::new()));
                groups.len() - 1
            });
            groups[gi].1.push(fi);
        }
        let has_uv = m.uv.len() == m.pos.len();
        for (name, faces) in groups {
            let mat = scene_mat(&name, &mut sc);
            let mut remap: HashMap<u16, u32> = HashMap::new();
            let mut pos: Vec<V3> = Vec::new();
            let mut uv: Vec<[f32; 2]> = Vec::new();
            let mut idx: Vec<u32> = Vec::with_capacity(faces.len() * 3);
            for fi in faces {
                for vi in m.faces[fi] {
                    let id = *remap.entry(vi).or_insert_with(|| {
                        pos.push(z_up(m.pos[vi as usize]));
                        if has_uv {
                            let [u, v] = m.uv[vi as usize];
                            uv.push([u, 1.0 - v]);
                        }
                        (pos.len() - 1) as u32
                    });
                    idx.push(id);
                }
            }
            sc.tris += idx.len() / 3;
            sc.prims.push(Prim {
                pos,
                nrm: None,
                uv: [has_uv.then_some(uv), None],
                col: None,
                idx,
                mat,
                flip: false,
            });
        }
    }
    sc
}
