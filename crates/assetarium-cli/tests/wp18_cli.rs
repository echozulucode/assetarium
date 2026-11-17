//! WP-18s: regression tests for the Phase 1 review fixes in `pack add`, `pack locate`, `doctor` and
//! the exit-code mapping (H1, M2, L2, L9, doctor drift), run as the real binary.

#[path = "../../asset-catalog/tests/fixtures/wp16/pack.rs"]
mod pack;

use std::fs;
use std::path::PathBuf;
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

fn add_args<'a>(src: &'a str, version: &'a str) -> Vec<&'a str> {
    vec![
        "pack",
        "add",
        "fixture",
        "--from",
        src,
        "--version",
        version,
        "--json",
    ]
}

fn mtext(env: &Env) -> Vec<u8> {
    fs::read(
        env.catalog()
            .join("packs/fixture/releases/1.0.0.manifest.ndjson"),
    )
    .unwrap()
}

/// H1: the ledger is committed, then the index sync fails (the index path is a folder). The add
/// still succeeds with a warning that names `scan`; a re-run says "already added", points at
/// `pack locate` / `scan` and never suggests deleting anything.
#[test]
fn h1_post_commit_failure_is_a_warning_and_rerun_says_already_added() {
    let env = Env::new();
    let src = env.write_pack();
    let bad_index = env.root.join("data/index-is-a-folder");
    fs::create_dir_all(&bad_index).unwrap();
    let src_s = src.to_str().unwrap().to_owned();
    let mut c = env.cmd(&add_args(&src_s, "1.0.0"), "1");
    c.env("ASSETARIUM_INDEX", &bad_index);
    let o = c.output().unwrap();
    let stdout = String::from_utf8(o.stdout).unwrap();
    assert_eq!(
        o.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );
    let v: Value = serde_json::from_str(&stdout).unwrap();
    let warnings = v["warnings"].to_string();
    assert!(warnings.contains("index_not_updated"), "{warnings}");
    assert!(warnings.contains("scan fixture"), "{warnings}");
    assert!(env.catalog().join("packs/fixture/assets.ndjson").exists());
    assert!(
        fs::read_to_string(env.root.join("data/roots.toml"))
            .unwrap()
            .contains("fixture"),
        "the root was recorded before the index step"
    );

    // Re-run: refused (5), "already added", suggests pack locate / scan, never deleting.
    let mut c = env.cmd(&add_args(&src_s, "1.0.0"), "1");
    c.env("ASSETARIUM_INDEX", &bad_index);
    let o = c.output().unwrap();
    let err = String::from_utf8(o.stderr).unwrap();
    assert_eq!(o.status.code(), Some(5), "{err}");
    assert!(err.contains("already added"), "{err}");
    assert!(err.contains("pack locate fixture"), "{err}");
    assert!(err.contains("scan fixture"), "{err}");
    for bad in ["remove", "delete"] {
        assert!(!err.contains(bad), "message must not suggest {bad}: {err}");
    }

    // The suggested recovery works with a usable index.
    let scan = env.run(&["scan", "fixture"]);
    assert_eq!(scan.code, 0, "{}", scan.stderr);
    assert_eq!(env.run(&["packs"]).code, 0);
}

/// H1 / issue 9: a pending manifest and no ledger resumes when the folder still produces the same
/// manifest (its bytes, including `created`, are kept); a changed folder is refused (5).
#[test]
fn pending_manifest_resumes_when_identical_and_refuses_when_changed() {
    let env = Env::new();
    let src = env.write_pack();
    let src_s = src.to_str().unwrap().to_owned();
    assert_eq!(env.run(&add_args(&src_s, "1.0.0")).code, 0);
    let before = mtext(&env);
    let ledger = env.catalog().join("packs/fixture/assets.ndjson");

    // Simulate a crash between the manifest write and the ledger commit.
    fs::remove_file(&ledger).unwrap();
    let mut c = env.cmd(&add_args(&src_s, "1.0.0"), "1");
    c.env("ASSETARIUM_TEST_CLOCK", "2030-05-05T00:00:00Z");
    let o = c.output().unwrap();
    assert_eq!(
        o.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );
    assert!(ledger.exists(), "resume committed the ledger");
    assert_eq!(
        mtext(&env),
        before,
        "the pending manifest bytes were reused"
    );
    assert_eq!(env.run(&["scan", "fixture"]).code, 0);

    // Crash again, then change the folder: refused, nothing committed.
    fs::remove_file(&ledger).unwrap();
    fs::write(src.join("Dungeon/Textures/new.png"), "NEW").unwrap();
    let o = env.run(&add_args(&src_s, "1.0.0"));
    assert_eq!(o.code, 5, "{}", o.stderr);
    assert!(o.stderr.contains("pending manifest"), "{}", o.stderr);
    assert!(!ledger.exists());
    assert_eq!(mtext(&env), before);

    // A different version label is also refused.
    fs::remove_file(src.join("Dungeon/Textures/new.png")).unwrap();
    let o = env.run(&add_args(&src_s, "2.0.0"));
    assert_eq!(o.code, 5, "{}", o.stderr);
    assert!(!ledger.exists());
}

/// L2: `.gitattributes` is written when absent and never overwritten.
#[test]
fn l2_gitattributes_written_once() {
    let env = Env::new();
    assert_eq!(env.add_fixture().code, 0);
    let ga = env.catalog().join(".gitattributes");
    assert_eq!(
        fs::read_to_string(&ga).unwrap(),
        "*.ndjson -text\n*.yaml text eol=lf\n"
    );

    let env2 = Env::new();
    fs::create_dir_all(env2.catalog()).unwrap();
    fs::write(env2.catalog().join(".gitattributes"), "# mine\n").unwrap();
    assert_eq!(env2.add_fixture().code, 0);
    assert_eq!(
        fs::read_to_string(env2.catalog().join(".gitattributes")).unwrap(),
        "# mine\n"
    );
}

/// L9: corrupt catalog data exits 1 (not 2); usage stays 2; `pack locate` refuses a folder inside
/// the catalog (5).
#[test]
fn l9_corrupt_catalog_exits_1_and_locate_refuses_catalog_folder() {
    let env = Env::new();
    assert_eq!(env.add_fixture().code, 0);

    // Locate into the catalog itself.
    let inside = env.catalog().join("packs/fixture");
    let o = env.run(&["pack", "locate", "fixture", inside.to_str().unwrap()]);
    assert_eq!(o.code, 5, "{}", o.stderr);
    assert!(o.stderr.contains("inside the catalog"), "{}", o.stderr);

    // Corrupt each catalog file in turn; every command that reads it exits 1.
    let manifest = env
        .catalog()
        .join("packs/fixture/releases/1.0.0.manifest.ndjson");
    let ledger = env.catalog().join("packs/fixture/assets.ndjson");
    let good_m = fs::read(&manifest).unwrap();
    let good_l = fs::read(&ledger).unwrap();
    let ledger_text = String::from_utf8(good_l.clone()).unwrap();
    let variants: Vec<(&str, Vec<u8>, Vec<u8>)> = vec![
        ("ledger garbage", good_m.clone(), b"not json\n".to_vec()),
        ("ledger empty object", good_m.clone(), b"{}\n".to_vec()),
        (
            "ledger bad pack slug",
            good_m.clone(),
            ledger_text
                .replacen("\"pack\":\"fixture\"", "\"pack\":\"X\"", 1)
                .into_bytes(),
        ),
        ("manifest garbage", b"zzz\n".to_vec(), good_l.clone()),
    ];
    for (name, m, l) in variants {
        fs::write(&manifest, &m).unwrap();
        fs::write(&ledger, &l).unwrap();
        for args in [
            &["scan"][..],
            &["packs"],
            &["doctor"],
            &["search", "banner"],
        ] {
            let o = env.run(args);
            assert_ne!(
                o.code, 2,
                "{name}: {args:?} must not exit 2 (usage): {}",
                o.stderr
            );
            // `scan` reads the ledger and manifest directly. The index-backed commands see a
            // per-pack sync error (reported, old rows kept) rather than a failure, so only the
            // "never 2" rule applies to them.
            if args[0] == "scan" {
                assert_eq!(o.code, 1, "{name}: {args:?}: {}", o.stderr);
                assert!(o.stdout.is_empty(), "{name}: {}", o.stdout);
            }
        }
    }
    fs::write(&manifest, &good_m).unwrap();
    fs::write(&ledger, &good_l).unwrap();
    // Real usage errors are still 2.
    assert_eq!(env.run(&["search", "x", "--limit", "0"]).code, 2);
    assert_eq!(env.run(&["show", "Not A Handle"]).code, 2);
}

/// QA-1: doctor reports a missing / changed / extra pack file as `drift` (exit 4, stat only), and
/// is clean again once the folder matches.
#[test]
fn doctor_reports_drift() {
    let env = Env::new();
    assert_eq!(env.add_fixture().code, 0);
    assert_eq!(env.run(&["doctor"]).code, 0);

    let victim = env.src().join("Dungeon/Textures/stone.png");
    let content = fs::read(&victim).unwrap();
    fs::remove_file(&victim).unwrap();
    let o = env.run(&["doctor", "--json"]);
    assert_eq!(o.code, 4, "{}", o.stderr);
    let v = o.json();
    let drift: Vec<&Value> = v["problems"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| p["code"] == "drift")
        .collect();
    assert_eq!(drift.len(), 1, "{v}");
    let detail = drift[0]["detail"].as_str().unwrap();
    assert!(
        detail.contains("1 missing") && detail.contains("stone.png"),
        "{detail}"
    );
    let text = env.run(&["doctor"]);
    assert_eq!(text.code, 4);
    assert!(text.stdout.contains("problem drift:"), "{}", text.stdout);

    fs::write(&victim, &content).unwrap();
    assert_eq!(env.run(&["doctor"]).code, 0);
    fs::write(env.src().join("extra.txt"), "x").unwrap();
    assert_eq!(env.run(&["doctor"]).code, 4);
    fs::remove_file(env.src().join("extra.txt")).unwrap();
    // A pack with no root on this machine is not checked for drift.
    fs::write(env.root.join("data/roots.toml"), "assetarium = 1\n").unwrap();
    fs::remove_file(&victim).unwrap();
    let o = env.run(&["doctor", "--json"]);
    assert!(!o.stdout.contains("\"drift\""), "{}", o.stdout);
}

fn cache_file(env: &Env) -> PathBuf {
    env.root.join("data/cache.sqlite3")
}

/// M3 wiring: with the refs cache deleted, `scan --rebuild` re-fills it from the available pack
/// root, so companions (`via: ref`) and the animation kind are back.
#[test]
fn rebuild_without_cache_restores_refs_dependent_output() {
    let env = Env::new();
    assert_eq!(env.add_fixture().code, 0);
    let show = |env: &Env| {
        env.run(&["show", "fixture/dungeon/banner", "--json"])
            .json()
    };
    let anim = |env: &Env| env.run(&["search", "-k", "animation", "-f", "gltf", "--json"]);
    let before = show(&env);
    assert!(before.to_string().contains("\"via\":\"ref\""), "{before}");
    let a0 = anim(&env);
    assert_eq!(a0.code, 0, "{}", a0.stderr);
    assert!(
        a0.json()["total"].as_u64().unwrap() > 0,
        "fixture has an animation"
    );

    for suffix in ["", "-wal", "-shm"] {
        let p = PathBuf::from(format!("{}{suffix}", cache_file(&env).display()));
        let _ = fs::remove_file(p);
    }
    assert!(!cache_file(&env).exists());
    let o = env.run(&["scan", "--rebuild", "--json"]);
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert_eq!(
        show(&env),
        before,
        "companions restored from the pack folder"
    );
    assert_eq!(anim(&env).stdout, a0.stdout, "animation kind restored");
    assert!(cache_file(&env).exists(), "the cache was created again");
}

/// Issue 14: a per-pack load failure is a stderr warning for index-backed commands, exit codes are
/// unchanged and `--json` stdout stays one clean document.
#[test]
fn per_pack_load_failures_are_stderr_warnings_with_clean_json() {
    let env = Env::new();
    assert_eq!(env.add_fixture().code, 0);
    let ledger = env.catalog().join("packs/fixture/assets.ndjson");
    let text = fs::read_to_string(&ledger).unwrap();
    fs::write(&ledger, text.replacen("\"assets\":", "\"assets\":9", 1)).unwrap();
    for args in [
        &["packs", "--json"][..],
        &["search", "banner", "--json"],
        &["show", "fixture/dungeon/banner", "--json"],
        &["resolve", "fixture/dungeon/banner", "--json"],
    ] {
        let o = env.run(args);
        assert!(o.stderr.contains("fixture"), "{args:?}: {}", o.stderr);
        assert!(
            o.stderr.contains("could not be read"),
            "{args:?}: {}",
            o.stderr
        );
        assert_ne!(o.code, 2, "{args:?}");
        if o.code == 0 {
            let _ = o.json();
        }
    }
}
