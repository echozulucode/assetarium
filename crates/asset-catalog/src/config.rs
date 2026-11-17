//! Machine-local configuration: `config.toml`, default paths under the app data folder, env overrides. Owner: WP-16. Contract: implementation-plan §4.7.
//!
//! Resolution order for the catalog, index and roots paths: command-line flag, then environment
//! (`ASSETARIUM_CATALOG`, `ASSETARIUM_INDEX`, `ASSETARIUM_ROOTS`), then (catalog only) `config.toml`
//! (`assetarium = 1`, `catalog = '…'`), then the default inside the data folder
//! `<data_local_dir>/com.echozed.assetarium/`. `ASSETARIUM_LOG` is a `tracing` filter directive.
//!
//! Nothing is created while resolving. [`Config::ensure_dirs`] creates the folders that hold the
//! index, cache and roots files, which is the "first use" of the data folder.

use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::CatalogError;

/// Application ID: the data folder name (§2.2).
pub const APP_ID: &str = "com.echozed.assetarium";

pub const ENV_CATALOG: &str = "ASSETARIUM_CATALOG";
pub const ENV_INDEX: &str = "ASSETARIUM_INDEX";
pub const ENV_ROOTS: &str = "ASSETARIUM_ROOTS";
pub const ENV_LOG: &str = "ASSETARIUM_LOG";

pub const CONFIG_FILE: &str = "config.toml";
pub const ROOTS_FILE: &str = "roots.toml";
pub const INDEX_FILE: &str = asset_core::index::schema::INDEX_FILE;

/// Values given on the command line (clap also reads the matching env var into these).
#[derive(Clone, Debug, Default)]
pub struct Flags {
    pub catalog: Option<PathBuf>,
    pub index: Option<PathBuf>,
    pub roots: Option<PathBuf>,
}

/// Resolved machine-local paths.
#[derive(Clone, Debug)]
pub struct Config {
    /// `%LOCALAPPDATA%\com.echozed.assetarium\` (or the platform equivalent).
    pub data_dir: PathBuf,
    /// The catalog repository, when one is configured.
    pub catalog: Option<PathBuf>,
    pub index: PathBuf,
    /// `cache.sqlite3`, beside the index.
    pub cache: PathBuf,
    pub roots: PathBuf,
    /// `<data_dir>/logs`.
    pub log_dir: PathBuf,
    /// `ASSETARIUM_LOG`: a `tracing` filter directive such as `debug`.
    pub log_filter: Option<String>,
}

#[derive(Deserialize)]
struct ConfigFile {
    #[serde(default)]
    catalog: Option<String>,
}

fn non_empty(s: Option<String>) -> Option<String> {
    s.filter(|v| !v.trim().is_empty())
}

/// The platform data folder for Assetarium, or `Invalid` when the OS reports none.
pub fn default_data_dir() -> Result<PathBuf, CatalogError> {
    dirs::data_local_dir()
        .map(|d| d.join(APP_ID))
        .ok_or_else(|| CatalogError::Invalid("no local data folder on this system".into()))
}

impl Config {
    /// Resolve from flags, the process environment and `config.toml` in the default data folder.
    pub fn resolve(flags: &Flags) -> Result<Config, CatalogError> {
        let data_dir = default_data_dir()?;
        Self::resolve_with(flags, &data_dir, &|k| std::env::var(k).ok())
    }

    /// [`Config::resolve`] with an explicit data folder and environment lookup (tests).
    pub fn resolve_with(
        flags: &Flags,
        data_dir: &Path,
        env: &dyn Fn(&str) -> Option<String>,
    ) -> Result<Config, CatalogError> {
        let from_env = |k: &str| non_empty(env(k)).map(PathBuf::from);
        let index = flags
            .index
            .clone()
            .or_else(|| from_env(ENV_INDEX))
            .unwrap_or_else(|| data_dir.join(INDEX_FILE));
        let roots = flags
            .roots
            .clone()
            .or_else(|| from_env(ENV_ROOTS))
            .unwrap_or_else(|| data_dir.join(ROOTS_FILE));
        let catalog = match flags.catalog.clone().or_else(|| from_env(ENV_CATALOG)) {
            Some(c) => Some(c),
            None => read_config_catalog(&data_dir.join(CONFIG_FILE))?,
        };
        let cache = asset_core::index::schema::cache_path_for(&index);
        Ok(Config {
            data_dir: data_dir.to_path_buf(),
            catalog,
            index,
            cache,
            roots,
            log_dir: data_dir.join("logs"),
            log_filter: non_empty(env(ENV_LOG)),
        })
    }

    /// The catalog folder, or `Invalid` naming the three ways to set it.
    pub fn catalog(&self) -> Result<&Path, CatalogError> {
        self.catalog.as_deref().ok_or_else(|| {
            CatalogError::Invalid(format!(
                "no catalog configured: pass --catalog DIR, set {ENV_CATALOG}, or put `catalog = '...'` in {}",
                self.data_dir.join(CONFIG_FILE).display()
            ))
        })
    }

    /// Create the folders that hold the index, cache and roots files (first use of the data folder).
    pub fn ensure_dirs(&self) -> Result<(), CatalogError> {
        for p in [&self.index, &self.cache, &self.roots] {
            if let Some(dir) = p.parent().filter(|d| !d.as_os_str().is_empty()) {
                std::fs::create_dir_all(dir)?;
            }
        }
        Ok(())
    }
}

/// `catalog` from `config.toml`; a missing file is no setting. A newer `assetarium` is refused.
fn read_config_catalog(file: &Path) -> Result<Option<PathBuf>, CatalogError> {
    match asset_core::yamlio::load_toml::<ConfigFile>(file) {
        Ok(c) => Ok(non_empty(c.catalog).map(PathBuf::from)),
        Err(asset_core::CoreError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(CatalogError::Core(e)),
    }
}
