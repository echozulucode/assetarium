//! glTF 2.0 / GLB facts (§19.2.4). Owner: WP-41.

use serde::{Deserialize, Serialize};

use crate::{AnalysisEnvelope, Fetch, Limits};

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
    let _ = (bytes, fetch, limits);
    todo!("WP-41")
}
