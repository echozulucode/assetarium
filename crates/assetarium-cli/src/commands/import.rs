//! `import` command. Owner: WP-22. Contract: implementation-plan §9, §10, §11.
//! This file owns its own `Args`; `main.rs` only dispatches.
//!
//! `import <ID|HANDLE>… [--format F] [--dest DIR]`: adds the assets to `assets.toml`, copies
//! them (with companions) into the project, writes the managed `.gitignore` block and rewrites
//! `assets.lock`. Stdout: `SyncResult` with `--json`. Exit 3 when nothing could be imported.

use std::path::PathBuf;
use std::process::ExitCode;

use asset_catalog::project::sync::{
    self, import_local, ImportItem, ImportRequest, LazySource, SyncError, SyncResult,
};
use asset_catalog::CatalogError;

use crate::support;
use crate::Global;

#[derive(clap::Args, Debug)]
pub struct Args {
    /// Asset IDs or handles
    #[arg(required = true, value_name = "ID|HANDLE")]
    pub ids: Vec<String>,
    /// Representation format (default: gltf, glb, fbx, obj, then the first)
    #[arg(long)]
    pub format: Option<String>,
    /// Project-relative folder for the representation and its companions (default: mirror the pack under vendor_dir)
    #[arg(long, value_name = "DIR")]
    pub dest: Option<String>,
    /// Project folder (default: the nearest folder above here with an assets.toml)
    #[arg(long, value_name = "DIR")]
    pub project: Option<PathBuf>,
    /// Replace files that exist with other content
    #[arg(long)]
    pub overwrite: bool,
}

/// Human-readable result lines (stdout), shared with `sync`.
pub fn print_human(r: &SyncResult) {
    for w in &r.written {
        println!("wrote    {}", w.dest);
    }
    for k in &r.removed {
        println!("removed  {k}");
    }
    for k in &r.kept {
        println!("kept     {} ({})", k.dest, k.reason);
    }
    for s in &r.skipped {
        println!("skipped  {}: {}", s.id, s.reason);
    }
    if r.lock_updated {
        println!("assets.lock updated");
    }
}

/// Print the result; the exit code for a `SyncError` that is not an error value.
pub fn finish(global: &Global, r: Result<SyncResult, SyncError>) -> Result<u8, CatalogError> {
    match r {
        Ok(r) => {
            if global.json {
                support::print_json(&r);
            } else {
                print_human(&r);
                for w in &r.warnings {
                    eprintln!("warning: {w}");
                }
            }
            Ok(crate::exit::OK)
        }
        Err(SyncError::OutOfDate(m)) => {
            eprintln!("error: {m}");
            Ok(crate::exit::CHECK_FAILED)
        }
        Err(SyncError::Catalog(e)) => Err(e),
    }
}

pub fn run(global: &Global, args: Args) -> ExitCode {
    support::run(global, |cfg| {
        let here = std::env::current_dir()?;
        let root = sync::find_project_root(args.project.as_deref(), &here)?;
        let project = root
            .to_str()
            .ok_or_else(|| CatalogError::Invalid("the project path is not valid UTF-8".into()))?
            .to_owned();
        let req = ImportRequest {
            project,
            assets: args
                .ids
                .iter()
                .map(|id| ImportItem {
                    id: id.clone(),
                    format: args.format.clone(),
                    dest: args.dest.clone(),
                })
                .collect(),
            overwrite: args.overwrite,
        };
        let source = LazySource::new(cfg)?;
        let r = import_local(&source, &req);
        // Nothing imported because every asset was skipped: "nothing found".
        let nothing =
            matches!(&r, Ok(x) if x.written.is_empty() && !x.skipped.is_empty() && !x.lock_updated);
        let code = finish(global, r)?;
        Ok(if code == crate::exit::OK && nothing {
            crate::exit::NOTHING_FOUND
        } else {
            code
        })
    })
}
