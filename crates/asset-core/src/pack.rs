//! `pack.yaml`. Owner: WP-12. Contract: implementation-plan §4.2.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::CoreError;
use crate::scan::ScanOptions;
use crate::types::{PackId, SubpackId};
use crate::yamlio::{self, Changed};

type Extra = BTreeMap<String, Value>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CommitToRepo {
    Allowed,
    #[default]
    Forbidden,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct License {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(default)]
    pub commit_to_repo: CommitToRepo,
    /// Date (`YYYY-MM-DD`) the licence was recorded from the pack's own licence file by
    /// detection (contract v5 §19.27.3). Absent for a licence the developer set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detected: Option<String>,
    #[serde(flatten)]
    pub extra: Extra,
}

/// `pack.yaml` `status` (contract v5 §19.27.1). Absent means active.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PackStatus {
    /// Hidden from viewing and indexing; nothing of the pack is deleted.
    Removed,
}

/// Authored labels for a sub-pack, keyed by its minted slug.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubpackLabel {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alias: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(flatten)]
    pub extra: Extra,
}

fn default_version() -> u32 {
    yamlio::FORMAT_VERSION
}

fn default_hashes() -> Vec<String> {
    vec!["blake3".to_owned()]
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackYaml {
    #[serde(default = "default_version")]
    pub assetarium: u32,
    pub pack: PackId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub publisher: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub homepage: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<License>,
    /// Rule pack name (`rules/<name>.yaml`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rules: Option<String>,
    /// `blake3` always; `sha256` opt-in.
    #[serde(default = "default_hashes")]
    pub hashes: Vec<String>,
    /// Globs on the `RelPath`, added to the built-in ignores.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ignore: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub subpacks: BTreeMap<SubpackId, SubpackLabel>,
    /// The developer made this pack: it needs no licence (contract v5 §19.27.2).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub own: bool,
    /// `removed` when the developer removed the pack (contract v5 §19.27.1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<PackStatus>,
    /// Date (`YYYY-MM-DD`) of the removal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removed: Option<String>,
    /// Unknown top-level keys survive every rewrite.
    #[serde(flatten)]
    pub extra: Extra,
}

impl PackYaml {
    pub fn new(pack: PackId) -> Self {
        Self {
            assetarium: default_version(),
            pack,
            title: None,
            publisher: None,
            homepage: None,
            license: None,
            rules: None,
            hashes: default_hashes(),
            ignore: Vec::new(),
            subpacks: BTreeMap::new(),
            own: false,
            status: None,
            removed: None,
            extra: Extra::new(),
        }
    }

    /// The developer removed the pack (contract v5 §19.27.1).
    pub fn is_removed(&self) -> bool {
        self.status == Some(PackStatus::Removed)
    }

    /// `<catalog>/packs/<pack>/pack.yaml`
    pub fn path_in(catalog: &Path, pack: &PackId) -> PathBuf {
        catalog.join("packs").join(pack.as_str()).join("pack.yaml")
    }

    fn validate(&self, path: &Path) -> Result<(), CoreError> {
        let bad = |msg: String| CoreError::Yaml {
            file: path.display().to_string(),
            msg,
        };
        if !self.hashes.iter().any(|h| h == "blake3") {
            return Err(bad("`hashes` must include blake3".to_owned()));
        }
        if let Some(h) = self
            .hashes
            .iter()
            .find(|h| !matches!(h.as_str(), "blake3" | "sha256"))
        {
            return Err(bad(format!("unknown hash algorithm {h:?}")));
        }
        Ok(())
    }

    pub fn load(path: &Path) -> Result<Self, CoreError> {
        let p: Self = yamlio::load_yaml(path)?;
        p.validate(path)?;
        Ok(p)
    }

    /// Create the file; it must not exist (`GuardError::FileChanged` otherwise). Creates the folder.
    pub fn create(&self, path: &Path) -> Result<(), CoreError> {
        self.validate(path)?;
        if let Some(dir) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir)?;
        }
        yamlio::create_yaml(path, self)
    }

    /// Edit through the structured writer (§4.9). The caller holds the catalog lock.
    pub fn update(path: &Path, f: impl FnOnce(&mut PackYaml)) -> Result<Changed, CoreError> {
        yamlio::update_yaml::<PackYaml>(path, f)
    }

    pub fn wants_sha256(&self) -> bool {
        self.hashes.iter().any(|h| h == "sha256")
    }

    /// Scanner options for this pack.
    pub fn scan_options(&self) -> ScanOptions {
        ScanOptions {
            sha256: self.wants_sha256(),
            ignore: self.ignore.clone(),
        }
    }
}
