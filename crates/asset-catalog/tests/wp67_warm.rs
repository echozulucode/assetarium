//! WP-67 (issue 27): the reader warms the list caches in the background after open and after a
//! generation bump, so the first `list_folders` / `list_taxonomy` call is served from memory.
#[path = "fixtures/wp16/pack.rs"]
mod pack;

use std::fs;
use std::time::{Duration, Instant};

use asset_catalog::config::{Config, Flags};
use asset_catalog::ingest::{self, PackAddRequest};
use asset_catalog::reader::CatalogReader;
use asset_core::clock::FixedClock;
use asset_core::id::IdMinter;
use asset_core::index::schema;
use asset_core::search::lists::{is_warm, Taxonomy};

fn wait_warm(cfg: &Config, pack: &str) -> bool {
    let tax = Taxonomy::load(cfg.catalog.as_deref().unwrap());
    let end = Instant::now() + Duration::from_secs(20);
    while Instant::now() < end {
        if let Ok(c) = schema::open_reader(&cfg.index) {
            if is_warm(&c, pack, &tax) {
                return true;
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

#[test]
fn the_reader_warms_the_list_caches_on_open_and_after_a_generation_bump() {
    let tmp = tempfile::tempdir().unwrap();
    let t = tmp.path().canonicalize().unwrap();
    let flags = Flags {
        catalog: Some(t.join("catalog")),
        index: Some(t.join("data/index.sqlite3")),
        roots: Some(t.join("data/roots.toml")),
    };
    let cfg = Config::resolve_with(&flags, &t.join("data"), &|_| None).unwrap();
    let add = |name: &str, src: &std::path::Path, seed: u64| {
        ingest::pack_add_with(
            &cfg,
            &PackAddRequest {
                pack: name.parse().unwrap(),
                from: src.to_path_buf(),
                version: "1.0.0".parse().unwrap(),
                title: Some(format!("{name} title")),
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
    };
    let s1 = t.join("src/fixture");
    fs::create_dir_all(&s1).unwrap();
    pack::write_pack(&s1);
    add("fixture", &s1, 1);

    let r = CatalogReader::open_with_interval(&cfg, Duration::ZERO).unwrap();
    assert!(wait_warm(&cfg, "fixture"), "not warmed after open");
    let g0 = r.generation();

    let s2 = t.join("src/props");
    fs::create_dir_all(&s2).unwrap();
    pack::write_second_pack(&s2);
    add("props", &s2, 2);
    assert!(r.refresh_now().unwrap().snapshot_replaced);
    assert!(r.generation() > g0);
    assert!(
        wait_warm(&cfg, "props"),
        "not warmed after the generation bump"
    );
    assert!(wait_warm(&cfg, "fixture"));
    // And the warmed listing is what a request returns.
    assert!(r.folders("props", None, 10).is_ok());
}
