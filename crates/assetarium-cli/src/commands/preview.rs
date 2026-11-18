//! `preview` command: a numbered contact sheet PNG plus the legend. Owner: WP-43. Contract:
//! §19.3.6, §19.6. `--json` prints `PreviewLegend` (the image goes to `--out`, never stdout).

use std::path::PathBuf;
use std::process::ExitCode;

use crate::Global;

#[derive(clap::Args, Debug)]
pub struct Args {
    /// Asset IDs or handles (1-48)
    #[arg(required = true)]
    pub ids: Vec<String>,
    /// Output PNG (default: preview.png in the current folder)
    #[arg(long, short)]
    pub out: Option<PathBuf>,
    /// Cell size 64-256 (512 for one asset)
    #[arg(long)]
    pub cell: Option<u32>,
    /// checker | white | dark | transparent
    #[arg(long)]
    pub background: Option<String>,
    /// Omit cell numbers
    #[arg(long)]
    pub no_numbers: bool,
}

pub fn run(global: &Global, args: Args) -> ExitCode {
    let _ = args;
    crate::not_yet(global, "preview", "WP-43")
}
