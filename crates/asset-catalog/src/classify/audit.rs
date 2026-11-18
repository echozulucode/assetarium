//! Audits (§19.4.6): a deterministic sample, human verdicts, an accuracy report and acceptance of
//! an LLM run. Files (all under `packs/<p>/audits/`, committed): `<id>.sample.ndjson` (generated),
//! `<id>.verdicts.yaml` (authored: the curator's judgement), `<id>.report.json` (generated).
//! Contact sheets go to `<data>/audits/<id>/` (machine-local). Owner: WP-53.

use serde::{Deserialize, Serialize};

use crate::config::Config;
use crate::CatalogError;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum AuditSource {
    Rules,
    Llm,
}

#[derive(Clone, Debug)]
pub struct AuditSampleRequest {
    pub pack: String,
    pub source: AuditSource,
    /// Default 200 (plan §5).
    pub n: usize,
    /// Sampling seed (default: BLAKE3 of the source file bytes, so the same run gives the same
    /// sample).
    pub seed: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct AuditSample {
    pub audit: String,
    pub pack: String,
    pub source: AuditSource,
    pub items: u32,
    pub sample_file: String,
    pub verdicts_file: String,
    pub sheets: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct AuditReport {
    pub audit: String,
    pub judged: u32,
    pub correct: u32,
    pub accuracy: f32,
    /// Per field (`kind`, `category`): accuracy.
    pub by_field: Vec<(String, f32)>,
    pub disagreements: Vec<AuditDisagreement>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct AuditDisagreement {
    pub id: String,
    pub name: String,
    pub field: String,
    pub labelled: Option<String>,
    pub verdict: Option<String>,
    pub rule: Option<String>,
}

pub fn sample(cfg: &Config, req: &AuditSampleRequest) -> Result<AuditSample, CatalogError> {
    let _ = (cfg, req);
    todo!("WP-53")
}

pub fn report(cfg: &Config, pack: &str, audit: &str) -> Result<AuditReport, CatalogError> {
    let _ = (cfg, pack, audit);
    todo!("WP-53")
}

/// LLM audits only: when accuracy >= `min_accuracy` (default 0.9), set `accepted` in the
/// `tags.llm.ndjson` header; the index then stops marking those labels provisional.
pub fn accept(
    cfg: &Config,
    pack: &str,
    audit: &str,
    min_accuracy: f32,
) -> Result<AuditReport, CatalogError> {
    let _ = (cfg, pack, audit, min_accuracy);
    todo!("WP-53")
}
