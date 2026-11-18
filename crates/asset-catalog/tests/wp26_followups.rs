//! WP-26: Phase 2 follow-ups (issues 18 and 20): import removes the old copies of a moved asset
//! (N1), `sync --check` asks git (N3), overwrite scope (N2), rollback leaves no empty folders,
//! control-file destination names, error paths and lock wording (N5).

#[path = "fixtures/wp16/pack.rs"]
mod pack;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use asset_catalog::config::{Config, Flags};
use asset_catalog::ingest::{self, PackAddRequest};
use asset_catalog::project::lock::Role;
use asset_catalog::project::sync::{
    self, ImportItem, ImportRequest, ResolvedAsset, Source, SrcFile,
};
use asset_catalog::project::toml as ptoml;
use asset_catalog::reader::CatalogReader;
use asset_catalog::CatalogError;
use asset_core::clock::FixedClock;
use asset_core::id::IdMinter;
use asset_core::types::BlobHash;
use asset_core::RelPath;

struct Env {
    tmp: tempfile::TempDir,
    cfg: Config,
}

impl Env {
    fn new() -> Env {
        let tmp = tempfile::tempdir().unwrap();
        let t = tmp.path().canonicalize().unwrap();
        let flags = Flags {
            catalog: Some(t.join("catalog")),
            index: Some(t.join("data/index.sqlite3")),
            roots: Some(t.join("data/roots.toml")),
        };
        let cfg = Config::resolve_with(&flags, &t.join("data"), &|_| None).unwrap();
        Env { tmp, cfg }
    }
    fn dir(&self, name: &str) -> PathBuf {
        let p = self.tmp.path().canonicalize().unwrap().join(name);
        fs::create_dir_all(&p).unwrap();
        p
    }
    fn fixture(&self) {
        let src = self.dir("src/fixture");
        pack::write_pack(&src);
        ingest::pack_add_with(
            &self.cfg,
            &PackAddRequest {
                pack: "fixture".parse().unwrap(),
                from: src,
                version: "1.0.0".parse().unwrap(),
                title: Some("Fixture".into()),
                publisher: None,
                license: Some("CC0-1.0".into()),
                rules: None,
                sha256: false,
                ignore: vec![],
            },
            &FixedClock("2026-01-01T00:00:00Z".into()),
            &mut IdMinter::seeded(7),
        )
        .unwrap();
    }
    /// A project folder with `project.godot` and `assets.toml`; `repo` runs `git init`.
    fn project(&self, name: &str, repo: bool) -> PathBuf {
        let p = self.dir(&format!("proj/{name}"));
        fs::write(p.join("project.godot"), "config_version=5\n").unwrap();
        ptoml::create(&p.join("assets.toml"), "godot4").unwrap();
        if repo {
            git(&p, &["init", "-q"]);
        }
        p
    }
}

fn have_git() -> bool {
    Command::new("git")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
}

fn git(project: &Path, args: &[&str]) -> (i32, String) {
    let o = Command::new("git")
        .arg("-C")
        .arg(project)
        .args(args)
        .output()
        .unwrap();
    (
        o.status.code().unwrap(),
        String::from_utf8_lossy(&o.stdout).into_owned(),
    )
}

fn ignored(p: &Path, rel: &str) -> bool {
    match git(p, &["check-ignore", "-q", "--no-index", "--", rel]).0 {
        0 => true,
        1 => false,
        c => panic!("check-ignore {c}: {rel}"),
    }
}

fn req(p: &Path, ids: &[&str], dest: Option<&str>, overwrite: bool) -> ImportRequest {
    ImportRequest {
        project: p.to_str().unwrap().into(),
        assets: ids
            .iter()
            .map(|i| ImportItem {
                id: (*i).into(),
                format: None,
                dest: dest.map(Into::into),
            })
            .collect(),
        overwrite,
    }
}

const BANNER: &str = "fixture/dungeon/banner";

fn files_under(p: &Path, d: &str) -> Vec<String> {
    fn walk(b: &Path, d: &Path, out: &mut Vec<String>) {
        let Ok(rd) = fs::read_dir(d) else { return };
        for e in rd.flatten() {
            let path = e.path();
            if path.is_dir() {
                walk(b, &path, out);
            } else {
                out.push(
                    path.strip_prefix(b)
                        .unwrap()
                        .to_string_lossy()
                        .replace('\\', "/"),
                );
            }
        }
    }
    let mut v = Vec::new();
    walk(p, &p.join(d), &mut v);
    v.sort();
    v
}

// ------------------------------------------------------------------------------ N1

#[test]
fn n1_qa2b_repro_moving_an_asset_removes_the_old_copies() {
    if !have_git() {
        return;
    }
    let env = Env::new();
    env.fixture();
    let r = CatalogReader::open(&env.cfg).unwrap();
    let p = env.project("n1", true);
    sync::import_assets(
        &r,
        std::slice::from_ref(&p),
        &req(&p, &[BANNER], Some("assets/ #lead"), false),
    )
    .unwrap();
    assert!(!files_under(&p, "assets/ #lead").is_empty());
    let res = sync::import_assets(
        &r,
        std::slice::from_ref(&p),
        &req(&p, &[BANNER], Some("assets/other"), false),
    )
    .unwrap();
    assert!(!res.removed.is_empty(), "{res:?}");
    assert!(res.removed.iter().all(|d| d.starts_with("assets/ #lead/")));
    assert!(res.kept.is_empty(), "{res:?}");
    assert!(files_under(&p, "assets/ #lead").is_empty());
    assert!(!p.join("assets/ #lead").exists(), "empty folder pruned");
    assert!(!files_under(&p, "assets/other").is_empty());
    let gi = fs::read_to_string(p.join(".gitignore")).unwrap();
    assert!(
        !gi.contains("#lead"),
        "nothing left over in the block:\n{gi}"
    );
    for l in git(&p, &["status", "--porcelain", "-uall"]).1.lines() {
        let path = &l[3..];
        assert!(
            matches!(
                path,
                "project.godot" | ".gitignore" | "assets.lock" | "assets.toml"
            ),
            "unexpected git status line: {l}"
        );
    }
    assert!(sync::check(&p, true).unwrap().ok);
}

#[test]
fn n1_an_edited_old_copy_is_kept_and_stays_ignored() {
    if !have_git() {
        return;
    }
    let env = Env::new();
    env.fixture();
    let r = CatalogReader::open(&env.cfg).unwrap();
    let p = env.project("n1b", true);
    sync::import_assets(
        &r,
        std::slice::from_ref(&p),
        &req(&p, &[BANNER], Some("assets/old"), false),
    )
    .unwrap();
    fs::write(p.join("assets/old/banner.bin"), "mine").unwrap();
    let res = sync::import_assets(
        &r,
        std::slice::from_ref(&p),
        &req(&p, &[BANNER], Some("assets/new"), false),
    )
    .unwrap();
    assert!(res.removed.contains(&"assets/old/banner.gltf".to_owned()));
    assert!(res.kept.iter().any(|k| k.dest == "assets/old/banner.bin"));
    assert_eq!(
        fs::read_to_string(p.join("assets/old/banner.bin")).unwrap(),
        "mine"
    );
    assert!(ignored(&p, "assets/old/banner.bin"));
    assert!(sync::check(&p, false).unwrap().ok);
}

// ------------------------------------------------------------------------------ fake source

struct Fake {
    root: PathBuf,
    assets: BTreeMap<String, ResolvedAsset>,
    manifest: bool,
}

impl Fake {
    fn new(root: &Path) -> Fake {
        Fake {
            root: root.to_path_buf(),
            assets: BTreeMap::new(),
            manifest: true,
        }
    }
    fn put(&mut self, sel: &str, files: &[(Role, &str, &str)]) {
        let mut v = Vec::new();
        for (role, rel, content) in files {
            let p = self.root.join("pk").join(rel);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(&p, content).unwrap();
            v.push(SrcFile {
                role: *role,
                src: RelPath::parse(rel).unwrap(),
                h: BlobHash::of(content.as_bytes()),
                size: content.len() as u64,
            });
        }
        self.assets.insert(
            sel.into(),
            ResolvedAsset {
                id: sel.into(),
                pack: "pk".into(),
                release: "1".into(),
                format: "gltf".into(),
                files: v,
            },
        );
    }
}

impl Source for Fake {
    fn resolve_asset(&self, sel: &str, _: Option<&str>) -> Result<ResolvedAsset, CatalogError> {
        self.assets
            .get(sel)
            .cloned()
            .ok_or_else(|| CatalogError::NotFound(format!("no asset {sel}")))
    }
    fn commit_allowed(&self, _: &str) -> Result<bool, CatalogError> {
        Ok(false)
    }
    fn locate(&self, pack: &str, src: &RelPath) -> Result<Option<PathBuf>, CatalogError> {
        let p = self.root.join(pack).join(src.as_str());
        Ok(p.is_file().then_some(p))
    }
    fn pack_sources(
        &self,
        _: &str,
    ) -> Result<Option<std::collections::HashSet<String>>, CatalogError> {
        if !self.manifest {
            return Ok(None);
        }
        Ok(Some(
            self.assets
                .values()
                .flat_map(|a| a.files.iter().map(|f| f.src.as_str().to_owned()))
                .collect(),
        ))
    }
}

const A: &str = "ast_aaaaaaaa";
const B: &str = "ast_bbbbbbbb";

#[test]
fn n1_a_texture_still_used_by_another_asset_is_not_deleted() {
    let env = Env::new();
    let packs = env.dir("fake");
    let mut f = Fake::new(&packs);
    f.put(
        A,
        &[
            (Role::Rep, "X/a.gltf", "GA"),
            (Role::Companion, "X/tex.png", "TEX"),
        ],
    );
    f.put(
        B,
        &[
            (Role::Rep, "X/b.gltf", "GB"),
            (Role::Companion, "X/tex.png", "TEX"),
        ],
    );
    let p = env.project("shared", false);
    sync::import_local(&f, &req(&p, &[A, B], None, false)).unwrap();
    let res = sync::import_local(&f, &req(&p, &[A], Some("assets/props"), false)).unwrap();
    assert_eq!(
        res.removed,
        vec!["assets/vendor/pk/X/a.gltf".to_owned()],
        "{res:?}"
    );
    assert!(
        p.join("assets/vendor/pk/X/tex.png").is_file(),
        "B still uses it"
    );
    assert!(p.join("assets/vendor/pk/X/b.gltf").is_file());
    assert!(p.join("assets/props/tex.png").is_file());
}

#[test]
fn n1_an_import_never_deletes_files_of_other_entries() {
    let env = Env::new();
    let packs = env.dir("fake");
    let mut f = Fake::new(&packs);
    f.put(A, &[(Role::Rep, "X/a.gltf", "GA")]);
    f.put(B, &[(Role::Rep, "Y/b.gltf", "GB")]);
    let p = env.project("others", false);
    sync::import_local(&f, &req(&p, &[A, B], None, false)).unwrap();
    // B leaves assets.toml by hand; importing A rewrites the lock without B.
    let t = fs::read_to_string(p.join("assets.toml")).unwrap();
    let kept: Vec<&str> = t.lines().collect();
    let idx = kept.iter().position(|l| l.contains(B)).unwrap();
    let mut out = kept.clone();
    out.drain(idx - 1..=idx);
    fs::write(p.join("assets.toml"), out.join("\n") + "\n").unwrap();
    let res = sync::import_local(&f, &req(&p, &[A], None, false)).unwrap();
    assert!(res.removed.is_empty(), "{res:?}");
    assert!(res
        .kept
        .iter()
        .any(|k| k.dest == "assets/vendor/pk/Y/b.gltf" && !k.reason.contains("run `sync`")));
    assert!(p.join("assets/vendor/pk/Y/b.gltf").is_file());
}

// ------------------------------------------------------------------------------ N2

#[test]
fn n2_overwrite_is_not_blocked_by_an_unrelated_edited_file() {
    let env = Env::new();
    let packs = env.dir("fake");
    let mut f = Fake::new(&packs);
    f.put(A, &[(Role::Rep, "X/a.gltf", "GA")]);
    f.put(B, &[(Role::Rep, "Y/b.gltf", "GB")]);
    let p = env.project("n2", false);
    sync::import_local(&f, &req(&p, &[A, B], None, false)).unwrap();
    fs::write(p.join("assets/vendor/pk/X/a.gltf"), "mine A").unwrap();
    fs::write(p.join("assets/vendor/pk/Y/b.gltf"), "mine B").unwrap();
    // Without overwrite the requested asset's edited file refuses, and the text says what
    // overwrite covers.
    let e = sync::import_local(&f, &req(&p, &[B], None, false)).unwrap_err();
    let e = e.to_string();
    assert!(e.contains("b.gltf") && !e.contains("a.gltf"), "{e}");
    assert!(
        e.contains("overwrite covers only the assets you import"),
        "{e}"
    );
    // With overwrite the requested asset is replaced and A's edit is left alone.
    sync::import_local(&f, &req(&p, &[B], None, true)).unwrap();
    assert_eq!(
        fs::read_to_string(p.join("assets/vendor/pk/Y/b.gltf")).unwrap(),
        "GB"
    );
    assert_eq!(
        fs::read_to_string(p.join("assets/vendor/pk/X/a.gltf")).unwrap(),
        "mine A"
    );
    // An unrelated edit does not block a plain import of another asset either.
    fs::write(p.join("assets/vendor/pk/Y/b.gltf"), "mine B").unwrap();
    f.put("ast_cccccccc", &[(Role::Rep, "Z/c.gltf", "GC")]);
    sync::import_local(&f, &req(&p, &["ast_cccccccc"], None, false)).unwrap();
    assert_eq!(
        fs::read_to_string(p.join("assets/vendor/pk/Y/b.gltf")).unwrap(),
        "mine B"
    );
}

// ------------------------------------------------------------------------------ N3

#[test]
fn n3_check_asks_git_about_ignored_and_tracked_files() {
    if !have_git() {
        return;
    }
    let env = Env::new();
    let packs = env.dir("fake");
    let mut f = Fake::new(&packs);
    f.put(
        A,
        &[
            (Role::Rep, "X/a.gltf", "GA"),
            (Role::Companion, "X/a.bin", "BIN"),
        ],
    );
    // A user negation after the block un-ignores a file.
    let p = env.project("n3a", true);
    sync::import_local(&f, &req(&p, &[A], Some("assets/props"), false)).unwrap();
    let c = sync::check(&p, false).unwrap();
    assert!(c.ok, "{c:?}");
    assert_eq!(c.git, "checked");
    let mut gi = fs::read_to_string(p.join(".gitignore")).unwrap();
    gi.push_str("!/assets/props/a.gltf\n");
    fs::write(p.join(".gitignore"), gi).unwrap();
    let c = sync::check(&p, false).unwrap();
    assert!(!c.ok);
    assert_eq!(c.gitignore, "ok", "the block text itself is intact");
    assert_eq!(
        c.not_ignored,
        vec!["assets/props/a.gltf".to_owned()],
        "{c:?}"
    );
    assert!(c.tracked.is_empty());

    // A force-added file is tracked.
    let p = env.project("n3b", true);
    sync::import_local(&f, &req(&p, &[A], Some("assets/props"), false)).unwrap();
    assert_eq!(git(&p, &["add", "-f", "assets/props/a.bin"]).0, 0);
    let c = sync::check(&p, false).unwrap();
    assert!(!c.ok);
    assert_eq!(c.tracked, vec!["assets/props/a.bin".to_owned()], "{c:?}");
    assert!(c.not_ignored.is_empty(), "reported once, as tracked: {c:?}");
}

#[test]
fn n3_without_a_repository_the_text_check_still_applies() {
    let env = Env::new();
    let packs = env.dir("fake");
    let mut f = Fake::new(&packs);
    f.put(A, &[(Role::Rep, "X/a.gltf", "GA")]);
    let p = env.project("n3c", false);
    sync::import_local(&f, &req(&p, &[A], Some("assets/props"), false)).unwrap();
    let c = sync::check(&p, false).unwrap();
    assert!(c.ok, "{c:?}");
    if have_git() {
        assert_eq!(c.git, "not_a_repository");
    } else {
        assert_eq!(c.git, "unavailable");
    }
    assert!(c.not_ignored.is_empty() && c.tracked.is_empty());
    // The text check still fails on a damaged block.
    let gi = fs::read_to_string(p.join(".gitignore")).unwrap();
    fs::write(
        p.join(".gitignore"),
        gi.replace("/assets/props/a.gltf\n", ""),
    )
    .unwrap();
    let c = sync::check(&p, false).unwrap();
    assert!(!c.ok);
    assert_ne!(c.gitignore, "ok");
}

// ------------------------------------------------------------------------------ N5

#[test]
fn n5_dest_folders_named_like_control_files_are_refused() {
    let env = Env::new();
    let packs = env.dir("fake");
    let mut f = Fake::new(&packs);
    f.put(A, &[(Role::Rep, "X/a.gltf", "GA")]);
    let p = env.project("n5a", false);
    for d in [
        "assets/.gitattributes",
        ".GITIGNORE/x",
        "a/.gitmodules",
        "a/.gdignore/b",
        "project.godot",
        "assets/Foo.Import",
    ] {
        let e = sync::import_local(&f, &req(&p, &[A], Some(d), false)).unwrap_err();
        assert!(e.to_string().contains("control file"), "{d}: {e}");
    }
    assert!(!p.join("assets").exists());
    assert!(ptoml::parse_project_dir("assets/props").is_ok());
    // The same rule applies to a hand-written assets.toml.
    let t = fs::read_to_string(p.join("assets.toml")).unwrap();
    fs::write(
        p.join("assets.toml"),
        format!("{t}\n[[asset]]\nid = \"{A}\"\ndest = \"assets/.gitattributes\"\n"),
    )
    .unwrap();
    assert!(ptoml::read(&p.join("assets.toml")).is_err());
}

#[test]
fn n5_a_rolled_back_run_removes_the_folders_it_created_and_only_those() {
    let env = Env::new();
    let packs = env.dir("fake");
    let mut f = Fake::new(&packs);
    f.put(
        A,
        &[
            (Role::Rep, "X/a.gltf", "GA"),
            (Role::Companion, "X/z.bin", "ZZ"),
        ],
    );
    let p = env.project("n5b", false);
    fs::create_dir_all(p.join("assets")).unwrap(); // exists before the run: stays
                                                   // The pack file behind the second copy changes after resolution: the run fails half-way.
    struct Late(Fake);
    impl Source for Late {
        fn resolve_asset(&self, s: &str, fm: Option<&str>) -> Result<ResolvedAsset, CatalogError> {
            let r = self.0.resolve_asset(s, fm);
            fs::write(self.0.root.join("pk/X/z.bin"), "CHANGED").unwrap();
            r
        }
        fn commit_allowed(&self, p: &str) -> Result<bool, CatalogError> {
            self.0.commit_allowed(p)
        }
        fn locate(&self, p: &str, s: &RelPath) -> Result<Option<PathBuf>, CatalogError> {
            self.0.locate(p, s)
        }
    }
    let e = sync::import_local(&Late(f), &req(&p, &[A], Some("assets/new/deep"), false))
        .unwrap_err()
        .to_string();
    assert!(e.contains("rolled back"), "{e}");
    assert!(p.join("assets").is_dir());
    assert!(
        !p.join("assets/new").exists(),
        "created and left empty: removed"
    );
    assert!(!p.join("assets.lock").exists());
}

#[cfg(unix)]
#[test]
fn n5_a_failed_import_names_the_path_it_failed_on() {
    use std::os::unix::fs::PermissionsExt;
    let env = Env::new();
    let packs = env.dir("fake");
    let mut f = Fake::new(&packs);
    f.put(A, &[(Role::Rep, "X/a.gltf", "GA")]);
    let p = env.project("n5c", false);
    let locked = p.join("assets");
    fs::create_dir_all(&locked).unwrap();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o555)).unwrap();
    if fs::write(locked.join("probe"), "x").is_ok() {
        // Running as root: permissions do not apply.
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
        return;
    }
    let e = sync::import_local(&f, &req(&p, &[A], None, false))
        .unwrap_err()
        .to_string();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(e.contains("assets/vendor"), "the error names the path: {e}");
}

#[test]
fn n5_project_lock_refusal_says_project_not_catalog() {
    let env = Env::new();
    let packs = env.dir("fake");
    let mut f = Fake::new(&packs);
    f.put(A, &[(Role::Rep, "X/a.gltf", "GA")]);
    let p = env.project("n5d", false);
    fs::create_dir_all(p.join(".assetarium")).unwrap();
    let held = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(p.join(".assetarium/lock"))
        .unwrap();
    held.lock().unwrap();
    let e = sync::import_local(&f, &req(&p, &[A], None, false))
        .unwrap_err()
        .to_string();
    assert!(e.contains("project is locked by another writer"), "{e}");
    assert!(!e.contains("catalog"), "{e}");
}
