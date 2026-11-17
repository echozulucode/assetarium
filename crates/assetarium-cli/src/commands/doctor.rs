//! `doctor` command. Owner: WP-16. Contract: implementation-plan §9.
//! This file owns its own `Args`; `main.rs` only dispatches.
//!
//! It also holds [`support`], the small helpers every Phase 1 command shares (configuration,
//! logging to stderr, JSON on stdout, exit codes). `commands/mod.rs` is the lead's, so the shared
//! code lives in the first command file rather than in a module of its own.

use std::process::ExitCode;

use asset_catalog::reader;

use crate::Global;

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

/// Helpers shared by the Phase 1 commands. Rules: stdout carries results only (JSON with `--json`),
/// logs and errors go to stderr, results are small.
pub(crate) mod support {
    use std::io::Write;
    use std::process::ExitCode;

    use asset_catalog::config::{Config, Flags};
    use asset_catalog::CatalogError;
    use asset_core::CoreError;
    use serde::Serialize;

    use crate::{exit, Global};

    /// Logging to stderr: `ASSETARIUM_LOG` is the filter (default `warn`; `-q` means `error`).
    pub fn init_logging(global: &Global, cfg_filter: Option<&str>) {
        let default = if global.quiet { "error" } else { "warn" };
        let filter = tracing_subscriber::EnvFilter::try_new(cfg_filter.unwrap_or(default))
            .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new(default));
        let _ = tracing_subscriber::fmt()
            .with_env_filter(filter)
            .with_writer(std::io::stderr)
            .with_ansi(false)
            .try_init();
    }

    pub fn flags(global: &Global) -> Flags {
        Flags {
            catalog: global.catalog.clone(),
            index: global.index.clone(),
            roots: global.roots.clone(),
        }
    }

    /// Exit code of an error (§9): 3 nothing found, 5 refused, 2 usage, otherwise 1.
    pub fn exit_code(e: &CatalogError) -> u8 {
        match e {
            CatalogError::NotFound(_) => exit::NOTHING_FOUND,
            CatalogError::Denied(_) | CatalogError::Conflict(_) | CatalogError::StaleCursor => {
                exit::REFUSED
            }
            CatalogError::Invalid(_) => exit::USAGE,
            CatalogError::Core(CoreError::Guard(_)) => exit::REFUSED,
            _ => exit::ERROR,
        }
    }

    /// One JSON document and a newline on stdout. A closed pipe is not an error.
    pub fn print_json<T: Serialize>(v: &T) {
        let s = serde_json::to_string(v).unwrap_or_else(|e| format!("{{\"error\":\"{e}\"}}"));
        let mut out = std::io::stdout().lock();
        let _ = writeln!(out, "{s}");
    }

    /// Resolve the configuration, run `f`, and turn its result into the process exit code. Errors
    /// print `error: ...` on stderr and nothing on stdout.
    pub fn run(global: &Global, f: impl FnOnce(&Config) -> Result<u8, CatalogError>) -> ExitCode {
        let cfg = match Config::resolve(&flags(global)) {
            Ok(c) => c,
            Err(e) => return fail(&e),
        };
        init_logging(global, cfg.log_filter.as_deref());
        match f(&cfg) {
            Ok(code) => ExitCode::from(code),
            Err(e) => fail(&e),
        }
    }

    pub fn fail(e: &CatalogError) -> ExitCode {
        eprintln!("error: {e}");
        ExitCode::from(exit_code(e))
    }
}
