//! `kits` command. Owner: WP-21. Contract: implementation-plan §9, §10 (`list_kits`).
//! This file owns its own `Args`; `main.rs` only dispatches.

use std::process::ExitCode;

use asset_catalog::reader::CatalogReader;

use crate::support;
use crate::Global;

#[derive(clap::Args, Debug)]
pub struct Args {
    /// Only this pack's kits
    #[arg(short = 'p', long = "pack")]
    pub pack: Option<String>,
}

pub fn run(global: &Global, args: Args) -> ExitCode {
    support::run(global, |cfg| {
        let reader = CatalogReader::open(cfg)?;
        let r = reader.kits(args.pack.as_deref())?;
        if global.json {
            support::print_json(&r);
        } else {
            for k in &r.kits {
                println!(
                    "{}/{}  {}  {} members",
                    k.pack,
                    k.kit,
                    k.title.as_deref().unwrap_or("-"),
                    k.members
                );
            }
            for w in &r.warnings {
                eprintln!("warning: {w}");
            }
            if r.truncated {
                println!("{} of {} kits shown", r.kits.len(), r.total);
            }
        }
        Ok(if r.total == 0 {
            crate::exit::NOTHING_FOUND
        } else {
            crate::exit::OK
        })
    })
}
