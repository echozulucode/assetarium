//! WP-78 (contract v5 §19.27): `pack remove` (report, `--yes`, nothing deleted), `pack restore`,
//! `pack edit` (`--own`), `pack add` without `--version`, and `pack license --detect-all`, through
//! the binary on synthetic files (never the asset folders).

#[path = "fixtures/wp21/env.rs"]
mod env;

use std::fs;
use std::path::PathBuf;

use env::*;

const CC0: &str = "\tLicense: (Creative Commons Zero, CC0)\n\thttp://creativecommons.org/publicdomain/zero/1.0/\n";

fn src(e: &Env, name: &str, licence: bool) -> PathBuf {
    let s = e.root.join("src").join(name);
    fs::create_dir_all(s.join("Models")).unwrap();
    fs::write(
        s.join("Models/a.obj"),
        "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n",
    )
    .unwrap();
    if licence {
        fs::create_dir_all(s.join("Kit")).unwrap();
        fs::write(s.join("Kit/License.txt"), CC0).unwrap();
    }
    s
}

#[test]
fn remove_restore_edit_and_a_pack_without_a_version() {
    let e = Env::new();
    let a = src(&e, "aa", false);
    // No --version: a release with no version (§19.27.4).
    let o = e.run(&[
        "pack",
        "add",
        "aa",
        "--from",
        a.to_str().unwrap(),
        "--no-license-detect",
    ]);
    assert_eq!(o.code, 0, "{} {}", o.stdout, o.stderr);
    assert!(
        o.stdout.contains("release no version · added "),
        "{}",
        o.stdout
    );
    let packs = e.run(&["packs", "--json"]).json();
    let release = packs["packs"][0]["release"].as_str().unwrap().to_owned();
    assert!(
        release.starts_with("0+") && release.len() == 10,
        "{release}"
    );
    // A typed version of the reserved form is refused.
    let o = e.run(&[
        "pack",
        "add",
        "bb",
        "--from",
        a.to_str().unwrap(),
        "--version",
        "0+20261221",
    ]);
    assert_eq!(o.code, 2, "{}", o.stderr);

    // Remove without --yes: the report only.
    let before = fs::read_dir(e.catalog().join("packs/aa")).unwrap().count();
    let o = e.run(&["pack", "remove", "aa"]);
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert!(
        o.stdout.contains("nothing changed") && o.stdout.contains("no file is deleted"),
        "{}",
        o.stdout
    );
    assert_eq!(
        e.run(&["packs", "--json"]).json()["packs"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    // --yes: hidden, nothing deleted.
    let o = e.run(&["pack", "remove", "aa", "--yes", "--json"]);
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert_eq!(o.json()["removed"], true);
    assert!(e.run(&["packs", "--json"]).json()["packs"]
        .as_array()
        .unwrap()
        .is_empty());
    assert_eq!(
        fs::read_dir(e.catalog().join("packs/aa")).unwrap().count(),
        before
    );
    assert!(a.join("Models/a.obj").is_file());
    // Adding the slug again is refused and points to restore.
    let o = e.run(&["pack", "add", "aa", "--from", a.to_str().unwrap()]);
    assert_ne!(o.code, 0);
    assert!(o.stderr.contains("pack restore aa"), "{}", o.stderr);
    // Restore with its folder.
    let o = e.run(&["pack", "restore", "aa", "--root", a.to_str().unwrap()]);
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert!(o.stdout.starts_with("restored aa at "), "{}", o.stdout);
    let p = &e.run(&["packs", "--json"]).json()["packs"][0];
    assert_eq!(p["pack"], "aa");
    assert_eq!(p["available"], true);

    // Edit: own pack, title.
    let o = e.run(&["pack", "edit", "aa", "--own", "--title", "My Props"]);
    assert_eq!(o.code, 0, "{}", o.stderr);
    let p = &e.run(&["packs", "--json"]).json()["packs"][0];
    assert_eq!(p["title"], "My Props");
    assert_eq!(p["own"], true);
    let o = e.run(&["packs"]);
    assert!(o.stdout.contains("license own pack"), "{}", o.stdout);
    // Unknown pack: 3.
    assert_eq!(e.run(&["pack", "remove", "nosuch", "--yes"]).code, 3);
}

#[test]
fn detect_all_reports_then_records_clear_licences() {
    let e = Env::new();
    let k = src(&e, "kenney", true);
    let b = src(&e, "bare", false);
    for (p, s) in [("kenney", &k), ("bare", &b)] {
        let o = e.run(&[
            "pack",
            "add",
            p,
            "--from",
            s.to_str().unwrap(),
            "--version",
            "1.0",
            "--no-license-detect",
        ]);
        assert_eq!(o.code, 0, "{}", o.stderr);
    }
    let o = e.run(&["pack", "license", "--detect-all"]);
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert!(
        o.stdout
            .contains("kenney: would record CC0-1.0 (detected from Kit/License.txt)"),
        "{}",
        o.stdout
    );
    assert!(
        o.stdout.contains("bare: no licence file found"),
        "{}",
        o.stdout
    );
    assert!(e
        .run(&["pack", "license", "kenney", "--json"])
        .json()
        .get("current")
        .is_none());
    let o = e.run(&["pack", "license", "--detect-all", "--yes", "--json"]);
    assert_eq!(o.code, 0, "{}", o.stderr);
    let out = o.json();
    assert_eq!(out[1]["pack"], "kenney");
    assert_eq!(out[1]["status"], "recorded");
    let r = e.run(&["pack", "license", "kenney", "--json"]).json();
    assert_eq!(r["current"]["id"], "CC0-1.0");
    assert!(r["current"]["detected"].is_string());
    let o = e.run(&["packs"]);
    assert!(
        o.stdout.contains("license CC0-1.0 (detected)"),
        "{}",
        o.stdout
    );
}
