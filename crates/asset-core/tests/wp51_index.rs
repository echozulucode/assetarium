//! WP-51: the index build merges tags.rules.ndjson, tags.llm.ndjson and tags.yaml.
#[path = "fixtures/wp17/common.rs"]
mod common;

use asset_core::classify::overlay::{apply_edits, TagEdit};
use asset_core::classify::tagfile::{self, Acceptance, TagFile, TagFileHeader, TagSource};
use asset_core::classify::Label;
use asset_core::clock::FixedClock;
use asset_core::index::schema;
use asset_core::index::sync::sync;
use asset_core::search::catalog::{Catalog, Hit, SearchRequest};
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

fn hits(c: &Catalog, f: impl FnOnce(&mut SearchRequest)) -> Vec<String> {
    let mut r = SearchRequest {
        limit: 100,
        ..SearchRequest::default()
    };
    f(&mut r);
    c.search(&r)
        .unwrap()
        .hits
        .into_iter()
        .map(|h| match h {
            Hit::Asset(a) => a.name,
            Hit::File(_) => panic!(),
        })
        .collect()
}

type TagRow = (String, String, Option<String>, Option<f64>, bool);

#[test]
fn index_build_loads_labels() {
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

    sync(&cat, &db).unwrap();
    {
        let c = Catalog::open(&db).unwrap();
        assert!(hits(&c, |r| r.filters.categories = vec!["sign-decor".into()]).is_empty());
    }

    let mut l = Label {
        a: blue.clone(),
        category: Some("sign-decor".into()),
        conf: 0.9,
        rule: Some("dict:banner".into()),
        tags: vec!["banner".into()],
        ..Label::default()
    };
    l.facets.insert("colour".into(), "blue".into());
    let red_l = Label {
        a: red.clone(),
        category: Some("prop".into()),
        conf: 0.7,
        rule: Some("role:folder:props".into()),
        provisional: true,
        ..Label::default()
    };
    let rules = TagFile {
        header: header(TagSource::Rules),
        lines: vec![l, red_l],
    };
    tagfile::write(&pack.join(tagfile::RULES_FILE), &rules, &clock).unwrap();
    let llm_l = Label {
        a: torch.clone(),
        kind: Some("sprite".into()),
        category: Some("light".into()),
        conf: 0.82,
        tags: vec!["torch".into()],
        provisional: true,
        ..Label::default()
    };
    let llm = TagFile {
        header: header(TagSource::Llm),
        lines: vec![llm_l],
    };
    tagfile::write(&pack.join(tagfile::LLM_FILE), &llm, &clock).unwrap();
    let mut e = TagEdit {
        asset: wall.clone(),
        category: Some("building-part".into()),
        add: vec!["Corner".into()],
        ..TagEdit::default()
    };
    e.facets = vec![("theme".into(), Some("dungeon".into()))];
    let mut e2 = TagEdit {
        asset: red.clone(),
        remove: vec!["x".into()],
        ..TagEdit::default()
    };
    e2.category = Some("sign-decor".into());
    apply_edits(&cat, "dungeon-kit", &[e, e2], &clock).unwrap();

    sync(&cat, &db).unwrap();
    let c = Catalog::open(&db).unwrap();
    assert_eq!(
        hits(&c, |r| r.filters.categories = vec!["sign-decor".into()]),
        ["banner_blue", "banner_red"]
    );
    assert_eq!(
        hits(&c, |r| r.filters.categories = vec!["light".into()]),
        ["torch"]
    );
    assert_eq!(
        hits(&c, |r| r.filters.kinds = vec!["sprite".into()]),
        ["torch"],
        "refined kind"
    );
    assert_eq!(
        hits(&c, |r| r.filters.tags = vec!["corner".into()]),
        ["wall_corner"]
    );
    assert_eq!(
        hits(&c, |r| r.filters.facets =
            vec![("colour".into(), "blue".into())]),
        ["banner_blue"]
    );

    let conn = schema::open_reader(&db).unwrap();
    let row = |id: &str| -> Vec<TagRow> {
        let mut st = conn.prepare("SELECT tag, source, rule, confidence, provisional FROM tags WHERE asset_id=?1 ORDER BY tag, source").unwrap();
        st.query_map([id], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get::<_, i64>(4)? != 0,
            ))
        })
        .unwrap()
        .map(Result::unwrap)
        .collect()
    };
    assert_eq!(
        row(&blue),
        [(
            "banner".into(),
            "rules".into(),
            Some("dict:banner".into()),
            Some(f64::from(0.9f32)),
            false
        )]
    );
    let t: Vec<_> = row(&torch).into_iter().filter(|r| r.0 == "torch").collect();
    assert_eq!(
        (t[0].0.as_str(), t[0].1.as_str(), t[0].4),
        ("torch", "llm", true),
        "un-accepted LLM tags are provisional"
    );
    assert_eq!(row(&wall)[0].1, "override");
    let cat_of = |id: &str| -> Option<String> {
        conn.query_row("SELECT category FROM assets WHERE id=?1", [id], |r| {
            r.get(0)
        })
        .unwrap()
    };
    assert_eq!(
        cat_of(&red).as_deref(),
        Some("sign-decor"),
        "override beats the rules label"
    );

    // accepting the LLM run makes its tags final
    let mut accepted = tagfile::read(&pack.join(tagfile::LLM_FILE))
        .unwrap()
        .unwrap();
    accepted.header.accepted = Some(Acceptance {
        audit: "a1".into(),
        accuracy: 0.96,
        sample: 200,
    });
    tagfile::write(&pack.join(tagfile::LLM_FILE), &accepted, &clock).unwrap();
    sync(&cat, &db).unwrap();
    let conn = schema::open_reader(&db).unwrap();
    let prov: i64 = conn
        .query_row(
            "SELECT provisional FROM tags WHERE asset_id=?1 AND source='llm'",
            [&torch],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(prov, 0);
}
