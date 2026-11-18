//! `thumbs` command: warm the thumbnail cache. Owner: WP-43. Contract: §19.3, §19.6.

use std::process::ExitCode;

use crate::Global;

#[derive(clap::Args, Debug)]
pub struct Args {
    /// Packs (default: every pack whose root is available)
    pub packs: Vec<String>,
    /// Sizes to render (default 128 and 256)
    #[arg(long = "size", value_name = "PX")]
    pub sizes: Vec<u32>,
    #[arg(long, value_name = "N")]
    pub budget_secs: Option<u64>,
    #[arg(long)]
    pub threads: Option<usize>,
}

pub fn run(global: &Global, args: Args) -> ExitCode {
    let _ = args;
    crate::not_yet(global, "thumbs", "WP-43")
}
