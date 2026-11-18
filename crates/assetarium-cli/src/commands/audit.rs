//! `audit` command. Owner: WP-53. Contract: §19.4.6.

use std::process::ExitCode;

use crate::Global;

#[derive(clap::Args, Debug)]
pub struct Args {
    #[command(subcommand)]
    pub command: Sub,
}

#[derive(clap::Subcommand, Debug)]
pub enum Sub {
    /// Write a deterministic sample and its contact sheets
    Sample {
        pack: String,
        /// rules | llm
        #[arg(long, default_value = "rules")]
        source: String,
        #[arg(long, default_value_t = 200)]
        n: usize,
        #[arg(long)]
        seed: Option<u64>,
    },
    /// Accuracy from the verdicts file
    Report { pack: String, audit: String },
    /// Accept an LLM run when accuracy >= --min (default 0.9)
    Accept {
        pack: String,
        audit: String,
        #[arg(long, default_value_t = 0.9)]
        min: f32,
    },
}

pub fn run(global: &Global, args: Args) -> ExitCode {
    let _ = args;
    crate::not_yet(global, "audit", "WP-53")
}
