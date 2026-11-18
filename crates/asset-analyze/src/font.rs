//! TTF / OTF (ttf-parser) and BMFont `.fnt` (text and binary) facts (§19.2.4). Owner: WP-41.

use serde::{Deserialize, Serialize};

use crate::{AnalysisEnvelope, Limits};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FontFacts {
    pub format: String, // "truetype" | "opentype" | "bmfont"
    pub family: Option<String>,
    pub subfamily: Option<String>,
    pub glyphs: u32,
    pub units_per_em: Option<u16>,
    /// Coverage flags: `basic-latin`, `latin-1`, `latin-ext`, `greek`, `cyrillic`, `cjk`, `digits`.
    pub coverage: Vec<String>,
    pub monospace: Option<bool>,
    /// BMFont: size, line height and page image names (untrusted).
    pub size: Option<i32>,
    pub pages: Vec<String>,
}

pub fn analyze_font(bytes: &[u8], ext: &str, limits: &Limits) -> AnalysisEnvelope {
    let _ = (bytes, ext, limits);
    todo!("WP-41")
}
