//! `pack add` and `pack locate` orchestration (scan, manifest, group, refs cache, first mint, pack.yaml, commit, roots, index sync). Owner: WP-16; WP-32 from contract v4. Contract: implementation-plan §4, §5.1, §5.5, §8, §9.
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
use std::io;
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
use crate::dto::{PackAddResult, PackLocateResult, SetLicenseRequest, SetLicenseResult};
use crate::reader::{map_core, map_data};
use crate::CatalogError;

pub const ENV_TEST_SEED: &str = "ASSETARIUM_TEST_SEED";
pub const ENV_TEST_CLOCK: &str = "ASSETARIUM_TEST_CLOCK";

/// Files `pack locate` checks (§8).
pub const LOCATE_SAMPLE: usize = 64;

/// At most this many entries of one warning class are listed.
pub(crate) const WARN_CAP: usize = 10;

pub(crate) const CATALOG_GITIGNORE: &str = ".assetarium.lock\n*.bak\n.*.tmp\n";

/// Written next to the catalog `.gitignore` when absent (L2): ledgers and manifests are
/// byte-exact NDJSON that git must never convert; authored YAML is LF everywhere.
pub(crate) const CATALOG_GITATTRIBUTES: &str = "*.ndjson -text\n*.yaml text eol=lf\n";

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

pub(crate) fn canonical_dir(p: &Path, what: &str) -> Result<PathBuf, CatalogError> {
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
pub(crate) fn canonical_lenient(p: &Path) -> Result<PathBuf, CatalogError> {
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
pub(crate) fn refuse_catalog_in_roots(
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

/// Machine-local derived data (staging, hash cache, `projects.toml`, the index and its cache) never
/// lives inside the catalog, which is a git repository others may clone (I2, WP-33 L1). `local` is
/// (what, path) pairs; the paths need not exist yet.
pub(crate) fn refuse_local_in_catalog(
    catalog: &Path,
    local: &[(&str, PathBuf)],
) -> Result<(), CatalogError> {
    let cat = canonical_lenient(catalog)?;
    for (what, path) in local {
        let p = canonical_lenient(path)?;
        if p.starts_with(&cat) {
            return Err(CatalogError::Denied(format!(
                "the {what} {} would be inside the catalog {}: machine-local data never lives in \
                 the catalog; point --index/--roots (or their environment variables) elsewhere",
                p.display(),
                cat.display()
            )));
        }
    }
    Ok(())
}

/// What the catalog already holds for a pack, for `pack add`.
enum PackState {
    /// Nothing: a first add.
    Fresh,
    /// A ledger exists: the release is committed (the ledger header is the commit point, §4.4).
    Committed,
    /// Manifests but no ledger: an interrupted first add. Each entry is (version, seq, path).
    Pending(Vec<(ReleaseVersion, u64, PathBuf)>),
}

fn pack_state(pack_dir: &Path) -> Result<PackState, CatalogError> {
    if pack_dir.join(build::LEDGER_NAME).exists() {
        return Ok(PackState::Committed);
    }
    let pending = pending_manifests(pack_dir, None).map_err(map_data)?;
    Ok(if pending.is_empty() {
        PackState::Fresh
    } else {
        PackState::Pending(pending)
    })
}

/// Compare a pending manifest with the one the folder produces now, ignoring `created` (M1).
fn same_manifest_ignoring_created(pending: &Manifest, now: &Manifest) -> bool {
    let mut a = pending.clone();
    a.header.created = String::new();
    let mut b = now.clone();
    b.header.created = String::new();
    a == b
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
                    detected: None,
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

pub(crate) fn capped(out: &mut Vec<String>, class: &str, items: &[String]) {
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
pub(crate) fn issued_in_catalog(
    catalog: &Path,
) -> Result<(BTreeSet<String>, BTreeSet<String>), CatalogError> {
    let mut ids = BTreeSet::new();
    let mut handles = BTreeSet::new();
    // Every pack, removed ones included (§19.27.1): their IDs and handles stay reserved.
    for slug in build::list_all_pack_slugs(catalog).map_err(map_data)? {
        let path = build::packs_dir(catalog)
            .join(&slug)
            .join(build::LEDGER_NAME);
        if let Some(l) = asset_core::ledger::Ledger::read_snapshot_opt(&path).map_err(map_data)? {
            for e in l.ledger.entries {
                ids.insert(e.id.to_string());
                handles.insert(e.handle.to_string());
                handles.extend(e.old_handles.iter().map(ToString::to_string));
            }
        }
    }
    Ok((ids, handles))
}

/// M2: refuse to commit when grouping could not read a reference-bearing file (exit 5).
fn refuse_incomplete_grouping(
    report: &group::GroupReport,
    read_failed: &[String],
) -> Result<(), CatalogError> {
    if report.read_errors == 0 {
        return Ok(());
    }
    // The paths grouping counted (core, bounded), plus the I/O reasons this caller saw.
    let mut listed: Vec<String> = Vec::new();
    for p in &report.read_error_paths {
        match read_failed.iter().find(|r| r.starts_with(p.as_str())) {
            Some(r) => listed.push(r.clone()),
            None => listed.push(p.clone()),
        }
    }
    let read_failed = &listed;
    Err(CatalogError::Denied(format!(
        "{} reference-bearing file(s) could not be read, so the grouping would be incomplete and \
         no release is committed: {}{}; fix the folder and run `pack add` again",
        report.read_errors,
        read_failed
            .iter()
            .take(WARN_CAP)
            .cloned()
            .collect::<Vec<_>>()
            .join("; "),
        if read_failed.len() > WARN_CAP {
            "; ..."
        } else {
            ""
        }
    )))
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
    crate::packs::refuse_removed(cfg, &req.pack)?;
    pack_add_inner(cfg, req, clock, minter, None)
}

/// `--budget-secs` / `--rescan` of `pack add --from`.
#[derive(Clone, Copy, Debug, Default)]
pub struct AddResume {
    pub budget: Option<std::time::Duration>,
    pub rescan: bool,
}

/// Result of [`pack_add_resumable`].
#[derive(Debug)]
pub enum PackAddOutcome {
    Added(Box<PackAddResult>),
    /// The budget ran out: the walk and hashes so far are saved (exit 6); run the same command.
    Incomplete(crate::update::stage::Progress),
}

/// [`pack_add_with`] whose walk and hashing run through the resumable hasher of §18.6
/// (`update::stage::hash_folder`, outside the catalog lock): the hash cache and the saved walk are
/// shared with `pack update --from` and `--refs-from`. When the budget runs out nothing is written
/// to the catalog.
pub fn pack_add_resumable(
    cfg: &Config,
    req: &PackAddRequest,
    resume: AddResume,
    clock: &dyn Clock,
    minter: &mut IdMinter,
) -> Result<PackAddOutcome, CatalogError> {
    use crate::update::stage::{self, HashOutcome, HashRequest};
    crate::packs::refuse_removed(cfg, &req.pack)?;
    let catalog = cfg.catalog()?.to_path_buf();
    let from = canonical_dir(&req.from, "--from")?;
    refuse_catalog_in_roots(&catalog, Some(&from), &cfg.roots)?;
    refuse_local_in_catalog(&catalog, &stage::local_paths(cfg))?;
    if from.starts_with(canonical_lenient(&catalog)?) {
        return Err(CatalogError::Denied(format!(
            "the pack folder {} is inside the catalog",
            from.display()
        )));
    }
    let yaml_path = PackYaml::path_in(&catalog, &req.pack);
    let mut py = if yaml_path.exists() {
        PackYaml::load(&yaml_path).map_err(map_core)?
    } else {
        PackYaml::new(req.pack.clone())
    };
    merge_flags(&mut py, req)?;
    let opts = py.scan_options();
    let scope = format!("add:{}:{}", req.pack, req.version);
    let hash_req = HashRequest {
        dir: &from,
        opts: &opts,
        sha256: opts.sha256,
        only: None,
        deadline: resume.budget.map(|b| std::time::Instant::now() + b),
        max_files: None,
        rescan: resume.rescan,
        scope: &scope,
    };
    match stage::hash_folder(cfg, &hash_req, clock)? {
        HashOutcome::Incomplete(p) => Ok(PackAddOutcome::Incomplete(p)),
        HashOutcome::Complete(scanned) => Ok(PackAddOutcome::Added(Box::new(pack_add_inner(
            cfg,
            req,
            clock,
            minter,
            Some(scanned),
        )?))),
    }
}

fn pack_add_inner(
    cfg: &Config,
    req: &PackAddRequest,
    clock: &dyn Clock,
    minter: &mut IdMinter,
    prescanned: Option<scan::ScanResult>,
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
    refuse_local_in_catalog(
        &catalog,
        &[
            ("index", cfg.index.clone()),
            ("index cache", cfg.cache.clone()),
            ("roots file", cfg.roots.clone()),
        ],
    )?;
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
    let pending = match pack_state(&pack_dir)? {
        PackState::Fresh => Vec::new(),
        PackState::Committed => {
            return Err(CatalogError::Denied(format!(
                "pack {pack} is already added to this catalog. To point this machine at its folder use \
                 `pack locate {pack} DIR`; to refresh the index or check for drift use `scan {pack}`; \
                 for a new release use `pack update`",
                pack = req.pack
            )));
        }
        PackState::Pending(p) => p,
    };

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
    let scanned = match prescanned {
        Some(s) => s,
        None => scan::scan(&from, &opts, clock).map_err(map_core)?,
    };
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
    let mut read_failed: Vec<String> = Vec::new();
    let groups = group::group_with_refs(&files, &subpacks, &rules, &mut |f: &GroupFile| {
        let resolved = paths::resolve(&roots, &req.pack, &f.path)
            .map_err(|e| io::Error::other(e.to_string()))?;
        // A large GLB reads only its JSON chunk; the full file is hashed by streaming (never
        // held in memory) to catch a change between the scan and this read.
        let buf = match refs::read_for_extract(&resolved.path, &f.path) {
            Ok(b) => b,
            Err(e) => {
                read_failed.push(format!("{} ({e})", f.path));
                return Err(e);
            }
        };
        if let Some(ContentHash::B3(h)) = f.hash {
            match hash_file(&resolved.path) {
                Ok(Some(got)) if got == h => {}
                Ok(Some(_)) => {
                    changed_during.push(f.path.to_string());
                    return Err(io::Error::other("changed while the pack was being added"));
                }
                Ok(None) => {
                    read_failed.push(format!("{} (disappeared)", f.path));
                    return Err(io::Error::from(io::ErrorKind::NotFound));
                }
                Err(e) => {
                    read_failed.push(format!("{} ({e})", f.path));
                    return Err(io::Error::other(e.to_string()));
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
    // M2: a transient read error drops a file's references and would change the grouping, so the
    // release is not committed. Deterministic rejections (`refs_rejected`) stay warnings.
    refuse_incomplete_grouping(&groups.report, &read_failed)?;
    // Resume of an interrupted first add (issue 9): the pending manifest is kept only when the
    // folder still produces the same release; its bytes (and `created`) are then reused.
    let mut resume_bytes: Option<Vec<u8>> = None;
    if !pending.is_empty() {
        let mismatch = |why: String| {
            CatalogError::Denied(format!(
                "pack {pack} has a pending manifest from an interrupted `pack add` (no release is \
                 committed) and {why}. Restore the folder as it was, or remove \
                 packs/{pack}/releases from the catalog and add again",
                pack = req.pack
            ))
        };
        let [(v, seq, path)] = pending.as_slice() else {
            return Err(mismatch(format!(
                "there are {} pending manifests instead of one",
                pending.len()
            )));
        };
        if *seq != 1 || *v != req.version {
            return Err(mismatch(format!(
                "it is for release {v} (seq {seq}), not {} (seq 1)",
                req.version
            )));
        }
        let old = Manifest::read(path).map_err(map_data)?;
        if !same_manifest_ignoring_created(&old, &manifest) {
            return Err(mismatch(
                "the folder no longer matches it (files were added, removed or changed)".to_owned(),
            ));
        }
        resume_bytes = Some(fs::read(path)?);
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

    // Writes: .gitignore, .gitattributes, pack.yaml, manifest + ledger (the commit point), root,
    // index. Before the commit a failure is an error and a retry resumes; after it the pack is
    // added, so later failures are warnings (H1).
    for (name, body) in [
        (".gitignore", CATALOG_GITIGNORE),
        (".gitattributes", CATALOG_GITATTRIBUTES),
    ] {
        let f = catalog.join(name);
        if !f.exists() {
            atomic_write(&f, body.as_bytes()).map_err(map_core)?;
        }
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
    let bytes = match resume_bytes {
        Some(b) => b,
        None => manifest.to_bytes(clock).map_err(map_core)?,
    };
    commit_release(&pack_dir, &bytes, None, &ledger, &lock).map_err(map_core)?;
    drop(lock);

    let mut warnings = scan_warnings(&scanned, &groups);
    let pack = &req.pack;
    if let Err(e) = paths::set_root(&cfg.roots, pack, Path::new(&paths::display_path(&from))) {
        warnings.push(format!(
            "root_not_recorded: pack {pack} is committed but this machine's root could not be written ({e}); \
             run `pack locate {pack} DIR`"
        ));
    }
    let sync_roots = Roots::load(&cfg.roots).ok();
    let opts = sync::SyncOptions {
        roots: sync_roots,
        ..Default::default()
    };
    match sync::sync_with(&catalog, &cfg.index, &opts) {
        Ok(rep) => {
            warnings.extend(rep.warnings.iter().map(|w| format!("index: {w}")));
            if let Some((slug, msg)) = rep.errors.iter().find(|(s, _)| s == pack.as_str()) {
                warnings.push(format!(
                    "index_not_updated: pack {slug} is committed but the index could not read it ({msg}); \
                     run `scan {pack}`"
                ));
            }
        }
        Err(e) => warnings.push(format!(
            "index_not_updated: pack {pack} is committed but the index could not be synced ({e}); \
             run `scan {pack}`"
        )),
    }

    Ok(PackAddResult {
        pack: req.pack.to_string(),
        release: req.version.to_string(),
        files: manifest.entries.len(),
        assets: ledger.entries.len(),
        ignored: scanned.ignored,
        unindexable: scanned.unindexable.len(),
        unreadable: 0,
        warnings,
    })
}

/// Flags of `pack add <pack> --from-manifest FILE --format F --version V ...` (§9, §18.3).
/// Owner: WP-32 (contract v4 moves `ingest.rs` to WP-32).
#[derive(Debug)]
pub struct PackAddListedRequest {
    pub pack: PackId,
    pub version: ReleaseVersion,
    pub title: Option<String>,
    pub publisher: Option<String>,
    pub license: Option<String>,
    pub rules: Option<String>,
    /// Record `sha256` in `pack.yaml` `hashes` (`--sha256`): later folder updates then also compute
    /// SHA-256. The release's own `hashes` are always what the listing carries.
    pub sha256: bool,
    pub ignore: Vec<String>,
    /// The listing file as given (for messages only; never stored in the catalog).
    pub listing: PathBuf,
    /// `update::stage::read_listing` output.
    pub files: Vec<crate::update::stage::ListedFile>,
    /// From `--refs-from` (`update::stage::borrow_refs`) merged with `cache.sqlite3`.
    pub refs: crate::update::stage::RefsTable,
    pub allow_missing_refs: bool,
}

/// First ingest of a pack from a listing (§9 `pack add --from-manifest`, §18.3): as
/// [`pack_add_with`] except that nothing is scanned or read from a pack folder and no root is
/// written. The manifest comes from `update::stage::manifest_from_listing` (`source: import`,
/// seq 1, `subpack::first_release`); grouping takes references from `req.refs` only; a
/// reference-bearing file without references refuses (`Denied`, exit 5) unless
/// `allow_missing_refs`, and is then listed in the warnings as `refs_missing`.
pub fn pack_add_listed_with(
    cfg: &Config,
    req: &PackAddListedRequest,
    clock: &dyn Clock,
    minter: &mut IdMinter,
) -> Result<PackAddResult, CatalogError> {
    crate::packs::refuse_removed(cfg, &req.pack)?;
    use crate::update::stage::{
        manifest_from_listing, missing_refs, refs_from_cache, store_refs_in_cache,
    };
    let catalog = cfg.catalog()?.to_path_buf();
    let rules_packs = RulePacks::embedded();
    if let Some(r) = &req.rules {
        if rules_packs.get(r).is_none() {
            return Err(CatalogError::Invalid(format!(
                "unknown rule pack {r:?} (built in: default, kaykit)"
            )));
        }
    }
    // I5, before anything is created or written. No pack folder is involved.
    refuse_catalog_in_roots(&catalog, None, &cfg.roots)?;
    refuse_local_in_catalog(
        &catalog,
        &[
            ("index", cfg.index.clone()),
            ("index cache", cfg.cache.clone()),
            ("roots file", cfg.roots.clone()),
        ],
    )?;
    fs::create_dir_all(&catalog)?;
    cfg.ensure_dirs()?;

    let lock = CatalogLock::acquire_default(&catalog).map_err(map_core)?;
    let pack_dir = build::packs_dir(&catalog).join(req.pack.as_str());
    let pending = match pack_state(&pack_dir)? {
        PackState::Fresh => Vec::new(),
        PackState::Committed => {
            return Err(CatalogError::Denied(format!(
                "pack {pack} is already added to this catalog; for a new release use \
                 `pack update {pack}`",
                pack = req.pack
            )));
        }
        PackState::Pending(p) => p,
    };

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
    let flags = PackAddRequest {
        pack: req.pack.clone(),
        from: PathBuf::new(),
        version: req.version.clone(),
        title: req.title.clone(),
        publisher: req.publisher.clone(),
        license: req.license.clone(),
        rules: req.rules.clone(),
        sha256: req.sha256,
        ignore: req.ignore.clone(),
    };
    let yaml_changed = merge_flags(&mut py, &flags)?;
    let rules = rules_packs
        .resolve(py.rules.as_deref().unwrap_or("default"))
        .map_err(map_core)?;

    // The manifest comes from the listing: ignores, RelPath validation, key collisions.
    let (mut manifest, skips) = manifest_from_listing(&req.pack, &req.version, 1, &req.files, &py)?;
    let identity = asset_core::subpack::first_release(&manifest.entries);
    identity.apply_to(&mut manifest.header);

    // References: what the caller borrowed, then `cache.sqlite3`.
    let mut refs = req.refs.clone();
    if !missing_refs(&manifest.entries, &refs).is_empty() {
        refs.merge_missing(refs_from_cache(cfg, &manifest.entries)?);
    }
    let missing: Vec<RelPath> = missing_refs(&manifest.entries, &refs)
        .into_iter()
        .cloned()
        .collect();
    if !missing.is_empty() && !req.allow_missing_refs {
        let list: Vec<String> = missing
            .iter()
            .take(WARN_CAP)
            .map(ToString::to_string)
            .collect();
        return Err(CatalogError::Denied(format!(
            "{} reference-bearing file(s) have no references (a listing has no bytes), so the \
             grouping would differ from the one the files give: {}{}; pass --refs-from DIR with a \
             folder that holds the same bytes, or --allow-missing-refs to add anyway",
            missing.len(),
            list.join(", "),
            if missing.len() > WARN_CAP {
                ", ..."
            } else {
                ""
            }
        )));
    }

    let files = group::group_files_from_manifest(&manifest);
    let subpacks = group::subpack_lookup(&manifest);
    let groups = group::group_with_refs(&files, &subpacks, &rules, &mut |f: &GroupFile| {
        Ok(manifest
            .get(&f.path)
            .and_then(|e| refs.get_entry(e))
            .cloned()
            .unwrap_or_default())
    });

    // Resume of an interrupted first add: the pending manifest is kept only when the listing
    // still produces the same release; its bytes (and `created`) are then reused.
    let mut resume_bytes: Option<Vec<u8>> = None;
    if !pending.is_empty() {
        let mismatch = |why: String| {
            CatalogError::Denied(format!(
                "pack {pack} has a pending manifest from an interrupted `pack add` (no release is \
                 committed) and {why}. Use the same listing and flags, or remove \
                 packs/{pack}/releases from the catalog and add again",
                pack = req.pack
            ))
        };
        let [(v, seq, path)] = pending.as_slice() else {
            return Err(mismatch(format!(
                "there are {} pending manifests instead of one",
                pending.len()
            )));
        };
        if *seq != 1 || *v != req.version {
            return Err(mismatch(format!(
                "it is for release {v} (seq {seq}), not {} (seq 1)",
                req.version
            )));
        }
        let old = Manifest::read(path).map_err(map_data)?;
        if !same_manifest_ignoring_created(&old, &manifest) {
            return Err(mismatch("the listing no longer matches it".to_owned()));
        }
        resume_bytes = Some(fs::read(path)?);
    }

    // The cache must hold the references before the index is built from the catalog.
    store_refs_in_cache(cfg, &manifest.entries, &refs)?;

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

    for (name, body) in [
        (".gitignore", CATALOG_GITIGNORE),
        (".gitattributes", CATALOG_GITATTRIBUTES),
    ] {
        let f = catalog.join(name);
        if !f.exists() {
            atomic_write(&f, body.as_bytes()).map_err(map_core)?;
        }
    }
    if !existed {
        py.create(&yaml_path).map_err(map_core)?;
    } else if yaml_changed {
        PackYaml::update(&yaml_path, |p| {
            let _ = merge_flags(p, &flags);
        })
        .map_err(map_core)?;
    }
    let bytes = match resume_bytes {
        Some(b) => b,
        None => manifest.to_bytes(clock).map_err(map_core)?,
    };
    commit_release(&pack_dir, &bytes, None, &ledger, &lock).map_err(map_core)?;
    drop(lock);

    // Committed. No root is written: a listing has no folder (§18.3).
    let mut warnings: Vec<String> = Vec::new();
    let unindexable: Vec<String> = skips
        .unindexable
        .iter()
        .map(|s| format!("{} ({})", s.path, s.reason))
        .collect();
    capped(&mut warnings, "unindexable", &unindexable);
    if skips.key_collision > 0 {
        warnings.push(format!("key_collision: {}", skips.key_collision));
    }
    if groups.report.format_collision > 0 {
        warnings.push(format!(
            "format_collision: {}",
            groups.report.format_collision
        ));
    }
    if !missing.is_empty() {
        let listed: Vec<String> = missing.iter().map(ToString::to_string).collect();
        warnings.push(format!(
            "refs_missing: {} reference-bearing file(s) have no references; grouping may differ",
            missing.len()
        ));
        capped(&mut warnings, "refs_missing", &listed);
    }
    let pack = &req.pack;
    let sync_roots = Roots::load(&cfg.roots).ok();
    let opts = sync::SyncOptions {
        roots: sync_roots,
        ..Default::default()
    };
    match sync::sync_with(&catalog, &cfg.index, &opts) {
        Ok(rep) => {
            warnings.extend(rep.warnings.iter().map(|w| format!("index: {w}")));
            if let Some((slug, msg)) = rep.errors.iter().find(|(s, _)| s == pack.as_str()) {
                warnings.push(format!(
                    "index_not_updated: pack {slug} is committed but the index could not read it ({msg}); \
                     run `scan {pack}`"
                ));
            }
        }
        Err(e) => warnings.push(format!(
            "index_not_updated: pack {pack} is committed but the index could not be synced ({e}); \
             run `scan {pack}`"
        )),
    }

    Ok(PackAddResult {
        pack: req.pack.to_string(),
        release: req.version.to_string(),
        files: manifest.entries.len(),
        assets: ledger.entries.len(),
        ignored: skips.ignored,
        unindexable: skips.unindexable.len(),
        unreadable: 0,
        warnings,
    })
}

/// [`pack_add_listed_with`] with the clock and minter from the environment.
pub fn pack_add_listed(
    cfg: &Config,
    req: &PackAddListedRequest,
) -> Result<PackAddResult, CatalogError> {
    let clock = clock_from_env();
    let mut minter = minter_from_env()?;
    pack_add_listed_with(cfg, req, clock.as_ref(), &mut minter)
}

// ------------------------------------------------------------------ app entry points (WP-68)

/// The refusals [`pack_add_resumable`] makes before it hashes anything, as one call for the
/// desktop app's preflight (WP-68): `from` must be a folder; the catalog must not be inside it or
/// inside any root in `roots.toml` (I5); machine-local data must not be inside the catalog; the
/// folder must not be inside the catalog. Returns the canonical folder. Writes nothing.
pub fn check_add_folder(cfg: &Config, from: &Path) -> Result<PathBuf, CatalogError> {
    let catalog = cfg.catalog()?.to_path_buf();
    let from = canonical_dir(from, "--from")?;
    refuse_catalog_in_roots(&catalog, Some(&from), &cfg.roots)?;
    refuse_local_in_catalog(&catalog, &crate::update::stage::local_paths(cfg))?;
    if from.starts_with(canonical_lenient(&catalog)?) {
        return Err(CatalogError::Denied(format!(
            "the pack folder {} is inside the catalog",
            from.display()
        )));
    }
    Ok(from)
}

/// The refusals a new catalog folder gets before anything is written into it (WP-68): it must not
/// be inside any root in `roots.toml` (I5), and machine-local data (index, cache, roots file,
/// staging, hash cache, projects registry) must not be inside it. `catalog` need not exist yet.
pub fn check_new_catalog(cfg: &Config, catalog: &Path) -> Result<(), CatalogError> {
    refuse_catalog_in_roots(catalog, None, &cfg.roots)?;
    let mut local = crate::update::stage::local_paths(cfg);
    local.push(("index", cfg.index.clone()));
    local.push(("roots file", cfg.roots.clone()));
    refuse_local_in_catalog(catalog, &local)
}

/// Lay out a new catalog the way the first `pack add` does (WP-68): create the folder and
/// `packs/`, and write `.gitignore` and `.gitattributes` when absent. Existing files are kept.
/// Returns the names created. Callers check the location first ([`check_new_catalog`]).
pub fn init_catalog_layout(catalog: &Path) -> Result<Vec<String>, CatalogError> {
    let mut made = Vec::new();
    if !catalog.is_dir() {
        fs::create_dir_all(catalog)?;
    }
    let packs = build::packs_dir(catalog);
    if !packs.is_dir() {
        fs::create_dir_all(&packs)?;
        made.push("packs/".to_owned());
    }
    for (name, body) in [
        (".gitignore", CATALOG_GITIGNORE),
        (".gitattributes", CATALOG_GITATTRIBUTES),
    ] {
        let f = catalog.join(name);
        if !f.exists() {
            atomic_write(&f, body.as_bytes()).map_err(map_core)?;
            made.push(name.to_owned());
        }
    }
    Ok(made)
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

/// Check a sample of `manifest`'s files in `root` by size and hash ([`locate_sample`]); `Denied`
/// naming what differs. Returns the sample size. Used by `pack locate` and by `--relink`.
pub(crate) fn verify_root_sample(
    pack: &PackId,
    root: &Path,
    manifest: &Manifest,
) -> Result<usize, CatalogError> {
    let release = &manifest.header.version;
    let roots = Roots::from_map([(pack.clone(), root.to_path_buf())]);
    let sample = locate_sample(manifest);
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
                Ok(_) => match (e.blake3, e.sha256) {
                    (Some(want), _) => match hash_file(&r.path) {
                        Ok(Some(got)) if got != want => {
                            Some(format!("{rel}: content differs from the catalog's hash"))
                        }
                        Err(err) => Some(format!("{rel}: {err}")),
                        _ => None,
                    },
                    // A release imported from a SHA-256-only listing has no BLAKE3 (§18.3).
                    (None, Some(want)) => match scan::hash_path(&r.path, rel, true, false) {
                        Ok(h) if h.sha256 != Some(want) => {
                            Some(format!("{rel}: content differs from the catalog's hash"))
                        }
                        Err(err) => Some(format!("{rel}: {err}")),
                        _ => None,
                    },
                    (None, None) => None,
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
    Ok(sample.len())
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
        .map_err(map_data)?
        .ok_or_else(|| {
            CatalogError::NotFound(format!(
                "pack {pack} has no committed release in the catalog"
            ))
        })?;
    let manifest = Manifest::read(&manifest_path(&pack_dir, &release)).map_err(map_data)?;
    let root = canonical_dir(dir, "folder")?;
    cfg.ensure_dirs()?;
    refuse_catalog_in_roots(&catalog, Some(&root), &cfg.roots)?;
    // Like `pack add`: a pack folder inside the catalog is refused (I5).
    if root.starts_with(canonical_lenient(&catalog)?) {
        return Err(CatalogError::Denied(format!(
            "the folder {} is inside the catalog: a pack folder never lives there",
            root.display()
        )));
    }

    let sampled = verify_root_sample(pack, &root, &manifest)?;
    let shown = paths::display_path(&root);
    paths::set_root(&cfg.roots, pack, Path::new(&shown)).map_err(map_core)?;
    let opts = sync::SyncOptions {
        roots: Roots::load(&cfg.roots).ok(),
        ..Default::default()
    };
    let rep = sync::sync_with(&catalog, &cfg.index, &opts).map_err(map_data)?;
    crate::reader::log_index_report(&[], &rep.warnings);
    if let Some((slug, msg)) = rep.errors.first() {
        return Err(CatalogError::Core(CoreError::Other(format!(
            "index could not read pack {slug}: {msg}"
        ))));
    }
    Ok(PackLocateResult {
        pack: pack.to_string(),
        root: shown,
        verified: sampled,
    })
}

/// The committed manifest of `pack` (`NotFound` when the pack has no committed release).
fn committed_manifest(catalog: &Path, pack: &PackId) -> Result<Manifest, CatalogError> {
    let pack_dir = build::packs_dir(catalog).join(pack.as_str());
    let (release, _seq) = committed_release(&pack_dir.join(build::LEDGER_NAME))
        .map_err(map_data)?
        .ok_or_else(|| CatalogError::NotFound(format!("no pack {pack} in the catalog")))?;
    Manifest::read(&manifest_path(&pack_dir, &release)).map_err(map_data)
}

/// A pack ID from user input; a malformed one is `Invalid`.
fn pack_arg(pack: &str) -> Result<PackId, CatalogError> {
    pack.trim()
        .parse()
        .map_err(|_| CatalogError::Invalid(format!("pack ID {:?} is not valid", pack.trim())))
}

/// `^[A-Za-z0-9][A-Za-z0-9.+-]{0,63}$` or `^LicenseRef-[A-Za-z0-9.-]{1,64}$` (§19.24.3).
pub fn valid_license_id(id: &str) -> bool {
    if let Some(rest) = id.strip_prefix("LicenseRef-") {
        if (1..=64).contains(&rest.len())
            && rest
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
        {
            return true;
        }
    }
    let b = id.as_bytes();
    !b.is_empty()
        && b.len() <= 64
        && b[0].is_ascii_alphanumeric()
        && b[1..]
            .iter()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'+' | b'-'))
}

fn commit_name(c: CommitToRepo) -> &'static str {
    match c {
        CommitToRepo::Allowed => "allowed",
        CommitToRepo::Forbidden => "forbidden",
    }
}

fn license_info(l: &License) -> crate::dto::LicenseInfo {
    crate::dto::LicenseInfo {
        id: l.id.clone(),
        file: l.file.clone(),
        commit_to_repo: commit_name(l.commit_to_repo).to_owned(),
        detected: l.detected.clone(),
    }
}

/// Versions of this machine's staged updates of `pack` (a staging folder with a report), sorted.
fn staged_versions(cfg: &Config, pack: &PackId) -> Vec<String> {
    let dir = crate::update::stage::staging_root(cfg).join(pack.as_str());
    let Ok(rd) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut v: Vec<String> = rd
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_str()?.to_owned();
            name.parse::<ReleaseVersion>().ok()?;
            e.path()
                .join(crate::update::stage::STAGED_REPORT)
                .is_file()
                .then_some(name)
        })
        .collect();
    v.sort();
    v
}

/// `pack license <PACK>` without `--set` / `--clear`, and the app's `get_pack_license`
/// (contract v5 §19.24.3): the licence recorded in `pack.yaml` and, when this machine has the
/// pack's folder, what [`crate::license::detect`] finds there. Reads only.
pub fn license_report(
    cfg: &Config,
    pack: &str,
) -> Result<crate::dto::PackLicenseReport, CatalogError> {
    let catalog = cfg.catalog()?.to_path_buf();
    let pack = pack_arg(pack)?;
    committed_manifest(&catalog, &pack)?;
    let py = PackYaml::load(&PackYaml::path_in(&catalog, &pack)).map_err(map_data)?;
    let roots = Roots::load(&cfg.roots).map_err(map_data)?;
    let detection = roots
        .root(&pack)
        .ok()
        .filter(|r| r.is_dir())
        .map(crate::license::detect);
    Ok(crate::dto::PackLicenseReport {
        pack: pack.to_string(),
        current: py.license.as_ref().map(license_info),
        detection,
        own: py.own,
    })
}

/// Set, change or clear the licence of a pack (contract v5 §19.24.3): validates the id and the
/// file, writes `pack.yaml` through the structured writer under the catalog lock, then syncs the
/// index (a failure is a warning). Never runs git.
///
/// Errors: a malformed pack ID, licence id, `commitToRepo` value, or a file that is not in the
/// current manifest is `Invalid`; an unknown pack is `NotFound`; a held catalog lock is `Denied`.
pub fn set_license(
    cfg: &Config,
    req: &SetLicenseRequest,
) -> Result<SetLicenseResult, CatalogError> {
    set_license_with(cfg, req, None)
}

/// [`set_license`] recording, with a new licence, the date detection found it (§19.27.3). A
/// licence the developer sets (`detected: None`) never carries the marker.
pub(crate) fn set_license_with(
    cfg: &Config,
    req: &SetLicenseRequest,
    detected: Option<String>,
) -> Result<SetLicenseResult, CatalogError> {
    set_license_synced(cfg, req, detected, true)
}

/// [`set_license_with`]; `sync: false` leaves the index sync to the caller (a batch of licence
/// records syncs once at its end, `license::detect_all`).
pub(crate) fn set_license_synced(
    cfg: &Config,
    req: &SetLicenseRequest,
    detected: Option<String>,
    sync: bool,
) -> Result<SetLicenseResult, CatalogError> {
    let catalog = cfg.catalog()?.to_path_buf();
    let pack = pack_arg(&req.pack)?;
    crate::packs::refuse_removed(cfg, &pack)?;
    // What the request asks for, checked for form before the lock: (id, file, commit_to_repo or
    // keep). The file is checked against the manifest under the lock (FE-7 L9).
    let wanted = match &req.license {
        None => None,
        Some(spec) => {
            let id = spec.id.trim();
            if !valid_license_id(id) {
                return Err(CatalogError::Invalid(format!(
                    "licence id {:?}: use an SPDX id such as CC0-1.0 or LicenseRef-<name>",
                    id.chars().take(80).collect::<String>()
                )));
            }
            let file = match spec
                .file
                .as_deref()
                .map(str::trim)
                .filter(|f| !f.is_empty())
            {
                None => None,
                Some(f) => {
                    let rel = RelPath::parse(f).map_err(|_| {
                        CatalogError::Invalid(format!(
                            "licence file {:?} is not a pack-relative path",
                            f.chars().take(200).collect::<String>()
                        ))
                    })?;
                    Some(rel)
                }
            };
            let commit = match spec.commit_to_repo.as_deref().map(str::trim) {
                None => None,
                Some("allowed") => Some(CommitToRepo::Allowed),
                Some("forbidden") => Some(CommitToRepo::Forbidden),
                Some(other) => {
                    return Err(CatalogError::Invalid(format!(
                        "commitToRepo {:?}: use allowed or forbidden",
                        other.chars().take(32).collect::<String>()
                    )))
                }
            };
            Some((id.to_owned(), file, commit))
        }
    };
    let yaml_path = PackYaml::path_in(&catalog, &pack);
    let lock = CatalogLock::acquire_default(&catalog).map_err(map_core)?;
    // The manifest is read under the lock, so a pack update that commits a new release while
    // this call waits is the release the file is checked against (FE-7 L9).
    let manifest = committed_manifest(&catalog, &pack)?;
    let wanted = match wanted {
        None => None,
        Some((id, file, commit)) => {
            let file = match file {
                None => None,
                Some(rel) => {
                    let key = rel.key();
                    let entry = manifest
                        .entries
                        .iter()
                        .find(|e| e.path.key() == key)
                        .ok_or_else(|| {
                            CatalogError::Invalid(format!(
                                "licence file {rel} is not a file of the pack's current release"
                            ))
                        })?;
                    Some(entry.path.to_string())
                }
            };
            Some((id, file, commit))
        }
    };
    drop(manifest);
    let before_yaml = PackYaml::load(&yaml_path).map_err(map_data)?;
    let before = before_yaml.license.clone();
    let after: Option<License> = wanted.map(|(id, file, commit)| License {
        id,
        file,
        commit_to_repo: commit
            .or(before.as_ref().map(|l| l.commit_to_repo))
            .unwrap_or(CommitToRepo::Forbidden),
        detected,
        // Unknown keys of the licence block survive the change.
        extra: before.as_ref().map(|l| l.extra.clone()).unwrap_or_default(),
    });
    let changed = before != after;
    if changed {
        let new = after.clone();
        PackYaml::update(&yaml_path, move |p| p.license = new).map_err(map_core)?;
    }
    drop(lock);

    let mut warnings = Vec::new();
    if changed && sync {
        let roots = Roots::load(&cfg.roots).unwrap_or_else(|_| Roots::from_map([]));
        if let Err(e) = crate::reader::sync_index(&catalog, cfg, roots) {
            warnings.push(format!(
                "the index sync after the licence change failed: {e}"
            ));
        }
    }
    if changed {
        warnings.push(format!(
            "the catalog has an uncommitted change (packs/{pack}/pack.yaml); commit it with git"
        ));
    }
    let staged = staged_versions(cfg, &pack);
    if changed && !staged.is_empty() {
        warnings.push(format!(
            "staged update(s) {} of pack {pack} were staged with the old pack.yaml; stage again before applying",
            staged.join(", ")
        ));
    }
    Ok(SetLicenseResult {
        pack: pack.to_string(),
        before: before.as_ref().map(license_info),
        after: after.as_ref().map(license_info),
        changed,
        staged_updates: staged,
        warnings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use asset_core::group::group_with_refs;

    /// M2: a `refs_of` that fails for one .gltf counts a read error, and that refuses the commit
    /// (exit 5, `Denied`), while a deterministic rejection (a malformed .gltf) does not.
    #[test]
    fn read_error_refuses_but_rejected_refs_do_not() {
        use asset_core::manifest::{Manifest, ManifestEntry};
        let entries: Vec<ManifestEntry> = ["A/one.gltf", "A/two.gltf"]
            .iter()
            .map(|p| ManifestEntry {
                path: p.parse().unwrap(),
                size: 10,
                blake3: Some(BlobHash::of(p.as_bytes())),
                sha256: None,
                kind: asset_core::manifest::kind_key(&p.parse().unwrap()),
            })
            .collect();
        let manifest = {
            let mut m = Manifest::parse(
                "{\"$manifest\":1,\"pack\":\"tpack\",\"version\":\"1\",\"seq\":1,\"hashes\":[\"blake3\"],\"files\":0,\"bytes\":0,\"ignored\":0,\"source\":\"scan\",\"created\":\"\",\"subpacks\":{}}\n",
                "t",
            )
            .unwrap();
            m.entries = entries;
            m
        };
        let files = group::group_files_from_manifest(&manifest);
        let subpacks = group::subpack_lookup(&manifest);
        let rules = RulePacks::embedded();
        let rules = rules.resolve("default").unwrap();
        let groups = group_with_refs(&files, &subpacks, &rules, &mut |f: &GroupFile| {
            if f.path.as_str().ends_with("one.gltf") {
                Err(io::Error::other("simulated transient read error"))
            } else {
                Ok(refs::extract(&f.path, b"{ not json"))
            }
        });
        assert_eq!(groups.report.read_errors, 1);
        assert!(
            !groups.report.refs_rejected.is_empty(),
            "malformed gltf is a rejection"
        );
        let err = refuse_incomplete_grouping(&groups.report, &["A/one.gltf (simulated)".into()])
            .unwrap_err();
        assert!(matches!(err, CatalogError::Denied(_)), "{err}");
        assert!(err.to_string().contains("one.gltf"));
        let mut only_rejected = groups.report.clone();
        only_rejected.read_errors = 0;
        refuse_incomplete_grouping(&only_rejected, &[]).unwrap();
    }
}
