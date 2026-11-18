//! Phase 3 acceptance, core level (implementation-plan §18.10). Owner: WP-31.
//!
//! cargo run --release -p asset-core --example replay_s1 -- DIR [--twice] [--out FILE]
//!
//! Replays KayKit v5 -> v6.1 from listings only. Reads `DIR/v5.okf.ndjson` (OKF path index),
//! `DIR/v61.manifest.ndjson` (S1 hash of the v6.1 folder), `DIR/refs.ndjson` (parsed references,
//! `id` = `size:blake3`) and `DIR/subpacks.yaml` (S1 sub-pack map). No asset file, no catalog, no
//! SQLite. Every input line is untrusted data, bounded in size before parsing.
//!
//! Prints `{checks: [{name, got, expected, pass}], recorded, pass}` on stdout. `--twice` runs the
//! whole replay again and checks that both ledgers are byte-identical. `--out FILE` writes the
//! proposed v6.1 ledger bytes to FILE (keep it outside the repository).
//! Exit 0 = every check passes, 1 = a check failed, 2 = bad arguments or input.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use asset_core::clock::FixedClock;
use asset_core::group::{group_files_from_manifest, group_with_refs, subpack_lookup, GroupResult};
use asset_core::id::IdMinter;
use asset_core::ledger::guard;
use asset_core::ledger::reconcile::{
    match_files, reconcile, AssetStatus, FileClass, HashAlgo, ReconcileInput, ReconcileOutput,
};
use asset_core::ledger::write::{first_mint, FirstMintInput, LedgerSnapshot};
use asset_core::ledger::{Ledger, LedgerStatus};
use asset_core::manifest::{kind_key, Manifest, ManifestEntry, ManifestHeader, MANIFEST_FORMAT};
use asset_core::pack::PackYaml;
use asset_core::refs::{self, RefsResult};
use asset_core::relpath::RelPath;
use asset_core::rules::RulePacks;
use asset_core::subpack::{self, IdentityInput, SubpackIdentity, SubpackSignal};
use asset_core::types::{BlobHash, ContentHash, Media, PackId, Sha256Hash, SubpackId};
use serde_json::{json, Value};

const PACK: &str = "kaykit-complete";
const RULES: &str = "kaykit";
const CLOCK: &str = "2026-11-17T00:00:00Z";
/// Longest accepted input line; the data lines are a few hundred bytes.
const MAX_LINE: usize = 1 << 20;
/// Largest accepted input file.
const MAX_FILE: u64 = 256 << 20;

const DUNGEON_FOLDER: &str = "KayKit Dungeon Pack 1.1";
const DUNGEON_SLUG: &str = "kaykit-dungeon-remastered-1-1";
const MM6_FOLDER: &str = "KayKit Mystery Monthly Series 6 (1.1)";
const MM6_SLUG: &str = "kaykit-mystery-monthly-series-6-1-1";
const ADVENTURERS_V5: &str = "KayKit Adventurers 2.0/";
const RIG_ASSETS: [&str; 4] = [
    "Rig_Large_General",
    "Rig_Large_MovementBasic",
    "Rig_Medium_General",
    "Rig_Medium_MovementBasic",
];
const CHANGED_FILES: [&str; 6] = [
    "Changelog.txt",
    "License.txt",
    "contents.png",
    "extra_content1.png",
    "extra_content2.png",
    "source_content.png",
];

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut dir: Option<PathBuf> = None;
    let mut twice = false;
    let mut out: Option<PathBuf> = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--twice" => twice = true,
            "--out" => match it.next() {
                Some(f) => out = Some(PathBuf::from(f)),
                None => return usage("--out needs a file"),
            },
            s if s.starts_with("--") => return usage(&format!("unknown flag {s}")),
            s if dir.is_none() => dir = Some(PathBuf::from(s)),
            s => return usage(&format!("unexpected argument {s}")),
        }
    }
    let Some(dir) = dir else {
        return usage("DIR is required");
    };
    match main_with(&dir, twice, out.as_deref()) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(e) => {
            eprintln!("replay_s1: {e}");
            ExitCode::from(2)
        }
    }
}

fn usage(msg: &str) -> ExitCode {
    eprintln!("replay_s1: {msg}\nusage: replay_s1 DIR [--twice] [--out FILE]");
    ExitCode::from(2)
}

fn main_with(dir: &Path, twice: bool, out: Option<&Path>) -> Result<bool, String> {
    let started = Instant::now();
    let input = Input::load(dir)?;
    let run = replay(&input)?;
    let mut checks = Checks::default();
    check_run(&input, &run, &mut checks);
    if twice {
        let again = replay(&input)?;
        checks.eq(
            "twice: v5 ledger bytes identical",
            again.v5_ledger_bytes == run.v5_ledger_bytes,
            true,
        );
        checks.eq(
            "twice: proposed v6.1 ledger bytes identical",
            again.out.ledger.to_bytes() == run.out.ledger.to_bytes(),
            true,
        );
    }
    if let Some(path) = out {
        fs::write(path, run.out.ledger.to_bytes())
            .map_err(|e| format!("{}: {e}", path.display()))?;
    }
    let pass = checks.all_pass();
    let report = json!({
        "replay": "s1-core",
        "contract": 4,
        "pass": pass,
        "checks": checks.rows,
        "recorded": recorded(&run),
        "runtime_ms": started.elapsed().as_millis() as u64,
    });
    println!(
        "{}",
        serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?
    );
    Ok(pass)
}

// ---------------------------------------------------------------------------------------------
// Inputs
// ---------------------------------------------------------------------------------------------

struct Listed {
    path: RelPath,
    size: u64,
    sha256: Sha256Hash,
    blake3: Option<BlobHash>,
}

struct SlugRow {
    folder: String,
    slug: String,
    inherited: bool,
    jaccard: Option<String>,
}

struct Input {
    v5: Vec<Listed>,
    v61: Vec<Listed>,
    refs: HashMap<String, RefsResult>,
    slugs_v61: Vec<SlugRow>,
}

fn read_text(path: &Path) -> Result<String, String> {
    let name = path.display();
    let len = fs::metadata(path)
        .map_err(|e| format!("{name}: {e}"))?
        .len();
    if len > MAX_FILE {
        return Err(format!(
            "{name}: {len} bytes is over the {MAX_FILE}-byte limit"
        ));
    }
    fs::read_to_string(path).map_err(|e| format!("{name}: {e}"))
}

fn ndjson(path: &Path) -> Result<Vec<Value>, String> {
    let text = read_text(path)?;
    let mut out = Vec::new();
    for (i, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        if line.len() > MAX_LINE {
            return Err(format!("{}:{}: line too long", path.display(), i + 1));
        }
        out.push(
            serde_json::from_str(line).map_err(|e| format!("{}:{}: {e}", path.display(), i + 1))?,
        );
    }
    Ok(out)
}

fn field<'a>(v: &'a Value, k: &str, file: &str, line: usize) -> Result<&'a Value, String> {
    v.get(k)
        .ok_or_else(|| format!("{file}:{line}: missing `{k}`"))
}

fn str_field<'a>(v: &'a Value, k: &str, file: &str, line: usize) -> Result<&'a str, String> {
    field(v, k, file, line)?
        .as_str()
        .ok_or_else(|| format!("{file}:{line}: `{k}` is not a string"))
}

fn u64_field(v: &Value, k: &str, file: &str, line: usize) -> Result<u64, String> {
    field(v, k, file, line)?
        .as_u64()
        .ok_or_else(|| format!("{file}:{line}: `{k}` is not an unsigned integer"))
}

impl Input {
    fn load(dir: &Path) -> Result<Self, String> {
        let listing = |file: &str, size_key: &str, with_b3: bool| -> Result<Vec<Listed>, String> {
            let mut out = Vec::new();
            for (i, v) in ndjson(&dir.join(file))?.iter().enumerate() {
                let line = i + 1;
                let path = RelPath::parse(str_field(v, "path", file, line)?)
                    .map_err(|e| format!("{file}:{line}: path: {e}"))?;
                let sha256 = Sha256Hash::from_hex(str_field(v, "sha256", file, line)?)
                    .map_err(|e| format!("{file}:{line}: sha256: {e}"))?;
                let blake3 = if with_b3 {
                    Some(
                        BlobHash::from_hex(str_field(v, "blake3", file, line)?)
                            .map_err(|e| format!("{file}:{line}: blake3: {e}"))?,
                    )
                } else {
                    None
                };
                out.push(Listed {
                    path,
                    size: u64_field(v, size_key, file, line)?,
                    sha256,
                    blake3,
                });
            }
            Ok(out)
        };
        let v5 = listing("v5.okf.ndjson", "size_bytes", false)?;
        let v61 = listing("v61.manifest.ndjson", "size", true)?;

        let mut refs = HashMap::new();
        for (i, v) in ndjson(&dir.join("refs.ndjson"))?.iter().enumerate() {
            let id = str_field(v, "id", "refs.ndjson", i + 1)?.to_owned();
            let r: RefsResult =
                serde_json::from_value(field(v, "result", "refs.ndjson", i + 1)?.clone())
                    .map_err(|e| format!("refs.ndjson:{}: result: {e}", i + 1))?;
            if r.refs.len() > refs::MAX_REFS {
                return Err(format!("refs.ndjson:{}: too many references", i + 1));
            }
            refs.insert(id, r);
        }

        let yaml: Value = serde_saphyr::from_str(&read_text(&dir.join("subpacks.yaml"))?)
            .map_err(|e| format!("subpacks.yaml: {e}"))?;
        let rows = yaml
            .get("v6_1")
            .and_then(Value::as_array)
            .ok_or("subpacks.yaml: no `v6_1` list")?;
        let mut slugs_v61 = Vec::new();
        for r in rows {
            let s = |k: &str| r.get(k).and_then(Value::as_str).map(str::to_owned);
            let root = |x: String| if x == "<root>" { String::new() } else { x };
            slugs_v61.push(SlugRow {
                folder: root(s("folder").ok_or("subpacks.yaml: row without folder")?),
                slug: s("slug")
                    .map(|x| if x == "<root>" { "_root".to_owned() } else { x })
                    .ok_or("subpacks.yaml: row without slug")?,
                inherited: s("inherited_from").is_some(),
                jaccard: r
                    .get("jaccard")
                    .and_then(Value::as_f64)
                    .map(|j| format!("{j:.3}")),
            });
        }
        Ok(Input {
            v5,
            v61,
            refs,
            slugs_v61,
        })
    }
}

// ---------------------------------------------------------------------------------------------
// Replay
// ---------------------------------------------------------------------------------------------

struct Run {
    v5: Manifest,
    v5_ref_bearing: usize,
    v5_refs_missing: usize,
    g5: GroupResult,
    v5_ledger: Ledger,
    v5_ledger_bytes: Vec<u8>,
    v61: Manifest,
    v61_ref_bearing: usize,
    v61_refs_hits: usize,
    algo: HashAlgo,
    identity: SubpackIdentity,
    g61: GroupResult,
    out: ReconcileOutput,
    guard: Result<(), String>,
    snapshot: LedgerSnapshot,
}

fn is_ref_bearing(p: &RelPath) -> bool {
    p.ext_lower().is_some_and(|e| refs::is_ref_bearing_ext(&e))
}

fn manifest(
    version: &str,
    seq: u64,
    hashes: &[&str],
    source: &str,
    entries: Vec<ManifestEntry>,
    ignored: u64,
) -> Result<Manifest, String> {
    Ok(Manifest {
        header: ManifestHeader {
            format: MANIFEST_FORMAT,
            pack: PACK.parse().map_err(|e| format!("{e}"))?,
            version: version.parse().map_err(|e| format!("{e}"))?,
            seq,
            hashes: hashes.iter().map(|h| (*h).to_owned()).collect(),
            files: entries.len() as u64,
            bytes: entries.iter().map(|e| e.size).sum(),
            ignored,
            source: source.to_owned(),
            created: String::new(),
            subpacks: BTreeMap::new(),
            subpack_signals: BTreeMap::new(),
        },
        entries,
        unreadable: 0,
    })
}

/// Entries in path order; a duplicate path is an input error.
fn sorted_entries(mut entries: Vec<ManifestEntry>) -> Result<Vec<ManifestEntry>, String> {
    entries.sort_by(|a, b| a.path.as_str().as_bytes().cmp(b.path.as_str().as_bytes()));
    if let Some(w) = entries.windows(2).find(|w| w[0].path == w[1].path) {
        return Err(format!("duplicate path {}", w[0].path));
    }
    Ok(entries)
}

fn replay(input: &Input) -> Result<Run, String> {
    let rules = RulePacks::embedded()
        .resolve(RULES)
        .map_err(|e| e.to_string())?;
    let clock = FixedClock(CLOCK.to_owned());
    let pack: PackId = PACK.parse().map_err(|e| format!("{e}"))?;
    let mut pack_yaml = PackYaml::new(pack);
    pack_yaml.rules = Some(RULES.to_owned());
    pack_yaml.hashes = vec!["blake3".to_owned(), "sha256".to_owned()];
    pack_yaml.ignore = vec!["*.url".to_owned()];
    let ignore = globset::Glob::new("*.url")
        .map_err(|e| e.to_string())?
        .compile_matcher();

    // References, keyed by `size:blake3`; v6.1 SHA-256 -> `size:blake3` for borrowing.
    let by_sha: HashMap<Sha256Hash, String> = input
        .v61
        .iter()
        .filter_map(|f| {
            f.blake3
                .map(|b| (f.sha256, format!("{}:{}", f.size, b.to_hex())))
        })
        .collect();

    // ---- v5: listing, seq 1, SHA-256 only
    let mut v5_ignored = 0u64;
    let mut v5_entries = Vec::with_capacity(input.v5.len());
    for f in &input.v5 {
        if ignore.is_match(f.path.as_str()) {
            v5_ignored += 1;
            continue;
        }
        v5_entries.push(ManifestEntry {
            path: f.path.clone(),
            size: f.size,
            blake3: None,
            sha256: Some(f.sha256),
            kind: kind_key(&f.path),
        });
    }
    let mut v5 = manifest(
        "5.0.0",
        1,
        &["sha256"],
        "import",
        sorted_entries(v5_entries)?,
        v5_ignored,
    )?;
    subpack::first_release(&v5.entries).apply_to(&mut v5.header);
    let v5_ref_bearing = v5
        .entries
        .iter()
        .filter(|e| is_ref_bearing(&e.path))
        .count();
    let mut v5_refs_missing = 0usize;
    let g5 = group_with_refs(
        &group_files_from_manifest(&v5),
        &subpack_lookup(&v5),
        &rules,
        &mut |f| {
            let found = match f.hash {
                Some(ContentHash::Sha256(h)) => by_sha.get(&h).and_then(|id| input.refs.get(id)),
                _ => None,
            };
            Ok(found.cloned().unwrap_or_else(|| {
                v5_refs_missing += 1;
                RefsResult::default()
            }))
        },
    );
    let v5_ledger = first_mint(FirstMintInput {
        groups: &g5,
        manifest: &v5,
        pack_yaml: &pack_yaml,
        clock: &clock,
        minter: &mut IdMinter::seeded(1),
        id_taken: &|_| false,
        handle_issued: &|_| false,
    })
    .map_err(|e| format!("v5 first mint: {e}"))?;
    let v5_ledger_bytes = v5_ledger.to_bytes();
    let snapshot = LedgerSnapshot {
        hash: BlobHash::of(&v5_ledger_bytes),
        ledger: v5_ledger.clone(),
    };

    // ---- v6.1: seq 2, BLAKE3 and SHA-256, `*.url` ignored
    let mut v61_ignored = 0u64;
    let mut v61_entries = Vec::with_capacity(input.v61.len());
    for f in &input.v61 {
        if ignore.is_match(f.path.as_str()) {
            v61_ignored += 1;
            continue;
        }
        v61_entries.push(ManifestEntry {
            path: f.path.clone(),
            size: f.size,
            blake3: f.blake3,
            sha256: Some(f.sha256),
            kind: kind_key(&f.path),
        });
    }
    let mut v61 = manifest(
        "6.1.0",
        2,
        &["blake3", "sha256"],
        "scan",
        sorted_entries(v61_entries)?,
        v61_ignored,
    )?;
    let algo = HashAlgo::common(&v5.header, &v61.header).map_err(|e| e.to_string())?;
    // `slugs_in_use` without a catalog folder: the v5 header plus every v5 ledger line.
    let used: BTreeSet<SubpackId> = v5
        .header
        .subpacks
        .values()
        .cloned()
        .chain(v5_ledger.entries.iter().map(|e| e.subpack.clone()))
        .collect();
    let identity = subpack::identify(&IdentityInput {
        prev: &v5,
        next: &v61.entries,
        algo,
        used: &used,
    })
    .map_err(|e| format!("identify: {e}"))?;
    identity.apply_to(&mut v61.header);
    let v61_ref_bearing = v61
        .entries
        .iter()
        .filter(|e| is_ref_bearing(&e.path))
        .count();
    let mut v61_refs_hits = 0usize;
    let g61 = group_with_refs(
        &group_files_from_manifest(&v61),
        &subpack_lookup(&v61),
        &rules,
        &mut |f| {
            let found = match f.hash {
                Some(ContentHash::B3(b)) => input.refs.get(&format!("{}:{}", f.size, b.to_hex())),
                _ => None,
            };
            Ok(match found {
                Some(r) => {
                    v61_refs_hits += 1;
                    r.clone()
                }
                None => RefsResult::default(),
            })
        },
    );

    let ids: HashSet<String> = v5_ledger.entries.iter().map(|e| e.id.to_string()).collect();
    let handles: HashSet<String> = v5_ledger
        .entries
        .iter()
        .flat_map(|e| std::iter::once(&e.handle).chain(&e.old_handles))
        .map(|h| h.to_string())
        .collect();
    let out = reconcile(ReconcileInput {
        prev: &snapshot,
        prev_manifest: &v5,
        next_manifest: &v61,
        groups: &g61,
        pack_yaml: &pack_yaml,
        clock: &clock,
        minter: &mut IdMinter::seeded(2),
        id_taken: &|id| ids.contains(id.as_str()),
        handle_issued: &|h| handles.contains(h),
    })
    .map_err(|e| format!("reconcile: {e}"))?;
    let guard = guard::check_transition(Some(&snapshot), &out.ledger).map_err(|e| e.to_string());
    Ok(Run {
        v5,
        v5_ref_bearing,
        v5_refs_missing,
        g5,
        v5_ledger,
        v5_ledger_bytes,
        v61,
        v61_ref_bearing,
        v61_refs_hits,
        algo,
        identity,
        g61,
        out,
        guard,
        snapshot,
    })
}

// ---------------------------------------------------------------------------------------------
// Checks (§18.10, rows "v5 release" to "Reclassify")
// ---------------------------------------------------------------------------------------------

#[derive(Default)]
struct Checks {
    rows: Vec<Value>,
}

impl Checks {
    fn eq<T: serde::Serialize + PartialEq>(&mut self, name: &str, got: T, expected: T) {
        let pass = got == expected;
        self.rows.push(json!({
            "name": name, "got": got, "expected": expected, "pass": pass,
        }));
    }
    fn all_pass(&self) -> bool {
        self.rows.iter().all(|r| r["pass"] == Value::Bool(true))
    }
}

fn check_run(input: &Input, run: &Run, c: &mut Checks) {
    let model = |g: &GroupResult| g.assets.iter().filter(|a| a.media == Media::Model).count();

    // v5 release
    c.eq("v5: files", run.v5.entries.len(), 27_801);
    c.eq("v5: ignored", run.v5.header.ignored, 0);
    c.eq(
        "v5: hashes",
        run.v5.header.hashes.clone(),
        vec!["sha256".to_owned()],
    );
    c.eq("v5: reference-bearing files", run.v5_ref_bearing, 13_611);
    c.eq(
        "v5: references found",
        run.v5_ref_bearing - run.v5_refs_missing,
        13_611,
    );
    c.eq("v5: refs_missing", run.v5_refs_missing, 0);
    c.eq("v5: assets", run.g5.assets.len(), 5_512);
    c.eq("v5: model assets", model(&run.g5), 4_715);
    c.eq("v5: ledger lines", run.v5_ledger.entries.len(), 5_512);

    // v6.1 release
    c.eq("v6.1: files", run.v61.entries.len(), 28_210);
    c.eq("v6.1: ignored (.url)", run.v61.header.ignored, 10);
    c.eq("v6.1: reference-bearing files", run.v61_ref_bearing, 13_751);
    c.eq("v6.1: references found", run.v61_refs_hits, 13_751);
    c.eq("v6.1: assets", run.g61.assets.len(), 5_666);
    c.eq("v6.1: model assets", model(&run.g61), 4_778);

    // Compared hash
    c.eq("compared hash", run.algo.name(), "sha256");

    // Sub-packs
    let d = &run.identity.decisions;
    let non_root = d.iter().filter(|x| !x.folder.is_empty()).count();
    let has_root = d
        .iter()
        .any(|x| x.folder.is_empty() && x.slug.as_str() == "_root");
    c.eq(
        "sub-packs: folders (plus _root)",
        (non_root, has_root),
        (22, true),
    );
    let got_rows: Vec<String> = d
        .iter()
        .map(|x| {
            let inherited = matches!(x.signal, SubpackSignal::Blob(_) | SubpackSignal::Keys(_));
            let j = if x.folder.is_empty() {
                "-".to_owned()
            } else {
                x.best_blob
                    .as_ref()
                    .map_or("-".to_owned(), |(_, s)| format!("{:.3}", s.value()))
            };
            format!("{} | {} | {} | {}", x.folder, x.slug, inherited, j)
        })
        .collect();
    let mut want_rows: Vec<(String, String)> = input
        .slugs_v61
        .iter()
        .map(|r| {
            (
                r.folder.clone(),
                format!(
                    "{} | {} | {} | {}",
                    r.folder,
                    r.slug,
                    r.inherited,
                    r.jaccard.clone().unwrap_or_else(|| "-".to_owned())
                ),
            )
        })
        .collect();
    want_rows.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
    let want_rows: Vec<String> = want_rows.into_iter().map(|(_, r)| r).collect();
    let mismatched: Vec<&String> = got_rows.iter().filter(|r| !want_rows.contains(r)).collect();
    c.eq(
        "sub-packs: folder, slug, inherited, jaccard equal subpacks.yaml v6_1",
        mismatched.is_empty() && got_rows.len() == want_rows.len(),
        true,
    );
    let signals = run.identity.signals();
    let blob_n = |text: &str| signals.values().filter(|s| s.as_str() == text).count();
    let by_content = d
        .iter()
        .filter(|x| matches!(x.signal, SubpackSignal::Blob(_)))
        .count();
    c.eq("sub-packs: inherited by content", by_content, 21);
    c.eq("sub-packs: blob:1.000", blob_n("blob:1.000"), 20);
    let dungeon = run.identity.get(DUNGEON_FOLDER);
    c.eq(
        "sub-packs: Dungeon Pack 1.1",
        dungeon.map(|x| (x.slug.to_string(), x.signal.header_text())),
        Some((DUNGEON_SLUG.to_owned(), Some("blob:0.975".to_owned()))),
    );
    let mm6 = run.identity.get(MM6_FOLDER);
    c.eq(
        "sub-packs: Mystery Monthly Series 6 (1.1)",
        mm6.map(|x| {
            (
                x.slug.to_string(),
                x.signal.header_text(),
                x.best_blob
                    .as_ref()
                    .map(|(_, s)| format!("{:.3}", s.value())),
            )
        }),
        Some((
            MM6_SLUG.to_owned(),
            Some("new".to_owned()),
            Some("0.022".to_owned()),
        )),
    );
    let keys_used = d
        .iter()
        .filter(|x| matches!(x.signal, SubpackSignal::Keys(_)))
        .count();
    c.eq("sub-packs: structure signal used", keys_used, 0);

    // Files
    let f = &run.out.files.counts;
    c.eq("files: unchanged", f.unchanged, 25_102);
    c.eq("files: moved_same_key", f.moved_same_key, 2_678);
    c.eq("files: moved_blob_only", f.moved_blob_only, 1);
    c.eq("files: changed", f.changed, 6);
    c.eq("files: new", f.new, 423);
    c.eq("files: removed", f.removed, 14);
    let sum = f.unchanged + f.moved_same_key + f.moved_blob_only + f.changed + f.new;
    c.eq("files: sum", sum, 28_210);
    c.eq("files: claimed + removed", sum - f.new + f.removed, 27_801);
    let olds: Vec<&RelPath> = run
        .out
        .files
        .matches
        .iter()
        .filter_map(|m| m.old.as_ref())
        .collect();
    let distinct: HashSet<&RelPath> = olds.iter().copied().collect();
    c.eq(
        "files: no old file on two new paths",
        distinct.len() == olds.len(),
        true,
    );
    c.eq(
        "files: match_files alone gives the same counts",
        match_files(&run.v5, &run.v61).map(|m| m.counts).ok(),
        Some(*f),
    );

    // Assets
    let a = &run.out.counts;
    c.eq("assets: unchanged", a.unchanged, 4_854);
    c.eq("assets: moved", a.moved, 638);
    c.eq("assets: changed", a.changed, 6);
    c.eq("assets: new", a.new, 168);
    c.eq("assets: tombstoned", a.tombstoned, 14);
    c.eq("assets: revived", a.revived, 0);
    c.eq(
        "assets: unchanged + moved + changed + new",
        a.unchanged + a.moved + a.changed + a.new,
        5_666,
    );
    c.eq(
        "assets: unchanged + moved + changed + tombstoned",
        a.unchanged + a.moved + a.changed + a.tombstoned,
        5_512,
    );

    // Models
    let changes = &run.out.changes;
    let tomb_models = changes
        .iter()
        .filter(|x| x.status == AssetStatus::Tombstoned && x.media == "model")
        .count();
    c.eq("models: tombstoned", tomb_models, 0);
    let new_models: Vec<_> = changes
        .iter()
        .filter(|x| x.status == AssetStatus::New && x.media == "model")
        .collect();
    c.eq("models: new", new_models.len(), 63);
    c.eq(
        "models: every new model asset is in the MM6 sub-pack",
        new_models.iter().all(|x| x.subpack.as_str() == MM6_SLUG),
        true,
    );
    let line = |id: &asset_core::types::AssetId| {
        run.out
            .ledger
            .entries
            .iter()
            .find(|e| &e.id == id)
            .expect("every change has a ledger line")
    };
    let adventurers_v5: HashSet<Sha256Hash> = run
        .v5
        .entries
        .iter()
        .filter(|e| e.path.as_str().starts_with(ADVENTURERS_V5))
        .filter_map(|e| e.sha256)
        .collect();
    let mut rigs: Vec<String> = Vec::new();
    for x in &new_models {
        let e = line(&x.id);
        if !RIG_ASSETS.contains(&e.name.as_str()) {
            continue;
        }
        let formats: Vec<&str> = e.reps.keys().map(String::as_str).collect();
        let bytes_in_v5 = e.reps.values().all(|r| {
            RelPath::parse(&r.p)
                .ok()
                .and_then(|p| run.v61.get(&p))
                .and_then(|m| m.sha256)
                .is_some_and(|s| adventurers_v5.contains(&s))
        });
        rigs.push(format!(
            "{} {} {}",
            e.name,
            formats.join("+"),
            if bytes_in_v5 {
                "bytes-in-v5-adventurers"
            } else {
                "bytes-not-in-v5"
            }
        ));
    }
    rigs.sort();
    let want_rigs: Vec<String> = RIG_ASSETS
        .iter()
        .map(|n| format!("{n} fbx+gltf bytes-in-v5-adventurers"))
        .collect();
    c.eq(
        "models: the 4 MM6 rig-animation assets are new",
        rigs,
        want_rigs,
    );

    // Changed
    let mut changed_files: Vec<String> = changes
        .iter()
        .filter(|x| x.status == AssetStatus::Changed)
        .map(|x| {
            let e = line(&x.id);
            let p = e.reps.values().next().map_or("", |r| r.p.as_str());
            format!(
                "{} ({}, {} rep)",
                p.rsplit('/').next().unwrap_or(p),
                e.media,
                e.reps.len()
            )
        })
        .collect();
    changed_files.sort();
    let mut want_changed: Vec<String> = CHANGED_FILES
        .iter()
        .map(|n| {
            let media = if n.ends_with(".png") {
                "image"
            } else {
                "document"
            };
            format!("{n} ({media}, 1 rep)")
        })
        .collect();
    want_changed.sort();
    c.eq(
        "changed: the 6 standalone assets",
        changed_files,
        want_changed,
    );
    let dungeon_contents = changes.iter().any(|x| {
        x.status == AssetStatus::Changed
            && x.subpack.as_str() == DUNGEON_SLUG
            && x.key.ends_with("contents.png")
    });
    c.eq("changed: contents.png is Dungeon's", dungeon_contents, true);

    // Tombstoned
    let tomb: Vec<_> = changes
        .iter()
        .filter(|x| x.status == AssetStatus::Tombstoned)
        .collect();
    c.eq(
        "tombstoned: 14 Dungeon images",
        (
            tomb.len(),
            tomb.iter()
                .all(|x| x.subpack.as_str() == DUNGEON_SLUG && x.media == "image"),
        ),
        (14, true),
    );
    let dungeon_tally = run
        .out
        .subpacks
        .iter()
        .find(|t| t.slug.as_str() == DUNGEON_SLUG)
        .map(|t| (t.tombstoned, t.active_before));
    c.eq("gate: Dungeon tally", dungeon_tally, Some((14, 327)));
    c.eq("gate: no gate fires", run.out.blocking().len(), 0);

    // Reclassify
    c.eq("reclassify", run.out.reclassify.len(), 174);

    // Ledger
    c.eq("ledger: guard::check_transition", run.guard.clone(), Ok(()));
    let h = &run.out.ledger.header;
    c.eq(
        "ledger: header release, seq, prev",
        (h.release.to_string(), h.seq, h.prev.map(|p| p.to_string())),
        ("6.1.0".to_owned(), 2, Some(run.snapshot.hash.to_string())),
    );
    c.eq(
        "ledger: lines (active, tombstoned)",
        (h.assets, h.active, h.tombstoned),
        (5_680, 5_666, 14),
    );
    let tomb_keep_sha = run
        .out
        .ledger
        .entries
        .iter()
        .filter(|e| e.status == LedgerStatus::Tombstoned)
        .all(|e| {
            e.reps
                .values()
                .all(|r| matches!(r.h, ContentHash::Sha256(_)))
        });
    c.eq(
        "ledger: tombstoned lines keep sha256 h",
        tomb_keep_sha,
        true,
    );
}

fn recorded(run: &Run) -> Value {
    let handle_changes: Vec<Value> = run
        .out
        .changes
        .iter()
        .filter_map(|x| {
            x.old_handle
                .as_ref()
                .map(|o| json!({"id": x.id, "from": o, "to": x.handle}))
        })
        .collect();
    let subpack_new = run
        .identity
        .decisions
        .iter()
        .filter(|x| x.signal == SubpackSignal::New)
        .count();
    let moved_blob_only: Vec<Value> = run
        .out
        .files
        .matches
        .iter()
        .filter(|m| m.class == FileClass::MovedBlobOnly)
        .map(|m| json!({"path": m.path, "old": m.old}))
        .collect();
    json!({
        "file_counts": run.out.files.counts,
        "asset_counts": run.out.counts,
        "handle_changes": handle_changes,
        "subpack_new": subpack_new,
        "subpack_signals": run.identity.signals(),
        "moved_blob_only": moved_blob_only,
        "minted": run.out.minted.len(),
        "v5_ledger_b3": run.snapshot.hash.to_string(),
        "v61_ledger_b3": BlobHash::of(&run.out.ledger.to_bytes()).to_string(),
    })
}
