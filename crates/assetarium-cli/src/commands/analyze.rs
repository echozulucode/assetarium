//! `analyze` command. Owner: WP-43. Contract: §19.2.2, §19.6.
//! Exit 0 complete, 6 budget ran out (run again), 3 unknown pack, 1 error.

use std::process::ExitCode;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use asset_catalog::analysis::{self, AnalyzeReport, AnalyzeRequest};

use crate::{exit, support, Global};

#[derive(clap::Args, Debug)]
pub struct Args {
    /// Packs (default: every pack whose root is available)
    pub packs: Vec<String>,
    /// Stop starting new files after N seconds (exit 6 = run again)
    #[arg(long, value_name = "N")]
    pub budget_secs: Option<u64>,
    /// Worker threads (default: available parallelism, at most 8)
    #[arg(long)]
    pub threads: Option<usize>,
    /// Re-analyze blobs that already have a current row
    #[arg(long)]
    pub force: bool,
}

pub fn default_threads() -> usize {
    std::thread::available_parallelism()
        .map(|n| n.get().min(8))
        .unwrap_or(2)
}

/// A stderr progress line at most every 5 s, text mode only (stdout carries results only).
pub fn throttled_progress(
    global: &Global,
) -> impl Fn(&asset_catalog::analysis::Progress) + Sync + '_ {
    let last: Mutex<Option<Instant>> = Mutex::new(None);
    move |p| {
        if global.json || global.quiet || p.total == 0 {
            return;
        }
        let Ok(mut g) = last.lock() else { return };
        if g.is_some_and(|t| t.elapsed() < Duration::from_secs(5)) {
            return;
        }
        *g = Some(Instant::now());
        match &p.pack {
            Some(pack) => eprintln!("{}: {pack} {}/{}", p.job, p.done, p.total),
            None => eprintln!("{}: {}/{}", p.job, p.done, p.total),
        }
    }
}

fn print_text(r: &AnalyzeReport) {
    for p in &r.packs {
        println!(
            "{}: {} files, {} blobs: analyzed {} (failed {}), cached {}, changed on disk {}, missing {}",
            p.pack, p.files, p.blobs, p.analyzed, p.failed, p.cached, p.changed_on_disk, p.missing
        );
        if !p.by_analyzer.is_empty() {
            let v: Vec<String> = p
                .by_analyzer
                .iter()
                .map(|(a, n)| format!("{a} {n}"))
                .collect();
            println!("  by analyzer: {}", v.join(", "));
        }
    }
    if !r.unavailable.is_empty() {
        println!("not on this machine: {}", r.unavailable.join(", "));
    }
    for w in &r.warnings {
        eprintln!("warning: {w}");
    }
    if r.complete {
        println!("complete in {} ms", r.elapsed_ms);
    } else {
        println!(
            "stopped at the time budget after {} ms; run the same command again to continue",
            r.elapsed_ms
        );
    }
}

pub fn run(global: &Global, args: Args) -> ExitCode {
    support::run(global, |cfg| {
        let req = AnalyzeRequest {
            packs: args.packs,
            budget: args.budget_secs.map(Duration::from_secs),
            threads: args
                .threads
                .filter(|n| *n > 0)
                .unwrap_or_else(default_threads),
            force: args.force,
            limits: Default::default(),
        };
        let progress = throttled_progress(global);
        let report = analysis::analyze(cfg, &req, &progress)?;
        if global.json {
            support::print_json(&report);
        } else {
            print_text(&report);
        }
        Ok(if report.complete {
            exit::OK
        } else {
            exit::INCOMPLETE
        })
    })
}
