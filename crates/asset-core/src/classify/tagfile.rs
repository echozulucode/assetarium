//! `tags.rules.ndjson` and `tags.llm.ndjson` (§12.2, §19.4.4): generated, sorted by asset ID,
//! regenerated whole per source under the catalog lock (§4.0). Owner: WP-51.

use std::path::Path;

use serde::{Deserialize, Serialize};

use super::Label;
use crate::clock::Clock;
use crate::error::GuardError;
use crate::search::lists::Taxonomy;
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

/// Highest `$tags` version this build reads and writes.
pub const TAGS_FORMAT: u32 = 1;
const MAX_FILE_BYTES: u64 = 512 * 1024 * 1024;

fn bad(path: &Path, line: usize, msg: impl ToString) -> CoreError {
    CoreError::Manifest {
        file: path.display().to_string(),
        line,
        msg: msg.to_string(),
    }
}

/// Read a tag file; `Ok(None)` when absent. Unknown keys ignored; a newer `$tags` refused.
pub fn read(path: &Path) -> Result<Option<TagFile>, CoreError> {
    let meta = match std::fs::metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    if meta.len() > MAX_FILE_BYTES {
        return Err(CoreError::Limit(format!(
            "{} is {} bytes",
            path.display(),
            meta.len()
        )));
    }
    let text = std::fs::read_to_string(path)?;
    let mut lines = text
        .lines()
        .enumerate()
        .filter(|(_, l)| !l.trim().is_empty());
    let Some((n, first)) = lines.next() else {
        return Err(bad(path, 1, "empty tag file (no header)"));
    };
    let hv: serde_json::Value = serde_json::from_str(first).map_err(|e| bad(path, n + 1, e))?;
    let found = hv
        .get("$tags")
        .and_then(|v| v.as_u64())
        .ok_or_else(|| bad(path, n + 1, "first line is not a `$tags` header"))?;
    if found > u64::from(TAGS_FORMAT) {
        return Err(GuardError::NewerFormat {
            file: path.display().to_string(),
            found: u32::try_from(found).unwrap_or(u32::MAX),
            supported: TAGS_FORMAT,
        }
        .into());
    }
    let header: TagFileHeader = serde_json::from_value(hv).map_err(|e| bad(path, n + 1, e))?;
    let mut out = Vec::new();
    for (n, l) in lines {
        out.push(serde_json::from_str::<Label>(l).map_err(|e| bad(path, n + 1, e))?);
    }
    Ok(Some(TagFile { header, lines: out }))
}

/// Write atomically (caller holds the catalog lock). Lines sorted and deduplicated by asset ID;
/// byte-identical output for identical input except `created` (from `clock`).
pub fn write(path: &Path, file: &TagFile, clock: &dyn Clock) -> Result<(), CoreError> {
    let mut header = file.header.clone();
    header.format = TAGS_FORMAT;
    header.created = clock.now_utc();
    let mut lines: Vec<Label> = file.lines.clone();
    // stable sort, then keep the last of equal IDs
    lines.sort_by(|a, b| a.a.cmp(&b.a));
    let mut dedup: Vec<Label> = Vec::with_capacity(lines.len());
    for l in lines {
        match dedup.last_mut() {
            Some(prev) if prev.a == l.a => *prev = l,
            _ => dedup.push(l),
        }
    }
    let mut out = serde_json::to_string(&header).map_err(|e| CoreError::Other(e.to_string()))?;
    out.push('\n');
    for mut l in dedup {
        l.conf = (l.conf.clamp(0.0, 1.0) * 100.0).round() / 100.0;
        out.push_str(&serde_json::to_string(&l).map_err(|e| CoreError::Other(e.to_string()))?);
        out.push('\n');
    }
    crate::lock::atomic_write(path, out.as_bytes())
}

/// How many values [`drop_out_of_taxonomy`] removed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Dropped {
    pub kinds: usize,
    pub categories: usize,
    pub facets: usize,
}

impl Dropped {
    pub fn total(&self) -> usize {
        self.kinds + self.categories + self.facets
    }
}

/// Drop kinds, categories and facets that are not in `taxonomy` from `lines` (§19.4.4: "values
/// outside the taxonomy are dropped by the writer and counted"). Call before [`write`].
pub fn drop_out_of_taxonomy(lines: &mut [Label], taxonomy: &Taxonomy) -> Dropped {
    let mut d = Dropped::default();
    for l in lines {
        if l.kind
            .as_ref()
            .is_some_and(|k| !taxonomy.kinds.iter().any(|x| &x.name == k))
        {
            l.kind = None;
            d.kinds += 1;
        }
        if l.category
            .as_ref()
            .is_some_and(|c| !taxonomy.categories.iter().any(|x| &x.name == c))
        {
            l.category = None;
            d.categories += 1;
        }
        let before = l.facets.len();
        l.facets
            .retain(|n, v| super::overlay::facet_value_ok(taxonomy, n, v));
        d.facets += before - l.facets.len();
    }
    d
}
