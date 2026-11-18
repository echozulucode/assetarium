//! `pack regroup` command. Owner: WP-32. Contract: implementation-plan §5.7, §9, §18.
//! This file owns its own `Args`; `main.rs` only dispatches.
//!
//! Without `--apply`: stage the current release regrouped under the current rule pack (exit 0
//! with the report). With `--apply REPORT`: as `pack update --apply`.

use std::path::PathBuf;
use std::process::ExitCode;

use crate::Global;

#[derive(clap::Args, Debug)]
pub struct Args {
    /// Pack ID
    pub pack: String,
    /// Stage even when reference-bearing files have no references
    #[arg(long, conflicts_with = "apply")]
    pub allow_missing_refs: bool,
    /// Apply a staged regroup report.json
    #[arg(long)]
    pub apply: Option<PathBuf>,
    /// Accept the blocking tombstone gate of these sub-pack slugs
    #[arg(long, requires = "apply", num_args = 1..)]
    pub accept_tombstones: Vec<String>,
}

pub fn run(global: &Global, args: Args) -> ExitCode {
    let Args {
        pack,
        allow_missing_refs,
        apply,
        accept_tombstones,
    } = args;
    let _ = (pack, allow_missing_refs, apply, accept_tombstones);
    crate::not_yet(global, "pack regroup", "WP-32")
}
