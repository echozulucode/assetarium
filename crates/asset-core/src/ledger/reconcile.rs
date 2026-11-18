//! File matching (four passes) and asset reconcile. Owner: WP-31.
//! Contract: implementation-plan §5.3, §5.5, as amended by §18 (contract v4).
//!
//! WP-32 consumes this module; its public items are frozen by WP-30. Everything is pure and
//! deterministic: no I/O, no clock except the injected one, IDs only from the injected minter.
//!
//! Pipeline (the caller, `asset_catalog::update::stage`, runs it in this order):
//! 1. [`HashAlgo::common`] on the previous and new manifest headers.
//! 2. `subpack::identify` -> the new manifest header's `subpacks` map.
//! 3. `group::group_with_refs` on the new manifest (rules, references).
//! 4. [`reconcile`] -> proposed ledger, file matches, asset changes, per-sub-pack tallies.
//!
//! `pack regroup` runs the same [`reconcile`] with the previous manifest as the new one.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::clock::Clock;
use crate::error::CoreError;
use crate::group::GroupResult;
use crate::id::IdMinter;
use crate::ledger::write::LedgerSnapshot;
use crate::ledger::Ledger;
use crate::manifest::{Manifest, ManifestEntry, ManifestHeader};
use crate::pack::PackYaml;
use crate::relpath::RelPath;
use crate::subpack::SubpackSignal;
use crate::types::{AssetId, Handle, SubpackId};

// ---------------------------------------------------------------------------------------------
// Hash algorithm shared by two releases
// ---------------------------------------------------------------------------------------------

/// The content hash two manifests are compared by (§5.3; §18.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HashAlgo {
    Blake3,
    Sha256,
}

impl HashAlgo {
    /// `blake3` | `sha256`, as written in manifest headers.
    pub fn name(self) -> &'static str {
        match self {
            HashAlgo::Blake3 => "blake3",
            HashAlgo::Sha256 => "sha256",
        }
    }

    /// Algorithms a header declares in `hashes` (unknown names ignored).
    pub fn declared(header: &ManifestHeader) -> Vec<HashAlgo> {
        let mut out = Vec::new();
        for (name, algo) in [("blake3", HashAlgo::Blake3), ("sha256", HashAlgo::Sha256)] {
            if header.hashes.iter().any(|h| h == name) {
                out.push(algo);
            }
        }
        out
    }

    /// BLAKE3 when both headers declare it, else SHA-256 when both do, else
    /// `GuardError::NoCommonHash`. An entry lacking the declared digest is the caller's `Invalid`
    /// ([`HashAlgo::hash_of`] returns `None`).
    pub fn common(prev: &ManifestHeader, next: &ManifestHeader) -> Result<HashAlgo, CoreError> {
        let (a, b) = (Self::declared(prev), Self::declared(next));
        [HashAlgo::Blake3, HashAlgo::Sha256]
            .into_iter()
            .find(|h| a.contains(h) && b.contains(h))
            .ok_or_else(|| crate::error::GuardError::NoCommonHash.into())
    }

    /// The entry's digest in this algorithm, if the entry carries it.
    pub fn hash_of(self, e: &ManifestEntry) -> Option<[u8; 32]> {
        match self {
            HashAlgo::Blake3 => e.blake3.map(|h| h.0),
            HashAlgo::Sha256 => e.sha256.map(|h| h.0),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// File level (§5.3)
// ---------------------------------------------------------------------------------------------

/// Class of one file of the new release.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileClass {
    /// Pass 1, same path.
    Unchanged,
    /// Pass 1, same file key (sub-pack slug, `key(below_top)`), different path spelling or folder.
    MovedSameKey,
    /// Pass 2: hash of an unclaimed old file (same sub-pack preferred, then old path order).
    MovedBlobOnly,
    /// Pass 3: same key, unclaimed old file, different hash.
    Changed,
    /// Pass 4: no old file.
    New,
}

/// One file of the new release and the old file it claimed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileMatch {
    pub path: RelPath,
    pub class: FileClass,
    /// The claimed old file; `None` exactly when `class` is `New`.
    pub old: Option<RelPath>,
}

/// File-level counts. Key order is the report's (§5.7 `files`, first six keys).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileCounts {
    pub unchanged: usize,
    pub moved_same_key: usize,
    pub moved_blob_only: usize,
    pub changed: usize,
    pub new: usize,
    pub removed: usize,
}

/// Result of [`match_files`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileMatches {
    pub algo: HashAlgo,
    /// One per new manifest entry, in the new manifest's (path) order.
    pub matches: Vec<FileMatch>,
    /// Old files nobody claimed, in old path order.
    pub removed: Vec<RelPath>,
    pub counts: FileCounts,
}

impl FileMatches {
    /// The match of a new file.
    pub fn by_new(&self, path: &RelPath) -> Option<&FileMatch> {
        let _ = path;
        todo!("WP-31")
    }
    /// The new file that claimed an old file.
    pub fn by_old(&self, old: &RelPath) -> Option<&FileMatch> {
        let _ = old;
        todo!("WP-31")
    }
}

/// File key (§5.3): the sub-pack slug from the manifest header map and `key()` of the path below
/// the top folder (the whole path for a root file).
pub fn file_key(m: &Manifest, path: &RelPath) -> (SubpackId, String) {
    let _ = (m, path);
    todo!("WP-31")
}

/// The four complete passes of §5.3 over all new files, each pass in new path order (S1
/// `reconcile.py`). Each old file is claimed at most once, so no old file lands on two new paths.
/// Both manifests must have their header `subpacks` maps. Works for any two committed manifests
/// (`pack diff`) and for a manifest against itself (`pack regroup`: everything `Unchanged`).
pub fn match_files(prev: &Manifest, next: &Manifest) -> Result<FileMatches, CoreError> {
    let _ = (prev, next);
    todo!("WP-31")
}

// ---------------------------------------------------------------------------------------------
// Asset level (§5.5)
// ---------------------------------------------------------------------------------------------

/// Status of one asset in this release (§5.5 step 4; `Revived` per §18.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AssetStatus {
    Unchanged,
    Moved,
    Changed,
    New,
    Revived,
    Tombstoned,
}

impl AssetStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            AssetStatus::Unchanged => "unchanged",
            AssetStatus::Moved => "moved",
            AssetStatus::Changed => "changed",
            AssetStatus::New => "new",
            AssetStatus::Revived => "revived",
            AssetStatus::Tombstoned => "tombstoned",
        }
    }
}

/// Asset-level counts. Key order is the report's (§5.7 `assets`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetCounts {
    pub unchanged: usize,
    pub moved: usize,
    pub changed: usize,
    pub new: usize,
    pub tombstoned: usize,
    pub revived: usize,
}

/// What this release did to one asset. Old assets that were already tombstoned and stay so are
/// not listed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssetChange {
    pub id: AssetId,
    pub status: AssetStatus,
    /// Sub-pack in the new ledger line (the old one for `Tombstoned`).
    pub subpack: SubpackId,
    /// Sub-pack before this release; `None` for `New`.
    pub old_subpack: Option<SubpackId>,
    /// Ledger `key` after this release.
    pub key: String,
    /// `model`, `image`, … (ledger `media`).
    pub media: String,
    pub handle: Handle,
    /// The current handle before this release, when it changed (it is now in `old_handles`).
    pub old_handle: Option<Handle>,
    /// Representation formats the asset had and lost / did not have and gained.
    pub formats_lost: Vec<String>,
    pub formats_added: Vec<String>,
}

/// Tombstone tally of one previous sub-pack (§5.5 step 6), plus where it went.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubpackTally {
    pub slug: SubpackId,
    /// Top folder in the new release, `None` if no folder inherited the slug.
    pub folder: Option<String>,
    /// `None` when the slug is not in the new release.
    pub signal: Option<SubpackSignal>,
    /// Active assets of this slug in the previous ledger.
    pub active_before: usize,
    /// Of those, tombstoned by this release.
    pub tombstoned: usize,
}

/// More than this percentage of a sub-pack's previously active assets tombstoned is blocking.
pub const TOMBSTONE_GATE_PERCENT: usize = 20;

impl SubpackTally {
    /// `tombstoned * 100 > active_before * TOMBSTONE_GATE_PERCENT` (strictly more than 20%).
    pub fn gate_fires(&self) -> bool {
        self.tombstoned * 100 > self.active_before * TOMBSTONE_GATE_PERCENT
    }
}

/// Inputs of [`reconcile`].
pub struct ReconcileInput<'a> {
    /// The pack's committed ledger, with the hash of its bytes (becomes the new header `prev`).
    pub prev: &'a LedgerSnapshot,
    /// The manifest the previous ledger commits (header `release`/`seq` equal the ledger's).
    pub prev_manifest: &'a Manifest,
    /// The new release: entries, `version`, `seq`, `hashes`, and `subpacks` from
    /// `subpack::identify`. For `pack regroup` it is `prev_manifest` itself.
    pub next_manifest: &'a Manifest,
    /// `next_manifest` grouped under the effective rule pack with `group::subpack_lookup(next)`.
    pub groups: &'a GroupResult,
    /// For sub-pack aliases (handles).
    pub pack_yaml: &'a PackYaml,
    /// Ledger header `created`.
    pub clock: &'a dyn Clock,
    pub minter: &'a mut IdMinter,
    /// True for an ID in any ledger of the catalog (this pack's included).
    pub id_taken: &'a dyn Fn(&AssetId) -> bool,
    /// True for a handle ever issued in the catalog, current or old, any pack (this pack's included).
    pub handle_issued: &'a dyn Fn(&str) -> bool,
}

/// Result of [`reconcile`]: everything staging writes, nothing written yet.
#[derive(Clone, Debug)]
pub struct ReconcileOutput {
    pub files: FileMatches,
    /// The full proposed ledger: header `release`/`seq` from `next_manifest`, `prev` = BLAKE3 of the
    /// previous ledger bytes, counts recomputed, entries sorted by ID; passes `guard::check_transition`.
    pub ledger: Ledger,
    /// Sorted by ID.
    pub changes: Vec<AssetChange>,
    pub counts: AssetCounts,
    /// One per previous sub-pack slug with active assets, then new slugs (with 0/0), slug order.
    pub subpacks: Vec<SubpackTally>,
    /// IDs minted by this reconcile, in mint order.
    pub minted: Vec<AssetId>,
    /// Reclassification queue: `New`, `Changed` and `Revived` IDs, sorted.
    pub reclassify: Vec<AssetId>,
}

impl ReconcileOutput {
    /// Slugs whose tally fires the tombstone gate, in slug order.
    pub fn blocking(&self) -> Vec<&SubpackId> {
        self.subpacks
            .iter()
            .filter(|t| t.gate_fires())
            .map(|t| &t.slug)
            .collect()
    }
}

/// Asset reconcile (§5.5 as amended by §18.5):
///
/// 1. [`match_files`] between `prev_manifest` and `next_manifest`.
/// 2. For each new group, votes = the previous ledger's active assets that owned its primary files
///    (representations; standalone file) matched in step 1. Companions never vote.
/// 3. Groups by number of matched primary files (desc), then group key; each takes its most-voted
///    unclaimed old asset; ties: old ledger `key` equal to the group's key, then the lower ID.
/// 4. Revival: a group that took nothing takes an unclaimed tombstoned asset of the same sub-pack
///    with the same key; else one whose ledger primary-file `h` equals a primary file hash of the
///    group in the same algorithm; ties lower ID. Otherwise mint (handles per §3).
/// 5. Status per §18.5; unclaimed active old assets -> `Tombstoned` (line kept, `status`
///    tombstoned, `reps`/`companions`/`last_seen` unchanged).
/// 6. Carried lines: `subpack`, `key`, `name`, `media`, `reps`, `companions` from the group (`h` in
///    BLAKE3 when the new manifest has it), `last_seen` = new version, `changed_in` = new version
///    when `Changed`/`Revived` (unchanged on a regroup), `first_seen` kept; handle recomputed only
///    when the logical stem or the alias changes, the old one appended to `old_handles`.
/// 7. Fatal assertions (§5.5 step 5) -> `GuardError` (`IdOnTwoAssets`, `IdDropped`,
///    `IdCollision`, `HandleReissued`) or `Invalid`.
///
/// The tombstone gate is reported, not enforced: `--apply` enforces it with [`tombstone_tally`].
pub fn reconcile(input: ReconcileInput<'_>) -> Result<ReconcileOutput, CoreError> {
    let _ = input;
    todo!("WP-31")
}

/// The tombstone tally recomputed from two ledgers alone (what `--apply` trusts, rather than the
/// report's text): per previous slug, active assets in `prev` and how many of them are tombstoned
/// in `next`. `folder` and `signal` are `None` (ledgers do not record folders).
pub fn tombstone_tally(prev: &Ledger, next: &Ledger) -> Vec<SubpackTally> {
    use crate::ledger::LedgerStatus;
    let now_tomb: std::collections::BTreeSet<&AssetId> = next
        .entries
        .iter()
        .filter(|e| e.status == LedgerStatus::Tombstoned)
        .map(|e| &e.id)
        .collect();
    let mut by_slug: BTreeMap<&SubpackId, (usize, usize)> = BTreeMap::new();
    for e in prev
        .entries
        .iter()
        .filter(|e| e.status == LedgerStatus::Active)
    {
        let t = by_slug.entry(&e.subpack).or_default();
        t.0 += 1;
        if now_tomb.contains(&e.id) {
            t.1 += 1;
        }
    }
    by_slug
        .into_iter()
        .map(|(slug, (active_before, tombstoned))| SubpackTally {
            slug: slug.clone(),
            folder: None,
            signal: None,
            active_before,
            tombstoned,
        })
        .collect()
}

/// Asset-level summary of the latest release from ledger fields alone (`pack diff --assets`,
/// current-1 -> current, §5.7 [M5]): per status among `New` (`first_seen` = release), `Changed`
/// (`changed_in` = release), `Tombstoned` (tombstoned with `last_seen` = `prev_release`), and
/// `Unchanged` for every other active asset (moves and revivals cannot be told apart from the
/// ledger alone and are counted there).
pub fn ledger_release_summary(
    ledger: &Ledger,
    prev_release: &crate::types::ReleaseVersion,
) -> BTreeMap<AssetStatus, Vec<AssetId>> {
    let _ = (ledger, prev_release);
    todo!("WP-31")
}
