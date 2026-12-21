//! `pack license` command. Owner: WP-71S. Contract: implementation-plan §19.24.3.
//! This file owns its own `Args`; `main.rs` only dispatches.
//!
//! Without `--set` / `--clear` it shows a `PackLicenseReport`; otherwise it prints a
//! `SetLicenseResult`. Exit codes: 0 ok; 2 usage or invalid id/file; 3 unknown pack; 5 catalog
//! lock. Detection only suggests: nothing is recorded unless the user passes `--set`.

use std::process::ExitCode;

use asset_catalog::dto::{
    LicenseDetection, LicenseInfo, LicenseSpec, PackLicenseReport, SetLicenseRequest,
    SetLicenseResult,
};
use asset_catalog::ingest;
use asset_catalog::license::{self, DetectOutcome};

use crate::support;
use crate::Global;

#[derive(clap::Args, Debug)]
pub struct Args {
    /// Pack ID
    #[arg(required_unless_present = "detect_all")]
    pub pack: Option<String>,
    /// Detect the licence of every pack and record the clear ones (contract v5 §19.27.3); without
    /// --yes it only reports
    #[arg(long, conflicts_with_all = ["pack", "set", "clear"])]
    pub detect_all: bool,
    /// With --detect-all: record what was found (packs with a licence or marked as your own are
    /// never changed)
    #[arg(long, requires = "detect_all")]
    pub yes: bool,
    /// Record this licence (SPDX id or LicenseRef-...)
    #[arg(long, value_name = "ID", conflicts_with = "clear")]
    pub set: Option<String>,
    /// Pack-relative path of the licence file (a file of the current release)
    #[arg(long, value_name = "REL", requires = "set")]
    pub file: Option<String>,
    /// Whether the pack's files may be committed to a game repository
    #[arg(long, value_name = "allowed|forbidden", requires = "set", value_parser = ["allowed", "forbidden"])]
    pub commit_to_repo: Option<String>,
    /// Remove the recorded licence
    #[arg(long)]
    pub clear: bool,
}

pub fn run(global: &Global, args: Args) -> ExitCode {
    support::run(global, |cfg| {
        if args.detect_all {
            let clock = ingest::clock_from_env();
            let out = license::detect_all(cfg, args.yes, false, clock.as_ref())?;
            if global.json {
                support::print_json(&out);
            } else {
                for o in &out {
                    println!("{}", outcome_line(o));
                }
                if !args.yes && out.iter().any(|o| o.status == "would-record") {
                    println!("record these with 'assetarium-cli pack license --detect-all --yes'");
                }
            }
            return Ok(crate::exit::OK);
        }
        let pack = args.pack.clone().unwrap_or_default();
        if args.set.is_none() && !args.clear {
            let r = ingest::license_report(cfg, &pack)?;
            if global.json {
                support::print_json(&r);
            } else {
                print_report(&r);
            }
            return Ok(crate::exit::OK);
        }
        let req = SetLicenseRequest {
            pack,
            license: args.set.map(|id| LicenseSpec {
                id,
                file: args.file,
                commit_to_repo: args.commit_to_repo,
            }),
        };
        let r = ingest::set_license(cfg, &req)?;
        if global.json {
            support::print_json(&r);
        } else {
            print_result(&r);
        }
        Ok(crate::exit::OK)
    })
}

/// `CC0-1.0 (file License.txt, commit to repository: forbidden)` or `not recorded`.
fn info_text(l: Option<&LicenseInfo>) -> String {
    match l {
        None => "not recorded".to_owned(),
        Some(l) => format!(
            "{} ({}{}commit to repository: {})",
            l.id,
            l.file
                .as_deref()
                .map(|f| format!("file {f}, "))
                .unwrap_or_default(),
            l.detected
                .as_deref()
                .map(|d| format!("detected {d}, "))
                .unwrap_or_default(),
            l.commit_to_repo
        ),
    }
}

/// The one hint line `pack add` / `pack update` print when detection suggests a licence
/// (§19.24.3), e.g. `licence file found: License.txt (looks like CC0-1.0); record it with ...`.
/// `how` says how to record it (`{id}` and `{file}` are filled in). Nothing is recorded.
pub(crate) fn hint_line(d: &LicenseDetection, how: &str) -> Option<String> {
    let id = d.suggested.as_deref()?;
    let file = d.suggested_file.as_deref().unwrap_or("?");
    Some(format!(
        "licence file found: {file} (looks like {id}); {}",
        how.replace("{id}", id).replace("{file}", file)
    ))
}

fn print_report(r: &PackLicenseReport) {
    println!("pack {}", r.pack);
    if r.own && r.current.is_none() {
        println!("license: own pack (none needed)");
    } else {
        println!("license: {}", info_text(r.current.as_ref()));
    }
    let Some(d) = &r.detection else {
        println!("licence files: not checked (the pack folder is not on this machine)");
        return;
    };
    if d.candidates.is_empty() {
        println!("licence files: none found");
    }
    for c in &d.candidates {
        println!(
            "  {} ({}, {} bytes){}",
            c.path,
            c.kind,
            c.bytes,
            c.suggested
                .as_deref()
                .map(|s| format!(" looks like {s}"))
                .unwrap_or_default()
        );
    }
    if !d.complete {
        println!("  (more candidates were not looked at)");
    }
    if d.ambiguous {
        println!("the licence files disagree; nothing is suggested");
    } else if let Some(s) = &d.suggested {
        if r.current.as_ref().is_some_and(|c| &c.id == s) {
            println!("suggested: {s} (already recorded)");
        } else {
            let file = d
                .suggested_file
                .as_deref()
                .map(|f| format!(" --file {f}"))
                .unwrap_or_default();
            println!(
                "suggested: {s}; check the file, then record it with 'assetarium-cli pack license {} --set {s}{file}'",
                r.pack
            );
        }
    }
}

fn print_result(r: &SetLicenseResult) {
    if r.changed {
        println!(
            "license of {}: {} -> {}",
            r.pack,
            info_text(r.before.as_ref()),
            info_text(r.after.as_ref())
        );
    } else {
        println!(
            "license of {} unchanged: {}",
            r.pack,
            info_text(r.after.as_ref())
        );
    }
    for w in &r.warnings {
        eprintln!("warning: {w}");
    }
}

/// One line per pack of `--detect-all` and after `pack add` / `pack update --apply` (§19.27.3).
pub(crate) fn outcome_line(o: &DetectOutcome) -> String {
    let lic = o.license.as_deref().unwrap_or("?");
    let file = o
        .file
        .as_deref()
        .map(|f| format!(" from {f}"))
        .unwrap_or_default();
    let why = o
        .reason
        .as_deref()
        .map(|r| format!(": {r}"))
        .unwrap_or_default();
    match o.status.as_str() {
        "recorded" => format!("{}: licence {lic} recorded (detected{file})", o.pack),
        "would-record" => format!("{}: would record {lic} (detected{file})", o.pack),
        "kept" => format!("{}: licence {lic} kept{why}", o.pack),
        "own" => format!("{}: own pack, no licence needed", o.pack),
        "ambiguous" => format!("{}: not recorded{why}", o.pack),
        "unidentified" => format!(
            "{}: licence file{file} not identified; record it with 'assetarium-cli pack license {} --set <ID>'",
            o.pack, o.pack
        ),
        "none" => format!("{}: no licence file found", o.pack),
        "no-folder" => format!("{}: not checked{why}", o.pack),
        _ => format!("{}: licence check failed{why}", o.pack),
    }
}

/// After `pack add --from` or `pack update --apply`: record a clear licence (§19.27.3) and say so
/// on stderr. Warnings only; never fails the command.
pub(crate) fn record_after(global: &Global, cfg: &asset_catalog::config::Config, pack: &str) {
    let Ok(id) = pack.parse::<asset_core::types::PackId>() else {
        return;
    };
    let clock = ingest::clock_from_env();
    let o = license::record_detected(cfg, &id, true, clock.as_ref());
    if global.quiet || global.json {
        return;
    }
    if matches!(
        o.status.as_str(),
        "recorded" | "ambiguous" | "unidentified" | "error"
    ) || (o.status == "kept" && o.reason.is_some())
    {
        eprintln!("{}", outcome_line(&o));
    }
}
