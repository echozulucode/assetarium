//! Sub-pack identity across releases (content and structure signals). Owner: WP-31.
//! Contract: implementation-plan §5.4, as amended by §18 (contract v4).
//!
//! A sub-pack slug is minted once from a folder name, at the first release that has the folder,
//! and inherited by later releases through overlap, never through the name (plan §3 rule 1).
//! Everything here is pure: no I/O except [`slugs_in_use`], which reads manifest headers.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use unicode_normalization::UnicodeNormalization;

use crate::error::CoreError;
use crate::ledger::reconcile::HashAlgo;
use crate::ledger::Ledger;
use crate::manifest::{default_subpacks, Manifest, ManifestEntry, ManifestHeader};
use crate::relpath::RelPath;
use crate::slug::slugify;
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

/// Longest minted slug base, before a `-N` suffix (§18.4 step 4).
const MINT_BASE_MAX: usize = 60;

/// `key()` of the part of `path` below its top folder (the whole path for a root file): the
/// structure signal's set element and the second half of the §5.3 file key.
pub(crate) fn below_top_key(path: &RelPath) -> String {
    path.below_top().nfc().collect::<String>().to_lowercase()
}

/// Blob and key sets of one top folder.
#[derive(Default)]
struct FolderSets {
    blobs: BTreeSet<[u8; 32]>,
    keys: BTreeSet<String>,
}

fn hash_or_invalid(algo: HashAlgo, e: &ManifestEntry) -> Result<[u8; 32], CoreError> {
    algo.hash_of(e).ok_or_else(|| {
        CoreError::Invalid(format!(
            "{} has no {} digest; every entry must carry the compared hash",
            e.path,
            algo.name()
        ))
    })
}

/// Folder -> sets for the new release (root files excluded: they are always `_root`).
fn next_sets(
    entries: &[ManifestEntry],
    algo: HashAlgo,
) -> Result<(BTreeMap<String, FolderSets>, bool), CoreError> {
    let mut out: BTreeMap<String, FolderSets> = BTreeMap::new();
    let mut has_root = false;
    for e in entries {
        let h = hash_or_invalid(algo, e)?;
        match e.path.top() {
            None => has_root = true,
            Some(top) => {
                let s = out.entry(top.to_owned()).or_default();
                s.blobs.insert(h);
                s.keys.insert(below_top_key(&e.path));
            }
        }
    }
    Ok((out, has_root))
}

/// Previous slug -> sets, over every previous folder the header maps to that slug. Root files and
/// folders the header maps to `_root` (or does not map) are never candidates.
fn prev_sets(
    prev: &Manifest,
    algo: HashAlgo,
) -> Result<BTreeMap<SubpackId, FolderSets>, CoreError> {
    let mut out: BTreeMap<SubpackId, FolderSets> = BTreeMap::new();
    for e in &prev.entries {
        let h = hash_or_invalid(algo, e)?;
        let Some(top) = e.path.top() else { continue };
        let Some(slug) = prev.header.subpacks.get(top) else {
            continue;
        };
        if slug.as_str() == "_root" {
            continue;
        }
        let s = out.entry(slug.clone()).or_default();
        s.blobs.insert(h);
        s.keys.insert(below_top_key(&e.path));
    }
    Ok(out)
}

/// Jaccard of `a` against every candidate, in candidate (slug) order.
fn scores<T: Ord>(a: &BTreeSet<T>, cands: &[(&SubpackId, &BTreeSet<T>)]) -> Vec<Score> {
    cands
        .iter()
        .map(|(_, b)| {
            let intersection = if a.len() <= b.len() {
                a.iter().filter(|x| b.contains(x)).count()
            } else {
                b.iter().filter(|x| a.contains(x)).count()
            };
            Score {
                intersection,
                union: a.len() + b.len() - intersection,
            }
        })
        .collect()
}

/// Index of the highest score among `allowed` candidates; ties go to the lower slug (the earlier
/// index, candidates being in slug order).
fn best_index(scores: &[Score], allowed: impl Fn(usize) -> bool) -> Option<usize> {
    let mut best: Option<usize> = None;
    for (i, s) in scores.iter().enumerate() {
        if !allowed(i) {
            continue;
        }
        if best.is_none_or(|b| s.cmp_exact(&scores[b]) == std::cmp::Ordering::Greater) {
            best = Some(i);
        }
    }
    best
}

/// One inheritance round (§18.4 steps 2 and 3): `folders` (indices into `names`) ordered by their
/// best score over all candidates (exact, descending), then folder byte order; each takes the best
/// unclaimed candidate that reaches `threshold`. Returns folder index -> (candidate index, score).
fn inherit_round(
    folders: &[usize],
    names: &[&String],
    score_rows: &BTreeMap<usize, Vec<Score>>,
    claimed: &mut [bool],
    threshold: (usize, usize),
) -> BTreeMap<usize, (usize, Score)> {
    let best_of = |f: usize| best_index(&score_rows[&f], |_| true).map(|i| score_rows[&f][i]);
    let mut order: Vec<usize> = folders.to_vec();
    order.sort_by(|&a, &b| {
        let (sa, sb) = (best_of(a), best_of(b));
        let by_score = match (sa, sb) {
            (Some(x), Some(y)) => y.cmp_exact(&x),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => std::cmp::Ordering::Equal,
        };
        by_score.then_with(|| names[a].as_bytes().cmp(names[b].as_bytes()))
    });
    let mut out = BTreeMap::new();
    for f in order {
        let row = &score_rows[&f];
        if let Some(i) = best_index(row, |i| !claimed[i]) {
            if row[i].at_least(threshold) {
                claimed[i] = true;
                out.insert(f, (i, row[i]));
            }
        }
    }
    out
}

/// `slugify(folder)` cut to [`MINT_BASE_MAX`] characters, trailing `-` trimmed, empty -> `sub`,
/// then `-2`, `-3`, … while `taken` says so or the candidate is `_root`.
fn mint_slug(folder: &str, taken: &impl Fn(&str) -> bool) -> Result<SubpackId, CoreError> {
    let base: String = slugify(folder).chars().take(MINT_BASE_MAX).collect();
    let base = base.trim_end_matches('-');
    let base = if base.is_empty() { "sub" } else { base };
    let mut cand = base.to_owned();
    let mut n = 2u64;
    while taken(&cand) || cand == "_root" {
        cand = format!("{base}-{n}");
        n += 1;
    }
    cand.parse()
}

fn root_slug() -> SubpackId {
    "_root".parse().expect("`_root` is a valid sub-pack id")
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
    let (next, has_root) = next_sets(input.next, input.algo)?;
    let prev = prev_sets(input.prev, input.algo)?;
    let cands: Vec<(&SubpackId, &FolderSets)> = prev.iter().collect();
    let blob_cands: Vec<(&SubpackId, &BTreeSet<[u8; 32]>)> =
        cands.iter().map(|(s, f)| (*s, &f.blobs)).collect();
    let key_cands: Vec<(&SubpackId, &BTreeSet<String>)> =
        cands.iter().map(|(s, f)| (*s, &f.keys)).collect();

    let names: Vec<&String> = next.keys().collect();
    let sets: Vec<&FolderSets> = next.values().collect();
    let all: Vec<usize> = (0..names.len()).collect();
    let mut claimed = vec![false; cands.len()];

    // Content round, every folder.
    let blob_rows: BTreeMap<usize, Vec<Score>> = all
        .iter()
        .map(|&f| (f, scores(&sets[f].blobs, &blob_cands)))
        .collect();
    let by_blob = inherit_round(&all, &names, &blob_rows, &mut claimed, BLOB_THRESHOLD);

    // Structure round, the folders the content round left.
    let rest: Vec<usize> = all
        .iter()
        .copied()
        .filter(|f| !by_blob.contains_key(f))
        .collect();
    let key_rows: BTreeMap<usize, Vec<Score>> = rest
        .iter()
        .map(|&f| (f, scores(&sets[f].keys, &key_cands)))
        .collect();
    let by_keys = inherit_round(&rest, &names, &key_rows, &mut claimed, KEY_THRESHOLD);

    // Mint, in folder byte order (`names` is a BTreeMap key order = byte order).
    let mut given: BTreeSet<String> = by_blob
        .values()
        .chain(by_keys.values())
        .map(|(i, _)| cands[*i].0.to_string())
        .collect();
    let mut decisions: Vec<FolderDecision> = Vec::with_capacity(names.len() + 1);
    if has_root {
        decisions.push(FolderDecision {
            folder: ROOT_FOLDER.to_owned(),
            slug: root_slug(),
            signal: SubpackSignal::Root,
            best_blob: None,
            best_keys: None,
        });
    }
    for f in all {
        let best = |rows: &BTreeMap<usize, Vec<Score>>| {
            rows.get(&f)
                .and_then(|r| best_index(r, |_| true).map(|i| (cands[i].0.clone(), r[i])))
        };
        let (slug, signal) = if let Some((i, s)) = by_blob.get(&f) {
            (cands[*i].0.clone(), SubpackSignal::Blob(*s))
        } else if let Some((i, s)) = by_keys.get(&f) {
            (cands[*i].0.clone(), SubpackSignal::Keys(*s))
        } else {
            let slug = mint_slug(names[f], &|c: &str| {
                given.contains(c) || input.used.iter().any(|u| u.as_str() == c)
            })?;
            given.insert(slug.to_string());
            (slug, SubpackSignal::New)
        };
        decisions.push(FolderDecision {
            folder: names[f].clone(),
            slug,
            signal,
            best_blob: best(&blob_rows),
            best_keys: best(&key_rows),
        });
    }
    // Root (`""`) sorts first in byte order, so `decisions` is already in folder byte order.
    Ok(SubpackIdentity { decisions })
}

/// The decisions for a first release (no previous manifest): every folder `New`, root `Root`,
/// slugs as [`crate::manifest::default_subpacks`] gives them.
pub fn first_release(entries: &[ManifestEntry]) -> SubpackIdentity {
    let paths: Vec<RelPath> = entries.iter().map(|e| e.path.clone()).collect();
    let decisions = default_subpacks(&paths)
        .into_iter()
        .map(|(folder, slug)| FolderDecision {
            signal: if folder == ROOT_FOLDER {
                SubpackSignal::Root
            } else {
                SubpackSignal::New
            },
            folder,
            slug,
            best_blob: None,
            best_keys: None,
        })
        .collect();
    SubpackIdentity { decisions }
}

/// Every slug used by any manifest header in `<pack_dir>/releases/` (committed or pending) and by
/// any ledger entry, active or tombstoned.
pub fn slugs_in_use(pack_dir: &Path, ledger: &Ledger) -> Result<BTreeSet<SubpackId>, CoreError> {
    let mut out: BTreeSet<SubpackId> = ledger.entries.iter().map(|e| e.subpack.clone()).collect();
    // `header: None` makes every manifest "pending", i.e. lists them all.
    for (_, _, path) in crate::ledger::write::pending_manifests(pack_dir, None)? {
        let header: ManifestHeader = crate::ledger::write::manifest_header(&path)?;
        out.extend(header.subpacks.into_values());
    }
    Ok(out)
}
