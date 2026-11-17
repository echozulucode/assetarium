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
use crate::ledger::{Ledger, LedgerEntry, LedgerHeader, LedgerStatus, LEDGER_FORMAT};
use crate::lock::{rename_with_retry, RENAME_RETRIES, RENAME_RETRY_DELAY};
use crate::manifest::{Manifest, ManifestHeader, MANIFEST_FORMAT};
use crate::pack::PackYaml;
use crate::refs::{self, ExtractedRef, RefKind, Unresolved};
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

/// Pack folders under `<catalog>/packs/` whose name is a valid pack ID, sorted.
pub fn list_pack_slugs(catalog: &Path) -> Result<Vec<String>, CoreError> {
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
    Ok(Some(h.finalize().to_hex().to_string()))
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

/// Parse `assets.ndjson`: a `$ledger` header line, then one entry per line (§4.4).
pub fn parse_ledger(text: &str, file: &str) -> Result<Ledger, CoreError> {
    let err = |line: usize, msg: String| CoreError::Manifest {
        file: file.to_owned(),
        line,
        msg,
    };
    let mut lines = text.split('\n');
    let first = lines.next().unwrap_or("");
    let probe: serde_json::Value =
        serde_json::from_str(first).map_err(|e| err(1, format!("header: {e}")))?;
    let found = probe
        .get("$ledger")
        .and_then(serde_json::Value::as_u64)
        .ok_or_else(|| err(1, "first line is not a ledger header".to_owned()))?;
    if found > u64::from(LEDGER_FORMAT) {
        return Err(GuardError::NewerFormat {
            file: file.to_owned(),
            found: u32::try_from(found).unwrap_or(u32::MAX),
            supported: LEDGER_FORMAT,
        }
        .into());
    }
    let header: LedgerHeader =
        serde_json::from_value(probe).map_err(|e| err(1, format!("header: {e}")))?;
    let rest: Vec<&str> = lines.collect();
    let mut entries = Vec::with_capacity(rest.len());
    for (i, l) in rest.iter().enumerate() {
        if l.is_empty() {
            if i + 1 == rest.len() {
                break;
            }
            return Err(err(i + 2, "blank line".to_owned()));
        }
        let e: LedgerEntry = serde_json::from_str(l).map_err(|e| err(i + 2, e.to_string()))?;
        entries.push(e);
    }
    Ok(Ledger { header, entries })
}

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

/// Read the cached references of a source file (analyzer `"refs"`), if the cache has them.
fn cached_refs(cache: Option<&Connection>, hash: Option<&BlobHash>) -> Option<refs::RefsResult> {
    let (c, h) = (cache?, hash?);
    schema::get_refs(c, h).ok().flatten()
}

/// Expand one extracted reference into `file_refs` rows (an OBJ `mtllib` line may name several
/// files). Mirrors `group::rows_for`, which is private to WP-13.
fn ref_rows_for(
    source: &RelPath,
    er: &ExtractedRef,
    ord: &mut i64,
    find: &impl Fn(&str) -> Option<RelPath>,
    out: &mut Vec<(i64, RefKind, String, Outcome)>,
) {
    let mut push = |raw: String, o: Outcome| {
        if *ord as usize >= refs::MAX_REFS {
            return;
        }
        out.push((*ord, er.kind, raw, o));
        *ord += 1;
    };
    let resolve = |name: &str| match refs::resolve_target(source, name, find) {
        Ok(t) => Outcome::Resolved(t),
        Err(u) => Outcome::Unresolved(u),
    };
    if er.embedded {
        push(er.raw.clone(), Outcome::Embedded);
        return;
    }
    let Some(target) = &er.target else {
        let reason = if er.bad_encoding {
            Unresolved::BadEncoding
        } else {
            Unresolved::Empty
        };
        push(er.raw.clone(), Outcome::Unresolved(reason));
        return;
    };
    if er.kind == RefKind::ObjMtllib {
        match resolve(target) {
            Outcome::Resolved(t) => push(target.clone(), Outcome::Resolved(t)),
            _ => {
                for name in target.split_whitespace() {
                    push(name.to_owned(), resolve(name));
                }
            }
        }
    } else {
        push(er.raw.clone(), resolve(target));
    }
}

enum Outcome {
    Embedded,
    Resolved(RelPath),
    Unresolved(Unresolved),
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
    let dir = packs_dir(catalog).join(slug);
    let ledger_path = dir.join(LEDGER_NAME);
    let ledger_text = match fs::read_to_string(&ledger_path) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let ledger = parse_ledger(&ledger_text, &ledger_path.display().to_string())?;
    if ledger.header.pack.as_str() != slug {
        return Err(CoreError::Invalid(format!(
            "{}: ledger names pack {}, folder is {slug}",
            ledger_path.display(),
            ledger.header.pack
        )));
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
            .entry(sp.clone())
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
            .and_then(|s| sp_index.get(s))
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

    // Assets, in ledger (ID) order.
    let mut seen_handles: HashSet<String> = HashSet::new();
    for le in &ledger.entries {
        let ai = rows.assets.len();
        let active = le.status == LedgerStatus::Active;
        let mut kind = le.media.clone();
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
        rows.assets.push(AssetRow {
            id: le.id.to_string(),
            subpack: sp_index.get(le.subpack.as_str()).copied(),
            handle: le.handle.to_string(),
            name: le.name.clone(),
            logical_key: le.key.clone(),
            media: le.media.clone(),
            kind,
            category: None,
            active,
            first_seen: le.first_seen.to_string(),
            last_seen: le.last_seen.to_string(),
            changed_in: le.changed_in.as_ref().map(ToString::to_string),
            parent: le.parent.as_ref().map(ToString::to_string),
            rig: le.rig.clone(),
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
            let Some(res) = cached_refs(cache, e.blake3.as_ref()) else {
                continue;
            };
            let mut ord = 0i64;
            let mut out = Vec::new();
            for er in &res.refs {
                ref_rows_for(&e.path, er, &mut ord, &find_in, &mut out);
            }
            for (ord, kind, raw, o) in out {
                let (target, embedded, reason) = match o {
                    Outcome::Embedded => (None, true, None),
                    Outcome::Resolved(t) => (file_idx(t.as_str()), false, None),
                    Outcome::Unresolved(u) => (None, false, Some(u.as_str())),
                };
                ref_rows.push(RefRow {
                    file: fi,
                    ord,
                    rel: kind.as_str(),
                    raw,
                    target,
                    embedded,
                    reason,
                });
            }
        }
        rows.file_refs = ref_rows;
    }

    // Phase 5: tags.rules.ndjson / tags.llm.ndjson / tags.yaml would fill `tags`, `facets`,
    // `assets.category` and `kind` here. No tag files exist yet, so the effective tag set is empty.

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
        catalog_sig: sig.to_owned(),
    });
    Ok(Some(rows))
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
    pub elapsed: Duration,
}

/// Full rebuild: build `index.sqlite3.<pid>.tmp` with a new random epoch, continue the old
/// file's generation when it is readable (else 1), checkpoint, close, rename over `db`.
pub fn rebuild(catalog: &Path, db: &Path) -> Result<RebuildReport, CoreError> {
    let _x = lock_exclusive(db)?;
    rebuild_locked(catalog, db)
}

/// [`rebuild`] for a caller that already holds the exclusive lock.
pub fn rebuild_locked(catalog: &Path, db: &Path) -> Result<RebuildReport, CoreError> {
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
    let cache = if cache_path.exists() {
        schema::open_cache(&cache_path).ok()
    } else {
        None
    };

    let epoch = schema::new_epoch()?;
    let generation = old_gen + 1;
    let mut report = RebuildReport {
        epoch: epoch.clone(),
        generation,
        packs: 0,
        files: 0,
        assets: 0,
        errors: Vec::new(),
        elapsed: Duration::ZERO,
    };
    let result = (|| -> Result<(), CoreError> {
        let mut conn = Connection::open(&tmp)?;
        // A scratch file nobody else sees: skip the journal and fsyncs until it is complete.
        conn.pragma_update(None, "journal_mode", "OFF")?;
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
                Some(sig) => load_pack(catalog, &slug, &sig, cache.as_ref()),
            });
            match loaded {
                Ok(Some(rows)) => {
                    insert_pack(&tx, &rows)?;
                    report.packs += 1;
                    report.files += rows.files.len();
                    report.assets += rows.assets.len();
                }
                Ok(None) => {}
                Err(e) => report.errors.push((slug, e.to_string())),
            }
        }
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
    report.elapsed = t0.elapsed();
    Ok(report)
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
