//! `classify` command: rules (default), `queue`, and the LLM batch steps. Owner: WP-53 (rules,
//! queue), WP-54 (`llm`). Contract: §19.4. Only `classify llm submit|status|fetch` use the network
//! and only `submit` spends money; it needs `ANTHROPIC_API_KEY` and `--max-usd`.

use std::path::PathBuf;
use std::process::ExitCode;

use crate::Global;

#[derive(clap::Args, Debug)]
#[command(args_conflicts_with_subcommands = true)]
pub struct Args {
    #[command(subcommand)]
    pub command: Option<Sub>,
    /// Packs for the rules run (default: all)
    pub packs: Vec<String>,
    /// Rule packs folder (development; default: embedded)
    #[arg(long)]
    pub rules_dir: Option<PathBuf>,
    #[arg(long)]
    pub dry_run: bool,
}

#[derive(clap::Subcommand, Debug)]
pub enum Sub {
    /// Low-confidence review queue (family-collapsed), optionally with contact sheets
    Queue {
        packs: Vec<String>,
        #[arg(long, default_value_t = 100)]
        limit: usize,
        #[arg(long)]
        sheets: bool,
    },
    /// Tier 3 through the Batches API
    #[command(subcommand)]
    Llm(LlmSub),
}

#[derive(clap::Subcommand, Debug)]
pub enum LlmSub {
    /// Build sheets and request lines offline; print the cost estimate (no network, no cost)
    Prepare {
        packs: Vec<String>,
        /// Cap on families (a cheap first run)
        #[arg(long)]
        max_families: Option<usize>,
        /// Model ID. The default, claude-haiku-5-5, is UNCONFIRMED: Eric must confirm the exact
        /// ID before the first submit.
        #[arg(long, env = "ASSETARIUM_LLM_MODEL")]
        model: Option<String>,
        /// Batch input price, USD per million tokens
        #[arg(long, value_name = "USD", default_value_t = asset_catalog::classify::llm::PRICE_IN_PER_MTOK)]
        price_in: f64,
        /// Batch output price, USD per million tokens
        #[arg(long, value_name = "USD", default_value_t = asset_catalog::classify::llm::PRICE_OUT_PER_MTOK)]
        price_out: f64,
    },
    /// Submit a prepared batch (costs money): needs ANTHROPIC_API_KEY and --max-usd >= estimate
    Submit {
        local: String,
        #[arg(long, value_name = "USD")]
        max_usd: f64,
    },
    /// Show a batch's state (network only after submit)
    Status { local: String },
    /// Download results of an ended batch
    Fetch { local: String },
    /// Parse results (or a fixture file) into tags.llm.ndjson; offline
    Ingest {
        local: String,
        #[arg(long)]
        results: Option<PathBuf>,
    },
    /// List local batches
    List,
}

pub fn run(global: &Global, args: Args) -> ExitCode {
    // WP-54: the `llm` arm. WP-53 replaces the rest of this function.
    if let Some(Sub::Llm(sub)) = args.command {
        return llm_run(global, sub);
    }
    crate::not_yet(global, "classify", "WP-53")
}

// ------------------------------------------------------------------------------------ llm (WP-54)

use asset_catalog::classify::llm::{self, BatchApi, BatchLimits, HttpBatchApi, LlmConfig};
use asset_catalog::classify::llm::{BatchStatus, PrepareRequest};
use asset_catalog::reader::CatalogReader;
use asset_catalog::CatalogError;

use crate::{exit, support};

const KEY_VAR: &str = "ANTHROPIC_API_KEY";

/// The API key, from the environment only. Never printed, logged or written.
fn api_key() -> Result<String, CatalogError> {
    match std::env::var(KEY_VAR) {
        Ok(k) if !k.trim().is_empty() => Ok(k.trim().to_owned()),
        _ => Err(CatalogError::Invalid(format!(
            "{KEY_VAR} is not set; this step talks to the Anthropic Batches API and needs the key in that environment variable"
        ))),
    }
}

fn print_status(s: &BatchStatus) {
    println!(
        "{}  {}  batch {}  {}  estimate ${:.4}",
        s.local,
        s.state,
        s.batch_id.as_deref().unwrap_or("-"),
        if s.counts.is_null() {
            "-".to_owned()
        } else {
            s.counts.to_string()
        },
        s.estimate.est_usd
    );
}

fn llm_run(global: &Global, sub: LlmSub) -> ExitCode {
    support::run(global, |cfg| match sub {
        LlmSub::Prepare {
            packs,
            max_families,
            model,
            price_in,
            price_out,
        } => {
            let mut llm_cfg = LlmConfig {
                price_in,
                price_out,
                ..LlmConfig::default()
            };
            if let Some(m) = model.filter(|m| !m.trim().is_empty()) {
                llm_cfg.model = m.trim().to_owned();
            }
            let reader = CatalogReader::open(cfg)?;
            let out = llm::prepare_batches(
                cfg,
                &reader,
                &llm_cfg,
                &PrepareRequest {
                    packs,
                    max_families,
                    threshold: None,
                },
                &BatchLimits::default(),
            )?;
            if global.json {
                support::print_json(&serde_json::json!({
                    "batches": out.batches,
                    "skipped": out.skipped,
                }));
            } else if out.batches.is_empty() {
                println!("nothing to classify: no residual assets without a cached answer");
            }
            if !global.json {
                for b in &out.batches {
                    let e = &b.estimate;
                    println!(
                        "prepared {}: {} request(s), {} families, {} assets, {} image(s)",
                        b.local, e.requests, e.families, e.assets, e.images
                    );
                    println!(
                        "estimate: ~{} input and ~{} output tokens, ${:.4} at ${}/${} per MTok ({})",
                        e.est_input_tokens,
                        e.est_output_tokens,
                        e.est_usd,
                        llm_cfg.price_in,
                        llm_cfg.price_out,
                        e.model
                    );
                    println!(
                        "submit with: classify llm submit {} --max-usd {:.2}   (spends money; needs {KEY_VAR})",
                        b.local,
                        (e.est_usd * 100.0).ceil() / 100.0 + 0.01
                    );
                }
                let s = &out.skipped;
                if !out.batches.is_empty() || s.considered > 0 {
                    println!(
                        "left out: {} classified, {} overridden, {} cached, {} families not drawable, {} families over --max-families",
                        s.classified, s.overridden, s.cached, s.unrenderable_families, s.over_cap_families
                    );
                }
            }
            Ok(if out.batches.is_empty() {
                exit::NOTHING_FOUND
            } else {
                exit::OK
            })
        }
        LlmSub::Submit { local, max_usd } => {
            let api = HttpBatchApi::new(api_key()?, llm::API_BASE);
            let s = llm::submit(cfg, &local, max_usd, &api)?;
            if global.json {
                support::print_json(&s);
            } else {
                println!("submitted:");
                print_status(&s);
            }
            Ok(exit::OK)
        }
        LlmSub::Status { local } => {
            let api = api_key().ok().map(|k| HttpBatchApi::new(k, llm::API_BASE));
            let s = llm::status(cfg, &local, api.as_ref().map(|a| a as &dyn BatchApi))?;
            if api.is_none() && s.batch_id.is_some() && !global.quiet {
                eprintln!("{KEY_VAR} is not set: showing the last state saved on this machine");
            }
            if global.json {
                support::print_json(&s);
            } else {
                print_status(&s);
            }
            Ok(exit::OK)
        }
        LlmSub::Fetch { local } => {
            let api = HttpBatchApi::new(api_key()?, llm::API_BASE);
            let s = llm::fetch(cfg, &local, &api)?;
            if global.json {
                support::print_json(&s);
            } else {
                print_status(&s);
                println!("next: classify llm ingest {}", s.local);
            }
            Ok(exit::OK)
        }
        LlmSub::Ingest { local, results } => {
            let r = llm::ingest(cfg, &local, results.as_deref())?;
            if global.json {
                support::print_json(&r);
            } else {
                println!(
                    "ingested {}: {} succeeded, {} errored, {} expired, {} canceled; {} labels written to {} pack(s)",
                    r.local, r.succeeded, r.errored, r.expired, r.canceled, r.labels, r.packs.len()
                );
                println!(
                    "out of vocabulary (dropped): {}; unparsable: {}; tokens in/out: {}/{}",
                    r.out_of_vocabulary, r.unparsable, r.input_tokens, r.output_tokens
                );
                println!("the labels are provisional until `audit accept`");
            }
            Ok(exit::OK)
        }
        LlmSub::List => {
            let all = llm::list(cfg)?;
            if global.json {
                support::print_json(&all);
            } else if all.is_empty() {
                println!("no local batches");
            } else {
                for s in &all {
                    print_status(s);
                }
            }
            Ok(exit::OK)
        }
    })
}
