//! Helpers shared by the Phase 1 commands. Rules: stdout carries results only (JSON with `--json`), logs and errors go to stderr, results are small.
//! Moved out of commands/doctor.rs at Phase 1 integration; surface-engineer-owned from WP-18s.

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

/// Exit code of an error (§9): 3 nothing found, 5 refused, 2 usage (the caller's own flags and
/// arguments only; corrupt catalog data arrives as `CatalogError::Core` via `map_data`), otherwise 1.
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

#[cfg(test)]
mod tests {
    use super::*;
    use asset_catalog::reader::{map_core, map_data};

    /// L9: a malformed catalog or machine-local data file is an error (1); only the caller's own
    /// flags and arguments are usage errors (2).
    #[test]
    fn corrupt_data_exits_1_and_bad_input_exits_2() {
        let bad = || CoreError::Invalid("ledger header counts do not match".into());
        assert_eq!(exit_code(&map_data(bad())), exit::ERROR);
        assert_eq!(exit_code(&map_core(bad())), exit::USAGE);
        // Everything else maps as before.
        assert_eq!(
            exit_code(&map_data(CoreError::Query("q".into()))),
            exit::USAGE
        );
        assert_eq!(
            exit_code(&map_data(CoreError::Other("x".into()))),
            exit::ERROR
        );
    }
}
