//! WP-22: golden JSON and exit codes for `init`, `import`, `sync` and `sync --check`, run as the
//! real binary against a fixture pack in a tempdir. Set `WP22_BLESS=1` to rewrite the goldens
//! after an intended change (and review the diff).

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
            self.stdout.trim_end().lines().count(),
            1,
            "{:?} / {:?}",
            self.stdout,
            self.stderr
        );
        serde_json::from_str(&self.stdout).unwrap()
    }
}

impl Env {
    fn new() -> Env {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        fs::create_dir_all(root.join("data")).unwrap();
        fs::create_dir_all(root.join("proj")).unwrap();
        Env { _tmp: tmp, root }
    }
    fn proj(&self) -> PathBuf {
        self.root.join("proj")
    }
    fn cmd(&self, args: &[&str], cwd: &Path, with_catalog: bool) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_assetarium-cli"));
        c.args(args)
            .current_dir(cwd)
            .env("ASSETARIUM_TEST_SEED", "1")
            .env("ASSETARIUM_TEST_CLOCK", "2026-01-01T00:00:00Z")
            .env("XDG_DATA_HOME", self.root.join("xdg"))
            .env("HOME", &self.root)
            .env_remove("ASSETARIUM_LOG")
            .env_remove("ASSETARIUM_CATALOG")
            .env_remove("ASSETARIUM_INDEX")
            .env_remove("ASSETARIUM_ROOTS");
        if with_catalog {
            c.env("ASSETARIUM_CATALOG", self.root.join("catalog"))
                .env("ASSETARIUM_INDEX", self.root.join("data/index.sqlite3"))
                .env("ASSETARIUM_ROOTS", self.root.join("data/roots.toml"));
        }
        c
    }
    fn run_in(&self, args: &[&str], cwd: &Path) -> Out {
        let o = self.cmd(args, cwd, true).output().unwrap();
        Out {
            code: o.status.code().unwrap_or(-1),
            stdout: String::from_utf8(o.stdout).unwrap(),
            stderr: String::from_utf8(o.stderr).unwrap(),
        }
    }
    fn run(&self, args: &[&str]) -> Out {
        self.run_in(args, &self.proj())
    }
    /// A machine with neither the catalog nor the packs.
    fn run_offline(&self, args: &[&str], cwd: &Path) -> Out {
        let o = self.cmd(args, cwd, false).output().unwrap();
        Out {
            code: o.status.code().unwrap_or(-1),
            stdout: String::from_utf8(o.stdout).unwrap(),
            stderr: String::from_utf8(o.stderr).unwrap(),
        }
    }
    fn add_fixture(&self) {
        let src = self.root.join("src/fixture");
        pack::write_pack(&src);
        let o = self.run_in(
            &[
                "pack",
                "add",
                "fixture",
                "--from",
                src.to_str().unwrap(),
                "--version",
                "1.0.0",
                "--license",
                "CC0-1.0",
                "--json",
            ],
            &self.root,
        );
        assert_eq!(o.code, 0, "{}", o.stderr);
    }
}

fn golden(name: &str, got: &Value) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(format!("tests/fixtures/wp22/golden/{name}.json"));
    if std::env::var_os("WP22_BLESS").is_some() {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, serde_json::to_string_pretty(got).unwrap() + "\n").unwrap();
        return;
    }
    let want: Value = serde_json::from_str(
        &fs::read_to_string(&path).unwrap_or_else(|_| panic!("missing golden {}", path.display())),
    )
    .unwrap();
    assert_eq!(
        *got,
        want,
        "golden {name}; got:\n{}",
        serde_json::to_string_pretty(got).unwrap()
    );
}

fn ok(name: &str, o: &Out, code: i32) {
    assert_eq!(o.code, code, "{name}: {}", o.stderr);
    let mut v = o.json();
    // WP-26: `sync --check` also reports `git` (checked / unavailable / not_a_repository), which
    // depends on this machine having git; the goldens hold the project-folder case.
    if let Some(m) = v.as_object_mut() {
        if let Some(g) = m.get_mut("git") {
            assert!(
                ["unavailable", "not_a_repository"].contains(&g.as_str().unwrap()),
                "{g}"
            );
            *g = Value::from("not_a_repository");
        }
    }
    golden(name, &v);
}

#[test]
fn golden_init_import_sync_check() {
    let env = Env::new();
    env.add_fixture();

    let init = env.run(&["init", "--json"]);
    ok("init", &init, 0);
    let again = env.run(&["init", "--json"]);
    assert_eq!(again.code, 5, "init never overwrites");
    assert!(again.stdout.is_empty());

    let imp = env.run(&["import", "fixture/dungeon/banner", "--json"]);
    ok("import", &imp, 0);
    assert!(env
        .proj()
        .join("assets/vendor/fixture/Dungeon/gltf/banner.gltf")
        .is_file());

    let ck = env.run_offline(&["sync", "--check", "--json"], &env.proj());
    ok("sync_check", &ck, 0);
    // No catalog or roots anywhere, from a subfolder of the project.
    let sub = env.proj().join("assets");
    assert_eq!(env.run_offline(&["sync", "--check"], &sub).code, 0);

    let s = env.run(&["sync", "--json"]);
    ok("sync_noop", &s, 0);

    // Fresh clone: restore.
    fs::remove_dir_all(env.proj().join("assets")).unwrap();
    let s = env.run(&["sync", "--json"]);
    ok("sync_restore", &s, 0);
    let dry = env.run(&["sync", "--dry-run", "--json"]);
    ok("sync_dry_run", &dry, 0);

    // Unsynced entry: check fails with 4 and names it.
    let mut t = fs::read_to_string(env.proj().join("assets.toml")).unwrap();
    t.push_str("\n[[asset]]\nid = \"ast_7k3f9q2m\"\n");
    fs::write(env.proj().join("assets.toml"), &t).unwrap();
    let bad = env.run_offline(&["sync", "--check", "--json"], &env.proj());
    ok("sync_check_unlocked", &bad, 4);
    t = t.replace("\n[[asset]]\nid = \"ast_7k3f9q2m\"\n", "");
    fs::write(env.proj().join("assets.toml"), &t).unwrap();

    // Missing asset: import skips it (exit 3), nothing else changes.
    let none = env.run(&["import", "ast_cccccccc", "--json"]);
    assert_eq!(none.code, 3, "{}", none.stderr);
    golden("import_skipped", &none.json());

    // Destination outside the project: refused, exit 5, stdout empty.
    let out = env.run(&[
        "import",
        "fixture/dungeon/torch",
        "--dest",
        "../x",
        "--json",
    ]);
    assert_eq!(out.code, 5, "{}", out.stderr);
    assert!(out.stdout.is_empty());
}

#[test]
fn exit_codes_for_changed_selector_and_out_of_date_lock() {
    let env = Env::new();
    env.add_fixture();
    assert_eq!(env.run(&["init"]).code, 0);
    assert_eq!(env.run(&["import", "fixture/dungeon/banner"]).code, 0);
    let lock = env.proj().join("assets.lock");
    let text = fs::read_to_string(&lock).unwrap();
    let id = text
        .lines()
        .find_map(|l| l.strip_prefix("id = "))
        .unwrap()
        .to_owned();
    fs::write(&lock, text.replace(&id, "\"ast_zzzzzzzz\"")).unwrap();
    let r = env.run(&["sync", "--update"]);
    assert_eq!(r.code, 5, "{}", r.stderr);
    assert!(
        r.stdout.is_empty() && r.stderr.contains("now names"),
        "{}",
        r.stderr
    );
    fs::write(&lock, text).unwrap();
    // Pack file changed after the lock: restore fails with 4.
    fs::remove_dir_all(env.proj().join("assets")).unwrap();
    fs::write(
        env.root.join("src/fixture/Dungeon/gltf/banner.bin"),
        "CHANGED",
    )
    .unwrap();
    let r = env.run(&["sync"]);
    assert_eq!(r.code, 4, "{}", r.stderr);
    assert!(r.stderr.contains("sync --update"), "{}", r.stderr);
}

#[test]
fn import_and_sync_outside_a_project_find_nothing() {
    let env = Env::new();
    let empty = env.root.join("empty");
    fs::create_dir_all(&empty).unwrap();
    assert_eq!(env.run_in(&["sync"], &empty).code, 3);
    assert_eq!(env.run_offline(&["sync", "--check"], &empty).code, 3);
}
