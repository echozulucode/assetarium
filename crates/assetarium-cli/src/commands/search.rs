//! `search` command. Owner: WP-16. Contract: implementation-plan §9.
//! This file owns its own `Args`; `main.rs` only dispatches.

use std::process::ExitCode;

use asset_catalog::dto::Hit;
use asset_catalog::reader::CatalogReader;
use asset_core::search::catalog::{Filters, Level, SearchRequest, StatusFilter};

use super::doctor::support;
use crate::Global;

#[derive(Clone, Copy, Debug, clap::ValueEnum)]
pub enum StatusArg {
    Active,
    Tombstoned,
    Any,
}

#[derive(clap::Args, Debug)]
pub struct Args {
    /// Query words (use `--` before a query that starts with `-`, the exclusion syntax)
    pub query: Vec<String>,
    /// Pack slug (repeatable)
    #[arg(short = 'p', long = "pack")]
    pub packs: Vec<String>,
    /// Kind (repeatable; a parent kind matches its children)
    #[arg(short = 'k', long = "kind")]
    pub kinds: Vec<String>,
    /// Category (repeatable)
    #[arg(short = 'c', long = "category")]
    pub categories: Vec<String>,
    /// Tag (repeatable; all must match)
    #[arg(short = 't', long = "tag")]
    pub tags: Vec<String>,
    /// Representation format (repeatable)
    #[arg(short = 'f', long = "format")]
    pub formats: Vec<String>,
    /// Pack-relative folder prefix
    #[arg(long)]
    pub folder: Option<String>,
    /// Only rigged assets
    #[arg(long)]
    pub rigged: bool,
    /// Only animated assets
    #[arg(long)]
    pub animated: bool,
    /// Search files instead of assets
    #[arg(long)]
    pub files: bool,
    /// Which assets: active (default), tombstoned or any
    #[arg(long, value_enum, default_value = "active")]
    pub status: StatusArg,
    /// Hits per page (1-100)
    #[arg(long, default_value_t = 20, value_parser = clap::value_parser!(u64).range(1..=100))]
    pub limit: u64,
    /// Cursor from a previous page
    #[arg(long)]
    pub cursor: Option<String>,
}

pub fn run(global: &Global, args: Args) -> ExitCode {
    support::run(global, |cfg| {
        let reader = CatalogReader::open(cfg)?;
        let req = SearchRequest {
            query: args.query.join(" "),
            filters: Filters {
                packs: args.packs,
                kinds: args.kinds,
                categories: args.categories,
                tags: args.tags,
                formats: args.formats,
                folder: args.folder,
                rigged: args.rigged.then_some(true),
                animated: args.animated.then_some(true),
                status: match args.status {
                    StatusArg::Active => StatusFilter::Active,
                    StatusArg::Tombstoned => StatusFilter::Tombstoned,
                    StatusArg::Any => StatusFilter::Any,
                },
                ..Filters::default()
            },
            level: if args.files {
                Level::Files
            } else {
                Level::Assets
            },
            limit: usize::try_from(args.limit).unwrap_or(20),
            cursor: args.cursor,
        };
        let resp = reader.search(&req)?;
        if global.json {
            support::print_json(&resp);
        } else {
            for h in &resp.hits {
                match h {
                    Hit::Asset(a) => println!(
                        "{}  {}  {}  [{}]{}",
                        a.handle,
                        a.id,
                        a.kind,
                        a.formats.join(","),
                        if a.status == "active" {
                            String::new()
                        } else {
                            format!("  ({})", a.status)
                        }
                    ),
                    Hit::File(f) => {
                        println!("{}:{}  {} bytes  {}", f.pack, f.path, f.size, f.media)
                    }
                }
            }
            for w in &resp.warnings {
                eprintln!("warning: {w}");
            }
            println!("{} of {}", resp.returned, resp.total);
            if let Some(c) = &resp.next_cursor {
                println!("next: --cursor {c}");
            }
        }
        Ok(if resp.total == 0 {
            crate::exit::NOTHING_FOUND
        } else {
            crate::exit::OK
        })
    })
}
