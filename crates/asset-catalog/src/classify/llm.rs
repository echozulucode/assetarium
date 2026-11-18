//! Tier 3: Claude Haiku through the Message Batches API (§19.4.8). Owner: WP-54.
//!
//! Five steps, each a CLI command; only `submit`, `status` and `fetch` touch the network, and only
//! `submit` costs money. `prepare` and `ingest` are offline and fully testable from fixtures.
//! State lives in `<data>/batches/<local>/`: `requests.jsonl` (exact API request objects),
//! `plan.json` (custom_id -> family -> member asset IDs and blobs, cell legend), `estimate.json`,
//! `batch.json` (API batch object after submit), `results.jsonl` (downloaded or a fixture).
//! Asset names in prompts are quoted data; the model output is validated against the taxonomy and
//! anything else is dropped (`out_of_vocabulary`).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::config::Config;
use crate::reader::CatalogReader;
use crate::CatalogError;

/// Model default; Eric confirms the exact ID before the first submit (open question).
pub const DEFAULT_MODEL: &str = "claude-haiku-5-5";
pub const PROMPT_VERSION: &str = "classify@1";
pub const API_BASE: &str = "https://api.anthropic.com";
pub const ANTHROPIC_VERSION: &str = "2023-06-01";
/// Batch prices per million tokens (50 % of standard), Haiku 5.5, prompts <= 100k tokens
/// (platform.claude.com batch-processing page, read 2026-11-17). Overridable by flags.
pub const PRICE_IN_PER_MTOK: f64 = 0.05;
pub const PRICE_OUT_PER_MTOK: f64 = 0.25;
/// API limits: 100,000 requests or 256 MB per batch; custom_id `^[a-zA-Z0-9_-]{1,64}$`.
pub const MAX_REQUESTS: usize = 100_000;
pub const MAX_BATCH_BYTES: usize = 256 * 1024 * 1024;

#[derive(Clone, Debug)]
pub struct LlmConfig {
    pub model: String,
    pub max_tokens: u32,
    /// Families per sheet (24, plan §5) and cell size.
    pub cells: u32,
    pub cell_px: u32,
    pub price_in: f64,
    pub price_out: f64,
}

impl Default for LlmConfig {
    fn default() -> Self {
        LlmConfig {
            model: DEFAULT_MODEL.to_owned(),
            max_tokens: 2048,
            cells: 24,
            cell_px: 128,
            price_in: PRICE_IN_PER_MTOK,
            price_out: PRICE_OUT_PER_MTOK,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct PrepareRequest {
    pub packs: Vec<String>,
    /// Cap on families (cheap first runs).
    pub max_families: Option<usize>,
    /// Residual = effective category missing or conf < this (default 0.7), not overridden, and no
    /// `llm_cache` row for (blob, taxonomy, prompt, model).
    pub threshold: Option<f32>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct Estimate {
    pub requests: u64,
    pub families: u64,
    pub assets: u64,
    pub images: u64,
    pub est_input_tokens: u64,
    pub est_output_tokens: u64,
    pub est_usd: f64,
    pub model: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct BatchPlan {
    /// Local batch ID (`lb_` + 8 Crockford chars).
    pub local: String,
    pub dir: String,
    pub estimate: Estimate,
    pub requests_file: String,
    pub bytes: u64,
}

/// The Batches API, behind a trait so tests use a fake (no network in `just ci`).
pub trait BatchApi {
    /// POST /v1/messages/batches with `{"requests": [...]}`; returns the batch object JSON.
    fn create(&self, requests_jsonl: &Path) -> Result<serde_json::Value, String>;
    /// GET /v1/messages/batches/{id}
    fn retrieve(&self, id: &str) -> Result<serde_json::Value, String>;
    /// GET the batch's `results_url` into `dest` (JSONL).
    fn results(&self, results_url: &str, dest: &Path) -> Result<(), String>;
}

/// `ureq` implementation. The key comes from `ANTHROPIC_API_KEY` only; it is never written to a
/// file or a log.
pub struct HttpBatchApi {
    _private: (),
}

impl HttpBatchApi {
    pub fn new(api_key: String, base: &str) -> HttpBatchApi {
        let _ = (api_key, base);
        todo!("WP-54")
    }
}

impl BatchApi for HttpBatchApi {
    fn create(&self, requests_jsonl: &Path) -> Result<serde_json::Value, String> {
        let _ = requests_jsonl;
        todo!("WP-54")
    }
    fn retrieve(&self, id: &str) -> Result<serde_json::Value, String> {
        let _ = id;
        todo!("WP-54")
    }
    fn results(&self, results_url: &str, dest: &Path) -> Result<(), String> {
        let _ = (results_url, dest);
        todo!("WP-54")
    }
}

/// Build sheets and request lines; write the batch folder. Offline.
pub fn prepare(
    cfg: &Config,
    reader: &CatalogReader,
    llm: &LlmConfig,
    req: &PrepareRequest,
) -> Result<BatchPlan, CatalogError> {
    let _ = (cfg, reader, llm, req);
    todo!("WP-54")
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct BatchStatus {
    pub local: String,
    /// Absent before submit.
    pub batch_id: Option<String>,
    /// `prepared` | `in_progress` | `canceling` | `ended` | `fetched` | `ingested`
    pub state: String,
    pub counts: serde_json::Value,
    pub estimate: Estimate,
}

/// Refuses (`Denied`, exit 5) unless `max_usd >= estimate.est_usd`, the plan is unchanged since
/// `prepare` (BLAKE3 of `requests.jsonl` in `plan.json`), and the batch was not submitted before.
pub fn submit(
    cfg: &Config,
    local: &str,
    max_usd: f64,
    api: &dyn BatchApi,
) -> Result<BatchStatus, CatalogError> {
    let _ = (cfg, local, max_usd, api);
    todo!("WP-54")
}

pub fn status(
    cfg: &Config,
    local: &str,
    api: Option<&dyn BatchApi>,
) -> Result<BatchStatus, CatalogError> {
    let _ = (cfg, local, api);
    todo!("WP-54")
}

pub fn fetch(cfg: &Config, local: &str, api: &dyn BatchApi) -> Result<BatchStatus, CatalogError> {
    let _ = (cfg, local, api);
    todo!("WP-54")
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct IngestReport {
    pub local: String,
    pub succeeded: u64,
    pub errored: u64,
    pub expired: u64,
    pub canceled: u64,
    /// Labels written (family decisions expanded to members).
    pub labels: u64,
    pub out_of_vocabulary: u64,
    pub unparsable: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub packs: Vec<String>,
}

/// Parse `results.jsonl` (or `results` when given: a fixture), fill `llm_cache`, rewrite each
/// pack's `tags.llm.ndjson` (provisional, header `accepted` cleared), sync the index. Offline.
pub fn ingest(
    cfg: &Config,
    local: &str,
    results: Option<&Path>,
) -> Result<IngestReport, CatalogError> {
    let _ = (cfg, local, results);
    todo!("WP-54")
}

/// `<data>/batches`
pub fn batches_dir(cfg: &Config) -> PathBuf {
    cfg.data_dir.join("batches")
}
