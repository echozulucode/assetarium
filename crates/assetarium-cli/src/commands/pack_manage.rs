//! `pack remove`, `pack restore`, `pack edit`. Owner: WP-78 (lead). Contract: implementation-plan
//! §19.27.1, §19.27.2. This file owns its own `Args`; `main.rs` only dispatches.
//!
//! Removing a pack deletes nothing: the pack is hidden from viewing and indexing and its folder is
//! forgotten on this machine. Without `--yes`, `pack remove` prints what the removal affects and
//! changes nothing.

use std::process::ExitCode;

use asset_catalog::packs::{
    self, EditPackRequest, RemovePackReport, RemovePackRequest, RestorePackRequest,
};

use crate::support;
use crate::Global;

#[derive(clap::Args, Debug)]
pub struct RemoveArgs {
    /// Pack ID
    pub pack: String,
    /// Remove it (without --yes, only show what the removal affects)
    #[arg(long)]
    pub yes: bool,
}

#[derive(clap::Args, Debug)]
pub struct RestoreArgs {
    /// Pack ID
    pub pack: String,
    /// The pack's folder on this machine, checked like `pack locate`
    #[arg(long, value_name = "DIR")]
    pub root: Option<String>,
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
        let dry = packs::remove_pack(
            cfg,
            &RemovePackRequest {
                pack: args.pack.clone(),
                dry_run: true,
                confirm_projects: false,
            },
            clock.as_ref(),
        )?;
        let r = if args.yes {
            packs::remove_pack(
                cfg,
                &RemovePackRequest {
                    pack: args.pack,
                    dry_run: false,
                    confirm_projects: true,
                },
                clock.as_ref(),
            )?
        } else {
            dry
        };
        if global.json {
            support::print_json(&r);
        } else {
            print_remove(&r, args.yes);
        }
        Ok(crate::exit::OK)
    })
}

fn print_remove(r: &RemovePackReport, applied: bool) {
    println!(
        "pack {} ({}), release {}: {} assets",
        r.pack,
        r.title,
        asset_core::types::release_label(&r.release),
        r.assets
    );
    if let Some(root) = &r.root {
        println!("folder on this machine: {root} (forgotten on removal; nothing in it is touched)");
    }
    for p in &r.projects {
        println!("project {} locks {} of its assets", p.path, p.assets);
    }
    for x in &r.references {
        println!(
            "{} of pack {} names {} of its assets",
            x.file, x.pack, x.ids
        );
    }
    if applied && r.removed {
        println!("removed: hidden from search and the app; no file was deleted");
        println!("restore it with 'assetarium-cli pack restore {}'", r.pack);
    } else {
        println!("nothing changed; remove it with 'assetarium-cli pack remove {} --yes' (no file is deleted)", r.pack);
    }
    for w in &r.warnings {
        eprintln!("warning: {w}");
    }
}

pub fn run_restore(global: &Global, args: RestoreArgs) -> ExitCode {
    support::run(global, |cfg| {
        let r = packs::restore_pack(
            cfg,
            &RestorePackRequest {
                pack: args.pack,
                root: args.root,
            },
        )?;
        if global.json {
            support::print_json(&r);
        } else {
            match &r.root {
                Some(root) => println!("restored {} at {root}", r.pack),
                None => println!("restored {} (no folder on this machine)", r.pack),
            }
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
