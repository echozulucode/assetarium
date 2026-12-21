//! `packs` command. Owner: WP-16. Contract: implementation-plan §9.
//! This file owns its own `Args`; `main.rs` only dispatches.

use std::process::ExitCode;

use asset_catalog::dto::PacksResponse;
use asset_catalog::reader::CatalogReader;

use crate::support;
use crate::Global;

#[derive(clap::Args, Debug)]
pub struct Args {}

pub fn run(global: &Global, _args: Args) -> ExitCode {
    support::run(global, |cfg| {
        let reader = CatalogReader::open(cfg)?;
        let packs = reader.packs()?;
        if global.json {
            support::print_json(&PacksResponse { packs });
        } else if packs.is_empty() {
            println!("no packs; add one with `pack add`");
        } else {
            for p in &packs {
                let license = match (&p.license, p.own) {
                    (Some(l), _) if p.license_detected.is_some() => format!("{l} (detected)"),
                    (Some(l), _) => l.clone(),
                    (None, true) => "own pack".to_owned(),
                    (None, false) => "-".to_owned(),
                };
                println!(
                    "{}  {}  release {}  {} assets  license {}  {}",
                    p.pack,
                    p.title,
                    asset_core::types::release_label(&p.release),
                    p.assets,
                    license,
                    if p.available {
                        "available"
                    } else {
                        "not on this machine"
                    },
                );
            }
        }
        Ok(crate::exit::OK)
    })
}
