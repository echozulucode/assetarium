//! `assetarium-bridge [--addr 127.0.0.1:1430] [--origin http://localhost:1420] [--allow-writes]`
//! plus the CLI's `--catalog/--index/--roots` env overrides. Owner: WP-61.

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use assetarium_app::bridge::{bind, BridgeOptions};
use assetarium_app::commands::{start_with, Hooks};
use assetarium_app::{AppEvent, EventSink, StartOptions};

const USAGE: &str = "\
assetarium-bridge: the Assetarium app's commands over HTTP on 127.0.0.1 (dev and QA only)

USAGE:
    assetarium-bridge [OPTIONS]

OPTIONS:
    --addr IP:PORT     listen address, loopback only      [default: 127.0.0.1:1430]
    --origin URL       the one page origin allowed (CORS) [default: http://localhost:1420]
    --allow-writes     serve set_catalog, update_settings, import_into_project, tag_assets
    --catalog DIR      catalog folder   (env ASSETARIUM_CATALOG, else config.toml)
    --index FILE       index.sqlite3    (env ASSETARIUM_INDEX)
    --roots FILE       roots.toml       (env ASSETARIUM_ROOTS)
    -h, --help         this text
";

struct Quiet;
impl EventSink for Quiet {
    fn emit(&self, _: &AppEvent) {}
}

fn main() -> ExitCode {
    let mut opts = BridgeOptions {
        addr: "127.0.0.1:1430".into(),
        allow_origin: "http://localhost:1420".into(),
        allow_writes: false,
    };
    let mut start = StartOptions::default();
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let mut value = |name: &str| match args.next() {
            Some(v) => Ok(v),
            None => Err(format!("{name} needs a value")),
        };
        let r = match a.as_str() {
            "-h" | "--help" => {
                print!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            "--addr" => value("--addr").map(|v| opts.addr = v),
            "--origin" => value("--origin").map(|v| opts.allow_origin = v),
            "--allow-writes" => {
                opts.allow_writes = true;
                Ok(())
            }
            "--catalog" => value("--catalog").map(|v| start.flags.catalog = Some(PathBuf::from(v))),
            "--index" => value("--index").map(|v| start.flags.index = Some(PathBuf::from(v))),
            "--roots" => value("--roots").map(|v| start.flags.roots = Some(PathBuf::from(v))),
            other => Err(format!("unknown argument `{other}`")),
        };
        if let Err(e) = r {
            eprintln!("error: {e}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    }

    let hooks = Hooks {
        platform: Some("bridge".into()),
        ..Hooks::default()
    };
    let core = match start_with(start, Arc::new(Quiet), hooks) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::from(1);
        }
    };
    let bridge = match bind(core.clone(), &opts) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::from(if e.kind == "io" { 1 } else { 2 });
        }
    };
    let state = assetarium_app::commands::get_app_state(&core);
    let catalog = match &state {
        Ok(s) => match &s.catalog {
            Some(c) => format!("catalog {} ({} assets)", c.path, c.assets),
            None => format!(
                "no catalog (setup mode{})",
                s.setup_problem
                    .as_deref()
                    .map(|p| format!(": {p}"))
                    .unwrap_or_default()
            ),
        },
        Err(e) => e.to_string(),
    };
    eprintln!(
        "assetarium-bridge listening on http://{} for origin {} ({}; writes {})",
        bridge.local_addr(),
        opts.allow_origin,
        catalog,
        if opts.allow_writes { "on" } else { "off" }
    );
    bridge.run();
    core.shutdown();
    ExitCode::SUCCESS
}
