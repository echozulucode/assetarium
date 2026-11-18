//! Atlas sidecars (§19.2.8): TexturePacker / Starling XML (`<TextureAtlas imagePath>` with
//! `<SubTexture name x y width height>`, Kenney) and TexturePacker JSON (hash or array). Owner:
//! WP-41. Only a file that parses as an atlas gets `status: ok`; any other XML/JSON is `failed`
//! with reason `not_an_atlas` (cheap, cached once per blob).

use serde::{Deserialize, Serialize};

use crate::{AnalysisEnvelope, Limits};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AtlasFacts {
    /// `imagePath` / `meta.image` as written (untrusted; matched in the sidecar's folder).
    pub image: String,
    pub frames: Vec<AtlasFrame>,
    pub truncated: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AtlasFrame {
    pub name: String,
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

/// XML is read with a minimal, non-validating attribute scanner (no DTD, no entities beyond the
/// five predefined, no external references).
pub fn analyze_atlas(bytes: &[u8], ext: &str, limits: &Limits) -> AnalysisEnvelope {
    let _ = (bytes, ext, limits);
    todo!("WP-41")
}
