//! Blender `.blend` (contract v5 §19.26.3): container (none, gzip, zstd), header (legacy 12-byte
//! and `BLENDER17-01v` 17-byte), block heads, block counts by code and the embedded `TEST`
//! thumbnail size. The parser (`parse/blend.rs`) is shared with `asset-render` (`#[path]`).
//! Decoding is a stream with the §19.26.4 caps: nothing holds the decompressed file.
//! Owner: WP-76A1 (analyzer-engineer). Pure over bytes; limits checked before allocating.
//!
//! Status:
//! - no readable header: `failed`, `malformed:header` (or `malformed:compression` when the
//!   container failed before the header, e.g. a zstd window over 64 MiB);
//! - a negative block length, or a block or block head beyond the stream: `partial`,
//!   `malformed:block`, with the facts read so far;
//! - a decoder error after the header: `partial`, `malformed:compression`, header facts only;
//! - 256 MiB of stream or 1,000,000 blocks read: `ok`, `blockCountsTruncated: true`.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::limits::envelope;
use crate::{AnalysisEnvelope, AnalysisStatus, IndexFacts, Limits};

// `THUMB` and the pixels serve the renderer (`asset-render`, `#[path]`).
#[allow(dead_code)]
#[path = "parse/blend.rs"]
pub(crate) mod parse;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlendFacts {
    /// 300 for `v300`, 500 for `v0500`.
    pub file_version: u32,
    /// `"3.0"`, `"5.0"`.
    pub version: String,
    /// 0 legacy, 1 `BLENDER17-01`.
    pub header_format: u8,
    pub pointer_size: u8,
    /// `little` or `big`.
    pub endian: String,
    /// `none`, `gzip` or `zstd`.
    pub compression: String,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub thumbnail: Option<BlendThumb>,
    /// Blocks before `ENDB`.
    pub blocks: u64,
    /// Count by code (at most 64 codes; 4 printable ASCII chars, trailing NULs cut, else `?`).
    pub block_counts: BTreeMap<String, u64>,
    pub block_counts_truncated: bool,
    pub warnings: Vec<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlendThumb {
    pub width: u32,
    pub height: u32,
}

/// Facts of a `.blend` file (§19.26.3, `BlendFacts`). Index facts: none (media stays `source`).
pub fn analyze_blend(bytes: &[u8], _limits: &Limits) -> AnalysisEnvelope {
    let v = crate::versions::BLEND;
    let w = match parse::walk(bytes, &parse::FACTS) {
        Ok(w) => w,
        Err(reason) => return crate::failed("blend", v, reason),
    };
    let h = w.header;
    let mut f = BlendFacts {
        file_version: h.file_version,
        version: h.version_string(),
        header_format: h.header_format,
        pointer_size: h.pointer_size,
        endian: if h.big_endian { "big" } else { "little" }.into(),
        compression: w.compression.as_str().into(),
        thumbnail: w.thumbnail.as_ref().map(|t| BlendThumb {
            width: t.width,
            height: t.height,
        }),
        blocks: w.blocks,
        block_counts: w.counts,
        block_counts_truncated: w.truncated,
        warnings: w.warnings,
    };
    let (status, reason) = match w.stopped.as_deref() {
        None => (AnalysisStatus::Ok, None),
        Some("malformed:compression") => {
            // header facts only (§19.26.3)
            f.thumbnail = None;
            f.blocks = 0;
            f.block_counts.clear();
            f.block_counts_truncated = false;
            f.warnings.clear();
            (
                AnalysisStatus::Partial,
                Some("malformed:compression".to_owned()),
            )
        }
        Some(r) => (AnalysisStatus::Partial, Some(r.to_owned())),
    };
    envelope("blend", v, status, reason, IndexFacts::default(), &f)
}
