//! `assetarium-cli`: commands and the MCP server. Contract: `docs/implementation-plan.md` §9, §18, §19.6.
//! Only the lead edits this file (implementation-plan §13): it declares and dispatches every
//! command; each command file owns its `Args` and behaviour.

mod commands;
mod mcp;
mod support;

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};

/// Exit codes (implementation-plan §9).
pub mod exit {
    pub const OK: u8 = 0;
    pub const ERROR: u8 = 1;
    pub const USAGE: u8 = 2;
    pub const NOTHING_FOUND: u8 = 3;
    pub const CHECK_FAILED: u8 = 4;
    pub const REFUSED: u8 = 5;
    /// Work saved, not finished (`--budget-secs` ran out): run the same command again (contract v4).
    pub const INCOMPLETE: u8 = 6;
}

/// Global flags, shared by every command.
#[derive(clap::Args, Debug)]
pub struct Global {
    /// Catalog repository folder (default: config.toml `catalog`)
    #[arg(long, global = true, env = "ASSETARIUM_CATALOG")]
    pub catalog: Option<PathBuf>,
    /// Index database (default: machine-local index.sqlite3)
    #[arg(long, global = true, env = "ASSETARIUM_INDEX")]
    pub index: Option<PathBuf>,
    /// Machine-local roots.toml
    #[arg(long, global = true, env = "ASSETARIUM_ROOTS")]
    pub roots: Option<PathBuf>,
    /// Print the JSON DTO the matching MCP tool returns
    #[arg(long, global = true)]
    pub json: bool,
    /// Quiet: no progress output on stderr
    #[arg(short, long, global = true)]
    pub quiet: bool,
}

#[derive(Parser, Debug)]
#[command(
    name = "assetarium-cli",
    version,
    about = "Assetarium: game asset catalog"
)]
struct Cli {
    #[command(flatten)]
    global: Global,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand, Debug)]
enum Command {
    /// Check catalog, index and roots
    Doctor(commands::doctor::Args),
    /// Pack operations
    #[command(subcommand)]
    Pack(PackCommand),
    /// List packs
    Packs(commands::packs::Args),
    /// Build or refresh the index from the catalog; drift check
    Scan(commands::scan::Args),
    /// Search assets (or files with --files)
    Search(commands::search::Args),
    /// Show one asset
    Show(commands::show::Args),
    /// Resolve an asset to files on this machine
    Resolve(commands::resolve::Args),
    /// Folder tree (Phase 2)
    Folders(commands::folders::Args),
    /// Tags (Phase 2)
    Tags(commands::tags::Args),
    /// Taxonomy (Phase 2)
    Taxonomy(commands::taxonomy::Args),
    /// Kits (Phase 2)
    Kits(commands::kits::Args),
    /// Related assets (Phase 2)
    Related(commands::related::Args),
    /// MCP server over stdio (Phase 2)
    Mcp(mcp::Args),
    /// Create assets.toml in a game project (Phase 2)
    Init(commands::init::Args),
    /// Add assets to the project and sync them (Phase 2)
    Import(commands::import::Args),
    /// Copy locked assets into the project; --check verifies (Phase 2)
    Sync(commands::sync::Args),
    /// Registered game projects for impact reports (Phase 3)
    Projects(commands::projects::Args),
    /// Analyze files of the current releases into the cache (Phase 4)
    Analyze(commands::analyze::Args),
    /// Warm the thumbnail cache (Phase 4)
    Thumbs(commands::thumbs::Args),
    /// Numbered contact sheet of assets (Phase 4)
    Preview(commands::preview::Args),
    /// Classify: rules, review queue, LLM batch (Phase 5)
    Classify(commands::classify::Args),
    /// Audit a classification run (Phase 5)
    Audit(commands::audit::Args),
    /// Edit overlay tags in tags.yaml (Phase 5)
    Tag(commands::tag::Args),
    /// Migrate data from older indexes (Phase 5)
    Migrate(commands::migrate::Args),
}

#[derive(Subcommand, Debug)]
enum PackCommand {
    /// First ingest of a pack
    Add(commands::pack_add::Args),
    /// Point this machine at a pack folder
    Locate(commands::pack_locate::Args),
    /// Stage or apply a pack update (Phase 3)
    Update(commands::pack_update::Args),
    /// Compare two releases (Phase 3)
    Diff(commands::pack_diff::Args),
    /// Regroup the current release under changed rules (Phase 3)
    Regroup(commands::pack_regroup::Args),
    /// Show, set or clear a pack's licence, or detect every pack's (contract v5 §19.24.3, §19.27.3)
    License(commands::pack_license::Args),
    /// Hide a pack from search and the app and forget its folder; deletes nothing (§19.27.1)
    Remove(commands::pack_manage::RemoveArgs),
    /// Bring back a removed pack (§19.27.1)
    Restore(commands::pack_manage::RestoreArgs),
    /// Change a pack's title, publisher, homepage, rules or own flag (§19.27.1)
    Edit(commands::pack_manage::EditArgs),
}

/// Placeholder for commands whose work package has not landed yet.
#[allow(dead_code)] // unused between phases; stubs of the next phase's commands call it
pub(crate) fn not_yet(global: &Global, name: &str, wp: &str) -> ExitCode {
    if !global.quiet {
        eprintln!("assetarium-cli {name}: not implemented yet ({wp})");
    }
    ExitCode::from(exit::ERROR)
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let g = &cli.global;
    match cli.command {
        Command::Doctor(a) => commands::doctor::run(g, a),
        Command::Pack(PackCommand::Add(a)) => commands::pack_add::run(g, a),
        Command::Pack(PackCommand::Locate(a)) => commands::pack_locate::run(g, a),
        Command::Pack(PackCommand::Update(a)) => commands::pack_update::run(g, a),
        Command::Pack(PackCommand::Diff(a)) => commands::pack_diff::run(g, a),
        Command::Pack(PackCommand::Regroup(a)) => commands::pack_regroup::run(g, a),
        Command::Pack(PackCommand::License(a)) => commands::pack_license::run(g, a),
        Command::Pack(PackCommand::Remove(a)) => commands::pack_manage::run_remove(g, a),
        Command::Pack(PackCommand::Restore(a)) => commands::pack_manage::run_restore(g, a),
        Command::Pack(PackCommand::Edit(a)) => commands::pack_manage::run_edit(g, a),
        Command::Packs(a) => commands::packs::run(g, a),
        Command::Scan(a) => commands::scan::run(g, a),
        Command::Search(a) => commands::search::run(g, a),
        Command::Show(a) => commands::show::run(g, a),
        Command::Resolve(a) => commands::resolve::run(g, a),
        Command::Folders(a) => commands::folders::run(g, a),
        Command::Tags(a) => commands::tags::run(g, a),
        Command::Taxonomy(a) => commands::taxonomy::run(g, a),
        Command::Kits(a) => commands::kits::run(g, a),
        Command::Related(a) => commands::related::run(g, a),
        Command::Mcp(a) => mcp::run(g, a),
        Command::Init(a) => commands::init::run(g, a),
        Command::Import(a) => commands::import::run(g, a),
        Command::Sync(a) => commands::sync::run(g, a),
        Command::Projects(a) => commands::projects::run(g, a),
        Command::Analyze(a) => commands::analyze::run(g, a),
        Command::Thumbs(a) => commands::thumbs::run(g, a),
        Command::Preview(a) => commands::preview::run(g, a),
        Command::Classify(a) => commands::classify::run(g, a),
        Command::Audit(a) => commands::audit::run(g, a),
        Command::Tag(a) => commands::tag::run(g, a),
        Command::Migrate(a) => commands::migrate::run(g, a),
    }
}
