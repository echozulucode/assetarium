//! WP-13: the Phase 1 oracle harness logic on a synthetic KayKit-shaped mini fixture.
#![allow(dead_code)]
#[path = "../examples/oracle_kaykit.rs"]
mod oracle;

use std::fs;
use std::path::Path;

use oracle::{casefold, run, Expected, Outcome};

const GLTF: &str = r#"{"buffers":[{"uri":"crate.bin"}],"images":[{"uri":"tex.png"}]}"#;
const OBJ: &str = "mtllib crate.mtl\n";
const MTL: &str = "newmtl m\nmap_Kd tex.png\n";

/// (path, content) of the mini release; folder names have spaces and mixed case on purpose.
fn release() -> Vec<(&'static str, &'static str)> {
    vec![
        ("Kit One/Assets/fbx/Crate.fbx", "f"),
        ("Kit One/Assets/fbx (Unity)/Crate.fbx", "f"),
        ("Kit One/Assets/gltf/Crate.gltf", GLTF),
        ("Kit One/Assets/gltf/crate.bin", "b"),
        ("Kit One/Assets/gltf/tex.png", "p"),
        ("Kit One/Assets/obj/Crate.obj", OBJ),
        ("Kit One/Assets/obj/crate.mtl", MTL),
        ("Kit One/Assets/obj/tex.png", "p"),
        ("Kit Two/Anim/Rig_A/Walk.fbx", "f"),
        ("Kit Two/Anim/Rig_A/Walk.gltf", "{}"),
        ("Kit Two/Readme.url", "[InternetShortcut]"),
        ("Kit Two/License.txt", "t"),
    ]
}

fn write_fixture(dir: &Path, with_hashes: bool) -> (String, String, String) {
    let root = dir.join("root");
    let okf = dir.join("okf");
    fs::create_dir_all(okf.join("analysis/models")).unwrap();
    let mut manifest = String::new();
    for (p, c) in release() {
        let abs = root.join(p);
        fs::create_dir_all(abs.parent().unwrap()).unwrap();
        fs::write(&abs, c).unwrap();
        let b3 = blake3::hash(c.as_bytes()).to_hex().to_string();
        let line = if with_hashes {
            format!(
                r#"{{"size":{},"sha256":"{}","blake3":"{b3}","path":"{p}"}}"#,
                c.len(),
                "0".repeat(64)
            )
        } else {
            format!(r#"{{"size":{},"path":"{p}"}}"#, c.len())
        };
        manifest.push_str(&line);
        manifest.push('\n');
    }
    fs::write(dir.join("manifest.ndjson"), manifest).unwrap();
    // OKF's view: its own key spelling (not lowercased), formats as counts.
    let okf_rows = [
        r#"{"logical_key":"Kit One/Assets/Crate","formats":{"fbx":1,"fbx-unity":1,"gltf":1,"obj":1}}"#,
        r#"{"logical_key":"Kit Two/Anim/Rig_A/Walk","formats":{"fbx":1,"gltf":1}}"#,
    ];
    fs::write(
        okf.join("analysis/models/logical-assets.ndjson"),
        okf_rows.join("\n") + "\n",
    )
    .unwrap();
    (
        root.display().to_string(),
        okf.display().to_string(),
        dir.join("manifest.ndjson").display().to_string(),
    )
}

fn mini() -> Expected {
    Expected {
        model_assets: 2,
        refs_total: 4,
        gltf_buffer: 1,
        gltf_image: 1,
        obj_mtllib: 1,
        mtl_map: 1,
    }
}

fn args(root: &str, okf: &str, manifest: &str, state: &Path, extra: &[&str]) -> Vec<String> {
    let mut a: Vec<String> = [
        root,
        okf,
        "--files",
        manifest,
        "--state",
        state.to_str().unwrap(),
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    a.extend(extra.iter().map(|s| s.to_string()));
    a
}

#[test]
fn mini_fixture_matches() {
    let d = tempfile::tempdir().unwrap();
    let (root, okf, man) = write_fixture(d.path(), true);
    let out = run(&args(&root, &okf, &man, &d.path().join("st"), &[]), &mini()).unwrap();
    let rep = out.report().clone();
    assert!(matches!(out, Outcome::Match(_)), "{rep:#}");
    assert_eq!(rep["ignored_url"], 1);
    assert_eq!(rep["model_assets"]["got"], 2);
    assert_eq!(rep["via_sibling"]["companion_rows"], 0);
    assert_eq!(rep["file_refs"]["unresolved"], 0);
    assert_eq!(rep["logical_keys"]["casefold_differs_from_to_lowercase"], 0);
}

#[test]
fn works_without_a_manifest_by_walking_the_root() {
    let d = tempfile::tempdir().unwrap();
    let (root, okf, _) = write_fixture(d.path(), false);
    let a: Vec<String> = [
        root.as_str(),
        okf.as_str(),
        "--state",
        d.path().join("st").to_str().unwrap(),
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    assert!(matches!(run(&a, &mini()).unwrap(), Outcome::Match(_)));
}

#[test]
fn resumes_across_budgeted_runs() {
    let d = tempfile::tempdir().unwrap();
    let (root, okf, man) = write_fixture(d.path(), true);
    let st = d.path().join("st");
    // 4 reference-bearing files (two gltf, obj, mtl); one per run with --chunk 1 and no time left
    let mut incomplete = 0;
    let final_out = loop {
        let o = run(
            &args(
                &root,
                &okf,
                &man,
                &st,
                &["--budget-secs", "0", "--chunk", "1"],
            ),
            &mini(),
        )
        .unwrap();
        match o {
            Outcome::Incomplete(ref v) => {
                incomplete += 1;
                assert_eq!(v["parsed_this_run"], 1);
                assert!(incomplete < 10);
            }
            o => break o,
        }
    };
    assert_eq!(incomplete, 3);
    assert!(
        matches!(final_out, Outcome::Match(_)),
        "{:#}",
        final_out.report()
    );
    // a finished state is reused: nothing is parsed again
    let again = run(
        &args(&root, &okf, &man, &st, &["--budget-secs", "0"]),
        &mini(),
    )
    .unwrap();
    assert!(matches!(again, Outcome::Match(_)));
}

#[test]
fn changed_manifest_identity_invalidates_state() {
    let d = tempfile::tempdir().unwrap();
    let (root, okf, man) = write_fixture(d.path(), true);
    let st = d.path().join("st");
    assert!(matches!(
        run(&args(&root, &okf, &man, &st, &[]), &mini()).unwrap(),
        Outcome::Match(_)
    ));
    // the glTF changes on disk and in the manifest: it must be re-read (buffer reference gone)
    fs::write(
        Path::new(&root).join("Kit One/Assets/gltf/Crate.gltf"),
        r#"{"images":[{"uri":"tex.png"}]}"#,
    )
    .unwrap();
    let newc = r#"{"images":[{"uri":"tex.png"}]}"#;
    let b3 = blake3::hash(newc.as_bytes()).to_hex().to_string();
    let text: String = fs::read_to_string(&man)
        .unwrap()
        .lines()
        .map(|l| {
            if l.contains("Crate.gltf") {
                format!(
                    r#"{{"size":{},"blake3":"{b3}","path":"Kit One/Assets/gltf/Crate.gltf"}}"#,
                    newc.len()
                )
            } else {
                l.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    fs::write(&man, text).unwrap();
    let o = run(&args(&root, &okf, &man, &st, &[]), &mini()).unwrap();
    assert!(matches!(o, Outcome::Mismatch(_)));
    assert_eq!(o.report()["file_refs"]["by_rel"]["gltf_buffers"]["got"], 0);
}

#[test]
fn mismatches_are_reported_and_exit_nonzero() {
    let d = tempfile::tempdir().unwrap();
    let (root, okf, man) = write_fixture(d.path(), true);
    // OKF disagrees: an extra key, and a different format set
    fs::write(
        Path::new(&okf).join("analysis/models/logical-assets.ndjson"),
        concat!(
            r#"{"logical_key":"Kit One/Assets/Crate","formats":{"fbx":1}}"#,
            "\n",
            r#"{"logical_key":"Kit Two/Anim/Rig_A/Walk","formats":{"fbx":1,"gltf":1}}"#,
            "\n",
            r#"{"logical_key":"Kit Two/Ghost","formats":{"fbx":1}}"#,
            "\n",
        ),
    )
    .unwrap();
    let o = run(&args(&root, &okf, &man, &d.path().join("st"), &[]), &mini()).unwrap();
    assert_eq!(o.code(), 1);
    let r = o.report();
    assert_eq!(r["logical_keys"]["missing_in_ours"], 1);
    assert_eq!(r["formats"]["mismatches"], 1);
    assert_eq!(r["checks"]["keys_equal_okf"], false);
}

#[test]
fn casefold_matches_python_for_the_known_differences() {
    assert_eq!(casefold("Stra\u{df}e"), "strasse");
    assert_eq!(casefold("\u{3a3}\u{3b1}\u{3c2}"), "\u{3c3}\u{3b1}\u{3c3}");
    assert_eq!(casefold("Kit One"), "kit one");
}
