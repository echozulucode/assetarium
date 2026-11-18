//! `classify` command: rules (default), `queue`, and the LLM batch steps. Owner: WP-53 (rules,
//! queue), WP-54 (`llm`). Contract: §19.4. Only `classify llm submit|status|fetch` use the network
//! and only `submit` spends money; it needs `ANTHROPIC_API_KEY` and `--max-usd`.

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use asset_catalog::classify::queue::{queue, QueueRequest};
use asset_catalog::classify::rules_run::{
    run_rules, RulesPackReport, RulesRunReport, RulesRunRequest,
};
use asset_catalog::reader::CatalogReader;
use asset_catalog::CatalogError;

use crate::{exit, support, Global};

#[derive(clap::Args, Debug)]
#[command(args_conflicts_with_subcommands = true)]
pub struct Args {
    #[command(subcommand)]
    pub command: Option<Sub>,
    /// Packs for the rules run (default: all)
    pub packs: Vec<String>,
    /// Rule packs folder (development; default: embedded)
    #[arg(long)]
    pub rules_dir: Option<PathBuf>,
    #[arg(long)]
    pub dry_run: bool,
    /// Stop starting new packs after N seconds (exit 6 = run again)
    #[arg(long, value_name = "N")]
    pub budget_secs: Option<u64>,
}

#[derive(clap::Subcommand, Debug)]
pub enum Sub {
    /// Low-confidence review queue (family-collapsed), optionally with contact sheets
    Queue {
        packs: Vec<String>,
        #[arg(long, default_value_t = 100)]
        limit: usize,
        #[arg(long)]
        sheets: bool,
    },
    /// Tier 3 through the Batches API
    #[command(subcommand)]
    Llm(LlmSub),
}

#[derive(clap::Subcommand, Debug)]
pub enum LlmSub {
    /// Build sheets and request lines offline; print the cost estimate
    Prepare {
        packs: Vec<String>,
        #[arg(long)]
        max_families: Option<usize>,
        #[arg(long)]
        model: Option<String>,
    },
    /// Submit a prepared batch (costs money): needs ANTHROPIC_API_KEY and --max-usd >= estimate
    Submit {
        local: String,
        #[arg(long, value_name = "USD")]
        max_usd: f64,
    },
    /// Show a batch's state (network only after submit)
    Status { local: String },
    /// Download results of an ended batch
    Fetch { local: String },
    /// Parse results (or a fixture file) into tags.llm.ndjson; offline
    Ingest {
        local: String,
        #[arg(long)]
        results: Option<PathBuf>,
    },
    /// List local batches
    List,
}

fn pct(n: u64, d: u64) -> f64 {
    if d == 0 {
        0.0
    } else {
        100.0 * n as f64 / d as f64
    }
}

fn print_pack(p: &RulesPackReport) {
    let denom = p.final_labels + p.classified + p.residual;
    println!(
        "{}: {} assets ({} excluded or kind-only), final {}, classified {} ({:.1} % of {}), provisional {}, residual {} in {} families / {} sheets, changed {}{}",
        p.pack,
        p.assets,
        p.excluded,
        p.final_labels,
        p.classified,
        pct(p.final_labels + p.classified, denom),
        denom,
        p.provisional,
        p.residual,
        p.residual_families,
        p.residual_sheets,
        p.changed,
        if p.written { ", written" } else { "" }
    );
}

fn rules(global: &Global, args: Args) -> ExitCode {
    support::run(global, |cfg| {
        let catalog = cfg.catalog()?.to_path_buf();
        let all = asset_core::index::build::list_pack_slugs(&catalog)
            .map_err(asset_catalog::reader::map_data)?;
        for p in &args.packs {
            if !all.contains(p) {
                return Err(CatalogError::NotFound(format!("no pack {p:?}")));
            }
        }
        let targets = if args.packs.is_empty() {
            all
        } else {
            args.packs.clone()
        };
        let start = Instant::now();
        let budget = args.budget_secs.map(Duration::from_secs);
        let mut report = RulesRunReport {
            packs: Vec::new(),
            warnings: Vec::new(),
        };
        let mut complete = true;
        for (i, p) in targets.iter().enumerate() {
            // at least one pack per run, so a rerun always progresses
            if i > 0 && budget.is_some_and(|b| start.elapsed() >= b) {
                complete = false;
                break;
            }
            let r = run_rules(
                cfg,
                &RulesRunRequest {
                    packs: vec![p.clone()],
                    rules_dir: args.rules_dir.clone(),
                    dry_run: args.dry_run,
                },
            )?;
            report.packs.extend(r.packs);
            report.warnings.extend(r.warnings);
        }
        if global.json {
            support::print_json(&report);
        } else {
            for p in &report.packs {
                print_pack(p);
            }
            for w in &report.warnings {
                eprintln!("warning: {w}");
            }
            if !complete {
                println!("stopped at the time budget; run the same command again to continue");
            }
        }
        Ok(if complete { exit::OK } else { exit::INCOMPLETE })
    })
}

fn queue_cmd(global: &Global, packs: Vec<String>, limit: usize, sheets: bool) -> ExitCode {
    support::run(global, |cfg| {
        let reader = CatalogReader::open(cfg)?;
        let r = queue(
            &reader,
            &QueueRequest {
                packs,
                limit,
                sheets,
            },
        )?;
        if global.json {
            support::print_json(&r);
        } else {
            println!("{} queue item(s), showing {}", r.total, r.items.len());
            for i in &r.items {
                println!(
                    "{} {} [{}] {} members {} conf {:.2} ({}){}",
                    i.id,
                    i.name,
                    i.pack,
                    i.family,
                    i.members,
                    i.conf,
                    i.reason,
                    match (&i.sheet, i.cell) {
                        (Some(s), Some(c)) => format!(" {s}#{c}"),
                        _ => String::new(),
                    }
                );
            }
            for s in &r.sheets {
                println!("sheet {s}");
            }
        }
        Ok(exit::OK)
    })
}

/// Dispatch point for WP-54's `classify llm ...` arm (replace the body; keep the signature).
fn run_llm(global: &Global, sub: LlmSub) -> ExitCode {
    let _ = sub;
    crate::not_yet(global, "classify llm", "WP-54")
}

pub fn run(global: &Global, args: Args) -> ExitCode {
    match args.command {
        Some(Sub::Queue {
            packs,
            limit,
            sheets,
        }) => queue_cmd(global, packs, limit, sheets),
        Some(Sub::Llm(sub)) => run_llm(global, sub),
        None => rules(global, args),
    }
}
