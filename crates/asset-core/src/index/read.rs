//! Read helpers over an open index connection, so callers never write SQL. Owner: WP-23.
//! Contract: implementation-plan §6 (schema), §10 (`get_asset`, `list_packs`).
//!
//! Results are plain structs; the catalog crate turns them into DTOs. Everything stored in the
//! index came from asset files and is data. Nothing here builds an absolute path.

use std::collections::BTreeMap;
use std::path::Path;

use rusqlite::{params, Connection, OptionalExtension};

use super::build::{packs_dir, LEDGER_NAME};
use crate::error::CoreError;
use crate::ledger::Ledger;
use crate::search::catalog::AssetHit;
use crate::search::related::KitMembership;
use crate::types::{AssetId, Handle, Status};

/// One file of an asset: a representation (`via` empty) or a companion.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileRecord {
    pub format: String,
    /// Pack-relative path.
    pub rel: String,
    pub size: u64,
    /// `b3:...` content hash as stored.
    pub hash: String,
    /// How a companion was found (`ref`, `sibling`, `rule`); empty for representations.
    pub via: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TagRecord {
    pub tag: String,
    pub source: String,
    pub confidence: Option<f64>,
    pub provisional: bool,
}

/// Everything the index holds for one asset.
#[derive(Clone, Debug, PartialEq)]
pub struct AssetRecord {
    pub id: String,
    pub handle: String,
    /// The old handle the caller asked for, when it is no longer current.
    pub redirected_from: Option<String>,
    pub name: String,
    pub kind: String,
    pub media: String,
    pub category: Option<String>,
    pub status: Status,
    pub first_seen: String,
    pub last_seen: String,
    pub changed_in: Option<String>,
    pub pack: String,
    pub subpack: Option<String>,
    pub license: Option<String>,
    /// Current release of the owning pack (empty when none).
    pub release: String,
    /// Representations ordered by format.
    pub reps: Vec<FileRecord>,
    /// Companions ordered by (format, path).
    pub companions: Vec<FileRecord>,
    /// Ordered by (tag, source).
    pub tags: Vec<TagRecord>,
    /// Ordered by (name, value).
    pub facets: Vec<(String, String)>,
    /// Filled by [`crate::search::related::kit_memberships`]; empty here.
    pub kits: Vec<KitMembership>,
}

impl AssetRecord {
    /// Companions grouped by representation format.
    pub fn companions_by_format(&self) -> BTreeMap<String, Vec<&FileRecord>> {
        let mut m: BTreeMap<String, Vec<&FileRecord>> = BTreeMap::new();
        for c in &self.companions {
            m.entry(c.format.clone()).or_default().push(c);
        }
        m
    }

    /// Facets grouped by name.
    pub fn facets_by_name(&self) -> BTreeMap<String, Vec<String>> {
        let mut m: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (n, v) in &self.facets {
            m.entry(n.clone()).or_default().push(v.clone());
        }
        m
    }
}

/// One pack row for `list_packs`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackRecord {
    pub slug: String,
    pub title: String,
    pub publisher: Option<String>,
    pub license: Option<String>,
    pub commit_to_repo: bool,
    /// Current release (empty when none).
    pub release: String,
    /// Active assets.
    pub assets: usize,
    /// Whether this machine has the pack folder (supplied by the caller).
    pub available: bool,
}

fn to_usize(v: i64) -> usize {
    usize::try_from(v).unwrap_or(0)
}

/// Resolve an asset ID or any handle ever issued to `(asset id, redirected_from)`.
/// `Invalid` when `key` is neither shaped like an ID nor like a handle; `None` when unknown.
pub fn resolve_key(
    conn: &Connection,
    key: &str,
) -> Result<Option<(String, Option<String>)>, CoreError> {
    let key = key.trim();
    if key.parse::<AssetId>().is_err() && key.parse::<Handle>().is_err() {
        return Err(CoreError::invalid(format!(
            "{:?} is neither an asset ID (ast_xxxxxxxx) nor a handle (pack/alias/name)",
            key.chars().take(120).collect::<String>()
        )));
    }
    if key.starts_with("ast_") {
        let id: Option<String> = conn
            .query_row("SELECT id FROM assets WHERE id = ?1", [key], |r| r.get(0))
            .optional()?;
        return Ok(id.map(|i| (i, None)));
    }
    let row: Option<(String, i64)> = conn
        .query_row(
            "SELECT asset_id, current FROM handles WHERE handle = ?1",
            [key],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    Ok(row.map(|(id, cur)| (id, (cur == 0).then(|| key.to_owned()))))
}

fn parse_status(s: &str) -> Result<Status, CoreError> {
    match s {
        "active" => Ok(Status::Active),
        "tombstoned" => Ok(Status::Tombstoned),
        other => Err(CoreError::invalid(format!(
            "unknown asset status {other:?}"
        ))),
    }
}

/// `get_asset` data for an ID or a handle (current or old; an old one sets `redirected_from`).
/// `Ok(None)` when unknown. A tombstoned asset has no file rows: see [`tombstone_files`].
pub fn get_asset(conn: &Connection, key: &str) -> Result<Option<AssetRecord>, CoreError> {
    let Some((id, redirected_from)) = resolve_key(conn, key)? else {
        return Ok(None);
    };
    let head = conn
        .query_row(
            "SELECT a.handle, a.name, a.kind, a.media, a.category, a.status, a.first_seen, a.last_seen, \
                    a.changed_in, p.slug, p.license_id, COALESCE(p.current_release, ''), s.slug \
             FROM assets a JOIN packs p ON p.id = a.pack_id LEFT JOIN subpacks s ON s.id = a.subpack_id \
             WHERE a.id = ?1",
            [id.as_str()],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, Option<String>>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, String>(7)?,
                    r.get::<_, Option<String>>(8)?,
                    r.get::<_, String>(9)?,
                    r.get::<_, Option<String>>(10)?,
                    r.get::<_, String>(11)?,
                    r.get::<_, Option<String>>(12)?,
                ))
            },
        )
        .optional()?;
    let Some(h) = head else { return Ok(None) };
    let mut rec = AssetRecord {
        id: id.clone(),
        handle: h.0,
        redirected_from,
        name: h.1,
        kind: h.2,
        media: h.3,
        category: h.4,
        status: parse_status(&h.5)?,
        first_seen: h.6,
        last_seen: h.7,
        changed_in: h.8,
        pack: h.9,
        license: h.10,
        release: h.11,
        subpack: h.12,
        reps: Vec::new(),
        companions: Vec::new(),
        tags: Vec::new(),
        facets: Vec::new(),
        kits: Vec::new(),
    };

    let mut st = conn.prepare(
        "SELECT r.format, f.rel_path, f.size, f.hash FROM representations r \
         JOIN files f ON f.id = r.file_id WHERE r.asset_id = ?1 ORDER BY r.format",
    )?;
    let rows = st.query_map([id.as_str()], |r| {
        Ok(FileRecord {
            format: r.get(0)?,
            rel: r.get(1)?,
            size: u64::try_from(r.get::<_, i64>(2)?).unwrap_or(0),
            hash: r.get(3)?,
            via: String::new(),
        })
    })?;
    for r in rows {
        rec.reps.push(r?);
    }
    let mut st = conn.prepare(
        "SELECT c.format, f.rel_path, f.size, f.hash, c.via FROM companions c \
         JOIN files f ON f.id = c.file_id WHERE c.asset_id = ?1 ORDER BY c.format, f.rel_path",
    )?;
    let rows = st.query_map([id.as_str()], |r| {
        Ok(FileRecord {
            format: r.get(0)?,
            rel: r.get(1)?,
            size: u64::try_from(r.get::<_, i64>(2)?).unwrap_or(0),
            hash: r.get(3)?,
            via: r.get(4)?,
        })
    })?;
    for r in rows {
        rec.companions.push(r?);
    }
    let mut st = conn.prepare(
        "SELECT tag, source, confidence, provisional FROM tags WHERE asset_id = ?1 ORDER BY tag, source",
    )?;
    let rows = st.query_map([id.as_str()], |r| {
        Ok(TagRecord {
            tag: r.get(0)?,
            source: r.get(1)?,
            confidence: r.get(2)?,
            provisional: r.get::<_, i64>(3)? != 0,
        })
    })?;
    for r in rows {
        rec.tags.push(r?);
    }
    let mut st =
        conn.prepare("SELECT name, value FROM facets WHERE asset_id = ?1 ORDER BY name, value")?;
    let rows = st.query_map([id.as_str()], |r| Ok((r.get(0)?, r.get(1)?)))?;
    for r in rows {
        rec.facets.push(r?);
    }
    Ok(Some(rec))
}

/// IDs per statement of [`get_assets_files`] (well under SQLite's bound-parameter limit).
const MANY_CHUNK: usize = 500;

/// The head row, representations and companions of many assets by ID, in one pass over an open
/// connection (FE-7 M4: `get_cards` versions for up to 2,000 cards): three statements per 500
/// IDs instead of six per asset. Tags, facets and kits are left empty, and an old handle is not
/// followed; otherwise each record is what [`get_asset`] returns. `None` for an unknown ID.
pub fn get_assets_files(
    conn: &Connection,
    ids: &[&str],
) -> Result<Vec<Option<AssetRecord>>, CoreError> {
    let mut out: Vec<Option<AssetRecord>> = vec![None; ids.len()];
    let mut at: std::collections::HashMap<&str, Vec<usize>> = std::collections::HashMap::new();
    for (i, id) in ids.iter().enumerate() {
        at.entry(*id).or_default().push(i);
    }
    let unique: Vec<&str> = {
        let mut u: Vec<&str> = at.keys().copied().collect();
        u.sort_unstable();
        u
    };
    let mut recs: std::collections::HashMap<String, AssetRecord> = std::collections::HashMap::new();
    for chunk in unique.chunks(MANY_CHUNK) {
        let marks = vec!["?"; chunk.len()].join(",");
        let mut st = conn.prepare(&format!(
            "SELECT a.id, a.handle, a.name, a.kind, a.media, a.category, a.status, a.first_seen, \
                    a.last_seen, a.changed_in, p.slug, p.license_id, COALESCE(p.current_release, ''), \
                    s.slug \
             FROM assets a JOIN packs p ON p.id = a.pack_id \
             LEFT JOIN subpacks s ON s.id = a.subpack_id WHERE a.id IN ({marks})"
        ))?;
        let rows = st.query_map(rusqlite::params_from_iter(chunk.iter()), |r| {
            Ok((
                r.get::<_, String>(0)?,
                AssetRecord {
                    id: r.get(0)?,
                    handle: r.get(1)?,
                    redirected_from: None,
                    name: r.get(2)?,
                    kind: r.get(3)?,
                    media: r.get(4)?,
                    category: r.get(5)?,
                    status: Status::Active,
                    first_seen: r.get(7)?,
                    last_seen: r.get(8)?,
                    changed_in: r.get(9)?,
                    pack: r.get(10)?,
                    license: r.get(11)?,
                    release: r.get(12)?,
                    subpack: r.get(13)?,
                    reps: Vec::new(),
                    companions: Vec::new(),
                    tags: Vec::new(),
                    facets: Vec::new(),
                    kits: Vec::new(),
                },
                r.get::<_, String>(6)?,
            ))
        })?;
        for row in rows {
            let (id, mut rec, status) = row?;
            rec.status = parse_status(&status)?;
            recs.insert(id, rec);
        }
        let mut st = conn.prepare(&format!(
            "SELECT r.asset_id, r.format, f.rel_path, f.size, f.hash FROM representations r \
             JOIN files f ON f.id = r.file_id WHERE r.asset_id IN ({marks}) \
             ORDER BY r.asset_id, r.format"
        ))?;
        let rows = st.query_map(rusqlite::params_from_iter(chunk.iter()), |r| {
            Ok((
                r.get::<_, String>(0)?,
                FileRecord {
                    format: r.get(1)?,
                    rel: r.get(2)?,
                    size: u64::try_from(r.get::<_, i64>(3)?).unwrap_or(0),
                    hash: r.get(4)?,
                    via: String::new(),
                },
            ))
        })?;
        for row in rows {
            let (id, f) = row?;
            if let Some(rec) = recs.get_mut(&id) {
                rec.reps.push(f);
            }
        }
        let mut st = conn.prepare(&format!(
            "SELECT c.asset_id, c.format, f.rel_path, f.size, f.hash, c.via FROM companions c \
             JOIN files f ON f.id = c.file_id WHERE c.asset_id IN ({marks}) \
             ORDER BY c.asset_id, c.format, f.rel_path"
        ))?;
        let rows = st.query_map(rusqlite::params_from_iter(chunk.iter()), |r| {
            Ok((
                r.get::<_, String>(0)?,
                FileRecord {
                    format: r.get(1)?,
                    rel: r.get(2)?,
                    size: u64::try_from(r.get::<_, i64>(3)?).unwrap_or(0),
                    hash: r.get(4)?,
                    via: r.get(5)?,
                },
            ))
        })?;
        for row in rows {
            let (id, f) = row?;
            if let Some(rec) = recs.get_mut(&id) {
                rec.companions.push(f);
            }
        }
    }
    for (id, idx) in at {
        if let Some(rec) = recs.get(id) {
            for i in idx {
                out[i] = Some(rec.clone());
            }
        }
    }
    Ok(out)
}

/// The query of [`unresolved_obj_maps`] for `n` asset IDs.
///
/// `+fr.target_file_id`: the join must never be driven from `idx_file_refs_target` (§19.25.9 item
/// 2), whose `IS NULL` range holds every unresolved reference of the index; it starts from the
/// asked assets' companions (WP-75: 0.3 ms instead of 120 ms for 200 OBJ assets of 44k).
fn obj_maps_sql(n: usize) -> String {
    let marks = vec!["?"; n].join(",");
    format!(
        "SELECT c.asset_id, f.rel_path, fr.raw FROM companions c \
         JOIN files f ON f.id = c.file_id JOIN file_refs fr ON fr.file_id = c.file_id \
         WHERE c.asset_id IN ({marks}) AND c.format = 'obj' AND fr.rel = 'mtl-map' \
           AND +fr.target_file_id IS NULL AND fr.embedded = 0 \
         ORDER BY c.asset_id, f.rel_path, fr.ord"
    )
}

/// Unresolved MTL map references of OBJ assets (FE-7 D2): per asset ID, `(MTL path, name as
/// written)` for every `mtl-map` row of the asset's `obj` companions that has no target and is
/// not embedded, ordered by MTL path and position. Pack-specific: the rows come from the pack's
/// own files, never from content-addressed analysis rows.
pub fn unresolved_obj_maps(
    conn: &Connection,
    ids: &[&str],
) -> Result<std::collections::HashMap<String, Vec<(String, String)>>, CoreError> {
    let mut out: std::collections::HashMap<String, Vec<(String, String)>> =
        std::collections::HashMap::new();
    for chunk in ids.chunks(MANY_CHUNK) {
        let mut st = conn.prepare(&obj_maps_sql(chunk.len()))?;
        let rows = st.query_map(rusqlite::params_from_iter(chunk.iter()), |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?;
        for row in rows {
            let (id, mtl, raw) = row?;
            out.entry(id).or_default().push((mtl, raw));
        }
    }
    Ok(out)
}

/// `(representations, companions)` of a tombstoned asset.
pub type TombstoneFiles = (Vec<FileRecord>, Vec<FileRecord>);

/// The last known representations and companions of a tombstoned asset, from its ledger line
/// (the index keeps no file rows for it). `size` is 0 (unknown). `None` when the ledger has no
/// such entry. Reads `<catalog>/packs/<pack>/assets.ndjson`.
pub fn tombstone_files(
    catalog_dir: &Path,
    rec: &AssetRecord,
) -> Result<Option<TombstoneFiles>, CoreError> {
    let path = packs_dir(catalog_dir).join(&rec.pack).join(LEDGER_NAME);
    let ledger = Ledger::read(&path)?;
    let Some(e) = ledger.entries.iter().find(|e| e.id.as_str() == rec.id) else {
        return Ok(None);
    };
    let reps = e
        .reps
        .iter()
        .map(|(f, lf)| FileRecord {
            format: f.clone(),
            rel: lf.p.clone(),
            size: 0,
            hash: lf.h.to_string(),
            via: String::new(),
        })
        .collect();
    let mut comps = Vec::new();
    for (f, v) in &e.companions {
        for c in v {
            comps.push(FileRecord {
                format: f.clone(),
                rel: c.p.clone(),
                size: 0,
                hash: c.h.to_string(),
                via: c.via.clone(),
            });
        }
    }
    Ok(Some((reps, comps)))
}

/// `list_packs`: every pack, by slug, with its current release and active-asset count.
/// `available` says whether this machine has a pack's folder.
pub fn list_packs(
    conn: &Connection,
    available: impl Fn(&str) -> bool,
) -> Result<Vec<PackRecord>, CoreError> {
    let mut st = conn.prepare(
        "SELECT p.slug, p.title, p.publisher, p.license_id, p.commit_to_repo, \
                COALESCE(p.current_release, ''), \
                (SELECT count(*) FROM assets a WHERE a.pack_id = p.id AND a.status = 'active') \
         FROM packs p ORDER BY p.slug",
    )?;
    let rows = st.query_map([], |r| {
        Ok(PackRecord {
            slug: r.get(0)?,
            title: r.get(1)?,
            publisher: r.get(2)?,
            license: r.get(3)?,
            commit_to_repo: r.get::<_, i64>(4)? != 0,
            release: r.get(5)?,
            assets: to_usize(r.get::<_, i64>(6)?),
            available: false,
        })
    })?;
    let mut out = Vec::new();
    for r in rows {
        let mut p = r?;
        p.available = available(&p.slug);
        out.push(p);
    }
    Ok(out)
}

/// Whether a pack with this slug is indexed.
pub fn pack_exists(conn: &Connection, slug: &str) -> Result<bool, CoreError> {
    Ok(conn
        .query_row("SELECT 1 FROM packs WHERE slug = ?1", [slug], |_| Ok(()))
        .optional()?
        .is_some())
}

/// One active asset with a rig signature (contract v5 §19.24.2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RigRow {
    pub id: String,
    /// `rig:<hex>` as stored in `assets.rig`.
    pub rig: String,
    pub kind: String,
}

/// Active assets whose `rig` is not null (contract v5 §19.24.2), for `asset_catalog::rig`.
/// Ordered by `rig`, then ID.
pub fn rig_rows(conn: &Connection) -> Result<Vec<RigRow>, CoreError> {
    let mut st = conn.prepare(
        "SELECT id, rig, kind FROM assets WHERE status = 'active' AND rig IS NOT NULL \
         ORDER BY rig, id",
    )?;
    let rows = st.query_map([], |r| {
        Ok(RigRow {
            id: r.get(0)?,
            rig: r.get(1)?,
            kind: r.get(2)?,
        })
    })?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

/// Asset-level hits (no match info) for `ids`, in the order given; unknown IDs are skipped.
pub fn asset_hits(conn: &Connection, ids: &[String]) -> Result<Vec<AssetHit>, CoreError> {
    let mut head = conn.prepare(
        "SELECT a.id, a.handle, a.name, a.kind, a.media, p.slug, s.slug, a.category, a.status \
         FROM assets a JOIN packs p ON p.id = a.pack_id LEFT JOIN subpacks s ON s.id = a.subpack_id \
         WHERE a.id = ?1",
    )?;
    let mut tags =
        conn.prepare("SELECT DISTINCT tag FROM tags WHERE asset_id = ?1 ORDER BY tag")?;
    let mut fmts =
        conn.prepare("SELECT format FROM representations WHERE asset_id = ?1 ORDER BY format")?;
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        let row = head
            .query_row(params![id], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, Option<String>>(6)?,
                    r.get::<_, Option<String>>(7)?,
                    r.get::<_, String>(8)?,
                ))
            })
            .optional()?;
        let Some(h) = row else { continue };
        let t: Vec<String> = tags
            .query_map([id], |r| r.get(0))?
            .collect::<Result<_, _>>()?;
        let f: Vec<String> = fmts
            .query_map([id], |r| r.get(0))?
            .collect::<Result<_, _>>()?;
        out.push(AssetHit {
            id: h.0,
            handle: h.1,
            name: h.2,
            kind: h.3,
            media: h.4,
            pack: h.5,
            subpack: h.6,
            category: h.7,
            tags: t,
            formats: f,
            status: parse_status(&h.8)?,
            matched: None,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// WP-75: with the §19.25.9 item 2 index on `file_refs(target_file_id)`, the OBJ map query
    /// still starts from the asked assets' companions, not from every unresolved reference.
    #[test]
    fn obj_maps_query_starts_from_the_companions() {
        let mut conn = Connection::open_in_memory().unwrap();
        crate::index::schema::migrate(&mut conn, crate::index::schema::INDEX_MIGRATIONS, "t")
            .unwrap();
        crate::index::schema::ensure_fk_indexes(&conn).unwrap();
        let plan: Vec<String> = conn
            .prepare(&format!("EXPLAIN QUERY PLAN {}", obj_maps_sql(3)))
            .unwrap()
            .query_map(["a", "b", "c"], |r| r.get::<_, String>(3))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert!(
            plan[0].starts_with("SEARCH c USING COVERING INDEX"),
            "{plan:?}"
        );
        assert!(
            !plan.iter().any(|p| p.contains("idx_file_refs_target")),
            "{plan:?}"
        );
        assert!(unresolved_obj_maps(&conn, &["a"]).unwrap().is_empty());
    }
}
