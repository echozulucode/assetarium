//! WP-33 addendum (D1-D8): resumable `pack add --from`, usage errors, apply messages.
#![allow(dead_code)]

#[path = "../../asset-catalog/tests/fixtures/wp32/common.rs"]
mod common;

use std::fs;
use std::path::Path;
use std::process::Command;

use common::Env;
use serde_json::Value;

struct Out {
    code: i32,
    stdout: String,
    stderr: String,
}

fn run(env: &Env, args: &[&str]) -> Out {
    let t = env.root();
    let o = Command::new(env!("CARGO_BIN_EXE_assetarium-cli"))
        .args(args)
        .env("ASSETARIUM_CATALOG", t.join("catalog"))
        .env("ASSETARIUM_INDEX", t.join("data/index.sqlite3"))
        .env("ASSETARIUM_ROOTS", t.join("data/roots.toml"))
        .env("ASSETARIUM_TEST_SEED", "7")
        .env("ASSETARIUM_TEST_CLOCK", common::CLOCK)
        .env("XDG_DATA_HOME", t.join("xdg"))
        .env("HOME", &t)
        .env_remove("ASSETARIUM_LOG")
        .output()
        .unwrap();
    Out {
        code: o.status.code().unwrap_or(-1),
        stdout: String::from_utf8(o.stdout).unwrap(),
        stderr: String::from_utf8(o.stderr).unwrap(),
    }
}

fn s(p: &Path) -> &str {
    p.to_str().unwrap()
}

fn big_folder(env: &Env, name: &str, n: usize) -> std::path::PathBuf {
    let d = env.dir(name);
    for i in 0..n {
        let sub = d.join(format!("Set {}", i % 7));
        fs::create_dir_all(&sub).unwrap();
        let f = sub.join(format!("f{i:04}.png"));
        fs::write(&f, format!("file {i}")).unwrap();
        // Old files: a hash of a file modified within 2 s of the recording is never reused.
        let t = std::time::SystemTime::now() - std::time::Duration::from_secs(7200);
        fs::OpenOptions::new()
            .write(true)
            .open(&f)
            .unwrap()
            .set_modified(t)
            .unwrap();
    }
    d
}

#[test]
fn d3_mode_only_flags_are_usage_errors_on_pack_add_from() {
    let env = Env::new();
    let d = big_folder(&env, "src/a", 3);
    for extra in [
        ["--refs-from", s(&d)],
        ["--format", "okf"],
        ["--allow-missing-refs", ""],
    ] {
        let mut args = vec!["pack", "add", "p1", "--from", s(&d), "--version", "1"];
        args.extend(extra.iter().filter(|a| !a.is_empty()));
        let o = run(&env, &args);
        assert_eq!(o.code, 2, "{extra:?}: {}", o.stderr);
    }
}

#[test]
fn d1_d2_pack_add_from_resumes_after_a_budget() {
    let env = Env::new();
    let d = big_folder(&env, "src/b", 400);
    let args = [
        "pack",
        "add",
        "p1",
        "--from",
        s(&d),
        "--version",
        "1",
        "--budget-secs",
        "0",
        "--json",
    ];
    let mut runs = 0;
    loop {
        runs += 1;
        assert!(runs < 50, "no progress");
        let o = run(&env, &args);
        if o.code == 0 {
            let v: Value = serde_json::from_str(&o.stdout).unwrap();
            assert_eq!(v["files"], 400);
            break;
        }
        assert_eq!(o.code, 6, "{} {}", o.stdout, o.stderr);
        let p: Value = serde_json::from_str(&o.stdout).unwrap();
        assert_eq!(p["complete"], false);
        assert!(["walk", "hash"].contains(&p["stage"].as_str().unwrap()));
        assert!(
            !env.catalog().join("packs/p1/assets.ndjson").exists(),
            "nothing committed while incomplete"
        );
        assert!(
            o.stderr.is_empty() || !o.stderr.contains("progress"),
            "json mode is quiet"
        );
    }
    assert!(
        runs > 1,
        "a zero budget cannot finish a 400-file folder in one run"
    );
    assert!(env.catalog().join("packs/p1/assets.ndjson").exists());
}

#[test]
fn d6_apply_of_an_unchanged_regroup_is_a_no_op() {
    let env = Env::new();
    env.add_fixture(7);
    let st = run(&env, &["pack", "regroup", common::PACK, "--json"]);
    assert_eq!(st.code, 0, "{}", st.stderr);
    let dir = env
        .root()
        .join("data/staging")
        .join(common::PACK)
        .join("1.0.0");
    let ledger = fs::read(env.pack_dir(common::PACK).join("assets.ndjson")).unwrap();
    let ap = run(
        &env,
        &[
            "pack",
            "regroup",
            common::PACK,
            "--apply",
            s(&dir.join("report.json")),
        ],
    );
    assert_eq!(ap.code, 0, "{}", ap.stderr);
    assert!(ap.stdout.contains("nothing to apply"), "{}", ap.stdout);
    assert_eq!(
        fs::read(env.pack_dir(common::PACK).join("assets.ndjson")).unwrap(),
        ledger
    );
}

#[test]
fn d8_text_hint_names_the_accept_tombstones_slugs() {
    // A report with a blocking gate: ten models in Alpha, three removed (30%).
    let env = Env::new();
    let v1 = env.add_fixture(7);
    let v2 = env.dir("src/v2");
    common::copy_tree(&v1, &v2);
    for i in 0..3 {
        for ext in ["gltf", "bin"] {
            fs::remove_file(v2.join(format!("Alpha Pack 1.0/gltf/alpha_0{i}.{ext}"))).unwrap();
        }
    }
    let o = run(
        &env,
        &[
            "pack",
            "update",
            common::PACK,
            "--from",
            s(&v2),
            "--version",
            "2",
        ],
    );
    assert_eq!(o.code, 0, "{}", o.stderr);
    let hint = o
        .stdout
        .lines()
        .find(|l| l.starts_with("apply with:"))
        .unwrap();
    assert!(hint.contains("--accept-tombstones "), "{hint}");
}
