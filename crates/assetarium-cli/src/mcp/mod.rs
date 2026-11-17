//! MCP server over stdio (rmcp). Owner: WP-21 (mod, read_tools), WP-22 (write_tools). Contract: implementation-plan §10.
//! Only the lead adds or removes submodules here.

pub mod read_tools;
pub mod write_tools;

use std::process::ExitCode;

use crate::Global;

#[derive(clap::Args, Debug)]
pub struct Args {}

pub fn run(global: &Global, _args: Args) -> ExitCode {
    crate::not_yet(global, "mcp", "WP-21")
}
