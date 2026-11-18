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

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::clock::Clock;
use crate::error::{CoreError, GuardError};
use crate::group::{GroupFile, GroupResult, GroupedAsset};
use crate::id::IdMinter;
use crate::ledger::write::{default_alias, logical_stem, LedgerSnapshot};
use crate::ledger::{
    guard, Ledger, LedgerCompanion, LedgerEntry, LedgerFile, LedgerHeader, LedgerStatus,
    LEDGER_FORMAT,
};
use crate::manifest::{media_name, Manifest, ManifestEntry, ManifestHeader};
use crate::pack::PackYaml;
use crate::relpath::RelPath;
use crate::slug;
use crate::subpack::{Score, SubpackSignal};
use crate::types::{AssetId, CompanionVia, ContentHash, Handle, SubpackId};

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
    /// The match of a new file (binary search: `matches` is in new path order).
    pub fn by_new(&self, path: &RelPath) -> Option<&FileMatch> {
        self.matches
            .binary_search_by(|m| m.path.as_str().as_bytes().cmp(path.as_str().as_bytes()))
            .ok()
            .map(|i| &self.matches[i])
    }
    /// The new file that claimed an old file. A linear scan: build a map for bulk lookups.
    pub fn by_old(&self, old: &RelPath) -> Option<&FileMatch> {
        self.matches.iter().find(|m| m.old.as_ref() == Some(old))
    }
}

/// File key (§5.3): the sub-pack slug from the manifest header map and `key()` of the path below
/// the top folder (the whole path for a root file).
pub fn file_key(m: &Manifest, path: &RelPath) -> (SubpackId, String) {
    let slug = m
        .header
        .subpacks
        .get(path.top().unwrap_or(crate::subpack::ROOT_FOLDER))
        .cloned()
        .unwrap_or_else(root_slug);
    (slug, crate::subpack::below_top_key(path))
}

fn root_slug() -> SubpackId {
    "_root".parse().expect("`_root` is a valid sub-pack id")
}

/// Each entry's digest in `algo`; `Invalid` names the first entry without one (§18.2 rule 1).
fn digests(m: &Manifest, algo: HashAlgo) -> Result<Vec<[u8; 32]>, CoreError> {
    m.entries
        .iter()
        .map(|e| {
            algo.hash_of(e).ok_or_else(|| {
                CoreError::Invalid(format!(
                    "{} (release {}) has no {} digest",
                    e.path,
                    m.header.version,
                    algo.name()
                ))
            })
        })
        .collect()
}

/// For each entry, whether it owns its file key: the first entry in path order with that key
/// (§5.1: a key twin matches only by hash). Returns the owners' keys and the owner flags.
fn key_owners(m: &Manifest) -> (Vec<(SubpackId, String)>, Vec<bool>) {
    let keys: Vec<(SubpackId, String)> = m.entries.iter().map(|e| file_key(m, &e.path)).collect();
    let mut seen: HashSet<&(SubpackId, String)> = HashSet::with_capacity(keys.len());
    let owner: Vec<bool> = keys.iter().map(|k| seen.insert(k)).collect();
    (keys, owner)
}

/// The four complete passes of §5.3 over all new files, each pass in new path order (S1
/// `reconcile.py`). Each old file is claimed at most once, so no old file lands on two new paths.
/// Key twins (§5.1 `key_collision`): only the first file in path order with a key matches by key
/// (passes 1 and 3); a later twin matches in pass 1 only the old file at its exact path, else by
/// hash (pass 2) or as new. Entries lacking the compared digest are `Invalid`.
/// Both manifests must have their header `subpacks` maps. Works for any two committed manifests
/// (`pack diff`) and for a manifest against itself (`pack regroup`: everything `Unchanged`).
pub fn match_files(prev: &Manifest, next: &Manifest) -> Result<FileMatches, CoreError> {
    let algo = HashAlgo::common(&prev.header, &next.header)?;
    let (old_h, new_h) = (digests(prev, algo)?, digests(next, algo)?);
    let (old_k, old_owner) = key_owners(prev);
    let (new_k, new_owner) = key_owners(next);

    // Old files by key (owners only), by path, and by hash (all, in old path order).
    let old_by_path: HashMap<&str, usize> = prev
        .entries
        .iter()
        .enumerate()
        .map(|(o, e)| (e.path.as_str(), o))
        .collect();
    let mut old_by_key: HashMap<&(SubpackId, String), usize> = HashMap::with_capacity(old_k.len());
    let mut old_by_hash: HashMap<[u8; 32], Vec<usize>> = HashMap::with_capacity(old_h.len());
    for (o, k) in old_k.iter().enumerate() {
        if old_owner[o] {
            old_by_key.insert(k, o);
        }
        old_by_hash.entry(old_h[o]).or_default().push(o);
    }

    let mut claimed = vec![false; prev.entries.len()];
    let mut class: Vec<Option<(FileClass, usize)>> = vec![None; next.entries.len()];

    // Pass 1: same key, same hash. A key twin (not the first file with its key, §5.1) does not
    // match by key; it keeps only an old file at its exact path with the same hash.
    for n in 0..next.entries.len() {
        let found = if new_owner[n] {
            old_by_key.get(&new_k[n])
        } else {
            old_by_path.get(next.entries[n].path.as_str())
        };
        if let Some(&o) = found {
            if !claimed[o] && old_h[o] == new_h[n] {
                claimed[o] = true;
                let same_path = prev.entries[o].path.as_str() == next.entries[n].path.as_str();
                let c = if same_path {
                    FileClass::Unchanged
                } else {
                    FileClass::MovedSameKey
                };
                class[n] = Some((c, o));
            }
        }
    }
    // Pass 2: same hash, same sub-pack first, then old path order.
    for n in 0..next.entries.len() {
        if class[n].is_some() {
            continue;
        }
        let Some(cands) = old_by_hash.get(&new_h[n]) else {
            continue;
        };
        let free = || cands.iter().copied().filter(|&o| !claimed[o]);
        let pick = free()
            .find(|&o| old_k[o].0 == new_k[n].0)
            .or_else(|| free().next());
        if let Some(o) = pick {
            claimed[o] = true;
            class[n] = Some((FileClass::MovedBlobOnly, o));
        }
    }
    // Pass 3: same key, different hash.
    for n in 0..next.entries.len() {
        if class[n].is_some() || !new_owner[n] {
            continue;
        }
        if let Some(&o) = old_by_key.get(&new_k[n]) {
            if !claimed[o] {
                claimed[o] = true;
                class[n] = Some((FileClass::Changed, o));
            }
        }
    }
    // Pass 4: the rest is new; unclaimed old files are removed.
    let mut counts = FileCounts::default();
    let matches: Vec<FileMatch> = next
        .entries
        .iter()
        .zip(&class)
        .map(|(e, c)| {
            let (class, old) = match c {
                Some((c, o)) => (*c, Some(prev.entries[*o].path.clone())),
                None => (FileClass::New, None),
            };
            match class {
                FileClass::Unchanged => counts.unchanged += 1,
                FileClass::MovedSameKey => counts.moved_same_key += 1,
                FileClass::MovedBlobOnly => counts.moved_blob_only += 1,
                FileClass::Changed => counts.changed += 1,
                FileClass::New => counts.new += 1,
            }
            FileMatch {
                path: e.path.clone(),
                class,
                old,
            }
        })
        .collect();
    let removed: Vec<RelPath> = prev
        .entries
        .iter()
        .zip(&claimed)
        .filter(|(_, c)| !**c)
        .map(|(e, _)| e.path.clone())
        .collect();
    counts.removed = removed.len();
    Ok(FileMatches {
        algo,
        matches,
        removed,
        counts,
    })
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
    let ReconcileInput {
        prev,
        prev_manifest,
        next_manifest,
        groups,
        pack_yaml,
        clock,
        minter,
        id_taken,
        handle_issued,
    } = input;
    let pl = &prev.ledger;
    let nh = &next_manifest.header;
    check_inputs(pl, prev_manifest, next_manifest, pack_yaml)?;
    // `pack regroup` passes the committed manifest as the new one (§18.5 Regroup).
    let regroup = nh.version == pl.header.release && nh.seq == u64::from(pl.header.seq);
    let seq = u32::try_from(nh.seq).map_err(|_| CoreError::invalid("seq does not fit a ledger"))?;

    // 1. Files.
    let files = match_files(prev_manifest, next_manifest)?;
    let ix = FileIndex::new(&files);

    // 2. Votes: old primary file -> the active old asset that owned it. Companions never vote.
    let mut owner: HashMap<&str, usize> = HashMap::new();
    for (i, e) in pl.entries.iter().enumerate() {
        if e.status == LedgerStatus::Active {
            for f in e.reps.values() {
                owner.entry(f.p.as_str()).or_insert(i);
            }
        }
    }
    let mut cands: Vec<Candidate> = Vec::with_capacity(groups.assets.len());
    for (g, a) in groups.assets.iter().enumerate() {
        let mut c = Candidate {
            group: g,
            matched: 0,
            votes: BTreeMap::new(),
        };
        for r in &a.representations {
            let m = ix.get(&r.file.path)?;
            if let Some(old) = &m.old {
                c.matched += 1;
                if let Some(&i) = owner.get(old.as_str()) {
                    *c.votes.entry(i).or_default() += 1;
                }
            }
        }
        cands.push(c);
    }
    // 3. Groups by matched primary files (desc), then group key; most-voted unclaimed old asset,
    //    ties: equal logical key, then lower ID.
    cands.sort_by(|x, y| {
        y.matched
            .cmp(&x.matched)
            .then_with(|| groups.assets[x.group].key.cmp(&groups.assets[y.group].key))
    });
    let mut taken = vec![false; pl.entries.len()];
    let mut took: Vec<Option<Took>> = vec![None; groups.assets.len()];
    for c in &cands {
        let a = &groups.assets[c.group];
        let same_key = |i: usize| {
            let e = &pl.entries[i];
            e.subpack == a.subpack && e.key == group_key(a)
        };
        let best = c
            .votes
            .iter()
            .filter(|(i, _)| !taken[**i])
            .max_by(|(i, vi), (j, vj)| {
                vi.cmp(vj)
                    .then_with(|| same_key(**i).cmp(&same_key(**j)))
                    .then_with(|| pl.entries[**j].id.cmp(&pl.entries[**i].id))
            });
        if let Some((&i, _)) = best {
            taken[i] = true;
            took[c.group] = Some(Took::Carried(i));
        }
    }
    // 4. Revival (§18.5), for the groups that took nothing.
    let order: Vec<usize> = cands.iter().map(|c| c.group).collect();
    revive(&order, groups, pl, next_manifest, &mut taken, &mut took);

    // 5–6. Lines.
    let mut issued_here: BTreeSet<String> = BTreeSet::new();
    let mut entries: Vec<LedgerEntry> = Vec::with_capacity(pl.entries.len() + groups.assets.len());
    let mut changes: Vec<AssetChange> = Vec::with_capacity(groups.assets.len());
    let mut counts = AssetCounts::default();
    for &g in &order {
        let Some(t) = took[g] else { continue };
        let a = &groups.assets[g];
        let (i, revived) = match t {
            Took::Carried(i) => (i, false),
            Took::Revived(i) => (i, true),
        };
        let old = &pl.entries[i];
        let status = if revived {
            AssetStatus::Revived
        } else {
            carried_status(a, old, &ix)?
        };
        let (handle, old_handles, old_handle) =
            carried_handle(a, old, pack_yaml, &mut issued_here, handle_issued)?;
        let changed_now = matches!(status, AssetStatus::Changed | AssetStatus::Revived);
        let (old_formats, new_formats) = (
            old.reps.keys().cloned().collect::<BTreeSet<_>>(),
            group_formats(a),
        );
        entries.push(LedgerEntry {
            id: old.id.clone(),
            handle: handle.clone(),
            subpack: a.subpack.clone(),
            key: group_key(a).to_owned(),
            name: logical_stem(a),
            media: media_name(a.media).to_owned(),
            reps: group_reps(a, next_manifest)?,
            companions: group_companions(a, next_manifest)?,
            first_seen: old.first_seen.clone(),
            last_seen: nh.version.clone(),
            changed_in: if changed_now && !regroup {
                Some(nh.version.clone())
            } else {
                old.changed_in.clone()
            },
            status: LedgerStatus::Active,
            old_handles,
            parent: old.parent.clone(),
            region: old.region.clone(),
            rig: old.rig.clone(),
        });
        bump(&mut counts, status);
        changes.push(AssetChange {
            id: old.id.clone(),
            status,
            subpack: a.subpack.clone(),
            old_subpack: Some(old.subpack.clone()),
            key: group_key(a).to_owned(),
            media: media_name(a.media).to_owned(),
            handle,
            old_handle,
            formats_lost: old_formats.difference(&new_formats).cloned().collect(),
            formats_added: new_formats.difference(&old_formats).cloned().collect(),
        });
    }

    // Mint for the rest, in ascending group key (as `first_mint`), so a seeded minter is
    // byte-reproducible.
    let prev_ids: HashSet<&AssetId> = pl.entries.iter().map(|e| &e.id).collect();
    let mut fresh: Vec<usize> = (0..groups.assets.len())
        .filter(|g| took[*g].is_none())
        .collect();
    fresh.sort_by(|x, y| groups.assets[*x].key.cmp(&groups.assets[*y].key));
    let mut minted: Vec<AssetId> = Vec::with_capacity(fresh.len());
    let mut minted_set: HashSet<AssetId> = HashSet::with_capacity(fresh.len());
    for g in fresh {
        let a = &groups.assets[g];
        let id = minter
            .mint(&|id: &AssetId| minted_set.contains(id) || prev_ids.contains(id) || id_taken(id));
        minted_set.insert(id.clone());
        minted.push(id.clone());
        let alias = default_alias(&a.subpack, pack_yaml);
        let name = slug::handle_name(&logical_stem(a), id.as_str());
        let base = Handle::new(&pl.header.pack, &alias, &name)?;
        let free = slug::next_free_handle(base.as_str(), &|h: &str| {
            issued_here.contains(h) || handle_issued(h)
        });
        issued_here.insert(free.clone());
        let handle: Handle = free.parse()?;
        entries.push(LedgerEntry {
            id: id.clone(),
            handle: handle.clone(),
            subpack: a.subpack.clone(),
            key: group_key(a).to_owned(),
            name: logical_stem(a),
            media: media_name(a.media).to_owned(),
            reps: group_reps(a, next_manifest)?,
            companions: group_companions(a, next_manifest)?,
            first_seen: nh.version.clone(),
            last_seen: nh.version.clone(),
            changed_in: None,
            status: LedgerStatus::Active,
            old_handles: Vec::new(),
            parent: None,
            region: None,
            rig: None,
        });
        bump(&mut counts, AssetStatus::New);
        changes.push(AssetChange {
            id,
            status: AssetStatus::New,
            subpack: a.subpack.clone(),
            old_subpack: None,
            key: group_key(a).to_owned(),
            media: media_name(a.media).to_owned(),
            handle,
            old_handle: None,
            formats_lost: Vec::new(),
            formats_added: Vec::new(),
        });
    }

    // Old lines nobody took: active ones are tombstoned now (only `status` changes); tombstoned
    // ones stay as they are.
    let mut carried_from_active = 0usize;
    for (i, old) in pl.entries.iter().enumerate() {
        let active = old.status == LedgerStatus::Active;
        if taken[i] {
            carried_from_active += usize::from(active);
            continue;
        }
        let mut line = old.clone();
        if active {
            line.status = LedgerStatus::Tombstoned;
            bump(&mut counts, AssetStatus::Tombstoned);
            changes.push(AssetChange {
                id: old.id.clone(),
                status: AssetStatus::Tombstoned,
                subpack: old.subpack.clone(),
                old_subpack: Some(old.subpack.clone()),
                key: old.key.clone(),
                media: old.media.clone(),
                handle: old.handle.clone(),
                old_handle: None,
                formats_lost: Vec::new(),
                formats_added: Vec::new(),
            });
        }
        entries.push(line);
    }
    entries.sort_by(|x, y| x.id.cmp(&y.id));
    changes.sort_by(|x, y| x.id.cmp(&y.id));

    let mut ledger = Ledger {
        header: LedgerHeader {
            format: LEDGER_FORMAT,
            pack: pl.header.pack.clone(),
            release: nh.version.clone(),
            seq,
            prev: Some(prev.hash),
            assets: 0,
            active: 0,
            tombstoned: 0,
            created: clock.now_utc(),
        },
        entries,
    };
    ledger.recount();

    // 7. Fatal assertions (§5.5 step 5).
    let old_active = pl
        .entries
        .iter()
        .filter(|e| e.status == LedgerStatus::Active)
        .count();
    if old_active != carried_from_active + counts.tombstoned {
        return Err(CoreError::invalid(format!(
            "old active {old_active} != carried {carried_from_active} + tombstoned {}",
            counts.tombstoned
        )));
    }
    if counts.revived > pl.header.tombstoned {
        return Err(CoreError::invalid(
            "more assets revived than were tombstoned",
        ));
    }
    if let Some(id) = minted
        .iter()
        .find(|id| prev_ids.contains(id) || id_taken(id))
    {
        return Err(GuardError::IdCollision(id.clone()).into());
    }
    guard::check_transition(Some(prev), &ledger)?;

    let subpacks = tallies(pl, &ledger, nh);
    let mut reclassify: Vec<AssetId> = changes
        .iter()
        .filter(|c| {
            matches!(
                c.status,
                AssetStatus::New | AssetStatus::Changed | AssetStatus::Revived
            )
        })
        .map(|c| c.id.clone())
        .collect();
    reclassify.sort();
    Ok(ReconcileOutput {
        files,
        ledger,
        changes,
        counts,
        subpacks,
        minted,
        reclassify,
    })
}

/// What a group took in steps 3–4: an index into the previous ledger.
#[derive(Clone, Copy, Debug)]
enum Took {
    Carried(usize),
    Revived(usize),
}

struct Candidate {
    group: usize,
    /// Primary files of the group that claimed an old file (any class but `New`).
    matched: usize,
    /// Previous ledger index -> number of the group's primary files it owned.
    votes: BTreeMap<usize, usize>,
}

/// Lookups over a [`FileMatches`]: new path -> match, old path -> new path.
struct FileIndex<'a> {
    by_new: HashMap<&'a str, &'a FileMatch>,
    old_to_new: HashMap<&'a str, &'a str>,
}

impl<'a> FileIndex<'a> {
    fn new(files: &'a FileMatches) -> Self {
        Self {
            by_new: files.matches.iter().map(|m| (m.path.as_str(), m)).collect(),
            old_to_new: files
                .matches
                .iter()
                .filter_map(|m| m.old.as_ref().map(|o| (o.as_str(), m.path.as_str())))
                .collect(),
        }
    }
    fn get(&self, p: &RelPath) -> Result<&'a FileMatch, CoreError> {
        self.by_new.get(p.as_str()).copied().ok_or_else(|| {
            CoreError::invalid(format!("grouped file {p} is not in the new manifest"))
        })
    }
}

/// The inputs agree with each other: the previous manifest is the one the ledger commits, one
/// pack throughout, and the new release comes after the previous one (or is it, for a regroup).
fn check_inputs(
    pl: &Ledger,
    prev_manifest: &Manifest,
    next_manifest: &Manifest,
    pack_yaml: &PackYaml,
) -> Result<(), CoreError> {
    let (ph, nh) = (&prev_manifest.header, &next_manifest.header);
    if ph.version != pl.header.release || ph.seq != u64::from(pl.header.seq) {
        return Err(CoreError::invalid(format!(
            "previous manifest is {} (seq {}) but the ledger commits {} (seq {})",
            ph.version, ph.seq, pl.header.release, pl.header.seq
        )));
    }
    if ph.pack != pl.header.pack || nh.pack != pl.header.pack || pack_yaml.pack != pl.header.pack {
        return Err(CoreError::invalid(
            "ledger, manifests and pack.yaml name different packs",
        ));
    }
    let regroup = nh.version == ph.version && nh.seq == ph.seq;
    if !regroup && nh.seq <= ph.seq {
        return Err(CoreError::invalid(format!(
            "new release seq {} is not above the committed seq {}",
            nh.seq, ph.seq
        )));
    }
    for m in [prev_manifest, next_manifest] {
        let sorted = m
            .entries
            .windows(2)
            .all(|w| w[0].path.as_str().as_bytes() < w[1].path.as_str().as_bytes());
        if !sorted {
            return Err(CoreError::invalid(format!(
                "manifest {} is not in path order",
                m.header.version
            )));
        }
    }
    Ok(())
}

/// Revival (§18.5, kept apart so the rule can change on its own): in step-3 order, a group that
/// took nothing takes an unclaimed tombstoned asset of the same sub-pack whose ledger `key` equals
/// the group key; else one whose ledger primary-file `h` equals one of the group's primary-file
/// digests in the algorithm of that `h`; ties go to the lower ID.
fn revive(
    order: &[usize],
    groups: &GroupResult,
    pl: &Ledger,
    next: &Manifest,
    taken: &mut [bool],
    took: &mut [Option<Took>],
) {
    let mut tomb: Vec<usize> = (0..pl.entries.len())
        .filter(|&i| pl.entries[i].status == LedgerStatus::Tombstoned)
        .collect();
    if tomb.is_empty() {
        return;
    }
    tomb.sort_by(|&x, &y| pl.entries[x].id.cmp(&pl.entries[y].id));
    // Lookups by (sub-pack, key) and by digest; each list holds positions in `tomb` (ascending
    // ID), so the first untaken position is the lower ID (no scan of every tombstone per group).
    let mut by_key_map: HashMap<(&str, &str), Vec<usize>> = HashMap::new();
    let mut by_digest: HashMap<String, Vec<usize>> = HashMap::new();
    for (pos, &i) in tomb.iter().enumerate() {
        let e = &pl.entries[i];
        by_key_map
            .entry((e.subpack.as_str(), e.key.as_str()))
            .or_default()
            .push(pos);
        let mut seen: BTreeSet<String> = BTreeSet::new();
        for f in e.reps.values() {
            if seen.insert(f.h.to_string()) {
                by_digest.entry(f.h.to_string()).or_default().push(pos);
            }
        }
    }
    let first_free = |list: &[usize], taken: &[bool]| -> Option<usize> {
        list.iter().copied().find(|&pos| !taken[tomb[pos]])
    };
    for &g in order {
        if took[g].is_some() {
            continue;
        }
        let a = &groups.assets[g];
        let by_key = by_key_map
            .get(&(a.subpack.as_str(), group_key(a)))
            .and_then(|l| first_free(l, taken));
        let pick = by_key.or_else(|| {
            let mut best: Option<usize> = None;
            for r in &a.representations {
                let Some(e) = next.get(&r.file.path) else {
                    continue;
                };
                let keys = [
                    e.blake3.map(|b| ContentHash::B3(b).to_string()),
                    e.sha256.map(|s| ContentHash::Sha256(s).to_string()),
                ];
                for k in keys.into_iter().flatten() {
                    if let Some(pos) = by_digest.get(&k).and_then(|l| first_free(l, taken)) {
                        best = Some(best.map_or(pos, |b| b.min(pos)));
                    }
                }
            }
            best
        });
        if let Some(pos) = pick {
            let i = tomb[pos];
            taken[i] = true;
            took[g] = Some(Took::Revived(i));
        }
    }
}

/// Ledger `key` of a group: its key below the sub-pack (`first_mint` strips the same prefix).
fn group_key(a: &GroupedAsset) -> &str {
    a.key
        .strip_prefix(a.subpack.as_str())
        .and_then(|k| k.strip_prefix('/'))
        .unwrap_or(&a.key)
}

fn group_formats(a: &GroupedAsset) -> BTreeSet<String> {
    a.representations
        .iter()
        .map(|r| r.format.to_string())
        .collect()
}

/// Ledger `h` of a file of the new release: BLAKE3 when the manifest entry has it, else SHA-256
/// (§18.5 carried lines), whatever hash the grouping input carried.
fn new_hash(f: &GroupFile, m: &Manifest) -> Result<ContentHash, CoreError> {
    let e = m
        .get(&f.path)
        .ok_or_else(|| CoreError::invalid(format!("{} is not in the new manifest", f.path)))?;
    match (e.blake3, e.sha256) {
        (Some(b), _) => Ok(ContentHash::B3(b)),
        (None, Some(s)) => Ok(ContentHash::Sha256(s)),
        (None, None) => Err(CoreError::invalid(format!("{} has no hash", f.path))),
    }
}

fn group_reps(a: &GroupedAsset, m: &Manifest) -> Result<BTreeMap<String, LedgerFile>, CoreError> {
    let mut reps = BTreeMap::new();
    for r in &a.representations {
        let f = LedgerFile {
            p: r.file.path.to_string(),
            h: new_hash(&r.file, m)?,
        };
        if reps.insert(r.format.to_string(), f).is_some() {
            return Err(CoreError::invalid(format!(
                "asset {} has two {} representations",
                a.key, r.format
            )));
        }
    }
    Ok(reps)
}

/// Companions per format as `first_mint` writes them (`ledger_companions`), hashed per
/// [`new_hash`].
fn group_companions(
    a: &GroupedAsset,
    m: &Manifest,
) -> Result<BTreeMap<String, Vec<LedgerCompanion>>, CoreError> {
    let mut out = BTreeMap::new();
    for (format, comps) in &a.companions {
        let mut list = Vec::with_capacity(comps.len());
        for c in comps {
            list.push(LedgerCompanion {
                p: c.file.path.to_string(),
                h: new_hash(&c.file, m)?,
                via: match c.via {
                    CompanionVia::Ref => "ref",
                    CompanionVia::Sibling => "sibling",
                    CompanionVia::Rule => "rule",
                }
                .to_owned(),
            });
        }
        list.sort_by(|x: &LedgerCompanion, y| x.p.cmp(&y.p));
        if !list.is_empty() {
            out.insert(format.to_string(), list);
        }
    }
    Ok(out)
}

/// Status of a carried (not revived) asset, from the file classes (§18.5 table).
fn carried_status(
    a: &GroupedAsset,
    old: &LedgerEntry,
    ix: &FileIndex<'_>,
) -> Result<AssetStatus, CoreError> {
    let mut moved = false;
    let mut changed = old.media != media_name(a.media)
        || old.reps.keys().cloned().collect::<BTreeSet<_>>() != group_formats(a);
    let mut see = |class: FileClass| match class {
        FileClass::Unchanged => {}
        FileClass::MovedSameKey | FileClass::MovedBlobOnly => moved = true,
        FileClass::Changed | FileClass::New => changed = true,
    };
    for r in &a.representations {
        see(ix.get(&r.file.path)?.class);
    }
    // Per format: the old companion set mapped through the file matches, against the new one.
    let old_mapped: BTreeMap<&str, BTreeSet<&str>> = old
        .companions
        .iter()
        .map(|(f, list)| {
            let set: BTreeSet<&str> = list
                .iter()
                .filter_map(|c| ix.old_to_new.get(c.p.as_str()).copied())
                .collect();
            (f.as_str(), set)
        })
        .filter(|(_, s)| !s.is_empty())
        .collect();
    let lost_some = old
        .companions
        .values()
        .flatten()
        .any(|c| !ix.old_to_new.contains_key(c.p.as_str()));
    let mut new_sets: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for (f, list) in &a.companions {
        for c in list {
            see(ix.get(&c.file.path)?.class);
            new_sets
                .entry(f.as_str())
                .or_default()
                .insert(c.file.path.as_str());
        }
    }
    if lost_some || old_mapped != new_sets {
        changed = true;
    }
    Ok(if changed {
        AssetStatus::Changed
    } else if moved {
        AssetStatus::Moved
    } else {
        AssetStatus::Unchanged
    })
}

/// Handle of a carried asset (§3): recomputed only when the logical stem or the alias changes; the
/// previous handle then moves to `old_handles`. The asset's own earlier handles are free for it.
/// Returns (handle, old_handles, previous handle when it changed).
fn carried_handle(
    a: &GroupedAsset,
    old: &LedgerEntry,
    pack_yaml: &PackYaml,
    issued_here: &mut BTreeSet<String>,
    handle_issued: &dyn Fn(&str) -> bool,
) -> Result<(Handle, Vec<Handle>, Option<Handle>), CoreError> {
    let alias = default_alias(&a.subpack, pack_yaml);
    let stem = logical_stem(a);
    let keep = || (old.handle.clone(), old.old_handles.clone(), None);
    if stem == old.name && alias == old.handle.alias() {
        return Ok(keep());
    }
    let name = slug::handle_name(&stem, old.id.as_str());
    let base = Handle::new(&old.handle.pack().parse()?, &alias, &name)?;
    let own = |h: &str| old.handle.as_str() == h || old.old_handles.iter().any(|o| o.as_str() == h);
    let free = slug::next_free_handle(base.as_str(), &|h: &str| {
        issued_here.contains(h) || (handle_issued(h) && !own(h))
    });
    if free == old.handle.as_str() {
        return Ok(keep());
    }
    issued_here.insert(free.clone());
    let mut olds: Vec<Handle> = old
        .old_handles
        .iter()
        .filter(|h| h.as_str() != free)
        .cloned()
        .collect();
    olds.push(old.handle.clone());
    Ok((free.parse()?, olds, Some(old.handle.clone())))
}

fn bump(c: &mut AssetCounts, s: AssetStatus) {
    match s {
        AssetStatus::Unchanged => c.unchanged += 1,
        AssetStatus::Moved => c.moved += 1,
        AssetStatus::Changed => c.changed += 1,
        AssetStatus::New => c.new += 1,
        AssetStatus::Revived => c.revived += 1,
        AssetStatus::Tombstoned => c.tombstoned += 1,
    }
}

/// Header signal text back to a [`SubpackSignal`]. The header keeps three decimals only, so a
/// score is rebuilt as `n/1000` (its `header_text` is the text it came from). `None` for text this
/// build does not know (or a header written before contract v4, which records no signals).
fn parse_signal(text: &str) -> Option<SubpackSignal> {
    let score = |v: &str| {
        let x: f64 = v.parse().ok()?;
        (0.0..=1.0).contains(&x).then_some(Score {
            intersection: (x * 1000.0).round() as usize,
            union: 1000,
        })
    };
    match text.split_once(':') {
        None if text == "new" => Some(SubpackSignal::New),
        Some(("blob", v)) => score(v).map(SubpackSignal::Blob),
        Some(("keys", v)) => score(v).map(SubpackSignal::Keys),
        _ => None,
    }
}

/// [`ReconcileOutput::subpacks`]: counts from [`tombstone_tally`], folder and signal from the new
/// manifest header, plus the new release's slugs that had no active asset before (0/0).
fn tallies(prev: &Ledger, next: &Ledger, nh: &ManifestHeader) -> Vec<SubpackTally> {
    let mut folder_of: BTreeMap<&SubpackId, &str> = BTreeMap::new();
    for (folder, slug) in &nh.subpacks {
        folder_of.entry(slug).or_insert(folder.as_str());
    }
    let mut out: BTreeMap<SubpackId, SubpackTally> = tombstone_tally(prev, next)
        .into_iter()
        .map(|t| (t.slug.clone(), t))
        .collect();
    for slug in folder_of.keys() {
        out.entry((*slug).clone()).or_insert_with(|| SubpackTally {
            slug: (*slug).clone(),
            folder: None,
            signal: None,
            active_before: 0,
            tombstoned: 0,
        });
    }
    for t in out.values_mut() {
        if let Some(folder) = folder_of.get(&t.slug) {
            t.folder = Some((*folder).to_owned());
            t.signal = if folder.is_empty() {
                Some(SubpackSignal::Root)
            } else {
                nh.subpack_signals
                    .get(*folder)
                    .and_then(|s| parse_signal(s))
            };
        }
    }
    out.into_values().collect()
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
    let release = &ledger.header.release;
    let mut out: BTreeMap<AssetStatus, Vec<AssetId>> = [
        AssetStatus::Unchanged,
        AssetStatus::Changed,
        AssetStatus::New,
        AssetStatus::Tombstoned,
    ]
    .into_iter()
    .map(|s| (s, Vec::new()))
    .collect();
    let mut entries: Vec<&LedgerEntry> = ledger.entries.iter().collect();
    entries.sort_by(|x, y| x.id.cmp(&y.id));
    for e in entries {
        let status = match e.status {
            LedgerStatus::Tombstoned if &e.last_seen == prev_release => AssetStatus::Tombstoned,
            LedgerStatus::Tombstoned => continue,
            LedgerStatus::Active if &e.first_seen == release => AssetStatus::New,
            LedgerStatus::Active if e.changed_in.as_ref() == Some(release) => AssetStatus::Changed,
            LedgerStatus::Active => AssetStatus::Unchanged,
        };
        out.entry(status).or_default().push(e.id.clone());
    }
    out
}
