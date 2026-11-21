//! Rig relation between assets (contract v5 §19.24.2). Owner: WP-71C (core-engineer).
//!
//! `exact` / `compatible` / `incompatible` from the normalized joint sets of the representative
//! analysis rows, computed from index `assets.rig` and cached analysis rows. Nothing is written:
//! `rig_signature`, the ledger and the index are unchanged. Joint names are untrusted data.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use asset_analyze::{analyzer_for, Limits};
use asset_core::facts::{parse_envelope, AnalysisEnvelope, AnalysisStatus};
use asset_core::index::read::{self as core_read, RigRow};
use asset_core::index::{build, schema};
use asset_core::search::catalog::Hit as CoreHit;
use asset_core::CoreError;
use parking_lot::Mutex;

use crate::dto::{Hit, RelatedAsset, RelatedResponse, RigMatch, RigSummary};
use crate::preview::cache;
use crate::reader::{hit_dto, map_data, CatalogReader};
use crate::CatalogError;

/// Matches listed in a [`crate::dto::RigSummary`] (§19.24.2).
pub const MAX_MATCHES: usize = 20;
/// Joint names listed per side in a [`RigMatch`] (§19.24.2).
pub const MAX_MISSING: usize = 64;
/// Signatures kept in the process-wide rig table (§19.24.2).
pub const MAX_SIGNATURES: usize = 2_000;
/// Most related assets [`related`] returns in one call (the app's clip picker asks for more than
/// `find_related`'s 50).
pub const MAX_RELATED: usize = 2_000;
/// Missing joint names spelled out in a `why` text.
const WHY_NAMES: usize = 8;
/// Characters of a displayed joint name.
const MAX_NAME_CHARS: usize = 128;

/// `exact` | `compatible` | `incompatible` (§19.24.2). Incompatible rigs are never listed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RigRelation {
    Exact,
    Compatible,
    Incompatible,
}

impl RigRelation {
    pub fn as_str(self) -> &'static str {
        match self {
            RigRelation::Exact => "exact",
            RigRelation::Compatible => "compatible",
            RigRelation::Incompatible => "incompatible",
        }
    }
}

/// The relation of joint set `a` (with `complete(a)`) to joint set `b` (§19.24.2), with the
/// `missingHere` / `missingThere` lists for a listed relation. Inputs are normalized joint names.
///
/// The returned match carries `relation`, `joints` (= |`b`|) and the two lists (normalized names,
/// sorted, at most [`MAX_MISSING`] each); `signature`, `assets` and `animations` are left empty
/// for the caller.
pub fn relate(
    a: &[String],
    a_complete: bool,
    b: &[String],
    b_complete: bool,
) -> (RigRelation, Option<RigMatch>) {
    let sa: BTreeSet<&str> = a.iter().map(String::as_str).collect();
    let sb: BTreeSet<&str> = b.iter().map(String::as_str).collect();
    let listed = |relation: RigRelation| {
        let cut = |v: Vec<&str>| -> (Vec<String>, bool) {
            let truncated = v.len() > MAX_MISSING;
            (
                v.into_iter().take(MAX_MISSING).map(str::to_owned).collect(),
                truncated,
            )
        };
        let (missing_here, t1) = cut(sb.difference(&sa).copied().collect());
        let (missing_there, t2) = cut(sa.difference(&sb).copied().collect());
        RigMatch {
            signature: String::new(),
            relation: relation.as_str().to_owned(),
            joints: sb.len() as u32,
            assets: 0,
            animations: 0,
            missing_here,
            missing_there,
            missing_truncated: t1 || t2,
        }
    };
    if !sa.is_empty() && sa == sb {
        return (RigRelation::Exact, Some(listed(RigRelation::Exact)));
    }
    if !(a_complete && b_complete) {
        return (RigRelation::Incompatible, None);
    }
    let (small, large) = if sa.len() <= sb.len() {
        (&sa, &sb)
    } else {
        (&sb, &sa)
    };
    let strict = small.len() < large.len() && small.is_subset(large);
    // The smaller set must hold at least half of the larger one (and two joints): a one-bone
    // `root` rig is a subset of nearly every skeleton and matches none of them (architect).
    let enough = small.len() >= 2.max(large.len().div_ceil(2));
    if !(strict && enough) {
        return (RigRelation::Incompatible, None);
    }
    (
        RigRelation::Compatible,
        Some(listed(RigRelation::Compatible)),
    )
}

// ---------------------------------------------------------------------------------------------
// The rig table: one entry per signature, built from the index and the analysis cache.
// ---------------------------------------------------------------------------------------------

struct Member {
    id: String,
    animation: bool,
}

/// One rig signature: `J(s)`, `complete(s)`, display names and the active assets that have it.
struct SigInfo {
    signature: String,
    /// Normalized, sorted, deduplicated.
    joints: Vec<String>,
    /// Normalized name -> raw spelling of its first occurrence in the representative's list.
    display: HashMap<String, String>,
    complete: bool,
    members: Vec<Member>,
}

impl SigInfo {
    fn display(&self, normalized: &str) -> String {
        self.display
            .get(normalized)
            .cloned()
            .unwrap_or_else(|| normalized.to_owned())
    }
}

type TableKey = (PathBuf, String, i64);

struct RigTable {
    key: TableKey,
    sigs: Vec<SigInfo>,
    by_asset: HashMap<String, usize>,
}

/// Index files with a cached table (a server has one; tests open many).
const MAX_TABLES: usize = 8;

static TABLES: Mutex<Vec<Arc<RigTable>>> = Mutex::new(Vec::new());

fn table_key(reader: &CatalogReader) -> TableKey {
    let snap = reader.snapshot();
    (
        reader.config().index.clone(),
        snap.epoch().to_owned(),
        snap.generation(),
    )
}

/// The table for the reader's current snapshot: from the process-wide cache, or built now and
/// kept when the generation did not move while it was built.
fn table(reader: &CatalogReader) -> Result<Arc<RigTable>, CatalogError> {
    let key = table_key(reader);
    if let Some(t) = TABLES.lock().iter().find(|t| t.key == key) {
        return Ok(Arc::clone(t));
    }
    let t = Arc::new(build_table(reader, key.clone())?);
    if table_key(reader) == key {
        let mut all = TABLES.lock();
        all.retain(|x| x.key.0 != key.0);
        if all.len() >= MAX_TABLES {
            all.remove(0);
        }
        all.push(Arc::clone(&t));
    }
    Ok(t)
}

/// A joint name as shown: [`asset_core::facts::display_text`] (controls, bidi and other format
/// characters removed, FE-7 L10), at most 128 characters.
fn shown_name(raw: &str) -> String {
    asset_core::facts::display_text(raw)
        .chars()
        .take(MAX_NAME_CHARS)
        .collect()
}

/// The raw joint list of an envelope: `facts.joints` (gltf) or `facts.bones` (fbx).
fn raw_joints(analyzer: &str, env: &AnalysisEnvelope) -> Vec<String> {
    let field = if analyzer == "fbx" { "bones" } else { "joints" };
    env.facts
        .get(field)
        .and_then(serde_json::Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

/// A model representation to look up: (blob hash, analyzer, analyzer version).
type RepKey = (String, &'static str, u32);

/// Active rigged assets (the signatures with the most assets when over the cap) and their model
/// representations, read under the shared index lock.
fn read_index(index: &std::path::Path) -> Result<(Vec<RigRow>, Vec<RepKey>), CoreError> {
    let _read_lock = build::lock_for_read(index)?;
    let conn = schema::open_reader(index)?;
    let rows = core_read::rig_rows(&conn)?;
    let mut count: HashMap<&str, usize> = HashMap::new();
    for r in &rows {
        *count.entry(r.rig.as_str()).or_default() += 1;
    }
    let rows = if count.len() > MAX_SIGNATURES {
        let mut sigs: Vec<(&str, usize)> = count.into_iter().collect();
        sigs.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
        let kept: HashSet<String> = sigs
            .into_iter()
            .take(MAX_SIGNATURES)
            .map(|(s, _)| s.to_owned())
            .collect();
        tracing::warn!(
            "rig table: more than {MAX_SIGNATURES} rig signatures; the rest are not related"
        );
        rows.into_iter().filter(|r| kept.contains(&r.rig)).collect()
    } else {
        rows
    };
    let mut reps = Vec::new();
    let mut seen = HashSet::new();
    for r in &rows {
        let Some(rec) = core_read::get_asset(&conn, &r.id)? else {
            continue;
        };
        for f in rec.reps {
            let ext = f
                .rel
                .rsplit_once('.')
                .map(|(_, e)| e.to_ascii_lowercase())
                .unwrap_or_default();
            let Some((analyzer, version)) = analyzer_for(&ext) else {
                continue;
            };
            if !matches!(analyzer, "gltf" | "fbx") {
                continue;
            }
            if seen.insert((f.hash.clone(), analyzer)) {
                reps.push((f.hash, analyzer, version));
            }
        }
    }
    Ok((rows, reps))
}

fn build_table(reader: &CatalogReader, key: TableKey) -> Result<RigTable, CatalogError> {
    let (rows, reps) = read_index(&reader.config().index).map_err(map_data)?;

    // Representative row of each signature: the lowest blob hash whose envelope has that rig.
    let pairs: Vec<(String, String)> = reps
        .iter()
        .map(|(h, a, _)| (h.clone(), (*a).to_owned()))
        .collect();
    // An unreadable cache is a miss (I6).
    let found = cache::analysis_get_many(&reader.config().cache, &pairs)
        .unwrap_or_else(|_| vec![None; pairs.len()]);
    let mut best: HashMap<String, (String, &'static str, AnalysisEnvelope)> = HashMap::new();
    for ((hash, analyzer, version), row) in reps.into_iter().zip(found) {
        let Some(env) = row
            .filter(|(v, _)| *v == i64::from(version))
            .and_then(|(_, json)| parse_envelope(&json))
        else {
            continue;
        };
        let Some(rig) = env.index.rig.clone() else {
            continue;
        };
        if best.get(&rig).is_none_or(|(h, _, _)| hash < *h) {
            best.insert(rig, (hash, analyzer, env));
        }
    }

    let max_names = Limits::default().max_names;
    let mut sigs: Vec<SigInfo> = Vec::new();
    let mut at: HashMap<String, usize> = HashMap::new();
    let mut by_asset = HashMap::new();
    for r in rows {
        let i = match at.get(&r.rig) {
            Some(&i) => i,
            None => {
                let mut info = SigInfo {
                    signature: r.rig.clone(),
                    joints: Vec::new(),
                    display: HashMap::new(),
                    complete: false,
                    members: Vec::new(),
                };
                if let Some((_, analyzer, env)) = best.get(&r.rig) {
                    let raw = raw_joints(analyzer, env);
                    info.complete = env.status == AnalysisStatus::Ok && raw.len() < max_names;
                    for name in &raw {
                        let n = asset_analyze::rig::normalize_joint(name);
                        if n.is_empty() {
                            continue;
                        }
                        info.display.entry(n).or_insert_with(|| shown_name(name));
                    }
                    info.joints = info.display.keys().cloned().collect();
                    info.joints.sort();
                }
                sigs.push(info);
                at.insert(r.rig.clone(), sigs.len() - 1);
                sigs.len() - 1
            }
        };
        by_asset.insert(r.id.clone(), i);
        sigs[i].members.push(Member {
            animation: r.kind == "animation",
            id: r.id,
        });
    }
    Ok(RigTable {
        key,
        sigs,
        by_asset,
    })
}

/// One listed relation of signature `bi` to the asset `id` of signature `ai` (display names
/// filled in), with the number of differing joints for ordering.
fn listed_match(t: &RigTable, id: &str, ai: usize, bi: usize) -> Option<(RigMatch, usize)> {
    let (a, b) = (&t.sigs[ai], &t.sigs[bi]);
    let mut m = if ai == bi {
        RigMatch {
            signature: String::new(),
            relation: RigRelation::Exact.as_str().to_owned(),
            joints: b.joints.len() as u32,
            assets: 0,
            animations: 0,
            missing_here: Vec::new(),
            missing_there: Vec::new(),
            missing_truncated: false,
        }
    } else {
        match relate(&a.joints, a.complete, &b.joints, b.complete) {
            (RigRelation::Compatible, Some(m)) => m,
            _ => return None,
        }
    };
    let others: Vec<&Member> = b.members.iter().filter(|x| x.id != id).collect();
    if others.is_empty() {
        return None;
    }
    m.signature = b.signature.clone();
    m.assets = others.len() as u32;
    m.animations = others.iter().filter(|x| x.animation).count() as u32;
    m.missing_here = m.missing_here.iter().map(|n| b.display(n)).collect();
    m.missing_there = m.missing_there.iter().map(|n| a.display(n)).collect();
    let diff = a.joints.len().abs_diff(b.joints.len());
    Some((m, diff))
}

/// Every listed relation of asset `id` (signature index `ai`), in §19.24.2 match order: `exact`
/// first, then `compatible` by differing joints, then animations (more first), then signature.
fn matches_of(t: &RigTable, id: &str, ai: usize) -> Vec<RigMatch> {
    let mut found: Vec<(RigMatch, usize)> = (0..t.sigs.len())
        .filter_map(|bi| listed_match(t, id, ai, bi))
        .collect();
    found.sort_by(|(x, dx), (y, dy)| {
        let not_exact = |m: &RigMatch| m.relation != "exact";
        not_exact(x)
            .cmp(&not_exact(y))
            .then_with(|| dx.cmp(dy))
            .then_with(|| y.animations.cmp(&x.animations))
            .then_with(|| x.signature.cmp(&y.signature))
    });
    found.into_iter().map(|(m, _)| m).collect()
}

/// `CatalogReader::asset_rig`: the rig of asset `key` (an ID or a handle) and the rigs it shares
/// animations with; `None` when the asset is not active or has no rig signature.
pub fn summary(reader: &CatalogReader, key: &str) -> Result<Option<RigSummary>, CatalogError> {
    let id = reader.asset_rows(key)?.id;
    let t = table(reader)?;
    let Some(&ai) = t.by_asset.get(&id) else {
        return Ok(None);
    };
    let a = &t.sigs[ai];
    let mut matches = matches_of(&t, &id, ai);
    let matches_truncated = matches.len() > MAX_MATCHES;
    matches.truncate(MAX_MATCHES);
    Ok(Some(RigSummary {
        signature: a.signature.clone(),
        joints: a.joints.len() as u32,
        complete: a.complete,
        matches,
        matches_truncated,
    }))
}

/// The `why` text of a related asset (§19.24.2).
fn why_of(m: &RigMatch) -> String {
    if m.relation == "exact" {
        return "rig exact".to_owned();
    }
    let (side, names) = if m.missing_here.is_empty() {
        ("there", &m.missing_there)
    } else {
        ("here", &m.missing_here)
    };
    let mut shown: Vec<&str> = names.iter().take(WHY_NAMES).map(String::as_str).collect();
    if names.len() > WHY_NAMES || m.missing_truncated {
        shown.push("…");
    }
    format!("rig compatible: missing {side} {}", shown.join(", "))
}

/// `find_related` mode `rig` (§19.24.2): active assets whose rig is `exact` or `compatible` with
/// the asset's, `exact` first; within each, animations first, then name, then ID. `limit` is
/// 1..=[`MAX_RELATED`]; `total` counts every related asset. An unknown asset is `Invalid` (as for
/// the other modes); an asset without a rig has none.
pub fn related(
    reader: &CatalogReader,
    key: &str,
    limit: usize,
) -> Result<RelatedResponse, CatalogError> {
    if limit == 0 || limit > MAX_RELATED {
        return Err(CatalogError::Invalid(format!(
            "limit must be 1..={MAX_RELATED}, got {limit}"
        )));
    }
    let id = match reader.asset_rows(key) {
        Ok(rec) => rec.id,
        Err(CatalogError::NotFound(_)) => {
            return Err(CatalogError::Invalid(format!("no asset {}", key.trim())))
        }
        Err(e) => return Err(e),
    };
    let empty = |id: String| RelatedResponse {
        id,
        mode: "rig".to_owned(),
        related: Vec::new(),
        total: 0,
    };
    let t = table(reader)?;
    let Some(&ai) = t.by_asset.get(&id) else {
        return Ok(empty(id));
    };
    // (exact, animation, id, match)
    let mut found: Vec<(bool, bool, String, Arc<RigMatch>)> = Vec::new();
    for bi in 0..t.sigs.len() {
        let Some((m, _)) = listed_match(&t, &id, ai, bi) else {
            continue;
        };
        let m = Arc::new(m);
        for x in t.sigs[bi].members.iter().filter(|x| x.id != id) {
            found.push((bi == ai, x.animation, x.id.clone(), Arc::clone(&m)));
        }
    }
    if found.is_empty() {
        return Ok(empty(id));
    }
    let ids: Vec<String> = found.iter().map(|f| f.2.clone()).collect();
    let index = &reader.config().index;
    let hits = (|| -> Result<_, CoreError> {
        let _read_lock = build::lock_for_read(index)?;
        let conn = schema::open_reader(index)?;
        core_read::asset_hits(&conn, &ids)
    })()
    .map_err(map_data)?;
    let mut by_id: HashMap<String, asset_core::search::catalog::AssetHit> =
        hits.into_iter().map(|h| (h.id.clone(), h)).collect();
    // (exact, animation, name, id, match)
    type Row = (bool, bool, String, String, Arc<RigMatch>);
    let mut rows: Vec<Row> = found
        .into_iter()
        .filter_map(|(exact, anim, id, m)| {
            let name = by_id.get(&id)?.name.clone();
            Some((exact, anim, name, id, m))
        })
        .collect();
    rows.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| b.1.cmp(&a.1))
            .then_with(|| a.2.cmp(&b.2))
            .then_with(|| a.3.cmp(&b.3))
    });
    let total = rows.len();
    let related = rows
        .into_iter()
        .take(limit)
        .filter_map(|(_, _, _, id, m)| {
            let Hit::Asset(hit) = hit_dto(CoreHit::Asset(by_id.remove(&id)?)) else {
                return None;
            };
            Some(RelatedAsset {
                hit,
                why: why_of(&m),
                rig: Some((*m).clone()),
            })
        })
        .collect();
    Ok(RelatedResponse {
        id,
        mode: "rig".to_owned(),
        related,
        total,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(names: &[&str]) -> Vec<String> {
        names.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn exact_compatible_and_incompatible() {
        let base: Vec<String> = (0..21).map(|i| format!("j{i:02}")).collect();
        let mut more = base.clone();
        more.extend(set(&["handslotl", "handslotr"]));
        let (r, m) = relate(&base, true, &more, true);
        assert_eq!(r, RigRelation::Compatible);
        let m = m.unwrap();
        assert_eq!(m.missing_here, set(&["handslotl", "handslotr"]));
        assert!(m.missing_there.is_empty());
        assert_eq!(m.joints, 23);
        // The other way round, the lists swap.
        let (r, m) = relate(&more, true, &base, true);
        assert_eq!(r, RigRelation::Compatible);
        let m = m.unwrap();
        assert!(m.missing_here.is_empty());
        assert_eq!(m.missing_there, set(&["handslotl", "handslotr"]));
        // Same set: exact, even when incomplete.
        assert_eq!(relate(&base, false, &base, false).0, RigRelation::Exact);
        // Incomplete side: incompatible.
        assert_eq!(
            relate(&base, true, &more, false).0,
            RigRelation::Incompatible
        );
        // A one-bone root rig and a two-of-five rig are too small.
        assert_eq!(
            relate(&set(&["j00"]), true, &base, true).0,
            RigRelation::Incompatible
        );
        let five = set(&["a", "b", "c", "d", "e"]);
        assert_eq!(
            relate(&set(&["a", "b"]), true, &five, true).0,
            RigRelation::Incompatible
        );
        assert_eq!(
            relate(&set(&["a", "b", "c"]), true, &five, true).0,
            RigRelation::Compatible
        );
        // Overlapping but neither a subset: incompatible.
        assert_eq!(
            relate(&set(&["a", "b", "x"]), true, &set(&["a", "b", "y"]), true).0,
            RigRelation::Incompatible
        );
        // Empty sets are never exact.
        assert_eq!(relate(&[], true, &[], true).0, RigRelation::Incompatible);
    }

    #[test]
    fn missing_lists_are_cut_at_64() {
        let small: Vec<String> = (0..100).map(|i| format!("a{i:03}")).collect();
        let mut large = small.clone();
        large.extend((0..80).map(|i| format!("z{i:03}")));
        let (r, m) = relate(&small, true, &large, true);
        assert_eq!(r, RigRelation::Compatible);
        let m = m.unwrap();
        assert_eq!(m.missing_here.len(), MAX_MISSING);
        assert!(m.missing_truncated);
        assert_eq!(m.missing_here[0], "z000");
    }

    #[test]
    fn why_texts() {
        let mut m = relate(
            &set(&["a", "b", "c"]),
            true,
            &set(&["a", "b", "c", "d"]),
            true,
        )
        .1
        .unwrap();
        assert_eq!(why_of(&m), "rig compatible: missing here d");
        m.missing_here = (0..10).map(|i| format!("n{i}")).collect();
        assert_eq!(
            why_of(&m),
            "rig compatible: missing here n0, n1, n2, n3, n4, n5, n6, n7, …"
        );
        m.missing_here.clear();
        m.missing_there = set(&["x"]);
        assert_eq!(why_of(&m), "rig compatible: missing there x");
        m.relation = "exact".into();
        assert_eq!(why_of(&m), "rig exact");
    }
}
