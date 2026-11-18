//! Phase 3 acceptance, end to end (WP-32; contract v4 §18.10): the KayKit v5 -> v6.1 replay through
//! the same API the CLI uses, in a temporary catalog, index and roots. No asset file is read: the
//! inputs are the four derived files in DIR (`v5.okf.ndjson`, `v61.manifest.ndjson`, `refs.ndjson`,
//! `subpacks.yaml`, the last one only by the core replay).
//!
//! `cargo run --release -p asset-catalog --example replay_s1_e2e -- DIR [--keep DIR2]`
//! Exit 0 when every number matches, 1 otherwise. Prints a JSON check list.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use asset_catalog::config::{Config, Flags};
use asset_catalog::ingest::{pack_add_listed_with, PackAddListedRequest};
use asset_catalog::reader::CatalogReader;
use asset_catalog::update::apply::{apply, ApplyRequest};
use asset_catalog::update::report::{diff, AttentionCode, ReportKind};
use asset_catalog::update::stage::{
    read_listing, stage_update, ListingFormat, RefsTable, ReleaseInput, StageEnv, StageOutcome,
    StageRequest, STAGED_REPORT,
};
use asset_catalog::CatalogError;
use asset_core::clock::FixedClock;
use asset_core::error::GuardError;
use asset_core::id::IdMinter;
use asset_core::index::build::{packs_dir, LEDGER_NAME};
use asset_core::ledger::Ledger;
use asset_core::refs::RefsResult;
use asset_core::types::{BlobHash, PackId, Sha256Hash};
use asset_core::CoreError;
use serde_json::{json, Value};

const PACK: &str = "kaykit-complete";
const CLOCK: &str = "2026-01-01T00:00:00Z";

#[derive(Default)]
struct Checks {
    rows: Vec<Value>,
    failed: usize,
}

impl Checks {
    fn eq<T: PartialEq + std::fmt::Debug + serde::Serialize>(
        &mut self,
        name: &str,
        got: T,
        want: T,
    ) {
        let ok = got == want;
        if !ok {
            self.failed += 1;
        }
        self.rows
            .push(json!({"check": name, "got": got, "want": want, "ok": ok}));
    }
}

fn fail(msg: impl std::fmt::Display) -> ! {
    eprintln!("replay_s1_e2e: {msg}");
    std::process::exit(2)
}

fn lines(path: &Path) -> Vec<Value> {
    let text =
        fs::read_to_string(path).unwrap_or_else(|e| fail(format!("{}: {e}", path.display())));
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .enumerate()
        .map(|(i, l)| {
            serde_json::from_str(l)
                .unwrap_or_else(|e| fail(format!("{}:{}: {e}", path.display(), i + 1)))
        })
        .collect()
}

/// References keyed by the v6.1 BLAKE3 and SHA-256 of the bytes they were parsed from
/// (`refs.ndjson` ids are `size:blake3` of the v6.1 files).
fn refs_table(dir: &Path) -> (RefsTable, usize) {
    let mut by_id: HashMap<String, (BlobHash, Sha256Hash)> = HashMap::new();
    for v in lines(&dir.join("v61.manifest.ndjson")) {
        let (Some(size), Some(b3), Some(sha)) = (
            v["size"].as_u64(),
            v["blake3"]
                .as_str()
                .and_then(|s| BlobHash::from_hex(s).ok()),
            v["sha256"]
                .as_str()
                .and_then(|s| Sha256Hash::from_hex(s).ok()),
        ) else {
            continue;
        };
        by_id.insert(format!("{size}:{}", b3.to_hex()), (b3, sha));
    }
    let mut table = RefsTable::new();
    let mut unkeyed = 0;
    for v in lines(&dir.join("refs.ndjson")) {
        let id = v["id"].as_str().unwrap_or_default();
        let result: RefsResult = serde_json::from_value(v["result"].clone())
            .unwrap_or_else(|e| fail(format!("refs.ndjson: result: {e}")));
        match by_id.get(id) {
            Some((b3, sha)) => table.insert(Some(*b3), Some(*sha), result),
            None => unkeyed += 1,
        }
    }
    (table, unkeyed)
}

fn main() {
    let mut args = std::env::args().skip(1);
    let dir = PathBuf::from(
        args.next()
            .unwrap_or_else(|| fail("usage: replay_s1_e2e DIR [--keep DIR2]")),
    );
    let mut keep: Option<PathBuf> = None;
    while let Some(a) = args.next() {
        match a.as_str() {
            "--keep" => {
                keep = Some(PathBuf::from(
                    args.next().unwrap_or_else(|| fail("--keep needs a folder")),
                ))
            }
            other => fail(format!("unknown argument {other}")),
        }
    }
    let tmp;
    let work: PathBuf = match &keep {
        Some(k) => {
            fs::create_dir_all(k).unwrap();
            k.canonicalize().unwrap()
        }
        None => {
            tmp = tempfile::tempdir().unwrap();
            tmp.path().canonicalize().unwrap()
        }
    };
    let flags = Flags {
        catalog: Some(work.join("catalog")),
        index: Some(work.join("data/index.sqlite3")),
        roots: Some(work.join("data/roots.toml")),
    };
    let cfg =
        Config::resolve_with(&flags, &work.join("data"), &|_| None).unwrap_or_else(|e| fail(e));
    let clock = FixedClock(CLOCK.into());
    let mut minter = IdMinter::seeded(7);
    let pack: PackId = PACK.parse().unwrap();
    let mut c = Checks::default();
    let mut timings = serde_json::Map::new();
    let mut step = |name: &str, t: Instant| {
        timings.insert(
            name.to_owned(),
            json!(format!("{:.1}s", t.elapsed().as_secs_f64())),
        );
    };

    // 1. pack add --from-manifest (v5, okf) with references borrowed from the v6.1 content.
    let t = Instant::now();
    let v5 =
        read_listing(&dir.join("v5.okf.ndjson"), ListingFormat::Okf).unwrap_or_else(|e| fail(e));
    let (refs, unkeyed) = refs_table(&dir);
    eprintln!(
        "v5 listing: {} files; references for {} contents ({unkeyed} not in v6.1)",
        v5.len(),
        refs.len()
    );
    let added = pack_add_listed_with(
        &cfg,
        &PackAddListedRequest {
            pack: pack.clone(),
            version: "5.0.0".parse().unwrap(),
            title: Some("KayKit Complete".into()),
            publisher: Some("Kay Lousberg".into()),
            license: Some("CC0-1.0".into()),
            rules: Some("kaykit".into()),
            sha256: true,
            ignore: vec!["*.url".into()],
            listing: dir.join("v5.okf.ndjson"),
            files: v5,
            refs: refs.clone(),
            allow_missing_refs: false,
        },
        &clock,
        &mut minter,
    )
    .unwrap_or_else(|e| fail(format!("pack add --from-manifest: {e}")));
    step("pack_add_listed", t);
    c.eq("v5 files", added.files, 27_801);
    c.eq("v5 assets", added.assets, 5_512);
    c.eq(
        "v5 refs_missing warnings",
        added
            .warnings
            .iter()
            .filter(|w| w.starts_with("refs_missing"))
            .count(),
        0,
    );
    let ledger_path = packs_dir(cfg.catalog.as_deref().unwrap())
        .join(PACK)
        .join(LEDGER_NAME);
    let l5 = Ledger::read_snapshot(&ledger_path)
        .unwrap_or_else(|e| fail(e))
        .ledger;
    c.eq(
        "v5 model assets",
        l5.entries.iter().filter(|e| e.media == "model").count(),
        4_715,
    );

    // 2. pack update --from-manifest (v6.1, hashlist), same references.
    let t = Instant::now();
    let v61 = read_listing(&dir.join("v61.manifest.ndjson"), ListingFormat::Hashlist)
        .unwrap_or_else(|e| fail(e));
    c.eq("v6.1 listing files", v61.len(), 28_220);
    let staged = match stage_update(
        &cfg,
        StageRequest {
            pack: pack.clone(),
            version: "6.1.0".parse().unwrap(),
            seq: None,
            input: ReleaseInput::Listing {
                file: dir.join("v61.manifest.ndjson"),
                files: v61,
                refs,
                allow_missing_refs: false,
            },
        },
        StageEnv {
            clock: &clock,
            minter: &mut minter,
        },
    )
    .unwrap_or_else(|e| fail(format!("pack update: {e}")))
    {
        StageOutcome::Staged(s) => s,
        StageOutcome::Incomplete(p) => fail(format!("staging reported incomplete: {p:?}")),
    };
    step("stage_update", t);
    let r = &staged.report;
    c.eq("files unchanged", r.files.unchanged, 25_102);
    c.eq("files moved_same_key", r.files.moved_same_key, 2_678);
    c.eq("files moved_blob_only", r.files.moved_blob_only, 1);
    c.eq("files changed", r.files.changed, 6);
    c.eq("files new", r.files.new, 423);
    c.eq("files removed", r.files.removed, 14);
    c.eq("files ignored", r.files.ignored, 10);
    c.eq("files unindexable", r.files.unindexable, 0);
    c.eq("files key_collision", r.files.key_collision, 0);
    c.eq("files refs_missing", r.files.refs_missing, 0);
    c.eq("assets unchanged", r.assets.unchanged, 4_854);
    c.eq("assets moved", r.assets.moved, 638);
    c.eq("assets changed", r.assets.changed, 6);
    c.eq("assets new", r.assets.new, 168);
    c.eq("assets tombstoned", r.assets.tombstoned, 14);
    c.eq("assets revived", r.assets.revived, 0);
    c.eq("sub-pack lines", r.subpacks.len(), 23);
    c.eq("reclassify", r.reclassify.len(), 174);
    c.eq(
        "blocking items",
        r.attention.iter().filter(|a| a.blocking).count(),
        0,
    );
    c.eq(
        "refs_missing items",
        r.attention
            .iter()
            .filter(|a| a.code == AttentionCode::RefsMissing)
            .count(),
        0,
    );

    // 3. apply.
    let t = Instant::now();
    let report = staged.dir.join(STAGED_REPORT);
    let req = ApplyRequest {
        pack: pack.clone(),
        report: report.clone(),
        accept_tombstones: vec![],
        relink: false,
        kind: ReportKind::Update,
    };
    let applied = apply(&cfg, &req).unwrap_or_else(|e| fail(format!("apply: {e}")));
    step("apply", t);
    c.eq("applied release", applied.release.as_str(), "6.1.0");
    c.eq(
        "apply warnings (index sync)",
        applied
            .warnings
            .iter()
            .filter(|w| w.starts_with("index_not_updated"))
            .count(),
        0,
    );
    let h = Ledger::read_snapshot(&ledger_path)
        .unwrap_or_else(|e| fail(e))
        .ledger
        .header;
    c.eq("ledger lines", h.assets, 5_680);
    c.eq("ledger active", h.active, 5_666);
    c.eq("ledger tombstoned", h.tombstoned, 14);
    c.eq("ledger release", h.release.as_str(), "6.1.0");
    match CatalogReader::open(&cfg).and_then(|r| r.packs()) {
        Ok(packs) => {
            let p = packs.iter().find(|p| p.pack == PACK);
            c.eq(
                "index release",
                p.map(|p| p.release.clone()),
                Some("6.1.0".to_owned()),
            );
            c.eq("index active assets", p.map(|p| p.assets), Some(5_666));
        }
        Err(e) => fail(format!("index: {e}")),
    }

    // 4. pack diff 5.0.0 -> 6.1.0 with assets.
    let t = Instant::now();
    let d = diff(
        &cfg,
        &pack,
        &"5.0.0".parse().unwrap(),
        &"6.1.0".parse().unwrap(),
        true,
    )
    .unwrap_or_else(|e| fail(format!("pack diff: {e}")));
    step("diff", t);
    let a = d
        .assets
        .unwrap_or_else(|| fail("pack diff --assets gave no assets"));
    c.eq(
        "diff assets (new, changed, tombstoned, carried)",
        (a.new, a.changed, a.tombstoned, a.carried),
        (168, 6, 14, 5_492),
    );

    // 5. The same report again is stale at the first input.
    let again = apply(&cfg, &req);
    let stale = matches!(
        &again,
        Err(CatalogError::Core(CoreError::Guard(
            GuardError::StaleReport {
                input: "prev_ledger"
            }
        )))
    );
    c.eq("second apply is StaleReport{prev_ledger}", stale, true);

    let ok = c.failed == 0;
    println!(
        "{}",
        serde_json::to_string_pretty(&json!({
            "ok": ok,
            "failed": c.failed,
            "timings": timings,
            "catalog": keep.as_ref().map(|_| work.display().to_string()),
            "checks": c.rows,
        }))
        .unwrap()
    );
    std::process::exit(i32::from(!ok));
}
