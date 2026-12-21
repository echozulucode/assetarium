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
    /// `config.toml` `[search] hidden_formats`, normalized (contract v5 §19.25.6); read with
    /// [`Config::hidden_formats`].
    hidden_formats: Vec<String>,
}

#[derive(Deserialize)]
struct ConfigFile {
    #[serde(default)]
    catalog: Option<String>,
}

/// Formats hidden when `config.toml` has no `[search] hidden_formats` key (contract v5 §19.25.6,
/// §19.25.8 item 3: Unity `.meta` files are hidden too; §19.26.1: so are `.txt` files). They
/// stay assets, in manifests and in the index; a machine that saved the key keeps its list.
pub const DEFAULT_HIDDEN_FORMATS: [&str; 4] = ["meta", "txt", "url", "xml"];

/// At most this many hidden formats are kept (§19.25.6).
pub const MAX_HIDDEN_FORMATS: usize = 64;

/// A valid hidden-format entry: `^[a-z0-9][a-z0-9_-]{0,15}$` after lowercasing.
fn valid_format_id(s: &str) -> bool {
    let b = s.as_bytes();
    !b.is_empty()
        && b.len() <= 16
        && (b[0].is_ascii_lowercase() || b[0].is_ascii_digit())
        && b[1..]
            .iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'_' || *c == b'-')
}

/// Normalize hidden-format entries (contract v5 §19.25.6): trimmed and lowercased; invalid
/// entries and duplicates dropped (the dropped ones are returned for a warning); at most
/// [`MAX_HIDDEN_FORMATS`], in the §19.25.6 order.
pub fn normalize_hidden_formats<S: AsRef<str>>(entries: &[S]) -> (Vec<String>, Vec<String>) {
    let mut out: Vec<String> = Vec::new();
    let mut dropped: Vec<String> = Vec::new();
    for e in entries {
        let v = e.as_ref().trim().to_lowercase();
        if !valid_format_id(&v) {
            dropped.push(e.as_ref().chars().take(32).collect());
        } else if !out.contains(&v) {
            out.push(v);
        }
    }
    asset_core::formats::sort_formats(&mut out);
    if out.len() > MAX_HIDDEN_FORMATS {
        dropped.extend(out.drain(MAX_HIDDEN_FORMATS..));
    }
    (out, dropped)
}

/// `[search] hidden_formats` of a `config.toml`: absent file or key gives the default; `[]` hides
/// nothing; invalid entries are dropped with a warning. A file that cannot be read keeps the
/// default (a warning): this setting never stops a command.
pub fn read_hidden_formats(file: &Path) -> Vec<String> {
    let default = || {
        DEFAULT_HIDDEN_FORMATS
            .iter()
            .map(|s| (*s).to_owned())
            .collect()
    };
    let doc: serde_json::Value = match asset_core::yamlio::load_toml::<serde_json::Value>(file) {
        Ok(d) => d,
        Err(asset_core::CoreError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => {
            return default()
        }
        Err(e) => {
            tracing::warn!("{}: {e}; hidden formats stay the default", file.display());
            return default();
        }
    };
    let Some(list) = doc.get("search").and_then(|s| s.get("hidden_formats")) else {
        return default();
    };
    let Some(items) = list.as_array() else {
        tracing::warn!(
            "{}: [search] hidden_formats is not a list; hidden formats stay the default",
            file.display()
        );
        return default();
    };
    let texts: Vec<String> = items
        .iter()
        .map(|x| x.as_str().map_or_else(String::new, str::to_owned))
        .collect();
    let (out, dropped) = normalize_hidden_formats(&texts);
    if !dropped.is_empty() {
        tracing::warn!(
            "{}: [search] hidden_formats: dropped {} invalid entr(ies)",
            file.display(),
            dropped.len()
        );
    }
    out
}

/// Write `[search] hidden_formats` to `<data_dir>/config.toml` (contract v5 §19.25.6), keeping
/// `catalog` and every other key. Returns the normalized list that was written; invalid entries
/// are dropped.
pub fn write_hidden_formats<S: AsRef<str>>(
    data_dir: &Path,
    formats: &[S],
) -> Result<Vec<String>, CatalogError> {
    let (list, dropped) = normalize_hidden_formats(formats);
    if !dropped.is_empty() {
        tracing::warn!(
            "hidden formats: dropped {} invalid entr(ies)",
            dropped.len()
        );
    }
    std::fs::create_dir_all(data_dir)?;
    let file = data_dir.join(CONFIG_FILE);
    asset_core::yamlio::update_toml(&file, |doc| {
        let mut arr = toml_edit::Array::new();
        for f in &list {
            arr.push(f.as_str());
        }
        if !doc
            .get("search")
            .is_some_and(toml_edit::Item::is_table_like)
        {
            let mut t = toml_edit::Table::new();
            t.set_implicit(false);
            doc.insert("search", toml_edit::Item::Table(t));
        }
        doc["search"]["hidden_formats"] = toml_edit::value(arr);
    })
    .map_err(CatalogError::Core)?;
    Ok(list)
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
        // Windows known folders ignore HOME and XDG_DATA_HOME. The deterministic
        // CLI fixtures already supply both a seeded clock and a private XDG root.
        // Never fall back to the desktop profile for those children.
        #[cfg(windows)]
        if std::env::var_os("ASSETARIUM_TEST_SEED").is_some()
            && std::env::var_os("ASSETARIUM_TEST_CLOCK").is_some()
        {
            let home = std::env::var_os("HOME").map(PathBuf::from);
            let folder = std::env::var_os("XDG_DATA_HOME")
                .map(PathBuf::from)
                .filter(|dir| {
                    dir.is_absolute() && dir.parent() == home.as_deref() && home.is_some()
                })
                .ok_or_else(|| CatalogError::Invalid("missing private test data folder".into()))?;
            return Self::resolve_with(flags, &folder.join(APP_ID), &|k| std::env::var(k).ok());
        }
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
        let hidden_formats = read_hidden_formats(&data_dir.join(CONFIG_FILE));
        Ok(Config {
            data_dir: data_dir.to_path_buf(),
            catalog,
            index,
            cache,
            roots,
            log_dir: data_dir.join("logs"),
            log_filter: non_empty(env(ENV_LOG)),
            hidden_formats,
        })
    }

    /// Formats hidden on this machine (`config.toml` `[search] hidden_formats`, contract v5
    /// §19.25.6), normalized; the default `["meta", "url", "xml"]` when the key is absent
    /// (§19.25.8 item 3).
    pub fn hidden_formats(&self) -> &[String] {
        &self.hidden_formats
    }

    /// The same configuration with another hidden-format list (normalized), for a process that
    /// keeps a `Config` after [`write_hidden_formats`].
    pub fn with_hidden_formats<S: AsRef<str>>(mut self, formats: &[S]) -> Config {
        self.hidden_formats = normalize_hidden_formats(formats).0;
        self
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
