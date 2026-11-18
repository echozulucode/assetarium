//! `analyze` command. Owner: WP-43. Contract: §19.2.2, §19.6.
//! Exit 0 complete, 6 budget ran out (run again), 3 unknown pack, 1 error.

use std::process::ExitCode;

use crate::Global;

#[derive(clap::Args, Debug)]
pub struct Args {
    /// Packs (default: every pack whose root is available)
    pub packs: Vec<String>,
    /// Stop starting new files after N seconds (exit 6 = run again)
    #[arg(long, value_name = "N")]
    pub budget_secs: Option<u64>,
    /// Worker threads (default: available parallelism, at most 8)
    #[arg(long)]
    pub threads: Option<usize>,
    /// Re-analyze blobs that already have a current row
    #[arg(long)]
    pub force: bool,
}

pub fn run(global: &Global, args: Args) -> ExitCode {
    let _ = args;
    crate::not_yet(global, "analyze", "WP-43")
}
