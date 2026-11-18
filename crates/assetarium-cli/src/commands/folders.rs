//! `folders` command. Owner: WP-21. Contract: implementation-plan §9, §10 (`list_folders`).
//! This file owns its own `Args`; `main.rs` only dispatches.

use std::process::ExitCode;

use asset_catalog::reader::CatalogReader;
use asset_catalog::CatalogError;
use asset_core::search::lists::DEFAULT_FOLDER_ASSETS;

use crate::support;
use crate::Global;

#[derive(clap::Args, Debug)]
pub struct Args {
    /// Pack slug (optional when the catalog has exactly one pack)
    pub pack: Option<String>,
    /// Pack-relative folder (default: the pack root)
    pub folder: Option<String>,
    /// Assets listed directly in the folder (1-200)
    #[arg(long, default_value_t = DEFAULT_FOLDER_ASSETS as u64, value_parser = clap::value_parser!(u64).range(1..=200))]
    pub max_assets: u64,
}

pub fn run(global: &Global, args: Args) -> ExitCode {
    support::run(global, |cfg| {
        let reader = CatalogReader::open(cfg)?;
        let pack = match args.pack {
            Some(p) => p,
            None => {
                let packs = reader.packs()?;
                match packs.as_slice() {
                    [only] => only.pack.clone(),
                    [] => return Err(CatalogError::NotFound("the catalog has no packs".into())),
                    many => {
                        return Err(CatalogError::Invalid(format!(
                            "name a pack: {}",
                            many.iter()
                                .map(|p| p.pack.as_str())
                                .collect::<Vec<_>>()
                                .join(", ")
                        )))
                    }
                }
            }
        };
        let l = reader.folders(
            &pack,
            args.folder.as_deref(),
            usize::try_from(args.max_assets).unwrap_or(DEFAULT_FOLDER_ASSETS),
        )?;
        if global.json {
            support::print_json(&l);
        } else {
            println!("{}:{}", l.pack, l.folder);
            for s in &l.subfolders {
                println!("  {}/  {} assets", s.name, s.assets);
            }
            if l.subfolders_truncated {
                println!("  ... {} subfolders in all", l.subfolders_total);
            }
            for a in &l.assets {
                println!(
                    "  {}  {}  {}  [{}]",
                    a.handle,
                    a.id,
                    a.kind,
                    a.formats.join(",")
                );
            }
            if l.assets_truncated {
                println!("  ... {} assets in all", l.assets_total);
            }
        }
        Ok(crate::exit::OK)
    })
}
