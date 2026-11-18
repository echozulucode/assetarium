//! Registered game projects (`projects.toml`) and the impact of an update on them. Owner: WP-32.
//! Contract: implementation-plan §4.7, §9 (`projects`), as amended by §18.8 (contract v4).
//!
//! `projects.toml` is machine-local and never committed: it lives beside `roots.toml` (so
//! `--roots` / `ASSETARIUM_ROOTS` move it too). It holds absolute project folders, which only
//! ever appear in machine-local files and in `impact` lines of a staged report. A project's own
//! files are only read here (`assets.lock`), never written.

use std::path::{Path, PathBuf};

use asset_core::ledger::reconcile::AssetChange;
use asset_core::types::PackId;
use serde::{Deserialize, Serialize};

use crate::config::Config;
use crate::update::report::{AttentionItem, ImpactLine};
use crate::CatalogError;

pub const PROJECTS_FILE: &str = "projects.toml";
/// `assetarium` value written and the highest one read.
pub const PROJECTS_FORMAT: u32 = 1;

/// `<folder of roots.toml>/projects.toml`.
pub fn projects_path(cfg: &Config) -> PathBuf {
    let _ = cfg;
    todo!("WP-32")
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
        let _ = path;
        todo!("WP-32")
    }
    /// Atomic write, entries sorted by path, deduplicated.
    pub fn save(&self, path: &Path) -> Result<(), CatalogError> {
        let _ = path;
        todo!("WP-32")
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
    let _ = (cfg, dir);
    todo!("WP-32")
}

/// `projects remove DIR`: by canonical path, or by the exact registered text when the folder no
/// longer exists; `NotFound` when not registered.
pub fn remove(cfg: &Config, dir: &Path) -> Result<ProjectsList, CatalogError> {
    let _ = (cfg, dir);
    todo!("WP-32")
}

/// `projects list`.
pub fn list(cfg: &Config) -> Result<ProjectsList, CatalogError> {
    let _ = cfg;
    todo!("WP-32")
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
    let _ = (projects, pack, changes);
    todo!("WP-32")
}
