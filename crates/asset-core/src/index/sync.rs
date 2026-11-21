//! `index::sync`: BEGIN IMMEDIATE + per-pack signature check. Owner: WP-17. Contract: implementation-plan §6.
//!
//! [`sync`] brings `index.sqlite3` up to date with the catalog folder (§6 [H8]):
//!
//! 1. Without any write lock, read the stored per-pack signatures and compute the on-disk ones
//!    (`packs.catalog_sig`); stop when nothing differs.
//! 2. Compute the new rows of the changed packs (reads catalog files only, never asset files).
//! 3. `BEGIN IMMEDIATE`; re-read the stored signatures of the affected packs and the epoch. When
//!    another writer got there first, drop the work and start again once; a second failure is an
//!    error (`Other`).
//! 4. Replace the changed packs, delete the vanished ones, bump `meta.generation` in the same
//!    transaction, commit.
//!
//! A missing, corrupt, empty or `rebuild`-migrated database is rebuilt from the catalog instead
//! (temp file + rename, new epoch). Syncs hold a shared advisory lock beside the index and a
//! rebuild holds it exclusively, so a rebuild's rename never discards a sync's commit.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use rusqlite::{Connection, ErrorCode, TransactionBehavior};

use crate::error::CoreError;
use crate::paths::Roots;

use super::build::{self, PackRows};
use super::schema::{self, INDEX_MIGRATIONS};

#[derive(Clone, Debug, Default)]
pub struct SyncReport {
    /// This call wrote to the index (an incremental apply or a rebuild).
    pub applied: bool,
    pub rebuilt: bool,
    /// Another writer won the race once; the work was dropped and redone.
    pub retried: bool,
    pub packs_updated: Vec<String>,
    pub packs_removed: Vec<String>,
    pub taxonomy_changed: bool,
    pub epoch: String,
    pub generation: i64,
    /// Packs that could not be read (slug, message). Their stored rows are left as they were.
    pub errors: Vec<(String, String)>,
    /// Inconsistencies skipped while reading (slug-prefixed).
    pub warnings: Vec<String>,
}

type Hook = Box<dyn Fn(u32) + Send + Sync>;

/// Options for [`sync_with`].
#[derive(Default)]
pub struct SyncOptions {
    /// Pack roots of this machine. With them, reference-bearing files that have no cached
    /// references are re-read (hash-checked) and the cache is created if it is missing; without,
    /// the cache is only read and misses become warnings.
    pub roots: Option<Roots>,
    /// Test hook: runs after the new rows are computed and before `BEGIN IMMEDIATE`, with the
    /// attempt number (0, then 1 after a lost race). Lets a test hold two syncs at the same point.
    pub before_apply: Option<Hook>,
}

/// Bring the index at `db` up to date with the catalog at `catalog`.
pub fn sync(catalog: &Path, db: &Path) -> Result<SyncReport, CoreError> {
    sync_with(catalog, db, &SyncOptions::default())
}

pub fn sync_with(catalog: &Path, db: &Path, opts: &SyncOptions) -> Result<SyncReport, CoreError> {
    if let Some(dir) = db.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    if probe(db)? == DbState::NeedsRebuild {
        let x = build::lock_exclusive(db)?;
        // Another process may have rebuilt it while this one waited for the lock.
        if probe(db)? == DbState::NeedsRebuild {
            let r = build::rebuild_locked_with(catalog, db, opts.roots.as_ref())?;
            drop(x);
            return Ok(SyncReport {
                applied: true,
                rebuilt: true,
                epoch: r.epoch,
                generation: r.generation,
                errors: r.errors,
                warnings: r.warnings,
                ..SyncReport::default()
            });
        }
        drop(x);
    }
    let _shared = build::lock_shared(db)?;
    incremental(catalog, db, opts)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DbState {
    Ready,
    NeedsRebuild,
}

fn is_corrupt(e: &CoreError) -> bool {
    matches!(
        e,
        CoreError::Db(rusqlite::Error::SqliteFailure(f, _))
            if matches!(f.code, ErrorCode::NotADatabase | ErrorCode::DatabaseCorrupt)
    )
}

/// Decide, without writing, whether `db` can be synced in place. A database newer than this
/// build is an error: it is never overwritten.
fn probe(db: &Path) -> Result<DbState, CoreError> {
    if !db.exists() {
        return Ok(DbState::NeedsRebuild);
    }
    let check = || -> Result<DbState, CoreError> {
        let conn = schema::open_writer(db)?;
        let v = schema::user_version(&conn)?;
        if v == 0 {
            return Ok(DbState::NeedsRebuild);
        }
        let plan = schema::plan(v, INDEX_MIGRATIONS, &db.display().to_string())?;
        if plan.rebuild {
            return Ok(DbState::NeedsRebuild);
        }
        // Before a pending in-place migration the meta table may not exist yet.
        if plan.current < plan.target {
            return Ok(DbState::Ready);
        }
        Ok(if schema::read_meta(&conn)?.is_none() {
            DbState::NeedsRebuild
        } else {
            DbState::Ready
        })
    };
    match check() {
        Err(e) if is_corrupt(&e) => Ok(DbState::NeedsRebuild),
        other => other,
    }
}

struct Stored {
    meta: schema::Meta,
    sigs: HashMap<String, String>,
}

fn read_stored(conn: &Connection) -> Result<Stored, CoreError> {
    let meta = schema::read_meta(conn)?
        .ok_or_else(|| CoreError::other("index has no meta row; rebuild it"))?;
    let mut st = conn.prepare("SELECT slug, catalog_sig FROM packs")?;
    let sigs = st
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
        .collect::<Result<HashMap<_, _>, _>>()?;
    Ok(Stored { meta, sigs })
}

/// Whether the stored signature of `slug` still matches the catalog (`base`, the stat signature)
/// and the cache (the marker, see [`build::full_signature`]), with the analysis marker in `mode`
/// (§19.26.11). In backfill mode the rows an unchanged pack's marker counted are appended to
/// `claims.backfill`; in claimed mode the pack's claims without a row to `claims.orphans`.
fn pack_unchanged(
    index: &Connection,
    cache: Option<&Connection>,
    slug: &str,
    stored: Option<&String>,
    base: &str,
    mode: schema::ClaimsMode,
    acc: &mut Claims,
) -> Result<bool, CoreError> {
    let Some(stored) = stored else {
        return Ok(false);
    };
    if !stored.starts_with(base) {
        return Ok(false);
    }
    let mut claims = Vec::new();
    let (n, a) = match cache {
        Some(c) => (
            build::count_cached_refs(index, c, slug)?,
            build::count_cached_analysis_full(
                index,
                c,
                slug,
                mode,
                Some(&mut claims),
                Some(&mut acc.orphans),
            )?,
        ),
        None => (0, (0, 0)),
    };
    let same = *stored == build::full_signature_v5(base, n, a);
    if same {
        acc.backfill.append(&mut claims);
    }
    Ok(same)
}

/// The claims bookkeeping of one sync attempt (§19.26.11): what the backfill read, whether
/// every pack of the catalog had its marker computed, and the claims read whose row is gone
/// (FE-8 L3).
struct Claims {
    backfill: Vec<schema::ClaimRow>,
    complete: bool,
    orphans: Vec<schema::ClaimRow>,
}

impl Claims {
    fn finish(
        self,
        cache: Option<&Connection>,
        mode: schema::ClaimsMode,
        removed: &[String],
        report: &mut SyncReport,
    ) {
        if let Some(c) = cache {
            report.warnings.extend(build::finish_claims(
                c,
                mode,
                &self.backfill,
                self.complete,
                removed,
                &self.orphans,
            ));
        }
    }
}

fn incremental(catalog: &Path, db: &Path, opts: &SyncOptions) -> Result<SyncReport, CoreError> {
    let mut conn = schema::open_writer(db)?;
    schema::migrate(&mut conn, INDEX_MIGRATIONS, &db.display().to_string())?;
    // An index built before §19.25.9 item 2 gains the foreign-key child indexes here, before any
    // pack is deleted or replaced.
    schema::ensure_fk_indexes(&conn)?;
    let cache_path = schema::cache_path_for(db);
    let cache = if cache_path.exists() || opts.roots.is_some() {
        schema::open_cache(&cache_path).ok()
    } else {
        None
    };
    // §19.26.11: the analysis marker mode, read once for every pack of this sync.
    let mode = cache
        .as_ref()
        .map_or(schema::ClaimsMode::Backfill, schema::claims_mode);

    let mut retried = false;
    for attempt in 0..2u32 {
        // 1. Stored state and on-disk signatures, no write lock.
        let stored = {
            let tx = conn.unchecked_transaction()?;
            read_stored(&tx)?
        };
        let mut disk: BTreeMap<String, String> = BTreeMap::new();
        for slug in build::list_pack_slugs(catalog)? {
            if let Some(sig) = build::pack_signature(catalog, &slug)? {
                disk.insert(slug, sig);
            }
        }
        let removed: Vec<String> = {
            let mut v: Vec<String> = stored
                .sigs
                .keys()
                .filter(|k| !disk.contains_key(*k))
                .cloned()
                .collect();
            v.sort();
            v
        };
        let mut claims = Claims {
            backfill: Vec::new(),
            complete: true,
            orphans: Vec::new(),
        };
        let mut changed: Vec<&String> = Vec::new();
        for (slug, base) in &disk {
            if !pack_unchanged(
                &conn,
                cache.as_ref(),
                slug,
                stored.sigs.get(slug),
                base,
                mode,
                &mut claims,
            )? {
                changed.push(slug);
            }
        }
        let tax_sig = build::taxonomy_signature(catalog)?;
        let tax_changed = tax_sig != stored.meta.taxonomy_sig;

        let mut report = SyncReport {
            retried,
            epoch: stored.meta.epoch.clone(),
            generation: stored.meta.generation,
            ..SyncReport::default()
        };
        if changed.is_empty() && removed.is_empty() && !tax_changed {
            claims.finish(cache.as_ref(), mode, &[], &mut report);
            return Ok(report);
        }

        // 2. New rows of the changed packs.
        let mut loaded: Vec<PackRows> = Vec::new();
        for slug in changed {
            match build::load_pack_mode(
                catalog,
                slug,
                &disk[slug],
                cache.as_ref(),
                opts.roots.as_ref(),
                mode,
            ) {
                Ok(Some(mut rows)) => {
                    report.warnings.extend(rows.warnings.iter().cloned());
                    claims.orphans.append(&mut rows.orphan_claims);
                    loaded.push(rows);
                }
                Ok(None) => {}
                Err(e) => {
                    claims.complete = false;
                    report.errors.push((slug.clone(), e.to_string()));
                }
            }
        }
        if loaded.is_empty() && removed.is_empty() && !tax_changed {
            claims.finish(cache.as_ref(), mode, &[], &mut report);
            return Ok(report); // nothing readable to apply
        }
        if let Some(h) = &opts.before_apply {
            h(attempt);
        }

        // 3. Write lock, then re-check what this work was computed from.
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute_batch("PRAGMA defer_foreign_keys = ON")?;
        let now = read_stored(&tx)?;
        let affected = loaded
            .iter()
            .map(|r| r.slug().to_owned())
            .chain(removed.iter().cloned());
        let mut lost = now.meta.epoch != stored.meta.epoch
            || (tax_changed && now.meta.taxonomy_sig != stored.meta.taxonomy_sig);
        for slug in affected {
            lost |= now.sigs.get(&slug) != stored.sigs.get(&slug);
        }
        if lost {
            drop(tx); // rollback: another writer changed what this work was built on
            if attempt == 0 {
                retried = true;
                continue;
            }
            return Err(CoreError::other(
                "the index changed under the sync twice; run it again",
            ));
        }

        // 4. Apply and bump the generation in the same transaction.
        for slug in &removed {
            build::delete_pack(&tx, slug)?;
            report.packs_removed.push(slug.clone());
        }
        // Each pack in its own SAVEPOINT: one that fails (a handle another pack owns, a constraint)
        // is reported and keeps its old rows; the others are applied.
        let mut wrote = !removed.is_empty();
        for rows in &mut loaded {
            match build::apply_pack_isolated(&tx, rows, true) {
                Ok(()) => {
                    report.packs_updated.push(rows.slug().to_owned());
                    claims.backfill.append(&mut rows.claims);
                    wrote = true;
                }
                Err(e) => {
                    claims.complete = false;
                    report.errors.push((rows.slug().to_owned(), e.to_string()));
                }
            }
        }
        if !wrote && !tax_changed {
            return Ok(report); // nothing applied: no generation bump; the tx rolls back on drop
        }
        if tax_changed {
            tx.execute(
                "UPDATE meta SET taxonomy_sig = ?1, taxonomy_version = ?2 WHERE id = 1",
                rusqlite::params![tax_sig, build::taxonomy_version(catalog)],
            )?;
        }
        tx.execute(
            "UPDATE meta SET generation = generation + 1, built_at = ?1 WHERE id = 1",
            [schema::unix_now()],
        )?;
        report.generation = now.meta.generation + 1;
        report.epoch = now.meta.epoch.clone();
        report.applied = true;
        report.taxonomy_changed = tax_changed;
        report.retried = retried;
        tx.commit()?;
        claims.finish(cache.as_ref(), mode, &removed, &mut report);
        return Ok(report);
    }
    unreachable!("the loop returns on both attempts")
}
