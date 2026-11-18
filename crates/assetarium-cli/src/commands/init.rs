//! `init` command. Owner: WP-22. Contract: implementation-plan §9, §11.
//! This file owns its own `Args`; `main.rs` only dispatches.
//!
//! Creates `assets.toml` in the project folder (the current folder, or `--project DIR`). It
//! never overwrites an existing file (exit 5). Stdout: `{"file":"assets.toml"}` with `--json`.

use std::path::PathBuf;
use std::process::ExitCode;

use asset_catalog::project::toml as project_toml;
use asset_catalog::CatalogError;

use crate::support;
use crate::Global;

#[derive(clap::Args, Debug)]
pub struct Args {
    /// Game engine conventions to use
    #[arg(long, default_value = "godot4", value_parser = ["godot4"])]
    pub engine: String,
    /// Project folder (default: the current folder)
    #[arg(long, value_name = "DIR")]
    pub project: Option<PathBuf>,
}

fn init(args: &Args) -> Result<(), CatalogError> {
    let dir = match &args.project {
        Some(p) => p.clone(),
        None => std::env::current_dir()?,
    };
    let dir = dir.canonicalize().map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => {
            CatalogError::NotFound(format!("project folder {} does not exist", dir.display()))
        }
        _ => CatalogError::Io(e),
    })?;
    project_toml::create(&dir.join(project_toml::FILE), &args.engine)
}

pub fn run(global: &Global, args: Args) -> ExitCode {
    support::init_stderr_logging(global);
    match init(&args) {
        Ok(()) => {
            if global.json {
                support::print_json(&serde_json::json!({ "file": project_toml::FILE }));
            } else {
                println!("created {}", project_toml::FILE);
            }
            ExitCode::from(crate::exit::OK)
        }
        Err(e) => support::fail(&e),
    }
}
