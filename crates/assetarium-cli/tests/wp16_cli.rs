//! WP-16: golden JSON and exit codes for the Phase 1 commands, run as the real binary against a
//! fixture pack built in a tempdir. IDs and timestamps are reproducible through the test-only
//! `ASSETARIUM_TEST_SEED` and `ASSETARIUM_TEST_CLOCK`. Tempdir paths and cursor epochs are
//! normalized before comparing with `tests/fixtures/wp16/golden/*.json`; set `WP16_BLESS=1` to
//! rewrite the golden files after an intended change (and review the diff).

#[path = "../../asset-catalog/tests/fixtures/wp16/pack.rs"]
mod pack;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

struct Env {
    _tmp: tempfile::TempDir,
    root: PathBuf,
}

struct Out {
    code: i32,
    stdout: String,
    stderr: String,
}

impl Out {
    fn json(&self) -> Value {
        assert_eq!(
            self.stdout.trim_end_matches('\n').lines().count(),
            1,
            "stdout must be exactly one JSON document, got {:?} (stderr {:?})",
            self.stdout,
            self.stderr
        );
        serde_json::from_str(&self.stdout)
            .unwrap_or_else(|e| panic!("stdout is not JSON ({e}): {:?}", self.stdout))
    }
}

impl Env {
    fn new() -> Env {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        fs::create_dir_all(root.join("data")).unwrap();
        Env { _tmp: tmp, root }
    }
    fn src(&self) -> PathBuf {
        self.root.join("src/fixture")
    }
    fn catalog(&self) -> PathBuf {
        self.root.join("catalog")
    }
    fn write_pack(&self) -> PathBuf {
        let s = self.src();
        pack::write_pack(&s);
        s
    }

    fn cmd(&self, args: &[&str], seed: &str) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_assetarium-cli"));
        c.args(args)
            .env("ASSETARIUM_CATALOG", self.catalog())
            .env("ASSETARIUM_INDEX", self.root.join("data/index.sqlite3"))
            .env("ASSETARIUM_ROOTS", self.root.join("data/roots.toml"))
            .env("ASSETARIUM_TEST_SEED", seed)
            .env("ASSETARIUM_TEST_CLOCK", "2026-01-01T00:00:00Z")
            .env("XDG_DATA_HOME", self.root.join("xdg"))
            .env("HOME", &self.root)
            .env_remove("ASSETARIUM_LOG");
        c
    }
    fn run_seed(&self, args: &[&str], seed: &str) -> Out {
        let o = self.cmd(args, seed).output().unwrap();
        Out {
            code: o.status.code().unwrap_or(-1),
            stdout: String::from_utf8(o.stdout).unwrap(),
            stderr: String::from_utf8(o.stderr).unwrap(),
        }
    }
    fn run(&self, args: &[&str]) -> Out {
        self.run_seed(args, "1")
    }
    fn add_fixture(&self) -> Out {
        let src = self.write_pack();
        self.run(&[
            "pack",
            "add",
            "fixture",
            "--from",
            src.to_str().unwrap(),
            "--version",
            "1.0.0",
            "--title",
            "Fixture Pack",
            "--publisher",
            "Test Publisher",
            "--license",
            "CC0-1.0",
            "--json",
        ])
    }
}

// ------------------------------------------------------------------ golden helpers

#[cfg(windows)]
#[test]
fn fixture_children_refuse_missing_or_unrelated_data_roots() {
    let env = Env::new();
    let other = tempfile::tempdir().unwrap();
    for root in [None, Some(other.path())] {
        let mut child = env.cmd(&["doctor", "--json"], "1");
        if let Some(dir) = root {
            child.env("XDG_DATA_HOME", dir);
        } else {
            child.env_remove("XDG_DATA_HOME");
        }
        let out = child.output().unwrap();
        assert!(!out.status.success());
        let error = String::from_utf8_lossy(&out.stderr);
        assert!(
            error.contains("missing private test data folder"),
            "{error}"
        );
    }
    assert_eq!(fs::read_dir(other.path()).unwrap().count(), 0);
}

fn is_epoch_cursor(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() > 10 && b[0] == b'g' && b[9] == b'.' && b[1..9].iter().all(u8::is_ascii_hexdigit)
}

fn normalize(v: &mut Value, tmp: &str) {
    match v {
        Value::String(s) => {
            // Display paths omit the canonical Windows verbatim prefix.
            let display = asset_core::paths::display_path(Path::new(tmp));
            if s.contains(tmp) || s.contains(&display) {
                *s = s.replace(tmp, "<TMP>").replace(&display, "<TMP>");
                if s.starts_with("<TMP>") {
                    *s = s.replace('\\', "/");
                }
            }
            if is_epoch_cursor(s) {
                s.replace_range(1..9, "<epoch>");
            }
        }
        Value::Array(a) => a.iter_mut().for_each(|x| normalize(x, tmp)),
        Value::Object(o) => o.values_mut().for_each(|x| normalize(x, tmp)),
        _ => {}
    }
}

fn golden_path(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/wp16/golden")
        .join(format!("{name}.json"))
}

fn check_golden(env: &Env, name: &str, mut got: Value) {
    normalize(&mut got, env.root.to_str().unwrap());
    let path = golden_path(name);
    if std::env::var_os("WP16_BLESS").is_some() {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, serde_json::to_string_pretty(&got).unwrap() + "\n").unwrap();
        return;
    }
    let want: Value = serde_json::from_str(
        &fs::read_to_string(&path).unwrap_or_else(|_| panic!("missing golden {}", path.display())),
    )
    .unwrap();
    assert_eq!(
        got,
        want,
        "golden {name} differs; got:\n{}",
        serde_json::to_string_pretty(&got).unwrap()
    );
}

fn ok_golden(env: &Env, name: &str, out: &Out, code: i32) {
    assert_eq!(out.code, code, "{name}: stderr {:?}", out.stderr);
    check_golden(env, name, out.json());
}

// ------------------------------------------------------------------ the goldens

#[test]
fn golden_phase1_commands() {
    let env = Env::new();
    ok_golden(&env, "pack_add", &env.add_fixture(), 0);
    ok_golden(&env, "packs", &env.run(&["packs", "--json"]), 0);
    ok_golden(&env, "scan", &env.run(&["scan", "--json"]), 0);
    ok_golden(&env, "doctor_clean", &env.run(&["doctor", "--json"]), 0);

    // search: asset level, files level, a paged search (kept for the stale-cursor check below).
    ok_golden(
        &env,
        "search_assets",
        &env.run(&["search", "banner", "--json"]),
        0,
    );
    ok_golden(
        &env,
        "search_files",
        &env.run(&["search", "png", "--files", "--json"]),
        0,
    );
    let page1 = env.run(&["search", "--limit", "2", "--json"]);
    ok_golden(&env, "search_page1", &page1, 0);
    let cursor = page1.json()["nextCursor"].as_str().unwrap().to_owned();
    let page2 = env.run(&["search", "--limit", "2", "--cursor", &cursor, "--json"]);
    ok_golden(&env, "search_page2", &page2, 0);
    let filtered = env.run(&["search", "-k", "animation", "-f", "gltf", "--json"]);
    ok_golden(&env, "search_filtered", &filtered, 0);

    // show and resolve, by handle and by ID.
    let show = env.run(&["show", "fixture/dungeon/banner", "--json"]);
    ok_golden(&env, "show", &show, 0);
    let id = show.json()["id"].as_str().unwrap().to_owned();
    assert_eq!(
        env.run(&["show", &id, "--json"]).json(),
        show.json(),
        "by ID or by handle, the same asset"
    );
    ok_golden(
        &env,
        "resolve",
        &env.run(&["resolve", "fixture/dungeon/banner", "--verify", "--json"]),
        0,
    );
    ok_golden(
        &env,
        "resolve_obj",
        &env.run(&["resolve", &id, "--format", "obj", "--json"]),
        0,
    );

    // A missing file is exists:false; with --verify the exit code is 4.
    fs::remove_file(env.src().join("Dungeon/gltf/banner.bin")).unwrap();
    ok_golden(
        &env,
        "resolve_missing",
        &env.run(&["resolve", "fixture/dungeon/banner", "--json"]),
        0,
    );
    ok_golden(
        &env,
        "resolve_missing_verify",
        &env.run(&["resolve", "fixture/dungeon/banner", "--verify", "--json"]),
        4,
    );
    ok_golden(&env, "scan_drift", &env.run(&["scan", "--json"]), 4);
    fs::write(env.src().join("Dungeon/gltf/banner.bin"), "BIN0").unwrap();

    // pack locate: a good copy (exit 0), then a tampered one (exit 5, nothing on stdout).
    let good = env.root.join("machine2/fixture");
    pack::write_pack(&good);
    ok_golden(
        &env,
        "pack_locate",
        &env.run(&[
            "pack",
            "locate",
            "fixture",
            good.to_str().unwrap(),
            "--json",
        ]),
        0,
    );
    let bad = env.root.join("machine3/fixture");
    pack::write_pack(&bad);
    fs::write(
        bad.join("Dungeon/obj/banner.mtl"),
        "newmtl banner\nmap_Kd banner_tex.pnX\n",
    )
    .unwrap();
    let denied = env.run(&["pack", "locate", "fixture", bad.to_str().unwrap(), "--json"]);
    assert_eq!(denied.code, 5, "{}", denied.stderr);
    assert!(denied.stdout.is_empty(), "{:?}", denied.stdout);
    assert!(denied.stderr.contains("do not match"), "{}", denied.stderr);
    // The root is still the good copy.
    let roots = fs::read_to_string(env.root.join("data/roots.toml")).unwrap();
    assert!(roots.contains("machine2"), "{roots}");

    // A stale cursor: the catalog changes, the old cursor is refused (exit 5, stderr only).
    let other = env.root.join("src/props");
    pack::write_second_pack(&other);
    let added = env.run_seed(
        &[
            "pack",
            "add",
            "props",
            "--from",
            other.to_str().unwrap(),
            "--version",
            "2.0",
            "--json",
        ],
        "2",
    );
    assert_eq!(added.code, 0, "{}", added.stderr);
    let stale = env.run(&["search", "--limit", "2", "--cursor", &cursor, "--json"]);
    assert_eq!(stale.code, 5, "{}", stale.stderr);
    assert!(stale.stdout.is_empty());
    assert!(stale.stderr.contains("results changed"), "{}", stale.stderr);
}

#[test]
fn golden_old_handle_redirect() {
    let env = Env::new();
    assert_eq!(env.add_fixture().code, 0);
    // No second release exists yet (`pack update` is Phase 3), so build the state by hand: the
    // ledger names the banner's new handle and keeps the old one.
    let path = env.catalog().join("packs/fixture/assets.ndjson");
    let text = fs::read_to_string(&path).unwrap();
    let edited: String = text
        .lines()
        .map(|l| {
            if l.contains("\"handle\":\"fixture/dungeon/banner\"") {
                l.replace(
                    "\"handle\":\"fixture/dungeon/banner\"",
                    "\"handle\":\"fixture/dungeon/banner-v2\"",
                )
                .trim_end_matches('}')
                .to_owned()
                    + ",\"old_handles\":[\"fixture/dungeon/banner\"]}"
            } else {
                l.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    fs::write(&path, edited).unwrap();
    ok_golden(
        &env,
        "show_old_handle",
        &env.run(&["show", "fixture/dungeon/banner", "--json"]),
        0,
    );
    ok_golden(
        &env,
        "resolve_old_handle",
        &env.run(&["resolve", "fixture/dungeon/banner", "--json"]),
        0,
    );
}

#[test]
fn golden_doctor_problems() {
    let env = Env::new();
    assert_eq!(env.add_fixture().code, 0);
    let rel = env.catalog().join("packs/fixture/releases");
    let m = fs::read_to_string(rel.join("1.0.0.manifest.ndjson")).unwrap();
    fs::write(
        rel.join("2.0.0.manifest.ndjson"),
        m.replacen(
            "\"version\":\"1.0.0\",\"seq\":1",
            "\"version\":\"2.0.0\",\"seq\":2",
            1,
        ),
    )
    .unwrap();
    fs::write(env.root.join("data/roots.toml"), "assetarium = 1\n").unwrap();
    ok_golden(&env, "doctor_problems", &env.run(&["doctor", "--json"]), 4);
    let text = env.run(&["doctor"]);
    assert_eq!(text.code, 4);
    assert!(
        text.stdout.contains("problem pending_manifest"),
        "{}",
        text.stdout
    );
}

// ------------------------------------------------------------------ exit codes and stdout

#[test]
fn exit_codes_cover_every_class() {
    let env = Env::new();
    assert_eq!(env.add_fixture().code, 0);

    // 0 ok
    assert_eq!(env.run(&["packs"]).code, 0);
    // 1 error: the catalog path is a file, not a folder
    let file = env.root.join("not-a-folder");
    fs::write(&file, "x").unwrap();
    let c = env
        .cmd(&["packs"], "1")
        .env("ASSETARIUM_CATALOG", &file)
        .output()
        .unwrap();
    assert_eq!(
        c.status.code(),
        Some(1),
        "{}",
        String::from_utf8_lossy(&c.stderr)
    );
    // 2 usage: unknown flag; bad pack id; no catalog configured; a malformed handle
    assert_eq!(env.run(&["search", "--no-such-flag"]).code, 2);
    assert_eq!(env.run(&["search", "x", "--limit", "0"]).code, 2);
    let src = env.src();
    let bad_id = env.run(&[
        "pack",
        "add",
        "X",
        "--from",
        src.to_str().unwrap(),
        "--version",
        "1",
    ]);
    assert_eq!(bad_id.code, 2, "{}", bad_id.stderr);
    let no_catalog = env
        .cmd(&["packs"], "1")
        .env_remove("ASSETARIUM_CATALOG")
        .output()
        .unwrap();
    assert_eq!(no_catalog.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&no_catalog.stderr).contains("no catalog configured"));
    assert_eq!(env.run(&["show", "Not A Handle"]).code, 2);
    // 3 nothing found
    for args in [
        &["search", "zzzzzzzz"][..],
        &["show", "ast_00000000"],
        &["show", "fixture/dungeon/nope"],
        &["resolve", "ast_00000000"],
        &["scan", "no-such-pack"],
    ] {
        assert_eq!(env.run(args).code, 3, "{args:?}");
    }
    // 3 with --json still prints the (empty) result
    let empty = env.run(&["search", "zzzzzzzz", "--json"]);
    assert_eq!(empty.code, 3);
    assert_eq!(empty.json()["total"], 0);
    // 4 check failed: drift, doctor problems
    fs::write(env.src().join("extra.txt"), "x").unwrap();
    assert_eq!(env.run(&["scan"]).code, 4);
    fs::remove_file(env.src().join("extra.txt")).unwrap();
    assert_eq!(env.run(&["scan"]).code, 0);
    fs::write(env.root.join("data/roots.toml"), "assetarium = 1\n").unwrap();
    assert_eq!(env.run(&["doctor"]).code, 4);
    // 5 refused: a second add of the same pack
    let again = env.run(&[
        "pack",
        "add",
        "fixture",
        "--from",
        src.to_str().unwrap(),
        "--version",
        "1.0.0",
    ]);
    assert_eq!(again.code, 5, "{}", again.stderr);
    // 5 refused: a catalog inside the pack folder
    let inside = env
        .cmd(
            &[
                "pack",
                "add",
                "other",
                "--from",
                src.to_str().unwrap(),
                "--version",
                "1",
            ],
            "1",
        )
        .env("ASSETARIUM_CATALOG", src.join("cat"))
        .output()
        .unwrap();
    assert_eq!(
        inside.status.code(),
        Some(5),
        "{}",
        String::from_utf8_lossy(&inside.stderr)
    );
    assert!(
        !src.join("cat").exists(),
        "nothing created in the pack folder"
    );
}

#[test]
fn stdout_is_only_the_result_and_logs_go_to_stderr() {
    let env = Env::new();
    assert_eq!(env.add_fixture().code, 0);
    for args in [
        &["packs", "--json"][..],
        &["scan", "--json"],
        &["search", "banner", "--json"],
        &["show", "fixture/dungeon/banner", "--json"],
        &["resolve", "fixture/dungeon/banner", "--json"],
        &["doctor", "--json"],
    ] {
        let mut c = env.cmd(args, "1");
        c.env("ASSETARIUM_LOG", "trace");
        let o = c.output().unwrap();
        let out = Out {
            code: o.status.code().unwrap(),
            stdout: String::from_utf8(o.stdout).unwrap(),
            stderr: String::from_utf8(o.stderr).unwrap(),
        };
        assert_eq!(out.code, 0, "{args:?}: {}", out.stderr);
        let _ = out.json(); // exactly one JSON line, nothing else
    }
    // Text mode prints results only; progress and warnings go to stderr, and -q silences them.
    let text = env.run(&["search", "banner"]);
    assert!(
        text.stdout.contains("fixture/dungeon/banner"),
        "{}",
        text.stdout
    );
    assert!(text.stderr.is_empty(), "{}", text.stderr);
}

#[test]
fn pack_add_reports_warnings_on_stderr_in_text_mode_only() {
    let env = Env::new();
    let src = env.write_pack();
    fs::write(src.join("Dungeon/gltf/orphan.bin"), "ORPHAN").unwrap();
    let out = env.run(&[
        "pack",
        "add",
        "fixture",
        "--from",
        src.to_str().unwrap(),
        "--version",
        "1.0.0",
    ]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert!(
        out.stdout
            .starts_with("added fixture release 1.0.0: 11 files"),
        "{}",
        out.stdout
    );
    assert!(out.stderr.contains("orphan_companions"), "{}", out.stderr);
}
