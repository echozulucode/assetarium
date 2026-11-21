//! DXF (contract v5 §19.25.2, §19.26.7): header variables, extents, entity counts, layers, blocks
//! (INSERT expansion bounded). Version 2: binary DXF goes through the ASCII pipeline
//! (`parse::binary_pairs`) and gets full facts plus `binaryCodeWidth`.
//! Owner: WP-72A, WP-76A2 (analyzer-engineer). Pure over bytes; limits checked before allocating.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::limits::{cut, envelope};
use crate::{AnalysisEnvelope, AnalysisStatus, IndexFacts, Limits};

/// The parser shared with `asset-render` (`drawing::render_dxf`).
#[allow(dead_code)]
#[path = "parse/dxf.rs"]
pub(crate) mod parse;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DxfFacts {
    /// `ascii` or `binary`.
    pub encoding: String,
    pub acadver: Option<String>,
    pub insunits: Option<i64>,
    /// `[[min x, min y], [max x, max y]]` of the drawn geometry (after INSERT expansion).
    pub extents: Option<[[f64; 2]; 2]>,
    /// `$EXTMIN` / `$EXTMAX` as written.
    pub header_extents: Option<[[f64; 2]; 2]>,
    /// Entity counts by type in the ENTITIES section.
    pub entities: BTreeMap<String, u64>,
    /// Entities visited after INSERT expansion.
    pub expanded_entities: u64,
    pub layers: Vec<String>,
    pub blocks: u32,
    /// TEXT / MTEXT / ATTRIB / ATTDEF entities (not drawn).
    pub text_skipped: u64,
    pub truncated: bool,
    /// Binary DXF only: 1 (before R13) or 2 (R13 and later) byte group codes (§19.26.7).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub binary_code_width: Option<u8>,
}

/// Facts of a DXF file (§19.25.2).
pub fn analyze_dxf(bytes: &[u8], limits: &Limits) -> AnalysisEnvelope {
    let v = crate::versions::DXF;
    let binary;
    let text;
    let (pairs, encoding, code_width) = if bytes.starts_with(parse::BINARY_SENTINEL) {
        binary = match parse::binary_pairs(bytes) {
            Ok(b) => b,
            Err(e) => return crate::failed("dxf", v, e),
        };
        (binary.pairs(), "binary", Some(binary.code_width))
    } else {
        text = String::from_utf8_lossy(bytes);
        match parse::pairs(&text) {
            Ok(p) => (p, "ascii", None),
            Err(e) => return crate::failed("dxf", v, e),
        }
    };
    let d = parse::structure(&pairs);
    if d.entities.is_empty() && d.blocks.is_empty() && d.acadver.is_none() && d.layers.is_empty() {
        return crate::failed("dxf", v, "malformed:not_dxf");
    }
    let g = parse::geometry(&d, false);
    let facts = DxfFacts {
        encoding: encoding.into(),
        acadver: d.acadver.clone(),
        insunits: d.insunits,
        extents: g.bounds,
        header_extents: d.header_extents,
        entities: parse::counts(&d),
        expanded_entities: g.expanded,
        layers: d.layers.iter().map(|l| cut(&l.name, limits)).collect(),
        blocks: d.blocks.len() as u32,
        text_skipped: g.text_skipped,
        truncated: g.stopped.is_some(),
        binary_code_width: code_width,
    };
    let (status, reason) = match g.stopped {
        Some(r) => (AnalysisStatus::Partial, Some(r)),
        None => (AnalysisStatus::Ok, None),
    };
    envelope("dxf", v, status, reason, IndexFacts::default(), &facts)
}
