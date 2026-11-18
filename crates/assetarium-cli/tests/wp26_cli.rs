//! WP-26: CLI behaviour for the Phase 2 follow-ups: removals on a moved import, the git-backed
//! `sync --check`, the long-path warning on stderr in text mode, control-file destinations.

#[path = "fixtures/wp21/env.rs"]
mod env;

use std::fs;
use std::path::PathBuf;
use std::process::Command;

use env::*;

const BANNER: &str = "fixture/dungeon/banner";

fn have_git() -> bool {
    Command::new("git")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
}

fn project(e: &Env, repo: bool) -> PathBuf {
    let p = e.root.join("proj");
    fs::create_dir_all(&p).unwrap();
    assert_eq!(e.run(&["init", "--project", p.to_str().unwrap()]).code, 0);
    if repo {
        assert!(Command::new("git")
            .args(["init", "-q"])
            .arg(&p)
            .status()
            .unwrap()
            .success());
    }
    p
}

#[test]
fn moving_an_import_reports_removed_and_no_longer_says_run_sync() {
    let e = Env::new();
    e.build(false);
    let p = project(&e, false);
    let ps = p.to_str().unwrap();
    assert_eq!(
        e.run(&["import", BANNER, "--dest", "assets/old", "--project", ps])
            .code,
        0
    );
    let o = e.run(&["import", BANNER, "--dest", "assets/new", "--project", ps]);
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert!(
        o.stdout.contains("removed  assets/old/banner.gltf"),
        "{}",
        o.stdout
    );
    assert!(!o.stdout.contains("run `sync`"), "{}", o.stdout);
    assert!(!p.join("assets/old").exists());
    // JSON: removed[] carries the deletions.
    let o = e.run(&[
        "import",
        BANNER,
        "--dest",
        "assets/third",
        "--project",
        ps,
        "--json",
    ]);
    let v = o.json();
    assert!(v["removed"]
        .as_array()
        .unwrap()
        .iter()
        .any(|d| d == "assets/new/banner.gltf"));
}

#[test]
fn check_reports_git_fields_and_exit_4_for_a_negation_or_a_tracked_file() {
    if !have_git() {
        return;
    }
    let e = Env::new();
    e.build(false);
    let p = project(&e, true);
    let ps = p.to_str().unwrap();
    assert_eq!(
        e.run(&["import", BANNER, "--dest", "assets/props", "--project", ps])
            .code,
        0
    );
    let ok = e.run(&["sync", "--check", "--json", "--project", ps]);
    assert_eq!(ok.code, 0, "{}", ok.stdout);
    let v = ok.json();
    assert_eq!(v["git"], "checked");
    assert_eq!(v["notIgnored"], serde_json::json!([]));
    assert_eq!(v["tracked"], serde_json::json!([]));

    let gi = fs::read_to_string(p.join(".gitignore")).unwrap();
    fs::write(
        p.join(".gitignore"),
        format!("{gi}!/assets/props/banner.gltf\n"),
    )
    .unwrap();
    let bad = e.run(&["sync", "--check", "--json", "--project", ps]);
    assert_eq!(bad.code, 4);
    assert_eq!(
        bad.json()["notIgnored"],
        serde_json::json!(["assets/props/banner.gltf"])
    );
    let text = e.run(&["sync", "--check", "--project", ps]);
    assert_eq!(text.code, 4);
    assert!(
        text.stdout
            .contains("not ignored  assets/props/banner.gltf"),
        "{}",
        text.stdout
    );

    fs::write(p.join(".gitignore"), gi).unwrap();
    assert!(Command::new("git")
        .arg("-C")
        .arg(&p)
        .args(["add", "-f", "assets/props/banner.bin"])
        .status()
        .unwrap()
        .success());
    let t = e.run(&["sync", "--check", "--json", "--project", ps]);
    assert_eq!(t.code, 4);
    assert_eq!(
        t.json()["tracked"],
        serde_json::json!(["assets/props/banner.bin"])
    );
}

#[test]
fn check_without_a_repository_says_so_and_keeps_the_text_check() {
    let e = Env::new();
    e.build(false);
    let p = project(&e, false);
    let ps = p.to_str().unwrap();
    assert_eq!(e.run(&["import", BANNER, "--project", ps]).code, 0);
    let v = e
        .run(&["sync", "--check", "--json", "--project", ps])
        .json();
    assert_eq!(v["ok"], true);
    assert_eq!(
        v["git"],
        if have_git() {
            "not_a_repository"
        } else {
            "unavailable"
        }
    );
    fs::write(p.join(".gitignore"), "").unwrap();
    let o = e.run(&["sync", "--check", "--json", "--project", ps]);
    assert_eq!(o.code, 4);
}

#[test]
fn long_path_warning_reaches_stderr_in_text_mode_for_import_and_sync() {
    let e = Env::new();
    e.build(false);
    let p = project(&e, false);
    let ps = p.to_str().unwrap();
    let dest = vec!["d".repeat(30); 7].join("/");
    let o = e.run(&["import", BANNER, "--dest", &dest, "--project", ps]);
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert!(o.stderr.contains("over 200 characters"), "{}", o.stderr);
    assert!(!o.stdout.contains("over 200 characters"));
    // sync warns again (lock current, files already there).
    let s = e.run(&["sync", "--project", ps]);
    assert_eq!(s.code, 0, "{}", s.stderr);
    assert!(s.stderr.contains("over 200 characters"), "{}", s.stderr);
    // JSON mode: in the document, not on stderr.
    let j = e.run(&["sync", "--json", "--project", ps]);
    assert!(j.json()["warnings"].to_string().contains("over 200"));
    assert!(!j.stderr.contains("over 200"));
}

#[test]
fn a_dest_named_like_a_control_file_is_refused() {
    let e = Env::new();
    e.build(false);
    let p = project(&e, false);
    let o = e.run(&[
        "import",
        BANNER,
        "--dest",
        "assets/.gitattributes",
        "--project",
        p.to_str().unwrap(),
    ]);
    assert_eq!(o.code, 5, "{}", o.stderr);
    assert!(o.stderr.contains("control file"), "{}", o.stderr);
    assert!(!p.join("assets").exists());
}
