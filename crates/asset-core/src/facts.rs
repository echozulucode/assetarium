//! Tier-0 facts that reach `index.sqlite3` (contract v5 §19.2.6). Owner: WP-44 (bodies);
//! types frozen by WP-40 (lead).
//!
//! Analyzers (`asset-analyze`) write one `cache.sqlite3` `analysis` row per (blob, analyzer). Its
//! JSON is an [`AnalysisEnvelope`]: format-specific facts under `facts` (opaque to the core) and
//! the small [`IndexFacts`] summary under `index`, which is the only part the index build reads.
//! The cache is expendable (I6): a missing or unreadable row is a miss, never an error.

use serde::{Deserialize, Serialize};

/// Analyzer names (the `analysis.analyzer` column). `refs` stays the Phase 1 reference analyzer.
pub const ANALYZERS: &[&str] = &[
    "gltf", "obj", "mtl", "fbx", "image", "atlas", "audio", "font",
];

/// Outcome of one analysis.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnalysisStatus {
    /// Parsed within limits.
    Ok,
    /// Parsed partly: a limit was reached (counts are lower bounds).
    Partial,
    /// Refused before or during parsing (limit, malformed, unsupported). `reason` says why.
    Failed,
}

/// The JSON stored in `cache.sqlite3` `analysis.json` for every analyzer except `refs`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AnalysisEnvelope {
    /// `$analysis: 1`
    #[serde(rename = "$analysis")]
    pub format: u32,
    pub analyzer: String,
    /// The analyzer's own version (also the `analysis.version` column).
    pub version: u32,
    pub status: AnalysisStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// What the index needs (always present; defaults when nothing is known).
    #[serde(default)]
    pub index: IndexFacts,
    /// Format-specific facts (`asset_analyze::*Facts`), opaque to the core.
    #[serde(default)]
    pub facts: serde_json::Value,
}

/// Summary the index build reads. Every field is optional; the build merges the facts of an
/// asset's representations in preference order (§19.2.6) and ignores companions.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct IndexFacts {
    /// Rig signature `rig:` + 16 hex (§19.2.5), when the file has a skin / skeleton.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rig: Option<String>,
    /// Animation clips with at least one channel / curve.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clips: Option<u32>,
    /// Triangles after triangulation (lower bound when `Partial`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub triangles: Option<u64>,
    /// Pixel size of an image, or of the first page of an atlas / font texture.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    /// Detected grid tile size when square (`tile_size` facet), from an atlas or grid detection
    /// with confidence >= 0.9.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tile_size: Option<u32>,
    /// Number of cells / sub-textures of a sheet (>= 2 makes the Tier-0 kind `sheet` a candidate).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cells: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channels: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub family: Option<String>,
}

/// Facts of one asset merged from its representations, as the index stores them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AssetFacts {
    /// `assets.rig`
    pub rig: Option<String>,
    /// `true` sets Tier-0 kind `animation` under the §19.2.6 rule.
    pub animated: bool,
    /// Facet rows with source `fact`: `rigged`, `animated`, `tile_size`.
    pub facets: Vec<(String, String)>,
}

/// One representation's input to [`merge_asset_facts`].
#[derive(Clone, Debug, PartialEq)]
pub struct RepFacts<'a> {
    pub format: &'a str,
    pub media: &'a str,
    pub facts: Option<&'a IndexFacts>,
}

/// Merge representation facts in preference order (glb, gltf, fbx, fbx-unity, obj, then the
/// rest by format name). §19.2.6 rules; WP-44.
pub fn merge_asset_facts(media: &str, reps: &[RepFacts<'_>]) -> AssetFacts {
    fn rank(format: &str) -> u8 {
        match format {
            "glb" => 0,
            "gltf" => 1,
            "fbx" => 2,
            "fbx-unity" => 3,
            "obj" => 4,
            _ => 5,
        }
    }
    let mut order: Vec<&RepFacts<'_>> = reps.iter().collect();
    order.sort_by(|a, b| {
        rank(a.format)
            .cmp(&rank(b.format))
            .then_with(|| a.format.cmp(b.format))
    });
    let mut out = AssetFacts::default();
    let analysed = order.iter().any(|r| r.facts.is_some());

    out.rig = order
        .iter()
        .filter_map(|r| r.facts)
        .find_map(|f| f.rig.clone());

    let is_gltf = |r: &RepFacts<'_>| matches!(r.format, "glb" | "gltf");
    let gltf_with_facts = order.iter().any(|r| is_gltf(r) && r.facts.is_some());
    let clips_of = |r: &RepFacts<'_>| r.facts.and_then(|f| f.clips).unwrap_or(0) > 0;
    out.animated = if gltf_with_facts {
        // The glTF rule decides whenever a glTF representation has facts.
        order.iter().any(|r| is_gltf(r) && clips_of(r))
    } else {
        // FBX-only (or the glTF not analysed yet): FBX / OBJ clips.
        order
            .iter()
            .any(|r| matches!(r.format, "fbx" | "fbx-unity" | "obj") && clips_of(r))
    };

    if media == "model" && analysed {
        out.facets.push((
            "rigged".to_owned(),
            if out.rig.is_some() { "true" } else { "false" }.to_owned(),
        ));
        out.facets.push((
            "animated".to_owned(),
            if out.animated { "true" } else { "false" }.to_owned(),
        ));
    }
    if let Some(t) = order
        .iter()
        .filter_map(|r| r.facts)
        .find_map(|f| f.tile_size)
        .filter(|t| *t > 0)
    {
        out.facets.push(("tile_size".to_owned(), t.to_string()));
    }
    out
}

/// Parse an `analysis.json` value; `None` when it is not a current envelope (expendable cache).
pub fn parse_envelope(json: &str) -> Option<AnalysisEnvelope> {
    serde_json::from_str::<AnalysisEnvelope>(json)
        .ok()
        .filter(|e| e.format == 1)
}

// ------------------------------------------------------------------------------------------
// Display text from files (FE-7 L10)
// ------------------------------------------------------------------------------------------

/// Characters that are not text to show: controls (Cc), line and paragraph separators (Zl, Zp)
/// and format characters (Cf: soft hyphen, zero-width characters, the bidi embeddings,
/// overrides and isolates U+202A-E and U+2066-9, the Unicode tag block). A file name, a joint
/// name, a fact or a licence excerpt that carries them could reorder or hide what the GUI and
/// the CLI show next to it.
pub fn is_unprintable(c: char) -> bool {
    c.is_control()
        || matches!(c,
            '\u{00AD}' | '\u{0600}'..='\u{0605}' | '\u{061C}' | '\u{06DD}' | '\u{070F}'
            | '\u{0890}'..='\u{0891}' | '\u{08E2}' | '\u{180E}' | '\u{200B}'..='\u{200F}'
            | '\u{2028}'..='\u{202E}' | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{206F}'
            | '\u{FEFF}' | '\u{FFF9}'..='\u{FFFB}' | '\u{110BD}' | '\u{110CD}'
            | '\u{13430}'..='\u{1343F}' | '\u{1BCA0}'..='\u{1BCA3}' | '\u{1D173}'..='\u{1D17A}'
            | '\u{E0001}' | '\u{E0020}'..='\u{E007F}')
}

/// `raw` as display text (FE-7 L10): tab, line feed, carriage return and the line and
/// paragraph separators become one space; every other [`is_unprintable`] character is removed.
/// The one place where untrusted strings read from asset and pack files are cleaned before they
/// reach a DTO (licence evidence, rig joint names, analysis facts), so the GUI, the CLI and MCP
/// all show the same text.
pub fn display_text(raw: &str) -> std::borrow::Cow<'_, str> {
    if !raw.chars().any(is_unprintable) {
        return std::borrow::Cow::Borrowed(raw);
    }
    std::borrow::Cow::Owned(
        raw.chars()
            .filter_map(|c| match c {
                '\t' | '\n' | '\r' | '\u{2028}' | '\u{2029}' => Some(' '),
                c if is_unprintable(c) => None,
                c => Some(c),
            })
            .collect(),
    )
}

/// [`display_text`] on every string of a JSON value (object keys are analyzer-defined and kept).
pub fn display_value(v: &mut serde_json::Value) {
    match v {
        serde_json::Value::String(s) => {
            if let std::borrow::Cow::Owned(clean) = display_text(s) {
                *s = clean;
            }
        }
        serde_json::Value::Array(a) => a.iter_mut().for_each(display_value),
        serde_json::Value::Object(m) => m.values_mut().for_each(display_value),
        _ => {}
    }
}

#[cfg(test)]
mod display_tests {
    use super::*;

    #[test]
    fn bidi_and_format_controls_are_removed() {
        let raw = "CC0\u{202E}txt.exe\u{2066}x\u{2069}\u{200B}y\u{FEFF}\u{E0041}z\u{7}";
        assert_eq!(display_text(raw), "CC0txt.exexyz");
        assert_eq!(display_text("a\tb\nc\u{2028}d"), "a b c d");
        assert!(matches!(
            display_text("plain é ü 日本"),
            std::borrow::Cow::Borrowed(_)
        ));
        let mut v = serde_json::json!({"names": ["a\u{202D}b", {"n": "\u{2067}c"}], "k": 1});
        display_value(&mut v);
        assert_eq!(v, serde_json::json!({"names": ["ab", {"n": "c"}], "k": 1}));
    }
}
