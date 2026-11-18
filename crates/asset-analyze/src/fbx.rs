//! FBX facts and texture references (§19.2.4, §19.2.7). Owner: WP-41.
//!
//! Binary FBX (`Kaydara FBX Binary  \0`, versions 7100–7700; 64-bit offsets from 7500): a bounded,
//! iterative walk of the node records. Array properties are never decompressed: element counts
//! come from the array header (`arrayLength`), so no zlib is needed. ASCII FBX: line scan for the
//! same nodes. Texture references: `Texture`/`Video` objects' `RelativeFilename` (preferred) and
//! `FileName` (absolute paths from the artist's machine: only the final component is used, and it
//! is matched in the FBX's own folder).

use serde::{Deserialize, Serialize};

use crate::{AnalysisEnvelope, Limits};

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

pub fn analyze_fbx(bytes: &[u8], limits: &Limits) -> AnalysisEnvelope {
    let _ = (bytes, limits);
    todo!("WP-41")
}
