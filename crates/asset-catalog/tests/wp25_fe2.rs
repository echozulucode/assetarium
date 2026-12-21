//! WP-25: regression tests for the FE-2 findings (C1, H1, H2, M1-M4, L1-L4, D1, D2).

#[path = "fixtures/wp16/pack.rs"]
mod pack;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use asset_catalog::config::{Config, Flags};
use asset_catalog::ingest::{self, PackAddRequest};
use asset_catalog::project::lock::{LockFile, Role};
use asset_catalog::project::sync::{
    self, ImportItem, ImportRequest, ResolvedAsset, Source, SrcFile, SyncError, SyncOptions,
};
use asset_catalog::project::{gitignore, toml as ptoml};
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
    fn fixture(&self) -> PathBuf {
        let src = self.dir("src/fixture");
        pack::write_pack(&src);
        ingest::pack_add_with(
            &self.cfg,
            &PackAddRequest {
                pack: "fixture".parse().unwrap(),
                from: src.clone(),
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
        src
    }
    fn project(&self, name: &str) -> PathBuf {
        let p = self.dir(&format!("proj/{name}"));
        fs::write(p.join("project.godot"), "config_version=5\n").unwrap();
        ptoml::create(&p.join("assets.toml"), "godot4").unwrap();
        git(&p, &["init", "-q"]);
        p
    }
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

/// Every file under `assets/` (and the temp pattern) is ignored and git shows no asset file.
fn assert_all_ignored(p: &Path) {
    fn walk(b: &Path, d: &Path, out: &mut Vec<String>) {
        for e in fs::read_dir(d).unwrap().flatten() {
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
    let mut files = Vec::new();
    walk(p, &p.join("assets"), &mut files);
    for f in &files {
        assert!(ignored(p, f), "{f} is not ignored");
    }
    let status = git(p, &["status", "--porcelain", "-uall"]).1;
    for l in status.lines() {
        assert!(
            !l.contains(" assets/"),
            "git sees an asset file: {l}\n{status}"
        );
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

fn opts(p: &Path) -> SyncOptions {
    SyncOptions {
        project: p.to_path_buf(),
        ..Default::default()
    }
}

const BANNER: &str = "fixture/dungeon/banner";

fn remove_entry(p: &Path, handle: &str) {
    let t = fs::read_to_string(p.join("assets.toml")).unwrap();
    let out = t.replace(&format!("[[asset]]\nhandle = \"{handle}\"\n"), "");
    assert_ne!(t, out);
    // Drop the dest/format lines of that entry too.
    let cleaned: Vec<&str> = out
        .lines()
        .filter(|l| !l.starts_with("dest =") && !l.starts_with("format ="))
        .collect();
    fs::write(p.join("assets.toml"), cleaned.join("\n") + "\n").unwrap();
}

// ------------------------------------------------------------------------- C1 (a)-(d), H1

#[test]
fn c1_removed_dest_entry_stays_ignored_when_kept_and_is_deleted_when_unchanged() {
    let env = Env::new();
    env.fixture();
    let r = CatalogReader::open(&env.cfg).unwrap();
    let p = env.project("a");
    sync::import_assets(
        &r,
        std::slice::from_ref(&p),
        &req(&p, &[BANNER], Some("assets/props"), false),
    )
    .unwrap();
    assert_all_ignored(&p);
    // One file edited by hand; the entry is removed.
    fs::write(p.join("assets/props/banner.bin"), "mine").unwrap();
    remove_entry(&p, BANNER);
    let res = sync::sync(&r, &opts(&p)).unwrap();
    // H1: the unchanged files of a removed dest entry are deleted; the edited one is kept.
    assert!(
        res.removed.contains(&"assets/props/banner.gltf".to_owned()),
        "{res:?}"
    );
    assert!(!p.join("assets/props/banner.gltf").exists());
    assert_eq!(res.kept.len(), 1);
    assert!(p.join("assets/props/banner.bin").is_file());
    assert_all_ignored(&p);
    // And it stays ignored on the next run too (the block remembers what is still on disk).
    sync::sync(&r, &opts(&p)).unwrap();
    assert_all_ignored(&p);
    assert!(sync::check(&p, false).unwrap().ok);
}

#[test]
fn c1_changed_dest_keeps_the_old_copy_ignored_and_d1_dest_with_space_and_hash() {
    let env = Env::new();
    env.fixture();
    let r = CatalogReader::open(&env.cfg).unwrap();
    let p = env.project("b");
    // D1: the QA-2 sequence, with an edited file at the old destination.
    sync::import_assets(
        &r,
        std::slice::from_ref(&p),
        &req(&p, &[BANNER], Some("assets/ #lead"), false),
    )
    .unwrap();
    assert_all_ignored(&p);
    fs::write(p.join("assets/ #lead/banner.bin"), "mine").unwrap();
    sync::import_assets(
        &r,
        std::slice::from_ref(&p),
        &req(&p, &[BANNER], Some("assets/other"), false),
    )
    .unwrap();
    assert!(p.join("assets/ #lead/banner.bin").is_file());
    assert_all_ignored(&p);
    // A later sync cannot prove the old copies any more (the import replaced the lock and never
    // deletes): they stay where they are, ignored.
    sync::sync(&r, &opts(&p)).unwrap();
    assert!(p.join("assets/ #lead/banner.bin").is_file());
    assert_all_ignored(&p);
}

#[test]
fn c1_renamed_vendor_dir_and_last_asset_removed() {
    let env = Env::new();
    env.fixture();
    let r = CatalogReader::open(&env.cfg).unwrap();
    let p = env.project("c");
    sync::import_assets(
        &r,
        std::slice::from_ref(&p),
        &req(&p, &[BANNER], None, false),
    )
    .unwrap();
    let old = p.join("assets/vendor/fixture/Dungeon/gltf/banner.bin");
    fs::write(&old, "mine").unwrap();
    // (c) vendor_dir renamed.
    let t = fs::read_to_string(p.join("assets.toml")).unwrap();
    fs::write(
        p.join("assets.toml"),
        t.replace("assets/vendor", "assets/v2"),
    )
    .unwrap();
    sync::sync(&r, &opts(&p)).unwrap();
    assert!(p
        .join("assets/v2/fixture/Dungeon/gltf/banner.gltf")
        .is_file());
    assert!(old.is_file());
    assert_all_ignored(&p);
    // (d) the last asset removed: the block stays and the edited file is still ignored.
    remove_entry(&p, BANNER);
    sync::sync(&r, &opts(&p)).unwrap();
    assert!(old.is_file());
    let gi = fs::read_to_string(p.join(".gitignore")).unwrap();
    assert!(gi.contains("/assets/v2/") && gi.contains(gitignore::BEGIN));
    assert_all_ignored(&p);
    assert!(sync::check(&p, false).unwrap().ok);
}

#[test]
fn c1_empty_project_still_has_the_block() {
    let env = Env::new();
    let p = env.project("e");
    struct None_;
    impl Source for None_ {
        fn resolve_asset(&self, _: &str, _: Option<&str>) -> Result<ResolvedAsset, CatalogError> {
            Err(CatalogError::NotFound("x".into()))
        }
        fn commit_allowed(&self, _: &str) -> Result<bool, CatalogError> {
            Ok(false)
        }
        fn locate(&self, _: &str, _: &RelPath) -> Result<Option<PathBuf>, CatalogError> {
            Ok(None)
        }
    }
    assert_eq!(sync::check(&p, false).unwrap().gitignore, "missing");
    sync::sync(&None_, &opts(&p)).unwrap();
    assert!(sync::check(&p, false).unwrap().ok);
    assert!(ignored(&p, "assets/vendor/anything/x.png"));
    assert!(ignored(&p, "assets/vendor/.x.png.assetarium-1-2.tmp"));
    assert!(
        ignored(&p, "assets/props/.x.png.assetarium-1-2.tmp"),
        "temp files anywhere (M2)"
    );
}

// ------------------------------------------------------------------------- fake source tests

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
fn h1_files_whose_source_is_not_in_the_manifest_are_kept_not_deleted() {
    let env = Env::new();
    let packs = env.dir("fake");
    let mut f = Fake::new(&packs);
    f.put(A, &[(Role::Rep, "X/a.gltf", "G")]);
    let p = env.project("h1");
    sync::import_local(&f, &req(&p, &[A], None, false)).unwrap();
    // A forged lock names a project file as if sync had written it.
    fs::create_dir_all(p.join("src")).unwrap();
    fs::write(p.join("src/game.gd"), "extends Node").unwrap();
    let mut lock = fs::read_to_string(p.join("assets.lock")).unwrap();
    lock.push_str(&format!(
        "\n[[asset]]\nselector = \"{B}\"\nid = \"{B}\"\npack = \"pk\"\nrelease = \"1\"\nformat = \"gltf\"\nfiles = [\n  {{ role = \"rep\", src = \"X/evil.gltf\", dest = \"src/game.gd\", h = \"{}\", size = 12 }},\n]\n",
        BlobHash::of(b"extends Node")
    ));
    fs::write(p.join("assets.lock"), lock).unwrap();
    let res = sync::sync(&f, &opts(&p)).unwrap();
    assert!(p.join("src/game.gd").is_file(), "never deleted");
    assert!(res.removed.is_empty());
    assert!(res.kept.iter().any(|k| k.dest == "src/game.gd"));
    // Without a readable catalog nothing is deleted either.
    let mut f2 = Fake::new(&packs);
    f2.manifest = false;
    f2.put(A, &[(Role::Rep, "X/a.gltf", "G")]);
    let q = env.project("h1b");
    sync::import_local(&f2, &req(&q, &[A], None, false)).unwrap();
    remove_entry_id(&q, A);
    let res = sync::sync(&f2, &opts(&q)).unwrap();
    assert!(res.removed.is_empty() && res.kept.len() == 1, "{res:?}");
}

fn remove_entry_id(p: &Path, id: &str) {
    let t = fs::read_to_string(p.join("assets.toml")).unwrap();
    let out = t.replace(&format!("[[asset]]\nid = \"{id}\"\n"), "");
    assert_ne!(t, out);
    fs::write(p.join("assets.toml"), out).unwrap();
}

// ------------------------------------------------------------------------- H2

#[test]
fn h2_a_failed_run_removes_what_it_created_and_says_so() {
    let env = Env::new();
    let packs = env.dir("fake");
    let mut f = Fake::new(&packs);
    f.put(
        A,
        &[
            (Role::Rep, "X/a.gltf", "G"),
            (Role::Companion, "X/a.bin", "B"),
        ],
    );
    let p = env.project("h2");
    // The second file's source vanishes after planning: simulate with a changed byte at copy time.
    // Files are copied in dest order: a.bin first, then a.gltf; corrupt a.gltf in the pack.
    let req1 = req(&p, &[A], None, false);
    sync::import_local(&f, &req1).unwrap();
    fs::remove_dir_all(p.join("assets")).unwrap();
    fs::write(packs.join("pk/X/a.gltf"), "CHANGED").unwrap();
    let e = sync::sync(&f, &opts(&p)).unwrap_err();
    let msg = e.to_string();
    assert!(matches!(e, SyncError::OutOfDate(_)), "{msg}");
    assert!(
        msg.contains("a.bin") && msg.contains("rolled back"),
        "{msg}"
    );
    assert!(
        !p.join("assets/vendor/pk/X/a.bin").exists(),
        "created file removed"
    );
    assert!(
        fs::read_dir(p.join("assets/vendor/pk/X"))
            .map(|d| d.count())
            .unwrap_or(0)
            == 0,
        "no temp files left"
    );
    // A pre-existing identical file is not touched by the rollback.
    fs::create_dir_all(p.join("assets/vendor/pk/X")).unwrap();
    fs::write(p.join("assets/vendor/pk/X/a.bin"), "B").unwrap();
    let _ = sync::sync(&f, &opts(&p)).unwrap_err();
    assert_eq!(
        fs::read_to_string(p.join("assets/vendor/pk/X/a.bin")).unwrap(),
        "B"
    );
}

// ------------------------------------------------------------------------- M1

#[test]
fn m1_canonical_paths_through_git_or_godot_are_refused() {
    // Linux cannot make an 8.3 alias; the check works on the canonical path, which is what
    // Windows returns for `GIT~1`. A symlinked alias is refused earlier, so test the project
    // lock folder and forbidden dest names through the public API.
    let env = Env::new();
    let packs = env.dir("fake");
    let mut f = Fake::new(&packs);
    f.put(A, &[(Role::Rep, "X/a.gltf", "G")]);
    let p = env.project("m1");
    let existed = p.join(".GIT").exists();
    for d in [".GIT/x", "assets/.Godot", "assets/.git/y"] {
        let e = sync::import_local(&f, &req(&p, &[A], Some(d), false)).unwrap_err();
        assert!(
            e.to_string().contains(".git") || e.to_string().contains(".godot"),
            "{d}: {e}"
        );
    }
    assert!(!p.join(".git/x").exists());
    assert_eq!(p.join(".GIT").exists(), existed);
}

// ------------------------------------------------------------------------- M3

#[test]
fn m3_a_second_writer_waits_then_fails_locked() {
    let env = Env::new();
    let packs = env.dir("fake");
    let mut f = Fake::new(&packs);
    f.put(A, &[(Role::Rep, "X/a.gltf", "G")]);
    let p = env.project("m3");
    fs::create_dir_all(p.join(".assetarium")).unwrap();
    let held = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .read(true)
        .open(p.join(".assetarium/lock"))
        .unwrap();
    held.lock().unwrap();
    let start = std::time::Instant::now();
    let e = sync::import_local(&f, &req(&p, &[A], None, false)).unwrap_err();
    assert!(
        start.elapsed() >= std::time::Duration::from_secs(9),
        "waited"
    );
    assert!(
        matches!(e, SyncError::Catalog(CatalogError::Denied(_))),
        "{e}"
    );
    held.unlock().unwrap();
    sync::import_local(&f, &req(&p, &[A], None, false)).unwrap();
    assert!(ignored(&p, ".assetarium/lock"));
}

// ------------------------------------------------------------------------- M4, D2

#[test]
fn m4_import_overwrite_covers_only_the_requested_assets_and_deletes_only_what_it_moved() {
    let env = Env::new();
    let packs = env.dir("fake");
    let mut f = Fake::new(&packs);
    f.put(A, &[(Role::Rep, "X/a.gltf", "GA")]);
    f.put(B, &[(Role::Rep, "Y/b.gltf", "GB")]);
    let p = env.project("m4");
    sync::import_local(&f, &req(&p, &[A, B], None, false)).unwrap();
    fs::write(p.join("assets/vendor/pk/X/a.gltf"), "mine A").unwrap();
    fs::write(p.join("assets/vendor/pk/Y/b.gltf"), "mine B").unwrap();
    // Overwrite asked for B only: A is not requested, so A's edited file neither blocks the
    // import nor is touched (WP-26, N2).
    sync::import_local(&f, &req(&p, &[B], None, true)).unwrap();
    assert_eq!(
        fs::read_to_string(p.join("assets/vendor/pk/X/a.gltf")).unwrap(),
        "mine A"
    );
    assert_eq!(
        fs::read_to_string(p.join("assets/vendor/pk/Y/b.gltf")).unwrap(),
        "GB"
    );
    fs::write(p.join("assets/vendor/pk/Y/b.gltf"), "mine B").unwrap();
    // ... and asking for both replaces both.
    sync::import_local(&f, &req(&p, &[A, B], None, true)).unwrap();
    assert_eq!(
        fs::read_to_string(p.join("assets/vendor/pk/X/a.gltf")).unwrap(),
        "GA"
    );
    // WP-26 (N1): an import deletes the old unedited copy of the asset it moves (and only that).
    let r = sync::import_local(&f, &req(&p, &[A], Some("assets/props"), false)).unwrap();
    assert_eq!(r.removed, vec!["assets/vendor/pk/X/a.gltf".to_owned()]);
    assert!(!p.join("assets/vendor/pk/X/a.gltf").exists());
    assert!(p.join("assets/vendor/pk/Y/b.gltf").is_file());
    assert_all_ignored(&p);
}

#[test]
fn d2_one_edited_file_does_not_block_restoring_the_rest() {
    let env = Env::new();
    let packs = env.dir("fake");
    let mut f = Fake::new(&packs);
    f.put(
        A,
        &[
            (Role::Rep, "X/a.gltf", "GA"),
            (Role::Companion, "X/a.bin", "BA"),
        ],
    );
    let p = env.project("d2");
    sync::import_local(&f, &req(&p, &[A], None, false)).unwrap();
    fs::write(p.join("assets/vendor/pk/X/a.bin"), "mine").unwrap();
    fs::remove_file(p.join("assets/vendor/pk/X/a.gltf")).unwrap();
    let e = sync::sync(&f, &opts(&p)).unwrap_err();
    let m = e.to_string();
    assert!(
        matches!(&e, SyncError::Catalog(CatalogError::Conflict(_))),
        "{m}"
    );
    assert!(
        m.contains("a.bin") && m.contains("assetarium-cli import <id> --overwrite"),
        "{m}"
    );
    assert!(
        p.join("assets/vendor/pk/X/a.gltf").is_file(),
        "restored anyway"
    );
    assert_eq!(
        fs::read_to_string(p.join("assets/vendor/pk/X/a.bin")).unwrap(),
        "mine"
    );
}

// ------------------------------------------------------------------------- L1-L4

#[test]
fn l1_block_lines_are_case_sensitive() {
    let v = RelPath::parse("assets/vendor").unwrap();
    let c = RelPath::parse("assets/Vendor/z.png").unwrap();
    assert!(gitignore::expected_lines(&v, [&c]).contains(&"/assets/Vendor/z.png".to_owned()));
}

#[test]
fn l2_project_and_tool_file_names_are_skipped_not_copied() {
    let env = Env::new();
    let packs = env.dir("fake");
    let mut f = Fake::new(&packs);
    for (n, name) in [
        "X/.gitignore",
        "X/project.godot",
        "X/t.png.import",
        "X/.gdignore",
        "X/.gitattributes",
    ]
    .iter()
    .enumerate()
    {
        let id = format!("ast_dddddddd{n}");
        let _ = id;
        let sel = [
            "ast_ddddddd0",
            "ast_ddddddd1",
            "ast_ddddddd2",
            "ast_ddddddd3",
            "ast_ddddddd4",
        ][n];
        f.put(sel, &[(Role::Rep, name, "x")]);
    }
    let p = env.project("l2");
    let r = sync::import_local(
        &f,
        &req(
            &p,
            &[
                "ast_ddddddd0",
                "ast_ddddddd1",
                "ast_ddddddd2",
                "ast_ddddddd3",
                "ast_ddddddd4",
            ],
            None,
            false,
        ),
    )
    .unwrap();
    assert_eq!(r.skipped.len(), 5, "{r:?}");
    assert!(r.skipped[0].reason.contains("never copied"));
    assert!(r.written.is_empty());
}

#[test]
fn l3_project_must_be_absolute() {
    let env = Env::new();
    let packs = env.dir("fake");
    let f = Fake::new(&packs);
    let e = sync::import_local(&f, &req(Path::new("relative/dir"), &[A], None, false)).unwrap_err();
    assert!(
        matches!(e, SyncError::Catalog(CatalogError::Invalid(_))),
        "{e}"
    );
}

#[test]
fn l4_companions_are_capped_at_200_and_flagged() {
    let env = Env::new();
    let bufs: Vec<String> = (0..205)
        .map(|i| format!(r#"{{"uri":"c{i}.bin","byteLength":1}}"#))
        .collect();
    let gltf = format!(
        r#"{{"asset":{{"version":"2.0"}},"buffers":[{}]}}"#,
        bufs.join(",")
    );
    let src = env.dir("src/big");
    fs::write(src.join("big.gltf"), gltf).unwrap();
    for i in 0..205 {
        fs::write(src.join(format!("c{i}.bin")), format!("{i}")).unwrap();
    }
    ingest::pack_add_with(
        &env.cfg,
        &PackAddRequest {
            pack: "big".parse().unwrap(),
            from: src,
            version: "1.0.0".parse().unwrap(),
            title: None,
            publisher: None,
            license: None,
            rules: None,
            sha256: false,
            ignore: vec![],
        },
        &FixedClock("2026-01-01T00:00:00Z".into()),
        &mut IdMinter::seeded(2),
    )
    .unwrap();
    let r = CatalogReader::open(&env.cfg).unwrap();
    let hit = r
        .search(&asset_core::search::catalog::SearchRequest::default())
        .unwrap();
    let handle = match &hit.hits[0] {
        asset_catalog::dto::Hit::Asset(a) => a.handle.clone(),
        _ => panic!(),
    };
    let d = r.asset(&handle).unwrap();
    assert!(d.companions_truncated);
    assert_eq!(d.companions.values().next().unwrap().len(), 200);
    let rf = r.resolve_files(&handle, None, false).unwrap();
    assert!(rf.truncated);
    assert_eq!(rf.files.len(), 201);
    // import_assets says it is this one asset.
    let p = env.project("l4");
    let e = sync::import_assets(
        &r,
        std::slice::from_ref(&p),
        &req(&p, &[&handle], None, false),
    )
    .unwrap_err();
    assert!(e.to_string().contains("alone has"), "{e}");
    // The CLI-side import copies it all and warns nothing about count.
    let rs = sync::import_local(&r, &req(&p, &[&handle], None, false)).unwrap();
    assert_eq!(rs.written.len(), 206);
    let (lock, _) = LockFile::read(&p.join("assets.lock")).unwrap();
    assert_eq!(lock.assets[0].files.len(), 206);
}

#[test]
fn l6_long_paths_warn() {
    let env = Env::new();
    let packs = env.dir("fake");
    let mut f = Fake::new(&packs);
    let long = format!("X/{}/a.gltf", "d".repeat(170));
    f.put(A, &[(Role::Rep, &long, "G")]);
    let p = env.project("l6");
    let r = sync::import_local(&f, &req(&p, &[A], None, false)).unwrap();
    assert_eq!(r.warnings.len(), 1, "{r:?}");
    assert!(r.warnings[0].contains("200 characters"));
}
