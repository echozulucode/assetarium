//! `pack update` command. Owner: WP-32. Contract: implementation-plan §5.7, §9, §18 (contract v4).
//! This file owns its own `Args`; `main.rs` only dispatches.
//!
//! Modes (exactly one): `--from DIR` and `--from-manifest FILE` stage a release (exit 0 with the
//! report, 6 when `--budget-secs` ran out); `--apply REPORT` applies a staged report (exit 0, or 5
//! when refused: stale input, tombstone gate, guard, catalog lock).

use std::path::PathBuf;
use std::process::ExitCode;

use crate::Global;

#[derive(clap::Args, Debug)]
#[command(group(
    clap::ArgGroup::new("mode")
        .required(true)
        .args(["from", "from_manifest", "apply"])
))]
pub struct Args {
    /// Pack ID
    pub pack: String,
    /// Folder of the new release (read only; hashed, resumable with --budget-secs)
    #[arg(long)]
    pub from: Option<PathBuf>,
    /// A listing of the new release instead of its files
    #[arg(long)]
    pub from_manifest: Option<PathBuf>,
    /// Listing format: assetarium, okf or hashlist
    #[arg(long, requires = "from_manifest", default_value = "assetarium")]
    pub format: String,
    /// Folder holding the same bytes, read for the listing's references (reference-bearing files only)
    #[arg(long, requires = "from_manifest")]
    pub refs_from: Option<PathBuf>,
    /// Stage even when reference-bearing files have no references (grouping will differ)
    #[arg(long, conflicts_with = "apply")]
    pub allow_missing_refs: bool,
    /// Release version label of the new release
    #[arg(long, required_unless_present = "apply", conflicts_with = "apply")]
    pub version: Option<String>,
    /// Explicit release sequence number (needed for a version that sorts before the current one)
    #[arg(long, conflicts_with = "apply")]
    pub seq: Option<u64>,
    /// Stop hashing after this many seconds; progress is kept and the same command continues (exit 6)
    #[arg(long, conflicts_with = "apply")]
    pub budget_secs: Option<u64>,
    /// Forget the saved walk of the folder and walk it again
    #[arg(long, conflicts_with = "apply")]
    pub rescan: bool,
    /// Apply a staged report.json
    #[arg(long)]
    pub apply: Option<PathBuf>,
    /// Accept the blocking tombstone gate of these sub-pack slugs
    #[arg(long, requires = "apply", num_args = 1..)]
    pub accept_tombstones: Vec<String>,
    /// Also point roots.toml at the folder the release was staged from
    #[arg(long, requires = "apply")]
    pub relink: bool,
}

pub fn run(global: &Global, args: Args) -> ExitCode {
    let Args {
        pack,
        from,
        from_manifest,
        format,
        refs_from,
        allow_missing_refs,
        version,
        seq,
        budget_secs,
        rescan,
        apply,
        accept_tombstones,
        relink,
    } = args;
    let _ = (
        pack,
        from,
        from_manifest,
        format,
        refs_from,
        allow_missing_refs,
        version,
        seq,
        budget_secs,
        rescan,
        apply,
        accept_tombstones,
        relink,
    );
    crate::not_yet(global, "pack update", "WP-32")
}
