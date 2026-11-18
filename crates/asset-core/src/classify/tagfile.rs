//! `tags.rules.ndjson` and `tags.llm.ndjson` (§12.2, §19.4.4): generated, sorted by asset ID,
//! regenerated whole per source under the catalog lock (§4.0). Owner: WP-51.

use std::path::Path;

use serde::{Deserialize, Serialize};

use super::Label;
use crate::clock::Clock;
use crate::CoreError;

pub const RULES_FILE: &str = "tags.rules.ndjson";
pub const LLM_FILE: &str = "tags.llm.ndjson";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TagSource {
    Rules,
    Llm,
}

/// Header line (`$tags: 1`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TagFileHeader {
    #[serde(rename = "$tags")]
    pub format: u32,
    pub pack: String,
    pub source: TagSource,
    /// Rules: `<publisher>@<n>` (ClassRules::version).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rules_version: Option<String>,
    /// LLM: model ID as returned by the API.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// LLM: prompt version (`classify@1`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    pub taxonomy: String,
    /// LLM: local batch IDs merged into this file.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub batches: Vec<String>,
    /// LLM: set by `audit accept`; until then every LLM line is provisional in the index.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accepted: Option<Acceptance>,
    pub created: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Acceptance {
    pub audit: String,
    pub accuracy: f32,
    pub sample: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TagFile {
    pub header: TagFileHeader,
    /// Sorted by `a`, one line per asset.
    pub lines: Vec<Label>,
}

/// Read a tag file; `Ok(None)` when absent. Unknown keys ignored; a newer `$tags` refused.
pub fn read(path: &Path) -> Result<Option<TagFile>, CoreError> {
    let _ = path;
    todo!("WP-51")
}

/// Write atomically (caller holds the catalog lock). Lines sorted and deduplicated by asset ID;
/// byte-identical output for identical input except `created` (from `clock`).
pub fn write(path: &Path, file: &TagFile, clock: &dyn Clock) -> Result<(), CoreError> {
    let _ = (path, file, clock);
    todo!("WP-51")
}
