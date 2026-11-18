//! Registered game projects (`projects.toml`) and the impact of an update on them. Owner: WP-32.
//! Contract: implementation-plan §4.7, §9 (`projects`), as amended by §18.8 (contract v4).
//!
//! `projects.toml` is machine-local and never committed: it lives beside `roots.toml` (so
//! `--roots` / `ASSETARIUM_ROOTS` move it too). It holds absolute project folders, which only
//! ever appear in machine-local files and in `impact` lines of a staged report. A project's own
//! files are only read here (`assets.lock`), never written.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use asset_core::error::GuardError;
use asset_core::ledger::reconcile::{AssetChange, AssetStatus};
use asset_core::lock::atomic_write;
use asset_core::paths::{self, Roots};
use asset_core::types::PackId;
use asset_core::CoreError;
use serde::{Deserialize, Serialize};

use crate::config::Config;
use crate::project::lock::{LockFile, FILE as LOCK_FILE};
use crate::project::toml::FILE as ASSETS_TOML;
use crate::reader::map_data;
use crate::update::report::{AttentionCode, AttentionItem, ImpactLine};
use crate::CatalogError;

/// Largest `projects.toml` read.
const MAX_PROJECTS_BYTES: u64 = 4 * 1024 * 1024;

pub const PROJECTS_FILE: &str = "projects.toml";
/// `assetarium` value written and the highest one read.
pub const PROJECTS_FORMAT: u32 = 1;

/// `<folder of roots.toml>/projects.toml`.
pub fn projects_path(cfg: &Config) -> PathBuf {
    match cfg.roots.parent().filter(|p| !p.as_os_str().is_empty()) {
        Some(dir) => dir.join(PROJECTS_FILE),
        None => PathBuf::from(PROJECTS_FILE),
    }
}

/// `projects.toml`: `assetarium = 1`, then `[[project]] path = '<absolute folder>'`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectsToml {
    pub assetarium: u32,
    #[serde(default, rename = "project")]
    pub projects: Vec<ProjectEntry>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectEntry {
    /// Canonical absolute folder, de-verbatimized for display (`paths::display_path`).
    pub path: String,
}

impl ProjectsToml {
    /// A missing file is an empty registry; a newer `assetarium` is refused (`NewerFormat`).
    pub fn load(path: &Path) -> Result<ProjectsToml, CatalogError> {
        match std::fs::metadata(path) {
            Ok(m) if m.len() > MAX_PROJECTS_BYTES => {
                return Err(CatalogError::Invalid(format!(
                    "{} is larger than {MAX_PROJECTS_BYTES} bytes",
                    path.display()
                )))
            }
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok(ProjectsToml {
                    assetarium: PROJECTS_FORMAT,
                    projects: Vec::new(),
                })
            }
            Err(e) => return Err(e.into()),
        }
        let mut p: ProjectsToml = match asset_core::yamlio::load_toml(path) {
            Ok(p) => p,
            Err(CoreError::Guard(g @ GuardError::NewerFormat { .. })) => {
                return Err(CatalogError::Core(CoreError::Guard(g)))
            }
            Err(e) => return Err(map_data(e)),
        };
        if p.assetarium > PROJECTS_FORMAT {
            return Err(CatalogError::Core(CoreError::Guard(
                GuardError::NewerFormat {
                    file: PROJECTS_FILE.to_owned(),
                    found: p.assetarium,
                    supported: PROJECTS_FORMAT,
                },
            )));
        }
        p.normalize();
        Ok(p)
    }
    /// Atomic write, entries sorted by path, deduplicated.
    pub fn save(&self, path: &Path) -> Result<(), CatalogError> {
        let mut norm = self.clone();
        norm.normalize();
        let mut text = format!("assetarium = {PROJECTS_FORMAT}\n");
        for p in &norm.projects {
            text.push_str("\n[[project]]\n");
            text.push_str(&format!(
                "path = {}\n",
                toml_edit::Value::from(p.path.as_str())
            ));
        }
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir)?;
        }
        atomic_write(path, text.as_bytes()).map_err(map_data)
    }

    fn normalize(&mut self) {
        self.assetarium = PROJECTS_FORMAT;
        self.projects.sort_by(|a, b| a.path.cmp(&b.path));
        self.projects.dedup_by(|a, b| a.path == b.path);
    }
}

/// `projects list --json` / `projects add --json` / `projects remove --json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectsList {
    pub projects: Vec<ProjectDto>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectDto {
    pub path: String,
    /// The folder exists and has `assets.toml`.
    pub exists: bool,
    /// Assets in its `assets.lock`; `None` when there is no readable lock.
    pub locked: Option<usize>,
}

/// `projects add DIR`: canonicalize; require `assets.toml` in it (else `Invalid`, "run
/// `assetarium-cli init`"); refuse a folder inside the catalog or a pack root (`Denied`); adding
/// a registered project again is not an error.
pub fn add(cfg: &Config, dir: &Path) -> Result<ProjectsList, CatalogError> {
    let canon = dir.canonicalize().map_err(|e| {
        CatalogError::Invalid(format!(
            "project folder {} is not usable: {e}",
            dir.display()
        ))
    })?;
    if !canon.is_dir() {
        return Err(CatalogError::Invalid(format!(
            "{} is not a folder",
            dir.display()
        )));
    }
    if !canon.join(ASSETS_TOML).is_file() {
        return Err(CatalogError::Invalid(format!(
            "no {ASSETS_TOML} in {}; run `assetarium-cli init` in the project first",
            dir.display()
        )));
    }
    if let Some(catalog) = cfg.catalog.as_deref() {
        let cat = crate::ingest::canonical_lenient(catalog)?;
        if canon.starts_with(&cat) {
            return Err(CatalogError::Denied(format!(
                "the project {} is inside the catalog",
                canon.display()
            )));
        }
    }
    let roots = Roots::load(&cfg.roots).map_err(map_data)?;
    for p in roots.packs() {
        if let Some(r) = roots.configured(p).and_then(|c| c.canonicalize().ok()) {
            if canon.starts_with(&r) {
                return Err(CatalogError::Denied(format!(
                    "the project {} is inside the folder of pack {p}",
                    canon.display()
                )));
            }
        }
    }
    let file = projects_path(cfg);
    if let Some(catalog) = cfg.catalog.as_deref() {
        crate::ingest::refuse_local_in_catalog(catalog, &[("projects registry", file.clone())])?;
    }
    let mut reg = ProjectsToml::load(&file)?;
    let shown = paths::display_path(&canon);
    if !reg.projects.iter().any(|p| p.path == shown) {
        reg.projects.push(ProjectEntry { path: shown });
        reg.normalize();
        reg.save(&file)?;
    }
    Ok(to_list(&reg))
}

/// `projects remove DIR`: by canonical path, or by the exact registered text when the folder no
/// longer exists; `NotFound` when not registered.
pub fn remove(cfg: &Config, dir: &Path) -> Result<ProjectsList, CatalogError> {
    let file = projects_path(cfg);
    let mut reg = ProjectsToml::load(&file)?;
    let mut wanted = vec![dir.to_string_lossy().into_owned()];
    if let Ok(c) = dir.canonicalize() {
        wanted.push(paths::display_path(&c));
    }
    let before = reg.projects.len();
    reg.projects.retain(|p| !wanted.contains(&p.path));
    if reg.projects.len() == before {
        return Err(CatalogError::NotFound(format!(
            "{} is not a registered project",
            dir.display()
        )));
    }
    reg.save(&file)?;
    Ok(to_list(&reg))
}

/// `projects list`.
pub fn list(cfg: &Config) -> Result<ProjectsList, CatalogError> {
    Ok(to_list(&ProjectsToml::load(&projects_path(cfg))?))
}

fn to_list(reg: &ProjectsToml) -> ProjectsList {
    ProjectsList {
        projects: reg
            .projects
            .iter()
            .map(|p| {
                let dir = Path::new(&p.path);
                let exists = dir.join(ASSETS_TOML).is_file();
                let locked = match LockFile::read(&dir.join(LOCK_FILE)) {
                    Ok((lock, Some(_))) => Some(lock.assets.len()),
                    _ => None,
                };
                ProjectDto {
                    path: p.path.clone(),
                    exists,
                    locked,
                }
            })
            .collect(),
    }
}

/// Impact (§18.8): for every registered project with a readable `assets.lock`, every locked asset
/// of `pack` whose change is `Moved`, `Changed`, `Revived` or `Tombstoned` gives one line (asset ID
/// order, then project order), with the locked format. A project that is missing or whose lock
/// cannot be read gives a non-blocking `project_unreadable` attention item instead. Never fails.
pub fn impact(
    projects: &ProjectsToml,
    pack: &PackId,
    changes: &[AssetChange],
) -> (Vec<ImpactLine>, Vec<AttentionItem>) {
    let mut attention = Vec::new();
    // Locked assets of this pack per readable project: ID -> locked format.
    let mut locked: Vec<(&str, HashMap<String, String>)> = Vec::new();
    for p in &projects.projects {
        let dir = Path::new(&p.path);
        if !dir.is_dir() {
            attention.push(unreadable(&p.path, "project folder not found"));
            continue;
        }
        match LockFile::read(&dir.join(LOCK_FILE)) {
            // No lock yet: nothing is locked in this project.
            Ok((lock, _)) => {
                let by_id = lock
                    .assets
                    .into_iter()
                    .filter(|a| a.pack == pack.as_str())
                    .map(|a| (a.id, a.format))
                    .collect();
                locked.push((p.path.as_str(), by_id));
            }
            Err(_) => attention.push(unreadable(&p.path, "assets.lock cannot be read")),
        }
    }
    let mut lines = Vec::new();
    let mut ordered: Vec<&AssetChange> = changes
        .iter()
        .filter(|c| {
            matches!(
                c.status,
                AssetStatus::Moved
                    | AssetStatus::Changed
                    | AssetStatus::Revived
                    | AssetStatus::Tombstoned
            )
        })
        .collect();
    ordered.sort_by(|a, b| a.id.cmp(&b.id));
    for c in ordered {
        for (project, by_id) in &locked {
            if let Some(format) = by_id.get(c.id.as_str()) {
                lines.push(ImpactLine {
                    project: (*project).to_owned(),
                    asset: c.id.to_string(),
                    status: c.status,
                    format: format.clone(),
                });
            }
        }
    }
    (lines, attention)
}

fn unreadable(project: &str, why: &str) -> AttentionItem {
    AttentionItem {
        blocking: false,
        code: AttentionCode::ProjectUnreadable,
        subpack: None,
        asset: None,
        reason: format!("registered project cannot be checked for impact: {why}"),
        detail: Some(project.to_owned()),
    }
}
