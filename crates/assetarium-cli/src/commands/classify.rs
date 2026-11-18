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
    /// Build sheets and request lines offline; print the cost estimate
    Prepare {
        packs: Vec<String>,
        #[arg(long)]
        max_families: Option<usize>,
        #[arg(long)]
        model: Option<String>,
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
    let _ = args;
    crate::not_yet(global, "classify", "WP-53/WP-54")
}
