//! `pack remove`, `pack edit`. Owner: WP-78 (lead). Contract: implementation-plan §19.27.1,
//! §19.27.2. This file owns its own `Args`; `main.rs` only dispatches.
//!
//! Removing a pack deletes nothing: the pack is hidden from viewing and indexing and its folder is
//! forgotten on this machine. `pack add` of the same pack ID brings it back.

use std::process::ExitCode;

use asset_catalog::packs::{self, EditPackRequest, RemovePackRequest};

use crate::support;
use crate::Global;

#[derive(clap::Args, Debug)]
pub struct RemoveArgs {
    /// Pack ID
    pub pack: String,
    /// Accepted for scripts; removing needs no confirmation (nothing is deleted)
    #[arg(long, hide = true)]
    pub yes: bool,
}

#[derive(clap::Args, Debug)]
pub struct EditArgs {
    /// Pack ID
    pub pack: String,
    /// Display title ("" clears it)
    #[arg(long)]
    pub title: Option<String>,
    /// Publisher ("" clears it)
    #[arg(long)]
    pub publisher: Option<String>,
    /// Homepage, http:// or https:// ("" clears it)
    #[arg(long)]
    pub homepage: Option<String>,
    /// Rule pack (grouping changes only with `pack regroup`)
    #[arg(long)]
    pub rules: Option<String>,
    /// Mark the pack as your own work: it needs no licence
    #[arg(long, conflicts_with = "not_own")]
    pub own: bool,
    /// The pack is not your own work
    #[arg(long)]
    pub not_own: bool,
}

pub fn run_remove(global: &Global, args: RemoveArgs) -> ExitCode {
    support::run(global, |cfg| {
        let clock = asset_catalog::ingest::clock_from_env();
        let r = packs::remove_pack(cfg, &RemovePackRequest { pack: args.pack }, clock.as_ref())?;
        if global.json {
            support::print_json(&r);
        } else {
            println!(
                "removed {} ({}, {} assets); no files were deleted. Add its folder again to bring it back.",
                r.pack, r.title, r.assets
            );
            for w in &r.warnings {
                eprintln!("warning: {w}");
            }
        }
        Ok(crate::exit::OK)
    })
}

pub fn run_edit(global: &Global, args: EditArgs) -> ExitCode {
    support::run(global, |cfg| {
        let own = match (args.own, args.not_own) {
            (true, _) => Some(true),
            (_, true) => Some(false),
            _ => None,
        };
        let r = packs::edit_pack(
            cfg,
            &EditPackRequest {
                pack: args.pack,
                title: args.title,
                publisher: args.publisher,
                homepage: args.homepage,
                rules: args.rules,
                own,
            },
        )?;
        if global.json {
            support::print_json(&r);
        } else {
            println!(
                "{} {}",
                r.pack,
                if r.changed { "updated" } else { "unchanged" }
            );
            for w in &r.warnings {
                eprintln!("warning: {w}");
            }
        }
        Ok(crate::exit::OK)
    })
}
