//! Logical grouping of one release into assets. Owner: WP-13. Contract: implementation-plan §5.1.
//!
//! Input is a plain file list (`GroupFile`), not WP-12's manifest types; the lead wires the manifest
//! in. Output is deterministic: files are processed in path (byte) order.

use std::collections::{BTreeMap, HashMap, HashSet};

use serde::Serialize;
use unicode_normalization::UnicodeNormalization;

use crate::refs::{self, ExtractedRef, RefKind, RefsError, RefsResult, Unresolved};
use crate::relpath::RelPath;
use crate::rules::RulePack;
use crate::types::{CompanionVia, ContentHash, FormatId, KindId, Media, SubpackId};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroupFile {
    pub path: RelPath,
    pub size: u64,
    pub hash: Option<ContentHash>,
}

#[derive(Clone, Debug)]
pub struct GroupRepr {
    pub format: FormatId,
    pub file: GroupFile,
}

#[derive(Clone, Debug)]
pub struct GroupCompanion {
    pub file: GroupFile,
    pub via: CompanionVia,
}

#[derive(Clone, Debug)]
pub struct GroupedAsset {
    /// `<subpack>/` + key of the path below the sub-pack folder (format folder and extension
    /// removed for models; a standalone asset keeps its extension, `x/foo.png`). Unique within the
    /// result; a format collision (or, rarely, a case or extension-less clash) gets `#2`, `#3`, ….
    pub key: String,
    pub subpack: SubpackId,
    /// The same logical name in its original spelling (no sub-pack prefix).
    pub logical: String,
    pub media: Media,
    /// Tier-0 kind: `animation` when a glTF representation has animations, else the media name.
    pub kind: KindId,
    pub representations: Vec<GroupRepr>,
    /// Companions per representation format (§5.1 step 4), each list in path order. Every key is
    /// the format of one of `representations`; a file may sit under several formats (and several
    /// assets). `via` is the reason for that representation: `ref` (directly or through an `.mtl`),
    /// `sibling` (FBX only) or `rule` (the rule's `rep` glob matched).
    pub companions: BTreeMap<FormatId, Vec<GroupCompanion>>,
}

impl GroupedAsset {
    /// Number of (format, file) companion rows.
    pub fn companion_rows(&self) -> usize {
        self.companions.values().map(Vec::len).sum()
    }

    /// Distinct companion files of the asset, in path order.
    pub fn companion_files(&self) -> Vec<&GroupFile> {
        let mut seen: BTreeMap<&RelPath, &GroupFile> = BTreeMap::new();
        for c in self.companions.values().flatten() {
            seen.entry(&c.file.path).or_insert(&c.file);
        }
        seen.into_values().collect()
    }
}

/// One `file_refs` row (§6). `ord` counts rows per source from 0.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileRefRow {
    pub source: RelPath,
    pub ord: u32,
    pub rel: RefKind,
    pub raw: String,
    pub target: Option<RelPath>,
    pub embedded: bool,
    pub unresolved: Option<Unresolved>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GltfFacts {
    pub path: RelPath,
    pub animations: u32,
    pub skins: u32,
}

/// `via: sibling` is a heuristic that pairs every FBX with every loose image in its folder. Above
/// this many FBX representations in one folder it attaches nothing there (Phase 4 replaces it).
pub const MAX_SIBLING_FBX_PER_FOLDER: usize = 64;

/// Paths kept in `GroupReport::read_error_paths`.
pub const READ_ERROR_PATHS_CAP: usize = 20;

#[derive(Clone, Debug, Default, Serialize)]
pub struct GroupReport {
    pub files: usize,
    pub key_collision: usize,
    pub format_collision: usize,
    /// Source files whose reference list hit the cap.
    pub refs_truncated: usize,
    /// Source files rejected or unreadable, by reason.
    pub refs_rejected: BTreeMap<String, usize>,
    /// Reference-bearing files (.gltf/.glb/.obj/.mtl) that could not be read at all (I/O error).
    /// Unlike `refs_rejected` this is not a property of the file's bytes: a retry may read it, and
    /// grouping without its references can differ from grouping with them, so a writer should
    /// refuse to commit while this is non-zero.
    pub read_errors: usize,
    /// The first few paths counted in `read_errors` (bounded, in path order).
    pub read_error_paths: Vec<String>,
    pub refs_total: usize,
    /// Resolved (non-embedded) rows by `rel`.
    pub resolved_by_rel: BTreeMap<String, usize>,
    pub embedded_by_rel: BTreeMap<String, usize>,
    pub unresolved_by_reason: BTreeMap<String, usize>,
    /// `via: sibling` companion rows (one per representation x image) and distinct image files.
    pub sibling_companions: usize,
    pub sibling_files: usize,
    /// Folders with more than [`MAX_SIBLING_FBX_PER_FOLDER`] FBX representations: no `via: sibling`
    /// companions were attached in them (the heuristic is N x M there).
    pub sibling_capped_folders: usize,
    pub rule_companions: usize,
    pub orphan_companions: usize,
    pub assets: usize,
    pub model_assets: usize,
}

#[derive(Clone, Debug, Default)]
pub struct GroupResult {
    pub assets: Vec<GroupedAsset>,
    pub file_refs: Vec<FileRefRow>,
    pub gltf_facts: Vec<GltfFacts>,
    /// `.bin`/`.mtl` files nothing references: companion-only, so never their own asset.
    pub orphan_companions: Vec<RelPath>,
    pub report: GroupReport,
}

/// Extension to media (§5.1 step 1), then the rule pack's extra extensions.
fn media_for_ext(ext: &str, rules: &RulePack) -> Media {
    match crate::manifest::media_for_ext(ext) {
        Media::Other => rules.extra_media(ext).unwrap_or(Media::Other),
        m => m,
    }
}

use crate::manifest::media_name;

fn kind(name: &str) -> KindId {
    name.parse().expect("static kind id")
}

/// `RelPath::key()` for a string that may not be a valid `RelPath` (an extension-less stem).
fn key_of(s: &str) -> String {
    s.nfc().collect::<String>().to_lowercase()
}

fn dir_of(p: &RelPath) -> &str {
    p.as_str().rsplit_once('/').map_or("", |(d, _)| d)
}

fn is_companion_only(ext: &str) -> bool {
    matches!(ext, "bin" | "mtl")
}

/// Group with a caller-supplied reference source (the oracle persists `RefsResult`s).
pub fn group_with_refs(
    files: &[GroupFile],
    subpacks: &impl Fn(&RelPath) -> SubpackId,
    rules: &RulePack,
    refs_of: &mut impl FnMut(&GroupFile) -> std::io::Result<RefsResult>,
) -> GroupResult {
    let mut sorted: Vec<&GroupFile> = files.iter().collect();
    sorted.sort_by(|a, b| a.path.cmp(&b.path));
    let mut report = GroupReport {
        files: sorted.len(),
        ..GroupReport::default()
    };

    // Key index: the first file in path order owns a key.
    let mut by_key: HashMap<String, usize> = HashMap::with_capacity(sorted.len());
    for (i, f) in sorted.iter().enumerate() {
        match by_key.entry(f.path.key()) {
            std::collections::hash_map::Entry::Occupied(_) => report.key_collision += 1,
            std::collections::hash_map::Entry::Vacant(v) => {
                v.insert(i);
            }
        }
    }
    let find = |k: &str| by_key.get(k).map(|&i| sorted[i].path.clone());

    let exts: Vec<Option<String>> = sorted.iter().map(|f| f.path.ext_lower()).collect();
    let media: Vec<Media> = exts
        .iter()
        .map(|e| media_for_ext(e.as_deref().unwrap_or(""), rules))
        .collect();

    // ---- references
    let mut file_refs: Vec<FileRefRow> = Vec::new();
    let mut gltf_facts = Vec::new();
    let mut targets: HashMap<RelPath, Vec<RelPath>> = HashMap::new();
    let mut claimed: HashSet<RelPath> = HashSet::new();
    let mut animations: HashMap<RelPath, u32> = HashMap::new();
    for (i, f) in sorted.iter().enumerate() {
        let ext = exts[i].as_deref().unwrap_or("");
        if !refs::is_ref_bearing_ext(ext) {
            continue;
        }
        let res = if f.size > refs::MAX_BYTES as u64 && ext == "gltf" {
            RefsResult::failed(RefsError::TooLarge)
        } else {
            match refs_of(f) {
                Ok(r) => r,
                Err(_) => {
                    report.read_errors += 1;
                    if report.read_error_paths.len() < READ_ERROR_PATHS_CAP {
                        report.read_error_paths.push(f.path.to_string());
                    }
                    continue;
                }
            }
        };
        if let Some(e) = res.error {
            *report
                .refs_rejected
                .entry(e.as_str().to_owned())
                .or_default() += 1;
            continue;
        }
        if res.truncated {
            report.refs_truncated += 1;
        }
        if let (Some(a), Some(s)) = (res.animations, res.skins) {
            gltf_facts.push(GltfFacts {
                path: f.path.clone(),
                animations: a,
                skins: s,
            });
            animations.insert(f.path.clone(), a);
        }
        let mut ord = 0u32;
        let mut resolved_here = Vec::new();
        for er in &res.refs {
            if ord as usize >= refs::MAX_REFS {
                report.refs_truncated += 1;
                break;
            }
            for row in rows_for(&f.path, er, &mut ord, &find) {
                match (&row.target, row.embedded, row.unresolved) {
                    (Some(t), _, _) => {
                        *report
                            .resolved_by_rel
                            .entry(row.rel.as_str().into())
                            .or_default() += 1;
                        resolved_here.push(t.clone());
                    }
                    (None, true, _) => {
                        *report
                            .embedded_by_rel
                            .entry(row.rel.as_str().into())
                            .or_default() += 1
                    }
                    (None, false, Some(u)) => {
                        *report
                            .unresolved_by_reason
                            .entry(u.as_str().into())
                            .or_default() += 1
                    }
                    _ => {}
                }
                file_refs.push(row);
            }
        }
        claimed.extend(resolved_here.iter().cloned());
        targets.insert(f.path.clone(), resolved_here);
    }
    report.refs_total = file_refs.len();

    // ---- representations -> groups
    struct Draft {
        subpack: SubpackId,
        logical: String,
        reps: Vec<usize>,
        companions: BTreeMap<FormatId, BTreeMap<RelPath, CompanionVia>>,
    }
    let mut drafts: BTreeMap<String, Draft> = BTreeMap::new();
    let mut seen: HashSet<(String, FormatId)> = HashSet::new();
    let mut rep_format: HashMap<usize, FormatId> = HashMap::new();
    for (i, f) in sorted.iter().enumerate() {
        if media[i] != Media::Model {
            continue;
        }
        let sp = subpacks(&f.path);
        let below = f.path.below_top();
        let segs: Vec<&str> = below.split('/').collect();
        let ext = exts[i].clone().unwrap_or_default();
        let mut format: Option<FormatId> = None;
        let mut logical_segs: Vec<&str> = Vec::new();
        for (j, seg) in segs.iter().enumerate() {
            if j + 1 < segs.len() && format.is_none() {
                if let Some(fid) = rules.format_dir(seg) {
                    format = Some(fid);
                    continue;
                }
            }
            logical_segs.push(seg);
        }
        let format = format
            .or_else(|| ext.parse().ok())
            .unwrap_or_else(|| "other".parse().expect("valid"));
        // replace the final segment by its stem
        if let Some(last) = logical_segs.last_mut() {
            let stem = f.path.stem();
            *last = stem;
        }
        let logical = logical_segs.join("/");
        let mut key = format!("{}/{}", sp, key_of(&logical));
        if !seen.insert((key.clone(), format.clone())) {
            report.format_collision += 1;
            let mut n = 2;
            loop {
                let k2 = format!("{key}#{n}");
                if !drafts.contains_key(&k2) {
                    key = k2;
                    break;
                }
                n += 1;
            }
            seen.insert((key.clone(), format.clone()));
        }
        rep_format.insert(i, format);
        drafts
            .entry(key)
            .or_insert_with(|| Draft {
                subpack: sp,
                logical,
                reps: Vec::new(),
                companions: BTreeMap::new(),
            })
            .reps
            .push(i);
    }

    // ---- companions: ref, then rule, then sibling
    let path_idx: HashMap<&RelPath, usize> = sorted
        .iter()
        .enumerate()
        .map(|(i, f)| (&f.path, i))
        .collect();
    let range_under = |dir: &str| -> std::ops::Range<usize> {
        if dir.is_empty() {
            return 0..sorted.len();
        }
        let prefix = format!("{dir}/");
        let lo = sorted.partition_point(|f| f.path.as_str() < prefix.as_str());
        let hi = lo + sorted[lo..].partition_point(|f| f.path.as_str().starts_with(&prefix));
        lo..hi
    };
    let mut rule_claimed: HashSet<usize> = HashSet::new();
    for d in drafts.values_mut() {
        for &ri in &d.reps {
            let rep = &sorted[ri].path;
            let slot = d.companions.entry(rep_format[&ri].clone()).or_default();
            // refs, following .mtl one hop at a time
            let mut queue: Vec<&RelPath> = targets
                .get(rep)
                .map(|v| v.iter().collect())
                .unwrap_or_default();
            let mut visited: HashSet<&RelPath> = HashSet::new();
            while let Some(t) = queue.pop() {
                if !visited.insert(t) {
                    continue;
                }
                let Some(&ti) = path_idx.get(t) else { continue };
                if media[ti] == Media::Model || t == rep {
                    continue;
                }
                slot.entry(t.clone()).or_insert(CompanionVia::Ref);
                if exts[ti].as_deref() == Some("mtl") {
                    if let Some(v) = targets.get(t) {
                        queue.extend(v.iter());
                    }
                }
            }
            // rule pairs
            let dir = dir_of(rep);
            for rule in rules.companion_rules() {
                if !rule.matches_rep(rep) {
                    continue;
                }
                let cut = if dir.is_empty() { 0 } else { dir.len() + 1 };
                for ci in range_under(dir) {
                    let c = &sorted[ci];
                    if media[ci] == Media::Model || !rule.matches_file(&c.path.as_str()[cut..]) {
                        continue;
                    }
                    slot.entry(c.path.clone()).or_insert(CompanionVia::Rule);
                    rule_claimed.insert(ci);
                }
            }
        }
    }
    let mut sibling_files: HashSet<usize> = HashSet::new();
    let mut fbx_per_dir: HashMap<&str, usize> = HashMap::new();
    for d in drafts.values() {
        for &ri in &d.reps {
            if exts[ri].as_deref() == Some("fbx") {
                *fbx_per_dir.entry(dir_of(&sorted[ri].path)).or_default() += 1;
            }
        }
    }
    report.sibling_capped_folders = fbx_per_dir
        .values()
        .filter(|&&n| n > MAX_SIBLING_FBX_PER_FOLDER)
        .count();
    for d in drafts.values_mut() {
        for &ri in &d.reps {
            if exts[ri].as_deref() != Some("fbx") {
                continue;
            }
            let dir = dir_of(&sorted[ri].path);
            if fbx_per_dir.get(dir).copied().unwrap_or(0) > MAX_SIBLING_FBX_PER_FOLDER {
                continue;
            }
            let cut = if dir.is_empty() { 0 } else { dir.len() + 1 };
            let slot = d.companions.entry(rep_format[&ri].clone()).or_default();
            for ci in range_under(dir) {
                let c = &sorted[ci];
                if media[ci] != Media::Image
                    || c.path.as_str()[cut..].contains('/')
                    || claimed.contains(&c.path)
                    || rule_claimed.contains(&ci)
                {
                    continue;
                }
                slot.entry(c.path.clone()).or_insert(CompanionVia::Sibling);
                sibling_files.insert(ci);
            }
        }
    }
    report.sibling_files = sibling_files.len();

    // ---- assemble
    let mut assets: Vec<GroupedAsset> = Vec::new();
    let mut companion_claimed: HashSet<&RelPath> = HashSet::new();
    for (key, d) in drafts {
        let mut reps: Vec<GroupRepr> = d
            .reps
            .iter()
            .map(|&i| GroupRepr {
                format: rep_format[&i].clone(),
                file: sorted[i].clone(),
            })
            .collect();
        reps.sort_by(|a, b| a.file.path.cmp(&b.file.path));
        let mut comps: BTreeMap<FormatId, Vec<GroupCompanion>> = BTreeMap::new();
        for (format, files) in &d.companions {
            // Every companion is owned by construction: it was added under a representation.
            assert!(
                reps.iter().any(|r| &r.format == format),
                "companions of {key} under format {format} with no such representation"
            );
            if files.is_empty() {
                continue;
            }
            let list: Vec<GroupCompanion> = files
                .iter()
                .map(|(p, via)| GroupCompanion {
                    file: sorted[path_idx[p]].clone(),
                    via: *via,
                })
                .collect();
            for c in &list {
                match c.via {
                    CompanionVia::Sibling => report.sibling_companions += 1,
                    CompanionVia::Rule => report.rule_companions += 1,
                    CompanionVia::Ref => {}
                }
            }
            comps.insert(format.clone(), list);
        }
        let anim = reps
            .iter()
            .any(|r| animations.get(&r.file.path).copied().unwrap_or(0) > 0);
        assets.push(GroupedAsset {
            key,
            subpack: d.subpack,
            logical: d.logical,
            media: Media::Model,
            kind: kind(if anim { "animation" } else { "model" }),
            representations: reps,
            companions: comps,
        });
    }
    for c in assets.iter().flat_map(|a| a.companions.values().flatten()) {
        if let Some(&i) = path_idx.get(&c.file.path) {
            companion_claimed.insert(&sorted[i].path);
        }
    }

    // ---- standalone
    let mut orphans = Vec::new();
    for (i, f) in sorted.iter().enumerate() {
        if media[i] == Media::Model {
            continue;
        }
        let ext = exts[i].as_deref().unwrap_or("");
        let is_claimed =
            claimed.contains(&f.path) || rule_claimed.contains(&i) || sibling_files.contains(&i);
        let overridden = rules.is_standalone_override(&f.path);
        if is_claimed && !overridden {
            continue;
        }
        if is_companion_only(ext) && !overridden {
            orphans.push(f.path.clone());
            continue;
        }
        let sp = subpacks(&f.path);
        let below = f.path.below_top().to_owned();
        let format: FormatId = ext
            .parse()
            .unwrap_or_else(|_| "other".parse().expect("valid"));
        assets.push(GroupedAsset {
            key: format!("{}/{}", sp, key_of(&below)),
            subpack: sp,
            logical: below,
            media: media[i],
            kind: kind(media_name(media[i])),
            representations: vec![GroupRepr {
                format,
                file: (*f).clone(),
            }],
            companions: BTreeMap::new(),
        });
    }
    // Keys are unique per result: models were made unique above (`#N` for a format collision);
    // a standalone key keeps its extension (`x/foo.png`), so it can only meet another key when two
    // paths differ by case or Unicode form, or an extension-less file meets a model's key. The
    // later one (models first, then path order) gets `#N`, so a ledger never holds a key twice.
    let mut taken: HashSet<String> = HashSet::with_capacity(assets.len());
    for a in &mut assets {
        if taken.insert(a.key.clone()) {
            continue;
        }
        let mut n = 2;
        loop {
            let k2 = format!("{}#{n}", a.key);
            if taken.insert(k2.clone()) {
                a.key = k2;
                break;
            }
            n += 1;
        }
    }
    assets.sort_by(|a, b| a.key.cmp(&b.key));
    report.orphan_companions = orphans.len();
    report.assets = assets.len();
    report.model_assets = assets.iter().filter(|a| a.media == Media::Model).count();

    GroupResult {
        assets,
        file_refs,
        gltf_facts,
        orphan_companions: orphans,
        report,
    }
}

enum Outcome {
    Embedded,
    Resolved(RelPath),
    Unresolved(Unresolved),
}

/// Expand one extracted reference into `file_refs` rows (an OBJ `mtllib` line may name several files).
/// Public so the index builder expands cached references the same way.
pub fn rows_for(
    source: &RelPath,
    er: &ExtractedRef,
    ord: &mut u32,
    find: &impl Fn(&str) -> Option<RelPath>,
) -> Vec<FileRefRow> {
    let mut out = Vec::new();
    let mut push = |raw: String, outcome: Outcome| {
        if *ord as usize >= refs::MAX_REFS {
            return;
        }
        let (target, unresolved, embedded) = match outcome {
            Outcome::Embedded => (None, None, true),
            Outcome::Resolved(t) => (Some(t), None, false),
            Outcome::Unresolved(u) => (None, Some(u), false),
        };
        out.push(FileRefRow {
            source: source.clone(),
            ord: *ord,
            rel: er.kind,
            raw,
            target,
            embedded,
            unresolved,
        });
        *ord += 1;
    };
    let resolve = |name: &str| match refs::resolve_target(source, name, find) {
        Ok(t) => Outcome::Resolved(t),
        Err(u) => Outcome::Unresolved(u),
    };
    if er.embedded {
        push(er.raw.clone(), Outcome::Embedded);
        return out;
    }
    let Some(target) = &er.target else {
        let reason = if er.bad_encoding {
            Unresolved::BadEncoding
        } else {
            Unresolved::Empty
        };
        push(er.raw.clone(), Outcome::Unresolved(reason));
        return out;
    };
    if er.kind == RefKind::ObjMtllib {
        // The whole rest of the line is one name when such a file exists; else several names.
        match resolve(target) {
            Outcome::Resolved(t) => push(target.clone(), Outcome::Resolved(t)),
            _ => {
                for name in target.split_whitespace() {
                    push(name.to_owned(), resolve(name));
                }
            }
        }
    } else {
        push(er.raw.clone(), resolve(target));
    }
    out
}

/// Group with `read` supplying bytes for reference-bearing files (.gltf, .glb, .obj, .mtl) only.
pub fn group_release(
    files: &[GroupFile],
    subpacks: &impl Fn(&RelPath) -> SubpackId,
    rules: &RulePack,
    read: &mut impl FnMut(&RelPath) -> std::io::Result<Vec<u8>>,
) -> GroupResult {
    group_with_refs(files, subpacks, rules, &mut |f| {
        read(&f.path).map(|b| refs::extract(&f.path, &b))
    })
}

/// `GroupFile`s of a manifest, in manifest (path) order. The hash is the BLAKE3 when present.
pub fn group_files_from_manifest(m: &crate::manifest::Manifest) -> Vec<GroupFile> {
    m.entries
        .iter()
        .map(|e| GroupFile {
            path: e.path.clone(),
            size: e.size,
            hash: e
                .blake3
                .map(ContentHash::B3)
                .or_else(|| e.sha256.map(ContentHash::Sha256)),
        })
        .collect()
}

/// Sub-pack of a path from the manifest header's folder map (`""` = pack root). A folder the map
/// does not list falls back to `_root`.
pub fn subpack_lookup(m: &crate::manifest::Manifest) -> impl Fn(&RelPath) -> SubpackId {
    let map = m.header.subpacks.clone();
    move |p: &RelPath| {
        map.get(p.top().unwrap_or(""))
            .cloned()
            .unwrap_or_else(|| "_root".parse().expect("valid"))
    }
}

#[cfg(test)]
mod adapter_tests {
    use super::*;
    use crate::manifest::{Manifest, ManifestEntry, ManifestHeader};
    use crate::types::BlobHash;

    fn manifest() -> Manifest {
        let e = |p: &str, h: Option<BlobHash>| ManifestEntry {
            path: RelPath::parse(p).unwrap(),
            size: 7,
            blake3: h,
            sha256: None,
            kind: "other/x".into(),
        };
        Manifest {
            header: ManifestHeader {
                format: 1,
                pack: "p1".parse().unwrap(),
                version: "1".parse().unwrap(),
                seq: 1,
                hashes: vec![],
                files: 3,
                bytes: 21,
                ignored: 0,
                source: "scan".into(),
                created: String::new(),
                subpacks: [
                    ("Dungeon".to_owned(), "dungeon".parse().unwrap()),
                    (String::new(), "_root".parse().unwrap()),
                ]
                .into(),
                subpack_signals: Default::default(),
            },
            entries: vec![
                e("Dungeon/a.png", Some(BlobHash::of(b"a"))),
                e("Dungeon/b.png", None),
                e("root.txt", None),
            ],
            unreadable: 0,
        }
    }

    #[test]
    fn files_keep_order_size_and_hash() {
        let f = group_files_from_manifest(&manifest());
        assert_eq!(f.len(), 3);
        assert_eq!(f[0].path.as_str(), "Dungeon/a.png");
        assert_eq!(f[0].size, 7);
        assert_eq!(f[0].hash, Some(ContentHash::B3(BlobHash::of(b"a"))));
        assert!(f[1].hash.is_none());
    }

    #[test]
    fn subpacks_come_from_the_folder_map() {
        let m = manifest();
        let s = subpack_lookup(&m);
        assert_eq!(
            s(&RelPath::parse("Dungeon/x/y.png").unwrap()).as_str(),
            "dungeon"
        );
        assert_eq!(s(&RelPath::parse("root.txt").unwrap()).as_str(), "_root");
        assert_eq!(s(&RelPath::parse("Other/z.png").unwrap()).as_str(), "_root");
    }
}
