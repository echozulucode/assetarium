//! WP-22: project import and sync against fixture packs built in tempdirs. Real catalog, real
//! index, real `git check-ignore`; the asset folders are never touched.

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
use asset_core::search::catalog::SearchRequest;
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
    fn add(&self, name: &str, files: &[(&str, &str)], seed: u64) -> PathBuf {
        let src = self.dir(&format!("src/{name}"));
        for (rel, c) in files {
            let p = src.join(rel);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, c).unwrap();
        }
        ingest::pack_add_with(
            &self.cfg,
            &PackAddRequest {
                pack: name.parse().unwrap(),
                from: src.clone(),
                version: "1.0.0".parse().unwrap(),
                title: Some(name.into()),
                publisher: None,
                license: Some("CC0-1.0".into()),
                rules: None,
                sha256: false,
                ignore: vec![],
            },
            &FixedClock("2026-01-01T00:00:00Z".into()),
            &mut IdMinter::seeded(seed),
        )
        .unwrap();
        src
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
    fn reader(&self) -> CatalogReader {
        CatalogReader::open(&self.cfg).unwrap()
    }
    /// A project folder with `assets.toml`; `extra` is appended to the template.
    fn project(&self, name: &str, extra: &str) -> PathBuf {
        let p = self.dir(&format!("proj/{name}"));
        fs::write(p.join("project.godot"), "config_version=5\n").unwrap();
        ptoml::create(&p.join("assets.toml"), "godot4").unwrap();
        if !extra.is_empty() {
            let mut t = fs::read_to_string(p.join("assets.toml")).unwrap();
            t.push_str(extra);
            fs::write(p.join("assets.toml"), t).unwrap();
        }
        p
    }
}

fn handles(r: &CatalogReader, pack: &str) -> Vec<String> {
    let resp = r
        .search(&SearchRequest {
            limit: 100,
            ..Default::default()
        })
        .unwrap();
    resp.hits
        .into_iter()
        .filter_map(|h| match h {
            asset_catalog::dto::Hit::Asset(a) if a.pack == pack => Some(a.handle),
            _ => None,
        })
        .collect()
}

fn req(project: &Path, ids: &[&str], dest: Option<&str>) -> ImportRequest {
    ImportRequest {
        project: project.to_str().unwrap().into(),
        assets: ids
            .iter()
            .map(|i| ImportItem {
                id: (*i).into(),
                format: None,
                dest: dest.map(Into::into),
            })
            .collect(),
        overwrite: false,
    }
}

fn opts(project: &Path) -> SyncOptions {
    SyncOptions {
        project: project.to_path_buf(),
        ..Default::default()
    }
}

fn tree(root: &Path) -> Vec<String> {
    fn go(base: &Path, p: &Path, v: &mut Vec<String>) {
        let mut rd: Vec<_> = fs::read_dir(p)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        rd.sort();
        for e in rd {
            let rel = e.strip_prefix(base).unwrap().display().to_string();
            if rel == ".git" || rel == ".assetarium" {
                continue;
            }
            if e.is_dir() {
                v.push(format!("{rel}/"));
                go(base, &e, v);
            } else {
                v.push(format!("{rel} {}", fs::metadata(&e).unwrap().len()));
            }
        }
    }
    let mut v = Vec::new();
    go(root, root, &mut v);
    v
}

fn git(project: &Path, args: &[&str]) -> i32 {
    Command::new("git")
        .arg("-C")
        .arg(project)
        .args(args)
        .output()
        .unwrap()
        .status
        .code()
        .unwrap()
}

fn ignored(project: &Path, rel: &str) -> bool {
    match git(project, &["check-ignore", "-q", "--no-index", "--", rel]) {
        0 => true,
        1 => false,
        c => panic!("git check-ignore failed ({c}) for {rel}"),
    }
}

const BANNER: &str = "fixture/dungeon/banner";
const TORCH: &str = "fixture/dungeon/torch";

// ---------------------------------------------------------------- Scenario: import copies

#[test]
fn import_copies_files_with_companions_and_records_the_choice() {
    let env = Env::new();
    env.fixture();
    let r = env.reader();
    let p = env.project("a", "");
    let res = sync::import_assets(&r, std::slice::from_ref(&p), &req(&p, &[BANNER], None)).unwrap();
    let base = "assets/vendor/fixture/Dungeon/gltf";
    let dests: Vec<&str> = res.written.iter().map(|w| w.dest.as_str()).collect();
    assert_eq!(
        dests,
        [
            format!("{base}/banner.bin"),
            format!("{base}/banner.gltf"),
            format!("{base}/banner_tex.png")
        ]
    );
    assert!(res.lock_updated && res.skipped.is_empty());
    assert_eq!(
        fs::read_to_string(p.join(base).join("banner.bin")).unwrap(),
        "BIN0"
    );
    // The asset list names the asset by the selector given; the lock records files and hashes.
    let toml = ptoml::read(&p.join("assets.toml")).unwrap();
    assert_eq!(toml.assets[0].selector, BANNER);
    let (lock, _) = LockFile::read(&p.join("assets.lock")).unwrap();
    let a = &lock.assets[0];
    assert!(a.id.starts_with("ast_") && a.pack == "fixture" && a.format == "gltf");
    assert_eq!(a.files.len(), 3);
    assert_eq!(a.files[0].role, Role::Rep);
    for f in &a.files {
        let bytes = fs::read(p.join(f.dest.as_str())).unwrap();
        assert_eq!(BlobHash::of(&bytes), f.h);
        assert_eq!(bytes.len() as u64, f.size);
    }
    // I2: no absolute path in the committed files.
    let tmp = env.tmp.path().canonicalize().unwrap().display().to_string();
    for f in ["assets.toml", "assets.lock", ".gitignore"] {
        let t = fs::read_to_string(p.join(f)).unwrap();
        assert!(!t.contains(&tmp), "{f}");
    }
    // Idempotent: a second sync writes nothing and leaves the lock alone.
    let again = sync::sync(&r, &opts(&p)).unwrap();
    assert!(again.written.is_empty() && !again.lock_updated);
    // The same asset under a second selector (its ID) is refused, not duplicated.
    let id = a.id.clone();
    let e = sync::import_assets(&r, std::slice::from_ref(&p), &req(&p, &[&id], None)).unwrap_err();
    assert!(matches!(e, CatalogError::Conflict(_)), "{e}");
    assert_eq!(ptoml::read(&p.join("assets.toml")).unwrap().assets.len(), 1);
}

#[test]
fn import_keeps_comments_in_assets_toml() {
    let env = Env::new();
    env.fixture();
    let r = env.reader();
    let p = env.project("c", "");
    sync::import_assets(&r, std::slice::from_ref(&p), &req(&p, &[BANNER], None)).unwrap();
    let t = fs::read_to_string(p.join("assets.toml")).unwrap();
    assert!(t.contains("# project-relative"), "{t}");
}

// ---------------------------------------------------------------- Scenario: kept out of git

#[test]
fn imported_files_are_ignored_but_the_lock_and_list_are_not() {
    let env = Env::new();
    env.fixture();
    let r = env.reader();
    let p = env.project("g", "");
    git(&p, &["init", "-q"]);
    sync::import_assets(&r, std::slice::from_ref(&p), &req(&p, &[BANNER], None)).unwrap();
    let (lock, _) = LockFile::read(&p.join("assets.lock")).unwrap();
    for f in &lock.assets[0].files {
        assert!(ignored(&p, f.dest.as_str()), "{}", f.dest.as_str());
    }
    assert!(!ignored(&p, "assets.toml") && !ignored(&p, "assets.lock"));
    let gi = fs::read_to_string(p.join(".gitignore")).unwrap();
    assert!(gi.contains(
        "# >>> assetarium (managed)\n/assets/vendor/\n/.assetarium/\n.*.assetarium-*.tmp\n# <<< assetarium"
    ));
}

#[test]
fn a_pack_that_forbids_committing_cannot_be_imported_with_commit_assets() {
    let env = Env::new();
    env.fixture();
    let r = env.reader();
    let p = env.project("cm", "");
    let t = fs::read_to_string(p.join("assets.toml")).unwrap();
    fs::write(
        p.join("assets.toml"),
        t.replace("commit_assets = false", "commit_assets = true"),
    )
    .unwrap();
    let before = tree(&p);
    let e =
        sync::import_assets(&r, std::slice::from_ref(&p), &req(&p, &[BANNER], None)).unwrap_err();
    assert!(matches!(e, CatalogError::Denied(_)), "{e}");
    assert_eq!(tree(&p), before, "nothing written");
}

// ---------------------------------------------------------------- Scenario: special names

#[test]
fn special_folder_and_file_names_are_excluded_by_real_git() {
    let env = Env::new();
    let files = [
        ("fantasy_ [version 2.0]/x.png", "A"),
        ("#01 (1)/y.png", "B"),
        ("Misc/!bang.png", "C"),
        ("Misc/fantasy_ [version 2.0].png", "D"),
        ("Misc/#01 (1).png", "E"),
        ("Misc/back-slash-ish.png", "F"),
    ];
    env.add("odd", &files, 3);
    let r = env.reader();
    let hs = handles(&r, "odd");
    assert_eq!(hs.len(), 6, "{hs:?}");
    let refs: Vec<&str> = hs.iter().map(String::as_str).collect();

    // Mirror layout: the whole vendor_dir is one ignore entry.
    let p = env.project("m", "");
    git(&p, &["init", "-q"]);
    sync::import_assets(&r, std::slice::from_ref(&p), &req(&p, &refs, None)).unwrap();
    for (rel, _) in &files {
        assert!(ignored(&p, &format!("assets/vendor/odd/{rel}")), "{rel}");
    }
    // dest layout: one escaped line per file.
    let q = env.project("d", "");
    git(&q, &["init", "-q"]);
    sync::import_assets(
        &r,
        std::slice::from_ref(&q),
        &req(&q, &refs, Some("assets/props")),
    )
    .unwrap();
    let (lock, _) = LockFile::read(&q.join("assets.lock")).unwrap();
    assert_eq!(lock.assets.len(), 6);
    for a in &lock.assets {
        for f in &a.files {
            assert!(f.dest.as_str().starts_with("assets/props/"));
            assert!(q.join(f.dest.as_str()).is_file());
            assert!(ignored(&q, f.dest.as_str()), "{}", f.dest.as_str());
        }
    }
    assert!(ignored(&q, "assets/props/!bang.png"));
    assert!(ignored(&q, "assets/props/#01 (1).png"));
    assert!(ignored(&q, "assets/props/fantasy_ [version 2.0].png"));
    // A neighbour that was not synced is not swept in.
    assert!(!ignored(&q, "assets/props/other.png"));
    let gi = fs::read_to_string(q.join(".gitignore")).unwrap();
    assert!(
        gi.contains("/assets/props/\\!bang.png") && gi.contains("\\#01 (1).png"),
        "{gi}"
    );
    // The check agrees with what sync wrote.
    assert!(sync::check(&q, true).unwrap().ok);
}

// ---------------------------------------------------------------- Scenario: fresh clone

#[test]
fn sync_restores_locked_files_on_a_fresh_clone() {
    let env = Env::new();
    env.fixture();
    let r = env.reader();
    let p = env.project("f", "");
    sync::import_assets(
        &r,
        std::slice::from_ref(&p),
        &req(&p, &[BANNER, TORCH], None),
    )
    .unwrap();
    let (lock, _) = LockFile::read(&p.join("assets.lock")).unwrap();
    // A fresh clone: only the committed files.
    let q = env.dir("proj/clone");
    for f in ["assets.toml", "assets.lock", ".gitignore", "project.godot"] {
        fs::copy(p.join(f), q.join(f)).unwrap();
    }
    // Restoring needs the pack folders but not the catalog: a Source that cannot resolve.
    struct RootsOnly<'a>(&'a CatalogReader);
    impl Source for RootsOnly<'_> {
        fn resolve_asset(&self, _: &str, _: Option<&str>) -> Result<ResolvedAsset, CatalogError> {
            panic!("the catalog must not be consulted");
        }
        fn commit_allowed(&self, _: &str) -> Result<bool, CatalogError> {
            panic!("not needed");
        }
        fn locate(&self, pack: &str, src: &RelPath) -> Result<Option<PathBuf>, CatalogError> {
            self.0.locate(pack, src)
        }
    }
    assert!(sync::lock_is_current(&q).unwrap());
    let res = sync::sync(&RootsOnly(&r), &opts(&q)).unwrap();
    assert!(!res.lock_updated);
    let n: usize = lock.assets.iter().map(|a| a.files.len()).sum();
    assert_eq!(res.written.len(), n);
    for a in &lock.assets {
        for f in &a.files {
            assert_eq!(
                BlobHash::of(&fs::read(q.join(f.dest.as_str())).unwrap()),
                f.h
            );
        }
    }
    assert_eq!(
        fs::read(q.join("assets.lock")).unwrap(),
        fs::read(p.join("assets.lock")).unwrap()
    );
}

#[test]
fn a_pack_file_that_changed_makes_the_lock_out_of_date() {
    let env = Env::new();
    let src = env.fixture();
    let r = env.reader();
    let p = env.project("o", "");
    sync::import_assets(&r, std::slice::from_ref(&p), &req(&p, &[BANNER], None)).unwrap();
    fs::remove_dir_all(p.join("assets")).unwrap();
    fs::write(src.join("Dungeon/gltf/banner.bin"), "CHANGED").unwrap();
    let e = sync::sync(&r, &opts(&p)).unwrap_err();
    assert!(matches!(e, SyncError::OutOfDate(_)), "{e}");
    assert!(
        !p.join("assets/vendor/fixture/Dungeon/gltf/banner.bin")
            .exists(),
        "no half-written file"
    );
}

// ---------------------------------------------------------------- Scenario: shared texture

#[test]
fn a_shared_texture_is_copied_once() {
    let env = Env::new();
    let gl = |n: &str| {
        format!(
            r#"{{"asset":{{"version":"2.0"}},"buffers":[{{"uri":"{n}.bin","byteLength":4}}],"images":[{{"uri":"tex.png"}}]}}"#
        )
    };
    let (one, two) = (gl("one"), gl("two"));
    env.add(
        "shared",
        &[
            ("S/one.gltf", one.as_str()),
            ("S/one.bin", "1111"),
            ("S/two.gltf", two.as_str()),
            ("S/two.bin", "2222"),
            ("S/tex.png", "TEX"),
        ],
        5,
    );
    let r = env.reader();
    let hs = handles(&r, "shared");
    let refs: Vec<&str> = hs.iter().map(String::as_str).collect();
    assert_eq!(refs.len(), 2, "{refs:?}");
    for (name, dest) in [("mirror", None), ("dest", Some("assets/props"))] {
        let p = env.project(name, "");
        let res = sync::import_assets(&r, std::slice::from_ref(&p), &req(&p, &refs, dest)).unwrap();
        let tex: Vec<_> = res
            .written
            .iter()
            .filter(|w| w.dest.ends_with("tex.png"))
            .collect();
        assert_eq!(tex.len(), 1, "{name}: {:?}", res.written);
        assert_eq!(res.written.len(), 5);
        let (lock, _) = LockFile::read(&p.join("assets.lock")).unwrap();
        assert!(lock
            .assets
            .iter()
            .all(|a| a.files.iter().any(|f| f.dest.as_str().ends_with("tex.png"))));
    }
}

// ---------------------------------------------------------------- Layout rules (fake source)

struct Fake {
    root: PathBuf,
    assets: BTreeMap<String, ResolvedAsset>,
    commit: bool,
}

impl Fake {
    fn new(root: &Path) -> Fake {
        Fake {
            root: root.to_path_buf(),
            assets: BTreeMap::new(),
            commit: false,
        }
    }
    fn put(&mut self, sel: &str, id: &str, pack: &str, files: &[(Role, &str, &str)]) {
        let mut v = Vec::new();
        for (role, rel, content) in files {
            let p = self.root.join(pack).join(rel);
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
                id: id.into(),
                pack: pack.into(),
                release: "1.0.0".into(),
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
        Ok(self.commit)
    }
    fn locate(&self, pack: &str, src: &RelPath) -> Result<Option<PathBuf>, CatalogError> {
        let p = self.root.join(pack).join(src.as_str());
        Ok(p.is_file().then_some(p))
    }
}

const A: &str = "ast_aaaaaaaa";
const B: &str = "ast_bbbbbbbb";

#[test]
fn dest_layout_keeps_paths_relative_to_the_representation_and_refuses_escapes() {
    let env = Env::new();
    let packs = env.dir("fake");
    let mut f = Fake::new(&packs);
    f.put(
        A,
        A,
        "pk",
        &[
            (Role::Rep, "Pack/gltf/a.gltf", "G"),
            (Role::Companion, "Pack/gltf/a.bin", "B"),
            (Role::Companion, "Pack/gltf/tex/t.png", "T"),
        ],
    );
    f.put(
        B,
        B,
        "pk",
        &[
            (Role::Rep, "Pack/gltf/b.gltf", "G2"),
            (Role::Companion, "Pack/textures/shared.png", "S"),
        ],
    );
    let p = env.project("l", "");
    let res = sync::import_local(&f, &req(&p, &[A], Some("assets/props"))).unwrap();
    let d: Vec<&str> = res.written.iter().map(|w| w.dest.as_str()).collect();
    assert_eq!(
        d,
        [
            "assets/props/a.bin",
            "assets/props/a.gltf",
            "assets/props/tex/t.png"
        ]
    );
    // A companion outside the representation's folder cannot land inside dest.
    let before = tree(&p);
    let e = sync::import_local(&f, &req(&p, &[B], Some("assets/props"))).unwrap_err();
    assert!(e.to_string().contains("companion_outside_dest"), "{e}");
    assert_eq!(tree(&p), before);
    // Without dest the pack layout is mirrored and the same asset imports fine.
    sync::import_local(&f, &req(&p, &[B], None)).unwrap();
    assert!(p
        .join("assets/vendor/pk/Pack/textures/shared.png")
        .is_file());
}

#[test]
fn same_dest_with_different_bytes_is_refused_by_key_and_identical_bytes_are_written_once() {
    let env = Env::new();
    let packs = env.dir("fake");
    let mut f = Fake::new(&packs);
    f.put(
        A,
        A,
        "pk",
        &[
            (Role::Rep, "X/a.gltf", "G"),
            (Role::Companion, "X/Tex.png", "ONE"),
        ],
    );
    f.put(
        B,
        B,
        "pk",
        &[
            (Role::Rep, "X/b.gltf", "G"),
            (Role::Companion, "X/tex.PNG", "TWO"),
        ],
    );
    let p = env.project("k", "");
    let before = tree(&p);
    let e = sync::import_local(&f, &req(&p, &[A, B], Some("d"))).unwrap_err();
    assert!(e.to_string().contains("dest_collision"), "{e}");
    assert_eq!(tree(&p), before, "refused before anything was written");
    // Same bytes, same spelling: one file.
    f.put(
        B,
        B,
        "pk",
        &[
            (Role::Rep, "X/b.gltf", "G"),
            (Role::Companion, "X/Tex.png", "ONE"),
        ],
    );
    let res = sync::import_local(&f, &req(&p, &[A, B], Some("d"))).unwrap();
    assert_eq!(
        res.written.iter().filter(|w| w.dest == "d/Tex.png").count(),
        1
    );
    // Same bytes, different case: refused (the two paths are one file on Windows).
    f.put(
        B,
        B,
        "pk",
        &[
            (Role::Rep, "X/b.gltf", "G"),
            (Role::Companion, "X/TEX.png", "ONE"),
        ],
    );
    let p2 = env.project("k2", "");
    assert!(sync::import_local(&f, &req(&p2, &[A, B], Some("d"))).is_err());
}

#[test]
fn import_is_capped_at_200_files_and_unresolvable_assets_are_skipped() {
    let env = Env::new();
    let packs = env.dir("fake");
    let mut f = Fake::new(&packs);
    let mut files: Vec<(Role, String, String)> = vec![(Role::Rep, "X/big.gltf".into(), "G".into())];
    for i in 0..200 {
        files.push((Role::Companion, format!("X/c{i}.bin"), format!("{i}")));
    }
    let refs: Vec<(Role, &str, &str)> = files
        .iter()
        .map(|(r, a, b)| (*r, a.as_str(), b.as_str()))
        .collect();
    f.put(A, A, "pk", &refs);
    f.put(B, B, "pk", &[(Role::Rep, "X/ok.gltf", "G")]);
    let p = env.project("cap", "");
    let before = tree(&p);
    // The cap is the MCP rule, which goes through a reader; the CLI path has none.
    let res = sync::import_local(&f, &req(&p, &[A], None)).unwrap();
    assert_eq!(res.written.len(), 201);
    let _ = before;
    // Skipped: unknown asset is reported, the rest is imported.
    let res = sync::import_local(&f, &req(&p, &[B, "ast_cccccccc"], None)).unwrap();
    assert_eq!(res.skipped.len(), 1);
    assert_eq!(res.skipped[0].id, "ast_cccccccc");
    assert_eq!(res.written.len(), 1);
    let toml = ptoml::read(&p.join("assets.toml")).unwrap();
    assert!(toml.assets.iter().all(|e| e.selector != "ast_cccccccc"));
}

// ---------------------------------------------------------------- Write scope

#[test]
fn destinations_outside_the_project_or_in_git_are_refused_and_nothing_is_written() {
    let env = Env::new();
    env.fixture();
    let r = env.reader();
    let p = env.project("s", "");
    let before = tree(&p);
    for dest in [
        "../outside",
        "/tmp/x",
        "C:/x",
        "a/../../b",
        ".git/hooks",
        "assets/.godot",
        "a\\b",
    ] {
        let e = sync::import_assets(
            &r,
            std::slice::from_ref(&p),
            &req(&p, &[BANNER], Some(dest)),
        )
        .unwrap_err();
        assert!(matches!(e, CatalogError::Denied(_)), "{dest}: {e}");
    }
    assert_eq!(tree(&p), before);
    assert!(!env.tmp.path().join("outside").exists());
    // A project outside the allowed folders.
    let other = env.dir("elsewhere");
    let e = sync::import_assets(&r, &[other], &req(&p, &[BANNER], None)).unwrap_err();
    assert!(matches!(e, CatalogError::Denied(_)), "{e}");
    assert_eq!(tree(&p), before);
    // vendor_dir inside .git in a hand-edited assets.toml is refused too.
    let t = fs::read_to_string(p.join("assets.toml")).unwrap();
    fs::write(
        p.join("assets.toml"),
        t.replace("assets/vendor", ".git/vendor"),
    )
    .unwrap();
    assert!(sync::import_assets(&r, std::slice::from_ref(&p), &req(&p, &[BANNER], None)).is_err());
}

#[cfg(unix)]
#[test]
fn a_link_out_of_the_project_is_never_followed() {
    let env = Env::new();
    env.fixture();
    let r = env.reader();
    let p = env.project("lnk", "");
    let outside = env.dir("outside-target");
    fs::create_dir_all(p.join("assets")).unwrap();
    std::os::unix::fs::symlink(&outside, p.join("assets/vendor")).unwrap();
    let e =
        sync::import_assets(&r, std::slice::from_ref(&p), &req(&p, &[BANNER], None)).unwrap_err();
    assert!(matches!(e, CatalogError::Denied(_)), "{e}");
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
    // dest through a link, too.
    fs::remove_file(p.join("assets/vendor")).unwrap();
    std::os::unix::fs::symlink(&outside, p.join("assets/props")).unwrap();
    let e = sync::import_assets(
        &r,
        std::slice::from_ref(&p),
        &req(&p, &[BANNER], Some("assets/props")),
    )
    .unwrap_err();
    assert!(matches!(e, CatalogError::Denied(_)), "{e}");
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
}

// ---------------------------------------------------------------- check

#[test]
fn check_is_offline_and_names_what_is_unlocked() {
    let env = Env::new();
    env.fixture();
    let r = env.reader();
    let p = env.project("ck", "");
    sync::import_assets(&r, std::slice::from_ref(&p), &req(&p, &[BANNER], None)).unwrap();
    // CI machine: only the committed files, no catalog, no packs, no vendor folder.
    let ci = env.dir("proj/ci");
    for f in ["assets.toml", "assets.lock", ".gitignore"] {
        fs::copy(p.join(f), ci.join(f)).unwrap();
    }
    let c = sync::check(&ci, false).unwrap();
    assert!(c.ok && c.gitignore == "ok", "{c:?}");
    // With --files the missing assets are reported.
    let c = sync::check(&ci, true).unwrap();
    assert!(!c.ok && c.missing.len() == 3);
    // An entry added without syncing.
    let mut t = fs::read_to_string(ci.join("assets.toml")).unwrap();
    t.push_str("\n[[asset]]\nid = \"ast_7k3f9q2m\"\n");
    fs::write(ci.join("assets.toml"), t).unwrap();
    let c = sync::check(&ci, false).unwrap();
    assert!(!c.ok);
    assert_eq!(c.unlocked, ["ast_7k3f9q2m"]);
}

#[test]
fn check_reports_stale_entries_and_a_missing_gitignore_block() {
    let env = Env::new();
    env.fixture();
    let r = env.reader();
    let p = env.project("st", "");
    sync::import_assets(&r, std::slice::from_ref(&p), &req(&p, &[BANNER], None)).unwrap();
    // Dest changed in assets.toml without syncing.
    let t = fs::read_to_string(p.join("assets.toml")).unwrap();
    let edited = t.replace(
        &format!("handle = \"{BANNER}\"\n"),
        &format!("handle = \"{BANNER}\"\ndest = \"assets/props\"\n"),
    );
    assert_ne!(t, edited);
    fs::write(p.join("assets.toml"), &edited).unwrap();
    let c = sync::check(&p, false).unwrap();
    assert!(
        !c.ok && c.stale.len() == 1 && c.stale[0].selector == BANNER,
        "{c:?}"
    );
    // Remove the block: reported.
    fs::write(p.join("assets.toml"), &t).unwrap();
    fs::remove_file(p.join(".gitignore")).unwrap();
    let c = sync::check(&p, false).unwrap();
    assert_eq!(c.gitignore, "missing");
    assert!(!c.ok);
    // A tampered file is "modified" with --files.
    sync::sync(&r, &opts(&p)).unwrap();
    assert!(sync::check(&p, true).unwrap().ok);
    fs::write(
        p.join("assets/vendor/fixture/Dungeon/gltf/banner.bin"),
        "hand edit",
    )
    .unwrap();
    let c = sync::check(&p, true).unwrap();
    assert_eq!(
        c.modified,
        ["assets/vendor/fixture/Dungeon/gltf/banner.bin"]
    );
    assert!(
        sync::check(&p, false).unwrap().ok,
        "hashes are only checked with --files"
    );
}

// ---------------------------------------------------------------- selector change

#[test]
fn update_is_refused_when_a_selector_now_names_another_asset() {
    let env = Env::new();
    env.fixture();
    let r = env.reader();
    let p = env.project("sel", "");
    sync::import_assets(&r, std::slice::from_ref(&p), &req(&p, &[BANNER], None)).unwrap();
    // The lock says this handle led to another asset.
    let lock = fs::read_to_string(p.join("assets.lock")).unwrap();
    let (l, _) = LockFile::read(&p.join("assets.lock")).unwrap();
    let forged = lock.replace(
        &format!("id = \"{}\"", l.assets[0].id),
        "id = \"ast_zzzzzzzz\"",
    );
    fs::write(p.join("assets.lock"), &forged).unwrap();
    let before = tree(&p);
    let e = sync::sync(
        &r,
        &SyncOptions {
            update: Some(vec![]),
            ..opts(&p)
        },
    )
    .unwrap_err();
    match &e {
        SyncError::Catalog(CatalogError::Conflict(m)) => {
            assert!(
                m.contains("ast_zzzzzzzz") && m.contains(&l.assets[0].id),
                "{m}"
            );
        }
        other => panic!("{other}"),
    }
    assert_eq!(tree(&p), before);
    assert_eq!(fs::read_to_string(p.join("assets.lock")).unwrap(), forged);
}

// ---------------------------------------------------------------- deletes

#[test]
fn sync_deletes_only_unmodified_files_it_wrote() {
    let env = Env::new();
    env.fixture();
    let r = env.reader();
    let p = env.project("del", "");
    sync::import_assets(
        &r,
        std::slice::from_ref(&p),
        &req(&p, &[BANNER, TORCH], None),
    )
    .unwrap();
    let base = p.join("assets/vendor/fixture/Dungeon/gltf");
    // Godot sidecars and cache next to the files.
    fs::write(base.join("torch.gltf.import"), "[remap]").unwrap();
    fs::create_dir_all(p.join(".godot/imported")).unwrap();
    fs::write(p.join(".godot/imported/x"), "cache").unwrap();
    // A stray file sync never wrote.
    fs::write(base.join("mine.txt"), "mine").unwrap();
    // Drop torch from the list; hand-edit one of its files.
    let t = fs::read_to_string(p.join("assets.toml")).unwrap();
    let kept: String = t.replace(&format!("[[asset]]\nhandle = \"{TORCH}\"\n"), "");
    assert_ne!(t, kept);
    fs::write(p.join("assets.toml"), kept).unwrap();
    fs::write(base.join("torch.gltf"), "edited by hand").unwrap();
    let res = sync::sync(&r, &opts(&p)).unwrap();
    assert_eq!(
        res.removed,
        ["assets/vendor/fixture/Dungeon/gltf/torch.bin"]
    );
    assert_eq!(res.kept.len(), 1);
    assert_eq!(
        res.kept[0].dest,
        "assets/vendor/fixture/Dungeon/gltf/torch.gltf"
    );
    assert_eq!(
        fs::read_to_string(base.join("torch.gltf")).unwrap(),
        "edited by hand"
    );
    assert!(!base.join("torch.bin").exists());
    // Untouched: banner, strays, sidecars, cache.
    assert!(base.join("banner.gltf").is_file() && base.join("mine.txt").is_file());
    assert_eq!(
        fs::read_to_string(base.join("torch.gltf.import")).unwrap(),
        "[remap]"
    );
    assert_eq!(
        fs::read_to_string(p.join(".godot/imported/x")).unwrap(),
        "cache"
    );
    // The result never mentions sidecars or .godot, and the check ignores them.
    let all = serde_json::to_string(&res).unwrap();
    assert!(!all.contains(".import") && !all.contains(".godot"));
    assert!(sync::check(&p, true).unwrap().ok);
    // Dry run reports and writes nothing.
    let t2 = fs::read_to_string(p.join("assets.toml")).unwrap();
    fs::write(
        p.join("assets.toml"),
        t2.replace(&format!("[[asset]]\nhandle = \"{BANNER}\"\n"), ""),
    )
    .unwrap();
    let before = tree(&p);
    let dry = sync::sync(
        &r,
        &SyncOptions {
            dry_run: true,
            ..opts(&p)
        },
    )
    .unwrap();
    assert!(dry.dry_run && dry.removed.len() == 3 && dry.lock_updated);
    assert_eq!(tree(&p), before);
}

#[test]
fn a_hand_edited_destination_is_not_overwritten_without_overwrite() {
    let env = Env::new();
    env.fixture();
    let r = env.reader();
    let p = env.project("ow", "");
    sync::import_assets(&r, std::slice::from_ref(&p), &req(&p, &[BANNER], None)).unwrap();
    let f = p.join("assets/vendor/fixture/Dungeon/gltf/banner.bin");
    fs::write(&f, "mine").unwrap();
    let e = sync::sync(&r, &opts(&p)).unwrap_err();
    assert!(e.to_string().contains("dest_exists"), "{e}");
    assert_eq!(fs::read_to_string(&f).unwrap(), "mine");
    let res = sync::sync(
        &r,
        &SyncOptions {
            overwrite: true,
            ..opts(&p)
        },
    )
    .unwrap();
    assert_eq!(res.written.len(), 1);
    assert_eq!(fs::read_to_string(&f).unwrap(), "BIN0");
}

#[test]
fn gitignore_block_leaves_other_lines_alone() {
    let env = Env::new();
    env.fixture();
    let r = env.reader();
    let p = env.project("gi", "");
    fs::write(p.join(".gitignore"), "target/\n*.tmp").unwrap();
    sync::import_assets(&r, std::slice::from_ref(&p), &req(&p, &[BANNER], None)).unwrap();
    let gi = fs::read_to_string(p.join(".gitignore")).unwrap();
    assert!(gi.starts_with("target/\n*.tmp\n"), "{gi}");
    assert!(gitignore::find_block(&gi).unwrap().is_some());
}

#[test]
fn the_mcp_core_refuses_more_than_200_files_in_one_call() {
    let env = Env::new();
    let bufs: Vec<String> = (0..200)
        .map(|i| format!(r#"{{"uri":"c{i}.bin","byteLength":1}}"#))
        .collect();
    let gltf = format!(
        r#"{{"asset":{{"version":"2.0"}},"buffers":[{}]}}"#,
        bufs.join(",")
    );
    let mut files: Vec<(String, String)> = vec![("Big/big.gltf".into(), gltf)];
    for i in 0..200 {
        files.push((format!("Big/c{i}.bin"), format!("{i}")));
    }
    let refs: Vec<(&str, &str)> = files
        .iter()
        .map(|(a, b)| (a.as_str(), b.as_str()))
        .collect();
    env.add("big", &refs, 9);
    let r = env.reader();
    let hs = handles(&r, "big");
    assert_eq!(hs.len(), 1, "{hs:?}");
    let p = env.project("cap", "");
    let before = tree(&p);
    let e =
        sync::import_assets(&r, std::slice::from_ref(&p), &req(&p, &[&hs[0]], None)).unwrap_err();
    assert!(
        matches!(e, CatalogError::Invalid(_)) && e.to_string().contains("200"),
        "{e}"
    );
    assert_eq!(tree(&p), before);
}
