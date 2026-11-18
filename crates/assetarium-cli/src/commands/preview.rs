//! `preview` command: a numbered contact sheet PNG plus the legend. Owner: WP-43. Contract:
//! §19.3.6, §19.6. `--json` prints `PreviewLegend` (the image goes to `--out`, never stdout).

use std::path::PathBuf;
use std::process::ExitCode;

use asset_catalog::preview::{PreviewBackground, PreviewOptions, PreviewService};
use asset_catalog::reader::CatalogReader;
use asset_catalog::CatalogError;

use crate::{exit, support, Global};

fn parse_background(s: &str) -> Result<PreviewBackground, CatalogError> {
    match s.to_ascii_lowercase().as_str() {
        "checker" => Ok(PreviewBackground::Checker),
        "white" => Ok(PreviewBackground::White),
        "dark" => Ok(PreviewBackground::Dark),
        "transparent" => Ok(PreviewBackground::Transparent),
        other => Err(CatalogError::Invalid(format!(
            "unknown background {other:?}: use checker, white, dark or transparent"
        ))),
    }
}

#[derive(clap::Args, Debug)]
pub struct Args {
    /// Asset IDs or handles (1-48)
    #[arg(required = true)]
    pub ids: Vec<String>,
    /// Output PNG (default: preview.png in the current folder)
    #[arg(long, short)]
    pub out: Option<PathBuf>,
    /// Cell size 64-256 (512 for one asset)
    #[arg(long)]
    pub cell: Option<u32>,
    /// checker | white | dark | transparent
    #[arg(long)]
    pub background: Option<String>,
    /// Omit cell numbers
    #[arg(long)]
    pub no_numbers: bool,
}

pub fn run(global: &Global, args: Args) -> ExitCode {
    support::run(global, |cfg| {
        let opts = PreviewOptions {
            cell: args.cell.unwrap_or(128),
            background: match &args.background {
                Some(b) => parse_background(b)?,
                None => PreviewBackground::Checker,
            },
            numbers: !args.no_numbers,
        };
        let reader = CatalogReader::open(cfg)?;
        let svc = PreviewService::new(cfg)?;
        let sheet = svc.sheet(&reader, &args.ids, &opts)?;
        let out = args.out.unwrap_or_else(|| PathBuf::from("preview.png"));
        std::fs::write(&out, &sheet.png).map_err(|e| {
            CatalogError::Io(std::io::Error::new(
                e.kind(),
                format!("cannot write {}: {e}", out.display()),
            ))
        })?;
        let l = &sheet.legend;
        if global.json {
            support::print_json(l);
        } else {
            println!(
                "wrote {} ({}x{}, {} cells of {} px)",
                out.display(),
                l.width,
                l.height,
                l.cells.len(),
                l.cell
            );
            for c in &l.cells {
                let problem = c
                    .problem
                    .as_deref()
                    .map(|p| format!(" (not rendered: {p})"))
                    .unwrap_or_default();
                println!(
                    "{}. {} {} - {}: {}{problem}",
                    c.cell,
                    c.id,
                    c.name,
                    c.pack,
                    c.formats.join(", ")
                );
            }
            for m in &l.missing {
                println!("not found: {m}");
            }
            for w in &l.warnings {
                eprintln!("warning: {w}");
            }
        }
        Ok(exit::OK)
    })
}
