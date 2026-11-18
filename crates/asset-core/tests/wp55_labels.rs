//! WP-55: what the index does with tag files and `tags.yaml` that hold values it must not trust
//! (M2, L3), the `provisional` tag (M5) and measured facets (M1).
#[path = "fixtures/wp17/common.rs"]
mod common;

use std::collections::BTreeMap;

use asset_core::classify::effective::{effective, Inputs};
use asset_core::classify::tagfile::{self, TagFile, TagFileHeader, TagSource};
use asset_core::classify::Label;
use asset_core::clock::FixedClock;
use asset_core::index::schema;
use asset_core::index::sync::sync;
use common::*;

fn header(source: TagSource) -> TagFileHeader {
    TagFileHeader {
        format: 1,
        pack: "dungeon-kit".into(),
        source,
        rules_version: None,
        model: None,
        prompt: None,
        taxonomy: "1".into(),
        batches: vec![],
        accepted: None,
        created: String::new(),
    }
}

fn label(a: &str, category: &str, conf: f32) -> Label {
    Label {
        a: a.into(),
        category: Some(category.into()),
        conf,
        ..Label::default()
    }
}

#[test]
fn index_drops_untrusted_values_and_stale_llm_lines() {
    let dir = tempfile::tempdir().unwrap();
    let (cat, ..) = two_pack_catalog(dir.path());
    let db = dir.path().join("index.sqlite3");
    let pack = catalog_pack_dir(&cat, "dungeon-kit");
    let folder = "Dungeon Pack 1.1";
    let blue = asset_id("dungeon-kit", folder, "banner_blue");
    let red = asset_id("dungeon-kit", folder, "banner_red");
    let torch = asset_id("dungeon-kit", folder, "torch");
    let wall = asset_id("dungeon-kit", folder, "wall_corner");
    let clock = FixedClock("2026-11-20T10:00:00Z".into());

    // The current primary blob of the torch, as the index sees it.
    sync(&cat, &db).unwrap();
    let blob_of = |id: &str| -> String {
        let conn = schema::open_reader(&db).unwrap();
        conn.query_row(
            "SELECT f.hash FROM representations r JOIN files f ON f.id = r.file_id WHERE r.asset_id = ?1 ORDER BY r.format LIMIT 1",
            [id],
            |r| r.get(0),
        )
        .unwrap()
    };
    let torch_blob = blob_of(&torch);
    let wall_blob = blob_of(&wall);

    // Hand-edited rules file: a category and a facet value outside the taxonomy.
    let mut bad = label(&blue, "no-such-category", 0.9);
    bad.facets.insert("theme".into(), "no-such-theme".into());
    bad.facets.insert("style".into(), "pixel".into());
    tagfile::write(
        &pack.join(tagfile::RULES_FILE),
        &TagFile {
            header: header(TagSource::Rules),
            lines: vec![bad],
        },
        &clock,
    )
    .unwrap();
    // LLM lines: one for the file as it is, one made for a file that has since changed.
    let mut fresh = label(&torch, "light", 0.9);
    fresh.blob = Some(torch_blob);
    let mut stale = label(&wall, "building-part", 0.9);
    stale.blob = Some(format!("{}{}", &wall_blob[..wall_blob.len() - 2], "00"));
    tagfile::write(
        &pack.join(tagfile::LLM_FILE),
        &TagFile {
            header: header(TagSource::Llm),
            lines: vec![fresh, stale],
        },
        &clock,
    )
    .unwrap();
    // A hand-edited tags.yaml with a category outside the taxonomy.
    std::fs::write(
        pack.join("tags.yaml"),
        format!("assetarium: 1\nassets:\n  {red}:\n    category: nonsense\n    facets:\n      theme: nonsense\n"),
    )
    .unwrap();

    let rep = sync(&cat, &db).unwrap();
    let all = rep.warnings.join("\n");
    assert!(
        all.contains("tags.rules.ndjson: dropped 0 kind(s), 1 categor"),
        "{all}"
    );
    assert!(all.contains("tags.yaml: dropped 2"), "{all}");
    assert!(all.contains("1 LLM label(s)"), "{all}");

    let conn = schema::open_reader(&db).unwrap();
    let cat_of = |id: &str| -> Option<String> {
        conn.query_row("SELECT category FROM assets WHERE id=?1", [id], |r| {
            r.get(0)
        })
        .unwrap()
    };
    assert_eq!(cat_of(&blue), None, "category outside the taxonomy dropped");
    assert_eq!(cat_of(&red), None, "override outside the taxonomy dropped");
    assert_eq!(
        cat_of(&torch).as_deref(),
        Some("light"),
        "current blob kept"
    );
    assert_eq!(cat_of(&wall), None, "stale LLM line ignored");
    let facets: Vec<(String, String)> = {
        let mut st = conn
            .prepare("SELECT name, value FROM facets WHERE asset_id = ?1 ORDER BY name")
            .unwrap();
        st.query_map([&blue], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    };
    assert_eq!(facets, [("style".to_owned(), "pixel".to_owned())]);
}

#[test]
fn provisional_categories_carry_a_tag_row() {
    let dir = tempfile::tempdir().unwrap();
    let (cat, ..) = two_pack_catalog(dir.path());
    let db = dir.path().join("index.sqlite3");
    let pack = catalog_pack_dir(&cat, "dungeon-kit");
    let folder = "Dungeon Pack 1.1";
    let red = asset_id("dungeon-kit", folder, "banner_red");
    let blue = asset_id("dungeon-kit", folder, "banner_blue");
    let torch = asset_id("dungeon-kit", folder, "torch");
    let clock = FixedClock("2026-11-20T10:00:00Z".into());
    let mut folder_only = label(&red, "prop", 0.7);
    folder_only.provisional = true;
    folder_only.rule = Some("role:folder:props".into());
    let final_rule = label(&blue, "sign-decor", 0.9);
    tagfile::write(
        &pack.join(tagfile::RULES_FILE),
        &TagFile {
            header: header(TagSource::Rules),
            lines: vec![folder_only, final_rule],
        },
        &clock,
    )
    .unwrap();
    let mut llm = label(&torch, "light", 0.8);
    llm.provisional = true;
    tagfile::write(
        &pack.join(tagfile::LLM_FILE),
        &TagFile {
            header: header(TagSource::Llm),
            lines: vec![llm],
        },
        &clock,
    )
    .unwrap();
    sync(&cat, &db).unwrap();
    let conn = schema::open_reader(&db).unwrap();
    let prov = |id: &str| -> Option<(String, bool)> {
        conn.query_row(
            "SELECT source, provisional FROM tags WHERE asset_id=?1 AND tag='provisional'",
            [id],
            |r| Ok((r.get(0)?, r.get::<_, i64>(1)? != 0)),
        )
        .ok()
    };
    assert_eq!(prov(&red), Some(("rules".into(), true)));
    assert_eq!(prov(&torch), Some(("llm".into(), true)));
    assert_eq!(prov(&blue), None, "a final category is not provisional");
}

#[test]
fn model_and_rules_never_replace_measured_facets() {
    let kind_media: BTreeMap<String, String> = [("model".to_owned(), "model".to_owned())]
        .into_iter()
        .collect();
    let fact = vec![
        ("rigged".to_owned(), "true".to_owned()),
        ("tile_size".to_owned(), "16".to_owned()),
    ];
    let mut llm = label("ast_7k3f9q2m", "prop", 0.99);
    llm.provisional = true;
    llm.facets.insert("rigged".into(), "false".into());
    llm.facets.insert("tile_size".into(), "999".into());
    llm.facets.insert("style".into(), "pixel".into());
    let run = |llm_accepted: bool, ov: Option<&asset_core::classify::overlay::Override>| {
        effective(&Inputs {
            tier0_kind: "model",
            fact_facets: &fact,
            rules: None,
            llm: Some(&llm),
            llm_accepted,
            overlay: ov,
            kind_media: &kind_media,
        })
    };
    for accepted in [false, true] {
        let e = run(accepted, None);
        assert!(e.facets.contains(&("rigged".into(), "true".into(), "fact")));
        assert!(e
            .facets
            .contains(&("tile_size".into(), "16".into(), "fact")));
        assert!(e
            .facets
            .iter()
            .any(|(n, v, _)| n == "style" && v == "pixel"));
    }
    let ov = asset_core::classify::overlay::Override {
        facets: BTreeMap::from([("rigged".to_owned(), "false".to_owned())]),
        ..Default::default()
    };
    let e = run(false, Some(&ov));
    assert!(e
        .facets
        .contains(&("rigged".into(), "false".into(), "override")));
}

// ------------------------------------------------------------------------------ L5 and locks

mod overlay_writes {
    use std::collections::BTreeMap;
    use std::time::Duration;

    use asset_core::classify::overlay::{
        apply_edits, apply_edits_multi, merge_kits, KitDefFile, TagEdit,
    };
    use asset_core::clock::FixedClock;
    use asset_core::lock::CatalogLock;

    const A: &str = "ast_7k3f9q2m";

    fn edit(tag: &str) -> TagEdit {
        TagEdit {
            asset: A.into(),
            add: vec![tag.into()],
            ..TagEdit::default()
        }
    }

    #[test]
    fn multi_pack_edit_is_all_or_nothing() {
        let d = tempfile::tempdir().unwrap();
        for p in ["a", "b"] {
            std::fs::create_dir_all(d.path().join("packs").join(p)).unwrap();
        }
        let clock = FixedClock("2026-11-20T10:00:00Z".into());
        // Pack b's tags.yaml cannot be read, so its edit fails after pack a's succeeded.
        std::fs::write(d.path().join("packs/b/tags.yaml"), "assets: [unclosed\n").unwrap();
        let by_pack: BTreeMap<String, Vec<TagEdit>> = BTreeMap::from([
            ("a".to_owned(), vec![edit("one")]),
            ("b".to_owned(), vec![edit("two")]),
        ]);
        let err = apply_edits_multi(d.path(), &by_pack, &clock);
        assert!(err.is_err());
        assert!(
            !d.path().join("packs/a/tags.yaml").exists(),
            "pack a is put back as it was"
        );
        assert_eq!(
            std::fs::read_to_string(d.path().join("packs/b/tags.yaml")).unwrap(),
            "assets: [unclosed\n"
        );
        // Both good: both written.
        std::fs::remove_file(d.path().join("packs/b/tags.yaml")).unwrap();
        let ok = apply_edits_multi(d.path(), &by_pack, &clock).unwrap();
        assert!(ok["a"].written && ok["b"].written);
    }

    #[test]
    fn overlay_writes_honour_the_lock_wait_variable() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("packs/a")).unwrap();
        let clock = FixedClock("2026-11-20T10:00:00Z".into());
        let _held = CatalogLock::acquire(d.path(), Duration::from_millis(50)).unwrap();
        std::env::set_var("ASSETARIUM_LOCK_WAIT_MS", "150");
        let t = std::time::Instant::now();
        let e1 = apply_edits(d.path(), "a", &[edit("x")], &clock);
        let kits = BTreeMap::from([("k".to_owned(), KitDefFile::default())]);
        let e2 = merge_kits(d.path(), "a", &kits, false);
        std::env::remove_var("ASSETARIUM_LOCK_WAIT_MS");
        assert!(e1.is_err() && e2.is_err());
        assert!(
            t.elapsed() < Duration::from_secs(5),
            "waited the default 10 s: {:?}",
            t.elapsed()
        );
    }
}
