//! WP-23 tests: read helpers, list_taxonomy / list_folders / list_kits, find_related.
#[path = "fixtures/wp17/common.rs"]
mod common;

use std::fs;
use std::path::PathBuf;

use asset_core::index::build;
use asset_core::index::read::{asset_hits, get_asset, list_packs, tombstone_files};
use asset_core::index::schema;
use asset_core::rules::RulePacks;
use asset_core::search::lists::{list_folders, list_kits, list_taxonomy, Taxonomy, MAX_SUBFOLDERS};
use asset_core::search::related::{
    family_key, find_related, kit_memberships, RelatedContext, RelatedMode, MAX_RELATED_LIMIT,
    RIG_NOT_AVAILABLE,
};
use asset_core::types::Status;
use asset_core::CoreError;
use common::*;
use rusqlite::Connection;

struct Fx {
    _dir: tempfile::TempDir,
    cat: PathBuf,
    conn: Connection,
    rules: RulePacks,
    a: Written,
}

impl Fx {
    fn id(&self, name: &str) -> String {
        self.a
            .assets
            .iter()
            .find(|x| x.name == name)
            .unwrap_or_else(|| panic!("no fixture asset {name}"))
            .id
            .clone()
    }
    fn ctx(&self) -> RelatedContext<'_> {
        RelatedContext {
            catalog_dir: &self.cat,
            rules: &self.rules,
        }
    }
}

/// Pack `dungeon-kit` (rule pack `studio`: `lod0`/`lod1` are variant suffixes) with sub-packs
/// `dungeon` and `props`; pack `tiny-town` (default rules).
fn fixture(with_taxonomy: bool, with_kits: bool) -> Fx {
    let dir = tempfile::tempdir().unwrap();
    let cat = dir.path().join("catalog");
    fs::create_dir_all(&cat).unwrap();
    let a = PackSpec::new("dungeon-kit", "Dungeon Kit")
        .subpack("Dungeon", "dungeon", "dungeon", Some("Dungeon Pack"))
        .subpack("Props", "props", "props", None)
        .group(Group::model("Dungeon", "banner_blue"))
        .group(Group::model("Dungeon", "banner_red"))
        .group(Group::model("Dungeon", "banner_B"))
        .group(Group::model("Dungeon", "wall_1"))
        .group(Group::model("Dungeon", "wall_2"))
        .group(Group::model("Dungeon", "wall_corner"))
        .group(Group::model("Dungeon", "torch"))
        .group(Group::model("Dungeon", "torch_lod0"))
        .group(Group::model("Dungeon", "torch_lod1"))
        .group(Group::image("Dungeon", "Sprites", "torch_icon"))
        .group(Group::tombstone("Dungeon", "banner_green"))
        .group(Group::model("Props", "banner_blue"))
        .group(Group::model("Props", "crate"));
    let b = PackSpec::new("tiny-town", "Tiny Town")
        .subpack("Tilemap", "tilemap", "tiles", None)
        .group(Group::image("Tilemap", "Tiles", "tile_grass"))
        .group(Group::image("Tilemap", "Tiles", "tile_water"))
        .group(Group::image("Tilemap", "Sub/Deep", "tile_dirt"))
        .group(Group::model("Tilemap", "crate_small"));
    let wa = write_pack(&cat, &a);
    write_pack(&cat, &b);
    let py = cat.join("packs/dungeon-kit/pack.yaml");
    let y = fs::read_to_string(&py)
        .unwrap()
        .replace("rules: default", "rules: studio");
    fs::write(&py, y).unwrap();

    let rules_dir = dir.path().join("rules");
    fs::create_dir_all(&rules_dir).unwrap();
    fs::write(
        rules_dir.join("studio.yaml"),
        "$rules: 1\npublisher: studio\ngrouping:\n  family: { strip_suffix_tokens: [lod0, lod1], colour_folders: [] }\n",
    )
    .unwrap();
    let mut rules = RulePacks::embedded();
    rules.load_dir(&rules_dir).unwrap();

    if with_taxonomy {
        fs::write(
            cat.join("taxonomy.yaml"),
            "assetarium: 1\nversion: \"7\"\nkinds:\n  model: { media: model }\n  image: { media: image }\n  sprite: { media: image, parent: image }\ncategories:\n  prop: [model, sprite]\nfacets:\n  theme: [medieval, dungeon]\n  tile_size: integer\n  rigged: bool\n",
        )
        .unwrap();
    }
    if with_kits {
        let w = |n: &str| wa.assets.iter().find(|x| x.name == n).unwrap().id.clone();
        let kits = format!(
            "assetarium: 1\nkits:\n  walls:\n    title: Dungeon walls\n    members:\n      - {{ id: {w1}, role: wall-straight }}\n      - {{ id: {wc}, role: wall-corner, order: 1 }}\n      - {{ id: {gone}, role: ghost }}\n      - {{ id: ast_zzzzzzzz, role: unknown }}\n  banners:\n    members:\n      - {{ id: {bb}, role: banner }}\n      - {{ id: {w2}, role: wall }}\n",
            w1 = w("wall_1"),
            wc = w("wall_corner"),
            gone = w("banner_green"),
            bb = w("banner_B"),
            w2 = w("wall_2"),
        );
        fs::write(cat.join("packs/dungeon-kit/kits.yaml"), kits).unwrap();
    }
    let db = dir.path().join("index.sqlite3");
    let rep = build::rebuild(&cat, &db).unwrap();
    assert!(rep.errors.is_empty(), "{:?}", rep.errors);
    let conn = schema::open_reader(&db).unwrap();
    Fx {
        _dir: dir,
        cat,
        conn,
        rules,
        a: wa,
    }
}

fn names(r: &asset_core::search::related::RelatedResult) -> Vec<String> {
    r.related.iter().map(|h| h.hit.name.clone()).collect()
}

#[test]
fn list_packs_counts_active_assets_and_marks_available() {
    let fx = fixture(false, false);
    let p = list_packs(&fx.conn, |s| s == "tiny-town").unwrap();
    assert_eq!(p.len(), 2);
    assert_eq!(p[0].slug, "dungeon-kit");
    assert_eq!(p[0].title, "Dungeon Kit");
    assert_eq!(p[0].assets, 12, "13 groups, 1 tombstoned");
    assert!(!p[0].available);
    assert_eq!(p[0].license.as_deref(), Some("CC0-1.0"));
    assert_eq!(p[0].release, "1.0.0");
    assert_eq!(p[1].slug, "tiny-town");
    assert_eq!(p[1].assets, 4);
    assert!(p[1].available);
}

/// The reference is a verbatim copy of the SQL that `asset-catalog/src/reader.rs` (`db_asset`)
/// ran before this module existed.
#[test]
#[allow(clippy::type_complexity)]
fn get_asset_matches_the_reader_queries_field_by_field() {
    let fx = fixture(false, false);
    let conn = &fx.conn;
    for w in &fx.a.assets {
        let rec = get_asset(conn, &w.id).unwrap().unwrap();
        let by_handle = get_asset(conn, &w.handle).unwrap().unwrap();
        assert_eq!(rec, by_handle);
        let head: (String, String, String, String, Option<String>, String, String, String, Option<String>, String, Option<String>, String, Option<String>) = conn
            .query_row(
                "SELECT a.handle, a.name, a.kind, a.media, a.category, a.status, a.first_seen, a.last_seen, \
                        a.changed_in, p.slug, p.license_id, COALESCE(p.current_release, ''), s.slug \
                 FROM assets a JOIN packs p ON p.id = a.pack_id LEFT JOIN subpacks s ON s.id = a.subpack_id \
                 WHERE a.id = ?1",
                [&w.id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?, r.get(8)?, r.get(9)?, r.get(10)?, r.get(11)?, r.get(12)?)),
            )
            .unwrap();
        assert_eq!(rec.handle, head.0);
        assert_eq!(rec.name, head.1);
        assert_eq!(rec.kind, head.2);
        assert_eq!(rec.media, head.3);
        assert_eq!(rec.category, head.4);
        let status = if rec.status == Status::Active {
            "active"
        } else {
            "tombstoned"
        };
        assert_eq!(status, head.5);
        assert_eq!(rec.first_seen, head.6);
        assert_eq!(rec.last_seen, head.7);
        assert_eq!(rec.changed_in, head.8);
        assert_eq!(rec.pack, head.9);
        assert_eq!(rec.license, head.10);
        assert_eq!(rec.release, head.11);
        assert_eq!(rec.subpack, head.12);
        assert_eq!(rec.redirected_from, None);

        let mut st = conn
            .prepare("SELECT r.format, f.rel_path, f.size, f.hash FROM representations r JOIN files f ON f.id = r.file_id WHERE r.asset_id = ?1 ORDER BY r.format")
            .unwrap();
        let reps: Vec<(String, String, i64, String)> = st
            .query_map([&w.id], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(rec.reps.len(), reps.len());
        for (x, y) in rec.reps.iter().zip(&reps) {
            assert_eq!(
                (&x.format, &x.rel, x.size as i64, &x.hash),
                (&y.0, &y.1, y.2, &y.3)
            );
            assert_eq!(x.via, "");
        }
        let mut st = conn
            .prepare("SELECT c.format, f.rel_path, f.size, f.hash, c.via FROM companions c JOIN files f ON f.id = c.file_id WHERE c.asset_id = ?1 ORDER BY c.format, f.rel_path")
            .unwrap();
        let comps: Vec<(String, String, i64, String, String)> = st
            .query_map([&w.id], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(rec.companions.len(), comps.len());
        for (x, y) in rec.companions.iter().zip(&comps) {
            assert_eq!(
                (&x.format, &x.rel, x.size as i64, &x.hash, &x.via),
                (&y.0, &y.1, y.2, &y.3, &y.4)
            );
        }
        assert!(rec.kits.is_empty());
    }
    // Concrete values.
    let b =
        fx.a.assets
            .iter()
            .find(|x| x.name == "banner_blue")
            .unwrap();
    let rec = get_asset(conn, &b.id).unwrap().unwrap();
    assert_eq!(
        rec.reps
            .iter()
            .map(|r| r.format.as_str())
            .collect::<Vec<_>>(),
        ["fbx", "gltf"]
    );
    let by = rec.companions_by_format();
    assert_eq!(by["gltf"][0].via, "ref");
    assert_eq!(by["fbx"][0].via, "sibling");
    assert_eq!(rec.status, Status::Active);
    assert_eq!(rec.first_seen, "1.0.0");
}

#[test]
fn get_asset_follows_old_handles_and_rejects_malformed_keys() {
    let dir = tempfile::tempdir().unwrap();
    let cat = dir.path().join("catalog");
    fs::create_dir_all(&cat).unwrap();
    let mut g = Group::model("F", "thing");
    g.old_handles = vec!["thing-old".into()];
    let spec = PackSpec::new("p1", "P1")
        .subpack("F", "f", "f", None)
        .group(g);
    let w = write_pack(&cat, &spec);
    let db = dir.path().join("index.sqlite3");
    build::rebuild(&cat, &db).unwrap();
    let conn = schema::open_reader(&db).unwrap();
    let rec = get_asset(&conn, "p1/f/thing-old").unwrap().unwrap();
    assert_eq!(rec.id, w.assets[0].id);
    assert_eq!(rec.handle, "p1/f/thing");
    assert_eq!(rec.redirected_from.as_deref(), Some("p1/f/thing-old"));
    assert!(get_asset(&conn, "p1/f/nothing").unwrap().is_none());
    assert!(get_asset(&conn, "ast_zzzzzzzz").unwrap().is_none());
    assert!(matches!(
        get_asset(&conn, "not a key"),
        Err(CoreError::Invalid(_))
    ));
    assert!(matches!(get_asset(&conn, ""), Err(CoreError::Invalid(_))));
}

#[test]
fn tombstoned_assets_read_their_last_files_from_the_ledger() {
    let fx = fixture(false, false);
    let id = fx.id("banner_green");
    let rec = get_asset(&fx.conn, &id).unwrap().unwrap();
    assert_eq!(rec.status, Status::Tombstoned);
    assert!(rec.reps.is_empty());
    let (reps, _) = tombstone_files(&fx.cat, &rec).unwrap().unwrap();
    assert_eq!(reps.len(), 1);
    assert_eq!(reps[0].format, "png");
    assert!(reps[0].rel.ends_with("gone/banner_green.png"));
}

#[test]
fn asset_hits_keep_order_and_skip_unknown() {
    let fx = fixture(false, false);
    let ids = vec![fx.id("crate"), "ast_zzzzzzzz".to_owned(), fx.id("torch")];
    let h = asset_hits(&fx.conn, &ids).unwrap();
    assert_eq!(
        h.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(),
        ["crate", "torch"]
    );
    assert_eq!(h[0].formats, ["fbx", "gltf"]);
    assert_eq!(h[0].subpack.as_deref(), Some("props"));
    assert!(h[0].matched.is_none());
}

// ---------------------------------------------------------------- taxonomy

#[test]
fn taxonomy_v1_is_built_in_without_a_catalog_file() {
    let fx = fixture(false, false);
    let t = Taxonomy::load(&fx.cat);
    assert!(t.built_in);
    let l = list_taxonomy(&fx.conn, &t, None).unwrap();
    assert_eq!(l.version, "1");
    assert!(l.built_in);
    // 15 of taxonomy v1 plus the 5 built-in Tier-0 kinds of contract v5 §19.25.1 (WP-72).
    assert_eq!(l.kinds.len(), 20);
    assert_eq!(l.categories.len(), 35);
    let k = |n: &str| l.kinds.iter().find(|k| k.name == n).unwrap().clone();
    assert_eq!(k("model").count, 12, "dungeon 9 + props 2 + tiny-town 1");
}

#[test]
fn taxonomy_counts_match_the_fixture_and_use_the_catalog_file() {
    let fx = fixture(true, false);
    let t = Taxonomy::load(&fx.cat);
    assert!(!t.built_in);
    let l = list_taxonomy(&fx.conn, &t, None).unwrap();
    assert_eq!(l.version, "7");
    assert!(!l.built_in);
    let k = |n: &str| l.kinds.iter().find(|k| k.name == n).unwrap().clone();
    // Models: dungeon (banner_blue, banner_red, banner_B, wall_1, wall_2, wall_corner, torch,
    // torch_lod0, torch_lod1) = 9, props (banner_blue, crate) = 2, tiny-town crate_small = 1.
    assert_eq!(k("model").count, 12);
    // Images: torch_icon + 3 tiles; kinds come from the index (all `image` unless classified).
    let images = k("image").count + k("sprite").count;
    assert_eq!(images, 4);
    assert_eq!(k("image").total, images, "image counts its children");
    assert_eq!(k("sprite").parent.as_deref(), Some("image"));
    assert!(!k("model").unlisted);
    // Everything active is counted exactly once.
    let sum: usize = l.kinds.iter().map(|k| k.count).sum();
    assert_eq!(sum, 16);
    assert_eq!(
        l.categories.len(),
        1 + l.categories.iter().filter(|c| c.unlisted).count()
    );
    // Facets: tile_size integer, theme enum with zero counts, rigged bool.
    let theme = l.facets.iter().find(|f| f.name == "theme").unwrap();
    assert_eq!(theme.values.len(), 2);
    assert!(theme.values.iter().all(|v| v.count == 0 && v.in_taxonomy));
    let rigged = l.facets.iter().find(|f| f.name == "rigged").unwrap();
    assert_eq!(rigged.values.iter().map(|v| v.count).sum::<usize>(), 16);

    let one = list_taxonomy(&fx.conn, &t, Some(" Theme ")).unwrap();
    assert!(one.kinds.is_empty() && one.categories.is_empty());
    assert_eq!(one.facets.len(), 1);
    assert!(matches!(
        list_taxonomy(&fx.conn, &t, Some("nope")),
        Err(CoreError::Invalid(_))
    ));
}

#[test]
fn a_broken_taxonomy_file_falls_back_to_v1() {
    let fx = fixture(false, false);
    fs::write(
        fx.cat.join("taxonomy.yaml"),
        "assetarium: 1\nkinds: [unclosed",
    )
    .unwrap();
    assert!(Taxonomy::load(&fx.cat).built_in);
}

// ---------------------------------------------------------------- folders

#[test]
fn folders_list_subfolders_and_direct_assets() {
    let fx = fixture(false, false);
    let root = list_folders(&fx.conn, "dungeon-kit", None, 50).unwrap();
    assert_eq!(root.folder, "");
    assert_eq!(root.parent, None);
    assert!(root.assets.is_empty());
    let subs: Vec<(&str, usize)> = root
        .subfolders
        .iter()
        .map(|s| (s.name.as_str(), s.assets))
        .collect();
    assert_eq!(subs, [("Dungeon", 10), ("Props", 2)]);

    let d = list_folders(&fx.conn, "dungeon-kit", Some("Dungeon/"), 50).unwrap();
    assert_eq!(d.folder, "Dungeon");
    assert_eq!(d.parent.as_deref(), Some(""));
    let subs: Vec<(&str, usize)> = d
        .subfolders
        .iter()
        .map(|s| (s.name.as_str(), s.assets))
        .collect();
    // fbx and gltf folders hold the 9 models; Sprites holds the icon.
    assert_eq!(subs, [("fbx", 9), ("gltf", 9), ("Sprites", 1)]);
    assert!(d.assets.is_empty());

    let g = list_folders(&fx.conn, "dungeon-kit", Some("Dungeon/gltf"), 5).unwrap();
    assert_eq!(g.assets_total, 9);
    assert_eq!(g.assets.len(), 5);
    assert!(g.assets_truncated);
    assert_eq!(g.assets[0].formats, ["gltf"]);
    assert!(g.assets[0].paths[0].path.starts_with("Dungeon/gltf/"));
    assert!(g
        .assets
        .windows(2)
        .all(|w| w[0].name.to_lowercase() <= w[1].name.to_lowercase()));
    assert_eq!(g.parent.as_deref(), Some("Dungeon"));

    let t = list_folders(&fx.conn, "tiny-town", Some("Tilemap/Tiles"), 50).unwrap();
    assert_eq!(
        t.assets.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(),
        ["tile_grass", "tile_water"]
    );
    let t = list_folders(&fx.conn, "tiny-town", Some("Tilemap/Sub"), 50).unwrap();
    assert_eq!(t.subfolders.len(), 1);
    assert_eq!(t.subfolders[0].path, "Tilemap/Sub/Deep");
}

#[test]
fn folders_refuse_bad_input() {
    let fx = fixture(false, false);
    for (p, f, m) in [
        ("nope", None, 50),
        ("dungeon-kit", Some("Missing"), 50),
        ("dungeon-kit", Some("dungeon"), 50), // exact case: no ASCII-insensitive match
    ] {
        assert!(
            matches!(list_folders(&fx.conn, p, f, m), Err(CoreError::Invalid(_))),
            "{p} {f:?}"
        );
    }
    assert!(matches!(
        list_folders(&fx.conn, "dungeon-kit", Some("../x"), 50),
        Err(CoreError::Path(_))
    ));
    assert!(matches!(
        list_folders(&fx.conn, "dungeon-kit", None, 0),
        Err(CoreError::Limit(_))
    ));
    assert!(matches!(
        list_folders(&fx.conn, "dungeon-kit", None, 201),
        Err(CoreError::Limit(_))
    ));
}

#[test]
fn folders_cap_subfolders_at_200() {
    let dir = tempfile::tempdir().unwrap();
    let cat = dir.path().join("catalog");
    fs::create_dir_all(&cat).unwrap();
    let mut spec = PackSpec::new("wide", "Wide");
    for i in 0..(MAX_SUBFOLDERS + 5) {
        spec = spec.group(Group::image(&format!("f{i:03}"), "d", &format!("a{i}")));
    }
    write_pack(&cat, &spec);
    let db = dir.path().join("index.sqlite3");
    build::rebuild(&cat, &db).unwrap();
    let conn = schema::open_reader(&db).unwrap();
    let l = list_folders(&conn, "wide", None, 10).unwrap();
    assert_eq!(l.subfolders.len(), MAX_SUBFOLDERS);
    assert_eq!(l.subfolders_total, MAX_SUBFOLDERS + 5);
    assert!(l.subfolders_truncated);
}

// ---------------------------------------------------------------- kits

#[test]
fn kits_come_from_kits_yaml_and_are_empty_without_it() {
    let none = fixture(false, false);
    assert!(list_kits(&none.cat, None).unwrap().kits.is_empty());

    let fx = fixture(false, true);
    let all = list_kits(&fx.cat, None).unwrap();
    assert_eq!(all.total, 2);
    assert_eq!(all.kits[0].kit, "banners");
    assert_eq!(all.kits[0].members, 2);
    assert_eq!(all.kits[1].kit, "walls");
    assert_eq!(all.kits[1].members, 4);
    assert_eq!(all.kits[1].title.as_deref(), Some("Dungeon walls"));
    assert_eq!(all.kits[1].pack, "dungeon-kit");
    assert_eq!(
        list_kits(&fx.cat, Some("dungeon-kit")).unwrap().kits.len(),
        2
    );
    assert!(list_kits(&fx.cat, Some("tiny-town"))
        .unwrap()
        .kits
        .is_empty());
    assert!(matches!(
        list_kits(&fx.cat, Some("nope")),
        Err(CoreError::Invalid(_))
    ));

    fs::write(fx.cat.join("packs/tiny-town/kits.yaml"), "kits: [oops").unwrap();
    let all = list_kits(&fx.cat, None).unwrap();
    assert_eq!(all.total, 2);
    assert_eq!(all.warnings.len(), 1);
    assert!(list_kits(&fx.cat, Some("tiny-town")).is_err());
}

#[test]
fn kit_memberships_report_roles() {
    let fx = fixture(false, true);
    let m = kit_memberships(&fx.cat, "dungeon-kit", &fx.id("wall_2")).unwrap();
    assert_eq!(m.len(), 1);
    assert_eq!((m[0].kit.as_str(), m[0].role.as_str()), ("banners", "wall"));
    assert!(kit_memberships(&fx.cat, "dungeon-kit", &fx.id("crate"))
        .unwrap()
        .is_empty());
}

// ---------------------------------------------------------------- related

#[test]
fn family_key_defaults_and_rule_pack_keys() {
    assert_eq!(family_key("banner_blue", None), "banner");
    assert_eq!(family_key("Banner-Red", None), "banner");
    assert_eq!(family_key("banner_B", None), "banner");
    assert_eq!(family_key("wall_2", None), "wall");
    assert_eq!(family_key("wall_corner", None), "wall_corner");
    assert_eq!(family_key("tree_color3_a", None), "tree");
    assert_eq!(family_key("blue", None), "blue", "never empty");
    assert_eq!(family_key("a", None), "a");
    assert_eq!(
        family_key("torch_lod0", None),
        "torch_lod0",
        "lod0 is not a default token"
    );
    let f = asset_core::rules::Family {
        strip_suffix_tokens: vec!["lod0".into(), "lod1".into()],
        colour_folders: vec![],
    };
    assert_eq!(family_key("torch_lod0", Some(&f)), "torch");
    assert_eq!(family_key("torch_blue_lod1", Some(&f)), "torch");
    assert_eq!(family_key("lod0", Some(&f)), "lod0");
}

#[test]
fn family_groups_colour_and_variant_names_in_the_same_subpack() {
    let fx = fixture(false, false);
    let r = find_related(
        &fx.conn,
        &fx.ctx(),
        &fx.id("banner_blue"),
        RelatedMode::Family,
        24,
    )
    .unwrap();
    // banner_red, banner_B in the same sub-pack; the props/banner_blue and the tombstoned
    // banner_green are not in the family.
    assert_eq!(names(&r), ["banner_B", "banner_red"]);
    assert_eq!(r.total, 2);
    assert!(r
        .related
        .iter()
        .all(|h| h.why == "family" && h.hit.subpack.as_deref() == Some("dungeon")));
    assert!(r.related.iter().all(|h| h.hit.id != fx.id("banner_blue")));

    let w = find_related(
        &fx.conn,
        &fx.ctx(),
        &fx.id("wall_1"),
        RelatedMode::Family,
        24,
    )
    .unwrap();
    assert_eq!(names(&w), ["wall_2"]);
    let c = find_related(
        &fx.conn,
        &fx.ctx(),
        &fx.id("wall_corner"),
        RelatedMode::Family,
        24,
    )
    .unwrap();
    assert!(c.related.is_empty());
    // Image and model with the same stem are different media.
    let t = find_related(
        &fx.conn,
        &fx.ctx(),
        &fx.id("torch"),
        RelatedMode::Family,
        24,
    )
    .unwrap();
    assert_eq!(
        names(&t),
        ["torch_lod0", "torch_lod1"],
        "studio rule pack strips lod0/lod1"
    );
    // A handle works too.
    let h = &fx
        .a
        .assets
        .iter()
        .find(|x| x.name == "wall_1")
        .unwrap()
        .handle;
    assert_eq!(
        find_related(&fx.conn, &fx.ctx(), h, RelatedMode::Family, 24)
            .unwrap()
            .id,
        fx.id("wall_1")
    );
}

#[test]
fn family_uses_the_default_keys_for_default_rule_packs() {
    let fx = fixture(false, false);
    // tiny-town uses the default pack: tile_grass / tile_water are different names.
    let tid = {
        let h = "tiny-town/tiles/tile_grass";
        get_asset(&fx.conn, h).unwrap().unwrap().id
    };
    let r = find_related(&fx.conn, &fx.ctx(), &tid, RelatedMode::Family, 24).unwrap();
    assert!(r.related.is_empty());
    // In dungeon-kit torch_lod0 is torch's family only because of the studio keys: with a
    // rule set that lacks `studio` the default keys apply and it is not.
    let bare = RulePacks::embedded();
    let ctx = RelatedContext {
        catalog_dir: &fx.cat,
        rules: &bare,
    };
    let r = find_related(&fx.conn, &ctx, &fx.id("torch"), RelatedMode::Family, 24).unwrap();
    assert!(r.related.is_empty());
}

#[test]
fn subpack_kit_and_rig_modes() {
    let fx = fixture(false, true);
    let r = find_related(
        &fx.conn,
        &fx.ctx(),
        &fx.id("crate"),
        RelatedMode::Subpack,
        24,
    )
    .unwrap();
    assert_eq!(names(&r), ["banner_blue"]);
    let r = find_related(
        &fx.conn,
        &fx.ctx(),
        &fx.id("wall_1"),
        RelatedMode::Subpack,
        3,
    )
    .unwrap();
    assert_eq!(r.related.len(), 3);
    assert_eq!(r.total, 9, "10 active assets in the sub-pack, minus itself");

    // wall_1 is in `walls` with wall_corner (order 1 comes first); ghost (tombstoned) and the
    // unknown ID are skipped.
    let k = find_related(&fx.conn, &fx.ctx(), &fx.id("wall_1"), RelatedMode::Kit, 24).unwrap();
    assert_eq!(names(&k), ["wall_corner"]);
    assert_eq!(k.related[0].why, "kit walls (wall-corner)");
    let k = find_related(&fx.conn, &fx.ctx(), &fx.id("wall_2"), RelatedMode::Kit, 24).unwrap();
    assert_eq!(names(&k), ["banner_B"]);
    let none = find_related(&fx.conn, &fx.ctx(), &fx.id("crate"), RelatedMode::Kit, 24).unwrap();
    assert!(none.related.is_empty());

    let e = find_related(&fx.conn, &fx.ctx(), &fx.id("crate"), RelatedMode::Rig, 24).unwrap_err();
    assert!(
        e.to_string().contains("not available before Phase 4"),
        "{e}"
    );
    assert_eq!(RIG_NOT_AVAILABLE, e.to_string());
}

#[test]
fn related_limits_and_errors() {
    let fx = fixture(false, true);
    let id = fx.id("wall_1");
    for l in [0, MAX_RELATED_LIMIT + 1] {
        assert!(matches!(
            find_related(&fx.conn, &fx.ctx(), &id, RelatedMode::Family, l),
            Err(CoreError::Limit(_))
        ));
    }
    assert!(find_related(
        &fx.conn,
        &fx.ctx(),
        &id,
        RelatedMode::Subpack,
        MAX_RELATED_LIMIT
    )
    .is_ok());
    assert!(matches!(
        find_related(&fx.conn, &fx.ctx(), "ast_zzzzzzzz", RelatedMode::Family, 5),
        Err(CoreError::Invalid(_))
    ));
    assert!(matches!(
        find_related(&fx.conn, &fx.ctx(), "bad key", RelatedMode::Family, 5),
        Err(CoreError::Invalid(_))
    ));
    assert!("kit".parse::<RelatedMode>().is_ok());
    assert!("sideways".parse::<RelatedMode>().is_err());
    // A malformed kits.yaml is an error for kit mode, never a panic.
    fs::write(fx.cat.join("packs/dungeon-kit/kits.yaml"), "kits: [oops").unwrap();
    assert!(find_related(&fx.conn, &fx.ctx(), &id, RelatedMode::Kit, 5).is_err());
}

#[test]
fn family_honours_colour_folders_of_the_rule_pack() {
    let dir = tempfile::tempdir().unwrap();
    let cat = dir.path().join("catalog");
    fs::create_dir_all(&cat).unwrap();
    let mk = |folder: &str, name: &str, handle: &str| {
        let mut g = Group::model(folder, name);
        g.handle = Some(handle.into());
        g
    };
    let spec = PackSpec::new("trees", "Trees")
        .group(mk("Blue/Big", "tree", "tree-blue-big"))
        .group(mk("Red/Big", "tree", "tree-red-big"))
        .group(mk("Red/Small", "tree", "tree-red-small"));
    write_pack(&cat, &spec);
    let py = cat.join("packs/trees/pack.yaml");
    fs::write(
        &py,
        fs::read_to_string(&py)
            .unwrap()
            .replace("rules: default", "rules: palette"),
    )
    .unwrap();
    let rd = dir.path().join("rules");
    fs::create_dir_all(&rd).unwrap();
    fs::write(
        rd.join("palette.yaml"),
        "$rules: 1\npublisher: palette\ngrouping:\n  family: { colour_folders: [Blue, Red] }\n",
    )
    .unwrap();
    let mut rules = RulePacks::embedded();
    rules.load_dir(&rd).unwrap();
    let db = dir.path().join("index.sqlite3");
    build::rebuild(&cat, &db).unwrap();
    let conn = schema::open_reader(&db).unwrap();
    let ctx = RelatedContext {
        catalog_dir: &cat,
        rules: &rules,
    };
    let id = get_asset(&conn, "trees/root/tree-blue-big")
        .unwrap()
        .unwrap()
        .id;
    let r = find_related(&conn, &ctx, &id, RelatedMode::Family, 24).unwrap();
    let handles: Vec<&str> = r.related.iter().map(|h| h.hit.handle.as_str()).collect();
    // Same asset in the Red folder; the Small one is a different size.
    assert_eq!(handles, ["trees/root/tree-red-big"]);
}
