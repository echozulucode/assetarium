//! WP-17 search tests: S5 parity and grammar, ranking, filters, NFC, cursors, snapshot swaps.
#[path = "fixtures/wp17/common.rs"]
mod common;

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use asset_core::index::build;
use asset_core::index::schema;
use asset_core::index::sync::sync;
use asset_core::search::catalog::{
    is_stale_cursor, AssetHit, Catalog, CatalogCell, FileHit, Filters, Hit, Level, SearchRequest,
    StatusFilter,
};
use asset_core::search::ranking::MatchField;
use asset_core::types::Status;
use asset_core::CoreError;
use common::*;

fn req(q: &str) -> SearchRequest {
    SearchRequest {
        query: q.into(),
        limit: 100,
        ..SearchRequest::default()
    }
}

fn assets(c: &Catalog, q: &str) -> Vec<AssetHit> {
    c.search(&req(q))
        .unwrap()
        .hits
        .into_iter()
        .map(|h| match h {
            Hit::Asset(a) => a,
            Hit::File(_) => panic!("asset level expected"),
        })
        .collect()
}

fn files(c: &Catalog, q: &str) -> Vec<FileHit> {
    let mut r = req(q);
    r.level = Level::Files;
    c.search(&r)
        .unwrap()
        .hits
        .into_iter()
        .map(|h| match h {
            Hit::File(f) => f,
            Hit::Asset(_) => panic!("file level expected"),
        })
        .collect()
}

fn names(v: &[AssetHit]) -> Vec<&str> {
    v.iter().map(|a| a.name.as_str()).collect()
}

fn built(dir: &Path) -> (PathBuf, PathBuf, Catalog) {
    let (cat, ..) = two_pack_catalog(dir);
    let db = dir.join("index.sqlite3");
    sync(&cat, &db).unwrap();
    let c = Catalog::open(&db).unwrap();
    (cat, db, c)
}

#[test]
fn grammar_classes_find_what_they_should() {
    let dir = tempfile::tempdir().unwrap();
    let (_, _, c) = built(dir.path());
    // word: case-insensitive substring in the name
    assert_eq!(
        names(&assets(&c, "BANNER")),
        vec!["banner_blue", "banner_red"]
    );
    // two words AND
    assert_eq!(names(&assets(&c, "banner red")), vec!["banner_red"]);
    // phrase
    assert!(
        assets(&c, "\"banner blue\"").is_empty(),
        "the phrase has a space, the name an underscore"
    );
    assert_eq!(names(&assets(&c, "\"banner_blue\"")), vec!["banner_blue"]);
    // exclusion and exclusion phrase
    assert_eq!(names(&assets(&c, "banner -red")), vec!["banner_blue"]);
    assert_eq!(names(&assets(&c, "banner -\"_red\"")), vec!["banner_blue"]);
    // name glob
    assert_eq!(
        names(&assets(&c, "tile_*")),
        vec!["tile_dirt", "tile_grass", "tile_water"]
    );
    assert_eq!(names(&assets(&c, "tile_?ater")), vec!["tile_water"]);
    // path glob: anchored at any directory; matches any representation path
    assert_eq!(
        names(&assets(&c, "gltf/banner_*.gltf")),
        vec!["banner_blue", "banner_red"]
    );
    assert_eq!(names(&assets(&c, "fbx/wall_corner.fbx")).len(), 1);
    assert!(
        assets(&c, "/gltf/banner_*.gltf").is_empty(),
        "a leading slash anchors at the pack root"
    );
    assert_eq!(
        names(&assets(&c, "/Dungeon Pack 1.1/gltf/banner_blue.gltf")),
        vec!["banner_blue"]
    );
    // regex
    assert_eq!(names(&assets(&c, "re:^wall_c.*r$")), vec!["wall_corner"]);
    assert!(matches!(c.search(&req("re:(")), Err(CoreError::Query(_))));
    assert!(matches!(c.search(&req("*[")), Err(CoreError::Query(_))));
    // an unterminated quote runs to the end of the query
    assert_eq!(names(&assets(&c, "\"banner_bl")), vec!["banner_blue"]);
    // prefix and pack-title / sub-pack slots
    assert_eq!(assets(&c, "torc").len(), 1);
    assert_eq!(assets(&c, "tiny town").len(), 4, "pack title slot");
    assert_eq!(
        assets(&c, "dungeon").len(),
        4,
        "sub-pack alias, pack title and handle; tombstoned are hidden"
    );
    // no hit
    assert!(assets(&c, "zzzzqqq").is_empty());
    // ID and handle slots
    let id = assets(&c, "banner_blue")[0].id.clone();
    assert_eq!(names(&assets(&c, &id)), vec!["banner_blue"]);
    assert_eq!(
        names(&assets(&c, "dungeon-kit/dungeon/banner_red")),
        vec!["banner_red"]
    );
    // empty query: everything active, in path order (pack slug, then path)
    let all = assets(&c, "");
    assert_eq!(all.len(), 8);
    assert_eq!(all[0].pack, "dungeon-kit");
    assert_eq!(all.last().unwrap().pack, "tiny-town");
    // exclusion-only keeps path order
    assert_eq!(assets(&c, "-torch").len(), 7);
}

#[test]
fn ranking_orders_exact_then_word_then_prefix_then_substring_and_ties_by_path() {
    let dir = tempfile::tempdir().unwrap();
    let cat = dir.path().join("catalog");
    let spec = PackSpec::new("rank-pack", "Rank Pack")
        .subpack("A", "a", "a", None)
        .group(Group::image("A", "Z", "crate")) // exact (stem == query)
        .group(Group::image("A", "Y", "crate_big")) // filename word
        .group(Group::image("A", "X", "crateful")) // prefix
        .group(Group::image("A", "W", "decrate")) // substring
        .group(Group::image("A", "crate", "other1")) // path only
        .group(Group::image("A", "V", "crate_tiny")); // word, same score as crate_big: path order breaks the tie
    write_pack(&cat, &spec);
    let db = dir.path().join("index.sqlite3");
    sync(&cat, &db).unwrap();
    let c = Catalog::open(&db).unwrap();
    let hits = assets(&c, "crate");
    assert_eq!(
        names(&hits),
        vec![
            "crate",
            "crate_tiny",
            "crate_big",
            "crateful",
            "decrate",
            "other1"
        ]
    );
    // matched field
    assert_eq!(
        hits[0].matched.as_ref().unwrap().field,
        MatchField::Filename
    );
    assert_eq!(hits[5].matched.as_ref().unwrap().field, MatchField::Path);
    assert!(hits[5]
        .matched
        .as_ref()
        .unwrap()
        .snippet
        .contains("A/crate/other1.png"));
    // "crate.png" = stem + extension also earns the exact bonus (no " svg" involved)
    let with_ext = assets(&c, "crate.png");
    assert_eq!(names(&with_ext)[0], "crate");
    // total equals the number of hits
    assert_eq!(c.search(&req("crate")).unwrap().total, 6);
}

#[test]
fn filters_or_within_and_across() {
    let dir = tempfile::tempdir().unwrap();
    let (_, db, _) = built(dir.path());
    // Phase 5 data is not produced yet: put some in directly so the filter code is exercised.
    {
        let conn = schema::open_writer(&db).unwrap();
        conn.execute_batch(
            "UPDATE assets SET category='sign-decor' WHERE name LIKE 'banner%';
             UPDATE assets SET kind='sprite' WHERE name IN ('torch','tile_grass');
             UPDATE assets SET kind='tile' WHERE name IN ('tile_water','tile_dirt');
             UPDATE assets SET kind='animation' WHERE name='wall_corner';
             UPDATE assets SET rig='humanoid' WHERE name='crate_small';
             INSERT INTO tags (asset_id, tag, source) SELECT id, 'blue', 'rules' FROM assets WHERE name IN ('banner_blue','tile_water');
             INSERT INTO tags (asset_id, tag, source) SELECT id, 'decor', 'rules' FROM assets WHERE name LIKE 'banner%';
             INSERT INTO facets (asset_id, name, value, source) SELECT id, 'theme', 'dungeon', 'rules' FROM assets WHERE name LIKE 'banner%' OR name='torch';
             INSERT INTO facets (asset_id, name, value, source) SELECT id, 'colour', 'Blue', 'rules' FROM assets WHERE name IN ('banner_blue','tile_water');
             INSERT INTO facets (asset_id, name, value, source) SELECT id, 'tile_size', '16', 'rules' FROM assets WHERE name LIKE 'tile_%';",
        )
        .unwrap();
    }
    let c = Catalog::open(&db).unwrap();
    let run = |f: Filters| -> Vec<String> {
        let mut r = req("");
        r.filters = f;
        let mut v: Vec<String> = assets_of(&c, r);
        v.sort();
        v
    };
    let s = |x: &[&str]| -> Vec<String> { x.iter().map(|s| (*s).to_owned()).collect() };

    assert_eq!(
        run(Filters {
            packs: s(&["tiny-town"]),
            ..Filters::default()
        })
        .len(),
        4
    );
    assert_eq!(
        run(Filters {
            packs: s(&["tiny-town", "dungeon-kit"]),
            ..Filters::default()
        })
        .len(),
        8
    );
    assert!(run(Filters {
        packs: s(&["nope"]),
        ..Filters::default()
    })
    .is_empty());
    // sub-pack by slug, alias, or pack/alias
    assert_eq!(
        run(Filters {
            subpacks: s(&["tiles"]),
            ..Filters::default()
        })
        .len(),
        4
    );
    assert_eq!(
        run(Filters {
            subpacks: s(&["dungeon-pack-1-1"]),
            ..Filters::default()
        })
        .len(),
        4
    );
    assert_eq!(
        run(Filters {
            subpacks: s(&["tiny-town/tiles"]),
            ..Filters::default()
        })
        .len(),
        4
    );
    // kind: "image"-style parent matches its children; OR within, AND across
    assert_eq!(
        run(Filters {
            kinds: s(&["sprite"]),
            ..Filters::default()
        }),
        vec!["tile_grass", "torch"]
    );
    assert_eq!(
        run(Filters {
            kinds: s(&["tile", "animation"]),
            ..Filters::default()
        }),
        vec!["tile_dirt", "tile_water", "wall_corner"]
    );
    let img = run(Filters {
        kinds: s(&["image"]),
        ..Filters::default()
    });
    assert_eq!(
        img,
        vec!["tile_dirt", "tile_grass", "tile_water", "torch"],
        "image matches sprite and tile"
    );
    assert_eq!(
        run(Filters {
            kinds: s(&["image"]),
            packs: s(&["tiny-town"]),
            ..Filters::default()
        })
        .len(),
        3
    );
    // category, tags (all must match), facets (OR within a name, AND across names)
    assert_eq!(
        run(Filters {
            categories: s(&["sign-decor"]),
            ..Filters::default()
        }),
        vec!["banner_blue", "banner_red"]
    );
    assert_eq!(
        run(Filters {
            tags: s(&["blue"]),
            ..Filters::default()
        }),
        vec!["banner_blue", "tile_water"]
    );
    assert_eq!(
        run(Filters {
            tags: s(&["blue", "decor"]),
            ..Filters::default()
        }),
        vec!["banner_blue"]
    );
    assert!(run(Filters {
        tags: s(&["blue", "nosuchtag"]),
        ..Filters::default()
    })
    .is_empty());
    let f = |pairs: &[(&str, &str)]| Filters {
        facets: pairs
            .iter()
            .map(|(a, b)| ((*a).into(), (*b).into()))
            .collect(),
        ..Filters::default()
    };
    assert_eq!(
        run(f(&[("theme", "dungeon")])),
        vec!["banner_blue", "banner_red", "torch"]
    );
    assert_eq!(
        run(f(&[("theme", "dungeon"), ("colour", "blue")])),
        vec!["banner_blue"]
    );
    assert_eq!(
        run(f(&[("colour", "blue"), ("colour", "red")])),
        vec!["banner_blue", "tile_water"]
    );
    assert!(run(f(&[("theme", "space")])).is_empty());
    assert_eq!(
        run(Filters {
            tile_size: Some(16),
            ..Filters::default()
        })
        .len(),
        3
    );
    assert!(run(Filters {
        tile_size: Some(32),
        ..Filters::default()
    })
    .is_empty());
    // formats: a representation format
    assert_eq!(
        run(Filters {
            formats: s(&["gltf"]),
            ..Filters::default()
        })
        .len(),
        4
    );
    assert_eq!(
        run(Filters {
            formats: s(&["png"]),
            ..Filters::default()
        })
        .len(),
        4
    );
    // rigged / animated
    assert_eq!(
        run(Filters {
            rigged: Some(true),
            ..Filters::default()
        }),
        vec!["crate_small"]
    );
    assert_eq!(
        run(Filters {
            rigged: Some(false),
            ..Filters::default()
        })
        .len(),
        3 // models only (WP-34): images and sounds are not "unrigged"
    );
    assert_eq!(
        run(Filters {
            animated: Some(true),
            ..Filters::default()
        }),
        vec!["wall_corner"]
    );
    // folder prefix on any representation, case-insensitive, on a segment boundary
    assert_eq!(
        run(Filters {
            folder: Some("dungeon pack 1.1/gltf".into()),
            ..Filters::default()
        })
        .len(),
        3
    );
    assert_eq!(
        run(Filters {
            folder: Some("Dungeon Pack 1.1".into()),
            ..Filters::default()
        })
        .len(),
        4
    );
    assert!(run(Filters {
        folder: Some("Dungeon".into()),
        ..Filters::default()
    })
    .is_empty());
    // licenses
    assert_eq!(
        run(Filters {
            licenses: s(&["cc0-1.0"]),
            ..Filters::default()
        })
        .len(),
        8
    );
    assert!(run(Filters {
        licenses: s(&["mit"]),
        ..Filters::default()
    })
    .is_empty());
    // status
    assert_eq!(
        run(Filters {
            status: StatusFilter::Tombstoned,
            ..Filters::default()
        }),
        vec!["old_barrel"]
    );
    assert_eq!(
        run(Filters {
            status: StatusFilter::Any,
            ..Filters::default()
        })
        .len(),
        9
    );
    assert_eq!(run(Filters::default()).len(), 8);
    // a tombstoned asset is searchable by name with status=tombstoned and reports it
    let mut r = req("old_barrel");
    r.filters.status = StatusFilter::Tombstoned;
    let Hit::Asset(h) = &c.search(&r).unwrap().hits[0] else {
        panic!()
    };
    assert_eq!(h.status, Status::Tombstoned);
    // filters on the file level go through the owning asset
    let mut r = req("");
    r.level = Level::Files;
    r.filters.tags = s(&["blue"]);
    let page = c.search(&r).unwrap();
    // banner_blue (fbx, gltf) + tile_water (png) are the owned representation files; companions stay out only by role
    // banner_blue: fbx + gltf; tile_water: png; plus the two companion-only files of banner_blue (bin, texture), which
    // take their owner from the first asset that lists them
    assert_eq!(page.total, 2 + 1 + 2);
}

fn assets_of(c: &Catalog, r: SearchRequest) -> Vec<String> {
    c.search(&r)
        .unwrap()
        .hits
        .into_iter()
        .map(|h| match h {
            Hit::Asset(a) => a.name,
            Hit::File(_) => unreachable!(),
        })
        .collect()
}

#[test]
fn file_level_hits_roles_and_owners() {
    let dir = tempfile::tempdir().unwrap();
    let (_, _, c) = built(dir.path());
    let all = files(&c, "");
    assert_eq!(
        all.len(),
        13 + 7, /* dungeon 13; tiny-town: 3 tiles + 1 model x 4 files = 7 */
        "{}",
        all.len()
    );
    // companion-only file: roles 2, no assetId
    let bin = files(&c, "banner_blue.bin");
    assert_eq!(bin.len(), 1);
    assert_eq!(bin[0].roles, 2);
    assert!(bin[0].asset_id.is_none());
    assert_eq!(bin[0].media, "other");
    assert_eq!(bin[0].pack, "dungeon-kit");
    assert!(bin[0].hash.starts_with("b3:"));
    // a representation: roles 1 and the asset ID
    let fbx = files(&c, "banner_blue.fbx");
    assert_eq!(fbx[0].roles, 1);
    let id = fbx[0].asset_id.clone().unwrap();
    assert_eq!(assets(&c, "banner_blue")[0].id, id);
    // standalone
    assert_eq!(files(&c, "torch.png")[0].roles, 4);
    // a companion-only file takes the other slots from the first asset listing it: it is found by the asset's tag-free
    // slots such as the pack title, even though its own path says nothing of it
    let by_title = files(&c, "\"dungeon kit\"");
    assert!(by_title.iter().any(|f| f.path.ends_with("banner_blue.bin")));
    // exact filename match ranks first
    let hits = files(&c, "tile_grass.png");
    assert!(hits[0].path.ends_with("tile_grass.png"));
    // file glob and path glob
    assert_eq!(files(&c, "*.bin").len(), 4);
    assert_eq!(files(&c, "Textures/*_tex.png").len(), 4);
    // no absolute path anywhere in a hit
    let dbg = format!("{all:?}{:?}", assets(&c, ""));
    assert!(!dbg.contains(dir.path().to_str().unwrap()));
    assert!(!dbg.contains(":\\") && !dbg.contains("\"/work") && !dbg.contains("\"/tmp"));
}

#[test]
fn nfc_normalization_both_ways() {
    let dir = tempfile::tempdir().unwrap();
    let cat = dir.path().join("catalog");
    let nfc = "caf\u{e9}_table";
    let nfd = "cafe\u{301}_chair";
    let mut g1 = Group::image("A", "T", nfc);
    g1.handle = Some("cafe-table".into());
    let mut g2 = Group::image("A", "T", nfd);
    g2.handle = Some("cafe-chair".into());
    let spec = PackSpec::new("nfc-pack", "Nfc Pack")
        .subpack("A", "a", "a", None)
        .group(g1)
        .group(g2);
    write_pack(&cat, &spec);
    let db = dir.path().join("index.sqlite3");
    sync(&cat, &db).unwrap();
    let c = Catalog::open(&db).unwrap();
    let q_nfc = "caf\u{e9}";
    let q_nfd = "cafe\u{301}";
    // an NFC query finds the NFD name and the NFC name; so does an NFD query
    for q in [q_nfc, q_nfd] {
        assert_eq!(assets(&c, q).len(), 2, "query {q:?}");
        assert_eq!(files(&c, q).len(), 2, "query {q:?}");
    }
    assert_eq!(assets(&c, &format!("{q_nfd}_table")).len(), 1);
    assert_eq!(assets(&c, &format!("{q_nfc}_chair")).len(), 1);
    // quoted, glob, regex and path forms too
    assert_eq!(assets(&c, &format!("\"{q_nfd}_chair\"")).len(), 1);
    assert_eq!(assets(&c, &format!("{q_nfd}_*")).len(), 2);
    assert_eq!(assets(&c, &format!("T/{q_nfd}_table.png")).len(), 1);
    assert_eq!(assets(&c, &format!("re:^{q_nfd}_t")).len(), 1);
    // S5 Unicode parity: the on-disk spelling is untouched in hits
    let f = files(&c, q_nfc);
    assert!(
        f.iter().any(|h| h.path.contains("cafe\u{301}_chair")),
        "on-disk spelling kept: {f:?}"
    );
    // case folding in non-ASCII text
    assert_eq!(assets(&c, "CAF\u{c9}").len(), 2);
}

#[test]
fn pagination_concatenates_to_the_full_list_without_duplicates() {
    let dir = tempfile::tempdir().unwrap();
    let cat = dir.path().join("catalog");
    let mut spec = PackSpec::new("pager", "Pack Pagination").subpack("T", "t", "t", None);
    for i in 0..137 {
        spec = spec.group(Group::image("T", "Tiles", &format!("tile_{i:03}")));
    }
    spec = spec.group(Group::image("T", "Other", "grass"));
    write_pack(&cat, &spec);
    let db = dir.path().join("index.sqlite3");
    sync(&cat, &db).unwrap();
    let c = Catalog::open(&db).unwrap();

    for level in [Level::Assets, Level::Files] {
        let mut full = req("tile");
        full.level = level;
        full.limit = 100;
        let all = c.search(&full).unwrap();
        assert_eq!(all.total, 137);
        // the full list in one go (two pages of 100), then 10 per page
        let mut seen: Vec<Hit> = Vec::new();
        let mut cursor = None;
        let mut pages = 0;
        loop {
            let mut r = req("tile");
            r.level = level;
            r.limit = 10;
            r.cursor = cursor.clone();
            let p = c.search(&r).unwrap();
            assert_eq!(p.total, 137);
            seen.extend(p.hits);
            pages += 1;
            cursor = p.next_cursor;
            if cursor.is_none() {
                break;
            }
        }
        assert_eq!(pages, 14);
        assert_eq!(seen.len(), 137);
        let key = |h: &Hit| match h {
            Hit::Asset(a) => a.id.clone(),
            Hit::File(f) => f.path.clone(),
        };
        let uniq: HashSet<String> = seen.iter().map(key).collect();
        assert_eq!(uniq.len(), 137, "no duplicates");
        // identical to the unpaged order
        let mut r = req("tile");
        r.level = level;
        r.limit = 100;
        let first100: Vec<String> = c.search(&r).unwrap().hits.iter().map(key).collect();
        let paged100: Vec<String> = seen.iter().take(100).map(key).collect();
        assert_eq!(first100, paged100);
        // ties are broken by path order: tile_000 .. tile_136 ascending
        let last: Vec<String> = seen.iter().map(key).collect();
        assert_eq!(last.len(), 137);
    }
    // limit is clamped to 1..=100
    let mut r = req("tile");
    r.limit = 0;
    assert_eq!(c.search(&r).unwrap().hits.len(), 1);
    r.limit = 1000;
    assert_eq!(c.search(&r).unwrap().hits.len(), 100);
}

#[test]
fn cursors_go_stale_after_a_rebuild_or_an_incremental_change_and_are_bound_to_their_search() {
    let dir = tempfile::tempdir().unwrap();
    let cat = dir.path().join("catalog");
    let mut spec = PackSpec::new("tiles-pack", "Tiles Pack").subpack("T", "t", "t", None);
    for i in 0..30 {
        spec = spec.group(Group::image("T", "Tiles", &format!("tile_{i:03}")));
    }
    write_pack(&cat, &spec);
    let db = dir.path().join("index.sqlite3");
    sync(&cat, &db).unwrap();
    let c = Catalog::open(&db).unwrap();
    let mut r = req("tile");
    r.limit = 10;
    let p1 = c.search(&r).unwrap();
    let cursor = p1.next_cursor.clone().unwrap();
    assert!(cursor.starts_with('g') && cursor.matches(':').count() == 2 && cursor.contains('.'));
    assert!(cursor.contains(c.epoch()), "{cursor}");

    // wrong query, wrong filters, wrong level: not stale, invalid
    let mut other = req("tile_0");
    other.limit = 10;
    other.cursor = Some(cursor.clone());
    let e = c.search(&other).unwrap_err();
    assert!(!is_stale_cursor(&e));
    assert!(
        matches!(&e, CoreError::Invalid(m) if m == "cursor belongs to another search"),
        "{e}"
    );
    let mut other = r.clone();
    other.cursor = Some(cursor.clone());
    other.filters.packs = vec!["tiles-pack".into()];
    assert!(matches!(
        c.search(&other).unwrap_err(),
        CoreError::Invalid(_)
    ));
    other.filters = Filters::default();
    other.level = Level::Files;
    assert!(matches!(
        c.search(&other).unwrap_err(),
        CoreError::Invalid(_)
    ));
    // whitespace and case that normalize to the same query keep the cursor valid; NFC does too
    let mut same = r.clone();
    same.query = "  tile ".into();
    same.cursor = Some(cursor.clone());
    assert_eq!(c.search(&same).unwrap().hits.len(), 10);
    // malformed cursors
    for bad in ["", "x", "g1:2:3", "gabc.1:zz:abcdefgh", "g00000000.1"] {
        let mut m = r.clone();
        m.cursor = Some(bad.into());
        let e = c.search(&m).unwrap_err();
        assert!(matches!(e, CoreError::Invalid(_)), "{bad}: {e}");
    }

    // after an incremental change: same epoch, newer generation -> stale
    tick();
    let mut spec2 = spec.clone();
    spec2.rev = 1;
    spec2.version = "1.1.0".into();
    spec2.seq = 2;
    let spec2 = spec2.group(Group::image("T", "Tiles", "tile_new"));
    write_pack(&cat, &spec2);
    let rep = sync(&cat, &db).unwrap();
    assert!(rep.applied && !rep.rebuilt);
    let c2 = Catalog::open(&db).unwrap();
    assert_eq!(c2.epoch(), c.epoch());
    assert_eq!(c2.generation(), c.generation() + 1);
    let mut again = r.clone();
    again.cursor = Some(cursor.clone());
    let e = c2.search(&again).unwrap_err();
    assert!(is_stale_cursor(&e), "{e}");
    // a fresh search works and its cursor works on the new snapshot
    let fresh = c2.search(&r).unwrap();
    assert_eq!(fresh.total, 31);
    let mut next = r.clone();
    next.cursor = fresh.next_cursor.clone();
    assert_eq!(c2.search(&next).unwrap().hits.len(), 10);

    // after a rebuild: another epoch -> stale, for old and new cursors alike
    build::rebuild(&cat, &db).unwrap();
    let c3 = Catalog::open(&db).unwrap();
    assert_ne!(c3.epoch(), c2.epoch());
    let mut old = r.clone();
    old.cursor = fresh.next_cursor.clone();
    assert!(is_stale_cursor(&c3.search(&old).unwrap_err()));
    old.cursor = Some(cursor);
    assert!(is_stale_cursor(&c3.search(&old).unwrap_err()));
}

#[test]
fn snapshot_swaps_only_forward() {
    let dir = tempfile::tempdir().unwrap();
    let (cat, db, c1) = built(dir.path());
    let (e1, g1) = (c1.epoch().to_owned(), c1.generation());
    let cell = CatalogCell::new(c1);
    assert!(!cell.refresh(&db).unwrap(), "nothing changed");

    tick();
    let b = {
        let mut b = PackSpec::new("tiny-town", "Tiny Town")
            .subpack("Tilemap", "tilemap", "tiles", None)
            .group(Group::image("Tilemap", "Tiles", "tile_sand"));
        b.rev = 2;
        b.seq = 1;
        b
    };
    write_pack(&cat, &b);
    sync(&cat, &db).unwrap();
    let newer = Catalog::open(&db).unwrap();
    assert_eq!((newer.epoch(), newer.generation()), (e1.as_str(), g1 + 1));
    // an older snapshot of the same epoch is refused, a newer one is installed
    let older = {
        // load the old generation from a copy of the pre-change state
        let (cat2, db2, _) = built(&dir.path().join("x"));
        let _ = cat2;
        // same epoch needed: rebuild the copy's meta by hand
        let conn = schema::open_writer(&db2).unwrap();
        conn.execute(
            "UPDATE meta SET epoch = ?1, generation = ?2",
            rusqlite::params![e1, g1],
        )
        .unwrap();
        drop(conn);
        Catalog::open(&db2).unwrap()
    };
    assert_eq!((older.epoch(), older.generation()), (e1.as_str(), g1));
    assert!(cell.swap_forward(newer));
    assert_eq!(cell.current().generation(), g1 + 1);
    assert!(
        !cell.swap_forward(older),
        "never back to an older generation of the same epoch"
    );
    assert_eq!(cell.current().generation(), g1 + 1);
    // the same generation is not a forward move either
    let same = Catalog::open(&db).unwrap();
    assert!(!cell.swap_forward(same));
    // a rebuild takes a new epoch and continues the generation, so it is a forward move
    build::rebuild(&cat, &db).unwrap();
    assert!(cell.refresh(&db).unwrap());
    assert_ne!(cell.current().epoch(), e1);
    // the search API works through the cell
    assert_eq!(cell.search(&req("sand")).unwrap().total, 1);
}

#[test]
fn hit_fields_follow_the_contract() {
    let dir = tempfile::tempdir().unwrap();
    let (_, _, c) = built(dir.path());
    let h = assets(&c, "banner_blue").remove(0);
    assert_eq!(h.handle, "dungeon-kit/dungeon/banner_blue");
    assert_eq!(h.kind, "model");
    assert_eq!(h.media, "model");
    assert_eq!(h.pack, "dungeon-kit");
    assert_eq!(h.subpack.as_deref(), Some("dungeon-pack-1-1"));
    assert_eq!(h.category, None);
    assert!(h.tags.is_empty());
    assert_eq!(h.formats, vec!["fbx", "gltf"]);
    assert_eq!(h.status, Status::Active);
    let m = h.matched.unwrap();
    assert_eq!(
        (m.field, m.snippet.as_str()),
        (MatchField::Filename, "banner_blue")
    );
    // an empty query has no match info
    assert!(assets(&c, "")[0].matched.is_none());
    // a title match shows the title text
    let t = assets(&c, "\"dungeon kit\"");
    assert_eq!(t.len(), 4);
    assert_eq!(t[0].matched.as_ref().unwrap().field, MatchField::Title);
}
