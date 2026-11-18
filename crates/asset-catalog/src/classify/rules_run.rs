//! `classify` (rules mode, the default): tier 2 for every active asset of the selected packs,
//! written as `tags.rules.ndjson` per pack under the catalog lock, then `index::sync` (§19.4.3).
//! No network, no model. Owner: WP-53.

use serde::{Deserialize, Serialize};

use crate::config::Config;
use crate::CatalogError;

#[derive(Clone, Debug, Default)]
pub struct RulesRunRequest {
    pub packs: Vec<String>,
    /// Override the embedded rule packs (development).
    pub rules_dir: Option<std::path::PathBuf>,
    /// Report only; write nothing.
    pub dry_run: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct RulesPackReport {
    pub pack: String,
    pub rules_version: String,
    pub assets: u64,
    pub excluded: u64,
    /// conf >= 0.9
    pub final_labels: u64,
    /// 0.7 <= conf < 0.9
    pub classified: u64,
    pub provisional: u64,
    pub residual: u64,
    /// Residual families (one LLM decision each) and sheets of 24 they need.
    pub residual_families: u64,
    pub residual_sheets: u64,
    /// Lines whose effective value changed versus the previous file.
    pub changed: u64,
    pub written: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct RulesRunReport {
    pub packs: Vec<RulesPackReport>,
    pub warnings: Vec<String>,
}

pub fn run_rules(cfg: &Config, req: &RulesRunRequest) -> Result<RulesRunReport, CatalogError> {
    let _ = (cfg, req);
    todo!("WP-53")
}
