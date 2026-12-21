//! WP-16: ingest (`pack add`, `pack locate`), the reader (refresh, roots reload), show and resolve.
//! Everything runs on a fixture pack built in a tempdir; the asset folders are never touched.

#[path = "fixtures/wp16/pack.rs"]
mod pack;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use asset_catalog::config::{Config, Flags};
use asset_catalog::ingest::{self, PackAddRequest};
use asset_catalog::reader::{self, CatalogReader, ScanRequest};
use asset_catalog::resolve::pick_format;
use asset_catalog::CatalogError;
use asset_core::clock::FixedClock;
use asset_core::id::IdMinter;
use asset_core::paths;
use asset_core::search::catalog::{Level, SearchRequest};
use asset_core::types::PackId;

const CLOCK: &str = "2026-01-01T00:00:00Z";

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
    fn req(&self, pack: &str, from: &Path) -> PackAddRequest {
        PackAddRequest {
            pack: pack.parse().unwrap(),
            from: from.to_path_buf(),
            version: "1.0.0".parse().unwrap(),
            title: Some(format!("{pack} title")),
            publisher: None,
            license: Some("CC0-1.0".into()),
            rules: None,
            sha256: false,
            ignore: vec![],
        }
    }
    fn add(&self, pack: &str, from: &Path, seed: u64) -> Result<(), CatalogError> {
        ingest::pack_add_with(
            &self.cfg,
            &self.req(pack, from),
            &FixedClock(CLOCK.into()),
            &mut IdMinter::seeded(seed),
        )
        .map(|_| ())
    }
    fn catalog(&self) -> &Path {
        self.cfg.catalog.as_deref().unwrap()
    }
}

fn fixture(env: &Env) -> PathBuf {
    let d = env.dir("src/fixture");
    pack::write_pack(&d);
    d
}

fn tree(root: &Path) -> Vec<String> {
    let mut v = Vec::new();
    fn go(base: &Path, p: &Path, v: &mut Vec<String>) {
        let mut rd: Vec<_> = fs::read_dir(p)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        rd.sort();
        for e in rd {
            let rel = e.strip_prefix(base).unwrap().display().to_string();
            if e.is_dir() {
                v.push(format!("{rel}/"));
                go(base, &e, v);
            } else {
                v.push(format!("{rel} {}", fs::metadata(&e).unwrap().len()));
            }
        }
    }
    go(root, root, &mut v);
    v
}

#[test]
fn pack_add_builds_the_catalog_and_never_writes_into_the_pack() {
    let env = Env::new();
    let src = fixture(&env);
    let before = tree(&src);
    let r = ingest::pack_add_with(
        &env.cfg,
        &env.req("fixture", &src),
        &FixedClock(CLOCK.into()),
        &mut IdMinter::seeded(7),
    )
    .unwrap();
    assert_eq!(r.files, 10);
    assert_eq!(r.assets, 4); // banner, torch, stone, License.txt
    assert_eq!(r.ignored, 1);
    assert_eq!((r.unindexable, r.unreadable), (0, 0));
    assert_eq!(tree(&src), before, "the pack folder is untouched (I5)");
    let p = env.catalog().join("packs/fixture");
    for f in [
        "pack.yaml",
        "assets.ndjson",
        "releases/1.0.0.manifest.ndjson",
    ] {
        assert!(p.join(f).is_file(), "{f}");
    }
    assert!(env.catalog().join(".gitignore").is_file());
    // I2: no absolute path in any committed catalog file.
    let tmp_str = env.tmp.path().canonicalize().unwrap().display().to_string();
    for rel in tree(env.catalog()) {
        let name = rel.split(' ').next().unwrap();
        let path = env.catalog().join(name);
        if path.is_file() && name != ".assetarium.lock" {
            let text = fs::read_to_string(&path).unwrap();
            assert!(!text.contains(&tmp_str), "{name} holds an absolute path");
        }
    }
    // The root went to roots.toml only.
    // Compare the decoded path, independent of TOML quoting and Windows separators.
    let roots = paths::Roots::load(&env.cfg.roots).unwrap();
    assert_eq!(roots.root(&"fixture".parse().unwrap()).unwrap(), src);
}

#[test]
fn pack_add_is_reproducible_with_a_seed_and_a_fixed_clock() {
    let a = Env::new();
    let b = Env::new();
    let (sa, sb) = (fixture(&a), fixture(&b));
    a.add("fixture", &sa, 42).unwrap();
    b.add("fixture", &sb, 42).unwrap();
    for f in [
        "assets.ndjson",
        "releases/1.0.0.manifest.ndjson",
        "pack.yaml",
    ] {
        let x = fs::read(a.catalog().join("packs/fixture").join(f)).unwrap();
        let y = fs::read(b.catalog().join("packs/fixture").join(f)).unwrap();
        assert_eq!(x, y, "{f}");
    }
    let c = Env::new();
    let sc = fixture(&c);
    c.add("fixture", &sc, 43).unwrap();
    assert_ne!(
        fs::read(a.catalog().join("packs/fixture/assets.ndjson")).unwrap(),
        fs::read(c.catalog().join("packs/fixture/assets.ndjson")).unwrap()
    );
}

#[test]
fn pack_add_twice_is_refused() {
    let env = Env::new();
    let src = fixture(&env);
    env.add("fixture", &src, 1).unwrap();
    let err = env.add("fixture", &src, 1).unwrap_err();
    assert!(matches!(err, CatalogError::Denied(_)), "{err}");
}

#[test]
fn a_catalog_inside_a_pack_root_is_refused_and_nothing_is_written() {
    let env = Env::new();
    let src = fixture(&env);
    let inner = src.join("catalog-inside");
    let flags = Flags {
        catalog: Some(inner.clone()),
        index: env.cfg.index.clone().into(),
        roots: env.cfg.roots.clone().into(),
    };
    let cfg = Config::resolve_with(&flags, &env.cfg.data_dir, &|_| None).unwrap();
    let before = tree(&src);
    let err = ingest::pack_add_with(
        &cfg,
        &env.req("fixture", &src),
        &FixedClock(CLOCK.into()),
        &mut IdMinter::seeded(1),
    )
    .unwrap_err();
    assert!(matches!(err, CatalogError::Denied(_)), "{err}");
    // Not even the catalog folder was created inside the pack.
    assert_eq!(tree(&src), before);
    assert!(!inner.exists());
}

#[test]
fn a_second_pack_cannot_reuse_ids_or_handles() {
    let env = Env::new();
    let s1 = fixture(&env);
    env.add("fixture", &s1, 5).unwrap();
    let s2 = env.dir("src/other");
    pack::write_pack(&s2);
    // Same seed, same content: the minter would repeat every ID if it did not check the catalog.
    env.add("other", &s2, 5).unwrap();
    let a = fs::read_to_string(env.catalog().join("packs/fixture/assets.ndjson")).unwrap();
    let b = fs::read_to_string(env.catalog().join("packs/other/assets.ndjson")).unwrap();
    let ids = |t: &str| -> Vec<String> {
        t.lines()
            .skip(1)
            .map(|l| {
                serde_json::from_str::<serde_json::Value>(l).unwrap()["id"]
                    .as_str()
                    .unwrap()
                    .to_owned()
            })
            .collect()
    };
    let (ia, ib) = (ids(&a), ids(&b));
    assert!(ia.iter().all(|i| !ib.contains(i)));
    let doc = reader::doctor(&env.cfg).unwrap();
    assert!(doc.is_clean(), "{:?}", doc.problems);
}

#[test]
fn a_flag_that_contradicts_pack_yaml_is_a_usage_error_and_an_authored_yaml_is_kept() {
    let env = Env::new();
    let src = fixture(&env);
    let yaml = env.catalog().join("packs/fixture/pack.yaml");
    fs::create_dir_all(yaml.parent().unwrap()).unwrap();
    fs::write(
        &yaml,
        "assetarium: 1\npack: fixture\ntitle: Authored Title\nmystery_key: 1\nhashes:\n- blake3\n",
    )
    .unwrap();
    let mut req = env.req("fixture", &src);
    req.title = Some("Other".into());
    let err = ingest::pack_add_with(
        &env.cfg,
        &req,
        &FixedClock(CLOCK.into()),
        &mut IdMinter::seeded(1),
    )
    .unwrap_err();
    assert!(matches!(err, CatalogError::Invalid(_)), "{err}");
    req.title = Some("Authored Title".into());
    ingest::pack_add_with(
        &env.cfg,
        &req,
        &FixedClock(CLOCK.into()),
        &mut IdMinter::seeded(1),
    )
    .unwrap();
    let text = fs::read_to_string(&yaml).unwrap();
    assert!(
        text.contains("Authored Title") && text.contains("mystery_key"),
        "{text}"
    );
    assert!(
        text.contains("CC0-1.0"),
        "the empty license was filled from the flag: {text}"
    );
}

fn first_handle_and_id(r: &CatalogReader, query: &str) -> (String, String) {
    let page = r
        .search(&SearchRequest {
            query: query.into(),
            ..SearchRequest::default()
        })
        .unwrap();
    match &page.hits[0] {
        asset_catalog::dto::Hit::Asset(a) => (a.handle.clone(), a.id.clone()),
        other => panic!("{other:?}"),
    }
}

#[test]
fn reader_refresh_makes_a_catalog_change_visible() {
    let env = Env::new();
    let s1 = fixture(&env);
    env.add("fixture", &s1, 1).unwrap();
    let r = CatalogReader::open_with_interval(&env.cfg, Duration::ZERO).unwrap();
    let total = |r: &CatalogReader| r.search(&SearchRequest::default()).unwrap().total;
    assert_eq!(total(&r), 4);
    let g0 = r.generation();

    let s2 = env.dir("src/props");
    pack::write_second_pack(&s2);
    env.add("props", &s2, 2).unwrap();
    assert_eq!(total(&r), 4, "the snapshot does not move on its own");
    let rep = r.refresh().unwrap();
    assert!(rep.ran && rep.snapshot_replaced, "{rep:?}");
    assert_eq!(total(&r), 6);
    assert!(r.generation() > g0);
    // Nothing changed: no replacement.
    assert!(!r.refresh().unwrap().snapshot_replaced);
}

#[test]
fn refresh_is_throttled_to_the_interval() {
    let env = Env::new();
    let s1 = fixture(&env);
    env.add("fixture", &s1, 1).unwrap();
    let r = CatalogReader::open(&env.cfg).unwrap(); // 2 s interval
    assert!(!r.refresh().unwrap().ran, "just opened: throttled");
    assert!(r.refresh_now().unwrap().ran);
}

#[test]
fn roots_reload_when_the_mtime_changes() {
    let env = Env::new();
    let s1 = fixture(&env);
    env.add("fixture", &s1, 1).unwrap();
    let r = CatalogReader::open_with_interval(&env.cfg, Duration::ZERO).unwrap();
    let pack: PackId = "fixture".parse().unwrap();
    assert_eq!(r.roots().root(&pack).unwrap(), s1.as_path());
    assert!(!r.refresh().unwrap().roots_reloaded);

    let moved = env.dir("elsewhere/fixture");
    std::thread::sleep(Duration::from_millis(50)); // mtime granularity
    paths::set_root(&env.cfg.roots, &pack, &moved).unwrap();
    let rep = r.refresh().unwrap();
    assert!(rep.roots_reloaded, "{rep:?}");
    assert_eq!(r.roots().root(&pack).unwrap(), moved.as_path());
    // `packs` reports availability from the live roots.
    assert!(r.packs().unwrap()[0].available);
}

#[test]
fn show_resolve_and_old_handles() {
    let env = Env::new();
    let src = fixture(&env);
    env.add("fixture", &src, 3).unwrap();
    let r = CatalogReader::open_with_interval(&env.cfg, Duration::ZERO).unwrap();
    let (handle, id) = first_handle_and_id(&r, "banner");
    assert_eq!(handle, "fixture/dungeon/banner");

    let d = r.asset(&handle).unwrap();
    assert_eq!(d.id, id);
    assert_eq!(
        d.reps.iter().map(|x| x.format.as_str()).collect::<Vec<_>>(),
        ["gltf", "obj"]
    );
    assert_eq!(d.companions["gltf"].len(), 2);
    assert_eq!(d.license.as_deref(), Some("CC0-1.0"));
    assert!(d.redirected_from.is_none());
    assert_eq!(r.asset(&id).unwrap().handle, handle);

    // Default format order: gltf wins over obj.
    let res = r.resolve_files(&id, None, true).unwrap();
    assert_eq!(res.format, "gltf");
    assert_eq!(res.files.len(), 3);
    assert!(res
        .files
        .iter()
        .all(|f| f.exists && f.hash_ok == Some(true)));
    assert_eq!(res.files[0].role, "representation");
    assert!(res.files[0].abs.ends_with("banner.gltf"));
    let obj = r.resolve_files(&id, Some("obj"), false).unwrap();
    assert_eq!(obj.format, "obj");
    assert!(obj.files.iter().all(|f| f.hash_ok.is_none()));
    assert!(matches!(
        r.resolve_files(&id, Some("fbx"), false),
        Err(CatalogError::NotFound(_))
    ));

    // A missing file is reported, not an error; a changed one fails verification.
    fs::remove_file(src.join("Dungeon/gltf/banner.bin")).unwrap();
    fs::write(src.join("Dungeon/gltf/banner_tex.png"), "tampered").unwrap();
    let res = r.resolve_files(&id, None, true).unwrap();
    let by = |rel: &str| {
        res.files
            .iter()
            .find(|f| f.rel.ends_with(rel))
            .unwrap()
            .clone()
    };
    assert!(!by("banner.bin").exists);
    assert_eq!(by("banner.bin").hash_ok, Some(false));
    assert!(by("banner_tex.png").exists);
    assert_eq!(by("banner_tex.png").hash_ok, Some(false));
    assert_eq!(by("banner.gltf").hash_ok, Some(true));

    // Unknown ID or handle: nothing found. Malformed: usage error.
    assert!(matches!(
        r.asset("ast_00000000"),
        Err(CatalogError::NotFound(_))
    ));
    assert!(matches!(
        r.asset("fixture/dungeon/nope"),
        Err(CatalogError::NotFound(_))
    ));
    assert!(matches!(
        r.asset("Not A Handle"),
        Err(CatalogError::Invalid(_))
    ));
}

/// Rewrite one ledger line (test only): the committed catalog is edited by hand to build states
/// that need a second release, which `pack update` (Phase 3) will produce for real.
fn edit_ledger(env: &Env, pack: &str, f: impl Fn(&mut serde_json::Value)) {
    let path = env.catalog().join(format!("packs/{pack}/assets.ndjson"));
    let text = fs::read_to_string(&path).unwrap();
    let mut out = String::new();
    for (i, l) in text.lines().enumerate() {
        let mut v: serde_json::Value = serde_json::from_str(l).unwrap();
        if i > 0 || l.contains("\"$ledger\"") {
            f(&mut v);
        }
        out.push_str(&serde_json::to_string(&v).unwrap());
        out.push('\n');
    }
    fs::write(&path, out).unwrap();
}

#[test]
fn an_old_handle_redirects_and_a_tombstoned_asset_shows_its_last_files() {
    let env = Env::new();
    let src = fixture(&env);
    env.add("fixture", &src, 3).unwrap();
    edit_ledger(&env, "fixture", |v| {
        if v["handle"] == "fixture/dungeon/banner" {
            v["handle"] = "fixture/dungeon/banner-v2".into();
            v["old_handles"] = serde_json::json!(["fixture/dungeon/banner"]);
        }
        if v["handle"] == "fixture/dungeon/torch" {
            v["status"] = "tombstoned".into();
        }
        if v.get("$ledger").is_some() {
            v["active"] = 3.into();
            v["tombstoned"] = 1.into();
        }
    });
    let r = CatalogReader::open_with_interval(&env.cfg, Duration::ZERO).unwrap();
    let d = r.asset("fixture/dungeon/banner").unwrap();
    assert_eq!(d.handle, "fixture/dungeon/banner-v2");
    assert_eq!(d.redirected_from.as_deref(), Some("fixture/dungeon/banner"));
    let res = r
        .resolve_files("fixture/dungeon/banner", None, false)
        .unwrap();
    assert_eq!(
        res.redirected_from.as_deref(),
        Some("fixture/dungeon/banner")
    );
    assert!(r
        .asset("fixture/dungeon/banner-v2")
        .unwrap()
        .redirected_from
        .is_none());

    let t = r.asset("fixture/dungeon/torch").unwrap();
    assert_eq!(t.status, "tombstoned");
    assert_eq!(t.reps[0].path, "Dungeon/gltf/torch.gltf");
    assert!(t.reps[0].size.is_none());
    assert!(matches!(
        r.resolve_files("fixture/dungeon/torch", None, false),
        Err(CatalogError::NotFound(_))
    ));
}

#[test]
fn pack_locate_verifies_a_sample_then_writes_the_root() {
    let env = Env::new();
    let src = fixture(&env);
    env.add("fixture", &src, 1).unwrap();
    let pack: PackId = "fixture".parse().unwrap();

    // A copy of the pack in another place, as on a second machine.
    let copy = env.dir("machine2/fixture");
    pack::write_pack(&copy);
    let ok = ingest::pack_locate(&env.cfg, &pack, &copy).unwrap();
    assert_eq!(ok.verified, 10);
    assert_eq!(ok.root, paths::display_path(&copy));
    let roots = paths::Roots::load(&env.cfg.roots).unwrap();
    assert_eq!(roots.root(&pack).unwrap(), copy.as_path());

    // Tampered: same size, different content. Refused; roots.toml keeps the good root.
    let bad = env.dir("machine3/fixture");
    pack::write_pack(&bad);
    fs::write(bad.join("Dungeon/gltf/banner.bin"), "BIN9").unwrap();
    let err = ingest::pack_locate(&env.cfg, &pack, &bad).unwrap_err();
    assert!(matches!(err, CatalogError::Denied(_)), "{err}");
    let roots = paths::Roots::load(&env.cfg.roots).unwrap();
    assert_eq!(roots.root(&pack).unwrap(), copy.as_path());

    // Missing files and a pack the catalog does not have.
    let empty = env.dir("machine4/fixture");
    assert!(matches!(
        ingest::pack_locate(&env.cfg, &pack, &empty),
        Err(CatalogError::Denied(_))
    ));
    assert!(matches!(
        ingest::pack_locate(&env.cfg, &"nothere".parse().unwrap(), &copy),
        Err(CatalogError::NotFound(_))
    ));
    // The catalog folder is never a valid pack root.
    assert!(matches!(
        ingest::pack_locate(&env.cfg, &pack, env.tmp.path()),
        Err(CatalogError::Denied(_))
    ));
}

#[test]
fn locate_sample_is_deterministic_and_capped() {
    use asset_core::manifest::Manifest;
    let env = Env::new();
    let src = fixture(&env);
    env.add("fixture", &src, 1).unwrap();
    let m = Manifest::read(
        &env.catalog()
            .join("packs/fixture/releases/1.0.0.manifest.ndjson"),
    )
    .unwrap();
    let a = ingest::locate_sample(&m);
    assert_eq!(a, ingest::locate_sample(&m));
    assert_eq!(a.len(), 10);
}

#[test]
fn scan_reports_drift_for_available_packs_only() {
    let env = Env::new();
    let src = fixture(&env);
    env.add("fixture", &src, 1).unwrap();
    let clean = reader::scan(&env.cfg, &ScanRequest::default()).unwrap();
    assert!(!clean.has_drift());
    assert_eq!(clean.packs[0].files, 10);

    fs::remove_file(src.join("Dungeon/Textures/stone.png")).unwrap();
    fs::write(src.join("extra.txt"), "x").unwrap();
    fs::write(src.join("Dungeon/gltf/banner.bin"), "BIN-longer").unwrap(); // size differs
    fs::write(src.join("License.txt"), "Test license text!\n").unwrap(); // same size, new bytes
    let stat = reader::scan(&env.cfg, &ScanRequest::default()).unwrap();
    let d = stat.packs[0].drift.clone().unwrap();
    assert_eq!(
        (d.missing, d.changed, d.extra),
        (1, 1, 1),
        "stat sees sizes only"
    );
    let full = reader::scan(
        &env.cfg,
        &ScanRequest {
            verify: true,
            ..ScanRequest::default()
        },
    )
    .unwrap();
    let d = full.packs[0].drift.clone().unwrap();
    assert_eq!(
        (d.missing, d.changed, d.extra),
        (1, 2, 1),
        "verify rehashes"
    );
    assert_eq!(full.packs[0].checked.as_deref(), Some("hash"));

    // Rebuild changes the epoch but keeps the data.
    let g = full.generation;
    let rb = reader::scan(
        &env.cfg,
        &ScanRequest {
            rebuild: true,
            ..ScanRequest::default()
        },
    )
    .unwrap();
    assert!(rb.rebuilt && rb.generation >= g);

    // No root on this machine: nothing to compare.
    fs::write(&env.cfg.roots, "assetarium = 1\n").unwrap();
    let none = reader::scan(&env.cfg, &ScanRequest::default()).unwrap();
    assert!(!none.packs[0].available && none.packs[0].drift.is_none());
    assert!(!none.has_drift());
    assert!(matches!(
        reader::scan(
            &env.cfg,
            &ScanRequest {
                packs: vec!["nope".into()],
                ..Default::default()
            }
        ),
        Err(CatalogError::NotFound(_))
    ));
}

#[test]
fn doctor_finds_problems() {
    let env = Env::new();
    let src = fixture(&env);
    env.add("fixture", &src, 1).unwrap();
    let clean = reader::doctor(&env.cfg).unwrap();
    assert!(clean.is_clean(), "{:?}", clean.problems);
    assert_eq!(clean.packs[0].assets, 4);
    assert_eq!(clean.packs[0].release.as_deref(), Some("1.0.0"));

    // A pending manifest (seq above the ledger's), no root for the pack, a root for an unknown pack.
    let pdir = env.catalog().join("packs/fixture/releases");
    let m = fs::read_to_string(pdir.join("1.0.0.manifest.ndjson")).unwrap();
    fs::write(
        pdir.join("2.0.0.manifest.ndjson"),
        m.replacen(
            "\"version\":\"1.0.0\",\"seq\":1",
            "\"version\":\"2.0.0\",\"seq\":2",
            1,
        ),
    )
    .unwrap();
    fs::write(&env.cfg.roots, "assetarium = 1\n").unwrap();
    let missing = env.tmp.path().join("missing");
    paths::set_root(&env.cfg.roots, &"ghost".parse().unwrap(), &missing).unwrap();
    let d = reader::doctor(&env.cfg).unwrap();
    let codes: Vec<&str> = d.problems.iter().map(|p| p.code.as_str()).collect();
    for want in ["pending_manifest", "no_root", "root_unknown_pack"] {
        assert!(codes.contains(&want), "{want} in {codes:?}");
    }
    assert_eq!(d.packs[0].pending, 1);

    // The catalog is not configured / not a folder.
    let flags = Flags {
        catalog: Some(env.tmp.path().join("nope")),
        ..Flags::default()
    };
    let cfg = Config::resolve_with(&flags, &env.cfg.data_dir, &|_| None).unwrap();
    let d = reader::doctor(&cfg).unwrap();
    assert_eq!(d.problems[0].code, "catalog_missing");
    let cfg = Config::resolve_with(&Flags::default(), &env.cfg.data_dir, &|_| None).unwrap();
    assert_eq!(
        reader::doctor(&cfg).unwrap().problems[0].code,
        "catalog_not_configured"
    );
}

#[test]
fn search_levels_cursors_and_errors() {
    let env = Env::new();
    let src = fixture(&env);
    env.add("fixture", &src, 1).unwrap();
    let r = CatalogReader::open_with_interval(&env.cfg, Duration::ZERO).unwrap();
    let files = r
        .search(&SearchRequest {
            level: Level::Files,
            query: "png".into(),
            ..SearchRequest::default()
        })
        .unwrap();
    assert_eq!(files.total, 3);
    let p1 = r
        .search(&SearchRequest {
            limit: 1,
            ..SearchRequest::default()
        })
        .unwrap();
    assert_eq!((p1.total, p1.returned), (4, 1));
    let cur = p1.next_cursor.clone().unwrap();
    // A cursor of another search is Invalid.
    let other = r.search(&SearchRequest {
        query: "banner".into(),
        cursor: Some(cur.clone()),
        ..SearchRequest::default()
    });
    assert!(matches!(other, Err(CatalogError::Invalid(_))), "{other:?}");
    // The catalog changes: the old cursor is stale.
    let s2 = env.dir("src/props");
    pack::write_second_pack(&s2);
    env.add("props", &s2, 2).unwrap();
    r.refresh_now().unwrap();
    let stale = r.search(&SearchRequest {
        limit: 1,
        cursor: Some(cur),
        ..SearchRequest::default()
    });
    assert!(matches!(stale, Err(CatalogError::StaleCursor)), "{stale:?}");
    // Limits above 100 are clamped with a warning.
    let big = r
        .search(&SearchRequest {
            limit: 500,
            ..SearchRequest::default()
        })
        .unwrap();
    assert_eq!(big.warnings.len(), 1);
    assert_eq!(big.returned, 6);
}

#[test]
fn format_order_is_gltf_glb_fbx_obj_then_first() {
    let v = |xs: &[&str]| xs.iter().map(ToString::to_string).collect::<Vec<_>>();
    assert_eq!(
        pick_format(&v(&["obj", "fbx", "glb"]), None).unwrap(),
        "glb"
    );
    assert_eq!(pick_format(&v(&["obj", "fbx"]), None).unwrap(), "fbx");
    assert_eq!(pick_format(&v(&["png"]), None).unwrap(), "png");
    assert_eq!(pick_format(&v(&["wav", "ogg"]), None).unwrap(), "ogg");
    assert_eq!(
        pick_format(&v(&["gltf", "obj"]), Some("OBJ")).unwrap(),
        "obj"
    );
    assert!(pick_format(&[], None).is_err());
}

#[test]
fn config_precedence_flag_then_env_then_config_toml_then_default() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    let none = |_: &str| None;
    let c = Config::resolve_with(&Flags::default(), &data, &none).unwrap();
    assert!(c.catalog.is_none() && matches!(c.catalog(), Err(CatalogError::Invalid(_))));
    assert_eq!(c.index, data.join("index.sqlite3"));
    assert_eq!(c.roots, data.join("roots.toml"));
    assert_eq!(c.cache, data.join("cache.sqlite3"));
    assert!(!data.exists(), "resolving creates nothing");

    fs::create_dir_all(&data).unwrap();
    fs::write(
        data.join("config.toml"),
        "assetarium = 1\ncatalog = '/from/config'\n",
    )
    .unwrap();
    let c = Config::resolve_with(&Flags::default(), &data, &none).unwrap();
    assert_eq!(c.catalog.as_deref(), Some(Path::new("/from/config")));

    let env = |k: &str| match k {
        "ASSETARIUM_CATALOG" => Some("/from/env".to_owned()),
        "ASSETARIUM_INDEX" => Some("/env/i.sqlite3".to_owned()),
        "ASSETARIUM_ROOTS" => Some("/env/r.toml".to_owned()),
        "ASSETARIUM_LOG" => Some("debug".to_owned()),
        _ => None,
    };
    let c = Config::resolve_with(&Flags::default(), &data, &env).unwrap();
    assert_eq!(c.catalog.as_deref(), Some(Path::new("/from/env")));
    assert_eq!(c.index, Path::new("/env/i.sqlite3"));
    assert_eq!(c.roots, Path::new("/env/r.toml"));
    assert_eq!(c.cache, Path::new("/env/cache.sqlite3"));
    assert_eq!(c.log_filter.as_deref(), Some("debug"));

    let flags = Flags {
        catalog: Some("/from/flag".into()),
        index: Some("/flag/i.sqlite3".into()),
        roots: Some("/flag/r.toml".into()),
    };
    let c = Config::resolve_with(&flags, &data, &env).unwrap();
    assert_eq!(c.catalog.as_deref(), Some(Path::new("/from/flag")));
    assert_eq!(c.index, Path::new("/flag/i.sqlite3"));

    // First use creates the data folder.
    let fresh = tmp.path().join("fresh");
    let c = Config::resolve_with(&Flags::default(), &fresh, &none).unwrap();
    c.ensure_dirs().unwrap();
    assert!(fresh.is_dir());

    // A newer config.toml is refused.
    fs::write(data.join("config.toml"), "assetarium = 9\n").unwrap();
    assert!(Config::resolve_with(&Flags::default(), &data, &none).is_err());
}
