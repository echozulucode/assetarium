//! WP-32: exit codes and JSON shapes of `pack update`, `pack add --from-manifest`, `pack regroup`,
//! `pack diff` and `projects`. The catalog is built in process with the shared WP-32 fixtures;
//! the binary runs against the same catalog, index and roots.
#![allow(dead_code)]

#[path = "../../asset-catalog/tests/fixtures/wp32/common.rs"]
mod common;

use std::fs;
use std::path::Path;
use std::process::Command;

use asset_catalog::update::stage::{STAGED_MANIFEST, STAGED_REPORT};
use common::Env;
use serde_json::Value;

struct Out {
    code: i32,
    stdout: String,
    stderr: String,
}

impl Out {
    fn json(&self) -> Value {
        serde_json::from_str(&self.stdout).unwrap_or_else(|e| {
            panic!(
                "stdout is not JSON ({e}): {:?} / {:?}",
                self.stdout, self.stderr
            )
        })
    }
}

fn run(env: &Env, args: &[&str]) -> Out {
    let t = env.root();
    let mut c = Command::new(env!("CARGO_BIN_EXE_assetarium-cli"));
    c.args(args)
        .env("ASSETARIUM_CATALOG", t.join("catalog"))
        .env("ASSETARIUM_INDEX", t.join("data/index.sqlite3"))
        .env("ASSETARIUM_ROOTS", t.join("data/roots.toml"))
        .env("ASSETARIUM_TEST_SEED", "7")
        .env("ASSETARIUM_TEST_CLOCK", common::CLOCK)
        .env("XDG_DATA_HOME", t.join("xdg"))
        .env("HOME", &t)
        .env_remove("ASSETARIUM_LOG");
    let o = c.output().unwrap();
    Out {
        code: o.status.code().unwrap_or(-1),
        stdout: String::from_utf8(o.stdout).unwrap(),
        stderr: String::from_utf8(o.stderr).unwrap(),
    }
}

fn s(p: &Path) -> &str {
    p.to_str().unwrap()
}

fn second_release(env: &Env, v1: &Path) -> std::path::PathBuf {
    let v2 = env.dir("src/v2");
    common::copy_tree(v1, &v2);
    fs::write(v2.join("License.txt"), "edited license\n").unwrap();
    v2
}

#[test]
fn pack_update_json_and_exit_codes() {
    let env = Env::new();
    let v1 = env.add_fixture(7);
    let v2 = second_release(&env, &v1);

    // A spent budget stops after the walk: exit 6, progress on stdout, nothing staged to apply.
    let o = run(
        &env,
        &[
            "pack",
            "update",
            "fixture",
            "--from",
            s(&v2),
            "--version",
            "2.0.0",
            "--budget-secs",
            "0",
            "--json",
        ],
    );
    assert_eq!(o.code, 6, "{}", o.stderr);
    let j = o.json();
    assert_eq!(j["complete"], false);
    assert!(
        j["total"].as_u64().unwrap() > 0 && j["stage"].is_string(),
        "{j}"
    );
    assert!(!asset_catalog::update::stage::staging_dir(
        &env.cfg,
        &"fixture".parse().unwrap(),
        &"2.0.0".parse().unwrap()
    )
    .join(STAGED_REPORT)
    .exists());

    // Unknown pack: 3. Bad folder: usage or not found, never a panic.
    let o = run(
        &env,
        &[
            "pack",
            "update",
            "nope",
            "--from",
            s(&v2),
            "--version",
            "2.0.0",
        ],
    );
    assert_eq!(o.code, 3, "{}", o.stderr);
    // Flag combinations clap refuses: usage, exit 2.
    for args in [
        vec!["pack", "update", "fixture"],
        // WP-78 (§19.27.4): `--from` without --version is a release with no version, but a listing
        // names a real release and still needs one.
        vec!["pack", "update", "fixture", "--from-manifest", "x.ndjson"],
        vec![
            "pack",
            "update",
            "fixture",
            "--from",
            s(&v2),
            "--from-manifest",
            "x.ndjson",
            "--version",
            "2",
        ],
        vec![
            "pack",
            "update",
            "fixture",
            "--apply",
            "r.json",
            "--version",
            "2",
        ],
        vec![
            "pack",
            "update",
            "fixture",
            "--from",
            s(&v2),
            "--version",
            "2",
            "--accept-tombstones",
            "a",
        ],
        vec![
            "pack",
            "update",
            "fixture",
            "--from",
            s(&v2),
            "--version",
            "2",
            "--format",
            "okf",
        ],
        vec![
            "pack",
            "update",
            "fixture",
            "--from",
            s(&v2),
            "--version",
            "2",
            "--relink",
        ],
    ] {
        let o = run(&env, &args);
        assert_eq!(o.code, 2, "{args:?}: {}", o.stderr);
    }
    // A malformed slug is usage as well.
    let o = run(
        &env,
        &[
            "pack",
            "update",
            "fixture",
            "--apply",
            "r.json",
            "--accept-tombstones",
            "Not A Slug",
        ],
    );
    assert_eq!(o.code, 2, "{}", o.stderr);

    // A missing report is NotFound or usage, a stale report is refused (5).
    let staged = env.fake_stage("2.0.0", &v2, |_| {});
    let report = staged.dir.join(STAGED_REPORT);
    let mut m = fs::read(staged.dir.join(STAGED_MANIFEST)).unwrap();
    m.push(b'\n');
    fs::write(staged.dir.join(STAGED_MANIFEST), m).unwrap();
    let o = run(
        &env,
        &["pack", "update", "fixture", "--apply", s(&report), "--json"],
    );
    assert_eq!(o.code, 5, "{} / {}", o.stdout, o.stderr);
    assert!(
        o.stderr.contains("manifest"),
        "the first differing input is named: {}",
        o.stderr
    );

    // A fresh staged report applies (0) and the second apply is stale (5).
    let staged = env.fake_stage("2.0.0", &v2, |_| {});
    let report = staged.dir.join(STAGED_REPORT);
    let o = run(
        &env,
        &["pack", "update", "fixture", "--apply", s(&report), "--json"],
    );
    assert_eq!(o.code, 0, "{} / {}", o.stdout, o.stderr);
    let j = o.json();
    assert_eq!(j["release"], "2.0.0");
    assert_eq!(j["seq"], 2);
    let o = run(&env, &["pack", "update", "fixture", "--apply", s(&report)]);
    assert_eq!(o.code, 5, "{}", o.stderr);
    assert!(o.stderr.contains("prev_ledger"), "{}", o.stderr);
}

#[test]
fn pack_update_stages_with_exit_zero() {
    let env = Env::new();
    let v1 = env.add_fixture(7);
    let v2 = second_release(&env, &v1);
    let o = run(
        &env,
        &[
            "pack",
            "update",
            "fixture",
            "--from",
            s(&v2),
            "--version",
            "2.0.0",
            "--json",
        ],
    );
    assert_eq!(o.code, 0, "{}", o.stderr);
    let j = o.json();
    assert_eq!(j["report"], 1);
    assert_eq!(j["files"]["changed"], 1);
    assert_eq!(j["kind"], "update");
    let o = run(&env, &["pack", "regroup", "fixture", "--json"]);
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert_eq!(o.json()["kind"], "regroup");
}

#[test]
fn pack_add_from_manifest_usage() {
    let env = Env::new();
    let v1 = env.dir("src/v1");
    common::write_fixture(&v1);
    let listing = env.root().join("v1.hashlist.ndjson");
    fs::write(&listing, common::listing_text(&v1, "hashlist", false)).unwrap();
    // --from and --from-manifest are alternatives.
    let o = run(
        &env,
        &[
            "pack",
            "add",
            "fixture",
            "--from",
            s(&v1),
            "--from-manifest",
            s(&listing),
            "--version",
            "1.0.0",
        ],
    );
    assert_eq!(o.code, 2, "{}", o.stderr);
    // A malformed listing is refused (data error, exit 1) with the line number.
    let bad = env.root().join("bad.ndjson");
    fs::write(&bad, "not json\n").unwrap();
    let o = run(
        &env,
        &[
            "pack",
            "add",
            "fixture",
            "--from-manifest",
            s(&bad),
            "--format",
            "hashlist",
            "--version",
            "1.0.0",
            "--refs-from",
            s(&v1),
        ],
    );
    assert_eq!(o.code, 1, "{}", o.stderr);
    assert!(o.stderr.contains(":1:"), "{}", o.stderr);
}

#[test]
fn pack_add_from_manifest_adds_without_a_root() {
    let env = Env::new();
    let v1 = env.dir("src/v1");
    common::write_fixture(&v1);
    let listing = env.root().join("v1.hashlist.ndjson");
    fs::write(&listing, common::listing_text(&v1, "hashlist", false)).unwrap();
    let o = run(
        &env,
        &[
            "pack",
            "add",
            "fixture",
            "--from-manifest",
            s(&listing),
            "--format",
            "hashlist",
            "--refs-from",
            s(&v1),
            "--version",
            "1.0.0",
            "--sha256",
            "--ignore",
            "*.url",
            "--json",
        ],
    );
    assert_eq!(o.code, 0, "{}", o.stderr);
    let roots = env.root().join("data/roots.toml");
    assert!(
        !roots.exists() || !fs::read_to_string(roots).unwrap().contains("fixture"),
        "no root is recorded"
    );
    let o = run(&env, &["packs", "--json"]);
    assert_eq!(o.code, 0, "{}", o.stderr);
    let j = o.json();
    let p = &j["packs"][0];
    assert_eq!(p["pack"], "fixture");
    assert_eq!(p["release"], "1.0.0");
    assert_eq!(p["available"], false, "no folder on this machine");
}

#[test]
fn projects_cli() {
    let env = Env::new();
    env.add_fixture(7);
    let p = env.dir("proj/game");
    common::write_project(&p, "fixture", "1.0.0", &[]);

    let o = run(&env, &["projects", "list", "--json"]);
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert_eq!(o.json()["projects"].as_array().unwrap().len(), 0);

    let o = run(&env, &["projects", "add", s(&p), "--json"]);
    assert_eq!(o.code, 0, "{}", o.stderr);
    let j = o.json();
    let e = &j["projects"][0];
    assert!(e["path"].as_str().unwrap().ends_with("game"));
    assert_eq!(e["exists"], true);
    assert_eq!(e["locked"], 0);

    let o = run(&env, &["projects", "list"]);
    assert!(
        o.stdout.contains("game") && o.stdout.contains("0 locked"),
        "{}",
        o.stdout
    );

    // No assets.toml: usage (2).
    let plain = env.dir("proj/plain");
    let o = run(&env, &["projects", "add", s(&plain)]);
    assert_eq!(o.code, 2, "{}", o.stderr);

    let o = run(&env, &["projects", "remove", s(&p), "--json"]);
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert_eq!(o.json()["projects"].as_array().unwrap().len(), 0);
    let o = run(&env, &["projects", "remove", s(&p)]);
    assert_eq!(o.code, 3, "{}", o.stderr);
}

#[test]
fn pack_diff_exit_codes_and_json() {
    let env = Env::new();
    let v1 = env.add_fixture(7);
    let v2 = second_release(&env, &v1);
    let staged = env.fake_stage("2.0.0", &v2, |_| {});
    let o = run(
        &env,
        &[
            "pack",
            "update",
            "fixture",
            "--apply",
            s(&staged.dir.join(STAGED_REPORT)),
        ],
    );
    assert_eq!(o.code, 0, "{}", o.stderr);
    let o = run(
        &env,
        &["pack", "diff", "fixture", "1.0.0", "2.0.0", "--json"],
    );
    assert_eq!(o.code, 0, "{}", o.stderr);
    let j = o.json();
    assert_eq!(j["files"]["changed"], 1);
    let o = run(&env, &["pack", "diff", "fixture", "1.0.0", "9.9.9"]);
    assert_eq!(o.code, 3, "{}", o.stderr);
    let o = run(
        &env,
        &[
            "pack", "diff", "fixture", "1.0.0", "2.0.0", "--assets", "--json",
        ],
    );
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert_eq!(
        o.json()["assets"]["carried"].as_u64().unwrap()
            + o.json()["assets"]["changed"].as_u64().unwrap()
            + o.json()["assets"]["new"].as_u64().unwrap(),
        env.ledger("fixture").ledger.header.active as u64
    );
}
