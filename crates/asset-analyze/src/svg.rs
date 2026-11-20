//! SVG (contract v5 §19.25.2): size, viewBox, element counts, text/use/images, script and
//! foreignObject flags. A pre-scan enforces depth, element and `<use` limits; any `<!ENTITY` is
//! refused (`refused:dtd`); a script is recorded, never run.
//! Owner: WP-72A (analyzer-engineer). Pure over bytes; limits checked before allocating.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::limits::envelope;
use crate::{AnalysisEnvelope, AnalysisStatus, IndexFacts, Limits};

/// The pre-scan shared with `asset-render` (`vector::render_svg` refuses with it).
#[allow(dead_code)]
#[path = "parse/svgscan.rs"]
pub(crate) mod scan;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SvgFacts {
    /// Intrinsic size in px (`width`/`height`, else the viewBox).
    pub width: Option<f64>,
    pub height: Option<f64>,
    #[serde(rename = "viewBox")]
    pub view_box: Option<[f64; 4]>,
    /// Element counts by local name (at most 64 names; the rest under `other`).
    pub elements: BTreeMap<String, u64>,
    pub element_total: u64,
    pub text: u64,
    #[serde(rename = "use")]
    pub uses: u64,
    pub images: SvgImages,
    pub has_script: bool,
    pub has_foreign_object: bool,
    pub max_depth: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SvgImages {
    pub data_uri: u64,
    /// External hrefs (never resolved).
    pub external: u64,
}

/// Facts of an SVG file (§19.25.2).
pub fn analyze_svg(bytes: &[u8], _limits: &Limits) -> AnalysisEnvelope {
    let v = crate::versions::SVG;
    let s = match scan::scan(bytes) {
        Ok(s) => s,
        Err(e) => return crate::failed("svg", v, e.reason()),
    };
    let size = scan::intrinsic_size(&s.root);
    let mut elements: BTreeMap<String, u64> = s.counts.iter().cloned().collect();
    if s.other > 0 {
        *elements.entry("other".to_owned()).or_default() += s.other;
    }
    let facts = SvgFacts {
        width: size.map(|s| s.0),
        height: size.map(|s| s.1),
        view_box: s
            .root
            .iter()
            .find(|(k, _)| k == "viewBox")
            .and_then(|(_, v)| scan::view_box(v)),
        elements,
        element_total: s.elements,
        text: s.text,
        uses: s.uses,
        images: SvgImages {
            data_uri: s.images_data,
            external: s.images_external,
        },
        has_script: s.has_script,
        has_foreign_object: s.has_foreign_object,
        max_depth: s.max_depth,
    };
    let px = |f: f64| f.round().clamp(1.0, u32::MAX as f64) as u32;
    let index = IndexFacts {
        width: size.map(|s| px(s.0)),
        height: size.map(|s| px(s.1)),
        ..Default::default()
    };
    envelope("svg", v, AnalysisStatus::Ok, None, index, &facts)
}
