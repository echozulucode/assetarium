//! WP-34: "nothing to apply" once, a missing catalog folder is an error, `--no-cache` exists.
#![allow(dead_code)]

#[path = "../../asset-catalog/tests/fixtures/wp32/common.rs"]
mod common;

use std::path::Path;
use std::process::Command;

use common::Env;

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

#[test]
fn nothing_to_apply_is_printed_once_in_text_mode() {
    let env = Env::new();
    env.add_fixture(7);
    let st = run(&env, &["pack", "regroup", common::PACK, "--json"]);
    assert_eq!(st.code, 0, "{}", st.stderr);
    let dir = env
        .root()
        .join("data/staging")
        .join(common::PACK)
        .join("1.0.0");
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
    let all = format!("{}{}", ap.stdout, ap.stderr);
    assert_eq!(all.matches("nothing to apply").count(), 1, "{all}");
}

#[test]
fn a_missing_catalog_folder_is_an_error_naming_the_path() {
    let env = Env::new();
    let o = run(&env, &["packs"]);
    assert_eq!(o.code, 1, "{}{}", o.stdout, o.stderr);
    assert!(o.stderr.contains("catalog"), "{}", o.stderr);
    assert!(
        o.stderr.contains(s(&env.root().join("catalog"))),
        "{}",
        o.stderr
    );
    assert!(
        !env.root().join("catalog").exists(),
        "a read command creates nothing"
    );
}

#[test]
fn pack_add_from_still_creates_the_catalog_and_takes_no_cache() {
    let env = Env::new();
    let src = env.dir("src/v1");
    common::write_fixture(&src);
    let o = run(
        &env,
        &[
            "pack",
            "add",
            "p1",
            "--from",
            s(&src),
            "--version",
            "1.0.0",
            "--no-cache",
        ],
    );
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert!(env.root().join("catalog/packs/p1").exists());
    let h = run(&env, &["pack", "update", "--help"]);
    assert!(
        h.stdout.contains("--no-cache") && h.stdout.contains("mtime"),
        "{}",
        h.stdout
    );
}
