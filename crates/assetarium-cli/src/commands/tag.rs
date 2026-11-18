//! `tag` command: overlay edits in `tags.yaml`. Owner: WP-53. Contract: §19.4.5. The only way
//! agents (asset-classifier) write labels.

use std::process::ExitCode;

use asset_catalog::tagging::{tag, TagRequest};

use crate::{exit, support, Global};

#[derive(clap::Args, Debug)]
pub struct Args {
    /// Asset IDs or handles
    #[arg(required = true)]
    pub ids: Vec<String>,
    #[arg(long = "add", value_name = "TAG")]
    pub add: Vec<String>,
    #[arg(long = "remove", value_name = "TAG")]
    pub remove: Vec<String>,
    #[arg(long)]
    pub category: Option<String>,
    #[arg(long)]
    pub kind: Option<String>,
    /// name=value (name= removes)
    #[arg(long = "facet", value_name = "NAME=VALUE")]
    pub facets: Vec<String>,
    #[arg(long)]
    pub note: Option<String>,
    #[arg(long)]
    pub reviewed: bool,
}

pub fn run(global: &Global, args: Args) -> ExitCode {
    support::run(global, |cfg| {
        let r = tag(
            cfg,
            &TagRequest {
                ids: args.ids,
                add: args.add,
                remove: args.remove,
                category: args.category,
                kind: args.kind,
                facets: args.facets,
                note: args.note,
                reviewed: args.reviewed,
            },
        )?;
        if global.json {
            support::print_json(&r);
        } else {
            for u in &r.updated {
                println!(
                    "{}: category {}, tags {}",
                    u.id,
                    u.category.as_deref().unwrap_or("-"),
                    u.tags.join(", ")
                );
            }
            for f in &r.files {
                println!("wrote {f}");
            }
            for n in &r.not_found {
                eprintln!("not found: {n}");
            }
        }
        Ok(if r.updated.is_empty() {
            exit::NOTHING_FOUND
        } else {
            exit::OK
        })
    })
}
