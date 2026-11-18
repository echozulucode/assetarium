//! `audit` command. Owner: WP-53. Contract: §19.4.6.

use std::process::ExitCode;

use asset_catalog::classify::audit::{self, AuditReport, AuditSampleRequest, AuditSource};
use asset_catalog::CatalogError;

use crate::{exit, support, Global};

#[derive(clap::Args, Debug)]
pub struct Args {
    #[command(subcommand)]
    pub command: Sub,
}

#[derive(clap::Subcommand, Debug)]
pub enum Sub {
    /// Write a deterministic sample and its contact sheets
    Sample {
        pack: String,
        /// rules | llm
        #[arg(long, default_value = "rules")]
        source: String,
        #[arg(long, default_value_t = 200)]
        n: usize,
        #[arg(long)]
        seed: Option<u64>,
    },
    /// Accuracy from the verdicts file
    Report { pack: String, audit: String },
    /// Accept an LLM run when accuracy >= --min (default 0.9)
    Accept {
        pack: String,
        audit: String,
        #[arg(long, default_value_t = 0.9)]
        min: f32,
        /// Judged items required (default: the smaller of the sample size and 50)
        #[arg(long)]
        min_judged: Option<u32>,
    },
}

fn print_report(r: &AuditReport) {
    println!(
        "audit {}: judged {}, correct {}, accuracy {:.4}",
        r.audit, r.judged, r.correct, r.accuracy
    );
    for (f, a) in &r.by_field {
        println!("  {f}: {a:.4}");
    }
    if !r.unknown_verdicts.is_empty() {
        eprintln!(
            "warning: {} verdict id(s) are not in the sample and were ignored: {}",
            r.unknown_verdicts.len(),
            r.unknown_verdicts
                .iter()
                .take(10)
                .cloned()
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
    for d in r.disagreements.iter().take(20) {
        println!(
            "  {} {} {}: labelled {:?}, verdict {:?}, rule {:?}",
            d.id, d.name, d.field, d.labelled, d.verdict, d.rule
        );
    }
}

pub fn run(global: &Global, args: Args) -> ExitCode {
    support::run(global, |cfg| match args.command {
        Sub::Sample {
            pack,
            source,
            n,
            seed,
        } => {
            let source = match source.as_str() {
                "rules" => AuditSource::Rules,
                "llm" => AuditSource::Llm,
                other => {
                    return Err(CatalogError::Invalid(format!(
                        "--source must be rules or llm, not {other:?}"
                    )))
                }
            };
            let s = audit::sample(
                cfg,
                &AuditSampleRequest {
                    pack,
                    source,
                    n,
                    seed,
                },
            )?;
            if global.json {
                support::print_json(&s);
            } else {
                println!(
                    "audit {}: {} items\n  sample {}\n  verdicts {}",
                    s.audit, s.items, s.sample_file, s.verdicts_file
                );
                for p in &s.sheets {
                    println!("  sheet {p}");
                }
            }
            Ok(exit::OK)
        }
        Sub::Report { pack, audit: id } => {
            let r = audit::report(cfg, &pack, &id)?;
            if global.json {
                support::print_json(&r);
            } else {
                print_report(&r);
            }
            Ok(exit::OK)
        }
        Sub::Accept {
            pack,
            audit: id,
            min,
            min_judged,
        } => {
            let r = audit::accept(cfg, &pack, &id, min, min_judged)?;
            let ok = r.judged > 0 && r.accuracy >= min;
            if global.json {
                support::print_json(&r);
            } else {
                print_report(&r);
                if ok {
                    println!("accepted");
                } else {
                    eprintln!(
                        "not accepted: accuracy {:.4} is below {min}; nothing written",
                        r.accuracy
                    );
                }
            }
            Ok(if ok { exit::OK } else { exit::CHECK_FAILED })
        }
    })
}
