//! WP-78 (contract v5 §19.27): removing, restoring and editing packs; the developer's own packs;
//! releases without a version; licences recorded from a pack's own licence file.
//! Behaviour: features/catalog/pack_management.feature, features/ingest/pack_licences.feature,
//! features/ingest/pack_ingest.feature (no version). Synthetic files only.

#[path = "fixtures/wp43/env.rs"]
mod env;

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use asset_catalog::ingest::{self, PackAddRequest};
use asset_catalog::license;
use asset_catalog::packs::{self, EditPackRequest, RemovePackRequest, RestorePackRequest};
use asset_catalog::CatalogError;
use asset_core::clock::FixedClock;
use asset_core::id::IdMinter;
use asset_core::types::ReleaseVersion;
use env::Env;

const CC0_KENNEY: &str = "\n\tAsset pack (1.0)\n\n\tCreated/distributed by Kenney (www.kenney.nl)\n\n\tLicense: (Creative Commons Zero, CC0)\n\thttp://creativecommons.org/publicdomain/zero/1.0/\n\n\tThis content is free to use in personal, educational and commercial projects.\n\tSupport us by crediting Kenney or www.kenney.nl (this is not mandatory)\n";
const CC_BY: &str = "Attribution 4.0 International\nhttps://creativecommons.org/licenses/by/4.0/\n";

fn clock() -> FixedClock {
    FixedClock("2026-12-21T16:00:00Z".into())
}

fn files() -> Vec<(&'static str, Vec<u8>)> {
    vec![
        (
            "Models/crate.obj",
            b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n".to_vec(),
        ),
        (
            "Models/barrel.obj",
            b"v 0 0 0\nv 1 0 0\nv 0 0 1\nf 1 2 3\n".to_vec(),
        ),
        ("Sprites/coin.png", b"not really a png".to_vec()),
    ]
}

/// Every file under `dir` with its bytes (the before/after comparison of "nothing is deleted").
fn tree(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut out = BTreeMap::new();
    for e in walk(dir) {
        let rel = e
            .strip_prefix(dir)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        out.insert(rel, fs::read(&e).unwrap());
    }
    out
}

fn walk(dir: &Path) -> Vec<std::path::PathBuf> {
    let mut v = Vec::new();
    if let Ok(rd) = fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                v.extend(walk(&p));
            } else {
                v.push(p);
            }
        }
    }
    v.sort();
    v
}

/// Add a pack with no licence given (detection is a separate step in these tests).
fn add_plain(e: &Env, pack: &str, version: &str, extra: &[(&str, &[u8])]) {
    for (rel, bytes) in files() {
        e.write(pack, rel, &bytes);
    }
    for (rel, bytes) in extra {
        e.write(pack, rel, bytes);
    }
    ingest::pack_add_with(
        &e.cfg,
        &PackAddRequest {
            pack: pack.parse().unwrap(),
            from: e.pack_dir(pack),
            version: version.parse().unwrap(),
            title: Some(format!("{pack} title")),
            publisher: None,
            license: None,
            rules: None,
            sha256: false,
            ignore: vec![],
        },
        &clock(),
        &mut IdMinter::seeded(7),
    )
    .unwrap();
}

fn ids(e: &Env, pack: &str) -> Vec<String> {
    let r = e.reader();
    let mut v: Vec<String> = e.assets(&r, pack).into_iter().map(|a| a.0).collect();
    v.sort();
    v
}

fn remove(e: &Env, pack: &str, dry_run: bool) -> Result<packs::RemovePackReport, CatalogError> {
    packs::remove_pack(
        &e.cfg,
        &RemovePackRequest {
            pack: pack.into(),
            dry_run,
            confirm_projects: false,
        },
        &clock(),
    )
}

#[test]
fn remove_hides_the_pack_and_deletes_nothing_and_restore_brings_it_back() {
    let e = Env::new();
    e.add_pack("keep", &files());
    e.add_pack("gone", &files());
    let before_ids = ids(&e, "gone");
    assert!(!before_ids.is_empty());
    let catalog = e.base().join("catalog");
    let catalog_before = tree(&catalog);
    let folder_before = tree(&e.pack_dir("gone"));
    let yaml_before = fs::read(catalog.join("packs/gone/pack.yaml")).unwrap();

    // The report first: nothing changes.
    let dry = remove(&e, "gone", true).unwrap();
    assert!(!dry.removed);
    assert_eq!(dry.assets, before_ids.len());
    assert!(dry.root.is_some());
    assert_eq!(tree(&catalog), catalog_before);
    assert_eq!(ids(&e, "gone"), before_ids);

    // Remove: hidden from search and listings; the folder is forgotten; nothing is deleted.
    let r = remove(&e, "gone", false).unwrap();
    assert!(r.removed);
    let reader = e.reader();
    assert!(e.assets(&reader, "gone").is_empty());
    assert_eq!(e.assets(&reader, "keep").len(), before_ids.len());
    let listed: Vec<String> = reader
        .packs()
        .unwrap()
        .into_iter()
        .map(|p| p.pack)
        .collect();
    assert_eq!(listed, vec!["keep".to_owned()]);
    let roots = fs::read_to_string(e.base().join("data/roots.toml")).unwrap();
    assert!(!roots.contains("gone") && roots.contains("keep"), "{roots}");
    assert_eq!(
        tree(&e.pack_dir("gone")),
        folder_before,
        "the pack folder is untouched"
    );
    let after = tree(&catalog);
    assert_eq!(
        after.keys().collect::<Vec<_>>(),
        catalog_before.keys().collect::<Vec<_>>(),
        "no catalog file is created or deleted"
    );
    for (k, v) in &catalog_before {
        if k != "packs/gone/pack.yaml" {
            assert_eq!(after.get(k), Some(v), "{k} changed");
        }
    }
    let yaml = String::from_utf8(after["packs/gone/pack.yaml"].clone()).unwrap();
    assert!(
        yaml.contains("status: removed") && yaml.contains("2026-12-21"),
        "{yaml}"
    );
    let removed = packs::list_removed(&e.cfg).unwrap();
    assert_eq!(removed.len(), 1);
    assert_eq!(
        (removed[0].pack.as_str(), removed[0].removed.as_str()),
        ("gone", "2026-12-21")
    );

    // An asset of the removed pack is named as such, not as unknown.
    let err = reader.asset(&before_ids[0]).unwrap_err().to_string();
    assert!(
        err.contains("removed") && err.contains("pack gone"),
        "{err}"
    );
    // A second removal, an add of the slug and an update are refused.
    assert!(matches!(
        remove(&e, "gone", false),
        Err(CatalogError::Invalid(_))
    ));
    let again = ingest::pack_add_with(
        &e.cfg,
        &PackAddRequest {
            pack: "gone".parse().unwrap(),
            from: e.pack_dir("gone"),
            version: "2.0.0".parse().unwrap(),
            title: None,
            publisher: None,
            license: None,
            rules: None,
            sha256: false,
            ignore: vec![],
        },
        &clock(),
        &mut IdMinter::seeded(9),
    )
    .unwrap_err()
    .to_string();
    assert!(
        again.contains("was removed") && again.contains("pack restore"),
        "{again}"
    );

    // Restore with its folder: the same IDs, the folder checked and recorded again.
    let res = packs::restore_pack(
        &e.cfg,
        &RestorePackRequest {
            pack: "gone".into(),
            root: Some(e.pack_dir("gone").to_string_lossy().into_owned()),
        },
    )
    .unwrap();
    assert!(res.root.is_some(), "{:?}", res.warnings);
    assert_eq!(ids(&e, "gone"), before_ids);
    assert_eq!(
        fs::read(catalog.join("packs/gone/pack.yaml")).unwrap(),
        yaml_before
    );
    assert!(packs::list_removed(&e.cfg).unwrap().is_empty());
    assert!(matches!(
        packs::restore_pack(
            &e.cfg,
            &RestorePackRequest {
                pack: "gone".into(),
                root: None
            }
        ),
        Err(CatalogError::Invalid(_))
    ));
}

#[test]
fn restoring_at_a_wrong_folder_restores_without_a_folder() {
    let e = Env::new();
    e.add_pack("aa", &files());
    e.write("other", "x.txt", b"something else");
    remove(&e, "aa", false).unwrap();
    let res = packs::restore_pack(
        &e.cfg,
        &RestorePackRequest {
            pack: "aa".into(),
            root: Some(e.pack_dir("other").to_string_lossy().into_owned()),
        },
    )
    .unwrap();
    assert!(res.root.is_none());
    assert!(
        res.warnings
            .iter()
            .any(|w| w.starts_with("the pack is restored without a folder")),
        "{:?}",
        res.warnings
    );
    let reader = e.reader();
    assert!(reader
        .packs()
        .unwrap()
        .iter()
        .any(|p| p.pack == "aa" && !p.available));
}

#[test]
fn a_removed_packs_ids_are_never_issued_again() {
    let e = Env::new();
    // Same files, same seeded minter: without the reservation the new pack would draw the same IDs.
    e.add_pack("first", &files());
    let first = ids(&e, "first");
    remove(&e, "first", false).unwrap();
    e.add_pack("second", &files());
    let second = ids(&e, "second");
    assert_eq!(first.len(), second.len());
    for id in &second {
        assert!(!first.contains(id), "{id} was issued twice");
    }
}

#[test]
fn editing_a_pack_keeps_its_assets_and_marks_it_own() {
    let e = Env::new();
    e.add_pack("mine", &files());
    let before = ids(&e, "mine");
    let r = packs::edit_pack(
        &e.cfg,
        &EditPackRequest {
            pack: "mine".into(),
            title: Some("My Props".into()),
            publisher: Some("Me".into()),
            own: Some(true),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(r.changed);
    let p = e
        .reader()
        .packs()
        .unwrap()
        .into_iter()
        .find(|p| p.pack == "mine")
        .unwrap();
    assert_eq!(p.title, "My Props");
    assert_eq!(p.publisher.as_deref(), Some("Me"));
    assert!(p.own);
    assert_eq!(ids(&e, "mine"), before);
    // A rules change is never applied silently.
    let r = packs::edit_pack(
        &e.cfg,
        &EditPackRequest {
            pack: "mine".into(),
            rules: Some("kaykit".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(
        r.warnings.iter().any(|w| w.contains("pack regroup")),
        "{:?}",
        r.warnings
    );
    assert_eq!(ids(&e, "mine"), before);
    // Bad values are refused.
    for bad in [
        EditPackRequest {
            pack: "mine".into(),
            homepage: Some("ftp://x".into()),
            ..Default::default()
        },
        EditPackRequest {
            pack: "mine".into(),
            rules: Some("nope".into()),
            ..Default::default()
        },
        EditPackRequest {
            pack: "nosuch".into(),
            title: Some("x".into()),
            ..Default::default()
        },
    ] {
        assert!(packs::edit_pack(&e.cfg, &bad).is_err(), "{bad:?}");
    }
    // Unchanged values change nothing.
    let r = packs::edit_pack(
        &e.cfg,
        &EditPackRequest {
            pack: "mine".into(),
            own: Some(true),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(!r.changed);
}

#[test]
fn a_release_without_a_version_gets_a_reserved_key_that_sorts_first() {
    let e = Env::new();
    let pack = "free".parse().unwrap();
    // A typed version is used as it is; the reserved form is refused.
    let (v, seq) = packs::release_for(&e.cfg, &pack, Some("1.2"), &clock()).unwrap();
    assert_eq!((v.as_str(), seq), ("1.2", None));
    let err = packs::release_for(&e.cfg, &pack, Some("0+20261221"), &clock())
        .unwrap_err()
        .to_string();
    assert!(err.contains("reserved"), "{err}");
    // No version: today's key.
    let (key, seq) = packs::release_for(&e.cfg, &pack, None, &clock()).unwrap();
    assert_eq!((key.as_str(), seq), ("0+20261221", None));
    assert!(key.is_unversioned());
    add_plain(&e, "free", key.as_str(), &[]);
    let p = e
        .reader()
        .packs()
        .unwrap()
        .into_iter()
        .find(|p| p.pack == "free")
        .unwrap();
    assert_eq!(p.release, "0+20261221");
    assert_eq!(
        asset_core::types::release_label(&p.release),
        "no version · added 2026-12-21"
    );
    // A later real version sorts after the key: no --seq needed.
    assert_eq!(
        asset_catalog::update::stage::compare_versions("1.0", key.as_str()),
        std::cmp::Ordering::Greater
    );
    // Another release without a version on the same day takes the next key.
    let (next, seq) = packs::release_for(&e.cfg, &pack, None, &clock()).unwrap();
    assert_eq!(next.as_str(), "0+20261221.2");
    assert_eq!(
        seq, None,
        "the next key of the same day sorts after the committed one"
    );
    // After a real version, a release without a version needs the next sequence number.
    add_plain(&e, "versioned", "6.1.0", &[]);
    let (k, seq) =
        packs::release_for(&e.cfg, &"versioned".parse().unwrap(), None, &clock()).unwrap();
    assert!(k.is_unversioned());
    assert_eq!(seq, Some(2));
    assert!(ReleaseVersion::unversioned("2026-12-21", |_| false).is_ok());
}

#[test]
fn a_clear_licence_file_is_recorded_once_and_never_replaces_a_licence() {
    let e = Env::new();
    add_plain(
        &e,
        "kenney",
        "1.0",
        &[
            ("Kit A/License.txt", CC0_KENNEY.as_bytes()),
            ("Kit B/License.txt", CC0_KENNEY.as_bytes()),
        ],
    );
    let pack = "kenney".parse().unwrap();
    // Dry run first.
    let o = license::record_detected(&e.cfg, &pack, false, &clock());
    assert_eq!(o.status, "would-record");
    assert!(e.reader().packs().unwrap()[0].license.is_none());
    let o = license::record_detected(&e.cfg, &pack, true, &clock());
    assert_eq!(
        (o.status.as_str(), o.license.as_deref(), o.file.as_deref()),
        ("recorded", Some("CC0-1.0"), Some("Kit A/License.txt"))
    );
    let p = e
        .reader()
        .packs()
        .unwrap()
        .into_iter()
        .find(|p| p.pack == "kenney")
        .unwrap();
    assert_eq!(p.license.as_deref(), Some("CC0-1.0"));
    assert_eq!(p.license_detected.as_deref(), Some("2026-12-21"));
    let rep = ingest::license_report(&e.cfg, "kenney").unwrap();
    assert_eq!(rep.current.unwrap().detected.as_deref(), Some("2026-12-21"));
    // Kept on the next run.
    assert_eq!(
        license::record_detected(&e.cfg, &pack, true, &clock()).status,
        "kept"
    );

    // A licence the developer set is never replaced, and the difference is reported.
    add_plain(&e, "byhand", "1.0", &[("License.txt", CC_BY.as_bytes())]);
    ingest::set_license(
        &e.cfg,
        &asset_catalog::dto::SetLicenseRequest {
            pack: "byhand".into(),
            license: Some(asset_catalog::dto::LicenseSpec {
                id: "CC0-1.0".into(),
                file: None,
                commit_to_repo: None,
            }),
        },
    )
    .unwrap();
    let o = license::record_detected(&e.cfg, &"byhand".parse().unwrap(), true, &clock());
    assert_eq!(o.status, "kept");
    assert!(o.reason.unwrap().contains("CC-BY-4.0"));
    let rep = ingest::license_report(&e.cfg, "byhand").unwrap();
    assert_eq!(rep.current.as_ref().unwrap().id, "CC0-1.0");
    assert!(
        rep.current.unwrap().detected.is_none(),
        "a licence set by hand is not marked as detected"
    );

    // Files that disagree: nothing recorded.
    add_plain(
        &e,
        "mixed",
        "1.0",
        &[
            ("A/License.txt", CC0_KENNEY.as_bytes()),
            ("B/License.txt", CC_BY.as_bytes()),
        ],
    );
    assert_eq!(
        license::record_detected(&e.cfg, &"mixed".parse().unwrap(), true, &clock()).status,
        "ambiguous"
    );

    // The developer's own pack: nothing recorded, never flagged.
    add_plain(&e, "own", "1.0", &[("License.txt", CC0_KENNEY.as_bytes())]);
    packs::edit_pack(
        &e.cfg,
        &EditPackRequest {
            pack: "own".into(),
            own: Some(true),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(
        license::record_detected(&e.cfg, &"own".parse().unwrap(), true, &clock()).status,
        "own"
    );
    assert!(ingest::license_report(&e.cfg, "own")
        .unwrap()
        .current
        .is_none());

    // A pack with no licence file.
    add_plain(&e, "bare", "1.0", &[]);
    assert_eq!(
        license::record_detected(&e.cfg, &"bare".parse().unwrap(), true, &clock()).status,
        "none"
    );

    // detect_all, missing only: only packs without a licence that are not own.
    let all: Vec<(String, String)> = license::detect_all(&e.cfg, false, true, &clock())
        .unwrap()
        .into_iter()
        .map(|o| (o.pack, o.status))
        .collect();
    assert_eq!(
        all,
        vec![
            ("bare".to_owned(), "none".to_owned()),
            ("mixed".to_owned(), "ambiguous".to_owned())
        ]
    );

    // The licence filter counts the recorded pack's assets.
    let r = e.reader();
    let n = e.assets(&r, "kenney").len();
    assert!(n > 0);
}
