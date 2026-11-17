//! `scan` command. Owner: WP-16. Contract: implementation-plan §9.
//! This file owns its own `Args`; `main.rs` only dispatches.

use std::process::ExitCode;

use asset_catalog::reader::{self, ScanRequest};

use super::doctor::support;
use crate::Global;

#[derive(clap::Args, Debug)]
pub struct Args {
    /// Packs to check (default: all)
    pub packs: Vec<String>,
    /// Rebuild the index from the catalog instead of syncing it
    #[arg(long)]
    pub rebuild: bool,
    /// Rehash every file against the manifest (default: stat only)
    #[arg(long)]
    pub verify: bool,
}

pub fn run(global: &Global, args: Args) -> ExitCode {
    support::run(global, |cfg| {
        let report = reader::scan(
            cfg,
            &ScanRequest {
                packs: args.packs,
                rebuild: args.rebuild,
                verify: args.verify,
            },
        )?;
        if global.json {
            support::print_json(&report);
        } else {
            println!(
                "index generation {}{}",
                report.generation,
                if report.rebuilt { " (rebuilt)" } else { "" }
            );
            for p in &report.packs {
                match &p.drift {
                    None => println!("{}: {} files, folder not on this machine", p.pack, p.files),
                    Some(d) => {
                        println!(
                            "{}: {} files, {} missing, {} changed, {} extra ({} check)",
                            p.pack,
                            p.files,
                            d.missing,
                            d.changed,
                            d.extra,
                            p.checked.as_deref().unwrap_or("stat")
                        );
                        for (label, list) in [
                            ("missing", &d.examples.missing),
                            ("changed", &d.examples.changed),
                            ("extra", &d.examples.extra),
                        ] {
                            for path in list {
                                println!("  {label}: {path}");
                            }
                        }
                    }
                }
            }
        }
        Ok(if report.has_drift() {
            crate::exit::CHECK_FAILED
        } else {
            crate::exit::OK
        })
    })
}
