//! Helpers shared by the Phase 1 commands. Rules: stdout carries results only (JSON with `--json`), logs and errors go to stderr, results are small.
//! Moved out of commands/doctor.rs at Phase 1 integration; surface-engineer-owned from WP-18s.

use std::io::Write;
use std::process::ExitCode;
use std::sync::Mutex;

use asset_catalog::config::{Config, Flags};
use asset_catalog::CatalogError;
use asset_core::CoreError;
use serde::Serialize;
use tracing_subscriber::{fmt, prelude::*, EnvFilter};

use crate::{exit, Global};

static LOG_GUARD: Mutex<Option<tracing_appender::non_blocking::WorkerGuard>> = Mutex::new(None);

/// Flush and stop the log file writer (call before the process exits).
pub fn shutdown_logging() {
    if let Ok(mut g) = LOG_GUARD.lock() {
        g.take();
    }
}

/// The HTTP client logs request headers (the API key among them) at `trace`. Whenever a filter
/// could ask for that level, `ureq` and `ureq_proto` are held to `debug`, which logs no key
/// (WP-55 L1).
fn capped(filter: EnvFilter, text: &str) -> EnvFilter {
    if !text.to_ascii_lowercase().contains("trace") {
        return filter;
    }
    ["ureq=debug", "ureq_proto=debug"]
        .iter()
        .filter_map(|d| d.parse().ok())
        .fold(filter, EnvFilter::add_directive)
}

/// Logging (issue 11). stderr always: `ASSETARIUM_LOG` is the filter (default `warn`; `-q` means
/// `error`). With `to_file` (the MCP server) also a daily rolling file `assetarium-cli.<date>.log`
/// in the machine-local `logs/` folder (7 files kept), default level `info`. Never stdout: in
/// `mcp` mode stdout carries JSON-RPC only. A log folder that cannot be created is not an error.
pub fn init_logging(global: &Global, cfg: &Config, to_file: bool) {
    let default = if global.quiet { "error" } else { "warn" };
    let directive = cfg.log_filter.as_deref();
    let filter = |fallback: &str| {
        let text = directive.unwrap_or(fallback);
        capped(
            EnvFilter::try_new(text).unwrap_or_else(|_| EnvFilter::new(fallback)),
            text,
        )
    };
    let stderr = fmt::layer()
        .with_writer(std::io::stderr)
        .with_ansi(false)
        .with_target(false)
        .with_filter(filter(default));
    let file = to_file
        .then(|| {
            std::fs::create_dir_all(&cfg.log_dir).ok()?;
            let appender = tracing_appender::rolling::Builder::new()
                .rotation(tracing_appender::rolling::Rotation::DAILY)
                .filename_prefix("assetarium-cli")
                .filename_suffix("log")
                .max_log_files(7)
                .build(&cfg.log_dir)
                .ok()?;
            let (writer, guard) = tracing_appender::non_blocking(appender);
            if let Ok(mut g) = LOG_GUARD.lock() {
                *g = Some(guard);
            }
            Some(
                fmt::layer()
                    .with_writer(writer)
                    .with_ansi(false)
                    .with_filter(filter("info")),
            )
        })
        .flatten();
    let _ = tracing_subscriber::registry()
        .with(stderr)
        .with(file)
        .try_init();
}

/// Stderr-only logging for commands that run without a resolved configuration (`init`,
/// `sync --check` on a machine with no catalog). `ASSETARIUM_LOG` is the filter.
pub fn init_stderr_logging(global: &Global) {
    let default = if global.quiet { "error" } else { "warn" };
    let directive = std::env::var("ASSETARIUM_LOG").ok();
    let text = directive.as_deref().unwrap_or(default);
    let filter = capped(
        EnvFilter::try_new(text).unwrap_or_else(|_| EnvFilter::new(default)),
        text,
    );
    let _ = tracing_subscriber::registry()
        .with(
            fmt::layer()
                .with_writer(std::io::stderr)
                .with_ansi(false)
                .with_target(false)
                .with_filter(filter),
        )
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
    init_logging(global, &cfg, false);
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
