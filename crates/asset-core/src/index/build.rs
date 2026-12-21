//! Rebuild from the catalog (temp file + rename). Owner: WP-17. Contract: implementation-plan §6.
//!
//! Reads one pack of the catalog folder into plain rows ([`load_pack`]), inserts or deletes them
//! ([`insert_pack`], [`delete_pack`]) and builds a whole index into `index.sqlite3.<pid>.tmp`
//! before renaming it over the live file ([`rebuild`]). Only the **committed current release**
//! of a pack is indexed: the manifest whose `seq` equals the ledger header's (§4.4 [H4]).
//! Asset files are never read: `file_refs` come from the `refs` rows of `cache.sqlite3`.

use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, UNIX_EPOCH};

use rusqlite::{params, Connection};

use crate::error::{CoreError, GuardError};
use crate::facts::{
    merge_asset_facts, parse_envelope, AnalysisEnvelope, AnalysisStatus, IndexFacts, RepFacts,
};
use crate::ledger::{Ledger, LedgerStatus};
use crate::lock::{hash_file, rename_with_retry, RENAME_RETRIES, RENAME_RETRY_DELAY};
use crate::manifest::{Manifest, ManifestHeader, MANIFEST_FORMAT};
use crate::pack::PackYaml;
use crate::paths::Roots;
use crate::refs::{self, Unresolved};
use crate::relpath::RelPath;
use crate::types::{BlobHash, ContentHash, PackId};

use super::schema::{self, INDEX_MIGRATIONS};

pub const LEDGER_NAME: &str = "assets.ndjson";
pub const PACKS_DIR: &str = "packs";
pub const MANIFEST_SUFFIX: &str = ".manifest.ndjson";

/// `files.roles` bits.
pub const ROLE_REPRESENTATION: u8 = 1;
pub const ROLE_COMPANION: u8 = 2;
pub const ROLE_STANDALONE: u8 = 4;

// ---------------------------------------------------------------- rows

#[derive(Clone, Debug, PartialEq)]
pub struct PackRow {
    pub slug: String,
    pub title: String,
    pub publisher: Option<String>,
    pub license_id: Option<String>,
    pub commit_to_repo: bool,
    pub rules: Option<String>,
    pub current_release: String,
    pub current_seq: i64,
    pub catalog_sig: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SubpackRow {
    pub slug: String,
    pub alias: String,
    pub title: Option<String>,
    /// Top folder of the release (`""` for files at the pack root).
    pub folder: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ReleaseRow {
    pub version: String,
    pub seq: i64,
    pub manifest_b3: String,
    pub files: i64,
    pub bytes: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FileRow {
    pub rel_path: String,
    pub path_key: String,
    pub size: i64,
    pub hash: String,
    pub sha256: Option<String>,
    pub media: String,
    pub ext: Option<String>,
    /// Index into `PackRows::subpacks`.
    pub subpack: Option<usize>,
    /// Index into `PackRows::assets`: the owning asset (representation or standalone).
    pub asset: Option<usize>,
    pub roles: u8,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AssetRow {
    pub id: String,
    pub subpack: Option<usize>,
    pub handle: String,
    pub name: String,
    pub logical_key: String,
    pub media: String,
    pub kind: String,
    pub category: Option<String>,
    pub active: bool,
    pub first_seen: String,
    pub last_seen: String,
    pub changed_in: Option<String>,
    pub parent: Option<String>,
    pub rig: Option<String>,
    /// Rank of the asset in path order within its pack (smallest representation path, then ID).
    pub path_rank: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct HandleRow {
    pub handle: String,
    pub asset: usize,
    pub current: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RepRow {
    pub asset: usize,
    pub format: String,
    pub file: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CompanionRow {
    pub asset: usize,
    pub format: String,
    pub file: usize,
    pub via: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RefRow {
    pub file: usize,
    pub ord: i64,
    pub rel: &'static str,
    pub raw: String,
    pub target: Option<usize>,
    pub embedded: bool,
    pub reason: Option<&'static str>,
}

/// Phase 5 (tag files): always empty for now, inserted when present.
#[derive(Clone, Debug, PartialEq)]
pub struct TagRow {
    pub asset: usize,
    pub tag: String,
    pub source: String,
    pub rule: Option<String>,
    pub confidence: Option<f64>,
    pub provisional: bool,
}

/// Phase 5 (tag files): always empty for now, inserted when present.
#[derive(Clone, Debug, PartialEq)]
pub struct FacetRow {
    pub asset: usize,
    pub name: String,
    pub value: String,
    pub source: String,
}

/// Everything the index holds for one pack. Cross references are indices into the sibling vectors,
/// replaced by row IDs at insert time.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PackRows {
    pub pack: Option<PackRow>,
    pub subpacks: Vec<SubpackRow>,
    pub releases: Vec<ReleaseRow>,
    pub files: Vec<FileRow>,
    pub assets: Vec<AssetRow>,
    pub handles: Vec<HandleRow>,
    pub representations: Vec<RepRow>,
    pub companions: Vec<CompanionRow>,
    pub file_refs: Vec<RefRow>,
    pub tags: Vec<TagRow>,
    pub facets: Vec<FacetRow>,
    /// Inconsistencies skipped while loading (a ledger path missing from the manifest, ...).
    pub warnings: Vec<String>,
    /// Backfill mode only (§19.26.11): one claim per analysis row the marker counted, with the
    /// row's `(version, created_at)`. The sync or rebuild that applies the rows records them.
    pub claims: Vec<schema::ClaimRow>,
    /// Claimed mode only (FE-8 L3): claims of this pack whose analysis row is gone. The sync or
    /// rebuild deletes them after its commit ([`finish_claims`]).
    pub orphan_claims: Vec<schema::ClaimRow>,
}

impl PackRows {
    pub fn slug(&self) -> &str {
        self.pack.as_ref().map_or("", |p| p.slug.as_str())
    }
}

// ---------------------------------------------------------------- catalog files

pub fn packs_dir(catalog: &Path) -> PathBuf {
    catalog.join(PACKS_DIR)
}

/// Active packs: pack folders under `<catalog>/packs/` whose name is a valid pack ID and whose
/// `pack.yaml` does not say `status: removed` (contract v5 §19.27.1), sorted. Index builds and
/// every job over "all packs" use this list.
pub fn list_pack_slugs(catalog: &Path) -> Result<Vec<String>, CoreError> {
    Ok(list_all_pack_slugs(catalog)?
        .into_iter()
        .filter(|slug| !pack_removed(catalog, slug))
        .collect())
}

/// The developer removed the pack (`pack.yaml` `status: removed`, §19.27.1). An unreadable
/// `pack.yaml` counts as active, so the problem is reported where the pack is loaded.
pub fn pack_removed(catalog: &Path, slug: &str) -> bool {
    let path = packs_dir(catalog).join(slug).join("pack.yaml");
    if !path.is_file() {
        return false;
    }
    crate::pack::PackYaml::load(&path).is_ok_and(|p| p.is_removed())
}

/// Every pack folder under `<catalog>/packs/` whose name is a valid pack ID, removed packs
/// included, sorted. ID and handle reservation reads these (§19.27.1): a removed pack's IDs and
/// handles are never issued again.
pub fn list_all_pack_slugs(catalog: &Path) -> Result<Vec<String>, CoreError> {
    let dir = packs_dir(catalog);
    let rd = match fs::read_dir(&dir) {
        Ok(rd) => rd,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    };
    let mut out = Vec::new();
    for e in rd {
        let e = e?;
        if !e.file_type()?.is_dir() {
            continue;
        }
        if let Some(n) = e.file_name().to_str() {
            if n.parse::<PackId>().is_ok() {
                out.push(n.to_owned());
            }
        }
    }
    out.sort();
    Ok(out)
}

fn list_manifests(pack_dir: &Path) -> Result<Vec<PathBuf>, CoreError> {
    let dir = pack_dir.join("releases");
    let rd = match fs::read_dir(&dir) {
        Ok(rd) => rd,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    };
    let mut out = Vec::new();
    for e in rd {
        let e = e?;
        if e.file_name()
            .to_str()
            .is_some_and(|n| n.ends_with(MANIFEST_SUFFIX))
            && e.file_type()?.is_file()
        {
            out.push(e.path());
        }
    }
    out.sort();
    Ok(out)
}

fn stat_into(h: &mut blake3::Hasher, label: &str, path: &Path) -> io::Result<bool> {
    match fs::metadata(path) {
        Ok(m) if m.is_file() => {
            let mt = m
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_nanos());
            h.update(label.as_bytes());
            h.update(&[0]);
            h.update(&m.len().to_le_bytes());
            h.update(&mt.to_le_bytes());
            Ok(true)
        }
        Ok(_) => Ok(false),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

/// `packs.catalog_sig` (§6 [M14]): BLAKE3 over (path, size, mtime) of `pack.yaml`, `assets.ndjson`,
/// every `releases/*.manifest.ndjson`, `tags.*` and `kits.yaml`. `None` when the pack has no
/// ledger (nothing is committed, so nothing is indexed).
pub fn pack_signature(catalog: &Path, slug: &str) -> Result<Option<String>, CoreError> {
    let dir = packs_dir(catalog).join(slug);
    if !fs::metadata(dir.join(LEDGER_NAME)).is_ok_and(|m| m.is_file()) {
        return Ok(None);
    }
    let mut names: BTreeSet<String> = BTreeSet::new();
    names.insert("pack.yaml".into());
    names.insert(LEDGER_NAME.into());
    names.insert("kits.yaml".into());
    for e in fs::read_dir(&dir)? {
        let e = e?;
        if let Some(n) = e.file_name().to_str() {
            if n.starts_with("tags.") {
                names.insert(n.to_owned());
            }
        }
    }
    for m in list_manifests(&dir)? {
        if let Some(n) = m.file_name().and_then(|n| n.to_str()) {
            names.insert(format!("releases/{n}"));
        }
    }
    let mut h = blake3::Hasher::new();
    for n in &names {
        stat_into(&mut h, n, &dir.join(n))?;
    }
    Ok(Some(format!("{}{FORMATS_MARKER}", h.finalize().to_hex())))
}

/// Display-format marker of the stat signature (contract v5 §19.25.1): index media and Tier-0
/// kinds of the §19.25.1 extensions come from `asset_core::formats`, so an index built before it
/// rebuilds every pack's rows once on the next sync. Change it when that table changes.
pub const FORMATS_MARKER: &str = "+fmt2";

/// `packs.catalog_sig` as stored: the stat signature of the catalog files plus, when any of the
/// pack's reference-bearing files has cached references, a marker `+r<REFS_VERSION>.<n>` with the
/// number of such files. The references live only in `cache.sqlite3`, so a refilled (or emptied)
/// cache must change the signature or the index would keep the `file_refs` it was built with.
pub fn full_signature(base: &str, refs_cached: usize) -> String {
    if refs_cached == 0 {
        base.to_owned()
    } else {
        format!("{base}+r{}.{refs_cached}", schema::REFS_VERSION)
    }
}

/// [`full_signature`] plus the analysis marker (contract v5 §19.2.6): `+a<n>.<v>` with the number
/// of analysis rows (every analyzer but `refs`) the pack's blobs have in the cache and the sum of
/// their analyzer versions. `analysis == (0, 0)` adds nothing, so a catalog without analysis keeps
/// its Phase 1 signature. A finished `analyze` (or a version bump) changes it, and the next
/// `index::sync` rebuilds the pack's rows.
pub fn full_signature_v5(base: &str, refs_cached: usize, analysis: (usize, i64)) -> String {
    let mut s = full_signature(base, refs_cached);
    if analysis.0 > 0 {
        s.push_str(&format!("+a{}.{}", analysis.0, analysis.1));
    }
    s
}

/// Extensions the analyzers read (contract v5 §19.2.1); only blobs of such files are looked up.
const ANALYZED_EXTS: &[&str] = &[
    "gltf", "glb", "obj", "mtl", "fbx", "png", "jpg", "jpeg", "webp", "gif", "bmp", "tga", "xml",
    "json", "atlas", "wav", "ogg", "mp3", "flac", "ttf", "otf", "fnt",
    // Contract v5 §19.25.2 (WP-72).
    "svg", "swf", "stl", "3ds", "dxf", "tmx", "tsx", "mat",
    // Contract v5 §19.26.3 (WP-76; FE-8 L1).
    "blend",
];

/// The distinct `b3:` hashes of a pack's files with an [`ANALYZED_EXTS`] extension (B(P) of
/// §19.26.11): the statement is built from the same list, so the index side and the build side
/// of the marker cannot drift apart (FE-8 L1).
static ANALYZED_HASHES_SQL: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
    let exts: Vec<String> = ANALYZED_EXTS.iter().map(|e| format!("'{e}'")).collect();
    format!(
        "SELECT DISTINCT f.hash FROM files f JOIN packs p ON p.id = f.pack_id \
         WHERE p.slug = ?1 AND f.hash LIKE 'b3:%' AND f.ext IN ({})",
        exts.join(",")
    )
});

/// Analysis rows (not `refs`) of one blob: `(analyzer, version, json, created_at)`. A cache error
/// is a miss.
fn analysis_rows(cache: &Connection, blob: &str) -> Vec<(String, i64, String, i64)> {
    let Ok(mut st) = cache.prepare_cached(
        "SELECT analyzer, version, json, created_at FROM analysis WHERE blob = ?1 AND analyzer <> ?2",
    ) else {
        return Vec::new();
    };
    let Ok(rows) = st.query_map(params![blob, schema::REFS_ANALYZER], |r| {
        Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
    }) else {
        return Vec::new();
    };
    rows.filter_map(Result::ok).collect()
}

/// `(analyzer, version, created_at)` of the analysis rows (not `refs`) of one blob. Reads no
/// `json`: the marker runs for every pack on every sync (FE-4 M1). A cache error is a miss.
fn analysis_row_meta(cache: &Connection, blob: &str) -> Vec<(String, i64, i64)> {
    let Ok(mut st) = cache.prepare_cached(
        "SELECT analyzer, version, created_at FROM analysis WHERE blob = ?1 AND analyzer <> ?2",
    ) else {
        return Vec::new();
    };
    let Ok(rows) = st.query_map(params![blob, schema::REFS_ANALYZER], |r| {
        Ok((r.get(0)?, r.get(1)?, r.get(2)?))
    }) else {
        return Vec::new();
    };
    rows.filter_map(Result::ok).collect()
}

/// Accumulates the analysis marker: the number of rows, and the sum of analyzer versions in the
/// high bits (`<< 40`) over the newest row's `created_at` (unix seconds) in the low 40. A
/// re-analysis with `--force` rewrites rows with the same count and versions but a newer
/// `created_at`, so its changed facts reach the index (FE-4 M1).
#[derive(Default)]
struct Marker {
    n: usize,
    versions: i64,
    newest: i64,
}

impl Marker {
    fn add(&mut self, version: i64, created_at: i64) {
        self.n += 1;
        self.versions += version;
        self.newest = self.newest.max(created_at);
    }

    fn finish(&self) -> (usize, i64) {
        if self.n == 0 {
            return (0, 0);
        }
        (
            self.n,
            (self.versions << 40) | (self.newest & ((1i64 << 40) - 1)),
        )
    }
}

/// The `analysis` marker of pack `slug` over its blob hashes (`b3:` text), as
/// [`full_signature_v5`] takes it (contract v5 §19.26.11):
/// - [`schema::ClaimsMode::Claimed`]: the `(version, created_at)` of each claim of `slug` on one
///   of these blobs whose analysis row exists;
/// - [`schema::ClaimsMode::Backfill`]: every analysis row of these blobs (the pre-WP-76 marker);
///   each row counted is pushed to `backfill` as a claim of `slug` with the row's values.
///
/// In claimed mode the claims of `slug` whose row is gone are pushed to `orphans` (FE-8 L3).
fn analysis_marker<'a>(
    cache: &Connection,
    slug: &str,
    blobs: impl Iterator<Item = &'a str>,
    mode: schema::ClaimsMode,
    backfill: Option<&mut Vec<schema::ClaimRow>>,
    orphans: Option<&mut Vec<schema::ClaimRow>>,
) -> (usize, i64) {
    let mut m = Marker::default();
    match mode {
        schema::ClaimsMode::Claimed => {
            let (claims, mut gone) = schema::claims_and_orphans_of(cache, slug);
            if let Some(o) = orphans {
                o.append(&mut gone);
            }
            if claims.is_empty() {
                return (0, 0);
            }
            let set: HashSet<&str> = blobs.collect();
            for ((blob, _), (ver, created)) in &claims {
                if set.contains(blob.as_str()) {
                    m.add(*ver, *created);
                }
            }
        }
        schema::ClaimsMode::Backfill => {
            let mut sink = backfill;
            let mut seen: HashSet<&str> = HashSet::new();
            for b in blobs {
                if !seen.insert(b) {
                    continue;
                }
                for (analyzer, ver, created) in analysis_row_meta(cache, b) {
                    m.add(ver, created);
                    if let Some(v) = sink.as_deref_mut() {
                        v.push(schema::ClaimRow {
                            slug: slug.to_owned(),
                            blob: b.to_owned(),
                            analyzer,
                            version: ver,
                            created_at: created,
                        });
                    }
                }
            }
        }
    }
    m.finish()
}

/// The analysis marker of `slug` as it would be if the pack were loaded now (index side of
/// [`full_signature_v5`]), in the cache's own mode ([`schema::claims_mode`]).
pub fn count_cached_analysis(
    index: &Connection,
    cache: &Connection,
    slug: &str,
) -> Result<(usize, i64), CoreError> {
    count_cached_analysis_with(index, cache, slug, schema::claims_mode(cache), None)
}

/// [`count_cached_analysis`] in a given mode; in backfill mode the rows counted are pushed to
/// `backfill` as claims of `slug` (§19.26.11).
pub fn count_cached_analysis_with(
    index: &Connection,
    cache: &Connection,
    slug: &str,
    mode: schema::ClaimsMode,
    backfill: Option<&mut Vec<schema::ClaimRow>>,
) -> Result<(usize, i64), CoreError> {
    count_cached_analysis_full(index, cache, slug, mode, backfill, None)
}

/// [`count_cached_analysis_with`]; in claimed mode the claims of `slug` whose analysis row is
/// gone are pushed to `orphans` (FE-8 L3), for [`finish_claims`] to delete.
pub fn count_cached_analysis_full(
    index: &Connection,
    cache: &Connection,
    slug: &str,
    mode: schema::ClaimsMode,
    backfill: Option<&mut Vec<schema::ClaimRow>>,
    orphans: Option<&mut Vec<schema::ClaimRow>>,
) -> Result<(usize, i64), CoreError> {
    let mut st = index.prepare_cached(&ANALYZED_HASHES_SQL)?;
    let hashes = st
        .query_map([slug], |r| r.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(analysis_marker(
        cache,
        slug,
        hashes.iter().map(String::as_str),
        mode,
        backfill,
        orphans,
    ))
}

/// Files of `slug` in the index that are reference-bearing, hashed with BLAKE3 and have cached
/// references now: the `n` of [`full_signature`] as it would be if the pack were loaded now.
pub fn count_cached_refs(
    index: &Connection,
    cache: &Connection,
    slug: &str,
) -> Result<usize, CoreError> {
    let mut st = index.prepare(
        "SELECT f.hash FROM files f JOIN packs p ON p.id = f.pack_id \
         WHERE p.slug = ?1 AND f.ext IN ('gltf','glb','obj','mtl') AND f.hash LIKE 'b3:%'",
    )?;
    let hashes = st
        .query_map([slug], |r| r.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    let mut n = 0;
    for h in hashes {
        if schema::has_refs(cache, &h)? {
            n += 1;
        }
    }
    Ok(n)
}

/// `meta.taxonomy_sig`: the same stat signature over `taxonomy.yaml` (empty when absent).
pub fn taxonomy_signature(catalog: &Path) -> Result<String, CoreError> {
    let mut h = blake3::Hasher::new();
    if stat_into(&mut h, "taxonomy.yaml", &catalog.join("taxonomy.yaml"))? {
        Ok(h.finalize().to_hex().to_string())
    } else {
        Ok(String::new())
    }
}

/// `meta.taxonomy_version`: the `version` key of `taxonomy.yaml`, when it parses.
pub fn taxonomy_version(catalog: &Path) -> Option<String> {
    let v: serde_json::Value = crate::yamlio::load_yaml(&catalog.join("taxonomy.yaml")).ok()?;
    match v.get("version")? {
        serde_json::Value::String(s) => Some(s.clone()),
        serde_json::Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

// ---------------------------------------------------------------- reading

/// First line of a manifest, parsed as its header.
fn manifest_header_of(text: &str, file: &str) -> Result<ManifestHeader, CoreError> {
    let first = text.split('\n').next().unwrap_or("");
    let bad = |msg: String| CoreError::Manifest {
        file: file.to_owned(),
        line: 1,
        msg,
    };
    let v: serde_json::Value =
        serde_json::from_str(first).map_err(|e| bad(format!("header: {e}")))?;
    let found = v
        .get("$manifest")
        .and_then(serde_json::Value::as_u64)
        .ok_or_else(|| bad("first line is not a manifest header".to_owned()))?;
    if found > u64::from(MANIFEST_FORMAT) {
        return Err(GuardError::NewerFormat {
            file: file.to_owned(),
            found: u32::try_from(found).unwrap_or(u32::MAX),
            supported: MANIFEST_FORMAT,
        }
        .into());
    }
    serde_json::from_value(v).map_err(|e| bad(format!("header: {e}")))
}

fn default_alias(slug: &str) -> String {
    if slug == "_root" {
        "root".to_owned()
    } else {
        slug.to_owned()
    }
}

fn media_of_kind(k: &str) -> &str {
    k.split_once('/').map_or(k, |(m, _)| m)
}

/// The index summary of an envelope that parsed; `None` for a failed analysis (no facts). Grid
/// facts below confidence 0.9 never reach the index (§19.2.6).
fn gated_index(env: &AnalysisEnvelope) -> Option<IndexFacts> {
    if env.status == AnalysisStatus::Failed {
        return None;
    }
    let mut f = env.index.clone();
    if grid_confidence(env).is_some_and(|c| c < 0.9) {
        f.tile_size = None;
        f.cells = None;
    }
    Some(f)
}

fn grid_confidence(env: &AnalysisEnvelope) -> Option<f64> {
    env.facts
        .pointer("/grid/confidence")
        .and_then(serde_json::Value::as_f64)
}

/// Tier-0 `sheet` from a grid: at least 4 cells at confidence >= 0.9 (a summary with a
/// `tile_size` stands for that confidence when the envelope carries no grid block).
fn is_grid_sheet(env: &AnalysisEnvelope) -> bool {
    if env.status == AnalysisStatus::Failed || env.index.cells.unwrap_or(0) < 4 {
        return false;
    }
    match grid_confidence(env) {
        Some(c) => c >= 0.9,
        None => env.index.tile_size.is_some(),
    }
}

/// Read the cached references of a source file (analyzer `"refs"`), if the cache has them.
fn cached_refs(cache: Option<&Connection>, hash: Option<&BlobHash>) -> Option<refs::RefsResult> {
    let (c, h) = (cache?, hash?);
    schema::get_refs(c, h).ok().flatten()
}

/// Rows of one pack from the catalog folder. `Ok(None)` when the pack has no ledger yet.
/// `cache` supplies parsed references and glTF facts; without it `file_refs` stay empty and
/// every model is `model` (no `animation`).
pub fn load_pack(
    catalog: &Path,
    slug: &str,
    sig: &str,
    cache: Option<&Connection>,
) -> Result<Option<PackRows>, CoreError> {
    load_pack_with(catalog, slug, sig, cache, None)
}

/// [`load_pack`] with the machine's pack roots. `sig` is the stat signature
/// ([`pack_signature`]); the stored one carries the cache marker ([`full_signature`]).
///
/// When a reference-bearing file (.gltf, .glb, .obj, .mtl) has no cached references and its pack
/// root is available, the file is read (bounded, [`refs::read_for_extract`]), checked against its
/// manifest hash, extracted and cached, so a deleted or fresh cache heals itself. A file whose
/// hash differs from the manifest is not trusted. Misses that remain are one warning per pack:
/// that pack's `file_refs` and `animation` kinds are incomplete.
pub fn load_pack_with(
    catalog: &Path,
    slug: &str,
    sig: &str,
    cache: Option<&Connection>,
    roots: Option<&Roots>,
) -> Result<Option<PackRows>, CoreError> {
    let mode = cache.map_or(schema::ClaimsMode::Backfill, schema::claims_mode);
    load_pack_mode(catalog, slug, sig, cache, roots, mode)
}

/// [`load_pack_with`] with the analysis marker computed in `mode` (§19.26.11), as the sync or
/// rebuild read it once for all packs. In backfill mode `PackRows::claims` holds the rows the
/// marker counted.
pub fn load_pack_mode(
    catalog: &Path,
    slug: &str,
    sig: &str,
    cache: Option<&Connection>,
    roots: Option<&Roots>,
    mode: schema::ClaimsMode,
) -> Result<Option<PackRows>, CoreError> {
    let dir = packs_dir(catalog).join(slug);
    let ledger_path = dir.join(LEDGER_NAME);
    let ledger_text = match fs::read_to_string(&ledger_path) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let ledger = Ledger::parse(&ledger_text, &ledger_path.display().to_string())?;
    if ledger.header.pack.as_str() != slug {
        return Err(CoreError::Invalid(format!(
            "{}: ledger names pack {}, folder is {slug}",
            ledger_path.display(),
            ledger.header.pack
        )));
    }
    // One bad pack must not take the index down: refuse it here, as that pack's error. The checks
    // the writer made at commit time are repeated because files can be edited or merged by hand.
    crate::ledger::guard::check_handles(&ledger, &[])?;
    let handle_prefix = format!("{slug}/");
    let ids: HashSet<&str> = ledger.entries.iter().map(|e| e.id.as_str()).collect();
    for e in &ledger.entries {
        for h in std::iter::once(&e.handle).chain(&e.old_handles) {
            if !h.as_str().starts_with(&handle_prefix) {
                return Err(CoreError::Invalid(format!(
                    "{}: handle {} of {} does not belong to pack {slug}",
                    ledger_path.display(),
                    h,
                    e.id
                )));
            }
        }
        if let Some(p) = &e.parent {
            if !ids.contains(p.as_str()) {
                return Err(CoreError::Invalid(format!(
                    "{}: parent {} of {} is not in the ledger",
                    ledger_path.display(),
                    p,
                    e.id
                )));
            }
        }
    }
    let cur_seq = u64::from(ledger.header.seq);
    let py = match fs::metadata(dir.join("pack.yaml")) {
        Ok(_) => Some(PackYaml::load(&dir.join("pack.yaml"))?),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
    };

    // Releases: every committed manifest (seq <= ledger seq); pending ones are ignored.
    let mut releases: Vec<ReleaseRow> = Vec::new();
    let mut current: Option<Manifest> = None;
    let mut seen_seq: HashSet<u64> = HashSet::new();
    for mp in list_manifests(&dir)? {
        let name = mp.display().to_string();
        let bytes = fs::read(&mp)?;
        let text = std::str::from_utf8(&bytes).map_err(|e| CoreError::Manifest {
            file: name.clone(),
            line: 0,
            msg: e.to_string(),
        })?;
        let header = manifest_header_of(text, &name)?;
        if header.seq > cur_seq {
            continue; // pending [H4]
        }
        if !seen_seq.insert(header.seq) {
            return Err(CoreError::Manifest {
                file: name,
                line: 1,
                msg: format!("two manifests with seq {}", header.seq),
            });
        }
        releases.push(ReleaseRow {
            version: header.version.to_string(),
            seq: header.seq as i64,
            manifest_b3: BlobHash::of(&bytes).to_string(),
            files: header.files as i64,
            bytes: header.bytes as i64,
        });
        if header.seq == cur_seq {
            if header.version != ledger.header.release {
                return Err(CoreError::Manifest {
                    file: name,
                    line: 1,
                    msg: format!(
                        "manifest {} has seq {} but the ledger names release {} for it",
                        header.version, header.seq, ledger.header.release
                    ),
                });
            }
            current = Some(Manifest::parse(text, &name)?);
        }
    }
    releases.sort_by_key(|r| r.seq);
    let manifest = current.ok_or_else(|| CoreError::Manifest {
        file: dir.join("releases").display().to_string(),
        line: 0,
        msg: format!(
            "no manifest for the committed release {} (seq {})",
            ledger.header.release, ledger.header.seq
        ),
    })?;

    let mut rows = PackRows::default();
    let mut warnings: Vec<String> = Vec::new();

    // Sub-packs: folder map of the manifest header, labels from pack.yaml.
    let mut slug_folder: BTreeMap<String, String> = BTreeMap::new();
    for (folder, sp) in &manifest.header.subpacks {
        slug_folder
            .entry(sp.to_string())
            .or_insert_with(|| folder.clone());
    }
    for e in &ledger.entries {
        slug_folder.entry(e.subpack.to_string()).or_default();
    }
    let mut sp_index: HashMap<String, usize> = HashMap::new();
    for (sp, folder) in &slug_folder {
        let label = py
            .as_ref()
            .and_then(|p| p.subpacks.iter().find(|(k, _)| k.as_str() == sp.as_str()))
            .map(|(_, l)| l);
        sp_index.insert(sp.clone(), rows.subpacks.len());
        rows.subpacks.push(SubpackRow {
            slug: sp.clone(),
            alias: label
                .and_then(|l| l.alias.clone())
                .unwrap_or_else(|| default_alias(sp)),
            title: label.and_then(|l| l.title.clone()),
            folder: folder.clone(),
        });
    }

    // Files of the current release.
    let entries = &manifest.entries;
    for e in entries {
        let hash = match (&e.blake3, &e.sha256) {
            (Some(b), _) => b.to_string(),
            (None, Some(s)) => s.to_string(),
            (None, None) => {
                return Err(CoreError::Manifest {
                    file: slug.to_owned(),
                    line: 0,
                    msg: format!("{}: no hash", e.path),
                })
            }
        };
        let folder = e.path.top().unwrap_or("");
        let sub = manifest
            .header
            .subpacks
            .get(folder)
            .and_then(|s| sp_index.get(s.as_str()))
            .copied();
        rows.files.push(FileRow {
            rel_path: e.path.as_str().to_owned(),
            path_key: e.path.key(),
            size: e.size as i64,
            hash,
            sha256: e.sha256.as_ref().map(|s| s.to_hex()),
            media: media_of_kind(&e.kind).to_owned(),
            ext: e.path.ext_lower(),
            subpack: sub,
            asset: None,
            roles: 0,
        });
    }
    let file_idx = |p: &str| -> Option<usize> {
        entries
            .binary_search_by(|e| e.path.as_str().as_bytes().cmp(p.as_bytes()))
            .ok()
    };

    // References live only in the cache: refill misses from the files when the root is available.
    let pack_id: Option<PackId> = slug.parse().ok();
    let mut refs_cached = 0usize;
    let mut refs_missing = 0usize;
    for e in entries {
        let Some(ext) = e.path.ext_lower() else {
            continue;
        };
        if !refs::is_ref_bearing_ext(&ext) {
            continue;
        }
        let Some(b3) = e.blake3.as_ref() else {
            continue; // imported without a BLAKE3: nothing to key or verify the cache by
        };
        let Some(c) = cache else {
            refs_missing += 1;
            continue;
        };
        if schema::has_refs(c, &b3.to_string())? {
            refs_cached += 1;
            continue;
        }
        let refilled = match (roots, &pack_id) {
            (Some(r), Some(p)) => refill_refs(r, p, &e.path, b3, c).unwrap_or(false),
            _ => false,
        };
        if refilled {
            refs_cached += 1;
        } else {
            refs_missing += 1;
        }
    }
    if refs_missing > 0 {
        warnings.push(format!(
            "{slug}: {refs_missing} reference-bearing file(s) have no cached references and could not be \
             re-read (pack root unavailable, file missing or changed); file_refs and animation kinds are incomplete"
        ));
    }

    // Analysis envelopes (Phase 4): one best envelope per blob, plus the marker for the signature.
    // Facts come from every current row of the pack's blobs; the marker follows `mode`
    // (§19.26.11): the pack's own claims on rows that exist, or (backfill) every row, recorded as
    // a claim.
    let mut envelopes: HashMap<String, AnalysisEnvelope> = HashMap::new();
    let mut marker = Marker::default();
    if let Some(c) = cache {
        let claims = match mode {
            schema::ClaimsMode::Claimed => {
                let (claims, gone) = schema::claims_and_orphans_of(c, slug);
                rows.orphan_claims = gone;
                claims
            }
            schema::ClaimsMode::Backfill => HashMap::new(),
        };
        let mut seen: HashSet<String> = HashSet::new();
        for e in entries {
            let (Some(b3), Some(ext)) = (e.blake3.as_ref(), e.path.ext_lower()) else {
                continue;
            };
            if !ANALYZED_EXTS.contains(&ext.as_str()) {
                continue;
            }
            let blob = b3.to_string();
            if !seen.insert(blob.clone()) {
                continue;
            }
            let mut best: Option<AnalysisEnvelope> = None;
            for (analyzer, ver, json, created) in analysis_rows(c, &blob) {
                match mode {
                    schema::ClaimsMode::Claimed => {
                        if let Some(&(cv, cc)) = claims.get(&(blob.clone(), analyzer)) {
                            marker.add(cv, cc);
                        }
                    }
                    schema::ClaimsMode::Backfill => {
                        marker.add(ver, created);
                        rows.claims.push(schema::ClaimRow {
                            slug: slug.to_owned(),
                            blob: blob.clone(),
                            analyzer,
                            version: ver,
                            created_at: created,
                        });
                    }
                }
                if let Some(env) = parse_envelope(&json) {
                    if best.is_none()
                        || best
                            .as_ref()
                            .is_some_and(|b| b.status == AnalysisStatus::Failed)
                    {
                        best = Some(env);
                    }
                }
            }
            if let Some(b) = best {
                envelopes.insert(blob, b);
            }
        }
    }

    // Assets, in ledger (ID) order.
    let mut seen_handles: HashSet<String> = HashSet::new();
    for le in &ledger.entries {
        let ai = rows.assets.len();
        let active = le.status == LedgerStatus::Active;
        // Index media and Tier-0 kind (contract v5 §19.25.1): the display table applies only to
        // ledger media `other` whose representations all share one table extension. Grouping,
        // the ledger and the manifest keep `other`.
        let display = if le.media == "other" {
            let exts: Vec<String> = le
                .reps
                .values()
                .map(|r| crate::formats::ext_of(&r.p).unwrap_or_default())
                .collect();
            let exts: Vec<&str> = exts.iter().map(String::as_str).collect();
            crate::formats::index_media_kind(crate::types::Media::Other, &exts)
        } else {
            None
        };
        let media: String = display.map_or_else(
            || le.media.clone(),
            |(m, _)| crate::manifest::media_name(m).to_owned(),
        );
        let mut kind = display.map_or_else(|| le.media.clone(), |(_, k)| k.to_owned());
        if active && le.media == "model" {
            for (fmt, rep) in &le.reps {
                let is_gltf = matches!(fmt.as_str(), "gltf" | "glb")
                    || rep.p.to_lowercase().ends_with(".gltf")
                    || rep.p.to_lowercase().ends_with(".glb");
                let b3 = match &rep.h {
                    ContentHash::B3(b) => Some(b),
                    ContentHash::Sha256(_) => None,
                };
                if is_gltf {
                    if let Some(r) = cached_refs(cache, b3) {
                        if r.animations.unwrap_or(0) > 0 {
                            kind = "animation".to_owned();
                        }
                    }
                }
            }
        }
        let mut rig = le.rig.clone();
        if active && !envelopes.is_empty() {
            let gated: Vec<(&str, &str, Option<IndexFacts>)> = le
                .reps
                .iter()
                .map(|(fmt, rep)| {
                    let env = match &rep.h {
                        ContentHash::B3(b) => envelopes.get(&b.to_string()),
                        ContentHash::Sha256(_) => None,
                    };
                    (fmt.as_str(), media.as_str(), env.and_then(gated_index))
                })
                .collect();
            let reps: Vec<RepFacts<'_>> = gated
                .iter()
                .map(|(format, media, facts)| RepFacts {
                    format,
                    media,
                    facts: facts.as_ref(),
                })
                .collect();
            let af = merge_asset_facts(&media, &reps);
            if af.rig.is_some() {
                rig = af.rig.clone();
            }
            if media == "model" && af.animated {
                kind = "animation".to_owned();
            }
            if le.media == "image"
                && le.reps.values().any(|rep| match &rep.h {
                    ContentHash::B3(b) => envelopes.get(&b.to_string()).is_some_and(is_grid_sheet),
                    ContentHash::Sha256(_) => false,
                })
            {
                kind = "sheet".to_owned();
            }
            for (name, value) in af.facets {
                rows.facets.push(FacetRow {
                    asset: ai,
                    name,
                    value,
                    source: "fact".to_owned(),
                });
            }
        }
        rows.assets.push(AssetRow {
            id: le.id.to_string(),
            subpack: sp_index.get(le.subpack.as_str()).copied(),
            handle: le.handle.to_string(),
            name: le.name.clone(),
            logical_key: le.key.clone(),
            media,
            kind,
            category: None,
            active,
            first_seen: le.first_seen.to_string(),
            last_seen: le.last_seen.to_string(),
            changed_in: le.changed_in.as_ref().map(ToString::to_string),
            parent: le.parent.as_ref().map(ToString::to_string),
            rig,
            path_rank: 0,
        });

        if seen_handles.insert(le.handle.to_string()) {
            rows.handles.push(HandleRow {
                handle: le.handle.to_string(),
                asset: ai,
                current: true,
            });
        }
        for h in &le.old_handles {
            if seen_handles.insert(h.to_string()) {
                rows.handles.push(HandleRow {
                    handle: h.to_string(),
                    asset: ai,
                    current: false,
                });
            }
        }
        if !active {
            continue; // tombstoned: an assets row, no file rows (§6 row scope)
        }
        let rep_role = if le.media == "model" {
            ROLE_REPRESENTATION
        } else {
            ROLE_STANDALONE
        };
        for (fmt, rep) in &le.reps {
            match file_idx(&rep.p) {
                Some(fi) => {
                    rows.files[fi].roles |= rep_role;
                    if rows.files[fi].asset.is_none() {
                        rows.files[fi].asset = Some(ai);
                    }
                    rows.representations.push(RepRow {
                        asset: ai,
                        format: fmt.clone(),
                        file: fi,
                    });
                }
                None => warnings.push(format!(
                    "{}: representation {} of {} is not in the current manifest",
                    slug, rep.p, le.id
                )),
            }
        }
        for (fmt, comps) in &le.companions {
            for c in comps {
                match file_idx(&c.p) {
                    Some(fi) => {
                        rows.files[fi].roles |= ROLE_COMPANION;
                        rows.companions.push(CompanionRow {
                            asset: ai,
                            format: fmt.clone(),
                            file: fi,
                            via: c.via.clone(),
                        });
                    }
                    None => warnings.push(format!(
                        "{}: companion {} of {} is not in the current manifest",
                        slug, c.p, le.id
                    )),
                }
            }
        }
    }
    // Atlas sidecars: an image an atlas names (resolved like a reference) is a sheet.
    if envelopes.values().any(|e| e.analyzer == "atlas") {
        let by_key: HashMap<String, usize> = {
            let mut m = HashMap::with_capacity(rows.files.len());
            for (i, f) in rows.files.iter().enumerate() {
                m.entry(f.path_key.clone()).or_insert(i);
            }
            m
        };
        for e in entries {
            let Some(env) = e
                .blake3
                .as_ref()
                .and_then(|b| envelopes.get(&b.to_string()))
            else {
                continue;
            };
            if env.analyzer != "atlas" || env.status == AnalysisStatus::Failed {
                continue;
            }
            let Some(img) = env.facts.get("image").and_then(|v| v.as_str()) else {
                continue;
            };
            let img = img.split(['?', '#']).next().unwrap_or("");
            let find = |k: &str| by_key.get(k).map(|&i| entries[i].path.clone());
            let Ok(target) = refs::resolve_target(&e.path, img, &find) else {
                continue;
            };
            let Some(fi) = file_idx(target.as_str()) else {
                continue;
            };
            if let Some(ai) = rows.files[fi].asset {
                // `image` kind only: a vector or drawing (§19.25.1) is never a sheet.
                if rows.assets[ai].active && rows.assets[ai].kind == "image" {
                    rows.assets[ai].kind = "sheet".to_owned();
                }
            }
        }
    }
    // A file the ledger does not mention keeps no role; the CHECK needs one. Treat it as standalone
    // so it stays searchable (a consistent ledger never leaves one).
    for (i, f) in rows.files.iter_mut().enumerate() {
        if f.roles == 0 {
            f.roles = ROLE_STANDALONE;
            warnings.push(format!(
                "{slug}: {} is in the manifest but not in the ledger",
                entries[i].path
            ));
        }
    }

    // path_rank: pack-local rank by (smallest representation path, ID).
    let mut order: Vec<(usize, String)> = ledger
        .entries
        .iter()
        .enumerate()
        .map(|(i, le)| {
            (
                i,
                le.reps
                    .values()
                    .map(|r| r.p.as_str())
                    .min()
                    .unwrap_or("")
                    .to_owned(),
            )
        })
        .collect();
    order.sort_by(|a, b| {
        a.1.as_bytes().cmp(b.1.as_bytes()).then_with(|| {
            ledger.entries[a.0]
                .id
                .as_str()
                .cmp(ledger.entries[b.0].id.as_str())
        })
    });
    for (rank, (i, _)) in order.iter().enumerate() {
        rows.assets[*i].path_rank = rank as i64;
    }

    // file_refs from the cache (never from the asset files).
    if cache.is_some() {
        let key_map: OnceCell<HashMap<String, usize>> = OnceCell::new();
        let find_in = |k: &str| -> Option<RelPath> {
            let m = key_map.get_or_init(|| {
                let mut m = HashMap::with_capacity(entries.len());
                for (i, f) in rows.files.iter().enumerate() {
                    m.entry(f.path_key.clone()).or_insert(i);
                }
                m
            });
            m.get(k).map(|&i| entries[i].path.clone())
        };
        let mut ref_rows: Vec<RefRow> = Vec::new();
        for (fi, e) in entries.iter().enumerate() {
            let Some(ext) = rows.files[fi].ext.as_deref() else {
                continue;
            };
            if !refs::is_ref_bearing_ext(ext) {
                continue;
            }
            // WP-33 L3: a cached result serves only files of the class it was parsed under
            // (rows written before the class field are accepted).
            let Some(res) = cached_refs(cache, e.blake3.as_ref())
                .filter(|r| r.class.is_none() || r.is_for(&e.path))
            else {
                continue;
            };
            let mut ord = 0u32;
            for er in &res.refs {
                for r in crate::group::rows_for(&e.path, er, &mut ord, &find_in) {
                    ref_rows.push(RefRow {
                        file: fi,
                        ord: i64::from(r.ord),
                        rel: r.rel.as_str(),
                        raw: r.raw,
                        target: r.target.as_ref().and_then(|t| file_idx(t.as_str())),
                        embedded: r.embedded,
                        reason: r.unresolved.map(Unresolved::as_str),
                    });
                }
            }
        }
        rows.file_refs = ref_rows;
    }

    // Labels (contract v5 §19.4.5): tags.rules.ndjson, tags.llm.ndjson and tags.yaml merged into
    // the effective kind, category, tags and facets. Without any of the three files nothing
    // changes (Tier-0 kinds and fact facets stay as built above).
    warnings.extend(apply_labels(&dir, catalog, slug, &mut rows)?);

    rows.releases = releases;
    rows.warnings = warnings;
    rows.pack = Some(PackRow {
        slug: slug.to_owned(),
        title: py
            .as_ref()
            .and_then(|p| p.title.clone())
            .unwrap_or_else(|| slug.to_owned()),
        publisher: py.as_ref().and_then(|p| p.publisher.clone()),
        license_id: py
            .as_ref()
            .and_then(|p| p.license.as_ref().map(|l| l.id.clone())),
        commit_to_repo: py.as_ref().is_some_and(|p| {
            p.license
                .as_ref()
                .is_some_and(|l| l.commit_to_repo == crate::pack::CommitToRepo::Allowed)
        }),
        rules: py.as_ref().and_then(|p| p.rules.clone()),
        current_release: ledger.header.release.to_string(),
        current_seq: i64::from(ledger.header.seq),
        catalog_sig: full_signature_v5(sig, refs_cached, marker.finish()),
    });
    Ok(Some(rows))
}

/// Merge the tag files and overrides of one pack into the rows (see the call site).
///
/// Returns warnings (WP-55): values outside the taxonomy are dropped here, whoever wrote the file
/// (M2), and LLM lines made for another blob than the asset's current primary one are skipped as
/// stale (L3).
fn apply_labels(
    dir: &Path,
    catalog: &Path,
    slug: &str,
    rows: &mut PackRows,
) -> Result<Vec<String>, CoreError> {
    use crate::classify::{effective, overlay, tagfile, Label};
    let mut warnings = Vec::new();
    let mut rules_tf = tagfile::read(&dir.join(tagfile::RULES_FILE))?;
    let mut llm_tf = tagfile::read(&dir.join(tagfile::LLM_FILE))?;
    let mut overrides = overlay::read_overrides(dir)?;
    if rules_tf.is_none() && llm_tf.is_none() && overrides.is_empty() {
        return Ok(warnings);
    }
    let taxonomy = crate::search::lists::Taxonomy::load(catalog);
    for (name, tf) in [
        ("tags.rules.ndjson", &mut rules_tf),
        ("tags.llm.ndjson", &mut llm_tf),
    ] {
        if let Some(t) = tf {
            let d = tagfile::drop_out_of_taxonomy(&mut t.lines, &taxonomy);
            if d.total() > 0 {
                warnings.push(format!(
                    "{slug}: {name}: dropped {} kind(s), {} categor(ies) and {} facet value(s) that are not in the taxonomy",
                    d.kinds, d.categories, d.facets
                ));
            }
        }
    }
    let mut ov_dropped = 0usize;
    for o in overrides.values_mut() {
        if o.kind
            .as_ref()
            .is_some_and(|k| !taxonomy.kinds.iter().any(|x| &x.name == k))
        {
            o.kind = None;
            ov_dropped += 1;
        }
        if o.category
            .as_ref()
            .is_some_and(|c| !taxonomy.categories.iter().any(|x| &x.name == c))
        {
            o.category = None;
            ov_dropped += 1;
        }
        let before = o.facets.len();
        o.facets
            .retain(|n, v| overlay::facet_value_ok(&taxonomy, n, v));
        ov_dropped += before - o.facets.len();
    }
    if ov_dropped > 0 {
        warnings.push(format!(
            "{slug}: tags.yaml: dropped {ov_dropped} kind, category or facet value(s) that are not in the taxonomy"
        ));
    }
    // Current primary blob per asset (first representation by format, as `asset_rows`).
    let mut primary: HashMap<usize, (&str, &str)> = HashMap::new();
    for r in &rows.representations {
        let h = rows.files[r.file].hash.as_str();
        match primary.get(&r.asset) {
            Some((f, _)) if *f <= r.format.as_str() => {}
            _ => {
                primary.insert(r.asset, (r.format.as_str(), h));
            }
        }
    }
    let primary: HashMap<usize, String> = primary
        .into_iter()
        .map(|(a, (_, h))| (a, h.to_owned()))
        .collect();
    let kind_media: BTreeMap<String, String> = taxonomy
        .kinds
        .iter()
        .map(|k| (k.name.clone(), k.media.clone()))
        .collect();
    let by_id = |tf: &Option<tagfile::TagFile>| -> HashMap<String, Label> {
        tf.as_ref()
            .map(|t| t.lines.iter().map(|l| (l.a.clone(), l.clone())).collect())
            .unwrap_or_default()
    };
    let rules_by = by_id(&rules_tf);
    let mut llm_by = by_id(&llm_tf);
    let id_to_idx: HashMap<&str, usize> = rows
        .assets
        .iter()
        .enumerate()
        .map(|(i, a)| (a.id.as_str(), i))
        .collect();
    let mut stale = 0usize;
    llm_by.retain(|id, l| {
        let current = id_to_idx.get(id.as_str()).and_then(|i| primary.get(i));
        match (&l.blob, current) {
            (Some(b), Some(c)) if b != c => {
                stale += 1;
                false
            }
            _ => true,
        }
    });
    if stale > 0 {
        warnings.push(format!(
            "{slug}: {stale} LLM label(s) were made for a file that has changed since; ignored until classified again"
        ));
    }
    let llm_accepted = llm_tf.as_ref().is_some_and(|t| t.header.accepted.is_some());
    let mut fact_facets: HashMap<usize, Vec<(String, String)>> = HashMap::new();
    for f in std::mem::take(&mut rows.facets) {
        if f.source == "fact" {
            fact_facets
                .entry(f.asset)
                .or_default()
                .push((f.name, f.value));
        }
    }
    let none: Vec<(String, String)> = Vec::new();
    for (ai, a) in rows.assets.iter_mut().enumerate() {
        if !a.active {
            continue;
        }
        let facts = fact_facets.get(&ai).unwrap_or(&none);
        let rules = rules_by.get(&a.id);
        let eff = effective::effective(&effective::Inputs {
            tier0_kind: &a.kind,
            fact_facets: facts,
            rules,
            llm: llm_by.get(&a.id),
            llm_accepted,
            overlay: overrides.get(&a.id),
            kind_media: &kind_media,
        });
        a.kind = eff.kind;
        a.category = eff.category;
        for (name, value, source) in eff.facets {
            rows.facets.push(FacetRow {
                asset: ai,
                name,
                value,
                source: source.to_owned(),
            });
        }
        for (tag, source, conf, provisional) in eff.tags {
            rows.tags.push(TagRow {
                asset: ai,
                rule: if source == "rules" {
                    rules.and_then(|l| l.rule.clone())
                } else {
                    None
                },
                tag,
                source: source.to_owned(),
                confidence: conf.map(f64::from),
                provisional,
            });
        }
    }
    Ok(warnings)
}

/// Re-extract the references of one file into the cache. `Ok(false)` when the file is not there or
/// its BLAKE3 is not the manifest's (the cache is keyed by hash and must not be poisoned).
fn refill_refs(
    roots: &Roots,
    pack: &PackId,
    rel: &RelPath,
    want: &BlobHash,
    cache: &Connection,
) -> Result<bool, CoreError> {
    let resolved = crate::paths::resolve(roots, pack, rel)?;
    if !resolved.exists {
        return Ok(false);
    }
    let path = &resolved.path;
    let bytes = refs::read_for_extract(path, rel)?;
    let is_glb = rel.ext_lower().as_deref() == Some("glb");
    // A GLB read is a prefix, and a file over the cap was cut: hash those by streaming the file.
    let whole = !is_glb && bytes.len() <= refs::MAX_BYTES;
    let ok = if whole {
        BlobHash::of(&bytes) == *want
    } else {
        hash_file(path)? == Some(*want)
    };
    if !ok {
        return Ok(false);
    }
    schema::put_refs(cache, want, &refs::extract(rel, &bytes))?;
    Ok(true)
}

// ---------------------------------------------------------------- writing

/// Remove every row of a pack (children first; the caller defers foreign keys).
pub fn delete_pack(conn: &Connection, slug: &str) -> Result<(), CoreError> {
    let Some(pid) = conn
        .query_row("SELECT id FROM packs WHERE slug = ?1", [slug], |r| {
            r.get::<_, i64>(0)
        })
        .ok()
    else {
        return Ok(());
    };
    for sql in [
        "DELETE FROM file_refs WHERE file_id IN (SELECT id FROM files WHERE pack_id = ?1)",
        "DELETE FROM companions WHERE asset_id IN (SELECT id FROM assets WHERE pack_id = ?1)",
        "DELETE FROM representations WHERE asset_id IN (SELECT id FROM assets WHERE pack_id = ?1)",
        "DELETE FROM regions WHERE asset_id IN (SELECT id FROM assets WHERE pack_id = ?1)",
        "DELETE FROM tags WHERE asset_id IN (SELECT id FROM assets WHERE pack_id = ?1)",
        "DELETE FROM facets WHERE asset_id IN (SELECT id FROM assets WHERE pack_id = ?1)",
        "DELETE FROM handles WHERE asset_id IN (SELECT id FROM assets WHERE pack_id = ?1)",
        "DELETE FROM files WHERE pack_id = ?1",
        "DELETE FROM assets WHERE pack_id = ?1",
        "DELETE FROM subpacks WHERE pack_id = ?1",
        "DELETE FROM releases WHERE pack_id = ?1",
        "DELETE FROM packs WHERE id = ?1",
    ] {
        conn.execute(sql, [pid])?;
    }
    Ok(())
}

/// Replace (or add) one pack inside its own SAVEPOINT: on failure that pack's changes are rolled
/// back (the old rows stay) and the error is returned; the surrounding transaction is untouched.
/// `replace` deletes the pack's rows first.
pub fn apply_pack_isolated(
    conn: &Connection,
    rows: &PackRows,
    replace: bool,
) -> Result<(), CoreError> {
    conn.execute_batch("SAVEPOINT pack_apply")?;
    let r = (|| {
        if replace {
            delete_pack(conn, rows.slug())?;
        }
        insert_pack(conn, rows)
    })();
    match r {
        Ok(()) => {
            conn.execute_batch("RELEASE pack_apply")?;
            Ok(())
        }
        Err(e) => {
            let _ = conn.execute_batch("ROLLBACK TO pack_apply; RELEASE pack_apply");
            Err(e)
        }
    }
}

/// Insert one pack. The pack must be absent (see [`delete_pack`]); foreign keys must be deferred
/// (`PRAGMA defer_foreign_keys = ON` inside the transaction) because `files.asset_id` and
/// `assets.parent_id` point at rows inserted later.
pub fn insert_pack(conn: &Connection, rows: &PackRows) -> Result<(), CoreError> {
    let Some(p) = &rows.pack else {
        return Err(CoreError::other("PackRows without a pack row"));
    };
    conn.execute(
        "INSERT INTO packs (slug, title, publisher, license_id, commit_to_repo, rules, current_release, current_seq, catalog_sig)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            p.slug,
            p.title,
            p.publisher,
            p.license_id,
            p.commit_to_repo,
            p.rules,
            p.current_release,
            p.current_seq,
            p.catalog_sig
        ],
    )?;
    let pid = conn.last_insert_rowid();

    let mut sp_ids: Vec<i64> = Vec::with_capacity(rows.subpacks.len());
    {
        let mut st = conn.prepare_cached(
            "INSERT INTO subpacks (pack_id, slug, alias, title, folder) VALUES (?1, ?2, ?3, ?4, ?5)",
        )?;
        for s in &rows.subpacks {
            st.execute(params![pid, s.slug, s.alias, s.title, s.folder])?;
            sp_ids.push(conn.last_insert_rowid());
        }
    }
    {
        let mut st = conn.prepare_cached(
            "INSERT INTO releases (pack_id, version, seq, manifest_b3, files, bytes) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        )?;
        for r in &rows.releases {
            st.execute(params![
                pid,
                r.version,
                r.seq,
                r.manifest_b3,
                r.files,
                r.bytes
            ])?;
        }
    }
    {
        let mut st = conn.prepare_cached(
            "INSERT INTO assets (id, pack_id, subpack_id, handle, name, logical_key, media, kind, category, status,
               first_seen, last_seen, changed_in, parent_id, rig, path_rank)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
        )?;
        for a in &rows.assets {
            st.execute(params![
                a.id,
                pid,
                a.subpack.map(|i| sp_ids[i]),
                a.handle,
                a.name,
                a.logical_key,
                a.media,
                a.kind,
                a.category,
                if a.active { "active" } else { "tombstoned" },
                a.first_seen,
                a.last_seen,
                a.changed_in,
                a.parent,
                a.rig,
                a.path_rank
            ])?;
        }
    }
    {
        let mut st = conn.prepare_cached(
            "INSERT INTO handles (handle, asset_id, current) VALUES (?1, ?2, ?3)",
        )?;
        for h in &rows.handles {
            st.execute(params![h.handle, rows.assets[h.asset].id, h.current])?;
        }
    }
    let mut file_ids: Vec<i64> = Vec::with_capacity(rows.files.len());
    {
        let mut st = conn.prepare_cached(
            "INSERT INTO files (pack_id, subpack_id, rel_path, path_key, size, hash, sha256, media, ext, asset_id, roles)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        )?;
        for f in &rows.files {
            st.execute(params![
                pid,
                f.subpack.map(|i| sp_ids[i]),
                f.rel_path,
                f.path_key,
                f.size,
                f.hash,
                f.sha256,
                f.media,
                f.ext,
                f.asset.map(|i| rows.assets[i].id.as_str()),
                f.roles
            ])?;
            file_ids.push(conn.last_insert_rowid());
        }
    }
    {
        let mut st = conn.prepare_cached(
            "INSERT INTO representations (asset_id, format, file_id) VALUES (?1, ?2, ?3)",
        )?;
        for r in &rows.representations {
            st.execute(params![rows.assets[r.asset].id, r.format, file_ids[r.file]])?;
        }
    }
    {
        let mut st = conn.prepare_cached(
            "INSERT INTO companions (asset_id, format, file_id, via) VALUES (?1, ?2, ?3, ?4)",
        )?;
        for c in &rows.companions {
            st.execute(params![
                rows.assets[c.asset].id,
                c.format,
                file_ids[c.file],
                c.via
            ])?;
        }
    }
    {
        let mut st = conn.prepare_cached(
            "INSERT INTO file_refs (file_id, ord, rel, raw, target_file_id, embedded, unresolved_reason)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        )?;
        for r in &rows.file_refs {
            st.execute(params![
                file_ids[r.file],
                r.ord,
                r.rel,
                r.raw,
                r.target.map(|i| file_ids[i]),
                r.embedded,
                r.reason
            ])?;
        }
    }
    {
        let mut st = conn.prepare_cached(
            "INSERT INTO tags (asset_id, tag, source, rule, confidence, provisional) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        )?;
        for t in &rows.tags {
            st.execute(params![
                rows.assets[t.asset].id,
                t.tag,
                t.source,
                t.rule,
                t.confidence,
                t.provisional
            ])?;
        }
        let mut st = conn.prepare_cached(
            "INSERT INTO facets (asset_id, name, value, source) VALUES (?1, ?2, ?3, ?4)",
        )?;
        for f in &rows.facets {
            st.execute(params![rows.assets[f.asset].id, f.name, f.value, f.source])?;
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- locks

/// Advisory lock file beside the index: syncs share it, a rebuild holds it exclusively while it
/// builds and renames, so no sync writes into a file that is about to be replaced.
pub fn lock_path(db: &Path) -> PathBuf {
    let mut n = db
        .file_name()
        .map_or_else(Default::default, |n| n.to_owned());
    n.push(".lock");
    db.with_file_name(n)
}

pub fn lock_shared(db: &Path) -> Result<File, CoreError> {
    let f = open_lock(db)?;
    f.lock_shared()?;
    Ok(f)
}

/// The lock a reader takes while it opens `db` and loads from it: shared, so readers never block
/// each other or a sync, but a rebuild (exclusive, held while it renames a new file over `db`)
/// waits until no reader has the old file open. Without it the rename fails on Windows while a
/// reader has the file open. `None` when `db` does not exist (the open then fails on its own, and
/// no lock file is created beside a missing index). Drop the returned file after the connection.
pub fn lock_for_read(db: &Path) -> Result<Option<File>, CoreError> {
    if !db.exists() {
        return Ok(None);
    }
    lock_shared(db).map(Some)
}

pub fn lock_exclusive(db: &Path) -> Result<File, CoreError> {
    let f = open_lock(db)?;
    f.lock()?;
    Ok(f)
}

fn open_lock(db: &Path) -> Result<File, CoreError> {
    Ok(fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(lock_path(db))?)
}

// ---------------------------------------------------------------- rebuild

#[derive(Clone, Debug)]
pub struct RebuildReport {
    pub epoch: String,
    pub generation: i64,
    pub packs: usize,
    pub files: usize,
    pub assets: usize,
    /// Packs that could not be read (slug, message); they are absent from the new index.
    pub errors: Vec<(String, String)>,
    /// Inconsistencies skipped while reading (slug-prefixed), as in `SyncReport::warnings`.
    pub warnings: Vec<String>,
    pub elapsed: Duration,
}

/// Full rebuild: build `index.sqlite3.<pid>.tmp` with a new random epoch, continue the old
/// file's generation when it is readable (else 1), checkpoint, close, rename over `db`.
pub fn rebuild(catalog: &Path, db: &Path) -> Result<RebuildReport, CoreError> {
    rebuild_with(catalog, db, None)
}

/// [`rebuild`] with the machine's pack roots, so missing cached references are re-read from the
/// asset files ([`load_pack_with`]). A pack that fails to load or insert is reported in
/// `errors` and left out; the others are built.
pub fn rebuild_with(
    catalog: &Path,
    db: &Path,
    roots: Option<&Roots>,
) -> Result<RebuildReport, CoreError> {
    let _x = lock_exclusive(db)?;
    rebuild_locked_with(catalog, db, roots)
}

/// [`rebuild`] for a caller that already holds the exclusive lock.
pub fn rebuild_locked(catalog: &Path, db: &Path) -> Result<RebuildReport, CoreError> {
    rebuild_locked_with(catalog, db, None)
}

/// [`rebuild_with`] for a caller that already holds the exclusive lock.
pub fn rebuild_locked_with(
    catalog: &Path,
    db: &Path,
    roots: Option<&Roots>,
) -> Result<RebuildReport, CoreError> {
    let t0 = Instant::now();
    let old_gen = fs::metadata(db)
        .ok()
        .and_then(|_| schema::open_reader(db).ok())
        .and_then(|c| schema::read_meta(&c).ok().flatten())
        .map_or(0, |m| m.generation);
    let mut tmp_name = db
        .file_name()
        .map_or_else(Default::default, |n| n.to_owned());
    tmp_name.push(format!(".{}.tmp", std::process::id()));
    let tmp = db.with_file_name(tmp_name);
    for suffix in ["", "-wal", "-shm", "-journal"] {
        let mut n = tmp
            .file_name()
            .map_or_else(Default::default, |n| n.to_owned());
        n.push(suffix);
        let _ = fs::remove_file(tmp.with_file_name(n));
    }
    let cache_path = schema::cache_path_for(db);
    // With roots a missing cache is created and refilled; without, it is only read.
    let cache = if cache_path.exists() || roots.is_some() {
        schema::open_cache(&cache_path).ok()
    } else {
        None
    };
    // §19.26.11: the marker mode is read once; in backfill mode the claims of every pack are
    // recorded after the new index is in place.
    let mode = cache
        .as_ref()
        .map_or(schema::ClaimsMode::Backfill, schema::claims_mode);
    let mut backfill: Vec<schema::ClaimRow> = Vec::new();
    let mut orphans: Vec<schema::ClaimRow> = Vec::new();
    let mut slugs: Vec<String> = Vec::new();

    let epoch = schema::new_epoch()?;
    let generation = old_gen + 1;
    let mut report = RebuildReport {
        epoch: epoch.clone(),
        generation,
        packs: 0,
        files: 0,
        assets: 0,
        errors: Vec::new(),
        warnings: Vec::new(),
        elapsed: Duration::ZERO,
    };
    let result = (|| -> Result<(), CoreError> {
        let mut conn = Connection::open(&tmp)?;
        // A scratch file nobody else sees: keep the journal in memory (not OFF: a pack that fails
        // to insert is rolled back to its SAVEPOINT, which `journal_mode = OFF` does not support)
        // and skip fsyncs until it is complete.
        conn.pragma_update(None, "journal_mode", "MEMORY")?;
        conn.pragma_update(None, "synchronous", "OFF")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.pragma_update(None, "temp_store", "MEMORY")?;
        schema::migrate(&mut conn, INDEX_MIGRATIONS, &tmp.display().to_string())?;
        let tx = conn.transaction()?;
        tx.execute_batch("PRAGMA defer_foreign_keys = ON")?;
        let tax_sig = taxonomy_signature(catalog)?;
        tx.execute(
            "INSERT INTO meta (id, epoch, generation, taxonomy_sig, taxonomy_version, built_at) VALUES (1, ?1, ?2, ?3, ?4, ?5)",
            params![epoch, generation, tax_sig, taxonomy_version(catalog), schema::unix_now()],
        )?;
        for slug in list_pack_slugs(catalog)? {
            let loaded = pack_signature(catalog, &slug).and_then(|sig| match sig {
                None => Ok(None),
                Some(sig) => {
                    slugs.push(slug.clone());
                    load_pack_mode(catalog, &slug, &sig, cache.as_ref(), roots, mode)
                }
            });
            match loaded {
                Ok(Some(mut rows)) => match apply_pack_isolated(&tx, &rows, false) {
                    Ok(()) => {
                        report.packs += 1;
                        report.files += rows.files.len();
                        report.assets += rows.assets.len();
                        report.warnings.extend(rows.warnings.iter().cloned());
                        backfill.append(&mut rows.claims);
                        orphans.append(&mut rows.orphan_claims);
                    }
                    Err(e) => report.errors.push((slug, e.to_string())),
                },
                Ok(None) => {}
                Err(e) => report.errors.push((slug, e.to_string())),
            }
        }
        // Built once over the filled tables (cheaper than keeping them during the inserts, which
        // delete nothing); §19.25.9 item 2.
        schema::ensure_fk_indexes(&tx)?;
        tx.commit()?;
        // Leave the finished file in WAL mode, empty of frames, so it opens like any other.
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)")?;
        conn.close().map_err(|(_, e)| CoreError::Db(e))?;
        Ok(())
    })();
    if let Err(e) = result {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    // A replaced database must not meet the old one's -wal / -shm.
    for suffix in ["-wal", "-shm"] {
        let mut n = tmp
            .file_name()
            .map_or_else(Default::default, |n| n.to_owned());
        n.push(suffix);
        let _ = fs::remove_file(tmp.with_file_name(n));
    }
    rename_over(&tmp, db)?;
    if let Some(c) = &cache {
        let gone: Vec<String> = match schema::claimed_slugs(c) {
            Ok(v) => v.into_iter().filter(|s| !slugs.contains(s)).collect(),
            Err(e) => {
                report
                    .warnings
                    .push(format!("analysis claims were not read: {e}"));
                Vec::new()
            }
        };
        let complete = report.errors.is_empty();
        report
            .warnings
            .extend(finish_claims(c, mode, &backfill, complete, &gone, &orphans));
    }
    report.elapsed = t0.elapsed();
    Ok(report)
}

/// After a sync or rebuild committed (§19.26.11): in backfill mode record the claims it read and,
/// when every pack of the catalog was computed (`complete`), switch the cache to claimed mode;
/// then delete the claims of the packs in `gone` (packs the sync removed, or that a rebuild did
/// not find) and the `orphans` (claims read in claimed mode whose analysis row is gone, FE-8 L3;
/// each is deleted only if its row is still missing). A cache error is a warning: the next sync
/// does the backfill again, with the same values.
pub fn finish_claims(
    cache: &Connection,
    mode: schema::ClaimsMode,
    backfill: &[schema::ClaimRow],
    complete: bool,
    gone: &[String],
    orphans: &[schema::ClaimRow],
) -> Vec<String> {
    let mut warnings = Vec::new();
    if mode == schema::ClaimsMode::Backfill {
        if let Err(e) = schema::put_claim_rows(cache, backfill, complete) {
            warnings.push(format!("analysis claims were not recorded: {e}"));
        }
    }
    if let Err(e) = schema::delete_claims_of(cache, gone) {
        warnings.push(format!("claims of removed packs were not deleted: {e}"));
    }
    if let Err(e) = schema::delete_orphan_claims(cache, orphans) {
        warnings.push(format!(
            "claims without an analysis row were not deleted: {e}"
        ));
    }
    warnings
}

fn rename_over(tmp: &Path, db: &Path) -> Result<(), CoreError> {
    // The new file is complete; stale sidecars of the file it replaces must go first, or SQLite
    // could try to replay them against the new database.
    for suffix in ["-wal", "-shm"] {
        let mut n = db
            .file_name()
            .map_or_else(Default::default, |n| n.to_owned());
        n.push(suffix);
        let _ = fs::remove_file(db.with_file_name(n));
    }
    rename_with_retry(
        tmp,
        db,
        RENAME_RETRIES,
        RENAME_RETRY_DELAY,
        &mut |a, b| fs::rename(a, b),
        &crate::lock::is_sharing_error,
        &mut std::thread::sleep,
    )
    .map_err(|e| {
        let _ = fs::remove_file(tmp);
        CoreError::Io(e)
    })
}
