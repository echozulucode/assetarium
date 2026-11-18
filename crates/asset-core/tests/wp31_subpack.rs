//! WP-31: sub-pack identity across releases (implementation-plan §5.4 as amended by §18.4).
//!
//! Manifests are built in code; hashes are BLAKE3 of short labels.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;

use asset_core::clock::FixedClock;
use asset_core::ledger::reconcile::HashAlgo;
use asset_core::ledger::{
    Ledger, LedgerEntry, LedgerFile, LedgerHeader, LedgerStatus, LEDGER_FORMAT,
};
use asset_core::manifest::{
    default_subpacks, kind_key, Manifest, ManifestEntry, ManifestHeader, MANIFEST_FORMAT,
};
use asset_core::relpath::RelPath;
use asset_core::subpack::{
    self, first_release, identify, slugs_in_use, IdentityInput, Score, SubpackIdentity,
    SubpackSignal, BLOB_THRESHOLD, KEY_THRESHOLD,
};
use asset_core::types::{BlobHash, ContentHash, SubpackId};

fn entry(path: &str, label: &str) -> ManifestEntry {
    let path = RelPath::parse(path).unwrap();
    ManifestEntry {
        kind: kind_key(&path),
        path,
        size: label.len() as u64,
        blake3: Some(BlobHash::of(label.as_bytes())),
        sha256: None,
    }
}

fn entries(list: &[(String, String)]) -> Vec<ManifestEntry> {
    let mut v: Vec<ManifestEntry> = list.iter().map(|(p, l)| entry(p, l)).collect();
    v.sort_by(|a, b| a.path.as_str().as_bytes().cmp(b.path.as_str().as_bytes()));
    v
}

fn slug(s: &str) -> SubpackId {
    s.parse().unwrap()
}

/// A previous release over `list` with the sub-pack map `map` (folder -> slug).
fn prev(list: &[(String, String)], map: &[(&str, &str)]) -> Manifest {
    let entries = entries(list);
    Manifest {
        header: ManifestHeader {
            format: MANIFEST_FORMAT,
            pack: "p1".parse().unwrap(),
            version: "1".parse().unwrap(),
            seq: 1,
            hashes: vec!["blake3".into()],
            files: entries.len() as u64,
            bytes: entries.iter().map(|e| e.size).sum(),
            ignored: 0,
            source: "scan".into(),
            created: String::new(),
            subpacks: map
                .iter()
                .map(|(f, s)| ((*f).to_owned(), slug(s)))
                .collect(),
            subpack_signals: BTreeMap::new(),
        },
        entries,
        unreadable: 0,
    }
}

/// `n` files `folder/<key i>` with hash labels `<label i>`.
fn folder(
    folder: &str,
    keys: impl Fn(usize) -> String,
    labels: impl Fn(usize) -> String,
    n: std::ops::Range<usize>,
) -> Vec<(String, String)> {
    n.map(|i| (format!("{folder}/{}", keys(i)), labels(i)))
        .collect()
}

fn run(prev: &Manifest, next: &[(String, String)], used: &BTreeSet<SubpackId>) -> SubpackIdentity {
    identify(&IdentityInput {
        prev,
        next: &entries(next),
        algo: HashAlgo::Blake3,
        used,
    })
    .unwrap()
}

fn used_of(prev: &Manifest) -> BTreeSet<SubpackId> {
    prev.header.subpacks.values().cloned().collect()
}

#[test]
fn blob_threshold_is_exact_fraction() {
    let s = |i, u| Score {
        intersection: i,
        union: u,
    };
    assert!(s(9, 10).at_least(BLOB_THRESHOLD));
    assert!(!s(899, 1000).at_least(BLOB_THRESHOLD));
    assert!(s(900, 1000).at_least(BLOB_THRESHOLD));
    assert!(!s(0, 0).at_least(BLOB_THRESHOLD));
    assert!(!s(0, 0).at_least(KEY_THRESHOLD));
    assert_eq!(s(0, 0).value(), 0.0);

    // Through `identify`: 9 of 10 shared blobs inherits; 899 of 1000 mints.
    let old = prev(
        &[
            folder("Old", |i| format!("a{i}.png"), |i| format!("A{i}"), 0..10),
            folder("Big", |i| format!("b{i}.png"), |i| format!("B{i}"), 0..1000),
        ]
        .concat(),
        &[("Old", "old"), ("Big", "big")],
    );
    let next = [
        folder("New", |i| format!("x{i}.png"), |i| format!("A{i}"), 0..9),
        folder("Next", |i| format!("y{i}.png"), |i| format!("B{i}"), 0..899),
    ]
    .concat();
    let id = run(&old, &next, &used_of(&old));
    let new = id.get("New").unwrap();
    assert_eq!(new.slug, slug("old"));
    assert_eq!(
        new.signal,
        SubpackSignal::Blob(Score {
            intersection: 9,
            union: 10
        })
    );
    let nx = id.get("Next").unwrap();
    assert_eq!(nx.signal, SubpackSignal::New);
    assert_eq!(nx.slug, slug("next"));
    assert_eq!(
        nx.best_blob,
        Some((
            slug("big"),
            Score {
                intersection: 899,
                union: 1000
            }
        ))
    );
}

#[test]
fn content_round_runs_before_structure_round() {
    // Old A: blobs A0..A99. Old C: keys c0..c99, blobs A0..A17 + C18..C99.
    let a = folder("A", |i| format!("a{i}.png"), |i| format!("A{i}"), 0..100);
    let c: Vec<(String, String)> = (0..100)
        .map(|i| {
            let label = if i < 18 {
                format!("A{i}")
            } else {
                format!("C{i}")
            };
            (format!("C/c{i}.png"), label)
        })
        .collect();
    let old = prev(&[a, c].concat(), &[("A", "a"), ("C", "c")]);
    // W: A's blobs exactly (1.0 to A).
    let w = folder("W", |i| format!("w{i}.png"), |i| format!("A{i}"), 0..100);
    // X: A0..A98 + Z (99/101 to A, 18/182 to C), C's keys exactly (1.0 to C by keys).
    let x: Vec<(String, String)> = (0..100)
        .map(|i| {
            let label = if i < 99 {
                format!("A{i}")
            } else {
                "Z".to_owned()
            };
            (format!("X/c{i}.png"), label)
        })
        .collect();
    // V: C18..C99 + A0..A8 = 91 of C's 100 blobs (91/100 to C).
    let v: Vec<(String, String)> = (0..91)
        .map(|i| {
            let label = if i < 82 {
                format!("C{}", i + 18)
            } else {
                format!("A{}", i - 82)
            };
            (format!("V/v{i}.png"), label)
        })
        .collect();
    let id = run(&old, &[w, x, v].concat(), &used_of(&old));

    let get = |f: &str| id.get(f).unwrap().clone();
    let (w, x, v) = (get("W"), get("X"), get("V"));
    assert_eq!(
        (w.slug.as_str(), w.signal.header_text().unwrap()),
        ("a", "blob:1.000".into())
    );
    assert_eq!(
        v.signal,
        SubpackSignal::Blob(Score {
            intersection: 91,
            union: 100
        })
    );
    assert_eq!(v.slug, slug("c"));
    assert_eq!(
        x.signal,
        SubpackSignal::New,
        "nothing unclaimed is left for X"
    );
    assert_eq!(x.slug, slug("x"));
    assert_eq!(
        x.best_blob,
        Some((
            slug("a"),
            Score {
                intersection: 99,
                union: 101
            }
        ))
    );
    assert_eq!(
        x.best_keys,
        Some((
            slug("c"),
            Score {
                intersection: 100,
                union: 100
            }
        ))
    );
}

#[test]
fn structure_signal_keeps_slug_when_every_byte_changed() {
    let old = prev(
        &folder(
            "Pack One",
            |i| format!("m/{i}.fbx"),
            |i| format!("v1-{i}"),
            0..10,
        ),
        &[("Pack One", "pack-one")],
    );
    let next = folder(
        "Pack One (re-export)",
        |i| format!("M/{i}.fbx"),
        |i| format!("v2-{i}"),
        0..10,
    );
    let id = run(&old, &next, &used_of(&old));
    let d = id.get("Pack One (re-export)").unwrap();
    assert_eq!(d.slug, slug("pack-one"));
    assert_eq!(d.signal.header_text().as_deref(), Some("keys:1.000"));
    assert_eq!(
        d.best_blob,
        Some((
            slug("pack-one"),
            Score {
                intersection: 0,
                union: 20
            }
        ))
    );
    assert_eq!(
        id.signals().get("Pack One (re-export)").map(String::as_str),
        Some("keys:1.000")
    );
}

#[test]
fn best_unclaimed_slug_ties_go_to_lower_slug() {
    let same = |f: &str| folder(f, |i| format!("{i}.png"), |i| format!("S{i}"), 0..10);
    let old = prev(
        &[same("Zeta"), same("Alpha")].concat(),
        &[("Zeta", "beta"), ("Alpha", "alpha")],
    );
    let id = run(&old, &same("Fresh"), &used_of(&old));
    let d = id.get("Fresh").unwrap();
    assert_eq!(d.slug, slug("alpha"));
    assert_eq!(d.best_blob.as_ref().unwrap().0, slug("alpha"));

    // Two new folders, two equal old slugs: the first folder (byte order) takes the lower slug,
    // the second the other one.
    let id = run(&old, &[same("F1"), same("F2")].concat(), &used_of(&old));
    assert_eq!(id.get("F1").unwrap().slug, slug("alpha"));
    assert_eq!(id.get("F2").unwrap().slug, slug("beta"));
}

fn ledger_with(lines: &[(&str, &str, LedgerStatus)]) -> Ledger {
    let entries: Vec<LedgerEntry> = lines
        .iter()
        .map(|(id, sp, status)| LedgerEntry {
            id: id.parse().unwrap(),
            handle: format!("p1/{sp}/x{}", &id[4..]).parse().unwrap(),
            subpack: slug(sp),
            key: "x.png".into(),
            name: "x".into(),
            media: "image".into(),
            reps: [(
                "png".to_owned(),
                LedgerFile {
                    p: format!("{sp}/x.png"),
                    h: ContentHash::B3(BlobHash::of(id.as_bytes())),
                },
            )]
            .into(),
            companions: BTreeMap::new(),
            first_seen: "1".parse().unwrap(),
            last_seen: "1".parse().unwrap(),
            changed_in: None,
            status: *status,
            old_handles: Vec::new(),
            parent: None,
            region: None,
            rig: None,
        })
        .collect();
    let mut l = Ledger {
        header: LedgerHeader {
            format: LEDGER_FORMAT,
            pack: "p1".parse().unwrap(),
            release: "3".parse().unwrap(),
            seq: 3,
            prev: None,
            assets: 0,
            active: 0,
            tombstoned: 0,
            created: "2026-11-17T00:00:00Z".into(),
        },
        entries,
    };
    l.recount();
    l
}

#[test]
fn mint_suffixes_against_every_used_slug() {
    // `old-pack` was used two releases ago and survives only as a tombstoned ledger line.
    let dir = tempfile::tempdir().unwrap();
    let ledger = ledger_with(&[("ast_00000001", "old-pack", LedgerStatus::Tombstoned)]);
    let mut used = slugs_in_use(dir.path(), &ledger).unwrap();
    assert!(used.contains(&slug("old-pack")));
    let old = prev(
        &folder("Other", |i| format!("{i}.png"), |i| format!("O{i}"), 0..3),
        &[("Other", "other")],
    );
    used.extend(used_of(&old));
    let next = [
        folder(
            "Old Pack",
            |i| format!("{i}.png"),
            |i| format!("N{i}"),
            0..3,
        ),
        folder("Other", |i| format!("{i}.png"), |i| format!("O{i}"), 0..3),
        folder("other!", |i| format!("{i}.png"), |i| format!("Q{i}"), 0..3),
    ]
    .concat();
    let id = run(&old, &next, &used);
    assert_eq!(id.get("Old Pack").unwrap().slug, slug("old-pack-2"));
    assert_eq!(id.get("Other").unwrap().slug, slug("other"));
    // `other!` slugs to `other`, used by the inherited folder in this release.
    assert_eq!(id.get("other!").unwrap().slug, slug("other-2"));
    assert_eq!(id.get("Old Pack").unwrap().signal, SubpackSignal::New);
}

#[test]
fn root_files_are_root_and_unrecorded() {
    let old = prev(
        &[
            folder("A", |i| format!("{i}.png"), |i| format!("A{i}"), 0..3),
            vec![("readme.txt".to_owned(), "R".to_owned())],
        ]
        .concat(),
        &[("A", "a"), ("", "_root")],
    );
    let next = [
        folder("A", |i| format!("{i}.png"), |i| format!("A{i}"), 0..3),
        vec![("license.txt".to_owned(), "L".to_owned())],
    ]
    .concat();
    let id = run(&old, &next, &used_of(&old));
    let root = id.get("").unwrap();
    assert_eq!(
        (root.slug.as_str(), root.signal),
        ("_root", SubpackSignal::Root)
    );
    assert_eq!(
        (root.best_blob.clone(), root.best_keys.clone()),
        (None, None)
    );
    assert!(!id.signals().contains_key(""));
    assert_eq!(id.map().get("").map(|s| s.as_str()), Some("_root"));
    assert_eq!(id.decisions[0].folder, "", "root first: folder byte order");

    let first = first_release(&entries(&next));
    assert_eq!(first.get("").unwrap().signal, SubpackSignal::Root);
    assert!(!first.signals().contains_key(""));

    // `apply_to` writes both maps.
    let mut h = old.header.clone();
    id.apply_to(&mut h);
    assert_eq!(h.subpacks, id.map());
    assert_eq!(h.subpack_signals, id.signals());
}

#[test]
fn header_text_has_three_decimals() {
    let s = |i, u| Score {
        intersection: i,
        union: u,
    };
    assert_eq!(
        SubpackSignal::Blob(s(39, 40)).header_text().as_deref(),
        Some("blob:0.975")
    );
    assert_eq!(
        SubpackSignal::Blob(s(1, 1)).header_text().as_deref(),
        Some("blob:1.000")
    );
    assert_eq!(
        SubpackSignal::Keys(s(47, 50)).header_text().as_deref(),
        Some("keys:0.940")
    );
    assert_eq!(SubpackSignal::New.header_text().as_deref(), Some("new"));
    assert_eq!(SubpackSignal::Root.header_text(), None);
}

#[test]
fn slugs_in_use_reads_headers_and_ledger() {
    let dir = tempfile::tempdir().unwrap();
    let clock = FixedClock("2026-11-17T00:00:00Z".into());
    let write = |version: &str, seq: u64, map: &[(&str, &str)]| {
        let mut m = prev(&[("Any/x.png".to_owned(), version.to_owned())], map);
        m.header.version = version.parse().unwrap();
        m.header.seq = seq;
        m.write(
            &dir.path()
                .join("releases")
                .join(format!("{version}.manifest.ndjson")),
            &clock,
        )
        .unwrap();
    };
    write("1", 1, &[("A", "a")]); // committed
    write("2", 2, &[("B", "b"), ("", "_root")]); // pending (ledger says seq 1)
    fs::write(
        dir.path().join("releases").join("notes.txt"),
        "not a manifest",
    )
    .unwrap();
    let mut ledger = ledger_with(&[
        ("ast_00000001", "c", LedgerStatus::Active),
        ("ast_00000002", "d", LedgerStatus::Tombstoned),
    ]);
    ledger.header.seq = 1;
    let used = slugs_in_use(dir.path(), &ledger).unwrap();
    let got: Vec<&str> = used.iter().map(|s| s.as_str()).collect();
    assert_eq!(got, vec!["_root", "a", "b", "c", "d"]);

    // No `releases/` folder: the ledger alone.
    let empty = tempfile::tempdir().unwrap();
    let used = slugs_in_use(empty.path(), &ledger).unwrap();
    assert_eq!(used.len(), 2);
}

#[test]
fn first_release_equals_default_subpacks() {
    let list: Vec<(String, String)> = [
        "Zed/a.png",
        "Alpha 1.0/b.png",
        "alpha-1-0/c.png",
        "root.txt",
        "Alpha 1.0/deep/d.png",
    ]
    .iter()
    .map(|p| ((*p).to_owned(), (*p).to_owned()))
    .collect();
    let e = entries(&list);
    let id = first_release(&e);
    let paths: Vec<RelPath> = e.iter().map(|x| x.path.clone()).collect();
    assert_eq!(id.map(), default_subpacks(&paths));
    assert_eq!(id.get("alpha-1-0").unwrap().slug, slug("alpha-1-0-2"));
    assert!(id
        .decisions
        .iter()
        .filter(|d| !d.folder.is_empty())
        .all(|d| d.signal == SubpackSignal::New && d.best_blob.is_none()));
    let signals: Vec<String> = id.signals().into_values().collect();
    assert_eq!(signals, vec!["new"; 3]);
    assert_eq!(subpack::ROOT_FOLDER, "");
}

#[test]
fn entry_without_the_compared_hash_is_invalid() {
    let old = prev(&[("A/x.png".to_owned(), "X".to_owned())], &[("A", "a")]);
    let mut next = entries(&[("A/x.png".to_owned(), "X".to_owned())]);
    next[0].blake3 = None;
    let r = identify(&IdentityInput {
        prev: &old,
        next: &next,
        algo: HashAlgo::Blake3,
        used: &BTreeSet::new(),
    });
    assert!(matches!(r, Err(asset_core::error::CoreError::Invalid(_))));
}
