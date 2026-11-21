//! Limits for hostile files (§19.2.3). Checked before allocation; values are defaults that the
//! caller may lower for tests. Owner: WP-41.

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Any single input file (model, image, audio, font, sidecar).
    pub max_file_bytes: u64,
    /// glTF JSON / GLB JSON chunk (as `refs`).
    pub max_json_bytes: u64,
    pub max_json_depth: usize,
    /// Referenced buffers and textures fetched for one model, in total.
    pub max_fetch_bytes: u64,
    /// Accessor elements read (positions + indices) per model.
    pub max_elements: u64,
    /// Decoded image pixels (w * h) and longest side.
    pub max_pixels: u64,
    pub max_side: u32,
    /// GIF / animated WebP frames inspected.
    pub max_frames: u32,
    /// FBX: node records visited and nesting depth.
    pub max_fbx_nodes: u64,
    pub max_fbx_depth: usize,
    /// OBJ / MTL / text sidecars: lines read.
    pub max_text_lines: u64,
    /// Audio: decoded seconds and packets.
    pub max_audio_seconds: u32,
    /// Font: glyphs inspected for coverage.
    pub max_glyphs: u32,
    /// Atlas / sheet: cells reported.
    pub max_cells: u32,
    /// Strings copied out of a file (names, clip names, joints) are cut at this many chars.
    pub max_name_chars: usize,
    /// At most this many names per list (clips, joints, materials, sub-textures).
    pub max_names: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            max_file_bytes: 256 * 1024 * 1024,
            max_json_bytes: 64 * 1024 * 1024,
            max_json_depth: 128,
            max_fetch_bytes: 256 * 1024 * 1024,
            max_elements: 20_000_000,
            max_pixels: 64 * 1024 * 1024,
            max_side: 16_384,
            max_frames: 1_024,
            max_fbx_nodes: 2_000_000,
            max_fbx_depth: 64,
            max_text_lines: 4_000_000,
            max_audio_seconds: 1_200,
            max_glyphs: 65_536,
            max_cells: 65_536,
            max_name_chars: 128,
            max_names: 512,
        }
    }
}

// ------------------------------------------------------------------ crate-internal helpers

use std::cell::Cell;

use serde::Serialize;

use crate::{AnalysisEnvelope, AnalysisStatus, IndexFacts};

/// A string copied out of a file, cut to `max_name_chars` characters (untrusted data).
pub(crate) fn cut(s: &str, limits: &Limits) -> String {
    s.chars().take(limits.max_name_chars).collect()
}

/// Push a name into a bounded list; returns false (and sets `*truncated`) at `max_names`.
pub(crate) fn push_name(
    list: &mut Vec<String>,
    s: &str,
    limits: &Limits,
    truncated: &mut bool,
) -> bool {
    if list.len() >= limits.max_names {
        *truncated = true;
        return false;
    }
    list.push(cut(s, limits));
    true
}

/// Build an envelope around serializable facts.
pub(crate) fn envelope<T: Serialize>(
    analyzer: &str,
    version: u32,
    status: AnalysisStatus,
    reason: Option<String>,
    index: IndexFacts,
    facts: &T,
) -> AnalysisEnvelope {
    AnalysisEnvelope {
        format: 1,
        analyzer: analyzer.to_owned(),
        version,
        status,
        reason,
        index,
        facts: serde_json::to_value(facts).unwrap_or(serde_json::Value::Null),
    }
}

/// `f()`, or `T::default()` when it panics (WP-74A: the per-format `deps` functions, which
/// `asset_analyze::deps` calls without the `catch_unwind` that `analyze` has).
pub(crate) fn no_panic<T: Default>(f: impl FnOnce() -> T) -> T {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or_default()
}

/// True when `[`/`{` nesting outside strings exceeds `max` (raw bytes, before parsing).
pub(crate) fn json_depth_exceeds(b: &[u8], max: usize) -> bool {
    let (mut depth, mut in_str, mut esc) = (0usize, false, false);
    for &c in b {
        if in_str {
            if esc {
                esc = false;
            } else if c == b'\\' {
                esc = true;
            } else if c == b'"' {
                in_str = false;
            }
        } else {
            match c {
                b'"' => in_str = true,
                b'[' | b'{' => {
                    depth += 1;
                    if depth > max {
                        return true;
                    }
                }
                b']' | b'}' => depth = depth.saturating_sub(1),
                _ => {}
            }
        }
    }
    false
}

thread_local! {
    /// Test hook (`panic_is_recorded`): when set on the calling thread, `analyze` panics inside
    /// its `catch_unwind` body. Thread-local so parallel tests do not interfere.
    #[doc(hidden)]
    pub static TEST_PANIC: Cell<bool> = const { Cell::new(false) };
}
