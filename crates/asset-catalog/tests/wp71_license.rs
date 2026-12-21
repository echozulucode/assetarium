//! WP-71C (contract v5 §19.24.3): licence detection near a pack root and `ingest::set_license`.
//! Synthetic licence texts only (the wording of the public licences, no pack's own files).

#[path = "fixtures/wp43/env.rs"]
mod env;

use std::fs;
use std::path::Path;

use asset_catalog::dto::{LicenseSpec, SetLicenseRequest};
use asset_catalog::ingest;
use asset_catalog::license::{self, MAX_CANDIDATES, MAX_TEXT_BYTES};
use asset_catalog::CatalogError;
use asset_core::lock::CatalogLock;
use env::Env;

const CC0: &str = "Creative Commons Legal Code\n\nCC0 1.0 Universal\n\n    CREATIVE COMMONS CORPORATION IS NOT A LAW FIRM.\nhttps://creativecommons.org/publicdomain/zero/1.0/\n";
const KENNEY: &str = "\n\n\tAsset pack (1.0)\n\n\tCreated/distributed by Kenney (www.kenney.nl)\n\n\t------------------------------\n\n\tLicense: (Creative Commons Zero, CC0)\n\thttp://creativecommons.org/publicdomain/zero/1.0/\n\n\tThis content is free to use in personal, educational and commercial projects.\n";
const CUSTOM: &str = "LICENSE AGREEMENT\nYou may use these assets in your own games, commercial or not.\nYou may not resell or redistribute the assets as they are.\n";
const CC_BY: &str = "Attribution 4.0 International\nhttps://creativecommons.org/licenses/by/4.0/\n";

fn write(dir: &Path, rel: &str, bytes: &[u8]) {
    let p = dir.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, bytes).unwrap();
}

/// (path, kind, suggested) of each candidate.
fn summary(d: &asset_catalog::dto::LicenseDetection) -> Vec<(String, String, Option<String>)> {
    d.candidates
        .iter()
        .map(|c| (c.path.clone(), c.kind.clone(), c.suggested.clone()))
        .collect()
}

#[test]
fn license_detect_table() {
    let tmp = tempfile::tempdir().unwrap();
    let t = tmp.path();
    let s = |v: &str| Some(v.to_owned());

    // KayKit-style: License.txt at the root, CC0 wording.
    let kk = t.join("kaykit");
    write(&kk, "License.txt", CC0.as_bytes());
    write(&kk, "Models/a.glb", b"x");
    let d = license::detect(&kk);
    assert_eq!(
        summary(&d),
        vec![("License.txt".into(), "license".into(), s("CC0-1.0"))]
    );
    assert_eq!(d.suggested.as_deref(), Some("CC0-1.0"));
    assert_eq!(d.suggested_file.as_deref(), Some("License.txt"));
    assert!(!d.ambiguous && d.complete);
    let ev = d.candidates[0].evidence.as_deref().unwrap();
    assert!(ev.contains("cc0") && ev.chars().count() <= 160, "{ev}");

    // Kenney-style: "Creative Commons Zero, CC0" in a first-level folder's License.txt.
    let ken = t.join("kenney");
    write(&ken, "Pack/License.txt", KENNEY.as_bytes());
    let d = license::detect(&ken);
    assert_eq!(d.suggested.as_deref(), Some("CC0-1.0"));
    assert_eq!(d.suggested_file.as_deref(), Some("Pack/License.txt"));

    // LimeZu-style custom terms: listed, nothing suggested, not ambiguous.
    let lz = t.join("limezu");
    write(&lz, "LICENSE.txt", CUSTOM.as_bytes());
    let d = license::detect(&lz);
    assert_eq!(
        summary(&d),
        vec![("LICENSE.txt".into(), "license".into(), None)]
    );
    assert!(d.suggested.is_none() && !d.ambiguous);

    // CC0 in one file, CC-BY in another: ambiguous, no suggestion.
    let both = t.join("both");
    write(&both, "LICENSE-models.txt", CC0.as_bytes());
    write(&both, "LICENSE-music.md", CC_BY.as_bytes());
    let d = license::detect(&both);
    assert_eq!(
        summary(&d),
        vec![
            ("LICENSE-models.txt".into(), "license".into(), s("CC0-1.0")),
            ("LICENSE-music.md".into(), "license".into(), s("CC-BY-4.0")),
        ]
    );
    assert!(d.ambiguous);
    assert!(d.suggested.is_none() && d.suggested_file.is_none());

    // A README that mentions the licence is a candidate; one that does not is not.
    let rd = t.join("readme");
    write(
        &rd,
        "README.md",
        b"# Pack\nAll assets are public domain (CC0).\n",
    );
    write(
        &rd,
        "Docs/readme.txt",
        b"Import the models into your engine.\n",
    );
    let d = license::detect(&rd);
    assert_eq!(
        summary(&d),
        vec![("README.md".into(), "readme".into(), s("CC0-1.0"))]
    );

    // A 10 MB licence file: only the first 256 KiB are read.
    let big = t.join("big");
    let mut late = vec![b'x'; MAX_TEXT_BYTES as usize + 16];
    late.extend_from_slice(b" cc0 ");
    late.resize(10 * 1024 * 1024, b'y');
    write(&big, "LICENSE", &late);
    let mut early = b"CC0 1.0 Universal ".to_vec();
    early.resize(10 * 1024 * 1024, b'z');
    write(&big, "Sub/licence.md", &early);
    let d = license::detect(&big);
    assert_eq!(
        summary(&d),
        vec![
            ("LICENSE".into(), "license".into(), None),
            ("Sub/licence.md".into(), "license".into(), s("CC0-1.0")),
        ]
    );
    assert_eq!(d.candidates[0].bytes, 10 * 1024 * 1024);
    assert_eq!(d.suggested.as_deref(), Some("CC0-1.0"));

    // A PDF is listed by name only (its bytes would say CC0; they are not read).
    let pdf = t.join("pdf");
    write(&pdf, "Asset License.pdf", CC0.as_bytes());
    let d = license::detect(&pdf);
    assert_eq!(
        summary(&d),
        vec![("Asset License.pdf".into(), "pdf".into(), None)]
    );
    assert!(d.candidates[0].evidence.is_none() && d.suggested.is_none());

    // WP-78 (§19.27.3): depth <= 3, root first, then breadth first in path order; identical texts
    // are one candidate (the first file represents them); at most 32 distinct candidates.
    let many = t.join("many");
    write(&many, "B/License.txt", CUSTOM.as_bytes());
    write(&many, "A/deep/License.txt", CC0.as_bytes());
    write(&many, "License.txt", CUSTOM.as_bytes());
    write(&many, "A/License.txt", CUSTOM.as_bytes());
    write(&many, "A/b/c/d/License.txt", CC_BY.as_bytes()); // four levels down: not looked at
    let d = license::detect(&many);
    let paths: Vec<&str> = d.candidates.iter().map(|c| c.path.as_str()).collect();
    assert_eq!(paths, vec!["License.txt", "A/deep/License.txt"]);
    assert_eq!(d.candidates[0].duplicates, 2);
    assert_eq!(d.suggested.as_deref(), Some("CC0-1.0"));
    for i in 0..40 {
        write(
            &many,
            &format!("C/license_{i:02}.txt"),
            format!("{CUSTOM}terms {i}\n").as_bytes(),
        );
    }
    let d = license::detect(&many);
    assert_eq!(d.candidates.len(), MAX_CANDIDATES);
    assert!(!d.complete);

    // A collection whose 40 sub-packs ship the same licence: one candidate, complete, suggested.
    let kit = t.join("collection");
    for i in 0..40 {
        write(
            &kit,
            &format!("KayKit Pack {i:02}/License.txt"),
            KENNEY.as_bytes(),
        );
    }
    let d = license::detect(&kit);
    assert_eq!(d.candidates.len(), 1);
    assert_eq!(d.candidates[0].duplicates, 39);
    assert!(d.complete && !d.ambiguous);
    assert_eq!(d.suggested.as_deref(), Some("CC0-1.0"));
    assert_eq!(
        d.suggested_file.as_deref(),
        Some("KayKit Pack 00/License.txt")
    );

    // A licence two folders down (a sub-pack's Docs folder) is found.
    let deep = t.join("deep");
    write(&deep, "Sub/Docs/License.txt", KENNEY.as_bytes());
    assert_eq!(license::detect(&deep).suggested.as_deref(), Some("CC0-1.0"));

    // UTF-16 with a byte-order mark, little- and big-endian.
    for (name, be) in [("le", false), ("be", true)] {
        let dir = t.join(format!("utf16-{name}"));
        let mut bytes: Vec<u8> = if be {
            vec![0xFE, 0xFF]
        } else {
            vec![0xFF, 0xFE]
        };
        for u in KENNEY.encode_utf16() {
            bytes.extend(if be { u.to_be_bytes() } else { u.to_le_bytes() });
        }
        write(&dir, "License.txt", &bytes);
        assert_eq!(
            license::detect(&dir).suggested.as_deref(),
            Some("CC0-1.0"),
            "{name}"
        );
    }

    // Links are never followed.
    #[cfg(unix)]
    {
        let ln = t.join("links");
        fs::create_dir_all(&ln).unwrap();
        std::os::unix::fs::symlink(kk.join("License.txt"), ln.join("License.txt")).unwrap();
        std::os::unix::fs::symlink(&kk, ln.join("Linked")).unwrap();
        assert!(license::detect(&ln).candidates.is_empty());
    }

    // A folder that is not there detects nothing.
    assert!(license::detect(&t.join("nope")).candidates.is_empty());
}

fn spec(id: &str, file: Option<&str>, commit: Option<&str>) -> Option<LicenseSpec> {
    Some(LicenseSpec {
        id: id.into(),
        file: file.map(str::to_owned),
        commit_to_repo: commit.map(str::to_owned),
    })
}

fn set(
    e: &Env,
    license: Option<LicenseSpec>,
) -> Result<asset_catalog::dto::SetLicenseResult, CatalogError> {
    ingest::set_license(
        &e.cfg,
        &SetLicenseRequest {
            pack: "lic".into(),
            license,
        },
    )
}

#[test]
fn set_license_roundtrip() {
    // A short lock wait for the lock-held case below (this test binary only).
    std::env::set_var("ASSETARIUM_LOCK_WAIT_MS", "200");
    let e = Env::new();
    e.add_pack(
        "lic",
        &[
            ("License.txt", CC0.as_bytes().to_vec()),
            ("Docs/EULA.txt", CUSTOM.as_bytes().to_vec()),
            ("a.png", b"not really a png".to_vec()),
        ],
    );
    let yaml = e.base().join("catalog/packs/lic/pack.yaml");
    // Unknown keys (top level and inside the licence block) and the key order must survive.
    let text = fs::read_to_string(&yaml).unwrap();
    let text = text.replace(
        "commit_to_repo: forbidden",
        "commit_to_repo: forbidden\n  note: keep me",
    );
    fs::write(&yaml, format!("{text}x_custom: 42\n")).unwrap();
    let order = |t: &str| -> Vec<String> {
        t.lines()
            .filter(|l| !l.starts_with(' ') && l.contains(':'))
            .map(|l| l.split(':').next().unwrap().to_owned())
            .collect()
    };
    let keys_before = order(&fs::read_to_string(&yaml).unwrap());

    // Report: the recorded licence and what the folder shows.
    let rep = ingest::license_report(&e.cfg, "lic").unwrap();
    assert_eq!(rep.current.as_ref().unwrap().id, "CC0-1.0");
    assert_eq!(rep.current.as_ref().unwrap().commit_to_repo, "forbidden");
    let det = rep.detection.unwrap();
    assert_eq!(det.suggested.as_deref(), Some("CC0-1.0"));

    // Set id and file (matched by key; recorded with the manifest's spelling).
    let r = set(&e, spec("CC0-1.0", Some("license.TXT"), None)).unwrap();
    assert!(r.changed);
    assert_eq!(r.before.as_ref().unwrap().file, None);
    let after = r.after.as_ref().unwrap();
    assert_eq!(
        (
            after.id.as_str(),
            after.file.as_deref(),
            after.commit_to_repo.as_str()
        ),
        ("CC0-1.0", Some("License.txt"), "forbidden")
    );
    assert!(r.staged_updates.is_empty());
    assert!(
        r.warnings.iter().any(|w| w.contains("uncommitted")),
        "{r:?}"
    );
    let text = fs::read_to_string(&yaml).unwrap();
    assert!(
        text.contains("x_custom: 42") && text.contains("note: keep me"),
        "{text}"
    );
    assert_eq!(order(&text), keys_before);

    // The same again: nothing changes.
    let r = set(&e, spec("CC0-1.0", Some("License.txt"), None)).unwrap();
    assert!(!r.changed && r.warnings.is_empty(), "{r:?}");

    // Change id and commitToRepo; the index follows.
    let r = set(
        &e,
        spec(
            "LicenseRef-Custom-EULA",
            Some("Docs/EULA.txt"),
            Some("allowed"),
        ),
    )
    .unwrap();
    assert!(r.changed);
    let reader = e.reader();
    let p = reader
        .packs()
        .unwrap()
        .into_iter()
        .find(|p| p.pack == "lic")
        .unwrap();
    assert_eq!(p.license.as_deref(), Some("LicenseRef-Custom-EULA"));
    assert!(p.commit_to_repo);
    // commitToRepo absent keeps the existing value.
    let r = set(&e, spec("MIT", None, None)).unwrap();
    assert_eq!(r.after.as_ref().unwrap().commit_to_repo, "allowed");
    assert_eq!(r.after.as_ref().unwrap().file, None);

    // Invalid: bad ids, a file not in the manifest, a bad commitToRepo, an unknown pack.
    for bad in [
        "",
        "-MIT",
        "CC0 1.0",
        "a/b",
        &"x".repeat(65),
        "MIT;rm",
        "LicenseRef-a/b",
    ] {
        assert!(
            matches!(
                set(&e, spec(bad, None, None)),
                Err(CatalogError::Invalid(_))
            ),
            "{bad:?}"
        );
    }
    assert!(matches!(
        set(&e, spec("MIT", Some("nope.txt"), None)),
        Err(CatalogError::Invalid(_))
    ));
    assert!(matches!(
        set(&e, spec("MIT", Some("../outside.txt"), None)),
        Err(CatalogError::Invalid(_))
    ));
    assert!(matches!(
        set(&e, spec("MIT", None, Some("sometimes"))),
        Err(CatalogError::Invalid(_))
    ));
    assert!(matches!(
        ingest::set_license(
            &e.cfg,
            &SetLicenseRequest {
                pack: "ghost".into(),
                license: None
            }
        ),
        Err(CatalogError::NotFound(_))
    ));
    assert!(matches!(
        ingest::license_report(&e.cfg, "ghost"),
        Err(CatalogError::NotFound(_))
    ));

    // The catalog lock held by another writer: refused (CLI exit 5), nothing written.
    let before = fs::read(&yaml).unwrap();
    let held = CatalogLock::acquire_default(&e.base().join("catalog")).unwrap();
    assert!(matches!(set(&e, None), Err(CatalogError::Denied(_))));
    // FE-7 L9: the file is checked against the manifest under the lock, so with the lock held
    // the call is refused before any manifest read (a missing file is not reported yet).
    assert!(matches!(
        set(&e, spec("CC0-1.0", Some("nope.txt"), None)),
        Err(CatalogError::Denied(_))
    ));
    drop(held);
    assert_eq!(fs::read(&yaml).unwrap(), before);

    // A staged update of the pack is listed, and its pack.yaml input is stale.
    let staged = e.base().join("data/staging/lic/2.0.0");
    fs::create_dir_all(&staged).unwrap();
    fs::write(staged.join("report.json"), b"{}").unwrap();
    let r = set(&e, spec("CC0-1.0", None, None)).unwrap();
    assert_eq!(r.staged_updates, vec!["2.0.0"]);
    assert!(
        r.warnings.iter().any(|w| w.contains("stage again")),
        "{r:?}"
    );

    // Clear.
    let r = set(&e, None).unwrap();
    assert!(r.changed && r.after.is_none());
    assert!(!fs::read_to_string(&yaml).unwrap().contains("license:"));
    let reader = e.reader();
    let p = reader
        .packs()
        .unwrap()
        .into_iter()
        .find(|p| p.pack == "lic")
        .unwrap();
    assert_eq!(p.license, None);
    assert!(fs::read_to_string(&yaml).unwrap().contains("x_custom: 42"));
}
