//! WP-12 acceptance: scanner and manifest. Fixture trees are built in a tempdir at test time.

use std::fs;
use std::path::Path;

use asset_core::clock::{FixedClock, SystemClock};
use asset_core::error::{CoreError, GuardError};
use asset_core::manifest::{media_for_ext, Manifest};
use asset_core::relpath::RelPath;
use asset_core::scan::{drift, scan, ScanOptions, StatCache};
use asset_core::types::{Media, PackId, ReleaseVersion};

fn put(root: &Path, rel: &str, bytes: &[u8]) {
    let p = root.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, bytes).unwrap();
}

fn tree(root: &Path) {
    put(root, "Pack One/Assets/gltf/a.gltf", b"{}");
    put(root, "Pack One/Assets/fbx/a.fbx", b"fbx-bytes");
    put(root, "Pack One/tex/a.png", b"png");
    put(root, "Pack Two/b.wav", b"wav");
    put(root, "License.txt", b"cc0");
    put(root, "Thumbs.db", b"junk");
}

fn manifest_of(root: &Path, opts: &ScanOptions) -> Manifest {
    let s = scan(root, opts, &FixedClock("2026-11-20T10:00:00Z".into())).unwrap();
    Manifest::from_scan(
        "kay-pack".parse::<PackId>().unwrap(),
        "1.0.0".parse::<ReleaseVersion>().unwrap(),
        1,
        &s,
        opts,
        None,
    )
}

#[test]
fn manifest_layout_and_byte_identity_with_fixed_clock() {
    let d = tempfile::tempdir().unwrap();
    tree(d.path());
    let opts = ScanOptions {
        sha256: true,
        ignore: vec![],
    };
    let clock = FixedClock("2026-11-20T10:02:11Z".into());
    let (m1, m2) = (manifest_of(d.path(), &opts), manifest_of(d.path(), &opts));
    let (o1, o2) = (d.path().join("../m1.ndjson"), d.path().join("../m2.ndjson"));
    m1.write(&o1, &clock).unwrap();
    m2.write(&o2, &clock).unwrap();
    let (b1, b2) = (fs::read(&o1).unwrap(), fs::read(&o2).unwrap());
    assert_eq!(b1, b2);

    let text = String::from_utf8(b1).unwrap();
    assert!(!text.contains('\r') && text.ends_with('\n'));
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 1 + 5); // Thumbs.db ignored
    assert!(lines[0].starts_with(
        r#"{"$manifest":1,"pack":"kay-pack","version":"1.0.0","seq":1,"hashes":["blake3","sha256"],"files":5,"bytes":"#
    ));
    assert!(lines[0]
        .contains(r#""ignored":1,"source":"scan","created":"2026-11-20T10:02:11Z","subpacks":{"#));
    assert!(lines[0].contains(r#""":"_root""#));
    assert!(lines[0].contains(r#""Pack One":"pack-one""#));
    // Entry key order p, s, h, sha256, k; sorted by path bytes ("License.txt" < "Pack One" < "Pack Two").
    assert!(lines[1].starts_with(r#"{"p":"License.txt","s":3,"h":"b3:"#));
    assert!(lines[1].contains(r#","sha256":""#) && lines[1].ends_with(r#","k":"document/txt"}"#));
    let paths: Vec<&str> = lines[1..]
        .iter()
        .map(|l| l.split('"').nth(3).unwrap())
        .collect();
    let mut sorted = paths.clone();
    sorted.sort_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
    assert_eq!(paths, sorted);

    // Round trip.
    let back = Manifest::read(&o1).unwrap();
    assert_eq!(back.entries, m1.entries);
    assert_eq!(back.header.created, "2026-11-20T10:02:11Z");
    assert_eq!(back.header.hashes, ["blake3", "sha256"]);
    let _ = fs::remove_file(o1);
    let _ = fs::remove_file(o2);
}

#[test]
fn identical_modulo_created_with_system_clock() {
    let d = tempfile::tempdir().unwrap();
    tree(d.path());
    let out = tempfile::tempdir().unwrap();
    let opts = ScanOptions::default();
    let m = manifest_of(d.path(), &opts);
    let a = out.path().join("a");
    let b = out.path().join("b");
    m.write(&a, &SystemClock).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1100));
    m.write(&b, &SystemClock).unwrap();
    let strip = |p: &Path| {
        let t = fs::read_to_string(p).unwrap();
        let mut l: Vec<String> = t.lines().map(str::to_owned).collect();
        let v: serde_json::Value = serde_json::from_str(&l[0]).unwrap();
        l[0] = l[0].replace(v["created"].as_str().unwrap(), "");
        l
    };
    assert_eq!(strip(&a), strip(&b));
    let ta = fs::read_to_string(&a).unwrap();
    let tb = fs::read_to_string(&b).unwrap();
    assert_ne!(ta.lines().next(), tb.lines().next());
}

#[test]
fn newer_format_and_line_numbered_errors() {
    let out = tempfile::tempdir().unwrap();
    let f = out.path().join("m");
    fs::write(&f, "{\"$manifest\":2,\"pack\":\"x\"}\n").unwrap();
    assert!(matches!(
        Manifest::read(&f),
        Err(CoreError::Guard(GuardError::NewerFormat {
            found: 2,
            supported: 1,
            ..
        }))
    ));

    let d = tempfile::tempdir().unwrap();
    tree(d.path());
    let good = out.path().join("good");
    manifest_of(d.path(), &ScanOptions::default())
        .write(&good, &FixedClock("t".into()))
        .unwrap();
    let mut lines: Vec<String> = fs::read_to_string(&good)
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect();
    lines[3] = "{not json".into();
    fs::write(&f, lines.join("\n") + "\n").unwrap();
    match Manifest::read(&f) {
        Err(CoreError::Manifest { line, .. }) => assert_eq!(line, 4),
        other => panic!("{other:?}"),
    }
    // Out-of-order lines.
    let mut lines: Vec<String> = fs::read_to_string(&good)
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect();
    lines.swap(1, 2);
    fs::write(&f, lines.join("\n") + "\n").unwrap();
    assert!(matches!(
        Manifest::read(&f),
        Err(CoreError::Manifest { line: 3, .. })
    ));
    // Hostile path in an entry.
    let mut lines: Vec<String> = fs::read_to_string(&good)
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect();
    lines[2] = r#"{"p":"../x","s":1,"h":"b3:00","k":"other/"}"#.into();
    fs::write(&f, lines.join("\n") + "\n").unwrap();
    assert!(matches!(
        Manifest::read(&f),
        Err(CoreError::Manifest { line: 3, .. })
    ));
}

#[test]
fn media_table() {
    assert_eq!(media_for_ext("GLB"), Media::Model);
    assert_eq!(media_for_ext("tga"), Media::Image);
    assert_eq!(media_for_ext("flac"), Media::Audio);
    assert_eq!(media_for_ext("otf"), Media::Font);
    assert_eq!(media_for_ext("blend"), Media::Source);
    assert_eq!(media_for_ext("json"), Media::Document);
    assert_eq!(media_for_ext("7z"), Media::Archive);
    assert_eq!(media_for_ext("bin"), Media::Other);
    assert_eq!(media_for_ext("mtl"), Media::Other);
}

#[test]
fn ignores_are_counted_not_listed() {
    let d = tempfile::tempdir().unwrap();
    let r = d.path();
    put(r, "keep.png", b"1");
    put(r, "Thumbs.db", b"x");
    put(r, "sub/desktop.ini", b"x");
    put(r, "sub/.DS_Store", b"x");
    put(r, "__MACOSX/._keep.png", b"x");
    put(r, "sub/__MACOSX/a", b"x");
    put(r, "sub/scratch.tmp", b"x");
    put(r, "sub/~$lock.docx", b"x");
    put(r, "links/page.url", b"x");
    put(r, "links/deep/other.url", b"x");
    let opts = ScanOptions {
        sha256: false,
        ignore: vec!["*.url".into()],
    };
    let s = scan(r, &opts, &SystemClock).unwrap();
    assert_eq!(s.files.len(), 1);
    assert_eq!(s.files[0].path.as_str(), "keep.png");
    assert_eq!(s.ignored, 9);
    assert!(s.unreadable.is_empty());
    let m = Manifest::from_scan(
        "p1".parse().unwrap(),
        "1".parse().unwrap(),
        1,
        &s,
        &opts,
        None,
    );
    assert_eq!(m.header.ignored, 9);
}

#[test]
fn root_git_dir_is_ignored_and_counted_nested_repo_is_not_descended() {
    let d = tempfile::tempdir().unwrap();
    let r = d.path();
    put(r, ".git/HEAD", b"x");
    put(r, ".git/objects/aa", b"x");
    put(r, "a.png", b"1");
    put(r, "Lib/.git/HEAD", b"x");
    put(r, "Lib/inner.png", b"x");
    put(r, "Sub/ok.png", b"x");
    let s = scan(r, &ScanOptions::default(), &SystemClock).unwrap();
    let paths: Vec<&str> = s.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(paths, ["Sub/ok.png", "a.png"]);
    assert_eq!(s.nested_repos, ["Lib"]);
    assert_eq!(s.ignored, 2);
}

#[cfg(unix)]
#[test]
fn symlinks_are_skipped_and_reported() {
    let d = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    put(outside.path(), "secret.png", b"s");
    let r = d.path();
    put(r, "real.png", b"1");
    std::os::unix::fs::symlink(outside.path().join("secret.png"), r.join("link.png")).unwrap();
    std::os::unix::fs::symlink(outside.path(), r.join("linkdir")).unwrap();
    std::os::unix::fs::symlink(r.join("nowhere"), r.join("dangling")).unwrap();
    let s = scan(r, &ScanOptions::default(), &SystemClock).unwrap();
    assert_eq!(s.files.len(), 1);
    assert_eq!(s.skipped_links, ["dangling", "link.png", "linkdir"]);
    assert!(s.unreadable.is_empty());
}

#[cfg(unix)]
#[test]
fn unreadable_blocks_manifest_write() {
    use std::os::unix::fs::PermissionsExt;
    let d = tempfile::tempdir().unwrap();
    let r = d.path();
    put(r, "ok.png", b"1");
    put(r, "secret.png", b"2");
    let secret = r.join("secret.png");
    fs::set_permissions(&secret, fs::Permissions::from_mode(0o000)).unwrap();
    if fs::File::open(&secret).is_ok() {
        eprintln!("skipping: running with permissions that ignore file modes (root)");
        return;
    }
    let opts = ScanOptions::default();
    let s = scan(r, &opts, &SystemClock).unwrap();
    assert_eq!(s.files.len(), 1);
    assert_eq!(s.unreadable.len(), 1);
    assert_eq!(s.unreadable[0].path, "secret.png");
    let m = Manifest::from_scan(
        "p1".parse().unwrap(),
        "1".parse().unwrap(),
        1,
        &s,
        &opts,
        None,
    );
    let out = tempfile::tempdir().unwrap();
    let target = out.path().join("m.ndjson");
    match m.write(&target, &SystemClock) {
        Err(CoreError::Guard(GuardError::IncompleteManifest(1))) => {}
        other => panic!("{other:?}"),
    }
    assert!(!target.exists());
    assert_eq!(fs::read_dir(out.path()).unwrap().count(), 0);
}

#[cfg(unix)]
#[test]
fn unindexable_name_with_colon_and_unreadable_dir() {
    let d = tempfile::tempdir().unwrap();
    let r = d.path();
    put(r, "fine.png", b"1");
    put(r, "bad:name.png", b"2");
    put(r, "con.png", b"3");
    put(r, "Bad:Dir/inner.png", b"4");
    let s = scan(r, &ScanOptions::default(), &SystemClock).unwrap();
    let paths: Vec<&str> = s.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(paths, ["fine.png"]);
    let un: Vec<(&str, &str)> = s
        .unindexable
        .iter()
        .map(|u| (u.path.as_str(), u.reason.as_str()))
        .collect();
    assert_eq!(
        un,
        [
            ("Bad:Dir", "':' in path"),
            ("bad:name.png", "':' in path"),
            ("con.png", "Windows device name con"),
        ]
    );
}

#[cfg(unix)]
#[test]
fn non_utf8_name_is_unindexable() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    let d = tempfile::tempdir().unwrap();
    fs::write(d.path().join(OsStr::from_bytes(b"bad\xff.png")), b"x").unwrap();
    let s = scan(d.path(), &ScanOptions::default(), &SystemClock).unwrap();
    assert!(s.files.is_empty());
    assert_eq!(s.unindexable.len(), 1);
    assert!(s.unindexable[0].reason.contains("UTF-8"));
}

#[cfg(unix)]
#[test]
fn key_collision_for_case_twins_first_in_path_order_owns() {
    let d = tempfile::tempdir().unwrap();
    let r = d.path();
    put(r, "a/A.png", b"upper");
    put(r, "a/a.png", b"lower");
    put(r, "b.png", b"x");
    let s = scan(r, &ScanOptions::default(), &SystemClock).unwrap();
    assert_eq!(s.files.len(), 3); // both stay listed; the second matches by hash only (§5.3)
    assert_eq!(s.key_collisions.len(), 1);
    let c = &s.key_collisions[0];
    assert_eq!(c.key, "a/a.png");
    assert_eq!(c.owner.as_str(), "a/A.png");
    assert_eq!(c.other.as_str(), "a/a.png");
}

#[cfg(unix)]
#[test]
fn nfd_name_warns_once_per_offending_prefix() {
    let d = tempfile::tempdir().unwrap();
    let r = d.path();
    let nfd = "Cafe\u{301}"; // "Café" decomposed
    put(r, &format!("{nfd}/one.png"), b"1");
    put(r, &format!("{nfd}/two.png"), b"2");
    put(r, "plain.png", b"3");
    put(r, "Caf\u{e9}2.png", b"4"); // NFC: no warning
    let s = scan(r, &ScanOptions::default(), &SystemClock).unwrap();
    assert_eq!(s.warnings.len(), 1);
    assert_eq!(s.warnings[0].path, nfd);
    assert_eq!(s.warnings[0].kind.as_str(), "non_nfc_name");
    // RelPath keeps the on-disk spelling; the key is NFC.
    assert!(s
        .files
        .iter()
        .any(|f| f.path.as_str() == format!("{nfd}/one.png")));
}

#[test]
fn hashes_match_reference_and_sha256_is_opt_in() {
    let d = tempfile::tempdir().unwrap();
    let big: Vec<u8> = (0..1_000_000u32).map(|i| (i % 251) as u8).collect();
    put(d.path(), "big.bin", &big);
    put(d.path(), "empty.txt", b"");
    let s = scan(d.path(), &ScanOptions::default(), &SystemClock).unwrap();
    assert!(s.files.iter().all(|f| f.sha256.is_none()));
    let s2 = scan(
        d.path(),
        &ScanOptions {
            sha256: true,
            ignore: vec![],
        },
        &SystemClock,
    )
    .unwrap();
    let f = s2
        .files
        .iter()
        .find(|f| f.path.as_str() == "big.bin")
        .unwrap();
    assert_eq!(f.size, 1_000_000);
    assert_eq!(f.blake3, asset_core::types::BlobHash::of(&big));
    let e = s2
        .files
        .iter()
        .find(|f| f.path.as_str() == "empty.txt")
        .unwrap();
    assert_eq!(
        e.sha256.unwrap().to_hex(),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(s2.total_bytes(), 1_000_000);
}

#[test]
fn bad_ignore_glob_and_bad_root_are_errors() {
    let d = tempfile::tempdir().unwrap();
    let bad = ScanOptions {
        sha256: false,
        ignore: vec!["[".into()],
    };
    assert!(matches!(
        scan(d.path(), &bad, &SystemClock),
        Err(CoreError::Invalid(_))
    ));
    let f = d.path().join("file");
    fs::write(&f, b"x").unwrap();
    assert!(scan(&f, &ScanOptions::default(), &SystemClock).is_err());
    assert!(scan(
        &d.path().join("missing"),
        &ScanOptions::default(),
        &SystemClock
    )
    .is_err());
}

#[test]
fn drift_reports_missing_changed_extra() {
    let d = tempfile::tempdir().unwrap();
    let r = d.path();
    tree(r);
    let opts = ScanOptions::default();
    let s = scan(r, &opts, &SystemClock).unwrap();
    let cache = StatCache::from_scan(&s);
    let m = Manifest::from_scan(
        "p1".parse().unwrap(),
        "1".parse().unwrap(),
        1,
        &s,
        &opts,
        None,
    );
    assert!(drift(r, &m, Some(&cache), &opts).unwrap().is_clean());
    assert!(drift(r, &m, None, &opts).unwrap().is_clean());

    fs::remove_file(r.join("Pack Two/b.wav")).unwrap();
    put(r, "Pack One/tex/a.png", b"png-but-longer"); // size change
    put(r, "new.png", b"n");
    put(r, "Thumbs.db", b"ignored stays ignored");
    let dr = drift(r, &m, None, &opts).unwrap();
    let names = |v: &[RelPath]| v.iter().map(|p| p.as_str().to_owned()).collect::<Vec<_>>();
    assert_eq!(names(&dr.missing), ["Pack Two/b.wav"]);
    assert_eq!(names(&dr.changed), ["Pack One/tex/a.png"]);
    assert_eq!(names(&dr.extra), ["new.png"]);

    // Same size, different mtime: only the cache can see it.
    put(r, "License.txt", b"xyz"); // same length as "cc0"
    let f = fs::File::options()
        .write(true)
        .open(r.join("License.txt"))
        .unwrap();
    f.set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(5))
        .unwrap();
    drop(f);
    let without = drift(r, &m, None, &opts).unwrap();
    assert!(!names(&without.changed).contains(&"License.txt".to_owned()));
    let with = drift(r, &m, Some(&cache), &opts).unwrap();
    assert!(names(&with.changed).contains(&"License.txt".to_owned()));
}

#[test]
fn default_subpack_slugs() {
    let d = tempfile::tempdir().unwrap();
    let r = d.path();
    put(r, "KayKit Dungeon Pack 1.1/a.png", b"1");
    put(r, "kaykit-dungeon-pack-1-1/b.png", b"2");
    put(r, "!!!/c.png", b"3");
    put(r, "root.txt", b"4");
    let m = manifest_of(r, &ScanOptions::default());
    let sp = &m.header.subpacks;
    assert_eq!(sp[""].as_str(), "_root");
    // Folder byte order: 'K' < 'k', so the first folder keeps the plain slug.
    assert_eq!(
        sp["KayKit Dungeon Pack 1.1"].as_str(),
        "kaykit-dungeon-pack-1-1"
    );
    assert_eq!(
        sp["kaykit-dungeon-pack-1-1"].as_str(),
        "kaykit-dungeon-pack-1-1-2"
    );
    assert_eq!(sp["!!!"].as_str(), "sub");
}
