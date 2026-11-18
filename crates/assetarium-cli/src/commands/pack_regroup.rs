//! `pack regroup` command. Owner: WP-32. Contract: implementation-plan §5.7, §9, §18.
//! This file owns its own `Args`; `main.rs` only dispatches.
//!
//! Without `--apply`: stage the current release regrouped under the current rule pack (exit 0
//! with the report). With `--apply REPORT`: as `pack update --apply`.

use std::path::PathBuf;
use std::process::ExitCode;

use asset_catalog::ingest::{clock_from_env, minter_from_env};
use asset_catalog::reader::map_core;
use asset_catalog::update::apply::{self, ApplyRequest};
use asset_catalog::update::report::ReportKind;
use asset_catalog::update::stage::{self, StageEnv};
use asset_core::types::PackId;

use crate::commands::pack_update::parse_slugs;
use crate::{exit, support, Global};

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
    support::run(global, |cfg| {
        let pack: PackId = pack.parse().map_err(map_core)?;
        if let Some(report) = apply {
            let req = ApplyRequest {
                pack,
                report,
                accept_tombstones: parse_slugs(&accept_tombstones)?,
                relink: false,
                kind: ReportKind::Regroup,
            };
            let r = apply::apply(cfg, &req)?;
            if global.json {
                support::print_json(&r);
            } else {
                if r.applied {
                    println!(
                        "applied regroup of {} release {} (seq {}); ledger {}",
                        r.pack, r.release, r.seq, r.ledger
                    );
                } else {
                    println!(
                        "nothing to apply: {} release {} is already committed unchanged",
                        r.pack, r.release
                    );
                }
                for w in &r.warnings {
                    eprintln!("warning: {w}");
                }
            }
            return Ok(exit::OK);
        }
        let clock = clock_from_env();
        let mut minter = minter_from_env()?;
        let staged = stage::stage_regroup(
            cfg,
            &pack,
            allow_missing_refs,
            StageEnv {
                clock: clock.as_ref(),
                minter: &mut minter,
            },
        )?;
        if global.json {
            support::print_json(&staged.report);
        } else {
            print!("{}", staged.report.render_text());
            println!("staged in {}", staged.dir.display());
            println!(
                "apply with: {}",
                crate::commands::pack_update::apply_hint("regroup", &staged)
            );
        }
        Ok(exit::OK)
    })
}
