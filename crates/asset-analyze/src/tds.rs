//! Autodesk 3DS (contract v5 §19.25.2): chunk walk (iterative, depth <= 16), objects, meshes,
//! vertices, triangles, bounds, materials and their textures (resolved through `fetch`), deps.
//! Owner: WP-72A (analyzer-engineer). Pure over bytes; limits checked before allocating.

use serde::{Deserialize, Serialize};

use crate::limits::{cut, envelope};
use crate::{AnalysisEnvelope, AnalysisStatus, Fetch, IndexFacts, Limits};

/// The parser shared with `asset-render` (`mesh::render_3ds`).
#[allow(dead_code)]
#[path = "parse/tds.rs"]
pub(crate) mod parse;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TdsFacts {
    /// Main-chunk version (`0x0002`), when present.
    pub version: Option<u32>,
    pub objects: u32,
    /// `0x4100` (TriMesh) chunks, empty ones included: what a viewer that builds one mesh per
    /// chunk (three.js `TDSLoader`) builds.
    pub meshes: u32,
    pub vertices: u64,
    pub triangles: u64,
    /// Faces dropped for an out-of-range vertex index.
    pub dropped_faces: u64,
    /// `[min, max]` in file units (Z up, as written).
    pub bounds: Option<[[f32; 3]; 2]>,
    pub materials: Vec<TdsMaterial>,
    /// What the renderer requests (texture names that pass the reference rules).
    pub deps: Vec<DepRef>,
    pub truncated: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TdsMaterial {
    pub name: String,
    /// `#rrggbb`.
    pub diffuse: Option<String>,
    pub texture: Option<TextureFound>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TextureFound {
    /// As written (untrusted, cut).
    pub name: String,
    pub found: bool,
}

/// One dependency of a file (contract v5 §19.25.2 `deps[]`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DepRef {
    pub uri: String,
    pub found: bool,
}

/// Facts of a 3DS file (§19.25.2); texture `found` flags come from `fetch`.
pub fn analyze_3ds(bytes: &[u8], fetch: Fetch<'_>, limits: &Limits) -> AnalysisEnvelope {
    let v = crate::versions::TDS;
    let t = match parse::parse(bytes, false) {
        Ok(t) => t,
        Err(e) => return crate::failed("3ds", v, e),
    };
    if t.mesh_chunks == 0 && t.materials.is_empty() {
        if let Some(why) = &t.stopped {
            return crate::failed("3ds", v, why.clone());
        }
    }
    let uris = parse::texture_uris(&t);
    let mut deps: Vec<DepRef> = Vec::new();
    for u in uris.iter().take(limits.max_names) {
        deps.push(DepRef {
            uri: u.clone(),
            found: fetch(u).is_ok(),
        });
    }
    let found = |name: &str| {
        deps.iter()
            .find(|d| d.uri == name.trim())
            .is_some_and(|d| d.found)
    };
    let mut truncated = t.stopped.is_some();
    let mut materials = Vec::new();
    for m in &t.materials {
        if materials.len() >= limits.max_names {
            truncated = true;
            break;
        }
        materials.push(TdsMaterial {
            name: cut(&m.name, limits),
            diffuse: m
                .diffuse
                .map(|c| format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])),
            texture: m.texture.as_ref().map(|n| TextureFound {
                name: cut(n, limits),
                found: found(n),
            }),
        });
    }
    let facts = TdsFacts {
        version: t.version,
        objects: t.objects,
        meshes: t.mesh_chunks,
        vertices: t.vertices,
        triangles: t.triangles,
        dropped_faces: t.dropped_faces,
        bounds: t.bounds,
        materials,
        deps,
        truncated,
    };
    let index = IndexFacts {
        triangles: Some(t.triangles),
        ..Default::default()
    };
    let (status, reason) = match &t.stopped {
        Some(r) => (AnalysisStatus::Partial, Some(r.clone())),
        None if truncated => (AnalysisStatus::Partial, Some("limit:names".to_owned())),
        None => (AnalysisStatus::Ok, None),
    };
    envelope("3ds", v, status, reason, index, &facts)
}

/// Texture URIs the renderer will request (§19.25.2), as written in the file. Never panics (a
/// panic inside gives no dependencies).
pub fn deps(bytes: &[u8], limits: &Limits) -> Vec<String> {
    crate::limits::no_panic(|| match parse::parse(bytes, false) {
        Ok(t) => parse::texture_uris(&t)
            .into_iter()
            .take(limits.max_names)
            .collect(),
        Err(_) => Vec::new(),
    })
}

/// Most meshes (and `0x4100` chunks) a 3DS may have for the app's 3D viewer (WP-74A, FE-7 H2).
pub const VIEWER_MAX_MESHES: u32 = 4_096;
/// Most vertices a 3DS may have for the app's 3D viewer.
pub const VIEWER_MAX_VERTICES: u64 = 4_000_000;
/// Most triangles a 3DS may have for the app's 3D viewer.
pub const VIEWER_MAX_TRIANGLES: u64 = 4_000_000;

/// True when a 3DS analysis says the file may be handed to the app's 3D viewer (three.js
/// `TDSLoader`, which builds one mesh per `0x4100` chunk): status `ok`, nothing truncated, and
/// meshes (every `0x4100` chunk), vertices and triangles within the `VIEWER_*` caps. Otherwise
/// show the thumbnail. A cheap check over the stored envelope; no file is read. The facts are
/// the same as before WP-74A, so rows already stored are judged the same way.
pub fn viewer_ok(env: &crate::AnalysisEnvelope) -> bool {
    if env.analyzer != "3ds" || env.status != crate::AnalysisStatus::Ok {
        return false;
    }
    let Ok(f) = serde_json::from_value::<TdsFacts>(env.facts.clone()) else {
        return false;
    };
    !f.truncated
        && f.meshes <= VIEWER_MAX_MESHES
        && f.vertices <= VIEWER_MAX_VERTICES
        && f.triangles <= VIEWER_MAX_TRIANGLES
}
