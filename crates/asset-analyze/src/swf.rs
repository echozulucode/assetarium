//! SWF (contract v5 §19.25.2): header (FWS/CWS/ZWS), stage, frame rate, tag counts, shapes,
//! bitmaps, sprites, ActionScript presence, background colour. Uses the `swf` crate (write
//! `::swf::...`: this module shares its name). Compressed and declared sizes are checked before
//! inflating.
//! Owner: WP-72A, WP-76A2 (analyzer-engineer). Pure over bytes; limits checked before allocating.
//!
//! Version 2 (contract v5 §19.26.5): `ZWS` (LZMA) files are decoded with an output cap (see
//! `parse/swfraw.rs`) and get full facts; a short or bad LZMA stream gives header facts only,
//! status `partial`, reason `malformed:lzma`. Facts gain `shownFrames`, the number of top-level
//! `ShowFrame` tags (the scrubber's N).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::limits::envelope;
use crate::{AnalysisEnvelope, AnalysisStatus, IndexFacts, Limits};

/// Container checks and the raw tag walker shared with `asset-render` (`swf::render_swf`).
#[allow(dead_code)]
#[path = "parse/swfraw.rs"]
pub(crate) mod raw;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SwfFacts {
    /// `FWS`, `CWS` or `ZWS`.
    pub signature: String,
    pub version: u8,
    /// Uncompressed length from the header.
    pub declared_length: u32,
    /// Stage size in px (twips / 20); absent for `ZWS`.
    pub width: Option<f64>,
    pub height: Option<f64>,
    pub frame_rate: Option<f32>,
    pub frames: Option<u16>,
    /// Tag counts by tag name (sprites' tags included).
    pub tag_counts: BTreeMap<String, u64>,
    pub tags: u64,
    pub shapes: u64,
    pub morph_shapes: u64,
    pub bitmaps: u64,
    pub sprites: u64,
    pub texts: u64,
    pub has_action_script: bool,
    /// `#rrggbb` (recorded, never drawn).
    pub background_color: Option<String>,
    /// Top-level `ShowFrame` tags before `End` (<= 65,535; 1 when there is none), §19.26.5;
    /// absent when the body could not be read (header facts only).
    pub shown_frames: Option<u32>,
}

fn tag_name(code: u16) -> String {
    match ::swf::TagCode::from_u16(code) {
        Some(c) => format!("{c:?}"),
        None => "Unknown".to_owned(),
    }
}

/// Facts of an SWF file (§19.25.2).
pub fn analyze_swf(bytes: &[u8], _limits: &Limits) -> AnalysisEnvelope {
    let v = crate::versions::SWF;
    let h = match raw::head(bytes) {
        Ok(h) => h,
        Err(e) => return crate::failed("swf", v, e),
    };
    let mut facts = SwfFacts {
        signature: h.signature.clone(),
        version: h.version,
        declared_length: h.declared_len,
        ..SwfFacts::default()
    };
    let buf = match raw::open(bytes) {
        Ok(b) => b,
        Err(e) if e == "malformed:lzma" => {
            return envelope(
                "swf",
                v,
                AnalysisStatus::Partial,
                Some(e),
                IndexFacts::default(),
                &facts,
            )
        }
        Err(e) => return crate::failed("swf", v, e),
    };
    let hd = &buf.header;
    let st = hd.stage_size();
    let w = (st.x_max.get() as f64 - st.x_min.get() as f64) / 20.0;
    let hgt = (st.y_max.get() as f64 - st.y_min.get() as f64) / 20.0;
    facts.width = Some(w);
    facts.height = Some(hgt);
    facts.frame_rate = Some(hd.frame_rate().to_f32());
    facts.frames = Some(hd.num_frames());
    facts.shown_frames = Some(raw::frame_count(&buf.data));
    facts.background_color = hd
        .background_color()
        .map(|c| format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b));
    let mut counts: BTreeMap<u16, u64> = BTreeMap::new();
    let stats = raw::walk(&buf.data, |t| {
        *counts.entry(t.code).or_default() += 1;
        true
    });
    for (code, n) in &counts {
        *facts.tag_counts.entry(tag_name(*code)).or_default() += n;
        match code {
            2 | 22 | 32 | 83 => facts.shapes += n,
            46 | 84 => facts.morph_shapes += n,
            6 | 20 | 21 | 35 | 36 | 90 => facts.bitmaps += n,
            39 => facts.sprites += n,
            11 | 33 | 37 => facts.texts += n,
            12 | 59 | 72 | 82 => facts.has_action_script = true,
            _ => {}
        }
    }
    facts.tags = stats.tags;
    let px = |f: f64| (f > 0.0).then(|| f.round().clamp(1.0, u32::MAX as f64) as u32);
    let index = IndexFacts {
        width: px(w),
        height: px(hgt),
        ..Default::default()
    };
    let (status, reason) = match stats.stopped {
        Some(r) => (AnalysisStatus::Partial, Some(r)),
        None => (AnalysisStatus::Ok, None),
    };
    envelope("swf", v, status, reason, index, &facts)
}
