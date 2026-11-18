//! `migrate asset-index` command. Owner: WP-53. Contract: §19.4.7. Dry run unless `--apply`.

use std::path::PathBuf;
use std::process::ExitCode;

use asset_catalog::migrate::{asset_index, MigrateRequest};

use crate::{exit, support, Global};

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
    let Sub::AssetIndex {
        dir,
        pack,
        collection,
        apply,
        replace,
    } = args.command;
    support::run(global, |cfg| {
        let r = asset_index(
            cfg,
            &MigrateRequest {
                dir,
                pack,
                collection,
                apply,
                replace,
            },
        )?;
        if global.json {
            support::print_json(&r);
        } else {
            for k in &r.kits {
                println!(
                    "kit {}: {} members ({} tiles), {} unmatched  [{}]",
                    k.kit,
                    k.members,
                    k.tiles,
                    k.unmatched.len(),
                    k.source
                );
                for u in &k.unmatched {
                    println!("  unmatched {u}");
                }
            }
            for f in &r.skipped_files {
                println!("skipped {f}");
            }
            println!(
                "{}",
                if r.written {
                    "kits.yaml written"
                } else if apply {
                    "nothing to write"
                } else {
                    "dry run: nothing written (use --apply)"
                }
            );
        }
        Ok(exit::OK)
    })
}
