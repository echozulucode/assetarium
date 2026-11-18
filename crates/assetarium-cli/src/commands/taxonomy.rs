//! `taxonomy` command. Owner: WP-21. Contract: implementation-plan §9, §10 (`list_taxonomy`).
//! This file owns its own `Args`; `main.rs` only dispatches.

use std::process::ExitCode;

use asset_catalog::reader::CatalogReader;

use crate::support;
use crate::Global;

#[derive(clap::Args, Debug)]
pub struct Args {
    /// Only this facet (theme, style, colour, ...); kinds and categories are left out
    #[arg(long)]
    pub facet: Option<String>,
}

pub fn run(global: &Global, args: Args) -> ExitCode {
    support::run(global, |cfg| {
        let reader = CatalogReader::open(cfg)?;
        let t = reader.taxonomy(args.facet.as_deref())?;
        if global.json {
            support::print_json(&t);
        } else {
            println!(
                "taxonomy {}{}",
                t.version,
                if t.built_in { " (built in)" } else { "" }
            );
            for k in &t.kinds {
                println!(
                    "kind {}  {}  {} ({} with children){}",
                    k.name,
                    k.media,
                    k.count,
                    k.total,
                    if k.unlisted { "  not in taxonomy" } else { "" }
                );
            }
            for c in &t.categories {
                println!(
                    "category {}  [{}]  {}{}",
                    c.name,
                    c.kinds.join(","),
                    c.count,
                    if c.unlisted { "  not in taxonomy" } else { "" }
                );
            }
            for f in &t.facets {
                println!(
                    "facet {} ({}): {}{}",
                    f.name,
                    f.ty,
                    f.values
                        .iter()
                        .map(|v| format!("{} {}", v.value, v.count))
                        .collect::<Vec<_>>()
                        .join(", "),
                    if f.truncated { ", ..." } else { "" }
                );
            }
        }
        Ok(crate::exit::OK)
    })
}
