//! WP-72C (contract v5 §19.25): the display-format table in the index (`fmt2` marker), grouping
//! unchanged, hidden formats (`exclude_formats`, `hidden_excluded`, the `format` facet group,
//! alphabetical order), the machine-local `[search] hidden_formats` setting, previews of every new
//! format, render keys that cover dependencies, `unity-guid:` resolution and the rule that nothing
//! outside the pack is ever read.
//!
//! Tests named `with_72a_*` need the WP-72A analyzers and renderers (they fail on the frozen
//! stubs and pass once WP-72A is merged). Everything else runs on the stubs.
//!
//! Fixtures are generated (`fixtures/wp72/formats.rs`); no asset file is read from anywhere.

#[path = "fixtures/wp43/env.rs"]
mod env;
#[path = "fixtures/wp72/formats.rs"]
mod fx;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use asset_catalog::analysis::{analyze, set_read_hook, AnalyzeRequest};
use asset_catalog::config::{
    normalize_hidden_formats, read_hidden_formats, write_hidden_formats, Config, Flags,
};
use asset_catalog::preview::{format_view, PreviewService, ThumbsRequest, VIEW_SIZES};

use asset_catalog::CatalogError;
use asset_core::index::schema;
use asset_core::search::catalog::{Filters, Level, SearchRequest};
use asset_core::search::lists::Taxonomy;
use env::Env;

/// The read hook is process-wide. Every preview and analysis reader in this
/// binary must participate, including tests that do not install a hook.
static HOOK: Mutex<()> = Mutex::new(());

fn req() -> AnalyzeRequest {
    AnalyzeRequest {
        packs: vec![],
        budget: None,
        threads: 2,
        force: false,
        limits: Default::default(),
    }
}

/// Every file below `dir`, relative path -> bytes.
fn tree(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    fn go(base: &Path, p: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for e in std::fs::read_dir(p).unwrap().flatten() {
            let path = e.path();
            if path.is_dir() {
                go(base, &path, out);
            } else {
                let rel = path.strip_prefix(base).unwrap().to_string_lossy().into();
                out.insert(rel, std::fs::read(&path).unwrap());
            }
        }
    }
    let mut out = BTreeMap::new();
    go(dir, dir, &mut out);
    out
}

/// (name, id, handle, media, kind) of every asset row, by name.
fn index_assets(db: &Path) -> BTreeMap<String, (String, String, String, String)> {
    let c = schema::open_reader(db).unwrap();
    let mut st = c
        .prepare("SELECT name, id, handle, media, kind FROM assets ORDER BY name")
        .unwrap();
    st.query_map((), |r| {
        Ok((
            r.get::<_, String>(0)?,
            (r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?),
        ))
    })
    .unwrap()
    .map(Result::unwrap)
    .collect()
}

fn mixed(e: &Env) {
    e.add_pack("mx", &fx::mixed_pack());
}

// ------------------------------------------------------------------ index (§19.25.1)

#[test]
fn display_media_table() {
    let e = Env::new();
    mixed(&e);
    let cat = e.cfg.catalog.clone().unwrap();
    let pack_dir = cat.join("packs").join("mx");
    // The catalog as `pack add` wrote it, and the index as the current code builds it.
    drop(e.reader());
    let before_files = tree(&pack_dir);
    let built = index_assets(&e.cfg.index);

    // An index from before WP-72: the display formats indexed with their ledger media `other`,
    // and a signature without the `fmt2` marker.
    {
        let c = schema::open_writer(&e.cfg.index).unwrap();
        let n = c
            .execute(
                "UPDATE assets SET media = 'other', kind = 'other' \
                 WHERE kind IN ('vector', 'drawing', 'tilemap', 'tileset', 'material') \
                    OR id IN (SELECT r.asset_id FROM representations r JOIN files f ON f.id = r.file_id \
                              WHERE f.ext IN ('stl', '3ds'))",
                (),
            )
            .unwrap();
        assert_eq!(n, 10, "ten display-format assets (two SVGs)");
        let n = c
            .execute(
                "UPDATE packs SET catalog_sig = replace(catalog_sig, '+fmt2', '')",
                (),
            )
            .unwrap();
        assert_eq!(n, 1);
    }
    assert!(index_assets(&e.cfg.index)
        .values()
        .all(|a| a.3 != "vector" && a.3 != "material"));

    // One automatic sync (opening a reader) rebuilds the pack's rows; nothing else is needed.
    let r = e.reader();
    let after = index_assets(&e.cfg.index);
    for (name, media, kind) in fx::EXPECTED {
        let a = &after[name];
        assert_eq!((a.2.as_str(), a.3.as_str()), (media, kind), "{name}");
    }
    assert_eq!(after, built, "the same rows as a fresh build");
    // The second sync has nothing to do.
    let rep = asset_core::index::sync::sync(&cat, &e.cfg.index).unwrap();
    assert!(!rep.applied, "fmt2 is applied once");

    // Catalog files are byte-identical: ledger, manifests, tag files; IDs and handles unchanged.
    assert_eq!(tree(&pack_dir), before_files);
    for (name, a) in &after {
        assert_eq!((&a.0, &a.1), (&built[name].0, &built[name].1), "{name}");
    }
    // The `.meta` file stays `other` (not in the table).
    assert_eq!(after["red.png"].2, "other");

    // `kinds: ["image"]` includes vector and drawing; `other` no longer has them.
    let snap = r.snapshot();
    let names = |kinds: &[&str]| -> Vec<String> {
        let rows = snap
            .ranked_rows(
                "",
                &Filters {
                    kinds: kinds.iter().map(|k| (*k).to_owned()).collect(),
                    ..Default::default()
                },
            )
            .unwrap();
        let mut v: Vec<String> = snap
            .hits_for_rows(&rows.rows, None)
            .into_iter()
            .flatten()
            .map(|h| h.name)
            .collect();
        v.sort();
        v
    };
    let images = names(&["image"]);
    for n in ["icon", "anim", "plan", "tilesheet", "tex", "crate"] {
        assert!(images.contains(&n.to_owned()), "{n} in {images:?}");
    }
    assert!(!images.contains(&"cube".to_owned()));
    let others = names(&["other"]);
    assert_eq!(others, ["red.png"], "only the .meta file stays `other`");
    assert_eq!(names(&["tilemap"]), ["level"]);
    assert_eq!(names(&["vector"]), ["anim", "crate", "icon"]);

    // The built-in kinds are in every taxonomy listing.
    let t = r.taxonomy(None).unwrap();
    for k in ["vector", "drawing", "tilemap", "tileset", "material"] {
        let d = t.kinds.iter().find(|x| x.name == k).expect(k);
        assert!(!d.unlisted, "{k}");
    }
    let v = t.kinds.iter().find(|x| x.name == "vector").unwrap();
    assert_eq!(
        (v.media.as_str(), v.parent.as_deref(), v.count),
        ("image", Some("image"), 3)
    );
    let img = t.kinds.iter().find(|x| x.name == "image").unwrap();
    assert!(
        img.total >= img.count + 4,
        "image counts vector and drawing"
    );
    // A catalog taxonomy file without them still gets them.
    std::fs::write(
        cat.join("taxonomy.yaml"),
        "assetarium: 1\nversion: \"9\"\nkinds:\n  image: { media: image }\n  model: { media: model }\n",
    )
    .unwrap();
    let tax = Taxonomy::load(&cat);
    assert!(!tax.built_in);
    assert!(tax
        .kinds
        .iter()
        .any(|k| k.name == "drawing" && k.parent.as_deref() == Some("image")));
}

#[test]
fn grouping_unchanged() {
    let e = Env::new();
    mixed(&e);
    let cat = e.cfg.catalog.clone().unwrap();
    let pack_dir = cat.join("packs").join("mx");
    // Ledger media stays `other` for every display format; manifest `k` too.
    let ledger = std::fs::read_to_string(pack_dir.join("assets.ndjson")).unwrap();
    let mut seen = 0;
    for line in ledger.lines().skip(1) {
        let v: serde_json::Value = serde_json::from_str(line).unwrap();
        let reps = v["reps"].as_object().unwrap();
        let exts: Vec<String> = reps
            .values()
            .map(|r| {
                let p = r["p"].as_str().unwrap();
                p.rsplit('.').next().unwrap().to_ascii_lowercase()
            })
            .collect();
        if exts
            .iter()
            .any(|x| ["svg", "swf", "stl", "3ds", "dxf", "tmx", "tsx", "mat"].contains(&x.as_str()))
        {
            seen += 1;
            assert_eq!(v["media"], "other", "{line}");
            assert_eq!(reps.len(), 1, "standalone: {line}");
        }
    }
    assert_eq!(seen, 10, "ten display-format assets (two SVGs)");
    let manifest = std::fs::read_dir(pack_dir.join("releases"))
        .unwrap()
        .flatten()
        .find(|f| {
            f.file_name()
                .to_string_lossy()
                .ends_with(".manifest.ndjson")
        })
        .unwrap()
        .path();
    let text = std::fs::read_to_string(manifest).unwrap();
    let k_of = |p: &str| -> String {
        text.lines()
            .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
            .find(|v| v["p"] == p)
            .map(|v| v["k"].as_str().unwrap().to_owned())
            .unwrap()
    };
    assert_eq!(k_of("Misc/crate.svg"), "other/svg");
    assert_eq!(k_of("Mesh/cube.stl"), "other/stl");
    assert_eq!(k_of("Materials/Red.mat"), "other/mat");
    // The SVG next to an FBX of the same name is its own asset; the FBX has no SVG companion.
    let r = e.reader();
    let crates: Vec<_> = e
        .assets(&r, "mx")
        .into_iter()
        .filter(|a| a.1 == "crate")
        .collect();
    assert_eq!(crates.len(), 2, "{crates:?}");
    for (id, _, media) in &crates {
        let d = r.asset(id).unwrap();
        assert_eq!(d.reps.len(), 1, "{d:?}");
        assert!(d.companions.is_empty(), "{d:?}");
        match media.as_str() {
            "model" => assert_eq!(d.reps[0].path, "Misc/crate.fbx"),
            "image" => assert_eq!(
                (d.reps[0].path.as_str(), d.kind.as_str()),
                ("Misc/crate.svg", "vector")
            ),
            other => panic!("unexpected media {other}"),
        }
    }
}

// ------------------------------------------------------------------ hidden formats (§19.25.6)

fn hidden_pack(e: &Env) {
    e.add_pack(
        "hd",
        &[
            (
                "Docs/site.url",
                b"[InternetShortcut]\nURL=https://example.invalid/\n".to_vec(),
            ),
            (
                "Docs/readme.url",
                b"[InternetShortcut]\nURL=https://example.invalid/r\n".to_vec(),
            ),
            (
                "Data/atlas.xml",
                b"<TextureAtlas imagePath=\"none.png\"></TextureAtlas>".to_vec(),
            ),
            ("Art/Wall.png", fx::flat(4, 4, [9, 9, 9, 255])),
            ("Art/wall_b.png", fx::flat(4, 4, [8, 8, 8, 255])),
            ("Vector/wall.svg", fx::svg()),
        ],
    );
}

#[test]
fn exclude_formats_semantics() {
    let e = Env::new();
    hidden_pack(&e);
    let r = e.reader();
    let snap = r.snapshot();
    let hide = vec!["url".to_owned(), "xml".to_owned()];
    let f = |formats: &[&str], exclude: &[String]| Filters {
        formats: formats.iter().map(|s| (*s).to_owned()).collect(),
        exclude_formats: exclude.to_vec(),
        ..Default::default()
    };

    // Nothing hidden: all six.
    assert_eq!(snap.ranked_rows("", &f(&[], &[])).unwrap().rows.len(), 6);
    // Hidden url + xml: three left out, counted in hidden_excluded.
    let rr = snap.ranked_rows("", &f(&[], &hide)).unwrap();
    assert_eq!((rr.rows.len(), rr.hidden_excluded), (3, 3));
    // A query narrows both.
    let rr = snap.ranked_rows("readme", &f(&[], &hide)).unwrap();
    assert_eq!((rr.rows.len(), rr.hidden_excluded), (0, 1));
    let rr = snap.ranked_rows("wall", &f(&[], &hide)).unwrap();
    assert_eq!((rr.rows.len(), rr.hidden_excluded), (3, 0));
    // Naming a hidden format shows it (the effective set is hidden minus formats).
    let rr = snap.ranked_rows("", &f(&["xml"], &hide)).unwrap();
    assert_eq!((rr.rows.len(), rr.hidden_excluded), (1, 0));
    let rr = snap.ranked_rows("", &f(&["XML"], &hide)).unwrap();
    assert_eq!(rr.rows.len(), 1, "case-insensitive");
    // Unknown formats hide nothing.
    let rr = snap.ranked_rows("", &f(&[], &["nope".to_owned()])).unwrap();
    assert_eq!((rr.rows.len(), rr.hidden_excluded), (6, 0));

    // The search page reports the same and its total leaves them out; the reader echoes the
    // applied set.
    let resp = r
        .search(&SearchRequest {
            query: String::new(),
            filters: f(&[], &hide),
            level: Level::Assets,
            limit: 100,
            cursor: None,
        })
        .unwrap();
    assert_eq!((resp.total, resp.hidden_excluded), (3, 3));
    assert_eq!(resp.hidden_formats, ["url", "xml"]);
    let resp = r
        .search(&SearchRequest {
            filters: f(&["xml"], &hide),
            limit: 100,
            ..Default::default()
        })
        .unwrap();
    assert_eq!((resp.total, resp.hidden_excluded), (1, 0));
    assert_eq!(resp.hidden_formats, ["url"]);
    // No exclusion (the CLI): nothing changes, nothing is reported.
    let resp = r
        .search(&SearchRequest {
            limit: 100,
            ..Default::default()
        })
        .unwrap();
    assert_eq!((resp.total, resp.hidden_excluded), (6, 0));
    assert!(resp.hidden_formats.is_empty());
    let j = serde_json::to_value(&resp).unwrap();
    assert!(j.get("hiddenFormats").is_none() && j.get("hiddenExcluded").is_none());
    // A cursor belongs to its exclusion.
    let page = snap
        .search(&SearchRequest {
            filters: f(&[], &hide),
            limit: 1,
            ..Default::default()
        })
        .unwrap();
    let c = page.next_cursor.unwrap();
    assert!(snap
        .search(&SearchRequest {
            limit: 1,
            cursor: Some(c),
            ..Default::default()
        })
        .is_err());

    // Facet counts: hidden rows count only in the `format` group and in hidden_excluded; the
    // group lists every format alphabetically, hidden ones included.
    let fc = snap.facet_counts("", &f(&[], &hide), 50).unwrap();
    assert_eq!((fc.total, fc.hidden_excluded), (3, 3));
    let group = |name: &str| -> Vec<(String, usize)> {
        fc.facets
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.clone())
            .unwrap_or_default()
    };
    assert_eq!(
        group("format"),
        [
            ("png".to_owned(), 2),
            ("svg".to_owned(), 1),
            ("url".to_owned(), 2),
            ("xml".to_owned(), 1)
        ]
    );
    let packs = group("pack");
    assert_eq!(
        packs,
        [("hd".to_owned(), 3)],
        "hidden rows count in format only"
    );
    let kinds: usize = group("kind")
        .iter()
        .filter(|(k, _)| k == "other")
        .map(|(_, n)| n)
        .sum();
    assert_eq!(kinds, 0);
}

#[test]
fn format_group_is_alphabetical_and_never_cut_below_200() {
    let e = Env::new();
    // 210 one-file assets with 210 different (made-up) extensions, in reverse order.
    let files: Vec<(String, Vec<u8>)> = (0..210)
        .rev()
        .map(|i| (format!("F/f{i:03}.x{i:03}"), format!("{i}").into_bytes()))
        .collect();
    let refs: Vec<(&str, Vec<u8>)> = files.iter().map(|(p, b)| (p.as_str(), b.clone())).collect();
    e.add_pack("many", &refs);
    let r = e.reader();
    let fc = r
        .snapshot()
        .facet_counts("", &Filters::default(), 50)
        .unwrap();
    let formats = &fc.facets.iter().find(|(n, _)| n == "format").unwrap().1;
    assert_eq!(formats.len(), 200, "never cut below 200");
    assert_eq!(formats[0].0, "x000");
    assert_eq!(formats[199].0, "x199");
    assert!(formats.windows(2).all(|w| w[0].0 < w[1].0));
    assert!(
        fc.other.contains(&("format".to_owned(), 10)),
        "{:?}",
        fc.other
    );
    // Other groups keep their cap.
    let packs = &fc.facets.iter().find(|(n, _)| n == "pack").unwrap().1;
    assert_eq!(packs.len(), 1);
}

#[test]
fn taxonomy_lists_formats_alphabetically_with_hidden_marks() {
    let e = Env::new();
    hidden_pack(&e);
    let t = e.reader().taxonomy(None).unwrap();
    let got: Vec<(String, usize, bool)> = t
        .formats
        .iter()
        .map(|f| (f.name.clone(), f.count, f.hidden))
        .collect();
    assert_eq!(
        got,
        [
            ("png".to_owned(), 2, false),
            ("svg".to_owned(), 1, false),
            ("url".to_owned(), 2, true),
            ("xml".to_owned(), 1, true)
        ],
        "default hidden formats (meta, url, xml; no .meta file here)"
    );
    // A single facet does not list formats.
    assert!(e
        .reader()
        .taxonomy(Some("theme"))
        .unwrap()
        .formats
        .is_empty());
}

#[test]
fn hidden_formats_config() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    let file = data.join("config.toml");
    let resolve = || {
        Config::resolve_with(&Flags::default(), &data, &|_| None)
            .unwrap()
            .hidden_formats()
            .to_vec()
    };
    // Absent file, absent key: the default (§19.25.8 item 3; `txt` since §19.26.1).
    assert_eq!(resolve(), ["meta", "txt", "url", "xml"]);
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(
        &file,
        "assetarium = 1\n# the catalog\ncatalog = '/somewhere/cat'\n",
    )
    .unwrap();
    assert_eq!(resolve(), ["meta", "txt", "url", "xml"]);
    // `[]` hides nothing.
    std::fs::write(
        &file,
        "assetarium = 1\ncatalog = '/somewhere/cat'\n[search]\nhidden_formats = []\n",
    )
    .unwrap();
    assert!(resolve().is_empty());
    // Invalid entries are dropped; case is folded; duplicates go; order is alphabetical.
    std::fs::write(
        &file,
        "assetarium = 1\n[search]\nhidden_formats = [\"XML\", \"bad format\", \"-x\", \"fbx-unity\", \"xml\", \"a234567890123456\", \"a2345678901234567\", 7]\n",
    )
    .unwrap();
    assert_eq!(
        read_hidden_formats(&file),
        ["a234567890123456", "fbx-unity", "xml"]
    );
    // A key that is not a list keeps the default; so does an unreadable file.
    std::fs::write(&file, "[search]\nhidden_formats = \"xml\"\n").unwrap();
    assert_eq!(read_hidden_formats(&file), ["meta", "txt", "url", "xml"]);
    std::fs::write(&file, "this is = = not toml").unwrap();
    assert_eq!(read_hidden_formats(&file), ["meta", "txt", "url", "xml"]);
    // A list saved before §19.26.1 (the old default) is kept as saved: no `txt`.
    std::fs::write(
        &file,
        "[search]\nhidden_formats = [\"meta\", \"url\", \"xml\"]\n",
    )
    .unwrap();
    assert_eq!(read_hidden_formats(&file), ["meta", "url", "xml"]);

    // Writing keeps `catalog`, comments and other keys; returns the normalized list.
    std::fs::write(
        &file,
        "assetarium = 1\n# the catalog\ncatalog = '/somewhere/cat'\n\n[search]\nother_key = 3\n",
    )
    .unwrap();
    let written = write_hidden_formats(&data, &["Tga", "url", "no!"]).unwrap();
    assert_eq!(written, ["tga", "url"]);
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("catalog = '/somewhere/cat'"), "{text}");
    assert!(text.contains("# the catalog"), "{text}");
    assert!(text.contains("other_key = 3"), "{text}");
    assert_eq!(read_hidden_formats(&file), ["tga", "url"]);
    let cfg = Config::resolve_with(&Flags::default(), &data, &|_| None).unwrap();
    assert_eq!(cfg.catalog.as_deref(), Some(Path::new("/somewhere/cat")));
    assert_eq!(cfg.hidden_formats(), ["tga", "url"]);
    // `[]` round-trips; a fresh data folder gets the file.
    assert!(write_hidden_formats(&data, &[] as &[&str])
        .unwrap()
        .is_empty());
    assert!(resolve().is_empty());
    let fresh = tmp.path().join("fresh");
    assert_eq!(write_hidden_formats(&fresh, &["xml"]).unwrap(), ["xml"]);
    assert_eq!(read_hidden_formats(&fresh.join("config.toml")), ["xml"]);
    // At most 64 kept.
    let many: Vec<String> = (0..80).map(|i| format!("f{i:02}")).collect();
    let (kept, dropped) = normalize_hidden_formats(&many);
    assert_eq!((kept.len(), dropped.len()), (64, 16));
    // A `search` key that is not a table is replaced, not a panic.
    std::fs::write(&file, "search = 1\n").unwrap();
    assert_eq!(write_hidden_formats(&data, &["xml"]).unwrap(), ["xml"]);
    assert_eq!(read_hidden_formats(&file), ["xml"]);
}

// ------------------------------------------------------------------ previews (§19.25.3-5)

fn names_ids(e: &Env) -> BTreeMap<String, String> {
    index_assets(&e.cfg.index)
        .into_iter()
        .map(|(n, a)| (n, a.0))
        .collect()
}

/// Needs WP-72A (renderers and analyzers).
#[test]
fn with_72a_previews_render_every_new_format() {
    let _guard = HOOK.lock().unwrap_or_else(|e| e.into_inner());
    let e = Env::new();
    mixed(&e);
    let r = e.reader();
    let a = analyze(&e.cfg, &req(), &|_| {}).unwrap();
    assert!(a.complete, "{a:?}");
    let r2 = e.reader();
    let svc = PreviewService::new(&e.cfg).unwrap();
    let ids = names_ids(&e);
    for name in [
        "icon", "anim", "cube", "brick", "box", "plan", "level", "tiles", "Red",
    ] {
        let t = svc.thumb(&r2, &ids[name], 128).unwrap();
        assert!(
            !t.placeholder && t.problem.is_none(),
            "{name}: {:?}",
            t.problem
        );
        assert_eq!(t.mime, "image/webp", "{name}");
        // Cached now, and the cache-only path finds it without reading the pack.
        let c = svc.cached(&r2, &ids[name], 128).unwrap();
        assert_eq!(c.map(|c| c.key), Some(t.key.clone()), "{name}");
    }
    drop(r);
    // View sizes: PNG for raster assets, cached as `-s1024.png`; refused for the others.
    assert_eq!(VIEW_SIZES, [1024, 2048]);
    for name in ["icon", "anim", "plan", "level", "Red"] {
        let v = svc.view(&r2, &ids[name], 1024).unwrap();
        assert!(
            !v.placeholder && v.problem.is_none(),
            "{name}: {:?}",
            v.problem
        );
        assert_eq!(v.mime, "image/png", "{name}");
        assert!(v.bytes.starts_with(b"\x89PNG"), "{name}");
        // A DXF view is cached under the key plus `-w2` (wider lines, §19.25.8 item 2).
        let ckey = if name == "plan" {
            format!("{}{}", v.key, asset_catalog::preview::DXF_VIEW_SUFFIX)
        } else {
            v.key.clone()
        };
        let h = blake3::hash(ckey.as_bytes()).to_hex().to_string();
        let file = e
            .thumbs_dir()
            .join(&h[..2])
            .join(format!("{h}-r1-s1024.png"));
        assert!(file.is_file(), "{name}: {}", file.display());
        let cached = svc.cached_view(&r2, &ids[name], 1024).unwrap().unwrap();
        assert_eq!(cached.bytes, v.bytes);
    }
    let svg2048 = svc.view(&r2, &ids["icon"], 2048).unwrap();
    let img = asset_render::encode::decode_thumb(&svg2048.bytes);
    // decode_thumb caps at 4096 px a side: a 2048 view decodes.
    let img = img.unwrap();
    assert_eq!(img.width.max(img.height), 2048);
    for name in ["cube", "box", "tiles", "tilesheet"] {
        assert!(
            matches!(
                svc.view(&r2, &ids[name], 1024),
                Err(CatalogError::NotFound(_))
            ),
            "{name}"
        );
        assert!(matches!(
            svc.cached_view(&r2, &ids[name], 1024),
            Err(CatalogError::NotFound(_))
        ));
    }
    assert!(matches!(
        svc.view(&r2, &ids["icon"], 512),
        Err(CatalogError::NotFound(_))
    ));
    // Thumbnail sizes never reach the view size (512 is the largest thumbnail).
    let t = svc.thumb(&r2, &ids["icon"], 1024).unwrap();
    assert_eq!(t.mime, "image/webp");

    // A job over the mixed-format pack completes with nothing failed but the junk FBX (`Misc/
    // crate.fbx` is not a real FBX; FBX-only models render since WP-76, contract v5 §19.26.2).
    let rep = svc
        .warm(
            &r2,
            &ThumbsRequest {
                sizes: vec![64, 256],
                threads: 2,
                ..Default::default()
            },
            &|_| {},
        )
        .unwrap();
    assert!(rep.complete, "{rep:?}");
    assert_eq!(rep.failed, 1, "{rep:?}");
    assert_eq!(
        rep.assets,
        rep.rendered + rep.cached + rep.placeholders + rep.failed + rep.skipped
    );
}

/// Runs on the stubs: a job over the mixed pack completes and accounts for every asset (renders
/// of the new formats fail on the stubs and are counted, never escape as panics).
#[test]
fn mixed_format_jobs_complete() {
    let _guard = HOOK.lock().unwrap_or_else(|e| e.into_inner());
    let e = Env::new();
    mixed(&e);
    let a = analyze(&e.cfg, &req(), &|_| {}).unwrap();
    assert!(a.complete, "{a:?}");
    let r = e.reader();
    let svc = PreviewService::new(&e.cfg).unwrap();
    let rep = svc
        .warm(
            &r,
            &ThumbsRequest {
                sizes: vec![128],
                threads: 2,
                ..Default::default()
            },
            &|_| {},
        )
        .unwrap();
    assert!(rep.complete, "{rep:?}");
    assert_eq!(rep.assets, 15, "{rep:?}");
    assert_eq!(
        rep.assets,
        rep.rendered + rep.cached + rep.placeholders + rep.failed + rep.skipped
    );
}

/// Needs WP-72A (the `tiled` analyzer gives the analysis-row path).
#[test]
fn with_72a_dependency_keys_cover_the_tileset_image() {
    let _guard = HOOK.lock().unwrap_or_else(|e| e.into_inner());
    let e = Env::new();
    let pack = |sheet: Vec<u8>| -> Vec<(&'static str, Vec<u8>)> {
        vec![
            ("Maps/level.tmx", fx::tmx("tiles.tsx")),
            ("Maps/tiles.tsx", fx::tsx("tilesheet.png")),
            ("Maps/tilesheet.png", sheet),
        ]
    };
    e.add_pack("pa", &pack(fx::tilesheet([1, 2, 3, 255], [4, 5, 6, 255])));
    e.add_pack("pb", &pack(fx::tilesheet([1, 2, 3, 255], [4, 5, 7, 255])));
    let r = e.reader();
    let ids_of = |pk: &str| -> (String, String) {
        let a = e.assets(&r, pk);
        let f = |n: &str| a.iter().find(|x| x.1 == n).unwrap().0.clone();
        (f("level"), f("tiles"))
    };
    let (la, ta) = ids_of("pa");
    let (lb, tb) = ids_of("pb");
    // Before analysis the dependencies come from the bytes.
    let va = format_view(&r, &la).unwrap().unwrap();
    let vb = format_view(&r, &lb).unwrap().unwrap();
    assert!(va.key.starts_with("rk:"));
    assert_ne!(
        va.key, vb.key,
        "a changed tileset image changes the TMX key"
    );
    assert_ne!(
        format_view(&r, &ta).unwrap().unwrap().key,
        format_view(&r, &tb).unwrap().unwrap().key,
        "and the TSX key"
    );
    let deps: Vec<Option<String>> = va.deps.iter().map(|d| d.rel.clone()).collect();
    assert_eq!(
        deps,
        [
            Some("Maps/tiles.tsx".to_owned()),
            Some("Maps/tilesheet.png".to_owned())
        ]
    );
    // The same TMX blob in both packs.
    let ha = r.asset(&la).unwrap().reps[0].hash.clone();
    assert_eq!(ha, r.asset(&lb).unwrap().reps[0].hash);
    // After analysis the dependencies come from the row: the key is the same.
    analyze(&e.cfg, &req(), &|_| {}).unwrap();
    let r = e.reader();
    assert_eq!(format_view(&r, &la).unwrap().unwrap().key, va.key);
    assert_eq!(format_view(&r, &lb).unwrap().unwrap().key, vb.key);
    // Single-file formats keep the blob key.
    let e2 = Env::new();
    e2.add_pack("pc", &[("V/a.svg", fx::svg())]);
    let r2 = e2.reader();
    let id = e2.assets(&r2, "pc")[0].0.clone();
    let v = format_view(&r2, &id).unwrap().unwrap();
    assert_eq!(v.key, r2.asset(&id).unwrap().reps[0].hash);
    assert!(v.raster && v.deps.is_empty());
}

/// A cache lookup without an analysis row must return None without reading a pack.
/// A subsequent uncached view establishes that the read hook is active.
#[test]
fn cache_only_path_never_reads_for_dependency_formats() {
    let _g = HOOK.lock().unwrap_or_else(|e| e.into_inner());
    let e = Env::new();
    mixed(&e);
    let r = e.reader();
    let svc = PreviewService::new(&e.cfg).unwrap();
    let ids = names_ids(&e);
    let log: Arc<Mutex<Vec<PathBuf>>> = Arc::default();
    let l = log.clone();
    set_read_hook(Some(Arc::new(move |p| {
        l.lock().unwrap().push(p.to_path_buf())
    })));
    for name in ["level", "tiles", "box", "Red", "icon", "cube"] {
        assert!(svc.cached(&r, &ids[name], 128).unwrap().is_none(), "{name}");
    }
    assert!(svc.cached_view(&r, &ids["icon"], 1024).unwrap().is_none());
    let cached_reads = std::mem::take(&mut *log.lock().unwrap());
    // Positive control: resolving a fresh TMX view must exercise the same hook.
    let view = format_view(&r, &ids["level"]);
    set_read_hook(None);
    assert!(cached_reads.is_empty(), "{cached_reads:?}");
    assert!(view.unwrap().is_some());
    assert!(log.lock().unwrap().iter().any(|p| p.starts_with(e.base())));
}

/// Needs WP-72A (`unitymat` and `tiled` analyzers, renderers).
#[test]
fn with_72a_unity_guid_resolves_through_meta_files() {
    let _guard = HOOK.lock().unwrap_or_else(|e| e.into_inner());
    let e = Env::new();
    let other_guid = "fedcba9876543210fedcba9876543210";
    e.add_pack(
        "um",
        &[
            ("Materials/Red.mat", fx::unity_mat("Red", fx::RED_GUID)),
            ("Materials/Lost.mat", fx::unity_mat("Lost", other_guid)),
            ("Textures/red.png", fx::flat(8, 8, [255, 255, 255, 255])),
            ("Textures/red.png.meta", fx::unity_meta(fx::RED_GUID)),
            // Too far away (a grandchild of the parent): never scanned.
            ("Far/Deep/lost.png", fx::flat(8, 8, [1, 1, 1, 255])),
            ("Far/Deep/lost.png.meta", fx::unity_meta(other_guid)),
            // A TMX may not ask for a GUID.
            (
                "Maps/odd.tmx",
                String::from_utf8(fx::tmx("unity-guid:0123456789abcdef0123456789abcdef"))
                    .unwrap()
                    .into_bytes(),
            ),
        ],
    );
    let r = e.reader();
    let ids = names_ids(&e);
    let red = format_view(&r, &ids["Red"]).unwrap().unwrap();
    assert!(red.raster);
    assert_eq!(red.deps.len(), 1);
    assert_eq!(red.deps[0].uri, format!("unity-guid:{}", fx::RED_GUID));
    assert_eq!(red.deps[0].rel.as_deref(), Some("Textures/red.png"));
    let lost = format_view(&r, &ids["Lost"]).unwrap().unwrap();
    assert_eq!(lost.deps[0].rel, None, "a grandchild folder is not scanned");
    let odd = format_view(&r, &ids["odd"]).unwrap().unwrap();
    assert!(odd.deps.iter().all(|d| d.rel.is_none()), "{:?}", odd.deps);
    // The analysis records the texture as found; the swatch renders with it.
    analyze(&e.cfg, &req(), &|_| {}).unwrap();
    let r = e.reader();
    let a = asset_catalog::analysis::asset_analysis(&r, &ids["Red"]).unwrap();
    let facts = &a.reps[0].facts["facts"];
    assert_eq!(facts["textures"][0]["found"], true, "{facts}");
    let svc = PreviewService::new(&e.cfg).unwrap();
    let t = svc.thumb(&r, &ids["Red"], 64).unwrap();
    assert!(!t.placeholder, "{:?}", t.problem);
}

/// Needs WP-72A for the renders; the resolution part (no read outside the pack) holds either way.
#[test]
fn with_72a_external_references_are_never_read() {
    let _g = HOOK.lock().unwrap_or_else(|e| e.into_inner());
    let e = Env::new();
    // Real files outside the pack folder, where hostile references point.
    let outside = e.base().join("src").join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("evil.tsx"), fx::tsx("secret.png")).unwrap();
    std::fs::write(outside.join("secret.png"), fx::flat(4, 4, [1, 2, 3, 255])).unwrap();
    std::fs::write(outside.join("SECRET.PNG"), fx::flat(4, 4, [1, 2, 3, 255])).unwrap();
    e.add_pack(
        "ev",
        &[
            ("Maps/evil.tmx", fx::tmx("../../outside/evil.tsx")),
            ("Maps/abs.tmx", fx::tmx("/etc/hosts")),
            ("Maps/img.tsx", fx::tsx("../../outside/secret.png")),
            ("Mesh/evil.3ds", fx::tds("..\\..\\outside\\SECRET.PNG")),
            ("Vector/evil.svg", fx::svg_external()),
            ("Materials/M.mat", fx::unity_mat("M", fx::RED_GUID)),
        ],
    );
    let pack_root = e.pack_dir("ev").canonicalize().unwrap();
    let log: Arc<Mutex<Vec<PathBuf>>> = Arc::default();
    let l = log.clone();
    set_read_hook(Some(Arc::new(move |p| {
        l.lock().unwrap().push(p.to_path_buf())
    })));
    let run = std::panic::catch_unwind(|| {
        let r = e.reader();
        let ids = names_ids(&e);
        for name in ["evil", "abs", "img", "M"] {
            if let Some(v) = format_view(&r, &ids[name]).unwrap() {
                assert!(
                    v.deps.iter().all(|d| d.rel.is_none()),
                    "{name}: {:?}",
                    v.deps
                );
            }
        }
        let _ = analyze(&e.cfg, &req(), &|_| {});
        let r = e.reader();
        let svc = PreviewService::new(&e.cfg).unwrap();
        for id in ids.values() {
            let _ = svc.thumb(&r, id, 64);
            let _ = svc.view(&r, id, 1024);
        }
    });
    set_read_hook(None);
    run.unwrap();
    // The hook is process-wide: other tests of this binary read their own temporary packs.
    let mine = e.base();
    let read: Vec<PathBuf> = log
        .lock()
        .unwrap()
        .iter()
        .filter(|p| p.starts_with(&mine))
        .cloned()
        .collect();
    assert!(!read.is_empty());
    for p in &read {
        assert!(
            p.starts_with(&pack_root),
            "read outside the pack: {}",
            p.display()
        );
    }
    assert!(read.iter().all(|p| !p.starts_with(&outside)));
}
