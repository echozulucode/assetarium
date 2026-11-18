//! WP-33: core parts of the FE-3 review rulings (L6 release versions, L3 reference classes, M1
//! racily-clean helpers, H1 single-read hashing with references). Synthetic data only.

use std::fs;
use std::time::{Duration, SystemTime};

use asset_core::refs::{self, RefsResult};
use asset_core::scan;
use asset_core::types::{BlobHash, ReleaseVersion};
use asset_core::RelPath;

#[test]
fn l6_release_versions_never_end_with_a_dot() {
    for bad in ["1.", "6.1.0.", "a..", "v1.", "1.0-rc."] {
        assert!(bad.parse::<ReleaseVersion>().is_err(), "{bad}");
    }
    for ok in ["1", "1.0", "6.1.0", "v1.0-rc.1", "1+b.2", "con2"] {
        assert!(ok.parse::<ReleaseVersion>().is_ok(), "{ok}");
    }
    // Device names stay refused, with or without an extension-like tail.
    for bad in ["con", "nul.1", "com1", "lpt9.x", "aux"] {
        assert!(bad.parse::<ReleaseVersion>().is_err(), "{bad}");
    }
}

#[test]
fn l3_extract_records_its_class_and_is_for_checks_it() {
    let obj: RelPath = "a/b.obj".parse().unwrap();
    let mtl: RelPath = "a/b.mtl".parse().unwrap();
    let r = refs::extract(&obj, b"mtllib b.mtl\nv 0 0 0\n");
    assert_eq!(r.class.as_deref(), Some("obj"));
    assert!(r.is_for(&obj));
    assert!(
        r.is_for(&"X/Y.OBJ".parse().unwrap()),
        "extension case is folded"
    );
    assert!(!r.is_for(&mtl));
    assert!(
        !RefsResult::default().is_for(&obj),
        "a row without a class is a miss"
    );
    // The class is stored with the row and survives a round trip.
    let json = serde_json::to_string(&r).unwrap();
    assert_eq!(serde_json::from_str::<RefsResult>(&json).unwrap(), r);
    // Older rows (no class key) still parse.
    let old: RefsResult = serde_json::from_str(
        r#"{"refs":[],"truncated":false,"animations":null,"skins":null,"error":null}"#,
    )
    .unwrap();
    assert_eq!(old.class, None);
}

#[test]
fn m1_racily_clean_rule() {
    let s = 1_000_000_000i64;
    assert!(scan::racily_clean(0, 100 * s), "mtime unknown");
    assert!(scan::racily_clean(50 * s, 0), "recording time unknown");
    assert!(scan::racily_clean(99 * s, 100 * s));
    assert!(scan::racily_clean(98 * s + 1, 100 * s));
    assert!(
        scan::racily_clean(98 * s, 100 * s),
        "mtime >= write time - 2 s is racy"
    );
    assert!(!scan::racily_clean(97 * s, 100 * s));
    assert!(!scan::racily_clean(10 * s, 100 * s));
}

#[cfg(unix)]
#[test]
fn m1_file_ids_distinguish_a_replaced_file() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("f");
    fs::write(&p, "one").unwrap();
    let a = scan::file_id_of(&p).unwrap();
    // Keep the old inode alive so the new file cannot reuse it.
    let keep = d.path().join("keep");
    fs::rename(&p, &keep).unwrap();
    fs::write(&p, "two").unwrap();
    assert_ne!(scan::file_id_of(&p).unwrap(), a);
    assert_eq!(scan::file_id_of(&keep).unwrap(), a);
}

fn glb(json: &str, bin: usize) -> Vec<u8> {
    let mut j = json.as_bytes().to_vec();
    while !j.len().is_multiple_of(4) {
        j.push(b' ');
    }
    let mut v = b"glTF".to_vec();
    v.extend(2u32.to_le_bytes());
    v.extend(((12 + 8 + j.len() + 8 + bin) as u32).to_le_bytes());
    v.extend((j.len() as u32).to_le_bytes());
    v.extend(b"JSON");
    v.extend(&j);
    v.extend((bin as u32).to_le_bytes());
    v.extend(b"BIN\0");
    v.extend(vec![7u8; bin]);
    v
}

#[test]
fn h1_prefix_bytes_equal_what_the_bounded_read_returns() {
    let d = tempfile::tempdir().unwrap();
    let json = r#"{"asset":{"version":"2.0"},"buffers":[{"uri":"x.bin","byteLength":4}]}"#;
    let cases: Vec<(&str, Vec<u8>)> = vec![
        ("a.glb", glb(json, 5000)),
        ("short.glb", b"glTF\x02".to_vec()),
        ("notglb.glb", vec![1u8; 100]),
        ("huge_len.glb", {
            let mut v = glb(json, 0);
            v[12..16].copy_from_slice(&u32::MAX.to_le_bytes());
            v
        }),
        ("a.gltf", json.as_bytes().to_vec()),
        ("a.obj", b"mtllib m.mtl\nv 1 2 3\n".to_vec()),
        ("empty.mtl", Vec::new()),
    ];
    for (name, bytes) in cases {
        let abs = d.path().join(name);
        fs::write(&abs, &bytes).unwrap();
        let rel: RelPath = name.parse().unwrap();
        let want = refs::read_for_extract(&abs, &rel).unwrap();
        let got = refs::extract_bytes_from_prefix(&rel, &bytes);
        assert_eq!(got, want.as_slice(), "{name}");
    }
}

#[test]
fn h1_hash_path_parses_the_bytes_it_hashed() {
    let d = tempfile::tempdir().unwrap();
    let json = r#"{"asset":{"version":"2.0"},"buffers":[{"uri":"x.bin","byteLength":4}]}"#;
    for (name, bytes) in [
        ("m.gltf", json.as_bytes().to_vec()),
        ("m.glb", glb(json, 300_000)), // larger than the read buffer: several reads
        ("m.obj", b"mtllib m.mtl\nv 1 2 3\n".to_vec()),
    ] {
        let abs = d.path().join(name);
        fs::write(&abs, &bytes).unwrap();
        let t = SystemTime::now() - Duration::from_secs(60);
        fs::OpenOptions::new()
            .write(true)
            .open(&abs)
            .unwrap()
            .set_modified(t)
            .unwrap();
        let rel: RelPath = name.parse().unwrap();
        let h = scan::hash_path(&abs, &rel, true, true).unwrap();
        assert_eq!(h.blake3, BlobHash::of(&bytes), "{name}");
        assert_eq!(h.size, bytes.len() as u64);
        let want = refs::extract(&rel, &refs::read_for_extract(&abs, &rel).unwrap());
        assert_eq!(h.refs, Some(want), "{name}");
        // Not asked, or not reference-bearing: no references.
        assert!(scan::hash_path(&abs, &rel, true, false)
            .unwrap()
            .refs
            .is_none());
    }
    let png = d.path().join("p.png");
    fs::write(&png, b"x").unwrap();
    assert!(
        scan::hash_path(&png, &"p.png".parse().unwrap(), false, true)
            .unwrap()
            .refs
            .is_none()
    );
}

#[test]
fn d2_a_paused_walk_continues_to_the_same_entries() {
    use asset_core::scan::{walk_tree, walk_tree_until, ScanOptions, WalkStep};
    use std::time::Instant;
    let d = tempfile::tempdir().unwrap();
    for i in 0..300 {
        let sub = d.path().join(format!("dir{}/inner{}", i % 9, i % 4));
        fs::create_dir_all(&sub).unwrap();
        fs::write(sub.join(format!("f{i:03}.png")), "x").unwrap();
    }
    // A nested repository and a root .git folder: handled once, not again after a resume.
    fs::create_dir_all(d.path().join("dir3/repo/.git")).unwrap();
    fs::write(d.path().join("dir3/repo/a.png"), "x").unwrap();
    fs::create_dir_all(d.path().join(".git")).unwrap();
    fs::write(d.path().join(".git/HEAD"), "ref").unwrap();
    let opts = ScanOptions::default();
    let want = walk_tree(d.path(), &opts).unwrap();
    let mut progress = None;
    let mut pauses = 0;
    let got = loop {
        let past = Some(Instant::now());
        match walk_tree_until(d.path(), &opts, past, progress.take()).unwrap() {
            WalkStep::Done(w) => break w,
            WalkStep::Paused(p) => {
                pauses += 1;
                assert!(pauses < 100, "every call must make progress");
                progress = Some(p);
            }
        }
    };
    assert!(pauses >= 3, "the deadline was already spent: {pauses}");
    let paths = |w: &asset_core::scan::WalkResult| -> Vec<String> {
        w.entries
            .iter()
            .map(|e| e.path.as_str().to_owned())
            .collect()
    };
    assert_eq!(paths(&got), paths(&want));
    assert_eq!(got.ignored, want.ignored);
    assert_eq!(got.nested_repos, want.nested_repos);
    assert_eq!(got.skipped_links, want.skipped_links);
}
