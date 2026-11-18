//! WP-32: the project registry (`projects add|list|remove`) and impact lines (§18.8).
//! Impact is computed from hand-built changes, so these tests do not need reconcile.

#[path = "fixtures/wp32/common.rs"]
mod common;

use std::fs;

use asset_catalog::update::impact::{self, ProjectsToml};
use asset_catalog::update::report::AttentionCode;
use asset_catalog::CatalogError;
use asset_core::ledger::reconcile::{AssetChange, AssetStatus};
use asset_core::types::{AssetId, PackId};
use common::Env;

fn change(id: &str, status: AssetStatus) -> AssetChange {
    AssetChange {
        id: id.parse::<AssetId>().unwrap(),
        status,
        subpack: "alpha".parse().unwrap(),
        old_subpack: Some("alpha".parse().unwrap()),
        key: "k".into(),
        media: "model".into(),
        handle: "fixture/alpha/k".parse().unwrap(),
        old_handle: None,
        formats_lost: vec![],
        formats_added: vec![],
    }
}

/// Real asset IDs of a one-pack catalog, in sorted order.
fn ids(env: &Env, n: usize) -> Vec<String> {
    let mut v: Vec<String> = env
        .ledger("fixture")
        .ledger
        .entries
        .iter()
        .map(|e| e.id.to_string())
        .collect();
    v.sort();
    v.truncate(n);
    v
}

#[test]
fn projects_add_list_remove() {
    let env = Env::new();
    let src = env.add_fixture(7);
    assert!(
        impact::list(&env.cfg).unwrap().projects.is_empty(),
        "no registry yet"
    );

    let p = env.dir("proj/game");
    // No assets.toml: a usage error that names `init`.
    fs::create_dir_all(&p).unwrap();
    let e = impact::add(&env.cfg, &p).unwrap_err();
    assert!(
        matches!(&e, CatalogError::Invalid(m) if m.contains("init")),
        "{e:?}"
    );

    common::write_project(&p, "fixture", "1.0.0", &[]);
    let l = impact::add(&env.cfg, &p).unwrap();
    assert_eq!(l.projects.len(), 1);
    assert!(l.projects[0].exists);
    assert_eq!(l.projects[0].locked, Some(0));
    // Idempotent, and a second project sorts after the first.
    assert_eq!(impact::add(&env.cfg, &p).unwrap().projects.len(), 1);
    let q = env.dir("proj/aaa");
    common::write_project(&q, "fixture", "1.0.0", &[]);
    let l = impact::add(&env.cfg, &q).unwrap();
    assert_eq!(l.projects.len(), 2);
    assert!(l.projects[0].path < l.projects[1].path, "sorted");

    // A project inside the catalog or a pack root is refused.
    let inside = env.catalog().join("p");
    common::write_project(&inside, "fixture", "1.0.0", &[]);
    assert!(matches!(
        impact::add(&env.cfg, &inside),
        Err(CatalogError::Denied(_))
    ));
    let in_pack = src.join("proj");
    common::write_project(&in_pack, "fixture", "1.0.0", &[]);
    assert!(matches!(
        impact::add(&env.cfg, &in_pack),
        Err(CatalogError::Denied(_))
    ));

    // The registry sits beside roots.toml, version-stamped, and holds paths only.
    let text = fs::read_to_string(impact::projects_path(&env.cfg)).unwrap();
    assert!(text.starts_with("assetarium = 1"), "{text}");
    assert!(impact::projects_path(&env.cfg).starts_with(env.root().join("data")));

    // Remove: registered folder, vanished folder by its registered text, unknown folder.
    let l = impact::remove(&env.cfg, &q).unwrap();
    assert_eq!(l.projects.len(), 1);
    fs::remove_dir_all(&p).unwrap();
    let l = impact::list(&env.cfg).unwrap();
    assert!(!l.projects[0].exists && l.projects[0].locked.is_none());
    let reg = l.projects[0].path.clone();
    assert!(impact::remove(&env.cfg, std::path::Path::new(&reg))
        .unwrap()
        .projects
        .is_empty());
    assert!(matches!(
        impact::remove(&env.cfg, &p),
        Err(CatalogError::NotFound(_))
    ));

    // A newer registry is refused, not overwritten.
    let file = impact::projects_path(&env.cfg);
    fs::write(&file, "assetarium = 99\n").unwrap();
    assert!(ProjectsToml::load(&file).is_err());
    assert!(impact::add(&env.cfg, &q).is_err());
    assert_eq!(fs::read_to_string(&file).unwrap(), "assetarium = 99\n");
}

#[test]
fn impact_lines_for_locked_assets() {
    let env = Env::new();
    env.add_fixture(7);
    let id = ids(&env, 5);
    let pack: PackId = "fixture".parse().unwrap();

    let a = env.dir("proj/a");
    let b = env.dir("proj/b");
    common::write_project(
        &a,
        "fixture",
        "1.0.0",
        &[(&id[0], "gltf"), (&id[1], "gltf"), (&id[3], "png")],
    );
    common::write_project(&b, "fixture", "1.0.0", &[(&id[1], "obj")]);
    // A lock for another pack's asset is not impacted by this pack's changes.
    let c = env.dir("proj/c");
    common::write_project(&c, "other", "1.0.0", &[(&id[0], "gltf")]);
    impact::add(&env.cfg, &a).unwrap();
    impact::add(&env.cfg, &b).unwrap();
    impact::add(&env.cfg, &c).unwrap();
    let gone = env.dir("proj/gone");
    common::write_project(&gone, "fixture", "1.0.0", &[]);
    impact::add(&env.cfg, &gone).unwrap();
    fs::remove_dir_all(&gone).unwrap();
    let bad = env.dir("proj/bad");
    common::write_project(&bad, "fixture", "1.0.0", &[]);
    fs::write(bad.join("assets.lock"), "this is not toml = = =\n").unwrap();
    impact::add(&env.cfg, &bad).unwrap();
    let empty = env.dir("proj/empty");
    common::write_project(&empty, "fixture", "1.0.0", &[]);
    fs::remove_file(empty.join("assets.lock")).unwrap();
    impact::add(&env.cfg, &empty).unwrap();

    let reg = ProjectsToml::load(&impact::projects_path(&env.cfg)).unwrap();
    let changes = vec![
        change(&id[3], AssetStatus::Tombstoned),
        change(&id[1], AssetStatus::Changed),
        change(&id[0], AssetStatus::Moved),
        change(&id[2], AssetStatus::Changed), // locked nowhere
        change(&id[4], AssetStatus::Unchanged),
        change(&id[4], AssetStatus::New),
    ];
    let (lines, attention) = impact::impact(&reg, &pack, &changes);
    let got: Vec<(String, AssetStatus, String, String)> = lines
        .iter()
        .map(|l| {
            let proj = std::path::Path::new(&l.project)
                .file_name()
                .unwrap()
                .to_string_lossy()
                .into_owned();
            (l.asset.clone(), l.status, proj, l.format.clone())
        })
        .collect();
    // Asset ID order, then project order (the registry is sorted by path: a, b).
    let want = vec![
        (
            id[0].clone(),
            AssetStatus::Moved,
            "a".to_string(),
            "gltf".to_string(),
        ),
        (
            id[1].clone(),
            AssetStatus::Changed,
            "a".to_string(),
            "gltf".to_string(),
        ),
        (
            id[1].clone(),
            AssetStatus::Changed,
            "b".to_string(),
            "obj".to_string(),
        ),
        (
            id[3].clone(),
            AssetStatus::Tombstoned,
            "a".to_string(),
            "png".to_string(),
        ),
    ];
    assert_eq!(got, want);

    // The vanished folder and the broken lock are non-blocking attention items; the project
    // without a lock file is simply empty.
    assert_eq!(attention.len(), 2, "{attention:?}");
    assert!(attention
        .iter()
        .all(|a| !a.blocking && a.code == AttentionCode::ProjectUnreadable));
    let details: Vec<&str> = attention
        .iter()
        .filter_map(|a| a.detail.as_deref())
        .collect();
    assert!(
        details.iter().any(|d| d.ends_with("gone")) && details.iter().any(|d| d.ends_with("bad")),
        "{details:?}"
    );

    // No registered projects: nothing, quietly.
    let (l, a) = impact::impact(&ProjectsToml::default(), &pack, &changes);
    assert!(l.is_empty() && a.is_empty());
}
