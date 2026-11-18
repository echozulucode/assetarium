//! `tag` command: overlay edits in `tags.yaml`. Owner: WP-53. Contract: §19.4.5. The only way
//! agents (asset-classifier) write labels.

use std::process::ExitCode;

use crate::Global;

#[derive(clap::Args, Debug)]
pub struct Args {
    /// Asset IDs or handles
    #[arg(required = true)]
    pub ids: Vec<String>,
    #[arg(long = "add", value_name = "TAG")]
    pub add: Vec<String>,
    #[arg(long = "remove", value_name = "TAG")]
    pub remove: Vec<String>,
    #[arg(long)]
    pub category: Option<String>,
    #[arg(long)]
    pub kind: Option<String>,
    /// name=value (name= removes)
    #[arg(long = "facet", value_name = "NAME=VALUE")]
    pub facets: Vec<String>,
    #[arg(long)]
    pub note: Option<String>,
    #[arg(long)]
    pub reviewed: bool,
}

pub fn run(global: &Global, args: Args) -> ExitCode {
    let _ = args;
    crate::not_yet(global, "tag", "WP-53")
}
