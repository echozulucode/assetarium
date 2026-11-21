//! WP-73 (contract v5 §19.25.8 item 3): Unity `.meta` files are hidden by default (only when
//! `config.toml` has no `[search] hidden_formats` key). Grouping is unchanged: they stay assets
//! and in the manifest. WP-76C1 (§19.26.1): the default also hides `txt`. Fixtures are generated.

#[path = "fixtures/wp43/env.rs"]
mod env;
#[path = "fixtures/wp72/formats.rs"]
mod fx;

use asset_catalog::config::{Config, Flags, DEFAULT_HIDDEN_FORMATS};
use asset_core::search::catalog::{Filters, SearchRequest};
use env::Env;

#[test]
fn meta_is_hidden_by_default_and_still_an_asset() {
    assert_eq!(DEFAULT_HIDDEN_FORMATS, ["meta", "txt", "url", "xml"]);
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    let resolve = || {
        Config::resolve_with(&Flags::default(), &data, &|_| None)
            .unwrap()
            .hidden_formats()
            .to_vec()
    };
    assert_eq!(resolve(), ["meta", "txt", "url", "xml"], "no config.toml");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join("config.toml"), "assetarium = 1\n").unwrap();
    assert_eq!(resolve(), ["meta", "txt", "url", "xml"], "no key");
    std::fs::write(
        data.join("config.toml"),
        "assetarium = 1\n[search]\nhidden_formats = [\"url\", \"xml\"]\n",
    )
    .unwrap();
    assert_eq!(resolve(), ["url", "xml"], "a key wins, even without meta");

    let e = Env::new();
    e.add_pack(
        "um",
        &[
            ("Textures/red.png", fx::flat(8, 8, [255, 0, 0, 255])),
            ("Textures/red.png.meta", fx::unity_meta(fx::RED_GUID)),
        ],
    );
    let r = e.reader();
    let search = |exclude: &[&str]| {
        r.search(&SearchRequest {
            filters: Filters {
                packs: vec!["um".into()],
                exclude_formats: exclude.iter().map(|s| (*s).to_owned()).collect(),
                ..Default::default()
            },
            limit: 100,
            ..Default::default()
        })
        .unwrap()
    };
    let all = search(&[]);
    let formats: Vec<Vec<String>> = all
        .hits
        .iter()
        .filter_map(|h| match h {
            asset_catalog::dto::Hit::Asset(a) => Some(a.formats.clone()),
            _ => None,
        })
        .collect();
    assert!(
        formats.iter().any(|f| f == &["meta".to_owned()]),
        "the .meta file is still an asset of its own: {formats:?}"
    );
    let hidden = search(&DEFAULT_HIDDEN_FORMATS);
    assert_eq!(
        hidden.total as u64 + hidden.hidden_excluded,
        all.total as u64
    );
    assert_eq!(hidden.hidden_excluded, 1);
    assert_eq!(hidden.hidden_formats, ["meta", "txt", "url", "xml"]);
}

/// WP-76C1 (§19.26.1): an absent key gives the 4 defaults; `[]` and a custom list are kept as
/// saved (the full config cases are `wp72_formats::hidden_formats_config`). A TXT-only asset
/// stays in the index and is hidden by default; naming `txt` shows it.
#[test]
fn txt_is_hidden_by_default_and_still_an_asset() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    let resolve = || {
        Config::resolve_with(&Flags::default(), &data, &|_| None)
            .unwrap()
            .hidden_formats()
            .to_vec()
    };
    assert_eq!(resolve(), ["meta", "txt", "url", "xml"], "no config.toml");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join("config.toml"), "assetarium = 1\n[search]\n").unwrap();
    assert_eq!(resolve(), ["meta", "txt", "url", "xml"], "no key");
    std::fs::write(
        data.join("config.toml"),
        "assetarium = 1\n[search]\nhidden_formats = []\n",
    )
    .unwrap();
    assert!(resolve().is_empty(), "[] hides nothing");
    std::fs::write(
        data.join("config.toml"),
        "assetarium = 1\n[search]\nhidden_formats = [\"meta\", \"url\", \"xml\"]\n",
    )
    .unwrap();
    assert_eq!(
        resolve(),
        ["meta", "url", "xml"],
        "a saved pre-WP-76 list is kept"
    );
    // Written through the dialog's writer: the same list comes back.
    let saved = asset_catalog::config::write_hidden_formats(&data, &["xml", "svg"]).unwrap();
    assert_eq!(saved, ["svg", "xml"]);
    assert_eq!(resolve(), ["svg", "xml"]);

    let e = Env::new();
    e.add_pack(
        "tx",
        &[
            ("Docs/readme_tiles.txt", b"Tile notes".to_vec()),
            ("Textures/red.png", fx::flat(8, 8, [255, 0, 0, 255])),
        ],
    );
    let r = e.reader();
    let search = |exclude: &[&str], formats: &[&str]| {
        r.search(&SearchRequest {
            filters: Filters {
                packs: vec!["tx".into()],
                exclude_formats: exclude.iter().map(|s| (*s).to_owned()).collect(),
                formats: formats.iter().map(|s| (*s).to_owned()).collect(),
                ..Default::default()
            },
            limit: 100,
            ..Default::default()
        })
        .unwrap()
    };
    let all = search(&[], &[]);
    assert_eq!(all.total, 2, "the TXT file is an asset in the index");
    let hidden = search(&DEFAULT_HIDDEN_FORMATS, &[]);
    assert_eq!((hidden.total, hidden.hidden_excluded), (1, 1));
    let named = search(&DEFAULT_HIDDEN_FORMATS, &["txt"]);
    assert_eq!(named.total, 1, "naming txt shows it");
    assert!(named.hidden_formats.iter().all(|f| f != "txt"));
}
