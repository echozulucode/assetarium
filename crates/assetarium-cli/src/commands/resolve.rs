//! `resolve` command. Owner: WP-16. Contract: implementation-plan §9.
//! This file owns its own `Args`; `main.rs` only dispatches.

use std::process::ExitCode;

use asset_catalog::reader::CatalogReader;

use super::doctor::support;
use crate::Global;

#[derive(clap::Args, Debug)]
pub struct Args {
    /// Asset ID or handle
    pub id: String,
    /// Representation format (default: gltf, glb, fbx, obj, then the first)
    #[arg(long)]
    pub format: Option<String>,
    /// Hash each file against the catalog (exit 4 when a file is missing or differs)
    #[arg(long)]
    pub verify: bool,
}

pub fn run(global: &Global, args: Args) -> ExitCode {
    support::run(global, |cfg| {
        let reader = CatalogReader::open(cfg)?;
        let r = reader.resolve_files(&args.id, args.format.as_deref(), args.verify)?;
        if global.json {
            support::print_json(&r);
        } else {
            println!("{}  {}  {}", r.handle, r.id, r.format);
            for f in &r.files {
                let state = match (f.exists, f.hash_ok) {
                    (false, _) => "missing",
                    (true, Some(false)) => "HASH MISMATCH",
                    (true, Some(true)) => "ok",
                    (true, None) => "exists",
                };
                println!("{:<14} {:<13} {}", f.role, state, f.abs);
            }
        }
        let bad = args.verify
            && r.files
                .iter()
                .any(|f| !f.exists || f.hash_ok == Some(false));
        Ok(if bad {
            crate::exit::CHECK_FAILED
        } else {
            crate::exit::OK
        })
    })
}
