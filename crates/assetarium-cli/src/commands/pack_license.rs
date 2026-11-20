//! `pack license` command. Owner: WP-71S. Contract: implementation-plan §19.24.3.
//! This file owns its own `Args`; `main.rs` only dispatches.
//!
//! Without `--set` / `--clear` it shows a `PackLicenseReport`; otherwise it prints a
//! `SetLicenseResult`. Exit codes: 0 ok; 2 usage or invalid id/file; 3 unknown pack; 5 catalog
//! lock.

use std::process::ExitCode;

use crate::Global;

#[derive(clap::Args, Debug)]
pub struct Args {
    /// Pack ID
    pub pack: String,
    /// Record this licence (SPDX id or LicenseRef-...)
    #[arg(long, value_name = "ID", conflicts_with = "clear")]
    pub set: Option<String>,
    /// Pack-relative path of the licence file (a file of the current release)
    #[arg(long, value_name = "REL", requires = "set")]
    pub file: Option<String>,
    /// Whether the pack's files may be committed to a game repository
    #[arg(long, value_name = "allowed|forbidden", requires = "set", value_parser = ["allowed", "forbidden"])]
    pub commit_to_repo: Option<String>,
    /// Remove the recorded licence
    #[arg(long)]
    pub clear: bool,
}

/// Stub of the contract freeze (WP-71/72-F): WP-71S implements it.
pub fn run(global: &Global, _args: Args) -> ExitCode {
    if !global.quiet {
        eprintln!("assetarium-cli pack license: not implemented (WP-71S)");
    }
    ExitCode::from(crate::exit::USAGE)
}
