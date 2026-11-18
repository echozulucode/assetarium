//! `projects` command. Owner: WP-32. Contract: implementation-plan §9, §18.8.
//! This file owns its own `Args`; `main.rs` only dispatches.
//!
//! The registry is machine-local (`projects.toml` beside `roots.toml`); `pack update` reports the
//! impact of a release on the `assets.lock` of every registered project.

use std::path::PathBuf;
use std::process::ExitCode;

use crate::Global;

#[derive(clap::Args, Debug)]
pub struct Args {
    #[command(subcommand)]
    pub command: ProjectsCommand,
}

#[derive(clap::Subcommand, Debug)]
pub enum ProjectsCommand {
    /// Register a game project folder (it must contain assets.toml)
    Add {
        /// Project folder
        dir: PathBuf,
    },
    /// List registered projects
    List,
    /// Unregister a project folder
    Remove {
        /// Project folder, as registered
        dir: PathBuf,
    },
}

pub fn run(global: &Global, args: Args) -> ExitCode {
    match args.command {
        ProjectsCommand::Add { dir } | ProjectsCommand::Remove { dir } => {
            let _ = dir;
        }
        ProjectsCommand::List => {}
    }
    crate::not_yet(global, "projects", "WP-32")
}
