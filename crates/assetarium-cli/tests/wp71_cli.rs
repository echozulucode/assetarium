//! WP-71S (contract v5 §19.24.2, §19.24.3): `pack license` (exit codes 0/2/3/5, JSON shapes,
//! `--clear`), `pack add --license-file`, the one-line licence hint of `pack add` / `pack update`
//! (which never sets the licence), and the rig in `show` and `related --mode rig`. Catalogs are
//! built through the binary from synthetic files (never the asset folders).

#[path = "fixtures/wp21/env.rs"]
mod env;
#[path = "../../asset-catalog/tests/fixtures/wp71/rigs.rs"]
mod rigs;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use asset_core::lock::CatalogLock;
use env::*;
use serde_json::{json, Value};

const SIG_MEDIUM: &str = "rig:27deef3a56a7da36";
const SIG_LARGE: &str = "rig:aa3da1fafb6f91c8";

/// KayKit-style CC0 licence text (written here; nothing is copied from a pack).
const CC0: &str = "License\n\nThis pack is released under Creative Commons Zero (CC0).\nhttps://creativecommons.org/publicdomain/zero/1.0/\nYou may use it in personal and commercial projects.\n";

/// A pack folder with a CC0 licence file at its root.
fn lic_src(e: &Env, name: &str) -> PathBuf {
    let src = e.root.join("src").join(name);
    fs::create_dir_all(src.join("Docs")).unwrap();
    fs::write(src.join("License.txt"), CC0).unwrap();
    fs::write(src.join("a.obj"), "v 0 0 0\n").unwrap();
    fs::write(src.join("Docs/notes.txt"), "nothing to see\n").unwrap();
    src
}

fn add(e: &Env, pack: &str, src: &Path, extra: &[&str]) -> Out {
    let mut args = vec![
        "pack",
        "add",
        pack,
        "--from",
        src.to_str().unwrap(),
        "--version",
        "1.0.0",
    ];
    args.extend_from_slice(extra);
    e.run(&args)
}

fn report(e: &Env, pack: &str) -> Value {
    let o = e.run(&["pack", "license", pack, "--json"]);
    assert_eq!(o.code, 0, "{} {}", o.stdout, o.stderr);
    o.json()
}

fn run_with(e: &Env, args: &[&str], vars: &[(&str, &str)]) -> Out {
    let mut c = Command::new(env!("CARGO_BIN_EXE_assetarium-cli"));
    c.args(args);
    e.apply_env(&mut c);
    c.envs(vars.iter().copied());
    let o = c.output().unwrap();
    Out {
        code: o.status.code().unwrap_or(-1),
        stdout: String::from_utf8(o.stdout).unwrap(),
        stderr: String::from_utf8(o.stderr).unwrap(),
    }
}

/// WP-78 (contract v5 §19.27.3, replacing §19.24.3's "never set"): a clear licence file is
/// recorded at add, marked as detected; `--no-license-detect`, `--own` and a given licence win.
#[test]
fn pack_add_records_a_clear_licence_as_detected() {
    let e = Env::new();
    let src = lic_src(&e, "lic");

    let o = add(&e, "lic", &src, &[]);
    assert_eq!(o.code, 0, "{} {}", o.stdout, o.stderr);
    assert!(
        o.stderr
            .lines()
            .any(|l| l == "lic: licence CC0-1.0 recorded (detected from License.txt)"),
        "{}",
        o.stderr
    );
    assert!(!o.stdout.contains("recorded"), "stdout is the result only");
    let r = report(&e, "lic");
    assert_eq!(r["current"]["id"], "CC0-1.0", "{r}");
    assert_eq!(r["current"]["file"], "License.txt");
    assert!(r["current"]["detected"].is_string(), "{r}");

    // --json: stdout stays one JSON document; the licence is still recorded.
    let o = add(&e, "lic2", &src, &["--json"]);
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert_eq!(o.json()["pack"], "lic2");
    assert_eq!(report(&e, "lic2")["current"]["id"], "CC0-1.0");

    // Turned off: nothing recorded.
    assert_eq!(add(&e, "lic4", &src, &["--no-license-detect"]).code, 0);
    assert!(report(&e, "lic4").get("current").is_none());

    // The developer's own pack: nothing recorded, marked own.
    assert_eq!(add(&e, "lic5", &src, &["--own"]).code, 0);
    let r = report(&e, "lic5");
    assert!(r.get("current").is_none(), "{r}");
    assert_eq!(r["own"], true);

    // Another licence given: the given one is what is recorded, not marked as detected.
    let o = add(&e, "lic3", &src, &["--license", "MIT"]);
    assert_eq!(o.code, 0, "{}", o.stderr);
    let r = report(&e, "lic3");
    assert_eq!(r["current"]["id"], "MIT");
    assert!(r["current"].get("detected").is_none(), "{r}");
}

#[test]
fn pack_license_exit_codes_json_shapes_and_clear() {
    let e = Env::new();
    let src = lic_src(&e, "lic");
    assert_eq!(add(&e, "lic", &src, &["--no-license-detect"]).code, 0);

    // Show (PackLicenseReport): nothing recorded, the detection.
    let r = report(&e, "lic");
    assert_eq!(r["pack"], "lic");
    assert!(r.get("current").is_none());
    let d = &r["detection"];
    assert_eq!(d["ambiguous"], false);
    assert_eq!(d["complete"], true);
    let c0 = &d["candidates"][0];
    assert_eq!(c0["path"], "License.txt");
    assert_eq!(c0["kind"], "license");
    assert_eq!(c0["suggested"], "CC0-1.0");
    assert_eq!(c0["bytes"], CC0.len() as u64);
    let o = e.run(&["pack", "license", "lic"]);
    assert_eq!(o.code, 0);
    assert!(o.stdout.contains("license: not recorded"), "{}", o.stdout);
    assert!(
        o.stdout.contains(
            "record it with 'assetarium-cli pack license lic --set CC0-1.0 --file License.txt'"
        ),
        "{}",
        o.stdout
    );

    // Set (SetLicenseResult).
    let o = e.run(&[
        "pack",
        "license",
        "lic",
        "--set",
        "CC0-1.0",
        "--file",
        "License.txt",
        "--json",
    ]);
    assert_eq!(o.code, 0, "{}", o.stderr);
    let s = o.json();
    assert_eq!(s["pack"], "lic");
    assert!(s.get("before").is_none(), "{s}");
    assert_eq!(
        s["after"],
        json!({"id": "CC0-1.0", "file": "License.txt", "commitToRepo": "forbidden"})
    );
    assert_eq!(s["changed"], true);
    assert_eq!(s["stagedUpdates"], json!([]));
    assert!(s["warnings"].is_array());
    let r = report(&e, "lic");
    assert_eq!(r["current"]["id"], "CC0-1.0");
    // The index carries it.
    let o = e.run(&["packs", "--json"]);
    assert!(o.stdout.contains("\"license\":\"CC0-1.0\""), "{}", o.stdout);

    // Same again: unchanged. Change commitToRepo only.
    let s = e
        .run(&[
            "pack",
            "license",
            "lic",
            "--set",
            "CC0-1.0",
            "--file",
            "License.txt",
            "--json",
        ])
        .json();
    assert_eq!(s["changed"], false, "{s}");
    let o = e.run(&[
        "pack",
        "license",
        "lic",
        "--set",
        "CC0-1.0",
        "--commit-to-repo",
        "allowed",
    ]);
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert!(
        o.stdout.contains("license of lic:") && o.stdout.contains("commit to repository: allowed"),
        "{}",
        o.stdout
    );
    assert_eq!(report(&e, "lic")["current"]["commitToRepo"], "allowed");

    // Usage and invalid input: 2, nothing on stdout, nothing changed.
    let yaml = e.catalog().join("packs/lic/pack.yaml");
    let before = fs::read(&yaml).unwrap();
    for args in [
        vec!["pack", "license", "lic", "--set", "not valid!"],
        vec![
            "pack", "license", "lic", "--set", "CC0-1.0", "--file", "Nope.txt",
        ],
        vec![
            "pack", "license", "lic", "--set", "CC0-1.0", "--file", "../x.txt",
        ],
        vec!["pack", "license", "lic", "--set", "CC0-1.0", "--clear"],
        vec!["pack", "license", "lic", "--file", "License.txt"],
        vec!["pack", "license", "lic", "--commit-to-repo", "maybe"],
        vec!["pack", "license", "Not A Pack"],
    ] {
        let o = e.run(&args);
        assert_eq!(o.code, 2, "{args:?}: {} {}", o.stdout, o.stderr);
        assert!(o.stdout.is_empty(), "{args:?}: {}", o.stdout);
    }
    assert_eq!(fs::read(&yaml).unwrap(), before);

    // Unknown pack: 3.
    for args in [
        vec!["pack", "license", "ghost"],
        vec!["pack", "license", "ghost", "--json"],
        vec!["pack", "license", "ghost", "--set", "CC0-1.0"],
        vec!["pack", "license", "ghost", "--clear"],
    ] {
        let o = e.run(&args);
        assert_eq!(o.code, 3, "{args:?}: {}", o.stderr);
        assert!(o.stdout.is_empty());
    }

    // The catalog lock held by another writer: 5, nothing written.
    let held = CatalogLock::acquire_default(&e.catalog()).unwrap();
    let o = run_with(
        &e,
        &["pack", "license", "lic", "--clear"],
        &[("ASSETARIUM_LOCK_WAIT_MS", "200")],
    );
    assert_eq!(o.code, 5, "{} {}", o.stdout, o.stderr);
    drop(held);
    assert_eq!(fs::read(&yaml).unwrap(), before);

    // Clear.
    let o = e.run(&["pack", "license", "lic", "--clear", "--json"]);
    assert_eq!(o.code, 0, "{}", o.stderr);
    let s = o.json();
    assert_eq!(s["changed"], true);
    assert_eq!(s["before"]["id"], "CC0-1.0");
    assert!(s.get("after").is_none(), "{s}");
    assert!(report(&e, "lic").get("current").is_none());
    assert!(!fs::read_to_string(&yaml).unwrap().contains("license:"));
    let o = e.run(&["pack", "license", "lic", "--clear"]);
    assert_eq!(o.code, 0);
    assert!(o.stdout.contains("unchanged: not recorded"), "{}", o.stdout);

    // A pack whose folder is not on this machine: no detection.
    let roots = e.root.join("data/roots.toml");
    let text = fs::read_to_string(&roots).unwrap();
    fs::rename(&src, e.root.join("src/moved")).unwrap();
    let r = report(&e, "lic");
    assert!(r.get("detection").is_none(), "{r}");
    let o = e.run(&["pack", "license", "lic"]);
    assert!(o.stdout.contains("not checked"), "{}", o.stdout);
    assert_eq!(fs::read_to_string(&roots).unwrap(), text);
}

#[test]
fn pack_update_prints_the_hint_and_never_sets_the_licence() {
    let e = Env::new();
    let v1 = e.root.join("src/v1");
    fs::create_dir_all(&v1).unwrap();
    fs::write(v1.join("a.obj"), "v 0 0 0\n").unwrap();
    assert_eq!(add(&e, "lic", &v1, &[]).code, 0);
    let v2 = lic_src(&e, "v2");
    let o = e.run(&[
        "pack",
        "update",
        "lic",
        "--from",
        v2.to_str().unwrap(),
        "--version",
        "2.0.0",
    ]);
    assert_eq!(o.code, 0, "{} {}", o.stdout, o.stderr);
    assert!(
        o.stderr.lines().any(|l| l
            == "licence file found: License.txt (looks like CC0-1.0); record it after applying with 'assetarium-cli pack license lic --set CC0-1.0 --file License.txt'"),
        "{}",
        o.stderr
    );
    assert!(report(&e, "lic").get("current").is_none());
}

fn add_rig_pack(e: &Env) {
    let src = e.root.join("src/kk");
    for (rel, bytes) in rigs::kaykit_like() {
        let p = src.join(&rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, bytes).unwrap();
    }
    assert_eq!(add(e, "kk", &src, &["--license", "CC0-1.0"]).code, 0);
    let o = e.run(&["analyze", "kk"]);
    assert_eq!(o.code, 0, "{} {}", o.stdout, o.stderr);
}

fn id_in(e: &Env, pack: &str, name: &str) -> String {
    let o = e.run(&["search", "--json", "--limit", "100", "-p", pack]);
    o.json()["hits"]
        .as_array()
        .unwrap()
        .iter()
        .find(|h| h["name"] == name)
        .unwrap_or_else(|| panic!("no asset {name} in {}", o.stdout))["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[test]
fn show_and_related_carry_the_rig() {
    let e = Env::new();
    add_rig_pack(&e);
    let medium = id_in(&e, "kk", "Mannequin_Medium");
    let o = e.run(&["show", &medium]);
    assert_eq!(o.code, 0, "{}", o.stderr);
    let want = format!("  rig {SIG_MEDIUM} (21 joints): compatible with {SIG_LARGE} (2 assets, 1 animation; missing here: handslot.l, handslot.r)");
    assert!(
        o.stdout.lines().any(|l| l == want),
        "{}\nwant {want}",
        o.stdout
    );
    let d = e.run(&["show", &medium, "--json"]).json();
    assert_eq!(d["rig"]["signature"], SIG_MEDIUM);
    assert_eq!(d["rig"]["matches"][0]["relation"], "compatible");
    assert_eq!(
        d["rig"]["matches"][0]["missingHere"],
        json!(["handslot.l", "handslot.r"])
    );

    let o = e.run(&["related", &medium, "--mode", "rig"]);
    assert_eq!(o.code, 0, "{}", o.stderr);
    let lines: Vec<&str> = o.stdout.lines().collect();
    assert!(
        lines[0].to_lowercase().contains("rig_medium_general"),
        "{}",
        o.stdout
    );
    assert!(lines[0].ends_with("rig compatible: missing here handslot.l, handslot.r"));
    assert!(
        lines[1].to_lowercase().contains("mannequin_large"),
        "{}",
        o.stdout
    );
    assert_eq!(lines[2], "2 of 2");
    let j = e
        .run(&["related", &medium, "--mode", "rig", "--json"])
        .json();
    assert_eq!(j["related"][0]["rig"]["relation"], "compatible");
}
