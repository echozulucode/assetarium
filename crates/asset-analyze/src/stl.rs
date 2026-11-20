//! STL (contract v5 §19.25.2): binary (size = 84 + 50·n exactly) or ASCII, solid name, triangles,
//! bounds, colour flag.
//! Owner: WP-72A (analyzer-engineer). Pure over bytes; limits checked before allocating.

use serde::{Deserialize, Serialize};

use crate::limits::{cut, envelope};
use crate::{AnalysisEnvelope, AnalysisStatus, IndexFacts, Limits};

/// The parser shared with `asset-render` (`mesh::render_stl`).
#[allow(dead_code)]
#[path = "parse/stl.rs"]
pub(crate) mod parse;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StlFacts {
    /// `binary` or `ascii`.
    pub encoding: String,
    /// The solid name as written (untrusted, cut).
    pub name: String,
    pub triangles: u64,
    /// `[min, max]` in file units (Z up, as written).
    pub bounds: Option<[[f32; 3]; 2]>,
    pub has_colour: bool,
}

/// Facts of an STL file (§19.25.2).
pub fn analyze_stl(bytes: &[u8], limits: &Limits) -> AnalysisEnvelope {
    let v = crate::versions::STL;
    match parse::parse(bytes, false) {
        Err(e) => crate::failed("stl", v, e.reason()),
        Ok(s) => {
            let facts = StlFacts {
                encoding: if s.binary { "binary" } else { "ascii" }.to_owned(),
                name: cut(&s.name, limits),
                triangles: s.triangles,
                bounds: s.bounds,
                has_colour: s.has_colour,
            };
            let index = IndexFacts {
                triangles: Some(s.triangles),
                ..Default::default()
            };
            envelope("stl", v, AnalysisStatus::Ok, None, index, &facts)
        }
    }
}
