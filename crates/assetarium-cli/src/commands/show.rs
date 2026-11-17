//! `show` command. Owner: WP-16. Contract: implementation-plan §9.
//! This file owns its own `Args`; `main.rs` only dispatches.

use std::process::ExitCode;

use asset_catalog::reader::CatalogReader;

use super::doctor::support;
use crate::Global;

#[derive(clap::Args, Debug)]
pub struct Args {
    /// Asset ID (ast_xxxxxxxx) or handle (pack/alias/name; an old handle redirects)
    pub id: String,
    /// List every file (text output; `--json` always has them)
    #[arg(long)]
    pub files: bool,
}

pub fn run(global: &Global, args: Args) -> ExitCode {
    support::run(global, |cfg| {
        let reader = CatalogReader::open(cfg)?;
        let d = reader.asset(&args.id)?;
        if global.json {
            support::print_json(&d);
        } else {
            println!("{}  {}", d.handle, d.id);
            if let Some(old) = &d.redirected_from {
                println!("  (redirected from old handle {old})");
            }
            println!(
                "  {} / {}{}  pack {}{}  {}",
                d.media,
                d.kind,
                d.category
                    .as_deref()
                    .map(|c| format!(" / {c}"))
                    .unwrap_or_default(),
                d.pack,
                d.subpack
                    .as_deref()
                    .map(|s| format!(" ({s})"))
                    .unwrap_or_default(),
                d.status
            );
            println!(
                "  first seen {}, last seen {}{}",
                d.first_seen,
                d.last_seen,
                d.changed_in
                    .as_deref()
                    .map(|c| format!(", changed in {c}"))
                    .unwrap_or_default()
            );
            if let Some(l) = &d.license {
                println!("  license {l}");
            }
            println!(
                "  formats: {}",
                d.reps
                    .iter()
                    .map(|r| r.format.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            );
            if !d.tags.is_empty() {
                println!(
                    "  tags: {}",
                    d.tags
                        .iter()
                        .map(|t| t.tag.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                );
            }
            if args.files {
                for r in &d.reps {
                    println!("  {}  {}", r.format, r.path);
                }
                for (fmt, list) in &d.companions {
                    for c in list {
                        println!("  {fmt} companion ({})  {}", c.via, c.path);
                    }
                }
            }
        }
        Ok(crate::exit::OK)
    })
}
