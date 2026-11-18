//! `migrate asset-index` command. Owner: WP-53. Contract: §19.4.7. Dry run unless `--apply`.

use std::path::PathBuf;
use std::process::ExitCode;

use crate::Global;

#[derive(clap::Args, Debug)]
pub struct Args {
    #[command(subcommand)]
    pub command: Sub,
}

#[derive(clap::Subcommand, Debug)]
pub enum Sub {
    /// Kits from asset-index curated/ and annotations/
    AssetIndex {
        dir: PathBuf,
        #[arg(long)]
        pack: String,
        #[arg(long)]
        collection: String,
        #[arg(long)]
        apply: bool,
        #[arg(long)]
        replace: bool,
    },
}

pub fn run(global: &Global, args: Args) -> ExitCode {
    let _ = args;
    crate::not_yet(global, "migrate", "WP-53")
}
