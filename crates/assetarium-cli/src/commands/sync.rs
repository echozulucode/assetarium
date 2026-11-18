//! `sync` command. Owner: WP-22. Contract: implementation-plan §9, §11.
//! This file owns its own `Args`; `main.rs` only dispatches.
//!
//! `sync [--update [ID…]] [--dry-run]` copies the locked assets into the project (reading only
//! `roots.toml` and the pack folders when the lock is current). `sync --check [--files]` needs
//! neither the catalog nor the packs: it compares `assets.toml`, `assets.lock` and the managed
//! `.gitignore` block (exit 4 on a difference); when `git` is on PATH and the project is in a work
//! tree it also asks git whether every locked file is ignored and untracked. Stdout: `SyncResult` / `SyncCheck` with `--json`.

use std::path::PathBuf;
use std::process::ExitCode;

use asset_catalog::project::sync::{self, LazySource, SyncOptions};

use crate::commands::import::finish;
use crate::support;
use crate::Global;

#[derive(clap::Args, Debug)]
pub struct Args {
    /// Re-resolve through the catalog and rewrite the lock (optionally only these IDs or handles)
    #[arg(long, num_args = 0.., value_name = "ID", conflicts_with = "check")]
    pub update: Option<Vec<String>>,
    /// Report what would change; write nothing
    #[arg(long, conflicts_with = "check")]
    pub dry_run: bool,
    /// Offline consistency check of assets.toml, assets.lock and .gitignore (exit 4 on failure)
    #[arg(long)]
    pub check: bool,
    /// With --check: also verify the hash of every locked file in the project
    #[arg(long, requires = "check")]
    pub files: bool,
    /// Project folder (default: the nearest folder above here with an assets.toml)
    #[arg(long, value_name = "DIR")]
    pub project: Option<PathBuf>,
    /// Replace files that exist with other content
    #[arg(long, conflicts_with = "check")]
    pub overwrite: bool,
}

fn run_check(global: &Global, args: &Args) -> ExitCode {
    // No Config: the check must work on a machine without the catalog or the packs.
    support::init_stderr_logging(global);
    let res = std::env::current_dir()
        .map_err(Into::into)
        .and_then(|here| sync::find_project_root(args.project.as_deref(), &here))
        .and_then(|root| sync::check(&root, args.files));
    match res {
        Ok(c) => {
            if global.json {
                support::print_json(&c);
            } else if c.ok {
                println!("ok");
            } else {
                for s in &c.unlocked {
                    println!("unlocked  {s} (in assets.toml, not in assets.lock; run `sync`)");
                }
                for s in &c.stale {
                    println!("stale     {}: {}", s.selector, s.reason);
                }
                for d in &c.missing {
                    println!("missing   {d}");
                }
                for d in &c.modified {
                    println!("modified  {d}");
                }
                if c.gitignore != "ok" {
                    println!("gitignore {} (run `sync`)", c.gitignore);
                }
                for d in &c.not_ignored {
                    println!("not ignored  {d} (git does not ignore it; check .gitignore rules after the managed block)");
                }
                for d in &c.tracked {
                    println!("tracked   {d} (git tracks it; run `git rm --cached`)");
                }
            }
            ExitCode::from(if c.ok {
                crate::exit::OK
            } else {
                crate::exit::CHECK_FAILED
            })
        }
        Err(e) => support::fail(&e),
    }
}

pub fn run(global: &Global, args: Args) -> ExitCode {
    if args.check {
        return run_check(global, &args);
    }
    support::run(global, |cfg| {
        let here = std::env::current_dir()?;
        let root = sync::find_project_root(args.project.as_deref(), &here)?;
        let source = LazySource::new(cfg)?;
        let opts = SyncOptions {
            project: root,
            update: args.update.clone(),
            dry_run: args.dry_run,
            overwrite: args.overwrite,
        };
        finish(global, sync::sync(&source, &opts))
    })
}
