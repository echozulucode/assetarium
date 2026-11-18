//! WP-31: file matching and asset reconcile (implementation-plan §5.3, §5.5, §18.2, §18.5).
//!
//! Manifests, groupings and ledgers are built in code from a few bytes per file; nothing here
//! reads real asset data.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use asset_core::clock::FixedClock;
use asset_core::error::{CoreError, GuardError};
use asset_core::group::{group_files_from_manifest, group_release, subpack_lookup, GroupResult};
use asset_core::id::IdMinter;
use asset_core::ledger::guard;
use asset_core::ledger::reconcile::{
    ledger_release_summary, match_files, reconcile, tombstone_tally, AssetChange, AssetStatus,
    FileClass, HashAlgo, ReconcileInput, ReconcileOutput,
};
use asset_core::ledger::write::{first_mint, FirstMintInput, LedgerSnapshot};
use asset_core::ledger::{Ledger, LedgerEntry, LedgerStatus};
use asset_core::manifest::{kind_key, Manifest, ManifestEntry, ManifestHeader, MANIFEST_FORMAT};
use asset_core::pack::{PackYaml, SubpackLabel};
use asset_core::relpath::RelPath;
use asset_core::rules::RulePack;
use asset_core::subpack::{self, IdentityInput};
use asset_core::types::{AssetId, BlobHash, ContentHash, Sha256Hash, SubpackId};
use sha2::{Digest, Sha256};

// ---------------------------------------------------------------------------------------------
// Fixture helpers
// ---------------------------------------------------------------------------------------------

type Files = Vec<(String, Vec<u8>)>;

fn files(list: &[(&str, &str)]) -> Files {
    list.iter()
        .map(|(p, b)| ((*p).to_owned(), b.as_bytes().to_vec()))
        .collect()
}

fn sha(bytes: &[u8]) -> Sha256Hash {
    let hex: String = Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    Sha256Hash::from_hex(&hex).unwrap()
}

fn clock() -> FixedClock {
    FixedClock("2026-11-17T00:00:00Z".into())
}

fn pack_yaml() -> PackYaml {
    PackYaml::new("p1".parse().unwrap())
}

fn rules() -> RulePack {
    RulePack::default_pack()
}

/// A manifest over `files` declaring `hashes`; sub-pack map from `map`, or `first_release`.
fn manifest(
    version: &str,
    seq: u64,
    files: &Files,
    hashes: &[&str],
    map: Option<BTreeMap<String, SubpackId>>,
) -> Manifest {
    let b3 = hashes.contains(&"blake3");
    let s2 = hashes.contains(&"sha256");
    let mut entries: Vec<ManifestEntry> = files
        .iter()
        .map(|(p, b)| {
            let path = RelPath::parse(p).unwrap();
            ManifestEntry {
                kind: kind_key(&path),
                path,
                size: b.len() as u64,
                blake3: b3.then(|| BlobHash::of(b)),
                sha256: s2.then(|| sha(b)),
            }
        })
        .collect();
    entries.sort_by(|a, b| a.path.as_str().as_bytes().cmp(b.path.as_str().as_bytes()));
    let mut m = Manifest {
        header: ManifestHeader {
            format: MANIFEST_FORMAT,
            pack: "p1".parse().unwrap(),
            version: version.parse().unwrap(),
            seq,
            hashes: hashes.iter().map(|h| (*h).to_owned()).collect(),
            files: entries.len() as u64,
            bytes: entries.iter().map(|e| e.size).sum(),
            ignored: 0,
            source: "scan".into(),
            created: String::new(),
            subpacks: BTreeMap::new(),
            subpack_signals: BTreeMap::new(),
        },
        entries,
        unreadable: 0,
    };
    match map {
        Some(map) => m.header.subpacks = map,
        None => subpack::first_release(&m.entries).apply_to(&mut m.header),
    }
    m
}

fn group(m: &Manifest, files: &Files, rules: &RulePack) -> GroupResult {
    let bytes: BTreeMap<&str, &[u8]> = files
        .iter()
        .map(|(p, b)| (p.as_str(), b.as_slice()))
        .collect();
    group_release(
        &group_files_from_manifest(m),
        &subpack_lookup(m),
        rules,
        &mut |p: &RelPath| Ok(bytes[p.as_str()].to_vec()),
    )
}

fn snapshot(l: Ledger) -> LedgerSnapshot {
    LedgerSnapshot {
        hash: BlobHash::of(&l.to_bytes()),
        ledger: l,
    }
}

struct Rel {
    m: Manifest,
    g: GroupResult,
}

fn release(version: &str, seq: u64, f: &Files, rules: &RulePack) -> Rel {
    let m = manifest(version, seq, f, &["blake3", "sha256"], None);
    let g = group(&m, f, rules);
    Rel { m, g }
}

/// The first release `1` (seq 1) of pack `p1`, minted with `IdMinter::seeded(1)`.
fn first(f: &Files) -> (Rel, LedgerSnapshot) {
    let r = release("1", 1, f, &rules());
    let l = first_mint(FirstMintInput {
        groups: &r.g,
        manifest: &r.m,
        pack_yaml: &pack_yaml(),
        clock: &clock(),
        minter: &mut IdMinter::seeded(1),
        id_taken: &|_| false,
        handle_issued: &|_| false,
    })
    .unwrap();
    (r, snapshot(l))
}

fn issued(prev: &LedgerSnapshot) -> (HashSet<AssetId>, HashSet<String>) {
    let ids = prev.ledger.entries.iter().map(|e| e.id.clone()).collect();
    let handles = prev
        .ledger
        .entries
        .iter()
        .flat_map(|e| std::iter::once(&e.handle).chain(&e.old_handles))
        .map(|h| h.to_string())
        .collect();
    (ids, handles)
}

fn run_with(
    prev: &LedgerSnapshot,
    prev_m: &Manifest,
    next: &Rel,
    py: &PackYaml,
    minter: &mut IdMinter,
    extra_taken: &dyn Fn(&AssetId) -> bool,
) -> Result<ReconcileOutput, CoreError> {
    let (ids, handles) = issued(prev);
    reconcile(ReconcileInput {
        prev,
        prev_manifest: prev_m,
        next_manifest: &next.m,
        groups: &next.g,
        pack_yaml: py,
        clock: &clock(),
        minter,
        id_taken: &|id| ids.contains(id) || extra_taken(id),
        handle_issued: &|h| handles.contains(h),
    })
}

/// Release `version`/`seq` over `f`, reconciled against `prev` with the default rules.
fn update(
    prev: &Rel,
    snap: &LedgerSnapshot,
    version: &str,
    seq: u64,
    f: &Files,
) -> (Rel, ReconcileOutput) {
    let next = release(version, seq, f, &rules());
    let out = run_with(
        snap,
        &prev.m,
        &next,
        &pack_yaml(),
        &mut IdMinter::seeded(2),
        &|_| false,
    )
    .unwrap();
    (next, out)
}

fn line<'a>(l: &'a Ledger, id: &AssetId) -> &'a LedgerEntry {
    l.entries.iter().find(|e| &e.id == id).unwrap()
}

/// The ledger line whose sub-pack and key are given (active first).
fn by_key<'a>(l: &'a Ledger, subpack: &str, key: &str) -> &'a LedgerEntry {
    l.entries
        .iter()
        .filter(|e| e.subpack.as_str() == subpack && e.key == key)
        .min_by_key(|e| e.status != LedgerStatus::Active)
        .unwrap_or_else(|| panic!("no ledger line {subpack}/{key}"))
}

fn change<'a>(out: &'a ReconcileOutput, id: &AssetId) -> &'a AssetChange {
    out.changes.iter().find(|c| &c.id == id).unwrap()
}

fn class_of(out: &ReconcileOutput, path: &str) -> FileClass {
    out.files
        .by_new(&RelPath::parse(path).unwrap())
        .unwrap()
        .class
}

// ---------------------------------------------------------------------------------------------
// File level
// ---------------------------------------------------------------------------------------------

#[test]
fn byte_copy_sorting_first_keeps_original_id() {
    let v1 = files(&[("S/B/x.fbx", "X")]);
    let (r1, s1) = first(&v1);
    let v2 = files(&[("S/A Copy/x.fbx", "X"), ("S/B/x.fbx", "X")]);
    let (_, out) = update(&r1, &s1, "2", 2, &v2);

    assert_eq!(class_of(&out, "S/B/x.fbx"), FileClass::Unchanged);
    assert_eq!(class_of(&out, "S/A Copy/x.fbx"), FileClass::New);
    let old = by_key(&s1.ledger, "s", "b/x");
    let kept = by_key(&out.ledger, "s", "b/x");
    assert_eq!(kept.id, old.id, "the original keeps its ID");
    assert_eq!(change(&out, &kept.id).status, AssetStatus::Unchanged);
    let copy = by_key(&out.ledger, "s", "a copy/x");
    assert_eq!(change(&out, &copy.id).status, AssetStatus::New);
    assert_eq!(out.minted, vec![copy.id.clone()]);
}

#[test]
fn passes_complete_in_order() {
    // `S/a.png` changed; `S/z.png` carries the old bytes of `S/a.png`. Pass 2 (z) claims the old
    // file before pass 3 (a) can: a per-file interleaving would call `a` changed and `z` new.
    let v1 = files(&[("S/a.png", "A1")]);
    let (r1, s1) = first(&v1);
    let v2 = files(&[("S/a.png", "A2"), ("S/z.png", "A1")]);
    let (_, out) = update(&r1, &s1, "2", 2, &v2);
    assert_eq!(class_of(&out, "S/z.png"), FileClass::MovedBlobOnly);
    assert_eq!(class_of(&out, "S/a.png"), FileClass::New);
    let z = out
        .files
        .by_new(&RelPath::parse("S/z.png").unwrap())
        .unwrap();
    assert_eq!(z.old.as_ref().unwrap().as_str(), "S/a.png");
    assert_eq!(
        out.files
            .by_old(&RelPath::parse("S/a.png").unwrap())
            .unwrap()
            .path
            .as_str(),
        "S/z.png"
    );
    assert!(out.files.removed.is_empty());
}

#[test]
fn moved_blob_only_prefers_same_subpack_then_old_path_order() {
    let map = |pairs: &[(&str, &str)]| -> BTreeMap<String, SubpackId> {
        pairs
            .iter()
            .map(|(f, s)| ((*f).to_owned(), s.parse().unwrap()))
            .collect()
    };
    let old = manifest(
        "1",
        1,
        &files(&[("A/q.png", "H"), ("B/r.png", "H"), ("B/s.png", "H")]),
        &["blake3"],
        Some(map(&[("A", "a"), ("B", "b")])),
    );
    let new = manifest(
        "2",
        2,
        &files(&[("B/t.png", "H"), ("B/u.png", "H"), ("B/v.png", "H")]),
        &["blake3"],
        Some(map(&[("B", "b")])),
    );
    let m = match_files(&old, &new).unwrap();
    let claimed: Vec<(&str, FileClass, &str)> = m
        .matches
        .iter()
        .map(|x| (x.path.as_str(), x.class, x.old.as_ref().unwrap().as_str()))
        .collect();
    assert_eq!(
        claimed,
        vec![
            ("B/t.png", FileClass::MovedBlobOnly, "B/r.png"),
            ("B/u.png", FileClass::MovedBlobOnly, "B/s.png"),
            ("B/v.png", FileClass::MovedBlobOnly, "A/q.png"),
        ]
    );
    assert_eq!(m.counts.moved_blob_only, 3);
    assert_eq!(m.counts.removed, 0);
}

#[test]
fn no_common_hash_refused() {
    let f = files(&[("S/a.png", "A")]);
    let b3 = manifest("1", 1, &f, &["blake3"], None);
    let s2 = manifest("2", 2, &f, &["sha256"], None);
    for r in [match_files(&b3, &s2), match_files(&s2, &b3)] {
        assert!(matches!(r, Err(CoreError::Guard(GuardError::NoCommonHash))));
    }
    assert!(matches!(
        HashAlgo::common(&b3.header, &s2.header),
        Err(CoreError::Guard(GuardError::NoCommonHash))
    ));
}

#[test]
fn sha256_used_when_previous_lacks_blake3() {
    let v1 = manifest(
        "1",
        1,
        &files(&[
            ("S/a.png", "A"),
            ("S/b.png", "B"),
            ("S/c.png", "C1"),
            ("S/gone.png", "G"),
        ]),
        &["sha256"],
        None,
    );
    let v2 = manifest(
        "2",
        2,
        &files(&[
            ("S/a.png", "A"),
            ("S/b2.png", "B"),
            ("S/c.png", "C2"),
            ("S/d.png", "D"),
        ]),
        &["blake3", "sha256"],
        None,
    );
    assert_eq!(
        HashAlgo::common(&v1.header, &v2.header).unwrap(),
        HashAlgo::Sha256
    );
    let m = match_files(&v1, &v2).unwrap();
    assert_eq!(m.algo, HashAlgo::Sha256);
    let c = m.counts;
    assert_eq!(
        (
            c.unchanged,
            c.moved_same_key,
            c.moved_blob_only,
            c.changed,
            c.new,
            c.removed
        ),
        (1, 0, 1, 1, 1, 1)
    );
    assert_eq!(m.removed[0].as_str(), "S/gone.png");
    // Both carry BLAKE3: BLAKE3 wins.
    let v3 = manifest(
        "3",
        3,
        &files(&[("S/a.png", "A")]),
        &["sha256", "blake3"],
        None,
    );
    assert_eq!(
        HashAlgo::common(&v2.header, &v3.header).unwrap(),
        HashAlgo::Blake3
    );
}

#[test]
fn manifest_against_itself_is_all_unchanged() {
    let f = files(&[
        ("S/a.png", "A"),
        ("S/A.png", "A2"), // key twin
        ("S/b.png", "A"),  // byte copy
        ("T/fbx/m.fbx", "M"),
        ("root.txt", "R"),
    ]);
    let m = manifest("1", 1, &f, &["blake3", "sha256"], None);
    let r = match_files(&m, &m).unwrap();
    assert!(r.matches.iter().all(|x| x.class == FileClass::Unchanged));
    assert!(r.matches.iter().all(|x| x.old.as_ref() == Some(&x.path)));
    assert!(r.removed.is_empty());
    assert_eq!(r.counts.unchanged, f.len());
}

// ---------------------------------------------------------------------------------------------
// Asset level
// ---------------------------------------------------------------------------------------------

const GLTF_M2: &str = r#"{"buffers":[{"uri":"M2.bin"}]}"#;
const GLTF_C2: &str = r#"{"buffers":[{"uri":"c2.bin"}]}"#;
const GLTF_EMPTY: &str = r#"{"asset":{"version":"2.0"}}"#;

#[test]
fn statuses_cover_every_rule() {
    let v1 = files(&[
        ("S/u.png", "U"),               // unchanged
        ("S/old/m1.png", "M1"),         // moved: primary moved (blob only)
        ("S/m2/gltf/m2.gltf", GLTF_M2), // moved: only its companion moved (case)
        ("S/m2/gltf/M2.bin", "M2BIN"),
        ("S/Case.png", "M3"),           // moved: primary moved (same key)
        ("S/c1.png", "C1"),             // changed: primary changed
        ("S/c2/gltf/c2.gltf", GLTF_C2), // changed: companion changed
        ("S/c2/gltf/c2.bin", "C2BIN"),
        ("S/c3/fbx/c3.fbx", "C3"), // changed: companion added (sibling image)
        ("S/c4/fbx/c4.fbx", "C4"), // changed: companion lost
        ("S/c4/fbx/tex.png", "C4TEX"),
        ("S/c5/fbx/c5.fbx", "C5"), // changed: format added
        ("S/c6/fbx/c6.fbx", "C6"), // changed: format lost
        ("S/c6/gltf/c6.gltf", GLTF_EMPTY),
        ("S/t.png", "T"), // tombstoned
    ]);
    let (r1, s1) = first(&v1);
    assert_eq!(
        s1.ledger.entries.len(),
        11,
        "11 old assets; with `S/n.png` 12"
    );
    let v2 = files(&[
        ("S/u.png", "U"),
        ("S/new/m1.png", "M1"),
        ("S/m2/gltf/m2.gltf", GLTF_M2),
        ("S/m2/gltf/m2.bin", "M2BIN"),
        ("S/case.png", "M3"),
        ("S/c1.png", "C1-edited"),
        ("S/c2/gltf/c2.gltf", GLTF_C2),
        ("S/c2/gltf/c2.bin", "C2BIN-edited"),
        ("S/c3/fbx/c3.fbx", "C3"),
        ("S/c3/fbx/tex.png", "C3TEX"),
        ("S/c4/fbx/c4.fbx", "C4"),
        ("S/c5/fbx/c5.fbx", "C5"),
        ("S/c5/gltf/c5.gltf", GLTF_EMPTY),
        ("S/c6/fbx/c6.fbx", "C6"),
        ("S/n.png", "N"), // new
    ]);
    let (_, out) = update(&r1, &s1, "2", 2, &v2);
    let status = |key: &str| {
        let old = by_key(&s1.ledger, "s", key);
        change(&out, &old.id).status
    };
    assert_eq!(class_of(&out, "S/m2/gltf/m2.bin"), FileClass::MovedSameKey);
    assert_eq!(class_of(&out, "S/case.png"), FileClass::MovedSameKey);
    assert_eq!(class_of(&out, "S/new/m1.png"), FileClass::MovedBlobOnly);
    assert_eq!(status("u.png"), AssetStatus::Unchanged);
    assert_eq!(status("old/m1.png"), AssetStatus::Moved);
    assert_eq!(status("m2/m2"), AssetStatus::Moved);
    assert_eq!(status("case.png"), AssetStatus::Moved);
    assert_eq!(status("c1.png"), AssetStatus::Changed);
    assert_eq!(status("c2/c2"), AssetStatus::Changed);
    assert_eq!(status("c3/c3"), AssetStatus::Changed);
    assert_eq!(status("c4/c4"), AssetStatus::Changed);
    assert_eq!(status("c5/c5"), AssetStatus::Changed);
    assert_eq!(status("c6/c6"), AssetStatus::Changed);
    assert_eq!(status("t.png"), AssetStatus::Tombstoned);
    let n = by_key(&out.ledger, "s", "n.png");
    assert_eq!(change(&out, &n.id).status, AssetStatus::New);

    let c5 = change(&out, &by_key(&s1.ledger, "s", "c5/c5").id);
    assert_eq!(
        (c5.formats_added.clone(), c5.formats_lost.clone()),
        (vec!["gltf".to_owned()], vec![])
    );
    let c6 = change(&out, &by_key(&s1.ledger, "s", "c6/c6").id);
    assert_eq!(
        (c6.formats_added.clone(), c6.formats_lost.clone()),
        (vec![], vec!["gltf".to_owned()])
    );
    let c = out.counts;
    assert_eq!(
        (
            c.unchanged,
            c.moved,
            c.changed,
            c.new,
            c.tombstoned,
            c.revived
        ),
        (1, 3, 6, 1, 1, 0)
    );
    // Carried lines: `changed_in` only for changed ones; moved lines take the new paths.
    let m1 = line(&out.ledger, &by_key(&s1.ledger, "s", "old/m1.png").id);
    assert_eq!(m1.key, "new/m1.png");
    assert_eq!(m1.changed_in, None);
    assert_eq!(m1.last_seen.as_str(), "2");
    let c1 = line(&out.ledger, &by_key(&s1.ledger, "s", "c1.png").id);
    assert_eq!(c1.changed_in.as_ref().map(|v| v.as_str()), Some("2"));
    assert_eq!(c1.first_seen.as_str(), "1");
    assert_eq!(out.reclassify.len(), 7);
}

#[test]
fn companions_never_vote() {
    let tex = "TEX";
    let v1 = files(&[
        ("S/gltf/a.gltf", r#"{"images":[{"uri":"tex.png"}]}"#),
        ("S/gltf/tex.png", tex),
    ]);
    let (r1, s1) = first(&v1);
    assert_eq!(s1.ledger.entries.len(), 1);
    let v2 = files(&[
        (
            "S/gltf/b.gltf",
            r#"{"images":[{"uri":"tex.png"}],"asset":{"generator":"b"}}"#,
        ),
        ("S/gltf/tex.png", tex),
    ]);
    let (_, out) = update(&r1, &s1, "2", 2, &v2);
    assert_eq!(class_of(&out, "S/gltf/tex.png"), FileClass::Unchanged);
    let b = by_key(&out.ledger, "s", "b");
    assert_eq!(change(&out, &b.id).status, AssetStatus::New);
    assert_eq!(out.minted, vec![b.id.clone()]);
    let a = &s1.ledger.entries[0];
    assert_eq!(change(&out, &a.id).status, AssetStatus::Tombstoned);
}

#[test]
fn vote_ties_prefer_equal_key_then_lower_id() {
    let v1 = files(&[("S/fbx/x.fbx", "F1"), ("S/gltf/y.gltf", GLTF_EMPTY)]);
    let (r1, s1) = first(&v1);
    let x = by_key(&s1.ledger, "s", "x").id.clone();
    let y = by_key(&s1.ledger, "s", "y").id.clone();

    // Group `x` gets one vote from X (fbx unchanged) and one from Y (gltf moved by blob).
    let v2 = files(&[("S/fbx/x.fbx", "F1"), ("S/gltf/x.gltf", GLTF_EMPTY)]);
    let (_, out) = update(&r1, &s1, "2", 2, &v2);
    assert_eq!(
        by_key(&out.ledger, "s", "x").id,
        x,
        "equal key wins the tie"
    );
    assert_eq!(change(&out, &y).status, AssetStatus::Tombstoned);

    // Group `z`: one vote each, neither key equal: the lower ID wins.
    let v2 = files(&[("S/fbx/z.fbx", "F1"), ("S/gltf/z.gltf", GLTF_EMPTY)]);
    let (_, out) = update(&r1, &s1, "2", 2, &v2);
    let lower = x.clone().min(y.clone());
    let higher = x.max(y);
    assert_eq!(by_key(&out.ledger, "s", "z").id, lower);
    // Both files moved by blob, and the asset gained the other format: changed.
    assert_eq!(change(&out, &lower).status, AssetStatus::Changed);
    assert_eq!(change(&out, &higher).status, AssetStatus::Tombstoned);
}

#[test]
fn revival_by_key_then_by_hash() {
    let v1 = files(&[("S/a.png", "A1"), ("S/b.png", "B1"), ("S/keep.png", "K")]);
    let (r1, s1) = first(&v1);
    let a = by_key(&s1.ledger, "s", "a.png").id.clone();
    let b = by_key(&s1.ledger, "s", "b.png").id.clone();
    let (r2, out2) = update(&r1, &s1, "2", 2, &files(&[("S/keep.png", "K")]));
    assert_eq!(out2.counts.tombstoned, 2);
    let s2 = snapshot(out2.ledger.clone());

    let v3 = files(&[
        ("S/a.png", "A2"),       // same key, new bytes: revived by key
        ("S/other/b.png", "B1"), // new key, old bytes: revived by primary hash
        ("S/keep.png", "K"),
    ]);
    let (_, out3) = update(&r2, &s2, "3", 3, &v3);
    for (id, key) in [(&a, "a.png"), (&b, "other/b.png")] {
        assert_eq!(change(&out3, id).status, AssetStatus::Revived, "{key}");
        let l = line(&out3.ledger, id);
        assert_eq!(l.key, key);
        assert_eq!(l.status, LedgerStatus::Active);
        assert_eq!(l.changed_in.as_ref().map(|v| v.as_str()), Some("3"));
        assert_eq!(l.last_seen.as_str(), "3");
        assert_eq!(l.first_seen.as_str(), "1");
        assert!(out3.reclassify.contains(id));
    }
    assert_eq!(out3.counts.revived, 2);
    assert_eq!(out3.counts.new, 0);
    assert!(out3.minted.is_empty());
}

/// WP-33 L2: revival goes through lookups by (sub-pack, key) and by digest; the choice among
/// several candidates is still the lowest ID, and a key match beats a hash match.
#[test]
fn revival_lookup_keeps_lowest_id_and_key_first() {
    let v1 = files(&[
        ("S/a.png", "X"),
        ("S/b.png", "X"), // same bytes as a.png
        ("S/c.png", "C"),
        ("S/keep.png", "K"),
    ]);
    let (r1, s1) = first(&v1);
    let a = by_key(&s1.ledger, "s", "a.png").id.clone();
    let b = by_key(&s1.ledger, "s", "b.png").id.clone();
    let c = by_key(&s1.ledger, "s", "c.png").id.clone();
    let (r2, out2) = update(&r1, &s1, "2", 2, &files(&[("S/keep.png", "K")]));
    assert_eq!(out2.counts.tombstoned, 3);
    let s2 = snapshot(out2.ledger.clone());
    // `d.png` matches a and b by hash only: the lower ID wins. `c.png` has c's key (new bytes).
    let v3 = files(&[("S/d.png", "X"), ("S/c.png", "C2"), ("S/keep.png", "K")]);
    let (_, out3) = update(&r2, &s2, "3", 3, &v3);
    let lower = a.clone().min(b.clone());
    let higher = a.max(b);
    assert_eq!(change(&out3, &lower).status, AssetStatus::Revived);
    assert_eq!(line(&out3.ledger, &lower).key, "d.png");
    assert_eq!(line(&out3.ledger, &higher).status, LedgerStatus::Tombstoned);
    assert_eq!(change(&out3, &c).status, AssetStatus::Revived);
    assert_eq!(line(&out3.ledger, &c).key, "c.png");
    assert_eq!(out3.counts.revived, 2);
}

#[test]
fn handle_changes_only_with_stem_or_alias() {
    let v1 = files(&[("S/Dir/x.png", "X"), ("S/a.png", "A"), ("S/k.png", "K")]);
    let (r1, s1) = first(&v1);
    let old = |key: &str| by_key(&s1.ledger, "s", key).clone();
    let (x, a, k) = (old("dir/x.png"), old("a.png"), old("k.png"));

    let v2 = files(&[
        ("S/dir/x.png", "X"), // moved_same_key: handle kept
        ("S/b.png", "A"),     // blob-only move to a new stem: new handle
        ("S/k.png", "K"),
    ]);
    let (r2, out) = update(&r1, &s1, "2", 2, &v2);
    assert_eq!(class_of(&out, "S/dir/x.png"), FileClass::MovedSameKey);
    let lx = line(&out.ledger, &x.id);
    assert_eq!(lx.handle, x.handle);
    assert!(lx.old_handles.is_empty());
    assert_eq!(change(&out, &x.id).old_handle, None);

    let la = line(&out.ledger, &a.id);
    assert_eq!(la.handle.as_str(), "p1/s/b");
    assert_eq!(la.old_handles, vec![a.handle.clone()]);
    assert_eq!(change(&out, &a.id).old_handle, Some(a.handle.clone()));
    assert_eq!(line(&out.ledger, &k.id).handle, k.handle);
    guard::check_transition(Some(&s1), &out.ledger).unwrap();

    // Alias change in pack.yaml, same files: every handle in `s` is recomputed.
    let s2 = snapshot(out.ledger.clone());
    let r3 = release("3", 3, &v2, &rules());
    let mut py = pack_yaml();
    py.subpacks.insert(
        "s".parse().unwrap(),
        SubpackLabel {
            alias: Some("sx".into()),
            ..SubpackLabel::default()
        },
    );
    let out3 = run_with(&s2, &r2.m, &r3, &py, &mut IdMinter::seeded(3), &|_| false).unwrap();
    let lk = line(&out3.ledger, &k.id);
    assert_eq!(lk.handle.as_str(), "p1/sx/k");
    assert_eq!(lk.old_handles, vec![k.handle.clone()]);
    let la = line(&out3.ledger, &a.id);
    assert_eq!(la.handle.as_str(), "p1/sx/b");
    assert_eq!(
        la.old_handles,
        vec![a.handle.clone(), "p1/s/b".parse().unwrap()]
    );
    assert_eq!(change(&out3, &k.id).status, AssetStatus::Unchanged);
    guard::check_transition(Some(&s2), &out3.ledger).unwrap();
}

#[test]
fn tombstoned_line_keeps_files_and_last_seen() {
    let v1 = files(&[("S/a.png", "A"), ("S/b.png", "B")]);
    let (r1, s1) = first(&v1);
    let b = by_key(&s1.ledger, "s", "b.png").clone();
    let (_, out) = update(&r1, &s1, "2", 2, &files(&[("S/a.png", "A")]));
    let mut expected = b.clone();
    expected.status = LedgerStatus::Tombstoned;
    assert_eq!(line(&out.ledger, &b.id), &expected);
    assert_eq!(expected.last_seen.as_str(), "1");
}

#[test]
fn gate_is_strictly_above_twenty_percent() {
    let mut v1: Files = Vec::new();
    for i in 0..5 {
        v1.push((format!("A/a{i}.png"), format!("A{i}").into_bytes()));
    }
    for i in 0..9 {
        v1.push((format!("B/b{i}.png"), format!("B{i}").into_bytes()));
    }
    let (r1, s1) = first(&v1);
    let v2: Files = v1
        .iter()
        .filter(|(p, _)| !matches!(p.as_str(), "A/a0.png" | "B/b0.png" | "B/b1.png"))
        .cloned()
        .collect();
    let (_, out) = update(&r1, &s1, "2", 2, &v2);
    let t = |slug: &str| {
        out.subpacks
            .iter()
            .find(|t| t.slug.as_str() == slug)
            .unwrap()
            .clone()
    };
    let (ta, tb) = (t("a"), t("b"));
    assert_eq!(
        (ta.tombstoned, ta.active_before, ta.gate_fires()),
        (1, 5, false)
    );
    assert_eq!(
        (tb.tombstoned, tb.active_before, tb.gate_fires()),
        (2, 9, true)
    );
    assert_eq!(ta.folder.as_deref(), Some("A"));
    assert_eq!(out.blocking(), vec![&tb.slug]);
    let from_ledgers = tombstone_tally(&s1.ledger, &out.ledger);
    let counts =
        |v: &[asset_core::ledger::reconcile::SubpackTally]| -> Vec<(String, usize, usize)> {
            v.iter()
                .filter(|t| t.active_before > 0)
                .map(|t| (t.slug.to_string(), t.active_before, t.tombstoned))
                .collect()
        };
    assert_eq!(counts(&from_ledgers), counts(&out.subpacks));
}

#[test]
fn proposed_ledger_passes_guard() {
    let v1 = files(&[("S/a.png", "A"), ("S/b.png", "B"), ("T/fbx/m.fbx", "M")]);
    let (r1, s1) = first(&v1);
    let v2 = files(&[("S/a.png", "A2"), ("S/c.png", "C"), ("T/fbx/m.fbx", "M")]);
    let (r2, out) = update(&r1, &s1, "2", 2, &v2);
    guard::check_transition(Some(&s1), &out.ledger).unwrap();
    let h = &out.ledger.header;
    assert_eq!(h.prev, Some(s1.hash));
    assert_eq!(h.release, r2.m.header.version);
    assert_eq!(u64::from(h.seq), r2.m.header.seq);
    assert_eq!(h.created, "2026-11-17T00:00:00Z");
    assert_eq!(
        (h.assets, h.active, h.tombstoned),
        (out.ledger.entries.len(), 3, 1)
    );
    let ids: Vec<&AssetId> = out.ledger.entries.iter().map(|e| &e.id).collect();
    let mut sorted = ids.clone();
    sorted.sort();
    assert_eq!(ids, sorted);
    let change_ids: Vec<&AssetId> = out.changes.iter().map(|c| &c.id).collect();
    assert_eq!(change_ids, sorted, "one change per line here, sorted by ID");
}

#[test]
fn minted_ids_avoid_every_taken_id() {
    let mut probe = IdMinter::seeded(9);
    let cands: Vec<AssetId> = (0..5).map(|_| probe.mint(&|_: &AssetId| false)).collect();
    let (r1, s1) = first(&files(&[("S/a.png", "A")]));
    let next = release(
        "2",
        2,
        &files(&[("S/a.png", "A"), ("S/b.png", "B"), ("S/c.png", "C")]),
        &rules(),
    );
    let rejected: Vec<AssetId> = cands[..3].to_vec();
    let out = run_with(
        &s1,
        &r1.m,
        &next,
        &pack_yaml(),
        &mut IdMinter::seeded(9),
        &|id| rejected.contains(id),
    )
    .unwrap();
    assert_eq!(out.minted, cands[3..].to_vec());
    for id in &rejected {
        assert!(out.ledger.entries.iter().all(|e| &e.id != id));
    }
    // `minted` is in mint order = ascending group key.
    assert_eq!(by_key(&out.ledger, "s", "b.png").id, cands[3]);
    assert_eq!(by_key(&out.ledger, "s", "c.png").id, cands[4]);
}

#[test]
fn deterministic_with_seed_and_clock() {
    let v1 = files(&[("S/a.png", "A"), ("S/b.png", "B"), ("T/fbx/m.fbx", "M")]);
    let v2 = files(&[
        ("S/a.png", "A"),
        ("S/x/b.png", "B"),
        ("S/n1.png", "N1"),
        ("S/n2.png", "N2"),
        ("T/gltf/m.gltf", GLTF_EMPTY),
    ]);
    let bytes = || {
        let (r1, s1) = first(&v1);
        let (_, out) = update(&r1, &s1, "2", 2, &v2);
        (s1.ledger.to_bytes(), out.ledger.to_bytes())
    };
    assert_eq!(bytes(), bytes());
}

#[test]
fn regroup_under_changed_rules() {
    // Under R1 the PNG is a `via: rule` companion of the FBX. R2 drops the pair and lists the PNG
    // as a standalone override (an override alone keeps it a companion too, §5.2).
    let r1_rules = RulePack::parse(
        "r1.yaml",
        "$rules: 1\npublisher: t\ngrouping:\n  companions:\n    - { rep: \"**/m.fbx\", files: \"tex/*.png\" }\n",
    )
    .unwrap();
    let r2_rules = RulePack::parse(
        "r2.yaml",
        "$rules: 1\npublisher: t\ngrouping:\n  standalone_overrides: [\"**/tex/m_tex.png\"]\n",
    )
    .unwrap();
    let f = files(&[
        ("S/m/fbx/m.fbx", "M"),
        ("S/m/fbx/tex/m_tex.png", "TEX"),
        ("S/other.png", "O"),
    ]);
    let r1 = release("1", 1, &f, &r1_rules);
    assert_eq!(r1.g.assets.len(), 2);
    let l1 = first_mint(FirstMintInput {
        groups: &r1.g,
        manifest: &r1.m,
        pack_yaml: &pack_yaml(),
        clock: &clock(),
        minter: &mut IdMinter::seeded(1),
        id_taken: &|_| false,
        handle_issued: &|_| false,
    })
    .unwrap();
    let s1 = snapshot(l1);
    let regrouped = Rel {
        m: r1.m.clone(),
        g: group(&r1.m, &f, &r2_rules),
    };
    assert_eq!(regrouped.g.assets.len(), 3);
    let out = run_with(
        &s1,
        &r1.m,
        &regrouped,
        &pack_yaml(),
        &mut IdMinter::seeded(2),
        &|_| false,
    )
    .unwrap();
    assert!(out
        .files
        .matches
        .iter()
        .all(|m| m.class == FileClass::Unchanged));
    let png = by_key(&out.ledger, "s", "m/fbx/tex/m_tex.png");
    assert_eq!(change(&out, &png.id).status, AssetStatus::New);
    let owner = by_key(&out.ledger, "s", "m/m");
    assert_eq!(change(&out, &owner.id).status, AssetStatus::Changed);
    assert_eq!(owner.changed_in, None, "a regroup changes no content");
    assert_eq!(owner.last_seen.as_str(), "1");
    let other = by_key(&out.ledger, "s", "other.png");
    assert_eq!(change(&out, &other.id).status, AssetStatus::Unchanged);
    let h = &out.ledger.header;
    assert_eq!((h.release.as_str(), h.seq, h.prev), ("1", 1, Some(s1.hash)));
    guard::check_transition(Some(&s1), &out.ledger).unwrap();
}

/// xorshift64*: a dependency-free generator for the property test.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn chance(&mut self, pct: u64) -> bool {
        self.next() % 100 < pct
    }
}

fn random_release(rng: &mut Rng) -> Files {
    let tops = ["Alpha", "Beta", "Gamma"];
    let mids = ["", "props/", "fbx/", "gltf/", "Deep/er/"];
    let names = ["rock", "Tree", "crate", "barrel", "Wall", "door"];
    let exts = ["png", "fbx", "txt"];
    let mut out: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    for _ in 0..(4 + rng.below(14)) {
        let mid = mids[rng.below(mids.len())];
        let ext = if mid == "gltf/" {
            "gltf"
        } else if mid == "fbx/" {
            "fbx"
        } else {
            exts[rng.below(exts.len())]
        };
        let p = format!(
            "{}/{}{}{}.{}",
            tops[rng.below(tops.len())],
            mid,
            names[rng.below(names.len())],
            rng.below(3),
            ext
        );
        // A small byte alphabet so byte copies happen on their own.
        out.insert(p, format!("b{}", rng.below(12)).into_bytes());
    }
    out.into_iter().collect()
}

fn mutate(rng: &mut Rng, f: &Files) -> Files {
    let mut out: BTreeMap<String, Vec<u8>> = f.iter().cloned().collect();
    let renames = [
        ("props/", "Props/"),
        ("Deep/er/", "deep/ER/"),
        ("props/", "moved/"),
    ];
    for (p, b) in f {
        let r = rng.below(100);
        if r < 10 {
            out.remove(p); // deletion
        } else if r < 20 {
            out.insert(p.clone(), [b.as_slice(), b"+edit"].concat()); // edit
        } else if r < 30 {
            // case change of the file name
            out.remove(p);
            let (dir, name) = p.rsplit_once('/').unwrap();
            let flipped: String = name
                .chars()
                .map(|c| {
                    if c.is_ascii_lowercase() {
                        c.to_ascii_uppercase()
                    } else {
                        c.to_ascii_lowercase()
                    }
                })
                .collect();
            let ext_fixed = match flipped.rsplit_once('.') {
                Some((stem, ext)) => format!("{stem}.{}", ext.to_ascii_lowercase()),
                None => flipped,
            };
            out.insert(format!("{dir}/{ext_fixed}"), b.clone());
        } else if r < 40 {
            // byte copy elsewhere
            let (dir, name) = p.rsplit_once('/').unwrap();
            out.insert(format!("{dir}/copy/{name}"), b.clone());
        }
    }
    if rng.chance(30) {
        let (from, to) = renames[rng.below(renames.len())];
        out = out
            .into_iter()
            .map(|(p, b)| (p.replacen(from, to, 1), b))
            .collect();
    }
    if rng.chance(15) {
        // top-folder rename (a re-released sub-pack)
        out = out
            .into_iter()
            .map(|(p, b)| (p.replacen("Beta/", "Beta 2/", 1), b))
            .collect();
    }
    for _ in 0..rng.below(3) {
        out.insert(
            format!("Gamma/new{}.png", rng.below(5)),
            format!("b{}", rng.below(14)).into_bytes(),
        );
    }
    out.into_iter().collect()
}

#[test]
fn random_renames_and_copies_never_share_an_id() {
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    let mut seen_files = asset_core::ledger::reconcile::FileCounts::default();
    let mut seen_assets = asset_core::ledger::reconcile::AssetCounts::default();
    let mut new_slugs = 0usize;
    for case in 0..500 {
        let v1 = random_release(&mut rng);
        let v2 = mutate(&mut rng, &v1);
        let (r1, s1) = first(&v1);
        // The new sub-pack map through identity matching, as staging does.
        let mut m2 = manifest("2", 2, &v2, &["blake3", "sha256"], None);
        let used: BTreeSet<SubpackId> =
            r1.m.header
                .subpacks
                .values()
                .cloned()
                .chain(s1.ledger.entries.iter().map(|e| e.subpack.clone()))
                .collect();
        subpack::identify(&IdentityInput {
            prev: &r1.m,
            next: &m2.entries,
            algo: HashAlgo::Blake3,
            used: &used,
        })
        .unwrap()
        .apply_to(&mut m2.header);
        new_slugs += m2
            .header
            .subpack_signals
            .values()
            .filter(|s| s.as_str() == "new")
            .count();
        let g2 = group(&m2, &v2, &rules());
        let r2 = Rel { m: m2, g: g2 };
        let out = run_with(
            &s1,
            &r1.m,
            &r2,
            &pack_yaml(),
            &mut IdMinter::seeded(case),
            &|_| false,
        )
        .unwrap_or_else(|e| panic!("case {case}: {e}\nv1 {v1:?}\nv2 {v2:?}"));
        let (f, a) = (out.files.counts, out.counts);
        seen_files.unchanged += f.unchanged;
        seen_files.moved_same_key += f.moved_same_key;
        seen_files.moved_blob_only += f.moved_blob_only;
        seen_files.changed += f.changed;
        seen_files.new += f.new;
        seen_files.removed += f.removed;
        seen_assets.unchanged += a.unchanged;
        seen_assets.moved += a.moved;
        seen_assets.changed += a.changed;
        seen_assets.new += a.new;
        seen_assets.tombstoned += a.tombstoned;

        let l = &out.ledger;
        let ids: HashSet<&AssetId> = l.entries.iter().map(|e| &e.id).collect();
        assert_eq!(
            ids.len(),
            l.entries.len(),
            "case {case}: an ID on two lines"
        );
        let active = l
            .entries
            .iter()
            .filter(|e| e.status == LedgerStatus::Active)
            .count();
        assert_eq!(active, r2.g.assets.len(), "case {case}: one ID per group");
        assert!(
            s1.ledger.entries.iter().all(|e| ids.contains(&e.id)),
            "case {case}: an old ID left the ledger"
        );
        let old_active: HashSet<&AssetId> = s1
            .ledger
            .entries
            .iter()
            .filter(|e| e.status == LedgerStatus::Active)
            .map(|e| &e.id)
            .collect();
        let carried = out
            .changes
            .iter()
            .filter(|c| {
                old_active.contains(&c.id)
                    && matches!(
                        c.status,
                        AssetStatus::Unchanged | AssetStatus::Moved | AssetStatus::Changed
                    )
            })
            .count();
        assert_eq!(
            old_active.len(),
            carried + out.counts.tombstoned,
            "case {case}: old active != carried + tombstoned"
        );
        let olds: Vec<&RelPath> = out
            .files
            .matches
            .iter()
            .filter_map(|m| m.old.as_ref())
            .collect();
        let distinct: HashSet<&RelPath> = olds.iter().copied().collect();
        assert_eq!(
            distinct.len(),
            olds.len(),
            "case {case}: old file on two paths"
        );
        guard::check_transition(Some(&s1), l).unwrap_or_else(|e| panic!("case {case}: guard: {e}"));
    }
    // The generator really exercises every class (not a vacuous pass).
    let f = seen_files;
    assert!(
        [
            f.unchanged,
            f.moved_same_key,
            f.moved_blob_only,
            f.changed,
            f.new,
            f.removed
        ]
        .iter()
        .all(|n| *n > 0),
        "{f:?}"
    );
    let a = seen_assets;
    assert!(
        [a.unchanged, a.moved, a.changed, a.new, a.tombstoned]
            .iter()
            .all(|n| *n > 0),
        "{a:?}"
    );
    assert!(new_slugs > 0, "no sub-pack was ever minted anew");
}

#[test]
fn ledger_release_summary_counts() {
    let v1 = files(&[
        ("S/u.png", "U"),
        ("S/m.png", "M"),
        ("S/c.png", "C1"),
        ("S/t.png", "T"),
    ]);
    let (r1, s1) = first(&v1);
    let v2 = files(&[
        ("S/u.png", "U"),
        ("S/moved/m.png", "M"),
        ("S/c.png", "C2"),
        ("S/n.png", "N"),
    ]);
    let (_, out) = update(&r1, &s1, "2", 2, &v2);
    let s = ledger_release_summary(&out.ledger, &"1".parse().unwrap());
    let ids = |key: &str| vec![by_key(&out.ledger, "s", key).id.clone()];
    let mut carried = ids("u.png");
    carried.extend(ids("moved/m.png"));
    carried.sort();
    assert_eq!(s[&AssetStatus::New], ids("n.png"));
    assert_eq!(s[&AssetStatus::Changed], ids("c.png"));
    assert_eq!(s[&AssetStatus::Tombstoned], ids("t.png"));
    assert_eq!(s[&AssetStatus::Unchanged], carried);
    assert_eq!(s.len(), 4);
    // Against the release before, nothing was tombstoned "now".
    let first_summary = ledger_release_summary(&s1.ledger, &"0".parse().unwrap());
    assert_eq!(first_summary[&AssetStatus::New].len(), 4);
    assert!(first_summary[&AssetStatus::Tombstoned].is_empty());
}

#[test]
fn reconcile_refuses_inconsistent_inputs() {
    let v1 = files(&[("S/a.png", "A")]);
    let (r1, s1) = first(&v1);
    // A new release whose seq is not above the committed one.
    let stale = release("2", 1, &v1, &rules());
    let r = run_with(
        &s1,
        &r1.m,
        &stale,
        &pack_yaml(),
        &mut IdMinter::seeded(2),
        &|_| false,
    );
    assert!(matches!(r, Err(CoreError::Invalid(_))));
    // A previous manifest that is not the one the ledger commits.
    let other = release("9", 9, &v1, &rules());
    let next = release("10", 10, &v1, &rules());
    let r = run_with(
        &s1,
        &other.m,
        &next,
        &pack_yaml(),
        &mut IdMinter::seeded(2),
        &|_| false,
    );
    assert!(matches!(r, Err(CoreError::Invalid(_))));
}

#[test]
fn signals_and_folders_reach_the_tally() {
    let v1 = files(&[
        ("Dungeon/a.png", "A"),
        ("Dungeon/b.png", "B"),
        ("x.txt", "X"),
    ]);
    let (r1, s1) = first(&v1);
    let v2 = files(&[
        ("Dungeon 2/a.png", "A"),
        ("Dungeon 2/b.png", "B"),
        ("Fresh/c.png", "C"),
        ("x.txt", "X"),
    ]);
    let mut m2 = manifest("2", 2, &v2, &["blake3", "sha256"], None);
    let used: BTreeSet<SubpackId> = r1.m.header.subpacks.values().cloned().collect();
    subpack::identify(&IdentityInput {
        prev: &r1.m,
        next: &m2.entries,
        algo: HashAlgo::Blake3,
        used: &used,
    })
    .unwrap()
    .apply_to(&mut m2.header);
    let g2 = group(&m2, &v2, &rules());
    let out = run_with(
        &s1,
        &r1.m,
        &Rel { m: m2, g: g2 },
        &pack_yaml(),
        &mut IdMinter::seeded(2),
        &|_| false,
    )
    .unwrap();
    let t: BTreeMap<String, (Option<String>, Option<String>, usize)> = out
        .subpacks
        .iter()
        .map(|t| {
            (
                t.slug.to_string(),
                (
                    t.folder.clone(),
                    t.signal.and_then(|s| s.header_text()),
                    t.active_before,
                ),
            )
        })
        .collect();
    assert_eq!(
        t["dungeon"],
        (Some("Dungeon 2".into()), Some("blob:1.000".into()), 2)
    );
    assert_eq!(t["fresh"], (Some("Fresh".into()), Some("new".into()), 0));
    assert_eq!(t["_root"], (Some(String::new()), None, 1));
    assert_eq!(out.counts.moved, 2);
}

#[test]
fn ledger_h_is_blake3_when_the_new_manifest_has_it() {
    // v1 imported with SHA-256 only; v2 scanned with both: carried lines take BLAKE3, the
    // tombstoned line keeps its SHA-256 `h` (§18.2 rule 4).
    let v1f = files(&[("S/a.png", "A"), ("S/b.png", "B")]);
    let m1 = manifest("1", 1, &v1f, &["sha256"], None);
    let g1 = group(&m1, &v1f, &rules());
    let l1 = first_mint(FirstMintInput {
        groups: &g1,
        manifest: &m1,
        pack_yaml: &pack_yaml(),
        clock: &clock(),
        minter: &mut IdMinter::seeded(1),
        id_taken: &|_| false,
        handle_issued: &|_| false,
    })
    .unwrap();
    let s1 = snapshot(l1);
    let next = release("2", 2, &files(&[("S/a.png", "A")]), &rules());
    let out = run_with(
        &s1,
        &m1,
        &next,
        &pack_yaml(),
        &mut IdMinter::seeded(2),
        &|_| false,
    )
    .unwrap();
    assert_eq!(out.files.algo, HashAlgo::Sha256);
    let a = by_key(&out.ledger, "s", "a.png");
    assert!(matches!(a.reps["png"].h, ContentHash::B3(_)));
    assert_eq!(change(&out, &a.id).status, AssetStatus::Unchanged);
    let b = by_key(&out.ledger, "s", "b.png");
    assert_eq!(b.status, LedgerStatus::Tombstoned);
    assert!(matches!(b.reps["png"].h, ContentHash::Sha256(_)));
}
