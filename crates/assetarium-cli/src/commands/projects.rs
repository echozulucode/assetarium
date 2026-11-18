//! `projects` command. Owner: WP-32. Contract: implementation-plan §9, §18.8.
//! This file owns its own `Args`; `main.rs` only dispatches.
//!
//! The registry is machine-local (`projects.toml` beside `roots.toml`); `pack update` reports the
//! impact of a release on the `assets.lock` of every registered project.

use std::path::PathBuf;
use std::process::ExitCode;

use asset_catalog::update::impact::{self, ProjectsList};

use crate::{exit, support, Global};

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

fn show(global: &Global, list: &ProjectsList) {
    if global.json {
        support::print_json(list);
        return;
    }
    if list.projects.is_empty() {
        println!("no registered projects");
    }
    for p in &list.projects {
        let locked = p
            .locked
            .map_or_else(|| "no lock".to_owned(), |n| format!("{n} locked asset(s)"));
        let state = if p.exists { "ok" } else { "missing" };
        println!("{}  [{state}, {locked}]", p.path);
    }
}

pub fn run(global: &Global, args: Args) -> ExitCode {
    support::run(global, |cfg| {
        let list = match args.command {
            ProjectsCommand::Add { dir } => impact::add(cfg, &dir)?,
            ProjectsCommand::Remove { dir } => impact::remove(cfg, &dir)?,
            ProjectsCommand::List => impact::list(cfg)?,
        };
        show(global, &list);
        Ok(exit::OK)
    })
}
