//! WP-67 (issue 27): the cached `list_folders` / `list_taxonomy` equal the SQL-backed originals
//! for every folder, pack, `max_assets` and facet of a fixture, and follow the index generation.
#[path = "fixtures/wp17/common.rs"]
mod common;

use std::collections::BTreeSet;
use std::fs;

use asset_core::index::{build, schema};
use asset_core::search::lists::{
    list_folders, list_folders_uncached, list_taxonomy, list_taxonomy_uncached, Taxonomy,
};
use common::*;

fn fixture_catalog(cat: &std::path::Path, extra: usize) {
    fs::create_dir_all(cat).unwrap();
    let mut a = PackSpec::new("big-pack", "Big Pack")
        .subpack("Alpha", "alpha", "alpha", None)
        .subpack("beta", "beta", "beta", None)
        .subpack("Gamma Deep", "gamma", "gamma", None)
        .group(Group::tombstone("Alpha", "gone"));
    let dirs = [
        "Sprites",
        "Sprites/Big",
        "Sprites/big",
        "Tiles/Sub/Deep",
        "UI",
        "Models",
        "100%_odd",
        "Zed",
    ];
    for i in 0..(60 + extra) {
        let folder = ["Alpha", "beta", "Gamma Deep"][i % 3];
        let name = format!(
            "{}_{}_{i:03}",
            ["Wall", "wall", "door", "Tree"][i % 4],
            i % 7
        );
        if i % 5 == 0 {
            a = a.group(Group::model(folder, &name));
        } else {
            a = a.group(Group::image(folder, dirs[i % dirs.len()], &name));
        }
    }
    // Same name in several folders: ties are broken by ID.
    for f in ["Alpha", "beta"] {
        a = a.group(Group::image(f, "Sprites", "same_name"));
    }
    let b = PackSpec::new("tiny-town", "Tiny Town")
        .subpack("Tilemap", "tilemap", "tiles", None)
        .group(Group::image("Tilemap", "Tiles", "tile_grass"))
        .group(Group::image("Tilemap", "Sub/Deep", "tile_dirt"))
        .group(Group::model("Tilemap", "crate_small"));
    write_pack(cat, &a);
    write_pack(cat, &b);
}

fn all_folders(conn: &rusqlite::Connection, pack: &str) -> BTreeSet<String> {
    let mut st = conn
        .prepare(
            "SELECT f.rel_path FROM representations r JOIN files f ON f.id = r.file_id \
             JOIN assets a ON a.id = r.asset_id JOIN packs p ON p.id = a.pack_id WHERE p.slug = ?1",
        )
        .unwrap();
    let rels: Vec<String> = st
        .query_map([pack], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    let mut out: BTreeSet<String> = BTreeSet::new();
    out.insert(String::new());
    for rel in rels {
        let mut p = String::new();
        let parts: Vec<&str> = rel.split('/').collect();
        for seg in &parts[..parts.len() - 1] {
            if !p.is_empty() {
                p.push('/');
            }
            p.push_str(seg);
            out.insert(p.clone());
            out.insert(p.to_uppercase());
            out.insert(format!("{p}/"));
        }
        // A file name is not a folder.
        out.insert(rel.clone());
    }
    out.insert("nope".into());
    out.insert("Sprites/nope".into());
    out.insert("../x".into());
    out
}

fn same<T: PartialEq + std::fmt::Debug>(
    a: &Result<T, asset_core::CoreError>,
    b: &Result<T, asset_core::CoreError>,
    what: &str,
) {
    match (a, b) {
        (Ok(x), Ok(y)) => assert_eq!(x, y, "{what}"),
        (Err(x), Err(y)) => assert_eq!(x.to_string(), y.to_string(), "{what}"),
        _ => panic!("{what}: {a:?} vs {b:?}"),
    }
}

#[test]
fn cached_folder_and_taxonomy_listings_equal_the_sql_originals() {
    let dir = tempfile::tempdir().unwrap();
    let cat = dir.path().join("catalog");
    fixture_catalog(&cat, 400);
    let db = dir.path().join("index.sqlite3");
    let rep = build::rebuild(&cat, &db).unwrap();
    assert!(rep.errors.is_empty(), "{:?}", rep.errors);
    let conn = schema::open_reader(&db).unwrap();

    let mut checked = 0;
    for pack in ["big-pack", "tiny-town", "nope", " tiny-town "] {
        let folders = if pack.contains("nope") {
            BTreeSet::from([String::new()])
        } else {
            all_folders(&conn, pack.trim())
        };
        for f in &folders {
            for max in [0usize, 1, 2, 7, 50, 200, 201] {
                // Twice: the first call builds the index, the second reads it.
                for _ in 0..2 {
                    let new = list_folders(&conn, pack, Some(f), max);
                    let old = list_folders_uncached(&conn, pack, Some(f), max);
                    same(&new, &old, &format!("{pack}:{f:?} max {max}"));
                    checked += 1;
                }
            }
        }
        let new = list_folders(&conn, pack, None, 50);
        let old = list_folders_uncached(&conn, pack, None, 50);
        same(&new, &old, &format!("{pack} root"));
    }
    assert!(checked > 1000, "enumerated only {checked}");
    // The big folders really exercise truncation.
    let l = list_folders(&conn, "big-pack", Some("Alpha"), 1).unwrap();
    assert!(l.assets_truncated || l.subfolders_total > 0);

    let custom = {
        fs::write(
            cat.join("taxonomy.yaml"),
            "assetarium: 1\nversion: \"7\"\nkinds:\n  model: { media: model }\n  image: { media: image }\n  sprite: { media: image, parent: image }\ncategories:\n  prop: [model, sprite]\nfacets:\n  theme: [medieval, dungeon]\n  tile_size: integer\n  rigged: bool\n  animated: bool\n  variant: free-text\n",
        )
        .unwrap();
        Taxonomy::load(&cat)
    };
    for tax in [Taxonomy::v1(), custom] {
        let mut facets: Vec<Option<String>> = vec![None, Some("nope".into()), Some("  ".into())];
        facets.extend(tax.facet_names().iter().map(|n| Some((*n).to_owned())));
        facets.push(Some(" THEME ".into()));
        for f in facets {
            for _ in 0..2 {
                let new = list_taxonomy(&conn, &tax, f.as_deref());
                let old = list_taxonomy_uncached(&conn, &tax, f.as_deref());
                same(&new, &old, &format!("taxonomy {f:?}"));
            }
        }
    }
}

#[test]
fn the_cache_follows_the_index_generation() {
    let dir = tempfile::tempdir().unwrap();
    let cat = dir.path().join("catalog");
    fixture_catalog(&cat, 0);
    let db = dir.path().join("index.sqlite3");
    build::rebuild(&cat, &db).unwrap();
    let tax = Taxonomy::v1();
    let conn = schema::open_reader(&db).unwrap();
    let before = list_folders(&conn, "tiny-town", None, 50).unwrap();
    let before_t = list_taxonomy(&conn, &tax, None).unwrap();
    drop(conn);

    // Add an asset to tiny-town and rebuild (the generation continues upward).
    let b = PackSpec::new("tiny-town", "Tiny Town")
        .subpack("Tilemap", "tilemap", "tiles", None)
        .group(Group::image("Tilemap", "Tiles", "tile_grass"))
        .group(Group::image("Tilemap", "Sub/Deep", "tile_dirt"))
        .group(Group::image("Tilemap", "Brand/New", "tile_new"))
        .group(Group::model("Tilemap", "crate_small"));
    fs::remove_dir_all(cat.join("packs/tiny-town")).ok();
    write_pack(&cat, &b);
    build::rebuild(&cat, &db).unwrap();

    let conn = schema::open_reader(&db).unwrap();
    let after = list_folders(&conn, "tiny-town", None, 50).unwrap();
    let after_t = list_taxonomy(&conn, &tax, None).unwrap();
    assert_ne!(before, after, "new folder must show");
    assert_ne!(before_t, after_t, "counts must change");
    assert_eq!(
        after,
        list_folders_uncached(&conn, "tiny-town", None, 50).unwrap()
    );
    assert_eq!(after_t, list_taxonomy_uncached(&conn, &tax, None).unwrap());
    let new_dir = all_folders(&conn, "tiny-town")
        .into_iter()
        .find(|f| f.ends_with("Brand/New"))
        .expect("the new folder is indexed");
    assert!(list_folders(&conn, "tiny-town", Some(&new_dir), 50).is_ok());
}
