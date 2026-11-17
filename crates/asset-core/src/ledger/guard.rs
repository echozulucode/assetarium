//! Ledger guard. Owner: WP-14. Contract: implementation-plan §5.5 (Guard), §3 (handles), I1.
//!
//! Pure checks, no I/O. Writers call them before a ledger is serialized; [`super::write`] calls the
//! ones that need only the previous and next ledger. Violations of the plan's named refusals are
//! `GuardError`s; a malformed ledger (counts, chain) is `CoreError::Invalid`.

use std::collections::{BTreeMap, BTreeSet};

use crate::error::{CoreError, GuardError};
use crate::ledger::write::LedgerSnapshot;
use crate::ledger::{Ledger, LedgerStatus};
use crate::types::{AssetId, BlobHash};

fn guard(e: GuardError) -> CoreError {
    CoreError::Guard(e)
}

/// Every asset ID appears on one line only (`IdOnTwoAssets`).
pub fn check_unique_ids(l: &Ledger) -> Result<(), CoreError> {
    let mut seen = BTreeSet::new();
    for e in &l.entries {
        if !seen.insert(&e.id) {
            return Err(guard(GuardError::IdOnTwoAssets(e.id.clone())));
        }
    }
    Ok(())
}

/// No two active entries share a `(subpack, key)`: the logical key is how reconcile finds an asset
/// again, so a duplicate would make the match ambiguous. Tombstoned entries may reuse a key.
pub fn check_unique_keys(l: &Ledger) -> Result<(), CoreError> {
    let mut seen = BTreeSet::new();
    for e in l
        .entries
        .iter()
        .filter(|e| e.status == LedgerStatus::Active)
    {
        if !seen.insert((&e.subpack, &e.key)) {
            return Err(CoreError::Invalid(format!(
                "ledger key {}/{} is on two active assets",
                e.subpack, e.key
            )));
        }
    }
    Ok(())
}

/// Header `assets`, `active` and `tombstoned` equal what the entries say.
pub fn check_counts(l: &Ledger) -> Result<(), CoreError> {
    let active = l
        .entries
        .iter()
        .filter(|e| e.status == LedgerStatus::Active)
        .count();
    let tomb = l.entries.len() - active;
    let h = &l.header;
    if (h.assets, h.active, h.tombstoned) != (l.entries.len(), active, tomb) {
        return Err(CoreError::Invalid(format!(
            "ledger header counts (assets {}, active {}, tombstoned {}) do not match entries ({}, {}, {})",
            h.assets,
            h.active,
            h.tombstoned,
            l.entries.len(),
            active,
            tomb
        )));
    }
    Ok(())
}

/// Every handle (current or old) belongs to exactly one asset across `next` and `others` (I1), and
/// no asset in `next` carries a handle that another ledger issued to a different asset
/// (`HandleReissued`). `others` are the catalog's other ledgers (and, for a rewrite, nothing else:
/// the previous version of `next` is the same pack and shares its IDs).
pub fn check_handles(next: &Ledger, others: &[&Ledger]) -> Result<(), CoreError> {
    let mut owner: BTreeMap<&str, &AssetId> = BTreeMap::new();
    for l in others {
        for e in &l.entries {
            for h in std::iter::once(&e.handle).chain(&e.old_handles) {
                owner.entry(h.as_str()).or_insert(&e.id);
            }
        }
    }
    let mut mine: BTreeMap<&str, &AssetId> = BTreeMap::new();
    for e in &next.entries {
        for h in std::iter::once(&e.handle).chain(&e.old_handles) {
            if let Some(o) = owner.get(h.as_str()) {
                if **o != e.id {
                    return Err(guard(GuardError::HandleReissued(h.to_string())));
                }
            }
            match mine.insert(h.as_str(), &e.id) {
                Some(o) if *o != e.id => {
                    return Err(guard(GuardError::HandleReissued(h.to_string())));
                }
                _ => {}
            }
        }
    }
    Ok(())
}

/// Handles issued in `prev` stay with their asset: a handle of a previous asset is still on that
/// asset (current or old) in `next` (I1: a handle once issued belongs to its asset forever).
pub fn check_handles_kept(prev: &Ledger, next: &Ledger) -> Result<(), CoreError> {
    let kept: BTreeMap<&AssetId, BTreeSet<&str>> = next
        .entries
        .iter()
        .map(|e| {
            (
                &e.id,
                std::iter::once(e.handle.as_str())
                    .chain(e.old_handles.iter().map(|h| h.as_str()))
                    .collect(),
            )
        })
        .collect();
    for e in &prev.entries {
        // A dropped ID is reported by `check_ids_kept`.
        let Some(k) = kept.get(&e.id) else { continue };
        for h in std::iter::once(&e.handle).chain(&e.old_handles) {
            if !k.contains(h.as_str()) {
                return Err(guard(GuardError::HandleReissued(h.to_string())));
            }
        }
    }
    Ok(())
}

/// Freshly minted IDs are not in any ledger (`IdCollision`), active or tombstoned.
pub fn check_minted_ids(minted: &[AssetId], ledgers: &[&Ledger]) -> Result<(), CoreError> {
    let existing: BTreeSet<&AssetId> = ledgers
        .iter()
        .flat_map(|l| l.entries.iter().map(|e| &e.id))
        .collect();
    match minted.iter().find(|id| existing.contains(id)) {
        Some(id) => Err(guard(GuardError::IdCollision(id.clone()))),
        None => Ok(()),
    }
}

/// No ID of `prev` is missing from `next` (`IdDropped`); removed assets are tombstoned (I1).
pub fn check_ids_kept(prev: &Ledger, next: &Ledger) -> Result<(), CoreError> {
    let have: BTreeSet<&AssetId> = next.entries.iter().map(|e| &e.id).collect();
    match prev.entries.iter().find(|e| !have.contains(&e.id)) {
        Some(e) => Err(guard(GuardError::IdDropped(e.id.clone()))),
        None => Ok(()),
    }
}

/// Header `prev` is the BLAKE3 of the old file, or `None` for a first ledger.
pub fn check_prev_chain(prev: Option<&LedgerSnapshot>, next: &Ledger) -> Result<(), CoreError> {
    let want: Option<BlobHash> = prev.map(|p| p.hash);
    if next.header.prev != want {
        return Err(CoreError::Invalid(format!(
            "ledger header prev is {:?}, expected {:?}",
            next.header.prev.map(|h| h.to_string()),
            want.map(|h| h.to_string())
        )));
    }
    Ok(())
}

/// Checks that need only the ledger itself: unique IDs, unique active keys, header counts.
pub fn check_ledger(l: &Ledger) -> Result<(), CoreError> {
    check_unique_ids(l)?;
    check_unique_keys(l)?;
    check_counts(l)
}

/// All checks `Ledger::write` runs on a rewrite (the on-disk hash check is the writer's, under the
/// lock): internal consistency, chain, no ID dropped, no handle reissued.
pub fn check_transition(prev: Option<&LedgerSnapshot>, next: &Ledger) -> Result<(), CoreError> {
    check_ledger(next)?;
    check_handles(next, &[])?;
    check_prev_chain(prev, next)?;
    if let Some(p) = prev {
        check_ids_kept(&p.ledger, next)?;
        check_handles_kept(&p.ledger, next)?;
    }
    Ok(())
}
