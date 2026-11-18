//! `report.json` and the `pack diff` output: serde shapes and text rendering. Owner: WP-32.
//! Contract: implementation-plan §5.7, as amended by §18 (contract v4).
//!
//! Field declaration order is the serialized key order. The report is machine-local (it lives in
//! the staging folder and may name absolute project and source folders); it is never committed.
//! `--apply` trusts only the `inputs` digests and the staged bytes, never the counts or the
//! `attention` text (§18.7).

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

use asset_core::error::GuardError;
use asset_core::index::build::{packs_dir, LEDGER_NAME};
use asset_core::ledger::reconcile::{
    ledger_release_summary, match_files, AssetCounts, AssetStatus, FileClass, FileCounts, HashAlgo,
};
use asset_core::ledger::write::manifest_path;
use asset_core::ledger::Ledger;
use asset_core::manifest::Manifest;
use asset_core::types::{PackId, ReleaseVersion};
use asset_core::CoreError;
use serde::{Deserialize, Serialize};

use crate::config::Config;
use crate::reader::map_data;
use crate::CatalogError;

/// Largest `report.json` read (a report lists IDs and impact lines, never file contents).
const MAX_REPORT_BYTES: u64 = 256 * 1024 * 1024;

fn manifest_err(file: &str, msg: String) -> CoreError {
    CoreError::Manifest {
        file: file.to_owned(),
        line: 1,
        msg,
    }
}

fn read_bounded(path: &Path) -> Result<Vec<u8>, CatalogError> {
    let named = |e: std::io::Error| {
        CatalogError::Io(std::io::Error::new(
            e.kind(),
            format!("report {}: {e}", path.display()),
        ))
    };
    let len = std::fs::metadata(path).map_err(named)?.len();
    if len > MAX_REPORT_BYTES {
        return Err(CatalogError::Invalid(format!(
            "{} is larger than {MAX_REPORT_BYTES} bytes: not a report",
            path.display()
        )));
    }
    std::fs::read(path).map_err(named)
}

/// Left-aligned label, right-aligned number rows.
fn table(out: &mut String, title: &str, rows: &[(&str, usize)]) {
    let w = rows.iter().map(|(k, _)| k.len()).max().unwrap_or(0);
    let nw = rows
        .iter()
        .map(|(_, n)| n.to_string().len())
        .max()
        .unwrap_or(1);
    let _ = writeln!(out, "{title}");
    for (k, n) in rows {
        let _ = writeln!(out, "  {k:<w$}  {n:>nw$}");
    }
}

/// `report` value written and the highest one read.
pub const REPORT_FORMAT: u32 = 1;

/// `pack diff` output version (`diff` key).
pub const DIFF_FORMAT: u32 = 1;

/// The `tool` input: `assetarium-cli <crate version> contract <contract_version>`.
pub const CONTRACT_VERSION: u32 = 4;

/// `assetarium-cli 0.1.0 contract 4` for this build.
pub fn tool_string() -> String {
    format!(
        "assetarium-cli {} contract {CONTRACT_VERSION}",
        env!("CARGO_PKG_VERSION")
    )
}

/// What staged the report.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReportKind {
    /// `pack update`: a new release.
    Update,
    /// `pack regroup`: the current release under the current rules (`from` = `to`).
    Regroup,
}

/// Where the new release's files came from (machine-local; used by `--relink`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReportSource {
    /// `folder` (`--from DIR`), `listing` (`--from-manifest FILE`) or `catalog` (regroup).
    pub kind: String,
    /// Absolute folder or listing file as given, canonicalized; empty for `catalog`.
    pub path: String,
}

/// BLAKE3 digests (`b3:` + hex) the report was staged against (§5.7 `inputs`, §18.7). Each key
/// is the `input` named by `GuardError::StaleReport`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReportInputs {
    /// `packs/<p>/assets.ndjson` bytes.
    pub prev_ledger: String,
    /// The committed manifest named by `from`.
    pub prev_manifest: String,
    /// Staged `manifest.ndjson`.
    pub manifest: String,
    /// Staged `ledger.ndjson`.
    pub ledger: String,
    /// `RulePack::digest` of the effective rule pack.
    pub rules: String,
    /// `packs/<p>/pack.yaml` bytes.
    pub pack_yaml: String,
    /// `taxonomy.yaml` bytes, or the literal `absent`.
    pub taxonomy: String,
    /// [`tool_string`].
    pub tool: String,
}

/// §5.7 `files`: the file classes, then what the scan or listing skipped.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileTally {
    pub unchanged: usize,
    pub moved_same_key: usize,
    pub moved_blob_only: usize,
    pub changed: usize,
    pub new: usize,
    pub removed: usize,
    pub ignored: usize,
    pub unindexable: usize,
    pub unreadable: usize,
    pub key_collision: usize,
    /// Reference-bearing files whose references were not available (listing sources only; any
    /// non-zero value needed `--allow-missing-refs`). Contract v4.
    pub refs_missing: usize,
}

impl FileTally {
    /// The six class counts from reconcile; the caller fills the scan or listing counts.
    pub fn from_classes(classes: &FileCounts) -> Self {
        FileTally {
            unchanged: classes.unchanged,
            moved_same_key: classes.moved_same_key,
            moved_blob_only: classes.moved_blob_only,
            changed: classes.changed,
            new: classes.new,
            removed: classes.removed,
            ..FileTally::default()
        }
    }
}

/// §5.7 `subpacks[].assets`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubpackAssets {
    pub tombstoned: usize,
    pub active_before: usize,
}

/// One line per previous sub-pack and per new folder, in slug order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubpackLine {
    /// Top folder in the new release; `null` when no folder carries the slug any more.
    pub folder: Option<String>,
    pub slug: String,
    /// `blob:0.975`, `keys:0.940`, `new`, `root`, or `gone` (slug not in the new release).
    pub signal: String,
    pub assets: SubpackAssets,
}

/// One registered project's locked asset that this release affects (§18.8).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImpactLine {
    /// Absolute project folder as registered (machine-local).
    pub project: String,
    pub asset: String,
    /// `moved`, `changed`, `tombstoned` (and `revived`, never for a locked ID in practice).
    pub status: AssetStatus,
    /// The locked format.
    pub format: String,
}

/// Machine-readable reason of an attention item (contract v4); `reason` is the human text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttentionCode {
    /// Blocking: more than 20% of a sub-pack's active assets tombstoned.
    TombstoneGate,
    /// A representation format disappeared from a carried asset.
    RepresentationLost,
    /// A carried asset's current handle changed (old one kept in `old_handles`).
    HandleChanged,
    /// A previous sub-pack has no folder in the new release.
    SubpackGone,
    /// A new sub-pack slug was minted.
    SubpackNew,
    /// Reference-bearing files without references (listing source, `--allow-missing-refs`).
    RefsMissing,
    /// A registered project folder or its `assets.lock` could not be read.
    ProjectUnreadable,
}

/// §5.7 `attention[]`. Blocking items first, then the rest; each group in slug, then ID order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttentionItem {
    pub blocking: bool,
    pub code: AttentionCode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subpack: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset: Option<String>,
    pub reason: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// `staging/<pack>/<version>/report.json` and `pack update --json` stdout (§5.7, §18.7).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateReport {
    pub report: u32,
    pub kind: ReportKind,
    pub pack: String,
    pub from: String,
    pub to: String,
    /// `seq` of the staged release (equal to the previous one for a regroup).
    pub seq: u64,
    pub source: ReportSource,
    pub inputs: ReportInputs,
    pub files: FileTally,
    pub assets: AssetCounts,
    pub subpacks: Vec<SubpackLine>,
    /// New, changed and revived IDs, sorted.
    pub reclassify: Vec<String>,
    pub impact: Vec<ImpactLine>,
    pub attention: Vec<AttentionItem>,
}

impl UpdateReport {
    /// Slugs of blocking `tombstone_gate` items (display only; `--apply` recomputes them).
    pub fn blocking_subpacks(&self) -> Vec<&str> {
        self.attention
            .iter()
            .filter(|a| a.blocking && a.code == AttentionCode::TombstoneGate)
            .filter_map(|a| a.subpack.as_deref())
            .collect()
    }

    /// Parse `report.json`; refuses a higher `report` (`GuardError::NewerFormat`).
    pub fn read(path: &Path) -> Result<UpdateReport, CatalogError> {
        let name = path.display().to_string();
        let bytes = read_bounded(path)?;
        let value: serde_json::Value = serde_json::from_slice(&bytes)
            .map_err(|e| CatalogError::Core(manifest_err(&name, format!("report: {e}"))))?;
        let found = value
            .get("report")
            .and_then(serde_json::Value::as_u64)
            .ok_or_else(|| {
                CatalogError::Core(manifest_err(&name, "not a report (no `report` key)".into()))
            })?;
        if found > u64::from(REPORT_FORMAT) {
            return Err(CatalogError::Core(
                GuardError::NewerFormat {
                    file: name,
                    found: u32::try_from(found).unwrap_or(u32::MAX),
                    supported: REPORT_FORMAT,
                }
                .into(),
            ));
        }
        serde_json::from_value(value)
            .map_err(|e| CatalogError::Core(manifest_err(&name, format!("report: {e}"))))
    }

    /// Canonical bytes: compact JSON, one line, LF. Deterministic for identical input.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = serde_json::to_vec(self).expect("report serializes");
        out.push(b'\n');
        out
    }

    /// Text output (§5.7): the counts table, then blocking items, then the rest.
    pub fn render_text(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(
            out,
            "pack {}: {} -> {} (seq {}, {}, source {})",
            self.pack,
            self.from,
            self.to,
            self.seq,
            match self.kind {
                ReportKind::Update => "update",
                ReportKind::Regroup => "regroup",
            },
            self.source.kind
        );
        let f = &self.files;
        table(
            &mut out,
            "Files",
            &[
                ("unchanged", f.unchanged),
                ("moved_same_key", f.moved_same_key),
                ("moved_blob_only", f.moved_blob_only),
                ("changed", f.changed),
                ("new", f.new),
                ("removed", f.removed),
                ("ignored", f.ignored),
                ("unindexable", f.unindexable),
                ("unreadable", f.unreadable),
                ("key_collision", f.key_collision),
                ("refs_missing", f.refs_missing),
            ],
        );
        let a = &self.assets;
        table(
            &mut out,
            "Assets",
            &[
                ("unchanged", a.unchanged),
                ("moved", a.moved),
                ("changed", a.changed),
                ("new", a.new),
                ("tombstoned", a.tombstoned),
                ("revived", a.revived),
            ],
        );
        let _ = writeln!(
            out,
            "Sub-packs: {}   reclassify: {}   impact lines: {}",
            self.subpacks.len(),
            self.reclassify.len(),
            self.impact.len()
        );
        let blocking: Vec<&AttentionItem> = self.attention.iter().filter(|a| a.blocking).collect();
        if !blocking.is_empty() {
            let _ = writeln!(out, "Blocking ({}):", blocking.len());
            for a in blocking {
                let _ = writeln!(out, "  {}", attention_line(a));
            }
        }
        let rest: Vec<&AttentionItem> = self.attention.iter().filter(|a| !a.blocking).collect();
        if !rest.is_empty() {
            let _ = writeln!(out, "Attention ({}):", rest.len());
            for a in rest {
                let _ = writeln!(out, "  {}", attention_line(a));
            }
        }
        if !self.impact.is_empty() {
            let _ = writeln!(out, "Impact ({}):", self.impact.len());
            for i in &self.impact {
                let _ = writeln!(
                    out,
                    "  {} {} {} in {}",
                    i.asset,
                    i.status.as_str(),
                    i.format,
                    i.project
                );
            }
        }
        out
    }
}

fn attention_line(a: &AttentionItem) -> String {
    let who = a
        .asset
        .as_deref()
        .or(a.subpack.as_deref())
        .map(|w| format!(" {w}"))
        .unwrap_or_default();
    let detail = a
        .detail
        .as_deref()
        .map(|d| format!(" ({d})"))
        .unwrap_or_default();
    let code = serde_json::to_value(a.code)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default();
    format!("{code}{who}: {}{detail}", a.reason)
}

/// `pack diff --json` (§5.7 [M5], §18.9).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffReport {
    pub diff: u32,
    pub pack: String,
    pub from: String,
    pub to: String,
    /// The hash the two manifests were compared by.
    pub algo: HashAlgo,
    pub files: FileCounts,
    /// Every non-`unchanged` new file, then every removed old file, each in path order.
    pub changes: Vec<DiffLine>,
    /// Sub-pack slugs per folder in `to` (from its manifest header) and the slugs of `from` that
    /// `to` no longer has.
    pub subpacks: Vec<DiffSubpack>,
    /// Only with `--assets` and only for current-1 -> current (§5.7 [M5]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assets: Option<DiffAssets>,
}

/// One changed file. `class` is `removed` for an unclaimed old file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffLine {
    pub class: DiffClass,
    /// New path; `null` for `removed`.
    pub path: Option<String>,
    /// Claimed old path; `null` for `new`.
    pub old: Option<String>,
}

/// `FileClass` plus `removed`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiffClass {
    MovedSameKey,
    MovedBlobOnly,
    Changed,
    New,
    Removed,
}

impl DiffClass {
    /// `None` for `FileClass::Unchanged` (not listed).
    pub fn from_file_class(c: FileClass) -> Option<DiffClass> {
        match c {
            FileClass::Unchanged => None,
            FileClass::MovedSameKey => Some(DiffClass::MovedSameKey),
            FileClass::MovedBlobOnly => Some(DiffClass::MovedBlobOnly),
            FileClass::Changed => Some(DiffClass::Changed),
            FileClass::New => Some(DiffClass::New),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffSubpack {
    /// Folder in `to`; `null` for a slug of `from` that `to` does not have.
    pub folder: Option<String>,
    pub slug: String,
    /// The `to` header's `subpack_signals` value; `gone` for a dropped slug.
    pub signal: String,
}

/// Asset-level summary from ledger fields (`ledger_release_summary`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffAssets {
    pub new: usize,
    pub changed: usize,
    pub tombstoned: usize,
    /// Every other active asset (unchanged, moved, revived: the ledger alone cannot tell them apart).
    pub carried: usize,
}

impl DiffReport {
    /// Text output: counts table, then the change lines.
    pub fn render_text(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(
            out,
            "pack {}: {} -> {} (compared by {})",
            self.pack,
            self.from,
            self.to,
            self.algo.name()
        );
        let f = &self.files;
        table(
            &mut out,
            "Files",
            &[
                ("unchanged", f.unchanged),
                ("moved_same_key", f.moved_same_key),
                ("moved_blob_only", f.moved_blob_only),
                ("changed", f.changed),
                ("new", f.new),
                ("removed", f.removed),
            ],
        );
        if let Some(a) = &self.assets {
            table(
                &mut out,
                "Assets",
                &[
                    ("new", a.new),
                    ("changed", a.changed),
                    ("tombstoned", a.tombstoned),
                    ("carried", a.carried),
                ],
            );
        }
        if !self.subpacks.is_empty() {
            let _ = writeln!(out, "Sub-packs ({}):", self.subpacks.len());
            for s in &self.subpacks {
                let _ = writeln!(
                    out,
                    "  {}  {}  {}",
                    s.slug,
                    s.signal,
                    s.folder.as_deref().unwrap_or("-")
                );
            }
        }
        if !self.changes.is_empty() {
            let _ = writeln!(out, "Changes ({}):", self.changes.len());
            for c in &self.changes {
                let class = serde_json::to_value(c.class)
                    .ok()
                    .and_then(|v| v.as_str().map(str::to_owned))
                    .unwrap_or_default();
                match (&c.path, &c.old) {
                    (Some(p), Some(o)) if p != o => {
                        let _ = writeln!(out, "  {class}  {p}  (was {o})");
                    }
                    (Some(p), _) => {
                        let _ = writeln!(out, "  {class}  {p}");
                    }
                    (None, Some(o)) => {
                        let _ = writeln!(out, "  {class}  {o}");
                    }
                    (None, None) => {}
                }
            }
        }
        out
    }
}

/// `pack diff <pack> <a> <b> [--assets]` (§5.7 [M5], §18.9): file level between any two committed
/// manifests; no pack file is opened, no lock is taken, nothing is written. With `assets`, the
/// ledger-derived summary, only when `b` is the current release and `a` the committed release
/// just before it (`Invalid`, exit 2, otherwise). A release that is not committed is `NotFound`.
///
/// (Addition by WP-32 to the frozen `update::report` surface: the producer of [`DiffReport`].)
pub fn diff(
    cfg: &Config,
    pack: &PackId,
    a: &ReleaseVersion,
    b: &ReleaseVersion,
    assets: bool,
) -> Result<DiffReport, CatalogError> {
    let catalog = cfg.catalog()?.to_path_buf();
    let pack_dir = packs_dir(&catalog).join(pack.as_str());
    let snapshot = Ledger::read_snapshot_opt(&pack_dir.join(LEDGER_NAME))
        .map_err(map_data)?
        .ok_or_else(|| CatalogError::NotFound(format!("pack {pack} is not in this catalog")))?;
    let current_seq = u64::from(snapshot.ledger.header.seq);
    let load = |v: &ReleaseVersion| -> Result<Manifest, CatalogError> {
        let path = manifest_path(&pack_dir, v);
        let m = match Manifest::read(&path) {
            Ok(m) => m,
            Err(CoreError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(CatalogError::NotFound(format!(
                    "pack {pack} has no release {v}"
                )))
            }
            Err(e) => return Err(map_data(e)),
        };
        if m.header.seq > current_seq {
            return Err(CatalogError::NotFound(format!(
                "release {v} of pack {pack} is not committed (pending manifest)"
            )));
        }
        Ok(m)
    };
    let ma = load(a)?;
    let mb = load(b)?;
    if ma.header.seq >= mb.header.seq {
        return Err(CatalogError::Invalid(format!(
            "release {a} (seq {}) is not older than {b} (seq {})",
            ma.header.seq, mb.header.seq
        )));
    }
    let matches = match_files(&ma, &mb).map_err(keep_guard)?;

    let mut changes = Vec::new();
    for m in &matches.matches {
        if let Some(class) = DiffClass::from_file_class(m.class) {
            changes.push(DiffLine {
                class,
                path: Some(m.path.to_string()),
                old: m.old.as_ref().map(ToString::to_string),
            });
        }
    }
    for old in &matches.removed {
        changes.push(DiffLine {
            class: DiffClass::Removed,
            path: None,
            old: Some(old.to_string()),
        });
    }

    let mut subpacks: BTreeMap<String, DiffSubpack> = BTreeMap::new();
    for (folder, slug) in &mb.header.subpacks {
        let signal = mb
            .header
            .subpack_signals
            .get(folder)
            .cloned()
            .unwrap_or_else(|| {
                if slug.as_str() == "_root" {
                    "root".to_owned()
                } else {
                    "unknown".to_owned()
                }
            });
        subpacks.insert(
            slug.to_string(),
            DiffSubpack {
                folder: Some(folder.clone()),
                slug: slug.to_string(),
                signal,
            },
        );
    }
    for slug in ma.header.subpacks.values() {
        subpacks
            .entry(slug.to_string())
            .or_insert_with(|| DiffSubpack {
                folder: None,
                slug: slug.to_string(),
                signal: "gone".to_owned(),
            });
    }

    let assets = if assets {
        if snapshot.ledger.header.release != *b {
            return Err(CatalogError::Invalid(format!(
                "--assets is offered only for the current release ({}) as the newer side, not {b}",
                snapshot.ledger.header.release
            )));
        }
        // `a` must be the committed release just below the current one.
        let before = committed_seq_below(&pack_dir, mb.header.seq, current_seq)?;
        if before != Some(ma.header.seq) {
            return Err(CatalogError::Invalid(format!(
                "--assets is offered only for the release just before the current one \
                 (current-1 -> current), not {a} -> {b}"
            )));
        }
        let summary = ledger_release_summary(&snapshot.ledger, a);
        let n = |s: AssetStatus| summary.get(&s).map_or(0, Vec::len);
        Some(DiffAssets {
            new: n(AssetStatus::New),
            changed: n(AssetStatus::Changed),
            tombstoned: n(AssetStatus::Tombstoned),
            carried: n(AssetStatus::Unchanged),
        })
    } else {
        None
    };

    Ok(DiffReport {
        diff: DIFF_FORMAT,
        pack: pack.to_string(),
        from: a.to_string(),
        to: b.to_string(),
        algo: matches.algo,
        files: matches.counts,
        changes,
        subpacks: subpacks.into_values().collect(),
        assets,
    })
}

/// The highest committed `seq` below `seq` among the pack's manifests.
fn committed_seq_below(
    pack_dir: &Path,
    seq: u64,
    current_seq: u64,
) -> Result<Option<u64>, CatalogError> {
    Ok(
        crate::update::stage::committed_headers(pack_dir, current_seq)?
            .iter()
            .map(|h| h.seq)
            .filter(|s| *s < seq)
            .max(),
    )
}

/// Keep a `GuardError` as the typed error (exit 5), map anything else as data.
pub(crate) fn keep_guard(e: CoreError) -> CatalogError {
    match e {
        CoreError::Guard(_) => CatalogError::Core(e),
        other => map_data(other),
    }
}

/// A `GuardError` as a `CatalogError` (exit 5).
pub(crate) fn guard(g: GuardError) -> CatalogError {
    CatalogError::Core(CoreError::Guard(g))
}
