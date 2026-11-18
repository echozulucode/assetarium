//! find_related queries. Owner: WP-23. Contract: implementation-plan §10.
//!
//! Modes: `family` (same pack, sub-pack and media; name equal after removing colour and variant
//! tokens), `kit` (members of the kits that list the asset), `subpack` (the rest of its
//! sub-pack), `rig` (Phase 4). Results are active assets, never the asset itself.

use std::collections::HashSet;
use std::path::Path;
use std::str::FromStr;

use rusqlite::{params, Connection, OptionalExtension};

use crate::error::CoreError;
use crate::index::read::{asset_hits, resolve_key};
use crate::rules::{Family, RulePack, RulePacks};
use crate::search::catalog::AssetHit;
use crate::search::lists::load_pack_kits;

/// Default `limit` (§10).
pub const DEFAULT_RELATED_LIMIT: usize = 24;
/// Largest `limit` (§10).
pub const MAX_RELATED_LIMIT: usize = 50;
/// Returned for `rig` until Phase 4.
pub const RIG_NOT_AVAILABLE: &str = "find_related mode rig is not available before Phase 4";

/// Colour words of taxonomy v1 (§12.1 `facets.colour`), plus `gray`.
const COLOUR_WORDS: &[&str] = &[
    "red", "orange", "yellow", "green", "blue", "purple", "pink", "brown", "black", "white",
    "grey", "gray", "beige",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RelatedMode {
    Family,
    Kit,
    Subpack,
    Rig,
}

impl RelatedMode {
    pub fn as_str(self) -> &'static str {
        match self {
            RelatedMode::Family => "family",
            RelatedMode::Kit => "kit",
            RelatedMode::Subpack => "subpack",
            RelatedMode::Rig => "rig",
        }
    }
}

impl FromStr for RelatedMode {
    type Err = CoreError;
    fn from_str(s: &str) -> Result<Self, CoreError> {
        match s.trim().to_ascii_lowercase().as_str() {
            "family" => Ok(Self::Family),
            "kit" => Ok(Self::Kit),
            "subpack" => Ok(Self::Subpack),
            "rig" => Ok(Self::Rig),
            other => Err(CoreError::invalid(format!(
                "unknown mode {:?}; use family, kit, subpack or rig",
                other.chars().take(32).collect::<String>()
            ))),
        }
    }
}

/// Kit membership of one asset (`AssetDetail.kits`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KitMembership {
    pub kit: String,
    pub role: String,
}

/// What `find_related` needs besides the index: the catalog folder (for `kits.yaml`) and the
/// loaded rule packs (for each pack's `family` keys).
#[derive(Clone, Copy)]
pub struct RelatedContext<'a> {
    pub catalog_dir: &'a Path,
    pub rules: &'a RulePacks,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RelatedHit {
    pub hit: AssetHit,
    /// Why it is related: `family`, `subpack` or `kit <name> (<role>)`.
    pub why: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RelatedResult {
    /// The asset ID asked about (a handle is resolved).
    pub id: String,
    pub mode: RelatedMode,
    pub related: Vec<RelatedHit>,
    /// Related assets before `limit`.
    pub total: usize,
}

// ---------------------------------------------------------------- family key

fn tokens(s: &str) -> Vec<String> {
    s.split(['_', '-', ' ', '.'])
        .filter(|t| !t.is_empty())
        .map(str::to_lowercase)
        .collect()
}

fn is_colour(t: &str) -> bool {
    if COLOUR_WORDS.contains(&t) {
        return true;
    }
    // `colorN` / `colourN` (taxonomy v1 `colorN`).
    ["colour", "color"].iter().any(|p| {
        t.strip_prefix(p)
            .is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()))
    })
}

fn is_variant(t: &str) -> bool {
    (t.len() == 1 && t.as_bytes()[0].is_ascii_alphabetic())
        || (!t.is_empty() && t.bytes().all(|b| b.is_ascii_digit()))
}

/// The family key of an asset name: lower-case tokens, colour tokens removed anywhere, then
/// trailing variant tokens removed (a single letter, a number, or a token sequence listed in the
/// rule pack's `family.strip_suffix_tokens`). Never empty: a name that is all colour/variant
/// tokens keeps its lower-cased tokens.
pub fn family_key(name: &str, family: Option<&Family>) -> String {
    let all = tokens(name);
    if all.is_empty() {
        return name.to_lowercase();
    }
    let suffixes: Vec<Vec<String>> = family
        .map(|f| {
            f.strip_suffix_tokens
                .iter()
                .map(|s| tokens(s))
                .filter(|t| !t.is_empty())
                .collect()
        })
        .unwrap_or_default();
    let mut t: Vec<String> = all.iter().filter(|x| !is_colour(x)).cloned().collect();
    loop {
        if t.len() <= 1 {
            break;
        }
        if let Some(s) = suffixes
            .iter()
            .find(|s| t.len() > s.len() && t.ends_with(s.as_slice()))
        {
            let n = t.len() - s.len();
            t.truncate(n);
            continue;
        }
        if t.last().is_some_and(|l| is_variant(l)) {
            t.pop();
            continue;
        }
        break;
    }
    if t.is_empty() {
        all.join("_")
    } else {
        t.join("_")
    }
}

/// The directory of a representation path with colour-folder segments removed (so the same
/// asset in `Blue/` and `Red/` folders shares it).
fn dir_key(path: &str, colour_folders: &[String]) -> String {
    let mut segs: Vec<&str> = path.split('/').collect();
    segs.pop();
    segs.retain(|s| !colour_folders.iter().any(|c| c.eq_ignore_ascii_case(s)));
    segs.join("/").to_lowercase()
}

// ---------------------------------------------------------------- find_related

/// `find_related` for an asset ID or handle. `limit` must be 1..=[`MAX_RELATED_LIMIT`]
/// (`Limit` otherwise); `rig` is refused with [`RIG_NOT_AVAILABLE`] (`Other`); an unknown asset
/// is `Invalid`.
pub fn find_related(
    conn: &Connection,
    ctx: &RelatedContext<'_>,
    id: &str,
    mode: RelatedMode,
    limit: usize,
) -> Result<RelatedResult, CoreError> {
    if limit == 0 || limit > MAX_RELATED_LIMIT {
        return Err(CoreError::Limit(format!(
            "limit must be 1..={MAX_RELATED_LIMIT}, got {limit}"
        )));
    }
    if mode == RelatedMode::Rig {
        return Err(CoreError::other(RIG_NOT_AVAILABLE));
    }
    let Some((id, _)) = resolve_key(conn, id)? else {
        return Err(CoreError::invalid(format!("no asset {}", id.trim())));
    };
    let base: (i64, Option<i64>, String, String, Option<String>, String) = conn
        .query_row(
            "SELECT a.pack_id, a.subpack_id, a.name, a.media, p.rules, p.slug \
             FROM assets a JOIN packs p ON p.id = a.pack_id WHERE a.id = ?1",
            [id.as_str()],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                ))
            },
        )
        .optional()?
        .ok_or_else(|| CoreError::invalid(format!("no asset {id}")))?;
    let (pack_id, subpack_id, name, media, rules_name, pack_slug) = base;

    // (asset id, why), in result order, before `limit`.
    let found: Vec<(String, String)> = match mode {
        RelatedMode::Family => family_ids(
            conn, ctx, &id, pack_id, subpack_id, &name, &media, rules_name,
        )?,
        RelatedMode::Subpack => {
            let mut st = conn.prepare(
                "SELECT id FROM assets WHERE pack_id = ?1 AND subpack_id IS ?2 AND status = 'active' \
                 AND id <> ?3 ORDER BY path_rank, name, id",
            )?;
            let rows = st.query_map(params![pack_id, subpack_id, id], |r| r.get::<_, String>(0))?;
            let mut v = Vec::new();
            for r in rows {
                v.push((r?, "subpack".to_owned()));
            }
            v
        }
        RelatedMode::Kit => kit_ids(conn, ctx.catalog_dir, &pack_slug, &id)?,
        RelatedMode::Rig => unreachable!("rig returned above"),
    };
    let total = found.len();
    let page: Vec<(String, String)> = found.into_iter().take(limit).collect();
    let ids: Vec<String> = page.iter().map(|(i, _)| i.clone()).collect();
    let hits = asset_hits(conn, &ids)?;
    let mut related = Vec::with_capacity(hits.len());
    for hit in hits {
        let why = page
            .iter()
            .find(|(i, _)| *i == hit.id)
            .map(|(_, w)| w.clone())
            .unwrap_or_default();
        related.push(RelatedHit { hit, why });
    }
    Ok(RelatedResult {
        id,
        mode,
        related,
        total,
    })
}

#[allow(clippy::too_many_arguments)]
fn family_ids(
    conn: &Connection,
    ctx: &RelatedContext<'_>,
    id: &str,
    pack_id: i64,
    subpack_id: Option<i64>,
    name: &str,
    media: &str,
    rules_name: Option<String>,
) -> Result<Vec<(String, String)>, CoreError> {
    // A rule pack that cannot be resolved falls back to the default pack's keys.
    let pack: RulePack = ctx
        .rules
        .resolve(rules_name.as_deref().unwrap_or("default"))
        .unwrap_or_else(|_| RulePack::default_pack());
    let family = pack.family();
    let colour_folders: Vec<String> = family.map(|f| f.colour_folders.clone()).unwrap_or_default();
    let key = family_key(name, family);

    // First representation path of an asset (by format), only needed with colour folders.
    let mut first_rep = conn.prepare(
        "SELECT f.rel_path FROM representations r JOIN files f ON f.id = r.file_id \
         WHERE r.asset_id = ?1 ORDER BY r.format LIMIT 1",
    )?;
    let mut dir_of = |asset: &str| -> Result<String, CoreError> {
        if colour_folders.is_empty() {
            return Ok(String::new());
        }
        let p: Option<String> = first_rep.query_row([asset], |r| r.get(0)).optional()?;
        Ok(p.map(|p| dir_key(&p, &colour_folders)).unwrap_or_default())
    };
    let base_dir = dir_of(id)?;

    let mut st = conn.prepare(
        "SELECT id, name FROM assets WHERE pack_id = ?1 AND subpack_id IS ?2 AND media = ?3 \
         AND status = 'active' AND id <> ?4 ORDER BY name COLLATE NOCASE, name, id",
    )?;
    let rows = st.query_map(params![pack_id, subpack_id, media, id], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })?;
    let mut candidates = Vec::new();
    for r in rows {
        candidates.push(r?);
    }
    let mut out = Vec::new();
    for (cid, cname) in candidates {
        if family_key(&cname, family) != key {
            continue;
        }
        if !colour_folders.is_empty() && dir_of(&cid)? != base_dir {
            continue;
        }
        out.push((cid, "family".to_owned()));
    }
    Ok(out)
}

fn kit_ids(
    conn: &Connection,
    catalog_dir: &Path,
    pack: &str,
    id: &str,
) -> Result<Vec<(String, String)>, CoreError> {
    let mut seen: HashSet<String> = HashSet::new();
    seen.insert(id.to_owned());
    let mut out = Vec::new();
    let mut active = conn.prepare("SELECT 1 FROM assets WHERE id = ?1 AND status = 'active'")?;
    for kit in load_pack_kits(catalog_dir, pack)? {
        if !kit.members.iter().any(|m| m.id == id) {
            continue;
        }
        for m in &kit.members {
            if seen.contains(&m.id) {
                continue;
            }
            // Unknown or tombstoned members are skipped, never an error.
            if active
                .query_row([m.id.as_str()], |_| Ok(()))
                .optional()?
                .is_none()
            {
                continue;
            }
            seen.insert(m.id.clone());
            let role = if m.role.is_empty() {
                String::new()
            } else {
                format!(" ({})", m.role)
            };
            out.push((m.id.clone(), format!("kit {}{role}", kit.kit)));
        }
    }
    Ok(out)
}

/// The kits of the asset's pack that list `id`, with its role in each (`AssetDetail.kits`).
/// Empty when the pack has no `kits.yaml`.
pub fn kit_memberships(
    catalog_dir: &Path,
    pack: &str,
    id: &str,
) -> Result<Vec<KitMembership>, CoreError> {
    let mut out = Vec::new();
    for kit in load_pack_kits(catalog_dir, pack)? {
        for m in kit.members.iter().filter(|m| m.id == id) {
            out.push(KitMembership {
                kit: kit.kit.clone(),
                role: m.role.clone(),
            });
        }
    }
    Ok(out)
}
