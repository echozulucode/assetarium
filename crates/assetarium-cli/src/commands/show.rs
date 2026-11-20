//! `show` command. Owner: WP-16, WP-71S (rig). Contract: implementation-plan §9, §19.24.2.
//! This file owns its own `Args`; `main.rs` only dispatches.

use std::process::ExitCode;

use asset_catalog::reader::CatalogReader;

use crate::support;
use crate::Global;

#[derive(clap::Args, Debug)]
pub struct Args {
    /// Asset ID (ast_xxxxxxxx) or handle (pack/alias/name; an old handle redirects)
    pub id: String,
    /// List every file (text output; `--json` always has them)
    #[arg(long)]
    pub files: bool,
    /// Add the cached analysis (triangles, rig, clips, image size, tile grid, duration)
    #[arg(long)]
    pub analysis: bool,
}

pub fn run(global: &Global, args: Args) -> ExitCode {
    support::run(global, |cfg| {
        let reader = CatalogReader::open(cfg)?;
        let mut d = reader.asset(&args.id)?;
        // contract v5 §19.24.2: the rig and its matches, as MCP get_asset
        d.rig = reader.asset_rig(&d.id)?;
        if args.analysis {
            d.analysis = Some(asset_catalog::analysis::asset_analysis(&reader, &d.id)?);
        }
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
            if let Some(rig) = &d.rig {
                println!("  {}", crate::mcp::read_tools::rig_line(rig));
            }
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
            if let Some(a) = &d.analysis {
                for r in &a.reps {
                    let mut line = format!("  analysis {} {}", r.format, r.status);
                    if let Some(why) = &r.reason {
                        line.push_str(&format!(" ({why})"));
                    }
                    if let Some(index) = r.facts.get("index").and_then(|i| i.as_object()) {
                        for (k, v) in index {
                            if !v.is_null() {
                                line.push_str(&format!("  {k}={v}"));
                            }
                        }
                    }
                    println!("{line}");
                }
                if a.truncated {
                    println!("  (long lists in the analysis are cut)");
                }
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
