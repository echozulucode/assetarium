//! Sub-pack identity across releases (content and structure signals). Owner: WP-31.
//! Contract: implementation-plan §5.4, as amended by §18 (contract v4).
//!
//! A sub-pack slug is minted once from a folder name, at the first release that has the folder,
//! and inherited by later releases through overlap, never through the name (plan §3 rule 1).
//! Everything here is pure: no I/O except [`slugs_in_use`], which reads manifest headers.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use crate::error::CoreError;
use crate::ledger::reconcile::HashAlgo;
use crate::ledger::Ledger;
use crate::manifest::{Manifest, ManifestEntry, ManifestHeader};
use crate::types::SubpackId;

/// The pack root's pseudo-folder in manifest header maps (`""` -> `_root`).
pub const ROOT_FOLDER: &str = "";

/// Inherit when blob-set Jaccard >= 9/10 (§5.4 step 1). Compared in integers:
/// `intersection * 10 >= union * 9`, so no float rounding decides a slug.
pub const BLOB_THRESHOLD: (usize, usize) = (9, 10);

/// Inherit when key-set Jaccard >= 9/10 (§5.4 step 2), compared the same way.
pub const KEY_THRESHOLD: (usize, usize) = (9, 10);

/// One Jaccard score kept as an exact fraction; `value()` is for display only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Score {
    pub intersection: usize,
    pub union: usize,
}

impl Score {
    /// `intersection / union`; 0.0 when both sets are empty.
    pub fn value(&self) -> f64 {
        if self.union == 0 {
            0.0
        } else {
            self.intersection as f64 / self.union as f64
        }
    }
    /// `intersection * den >= union * num` for `threshold = (num, den)`; never true for 0/0.
    pub fn at_least(&self, threshold: (usize, usize)) -> bool {
        let (num, den) = threshold;
        self.union > 0
            && self.intersection as u128 * den as u128 >= self.union as u128 * num as u128
    }
    /// Exact comparison of two fractions (cross-multiplied), for ordering candidates; 0/0 is 0.
    pub fn cmp_exact(&self, other: &Score) -> std::cmp::Ordering {
        let l = self.intersection as u128 * other.union.max(1) as u128;
        let r = other.intersection as u128 * self.union.max(1) as u128;
        l.cmp(&r)
    }
}

/// Why a folder got its slug. Written into the manifest header `subpack_signals`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SubpackSignal {
    /// Files at the pack root: always `_root`. Not written to `subpack_signals`.
    Root,
    /// Inherited by blob-set Jaccard (content signal).
    Blob(Score),
    /// Inherited by `key(below_top)`-set Jaccard (structure signal), after the content signal failed.
    Keys(Score),
    /// Minted from the folder name (first release, or no previous sub-pack reached a threshold).
    New,
}

impl SubpackSignal {
    /// Header text: `blob:0.975`, `keys:0.940` (Rust `{:.3}` of the exact fraction),
    /// `new`; `None` for [`SubpackSignal::Root`].
    pub fn header_text(&self) -> Option<String> {
        match self {
            SubpackSignal::Root => None,
            SubpackSignal::Blob(s) => Some(format!("blob:{:.3}", s.value())),
            SubpackSignal::Keys(s) => Some(format!("keys:{:.3}", s.value())),
            SubpackSignal::New => Some("new".to_owned()),
        }
    }
}

/// The decision for one top folder of the new release.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderDecision {
    /// Top folder as spelled on disk; `""` for root files.
    pub folder: String,
    pub slug: SubpackId,
    pub signal: SubpackSignal,
    /// Best previous sub-pack by blob Jaccard, claimed or not (diagnostics; `None` for the root
    /// and when the previous release has no sub-pack folders).
    pub best_blob: Option<(SubpackId, Score)>,
    /// Best previous sub-pack by key Jaccard, computed only when the content signal failed.
    pub best_keys: Option<(SubpackId, Score)>,
}

/// Folder -> slug decisions for one new release, in folder byte order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SubpackIdentity {
    pub decisions: Vec<FolderDecision>,
}

impl SubpackIdentity {
    /// The manifest header `subpacks` map (folder -> slug, `""` -> `_root`).
    pub fn map(&self) -> BTreeMap<String, SubpackId> {
        self.decisions
            .iter()
            .map(|d| (d.folder.clone(), d.slug.clone()))
            .collect()
    }
    /// The manifest header `subpack_signals` map (root omitted).
    pub fn signals(&self) -> BTreeMap<String, String> {
        self.decisions
            .iter()
            .filter_map(|d| d.signal.header_text().map(|t| (d.folder.clone(), t)))
            .collect()
    }
    /// Set `subpacks` and `subpack_signals` of a manifest header being built.
    pub fn apply_to(&self, header: &mut ManifestHeader) {
        header.subpacks = self.map();
        header.subpack_signals = self.signals();
    }
    pub fn get(&self, folder: &str) -> Option<&FolderDecision> {
        self.decisions.iter().find(|d| d.folder == folder)
    }
}

/// Inputs of [`identify`].
pub struct IdentityInput<'a> {
    /// The previous committed release; its header `subpacks` gives the previous folder -> slug map.
    pub prev: &'a Manifest,
    /// Entries of the new release, in path order (ignores already applied).
    pub next: &'a [ManifestEntry],
    /// The hash both releases carry ([`HashAlgo::common`]); blob sets use it.
    pub algo: HashAlgo,
    /// Every slug any release of this pack ever used ([`slugs_in_use`]): a minted slug avoids them.
    pub used: &'a BTreeSet<SubpackId>,
}

/// Assign a slug to every top folder of the new release (§5.4 as amended by §18.4):
///
/// 1. Root files get `_root` (signal `Root`).
/// 2. **Content round.** Folders in descending order of their best blob score (exact fraction),
///    then folder byte order. Each takes the previous sub-pack with the highest blob score that
///    no folder has claimed yet, if that score reaches [`BLOB_THRESHOLD`]; ties go to the lower slug.
/// 3. **Structure round.** Remaining folders, same order but by key score, against the previous
///    sub-packs still unclaimed, with [`KEY_THRESHOLD`].
/// 4. **Mint.** Remaining folders in folder byte order get `slugify(folder)` (at most 60
///    characters, trailing `-` trimmed, empty -> `sub`), suffixed `-2`, `-3`, … while the slug is in
///    `used` or already given in this release, or equals `_root`.
///
/// Only the previous release's sub-packs can be inherited; a slug last seen two releases ago is in
/// `used` and is never re-minted. Errors only on an entry without a hash in `algo` (`Invalid`).
pub fn identify(input: &IdentityInput<'_>) -> Result<SubpackIdentity, CoreError> {
    let _ = input;
    todo!("WP-31")
}

/// The decisions for a first release (no previous manifest): every folder `New`, root `Root`,
/// slugs as [`crate::manifest::default_subpacks`] gives them.
pub fn first_release(entries: &[ManifestEntry]) -> SubpackIdentity {
    let _ = entries;
    todo!("WP-31")
}

/// Every slug used by any manifest header in `<pack_dir>/releases/` (committed or pending) and by
/// any ledger entry, active or tombstoned.
pub fn slugs_in_use(pack_dir: &Path, ledger: &Ledger) -> Result<BTreeSet<SubpackId>, CoreError> {
    let _ = (pack_dir, ledger);
    todo!("WP-31")
}
