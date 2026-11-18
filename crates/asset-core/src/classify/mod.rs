//! Classification tiers 2 and 4, tag files and overlays (contract v5 §19.4). Owner: WP-51.
//! Types and signatures frozen by WP-40; `rules/*.yaml` content is WP-52's.
//!
//! Everything here is deterministic and offline. Names and folders are untrusted data: they are
//! tokenized and looked up, never interpreted.

pub mod effective;
pub mod engine;
pub mod overlay;
pub mod schema;
pub mod tagfile;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Confidence at or above which a rules label is final (S4: name-token and corroborated rules).
pub const CONF_FINAL: f32 = 0.9;
/// Confidence at or above which a label counts as classified (S4 threshold T).
pub const CONF_CLASSIFIED: f32 = 0.7;

/// One classification decision for one asset (a line of `tags.rules.ndjson` / `tags.llm.ndjson`,
/// §12.2). Values are taxonomy terms; anything outside the taxonomy is dropped by the writer.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Label {
    /// Asset ID.
    pub a: String,
    /// Primary file blob (`b3:`), for LLM lines (the cache key) and audits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blob: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub facets: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// 0..=1, two decimals in files.
    pub conf: f32,
    /// Rule ID (`dict:banner`, `role:folder:props`, `force:pack`, ...) for rules lines.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule: Option<String>,
    /// Family key (`related::family_key`) the decision was made for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub family: Option<String>,
    pub provisional: bool,
}
