//! `doctor` command. Owner: WP-16. Contract: implementation-plan §9.
//! This file owns its own `Args`; `main.rs` only dispatches.
//! Shared helpers live in `crate::support` (lead-owned).

use std::process::ExitCode;

use asset_catalog::reader;

use crate::{support, Global};

#[derive(clap::Args, Debug)]
pub struct Args {}

pub fn run(global: &Global, _args: Args) -> ExitCode {
    support::run(global, |cfg| {
        let report = reader::doctor(cfg)?;
        if global.json {
            support::print_json(&report);
        } else {
            println!("catalog: {}", report.catalog);
            println!("index:   {}", report.index);
            println!("roots:   {}", report.roots);
            if report.packs.is_empty() {
                println!("packs:   none");
            }
            for p in &report.packs {
                println!(
                    "pack {}: release {}, {} assets, root {}{}{}",
                    p.pack,
                    p.release.as_deref().unwrap_or("-"),
                    p.assets,
                    p.root.as_deref().unwrap_or("(none)"),
                    if p.available { "" } else { " [unavailable]" },
                    if p.pending > 0 {
                        format!(", {} pending", p.pending)
                    } else {
                        String::new()
                    },
                );
            }
            if report.problems.is_empty() {
                println!("no problems");
            }
            for p in &report.problems {
                println!("problem {}: {}", p.code, p.detail);
            }
        }
        Ok(if report.is_clean() {
            crate::exit::OK
        } else {
            crate::exit::CHECK_FAILED
        })
    })
}
