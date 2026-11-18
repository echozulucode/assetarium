//! WP-44: gallery primitives (`ranked_rows`, `hits_for_rows`, `row_of`, `facet_counts`).
#[path = "fixtures/wp17/common.rs"]
mod common;

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use asset_core::index::schema;
use asset_core::index::sync::sync;
use asset_core::search::catalog::{Catalog, Filters, Hit, SearchRequest, StatusFilter, MAX_LIMIT};
use common::*;
use rusqlite::params;

const NOUNS: &[&str] = &[
    "wall",
    "door",
    "tree",
    "rock",
    "crate",
    "barrel",
    "table",
    "chair",
    "sword",
    "tile",
    "grass",
    "stone",
    "brick",
    "torch",
    "button",
    "icon",
    "key",
    "coin",
    "caf\u{e9}",
    "chest",
];
const ADJ: &[&str] = &[
    "wood", "iron", "gold", "small", "big", "old", "red", "blue", "dark", "stone", "tall", "open",
];
const DIRS: &[&str] = &["Sprites", "Tiles", "UI", "Props"];

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

/// ~3k files over three packs, with analysis rows for a share of the models and images.
fn fixture(dir: &Path) -> (PathBuf, Catalog) {
    let cat = dir.join("catalog");
    let mut rng = Rng(0x44);
    for p in 0..3 {
        let slug = format!("pack-{p}");
        let mut spec = PackSpec::new(&slug, &format!("Pack {p}"));
        spec.license = Some(if p == 2 { "CC-BY-4.0" } else { "CC0-1.0" }.into());
        for s in 0..3 {
            spec = spec.subpack(
                &format!("Sub {s}"),
                &format!("sub-{s}"),
                &format!("s{s}"),
                None,
            );
        }
        let (mut n, mut i) = (0, 0);
        while n < 1000 {
            let folder = format!("Sub {}", rng.below(3));
            let name = format!(
                "{}_{}_{i:04}",
                ADJ[rng.below(ADJ.len())],
                NOUNS[rng.below(NOUNS.len())]
            );
            i += 1;
            if rng.below(100) < 20 {
                spec = spec.group(Group::model(&folder, &name));
                n += 4;
            } else {
                spec = spec.group(Group::image(&folder, DIRS[rng.below(DIRS.len())], &name));
                n += 1;
            }
        }
        write_pack(&cat, &spec);
    }
    let db = dir.join("index.sqlite3");
    sync(&cat, &db).unwrap();

    // analysis rows, by hand: a third of the glTFs are rigged, a quarter have clips (-> animation
    // kind), every fifth image is a 16 px sheet, every seventh an 8 px one.
    let rows: Vec<(String, String)> = {
        let c = schema::open_reader(&db).unwrap();
        let mut st = c
            .prepare("SELECT rel_path, hash FROM files ORDER BY id")
            .unwrap();
        let v = st
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        v
    };
    let cache = schema::open_cache(&schema::cache_path_for(&db)).unwrap();
    for (k, (rel, hash)) in rows.iter().enumerate() {
        let put = |analyzer: &str, index: serde_json::Value, facts: serde_json::Value| {
            let j = serde_json::json!({"$analysis":1,"analyzer":analyzer,"version":1,"status":"ok","index":index,"facts":facts}).to_string();
            cache
                .execute(
                    "INSERT OR REPLACE INTO analysis (blob, analyzer, version, json, created_at) VALUES (?1, ?2, 1, ?3, 0)",
                    params![hash, analyzer, j],
                )
                .unwrap();
        };
        if rel.ends_with(".gltf") {
            let mut idx = serde_json::json!({});
            if k % 3 == 0 {
                idx["rig"] = "rig:00000000000000aa".into();
            }
            if k % 4 == 0 {
                idx["clips"] = 2.into();
            }
            put("gltf", idx, serde_json::Value::Null);
        } else if rel.ends_with(".png") && !rel.contains("Textures") {
            if k % 5 == 0 {
                put(
                    "image",
                    serde_json::json!({"cells": 16, "tile_size": 16}),
                    serde_json::json!({"grid": {"confidence": 0.95}}),
                );
            } else if k % 7 == 0 {
                put(
                    "image",
                    serde_json::json!({"cells": 64, "tile_size": 8}),
                    serde_json::json!({"grid": {"confidence": 0.9}}),
                );
            }
        }
    }
    drop(cache);
    sync(&cat, &db).unwrap();
    let c = Catalog::open(&db).unwrap();
    (cat, c)
}

/// S5's query classes (the 42 queries of the bench).
const QUERIES: &[&str] = &[
    "wall",
    "door",
    "tree",
    "sword",
    "table",
    "stone wall",
    "wood door",
    "iron sword",
    "old chest",
    "\"stone_wall\"",
    "\"wood_door\"",
    "\"red_table\"",
    "door -wood",
    "wall -stone",
    "tile -red",
    "tree -old",
    "tile_*",
    "*_00001",
    "wall_??",
    "*_wall_0*",
    "Tiles/*.png",
    "gltf/*_0001*.gltf",
    "UI/*button*",
    "Sub 1/Sprites/*",
    "re:^(wall|door)_",
    "re:stone.*wall",
    "re:_\\d{3}0\\.png$",
    "re:(sword|axe)_0+1",
    "ch",
    "pu",
    "ba",
    "caf\u{e9}",
    "cafe\u{301}",
    "zzzzqqq",
    "qxqx wall",
    "",
    "tile",
    "red",
    "blue stone",
    "icon",
    "key",
    "chair",
];

fn req(q: &str, f: &Filters, cursor: Option<String>) -> SearchRequest {
    SearchRequest {
        query: q.into(),
        filters: f.clone(),
        limit: MAX_LIMIT,
        cursor,
        ..SearchRequest::default()
    }
}

/// Every `search` page concatenated, as asset IDs.
fn paged_ids(c: &Catalog, q: &str, f: &Filters) -> Vec<String> {
    let mut out = Vec::new();
    let mut cursor = None;
    loop {
        let page = c.search(&req(q, f, cursor)).unwrap();
        for h in &page.hits {
            match h {
                Hit::Asset(a) => out.push(a.id.clone()),
                Hit::File(_) => panic!("asset level"),
            }
        }
        match page.next_cursor {
            Some(n) => cursor = Some(n),
            None => return out,
        }
    }
}

#[test]
fn ranked_rows_equals_search_pages() {
    let dir = tempfile::tempdir().unwrap();
    let (_cat, c) = fixture(dir.path());
    assert!(
        c.asset_count() > 1000,
        "fixture too small: {}",
        c.asset_count()
    );
    let mut nonempty = 0;
    for q in QUERIES {
        let rr = c.ranked_rows(q, &Filters::default()).unwrap();
        assert_eq!(rr.generation, c.generation());
        assert_eq!(rr.epoch, c.epoch());
        let via_rows: Vec<String> = c
            .hits_for_rows(&rr.rows, None)
            .into_iter()
            .map(|h| h.unwrap().id)
            .collect();
        assert_eq!(
            via_rows,
            paged_ids(&c, q, &Filters::default()),
            "query {q:?}"
        );
        nonempty += usize::from(!rr.rows.is_empty());
        // the first page of `search` is the head of the rows
        let first = c.search(&req(q, &Filters::default(), None)).unwrap();
        assert_eq!(first.total, rr.rows.len());
    }
    assert!(nonempty >= 30, "only {nonempty} queries found anything");
    // with filters, and with an invalid regex
    let f = Filters {
        packs: vec!["pack-1".into()],
        kinds: vec!["image".into()],
        ..Filters::default()
    };
    let rr = c.ranked_rows("wall", &f).unwrap();
    assert!(!rr.rows.is_empty());
    assert_eq!(rr.rows.len(), paged_ids(&c, "wall", &f).len());
    assert!(c.ranked_rows("re:(", &Filters::default()).is_err());
    // no duplicates
    let all = c.ranked_rows("", &Filters::default()).unwrap().rows;
    assert_eq!(all.iter().collect::<HashSet<_>>().len(), all.len());
}

#[test]
fn hits_for_rows_order_and_bounds() {
    let dir = tempfile::tempdir().unwrap();
    let (_cat, c) = fixture(dir.path());
    let rr = c.ranked_rows("wall", &Filters::default()).unwrap();
    assert!(rr.rows.len() > 5);
    let n = c.asset_count() as u32;
    let ask = [rr.rows[3], n, rr.rows[0], u32::MAX, rr.rows[3]];
    let hits = c.hits_for_rows(&ask, Some("wall"));
    assert_eq!(hits.len(), 5);
    assert!(hits[1].is_none() && hits[3].is_none());
    let (a, b, d) = (
        hits[0].as_ref().unwrap(),
        hits[2].as_ref().unwrap(),
        hits[4].as_ref().unwrap(),
    );
    assert_eq!(a, d, "order kept, repeats allowed");
    assert_ne!(a.id, b.id);
    assert!(a.matched.is_some(), "snippet when a query is given");
    let page = c.search(&req("wall", &Filters::default(), None)).unwrap();
    match &page.hits[0] {
        Hit::Asset(h) => assert_eq!(h, b, "row 0 of the ranking is the first search hit"),
        Hit::File(_) => unreachable!(),
    }
    // no query: no snippet; row_of round-trips
    let plain = c.hits_for_rows(&[rr.rows[0]], None);
    assert!(plain[0].as_ref().unwrap().matched.is_none());
    assert_eq!(c.row_of(&b.id), Some(rr.rows[0]));
    assert_eq!(c.row_of("ast_nonexist"), None);
    assert!(c.hits_for_rows(&[], Some("wall")).is_empty());
}

fn with_value(base: &Filters, name: &str, value: &str) -> Filters {
    let mut f = base.clone();
    match name {
        "pack" => f.packs = vec![value.into()],
        "kind" => f.kinds = vec![value.into()],
        "category" => f.categories = vec![value.into()],
        "tag" => f.tags = vec![value.into()],
        "format" => f.formats = vec![value.into()],
        "rigged" => f.rigged = Some(value == "true"),
        "animated" => f.animated = Some(value == "true"),
        "tile_size" => f.tile_size = Some(value.parse().unwrap()),
        "license" => f.licenses = vec![value.into()],
        "status" => {
            f.status = if value == "active" {
                StatusFilter::Active
            } else {
                StatusFilter::Tombstoned
            }
        }
        other => f.facets.push((other.into(), value.into())),
    }
    f
}

#[test]
fn facet_counts_match_filters() {
    let dir = tempfile::tempdir().unwrap();
    let (_cat, c) = fixture(dir.path());
    let bases = [
        ("", Filters::default()),
        ("wall", Filters::default()),
        (
            "",
            Filters {
                packs: vec!["pack-0".into()],
                ..Filters::default()
            },
        ),
    ];
    let mut checked = 0;
    let mut seen_names: HashSet<String> = HashSet::new();
    for (q, base) in &bases {
        let fc = c.facet_counts(q, base, 50).unwrap();
        assert_eq!(fc.total, c.ranked_rows(q, base).unwrap().rows.len());
        for (name, values) in &fc.facets {
            seen_names.insert(name.clone());
            assert!(!values.is_empty());
            assert!(
                values
                    .windows(2)
                    .all(|w| w[0].1 > w[1].1 || (w[0].1 == w[1].1 && w[0].0 < w[1].0)),
                "{name}: sorted by count desc, then value"
            );
            for (value, count) in values {
                let rows = c
                    .ranked_rows(q, &with_value(base, name, value))
                    .unwrap()
                    .rows;
                // `rigged=false` / `animated=false` are counted for models only (WP-45, FE-4
                // L5): the filter also matches images and sounds, which are not "unrigged".
                let n = if matches!(name.as_str(), "rigged" | "animated") && value == "false" {
                    let ids: Vec<u32> = rows.to_vec();
                    c.hits_for_rows(&ids, None)
                        .into_iter()
                        .flatten()
                        .filter(|h| h.media == "model")
                        .count()
                } else {
                    rows.len()
                };
                assert_eq!(n, *count, "facet {name}={value} for query {q:?}");
                checked += 1;
            }
        }
    }
    for want in [
        "pack",
        "kind",
        "format",
        "rigged",
        "animated",
        "tile_size",
        "license",
        "status",
    ] {
        assert!(seen_names.contains(want), "no {want} facet: {seen_names:?}");
    }
    // image counts include sheets (kind hierarchy), and the sheets are there
    let fc = c.facet_counts("", &Filters::default(), 50).unwrap();
    let kinds = &fc.facets.iter().find(|(n, _)| n == "kind").unwrap().1;
    assert!(
        kinds.iter().any(|(k, n)| k == "sheet" && *n > 0),
        "{kinds:?}"
    );
    // max_values cuts the list and counts what it dropped
    let cut = c.facet_counts("", &Filters::default(), 1).unwrap();
    for (name, values) in &cut.facets {
        assert!(values.len() <= 1, "{name}");
    }
    assert!(
        cut.other.iter().any(|(n, k)| n == "pack" && *k == 2),
        "{:?}",
        cut.other
    );
    assert!(checked > 20);
}
