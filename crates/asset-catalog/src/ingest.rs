//! `pack add` and `pack locate` orchestration (scan, manifest, group, refs cache, first mint, pack.yaml, commit, roots, index sync). Owner: WP-16. Contract: implementation-plan §4, §5.1, §5.5, §8, §9.
//!
//! # Test-only environment variables
//!
//! `ASSETARIUM_TEST_SEED` (a `u64`) makes `pack add` mint IDs with `IdMinter::seeded(seed)` and
//! `ASSETARIUM_TEST_CLOCK` (an RFC 3339 string) makes every timestamp the catalog writes come from a
//! `FixedClock`. Both exist so golden tests are byte-reproducible; they must not be set in normal
//! use (a fixed seed mints the same IDs for the same assets in every catalog).
//!
//! # Invariants kept here
//!
//! Writes go only into the catalog folder and machine-local files, never into the pack folder (I5);
//! a catalog path inside the pack folder, or inside any root in `roots.toml`, is refused. Absolute
//! paths reach `roots.toml` only. Everything read from an asset file is untrusted data: only
//! reference-bearing files are opened, bounded, and parsed by `asset_core::refs`.

use std::collections::BTreeSet;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use asset_core::clock::{Clock, FixedClock, SystemClock};
use asset_core::group::{self, GroupFile};
use asset_core::id::IdMinter;
use asset_core::index::{build, schema, sync};
use asset_core::ledger::write::{
    commit_release, committed_release, first_mint, manifest_path, pending_manifests, FirstMintInput,
};
use asset_core::lock::{atomic_write, hash_file, CatalogLock};
use asset_core::manifest::Manifest;
use asset_core::pack::{CommitToRepo, License, PackYaml};
use asset_core::paths::{self, Roots};
use asset_core::refs::{self, RefsResult};
use asset_core::rules::RulePacks;
use asset_core::scan::{self, ScanResult};
use asset_core::types::{AssetId, BlobHash, ContentHash, PackId, ReleaseVersion};
use asset_core::{CoreError, RelPath};

use crate::config::Config;
use crate::dto::{PackAddResult, PackLocateResult};
use crate::reader::map_core;
use crate::CatalogError;

pub const ENV_TEST_SEED: &str = "ASSETARIUM_TEST_SEED";
pub const ENV_TEST_CLOCK: &str = "ASSETARIUM_TEST_CLOCK";

/// Files `pack locate` checks (§8).
pub const LOCATE_SAMPLE: usize = 64;

/// At most this many entries of one warning class are listed.
const WARN_CAP: usize = 10;

const CATALOG_GITIGNORE: &str = ".assetarium.lock\n*.bak\n.*.tmp\n";

/// Flags of `pack add <pack> --from DIR --version V ...` (§9).
#[derive(Clone, Debug)]
pub struct PackAddRequest {
    pub pack: PackId,
    pub from: PathBuf,
    pub version: ReleaseVersion,
    pub title: Option<String>,
    pub publisher: Option<String>,
    pub license: Option<String>,
    pub rules: Option<String>,
    pub sha256: bool,
    pub ignore: Vec<String>,
}

/// The clock `pack add` uses: `ASSETARIUM_TEST_CLOCK` (test only) or the system clock.
pub fn clock_from_env() -> Box<dyn Clock> {
    match std::env::var(ENV_TEST_CLOCK) {
        Ok(v) if !v.trim().is_empty() => Box::new(FixedClock(v.trim().to_owned())),
        _ => Box::new(SystemClock),
    }
}

/// The ID minter `pack add` uses: seeded by `ASSETARIUM_TEST_SEED` (test only) or from the OS.
pub fn minter_from_env() -> Result<IdMinter, CatalogError> {
    match std::env::var(ENV_TEST_SEED) {
        Ok(v) if !v.trim().is_empty() => {
            let seed: u64 = v.trim().parse().map_err(|_| {
                CatalogError::Invalid(format!("{ENV_TEST_SEED} must be an unsigned integer"))
            })?;
            Ok(IdMinter::seeded(seed))
        }
        _ => IdMinter::from_os_rng().map_err(map_core),
    }
}

/// `pack add` with the clock and minter from the environment.
pub fn pack_add(cfg: &Config, req: &PackAddRequest) -> Result<PackAddResult, CatalogError> {
    let clock = clock_from_env();
    let mut minter = minter_from_env()?;
    pack_add_with(cfg, req, clock.as_ref(), &mut minter)
}

fn canonical_dir(p: &Path, what: &str) -> Result<PathBuf, CatalogError> {
    let c = p
        .canonicalize()
        .map_err(|e| CatalogError::Invalid(format!("{what} {} is not usable: {e}", p.display())))?;
    if !c.is_dir() {
        return Err(CatalogError::Invalid(format!(
            "{what} {} is not a folder",
            p.display()
        )));
    }
    Ok(c)
}

/// Canonical form of a path that may not exist yet: the deepest existing ancestor is
/// canonicalized and the missing tail appended. Nothing is created.
fn canonical_lenient(p: &Path) -> Result<PathBuf, CatalogError> {
    let abs = std::path::absolute(p)?;
    let mut tail = Vec::new();
    let mut cur = abs.as_path();
    loop {
        match cur.canonicalize() {
            Ok(mut c) => {
                for seg in tail.iter().rev() {
                    c.push(seg);
                }
                return Ok(c);
            }
            Err(_) => match (cur.file_name(), cur.parent()) {
                (Some(n), Some(parent)) => {
                    tail.push(n.to_owned());
                    cur = parent;
                }
                _ => return Ok(abs),
            },
        }
    }
}

/// I5: nothing is written into a publisher folder, and a catalog never lives inside one. The
/// catalog folder need not exist yet (it is not created by this check).
fn refuse_catalog_in_roots(
    catalog: &Path,
    extra_root: Option<&Path>,
    roots_file: &Path,
) -> Result<(), CatalogError> {
    let cat = canonical_lenient(catalog)?;
    let mut candidates: Vec<PathBuf> = extra_root.map(Path::to_path_buf).into_iter().collect();
    let roots = Roots::load(roots_file).map_err(map_core)?;
    for p in roots.packs() {
        if let Some(r) = roots.configured(p).and_then(|c| c.canonicalize().ok()) {
            candidates.push(r);
        }
    }
    for r in candidates {
        if cat.starts_with(&r) {
            return Err(CatalogError::Denied(format!(
                "the catalog {} is inside the pack folder {}: a catalog never lives in an asset folder",
                cat.display(),
                r.display()
            )));
        }
    }
    Ok(())
}

fn has_manifest_or_ledger(pack_dir: &Path) -> Result<bool, CatalogError> {
    if pack_dir.join(build::LEDGER_NAME).exists() {
        return Ok(true);
    }
    match fs::read_dir(pack_dir.join("releases")) {
        Ok(rd) => {
            for e in rd {
                let name = e?.file_name();
                if name.to_string_lossy().ends_with(build::MANIFEST_SUFFIX) {
                    return Ok(true);
                }
            }
            Ok(false)
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

/// Apply the flags to the pack's `PackYaml`. A flag that contradicts an authored value is a usage
/// error (§4.2 [M2]); a flag for an absent value fills it. Returns whether anything changed.
fn merge_flags(py: &mut PackYaml, req: &PackAddRequest) -> Result<bool, CatalogError> {
    let mut changed = false;
    fn fill(
        name: &str,
        have: &mut Option<String>,
        want: &Option<String>,
        changed: &mut bool,
    ) -> Result<(), CatalogError> {
        match (have.as_deref(), want) {
            (Some(h), Some(w)) if h != w => Err(CatalogError::Invalid(format!(
                "--{name} {w:?} contradicts pack.yaml ({h:?}); edit pack.yaml or drop the flag"
            ))),
            (None, Some(w)) => {
                *have = Some(w.clone());
                *changed = true;
                Ok(())
            }
            _ => Ok(()),
        }
    }
    fill("title", &mut py.title, &req.title, &mut changed)?;
    fill("publisher", &mut py.publisher, &req.publisher, &mut changed)?;
    fill("rules", &mut py.rules, &req.rules, &mut changed)?;
    if let Some(id) = &req.license {
        match &py.license {
            Some(l) if &l.id != id => {
                return Err(CatalogError::Invalid(format!(
                    "--license {id:?} contradicts pack.yaml ({:?})",
                    l.id
                )))
            }
            Some(_) => {}
            None => {
                py.license = Some(License {
                    id: id.clone(),
                    file: None,
                    commit_to_repo: CommitToRepo::Forbidden,
                    extra: Default::default(),
                });
                changed = true;
            }
        }
    }
    if req.sha256 && !py.wants_sha256() {
        py.hashes.push("sha256".to_owned());
        changed = true;
    }
    for g in &req.ignore {
        if !py.ignore.contains(g) {
            py.ignore.push(g.clone());
            changed = true;
        }
    }
    Ok(changed)
}

fn capped(out: &mut Vec<String>, class: &str, items: &[String]) {
    for i in items.iter().take(WARN_CAP) {
        out.push(format!("{class}: {i}"));
    }
    if items.len() > WARN_CAP {
        out.push(format!(
            "{class}: and {} more not listed",
            items.len() - WARN_CAP
        ));
    }
}

fn scan_warnings(scan: &ScanResult, groups: &group::GroupResult) -> Vec<String> {
    let mut w = Vec::new();
    capped(&mut w, "skipped_link", &scan.skipped_links);
    capped(&mut w, "nested_repo", &scan.nested_repos);
    let unindexable: Vec<String> = scan
        .unindexable
        .iter()
        .map(|s| format!("{} ({})", s.path, s.reason))
        .collect();
    capped(&mut w, "unindexable", &unindexable);
    let keys: Vec<String> = scan
        .key_collisions
        .iter()
        .map(|k| format!("{} collides with {}", k.other, k.owner))
        .collect();
    capped(&mut w, "key_collision", &keys);
    let nfc: Vec<String> = scan
        .warnings
        .iter()
        .map(|x| format!("{} ({})", x.path, x.kind.as_str()))
        .collect();
    capped(&mut w, "non_nfc_name", &nfc);
    let r = &groups.report;
    if r.format_collision > 0 {
        w.push(format!("format_collision: {}", r.format_collision));
    }
    if r.refs_truncated > 0 {
        w.push(format!("refs_truncated: {}", r.refs_truncated));
    }
    for (reason, n) in &r.refs_rejected {
        w.push(format!("refs_rejected: {n} file(s) {reason}"));
    }
    if r.read_errors > 0 {
        w.push(format!("read_errors: {}", r.read_errors));
    }
    if !groups.orphan_companions.is_empty() {
        w.push(format!(
            "orphan_companions: {} .bin/.mtl file(s) nothing references",
            groups.orphan_companions.len()
        ));
    }
    w
}

/// Every asset ID and every handle (current or old) in the catalog's ledgers.
fn issued_in_catalog(catalog: &Path) -> Result<(BTreeSet<String>, BTreeSet<String>), CatalogError> {
    let mut ids = BTreeSet::new();
    let mut handles = BTreeSet::new();
    for slug in build::list_pack_slugs(catalog).map_err(map_core)? {
        let path = build::packs_dir(catalog)
            .join(&slug)
            .join(build::LEDGER_NAME);
        if let Some(l) = asset_core::ledger::Ledger::read_snapshot_opt(&path).map_err(map_core)? {
            for e in l.ledger.entries {
                ids.insert(e.id.to_string());
                handles.insert(e.handle.to_string());
                handles.extend(e.old_handles.iter().map(ToString::to_string));
            }
        }
    }
    Ok((ids, handles))
}

/// First ingest of a pack (§9 `pack add`, folder form).
///
/// Order, under the catalog lock: refuse when the pack already has a manifest or ledger; honour or
/// build `pack.yaml`; scan; refuse unreadable files; build the manifest (seq 1); group (reading only
/// reference-bearing files); cache the parsed references; first mint (checked against every ID and
/// handle in the catalog); write `pack.yaml`; `commit_release` (manifest, then ledger = commit
/// point); write the root to `roots.toml`; `index::sync`.
pub fn pack_add_with(
    cfg: &Config,
    req: &PackAddRequest,
    clock: &dyn Clock,
    minter: &mut IdMinter,
) -> Result<PackAddResult, CatalogError> {
    let catalog = cfg.catalog()?.to_path_buf();
    let from = canonical_dir(&req.from, "--from")?;
    let rules_packs = RulePacks::embedded();
    if let Some(r) = &req.rules {
        if rules_packs.get(r).is_none() {
            return Err(CatalogError::Invalid(format!(
                "unknown rule pack {r:?} (built in: default, kaykit)"
            )));
        }
    }
    // I5, before anything is created or written.
    refuse_catalog_in_roots(&catalog, Some(&from), &cfg.roots)?;
    let cat_canon = canonical_lenient(&catalog)?;
    if from.starts_with(&cat_canon) {
        return Err(CatalogError::Denied(format!(
            "the pack folder {} is inside the catalog",
            from.display()
        )));
    }
    fs::create_dir_all(&catalog)?;
    cfg.ensure_dirs()?;

    let lock = CatalogLock::acquire_default(&catalog).map_err(map_core)?;
    let pack_dir = build::packs_dir(&catalog).join(req.pack.as_str());
    if has_manifest_or_ledger(&pack_dir)? {
        return Err(CatalogError::Denied(format!(
            "pack {} already has a manifest or ledger in the catalog; use `pack update` for a new release \
             (an interrupted first add leaves a pending manifest: remove packs/{}/releases to retry)",
            req.pack, req.pack
        )));
    }

    // pack.yaml: honour an authored one, else build it from the flags.
    let yaml_path = PackYaml::path_in(&catalog, &req.pack);
    let existed = yaml_path.exists();
    let mut py = if existed {
        let py = PackYaml::load(&yaml_path).map_err(map_core)?;
        if py.pack != req.pack {
            return Err(CatalogError::Invalid(format!(
                "pack.yaml names pack {}, not {}",
                py.pack, req.pack
            )));
        }
        py
    } else {
        PackYaml::new(req.pack.clone())
    };
    let yaml_changed = merge_flags(&mut py, req)?;
    let rules = rules_packs
        .resolve(py.rules.as_deref().unwrap_or("default"))
        .map_err(map_core)?;

    // Scan (asset files are opened read-only and links are never followed).
    let opts = py.scan_options();
    let scanned = scan::scan(&from, &opts, clock).map_err(map_core)?;
    if !scanned.unreadable.is_empty() {
        let list: Vec<String> = scanned
            .unreadable
            .iter()
            .take(WARN_CAP)
            .map(|s| format!("{} ({})", s.path, s.reason))
            .collect();
        return Err(CatalogError::Denied(format!(
            "{} file(s) unreadable, so no complete manifest can be written: {}{}",
            scanned.unreadable.len(),
            list.join("; "),
            if scanned.unreadable.len() > WARN_CAP {
                "; ..."
            } else {
                ""
            }
        )));
    }
    if scanned.files.is_empty() {
        return Err(CatalogError::Invalid(format!(
            "no files found in {}",
            from.display()
        )));
    }

    let manifest = Manifest::from_scan(
        req.pack.clone(),
        req.version.clone(),
        1,
        &scanned,
        &opts,
        None,
    );

    // Group; read only the reference-bearing files, bounded, and remember their parsed references.
    let files = group::group_files_from_manifest(&manifest);
    let subpacks = group::subpack_lookup(&manifest);
    let roots = Roots::from_map([(req.pack.clone(), from.clone())]);
    let mut cached: Vec<(BlobHash, RefsResult)> = Vec::new();
    let mut changed_during: Vec<String> = Vec::new();
    let groups = group::group_with_refs(&files, &subpacks, &rules, &mut |f: &GroupFile| {
        let resolved = paths::resolve(&roots, &req.pack, &f.path)
            .map_err(|e| io::Error::other(e.to_string()))?;
        let mut buf = Vec::new();
        fs::File::open(&resolved.path)?
            .take(refs::MAX_BYTES as u64 + 1)
            .read_to_end(&mut buf)?;
        if buf.len() <= refs::MAX_BYTES {
            if let Some(ContentHash::B3(h)) = f.hash {
                if BlobHash::of(&buf) != h {
                    changed_during.push(f.path.to_string());
                    return Err(io::Error::other("changed while the pack was being added"));
                }
            }
        }
        let r = refs::extract(&f.path, &buf);
        if let Some(ContentHash::B3(h)) = f.hash {
            cached.push((h, r.clone()));
        }
        Ok(r)
    });
    if !changed_during.is_empty() {
        return Err(CatalogError::Denied(format!(
            "files changed while the pack was being added: {}",
            changed_during
                .iter()
                .take(WARN_CAP)
                .cloned()
                .collect::<Vec<_>>()
                .join(", ")
        )));
    }
    // The cache must hold the references before the index is built from the catalog.
    {
        let conn = schema::open_cache(&cfg.cache).map_err(map_core)?;
        for (blob, r) in &cached {
            schema::put_refs(&conn, blob, r).map_err(map_core)?;
        }
    }

    // First mint against every ID and handle already in the catalog.
    let (ids, handles) = issued_in_catalog(&catalog)?;
    let ledger = first_mint(FirstMintInput {
        groups: &groups,
        manifest: &manifest,
        pack_yaml: &py,
        clock,
        minter,
        id_taken: &|id: &AssetId| ids.contains(id.as_str()),
        handle_issued: &|h: &str| handles.contains(h),
    })
    .map_err(map_core)?;

    // Writes: .gitignore, pack.yaml, manifest + ledger (the commit point), root, index.
    let gi = catalog.join(".gitignore");
    if !gi.exists() {
        atomic_write(&gi, CATALOG_GITIGNORE.as_bytes()).map_err(map_core)?;
    }
    if !existed {
        py.create(&yaml_path).map_err(map_core)?;
    } else if yaml_changed {
        // The same merge, applied to the file's own content through the structured writer.
        PackYaml::update(&yaml_path, |p| {
            let _ = merge_flags(p, req);
        })
        .map_err(map_core)?;
    }
    let bytes = manifest.to_bytes(clock).map_err(map_core)?;
    commit_release(&pack_dir, &bytes, None, &ledger, &lock).map_err(map_core)?;
    paths::set_root(
        &cfg.roots,
        &req.pack,
        Path::new(&paths::display_path(&from)),
    )
    .map_err(map_core)?;
    drop(lock);
    let rep = sync::sync(&catalog, &cfg.index).map_err(map_core)?;
    if let Some((slug, msg)) = rep.errors.iter().find(|(s, _)| s == req.pack.as_str()) {
        return Err(CatalogError::Core(CoreError::Other(format!(
            "pack {slug} was written but the index could not read it: {msg}"
        ))));
    }

    Ok(PackAddResult {
        pack: req.pack.to_string(),
        release: req.version.to_string(),
        files: manifest.entries.len(),
        assets: ledger.entries.len(),
        ignored: scanned.ignored,
        unindexable: scanned.unindexable.len(),
        unreadable: 0,
        warnings: scan_warnings(&scanned, &groups),
    })
}

/// Which manifest entries `pack locate` checks: the first [`LOCATE_SAMPLE`] by BLAKE3 of the path
/// (§8). Deterministic, and not chosen by whoever supplied the folder.
pub fn locate_sample(manifest: &Manifest) -> Vec<usize> {
    let mut keyed: Vec<([u8; 32], usize)> = manifest
        .entries
        .iter()
        .enumerate()
        .map(|(i, e)| (*BlobHash::of(e.path.as_str().as_bytes()).as_bytes(), i))
        .collect();
    keyed.sort();
    keyed
        .into_iter()
        .take(LOCATE_SAMPLE)
        .map(|(_, i)| i)
        .collect()
}

/// `pack locate <pack> DIR` (§8): verify a sample of the committed release's files by size and
/// hash, then write the root to `roots.toml` and sync the index. Anything that does not match is
/// `Denied` and nothing is written.
pub fn pack_locate(
    cfg: &Config,
    pack: &PackId,
    dir: &Path,
) -> Result<PackLocateResult, CatalogError> {
    let catalog = cfg.catalog()?.to_path_buf();
    let pack_dir = build::packs_dir(&catalog).join(pack.as_str());
    let (release, _seq) = committed_release(&pack_dir.join(build::LEDGER_NAME))
        .map_err(map_core)?
        .ok_or_else(|| {
            CatalogError::NotFound(format!(
                "pack {pack} has no committed release in the catalog"
            ))
        })?;
    let manifest = Manifest::read(&manifest_path(&pack_dir, &release)).map_err(map_core)?;
    let root = canonical_dir(dir, "folder")?;
    cfg.ensure_dirs()?;
    refuse_catalog_in_roots(&catalog, Some(&root), &cfg.roots)?;

    let roots = Roots::from_map([(pack.clone(), root.clone())]);
    let sample = locate_sample(&manifest);
    let mut bad: Vec<String> = Vec::new();
    for &i in &sample {
        let e = &manifest.entries[i];
        let rel: &RelPath = &e.path;
        let problem = match paths::resolve(&roots, pack, rel) {
            Err(err) => Some(format!("{rel}: {err}")),
            Ok(r) if !r.exists => Some(format!("{rel}: missing")),
            Ok(r) => match fs::metadata(&r.path) {
                Err(err) => Some(format!("{rel}: {err}")),
                Ok(m) if m.len() != e.size => Some(format!(
                    "{rel}: size {} differs from the catalog's {}",
                    m.len(),
                    e.size
                )),
                Ok(_) => match (e.blake3, hash_file(&r.path)) {
                    (Some(want), Ok(Some(got))) if got != want => {
                        Some(format!("{rel}: content differs from the catalog's hash"))
                    }
                    (_, Err(err)) => Some(format!("{rel}: {err}")),
                    _ => None,
                },
            },
        };
        if let Some(p) = problem {
            bad.push(p);
        }
    }
    if !bad.is_empty() {
        return Err(CatalogError::Denied(format!(
            "{} of {} sampled file(s) do not match pack {pack} release {release}: {}{}",
            bad.len(),
            sample.len(),
            bad.iter().take(5).cloned().collect::<Vec<_>>().join("; "),
            if bad.len() > 5 { "; ..." } else { "" }
        )));
    }
    let shown = paths::display_path(&root);
    paths::set_root(&cfg.roots, pack, Path::new(&shown)).map_err(map_core)?;
    let rep = sync::sync(&catalog, &cfg.index).map_err(map_core)?;
    if let Some((slug, msg)) = rep.errors.first() {
        return Err(CatalogError::Core(CoreError::Other(format!(
            "index could not read pack {slug}: {msg}"
        ))));
    }
    Ok(PackLocateResult {
        pack: pack.to_string(),
        root: shown,
        verified: sample.len(),
    })
}

/// Pending (written, uncommitted) manifests of a pack, for `doctor`.
pub(crate) fn pending_count(pack_dir: &Path) -> Result<usize, CatalogError> {
    let header = asset_core::ledger::Ledger::read_snapshot_opt(&pack_dir.join(build::LEDGER_NAME))
        .map_err(map_core)?
        .map(|s| s.ledger.header);
    Ok(pending_manifests(pack_dir, header.as_ref())
        .map_err(map_core)?
        .len())
}
