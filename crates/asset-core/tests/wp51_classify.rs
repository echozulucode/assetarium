//! WP-51: classification engine, tag files, overlays, effective labels (contract §19.4).

use std::collections::BTreeMap;
use std::path::PathBuf;

use asset_core::classify::effective::{effective, Inputs};
use asset_core::classify::engine::{Engine, Unit};
use asset_core::classify::overlay::{
    apply_edits, merge_kits, read_overrides, KitDefFile, KitMemberDef, Override, TagDelta, TagEdit,
};
use asset_core::classify::schema::ClassRules;
use asset_core::classify::tagfile::{self, TagFile, TagFileHeader, TagSource};
use asset_core::classify::Label;
use asset_core::clock::FixedClock;
use asset_core::search::lists::Taxonomy;
use asset_core::{CoreError, GuardError};

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/wp51")
}

fn s4(publisher: &str) -> ClassRules {
    ClassRules::resolve(publisher, Some(&fixtures())).unwrap()
}

fn engine(publisher: &str) -> Engine {
    Engine::new(&s4(publisher), &Taxonomy::v1()).unwrap()
}

fn unit<'a>(
    name: &'a str,
    media: &'a str,
    tier0: &'a str,
    pack: &'a str,
    folders: &[&'a str],
) -> Unit<'a> {
    Unit {
        asset: "ast_7k3f9q2m",
        name,
        media,
        tier0_kind: tier0,
        subpack_folder: pack,
        folders: folders.to_vec(),
        ext: None,
        facts: None,
        blob: None,
    }
}

#[test]
fn schema_parse_merge_refuse_unknown() {
    let base = ClassRules::parse(
        "base.yaml",
        "$rules: 1\npublisher: default\nclassification:\n  version: default@1\n  stop: [kit]\n  phrases: { hot dog: food }\n  folder_roles: { props: prop }\n  dictionary: { visual: { food: [apple] } }\n  ground_packs: Base\n",
    )
    .unwrap();
    let publ = ClassRules::parse(
        "pub.yaml",
        "classification:\n  version: x@2\n  stop: [pack]\n  phrases: { ice cream: food }\n  folder_roles: { props: container, chars: character }\n  dictionary: { visual: { food: [pear], container: [apple] } }\n",
    )
    .unwrap();
    let m = base.extended_by(&publ);
    assert_eq!(m.version, "x@2", "scalars replace");
    assert_eq!(m.stop, ["kit", "pack"], "lists append");
    assert_eq!(m.phrases.len(), 2, "maps merge");
    assert_eq!(m.folder_roles["props"], "container", "publisher wins");
    assert_eq!(m.folder_roles["chars"], "character");
    assert_eq!(
        m.ground_packs.as_deref(),
        Some("Base"),
        "absent scalar keeps the default"
    );
    let v = &m.dictionary["visual"];
    assert_eq!(
        v["food"],
        ["pear"],
        "a token moves to the publisher's category"
    );
    assert_eq!(v["container"], ["apple"]);
    // empty and absent sections
    assert_eq!(
        ClassRules::parse("e", "classification: {}\n").unwrap(),
        ClassRules::default()
    );
    assert_eq!(
        ClassRules::parse("e", "$rules: 1\npublisher: x\n").unwrap(),
        ClassRules::default()
    );
    // unknown key refused
    let e = ClassRules::parse("t.yaml", "classification:\n  stopp: [a]\n").unwrap_err();
    assert!(matches!(e, CoreError::Yaml { .. }), "{e:?}");
    // validate
    let mut bad = ClassRules::default();
    bad.folder_roles.insert("x".into(), "not-a-category".into());
    bad.pack_kind.insert("Y".into(), "nokind".into());
    bad.pack_theme.insert("Z".into(), "not-a-theme".into());
    let p = bad.validate(&Taxonomy::v1());
    assert_eq!(p.len(), 3, "{p:?}");
    assert!(ClassRules::default().validate(&Taxonomy::v1()).is_empty());
}

#[test]
fn embedded_packs_validate_against_taxonomy_v1() {
    let t = Taxonomy::v1();
    for p in ["default", "kaykit", "kenney", "limezu"] {
        let r = ClassRules::resolve(p, None).unwrap();
        let problems = r.validate(&t);
        assert!(problems.is_empty(), "{p}: {problems:?}");
        Engine::new(&r, &t).unwrap();
    }
    assert!(ClassRules::resolve("nope", None).is_err());
}

#[test]
fn tokenize_s4_cases() {
    // Expected values were produced by spikes/s4-rules/classify_rules.py `Rules.tokenize`.
    let e = engine("kaykit");
    type Case<'a> = (&'a str, &'a [&'a str], &'a [&'a str], &'a [&'a str]);
    let cases: &[Case] = &[
        (
            "treePineTallLarge",
            &["tree", "pine"],
            &[],
            &["tall", "large"],
        ),
        ("Tree_5_D_Color6", &["tree"], &["color6"], &["5", "d"]),
        (
            "ME_Singles_City_Props_16x16_Bench_1",
            &["city", "props", "bench"],
            &[],
            &["16x16", "1"],
        ),
        (
            "banner_patternA_blue",
            &["banner", "pattern"],
            &["blue"],
            &["a"],
        ),
        ("impactMetal_001", &["impact", "metal"], &[], &["001"]),
        ("gray_Stone_v2", &["stone"], &["grey"], &[]),
        ("tile_0042", &["tile"], &[], &["0042"]),
        ("HTMLParser2Go", &["html", "parser2go"], &[], &[]),
        ("Wall_Doorway_Round", &["wall", "doorway"], &[], &["round"]),
        ("FBX_Gray Crate 3", &["crate"], &["grey"], &["3"]),
        ("eyePine", &["eye", "pine"], &[], &[]),
        ("Cube2d", &["cube2d"], &[], &[]),
    ];
    for (name, content, colours, variants) in cases {
        let t = e.tokens(name);
        let v = |x: &[&str]| x.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            (t.content, t.colours, t.variants),
            (v(content), v(colours), v(variants)),
            "{name}"
        );
    }
    let t = asset_core::classify::engine::tokenize(&s4("kaykit"), "gray_Stone_v2");
    assert_eq!(t.colours, ["grey"]);
}

#[test]
fn precedence_name_beats_folder() {
    let e = engine("kaykit");
    let l = e.classify(&unit(
        "banner_blue",
        "model",
        "model",
        "Dungeon Pack",
        &["props"],
    ));
    assert_eq!(l.category.as_deref(), Some("sign-decor"));
    assert_eq!(l.rule.as_deref(), Some("dict:banner"));
    assert_eq!(l.conf, 0.9);
    assert!(!l.provisional);
    assert_eq!(l.facets.get("colour").map(String::as_str), Some("blue"));
    assert_eq!(l.facets.get("theme").map(String::as_str), Some("dungeon"));
    assert_eq!(l.tags, ["banner"]);
    // folder role only: 0.7 and provisional
    let l = e.classify(&unit(
        "thing_blue",
        "model",
        "model",
        "Dungeon Pack",
        &["props"],
    ));
    assert_eq!(l.category.as_deref(), Some("prop"));
    assert_eq!(l.conf, 0.7);
    assert!(l.provisional);
    assert_eq!(l.rule.as_deref(), Some("role:folder:props"));
    // folder + pack roles corroborate: 0.9, not provisional
    let l = e.classify(&unit(
        "thing",
        "model",
        "model",
        "Fantasy Weapons Bits",
        &["props"],
    ));
    assert_eq!(l.conf, 0.5, "disagreeing roles are a conflict");
    let l = e.classify(&unit(
        "thing",
        "model",
        "model",
        "Furniture Bits",
        &["props"],
    ));
    assert_eq!(l.conf, 0.5);
    let l = e.classify(&unit(
        "thing",
        "model",
        "model",
        "RPG Tools",
        &["tools", "x"],
    ));
    assert_eq!(l.category.as_deref(), Some("tool"), "pack role alone");
    // nothing matches
    let l = e.classify(&unit("zzz", "model", "model", "Other", &[]));
    assert_eq!((l.category, l.conf), (None, 0.0));
    // a phrase beats single tokens
    let l = e.classify(&unit("hot_dog_stand", "model", "model", "Other", &[]));
    assert_eq!(l.category.as_deref(), Some("food"));
    // head noun: a trailing "props" decides
    let l = e.classify(&unit("tree_props", "model", "model", "Other", &[]));
    assert_eq!(l.category.as_deref(), Some("prop"));
}

#[test]
fn kind_refinement_stays_in_media() {
    let rules = ClassRules::parse(
        "r",
        "classification:\n  kind_folder_roles: { tiles: tile }\n  kind_tokens: { icon: icon }\n  pack_kind: { Icons: icon }\n",
    )
    .unwrap();
    let e = Engine::new(&rules, &Taxonomy::v1()).unwrap();
    let l = e.classify(&unit("grass_a", "image", "image", "Pack", &["Tiles"]));
    assert_eq!(l.kind.as_deref(), Some("tile"));
    let l = e.classify(&unit("thing", "model", "model", "Pack", &["tiles"]));
    assert_eq!(l.kind, None, "a model in a tiles folder stays a model");
    let l = e.classify(&unit("tiles", "audio", "audio", "Pack", &["tiles"]));
    assert_eq!(l.kind, None);
    let l = e.classify(&unit("sword_icon", "image", "image", "Pack", &[]));
    assert_eq!(l.kind.as_deref(), Some("icon"));
    let l = e.classify(&unit("x", "image", "image", "Icons Pack", &[]));
    assert_eq!(l.kind.as_deref(), Some("icon"));
    // an image no rule refines is a sprite at 0.7 (engine default), which caps the label
    let l = engine("kaykit").classify(&unit("banner", "image", "image", "Dungeon Pack", &[]));
    assert_eq!(l.kind.as_deref(), Some("sprite"));
    assert_eq!((l.category.as_deref(), l.conf), (Some("sign-decor"), 0.7));
    // an already refined Tier-0 kind (sheet) is kind-only and gets no category
    let l = e.classify(&unit("sword", "image", "sheet", "Pack", &[]));
    assert_eq!((l.kind, l.category, l.conf), (None, None, 0.0));
    assert_eq!(l.rule.as_deref(), Some("kind-only:sheet"));
}

#[test]
fn excluded_names_and_extensions() {
    let e = engine("kenney");
    let mut u = unit("License", "document", "document", "Pack", &[]);
    assert!(e.excluded(&u));
    u.name = "tree";
    u.ext = Some("PDF");
    assert!(e.excluded(&u));
    u.ext = Some("png");
    assert!(!e.excluded(&u));
}

fn header(source: TagSource) -> TagFileHeader {
    TagFileHeader {
        format: 1,
        pack: "p".into(),
        source,
        rules_version: Some("kaykit@3".into()),
        model: None,
        prompt: None,
        taxonomy: "1".into(),
        batches: vec![],
        accepted: None,
        created: String::new(),
    }
}

fn label(a: &str, cat: &str, conf: f32) -> Label {
    Label {
        a: a.into(),
        category: Some(cat.into()),
        conf,
        rule: Some("dict:x".into()),
        ..Label::default()
    }
}

#[test]
fn tagfile_roundtrip_sorted_deterministic() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join(tagfile::RULES_FILE);
    let mut l1 = label("ast_bbbbbbbb", "prop", 0.7);
    l1.provisional = true;
    l1.facets.insert("colour".into(), "blue".into());
    l1.facets.insert("theme".into(), "dungeon".into());
    l1.tags = vec!["banner".into()];
    l1.kind = Some("tile".into());
    let l0 = label("ast_aaaaaaaa", "food", 0.8199);
    let file = TagFile {
        header: header(TagSource::Rules),
        lines: vec![l1.clone(), l0.clone(), label("ast_aaaaaaaa", "food", 0.9)],
    };
    tagfile::write(&path, &file, &FixedClock("2026-11-20T10:00:00Z".into())).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    let mut it = text.lines();
    assert!(it.next().unwrap().starts_with(r#"{"$tags":1,"pack":"p","source":"rules","rules_version":"kaykit@3","taxonomy":"1","created":"2026-11-20"#));
    assert!(
        it.next()
            .unwrap()
            .starts_with(r#"{"a":"ast_aaaaaaaa","category":"food","conf":0.9,"#),
        "sorted, last duplicate wins"
    );
    assert!(it
        .next()
        .unwrap()
        .contains(r#""facets":{"colour":"blue","theme":"dungeon"},"tags":["banner"],"conf":0.7"#));
    let back = tagfile::read(&path).unwrap().unwrap();
    assert_eq!(back.lines.len(), 2);
    assert_eq!(back.lines[1], l1);
    assert_eq!(back.header.created, "2026-11-20T10:00:00Z");
    // identical input: byte-identical except `created`
    let p2 = d.path().join("again.ndjson");
    tagfile::write(&p2, &back, &FixedClock("2030-01-01T00:00:00Z".into())).unwrap();
    let a: Vec<&str> = text.lines().skip(1).collect();
    let b2 = std::fs::read_to_string(&p2).unwrap();
    let b: Vec<&str> = b2.lines().skip(1).collect();
    assert_eq!(a, b);
    let p3 = d.path().join("third.ndjson");
    tagfile::write(&p3, &back, &FixedClock("2026-11-20T10:00:00Z".into())).unwrap();
    assert_eq!(
        text,
        std::fs::read_to_string(&p3).unwrap(),
        "same clock, same bytes"
    );
    // absent and newer
    assert!(tagfile::read(&d.path().join("none")).unwrap().is_none());
    std::fs::write(
        d.path().join("new.ndjson"),
        "{\"$tags\":2,\"pack\":\"p\",\"source\":\"rules\",\"taxonomy\":\"1\",\"created\":\"x\"}\n",
    )
    .unwrap();
    let e = tagfile::read(&d.path().join("new.ndjson")).unwrap_err();
    assert!(
        matches!(
            e,
            CoreError::Guard(GuardError::NewerFormat { found: 2, .. })
        ),
        "{e:?}"
    );
    // out-of-taxonomy values are dropped and counted
    let mut lines = vec![label("ast_cccccccc", "weird", 0.9)];
    lines[0].facets.insert("colour".into(), "mauve".into());
    lines[0].facets.insert("style".into(), "pixel".into());
    lines[0].kind = Some("blob".into());
    let n = tagfile::drop_out_of_taxonomy(&mut lines, &Taxonomy::v1());
    assert_eq!((n.kinds, n.categories, n.facets), (1, 1, 1));
    assert_eq!(lines[0].facets.len(), 1);
}

const A: &str = "ast_7k3f9q2m";
const B: &str = "ast_8m4g0r3n";

fn catalog_with_pack() -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(d.path().join("packs/p")).unwrap();
    d
}

fn te(asset: &str) -> TagEdit {
    TagEdit {
        asset: asset.into(),
        ..TagEdit::default()
    }
}

#[test]
fn overlay_edits() {
    let d = catalog_with_pack();
    let clock = FixedClock("2026-11-20T10:00:00Z".into());
    let dir = d.path().join("packs/p");
    // unknown keys are kept
    std::fs::write(dir.join("tags.yaml"), format!("assetarium: 1\nextra_top: 5\nassets:\n  {A}:\n    custom: keep\n    tags: {{ add: [banner], remove: [flag] }}\n")).unwrap();
    let mut e = te(A);
    e.add = vec!["Flag".into(), "pattern a".into()];
    e.remove = vec!["banner".into()];
    e.category = Some("sign-decor".into());
    e.facets = vec![("colour".into(), Some("blue".into()))];
    e.reviewed = true;
    e.note = Some("pattern A variant".into());
    let ch = apply_edits(d.path(), "p", &[e], &clock).unwrap();
    assert!(ch.written);
    let o = read_overrides(&dir).unwrap();
    let a = &o[A];
    assert_eq!(
        a.tags,
        TagDelta {
            // banner was added by the overlay, so removing it cancels the add (WP-56)
            add: vec!["flag".into(), "pattern-a".into()],
            remove: vec![]
        }
    );
    assert_eq!(a.category.as_deref(), Some("sign-decor"));
    assert_eq!(a.reviewed.as_deref(), Some("2026-11-20"));
    let text = std::fs::read_to_string(dir.join("tags.yaml")).unwrap();
    assert!(
        text.contains("custom: keep") && text.contains("extra_top"),
        "{text}"
    );
    // the same edit again changes nothing
    let mut e2 = te(A);
    e2.add = vec!["flag".into()];
    assert!(!apply_edits(d.path(), "p", &[e2], &clock).unwrap().written);
    // symmetry: removing an added tag moves it, adding a removed one moves it back
    let mut e3 = te(A);
    e3.remove = vec!["flag".into()];
    e3.add = vec!["banner".into()];
    apply_edits(d.path(), "p", &[e3], &clock).unwrap();
    let a = &read_overrides(&dir).unwrap()[A];
    assert_eq!(
        a.tags,
        TagDelta {
            // WP-56 (issue 26 D5): removing a tag the overlay itself added cancels the add.
            add: vec!["banner".into(), "pattern-a".into()],
            remove: vec![]
        }
    );
    // an entry that ends empty is dropped; an entry with an unknown key stays
    let mut e4 = te(B);
    e4.add = vec!["x".into()];
    apply_edits(d.path(), "p", &[e4], &clock).unwrap();
    let mut e7 = te(B);
    e7.remove = vec!["x".into()];
    apply_edits(d.path(), "p", &[e7], &clock).unwrap();
    // x was added by the overlay: the add is cancelled and no removal is recorded
    assert!(!read_overrides(&dir).unwrap().contains_key(B));
    let mut e7 = te(B);
    e7.remove = vec!["x".into()];
    apply_edits(d.path(), "p", &[e7], &clock).unwrap();
    assert_eq!(
        read_overrides(&dir).unwrap()[B].tags,
        TagDelta {
            add: vec![],
            remove: vec!["x".into()]
        }
    );
    let mut e7 = te(B);
    e7.add = vec!["x".into()];
    apply_edits(d.path(), "p", &[e7], &clock).unwrap();
    assert!(read_overrides(&dir).unwrap()[B].tags.add == ["x"]);
    let c = "ast_9n5h1s4p";
    let mut n1 = te(c);
    n1.note = Some("hi".into());
    apply_edits(d.path(), "p", &[n1], &clock).unwrap();
    assert!(read_overrides(&dir).unwrap().contains_key(c));
    let mut n2 = te(c);
    n2.note = Some(String::new());
    apply_edits(d.path(), "p", &[n2], &clock).unwrap();
    assert!(
        !read_overrides(&dir).unwrap().contains_key(c),
        "an entry that ends empty is dropped"
    );
    // facet removal drops the entry's facets key
    let mut e8 = te(A);
    e8.facets = vec![("colour".into(), None)];
    apply_edits(d.path(), "p", &[e8], &clock).unwrap();
    assert!(read_overrides(&dir).unwrap()[A].facets.is_empty());
    // all or nothing: a bad value in the second edit writes nothing
    let before = std::fs::read(dir.join("tags.yaml")).unwrap();
    let mut ok = te(A);
    ok.add = vec!["new-tag".into()];
    let mut bad = te(B);
    bad.category = Some("not-a-category".into());
    assert!(apply_edits(d.path(), "p", &[ok, bad], &clock).is_err());
    assert_eq!(before, std::fs::read(dir.join("tags.yaml")).unwrap());
    // a missing pack folder is refused; a newer file is refused
    assert!(apply_edits(d.path(), "nope", &[te(A)], &clock).is_err());
    std::fs::write(dir.join("tags.yaml"), "assetarium: 2\nassets: {}\n").unwrap();
    let mut e9 = te(A);
    e9.add = vec!["t".into()];
    assert!(matches!(
        apply_edits(d.path(), "p", &[e9], &clock),
        Err(CoreError::Guard(GuardError::NewerFormat { .. }))
    ));
    // (lock held during the edit and FileChanged on a concurrent edit: unit test in overlay.rs)
}

#[test]
fn kits_merge_and_tile_members() {
    let d = catalog_with_pack();
    let dir = d.path().join("packs/p");
    let member = |id: &str, role: &str, tile: Option<[u32; 2]>| KitMemberDef {
        id: id.into(),
        role: role.into(),
        tile,
        ..KitMemberDef::default()
    };
    let mut kits = BTreeMap::new();
    kits.insert(
        "road".to_string(),
        KitDefFile {
            title: Some("Road".into()),
            tile_size: Some(16),
            members: vec![
                member(A, "straight", Some([3, 7])),
                member(B, "corner", None),
            ],
            ..KitDefFile::default()
        },
    );
    assert!(merge_kits(d.path(), "p", &kits, false).unwrap().written);
    let read = || asset_core::search::lists::load_pack_kits(d.path(), "p").unwrap();
    let k = read();
    assert_eq!(k.len(), 1);
    assert_eq!(k[0].members[0].tile, Some([3, 7]));
    assert_eq!(k[0].members[1].tile, None);
    // an existing kit is kept; a new one is added; unknown keys survive a replace
    let text = std::fs::read_to_string(dir.join("kits.yaml")).unwrap();
    std::fs::write(
        dir.join("kits.yaml"),
        text.replace(
            "kits:",
            "kits:\n  other:\n    grid: { unit: 4 }\n    members: []\n",
        ),
    )
    .unwrap();
    let mut again = BTreeMap::new();
    again.insert(
        "road".to_string(),
        KitDefFile {
            members: vec![member(B, "only", None)],
            ..KitDefFile::default()
        },
    );
    again.insert(
        "walls".to_string(),
        KitDefFile {
            members: vec![member(A, "wall", None)],
            ..KitDefFile::default()
        },
    );
    merge_kits(d.path(), "p", &again, false).unwrap();
    let k = read();
    assert_eq!(
        k.iter().map(|x| x.kit.as_str()).collect::<Vec<_>>(),
        ["other", "road", "walls"]
    );
    assert_eq!(
        k[1].members.len(),
        2,
        "existing kit unchanged without --replace"
    );
    let mut rep = BTreeMap::new();
    rep.insert(
        "other".to_string(),
        KitDefFile {
            members: vec![member(A, "x", Some([0, 1]))],
            ..KitDefFile::default()
        },
    );
    rep.insert(
        "road".to_string(),
        KitDefFile {
            members: vec![member(B, "only", None)],
            ..KitDefFile::default()
        },
    );
    merge_kits(d.path(), "p", &rep, true).unwrap();
    let k = read();
    assert_eq!(k[1].members.len(), 1);
    assert_eq!(
        k[1].title.as_deref(),
        Some("Road"),
        "fields the replacement lacks stay"
    );
    assert_eq!(k[0].members[0].tile, Some([0, 1]));
    assert!(
        std::fs::read_to_string(dir.join("kits.yaml"))
            .unwrap()
            .contains("grid"),
        "unknown key kept"
    );
}

fn km() -> BTreeMap<String, String> {
    Taxonomy::v1()
        .kinds
        .iter()
        .map(|k| (k.name.clone(), k.media.clone()))
        .collect()
}

#[test]
fn effective_order() {
    let kind_media = km();
    let fact = vec![
        ("tile_size".to_string(), "16".to_string()),
        ("colour".to_string(), "red".to_string()),
    ];
    let mut rules = label(A, "prop", 0.9);
    rules.kind = Some("tile".into());
    rules.tags = vec!["banner".into(), "flag".into()];
    rules.facets.insert("colour".into(), "blue".into());
    let mut llm = label(A, "terrain", 0.95);
    llm.kind = Some("sprite".into());
    llm.provisional = true;
    llm.tags = vec!["grass".into()];
    llm.facets.insert("style".into(), "pixel".into());
    let ov = Override {
        category: Some("sign-decor".into()),
        tags: TagDelta {
            add: vec!["mine".into()],
            remove: vec!["flag".into()],
        },
        facets: BTreeMap::from([("colour".to_string(), "green".to_string())]),
        ..Override::default()
    };
    let run =
        |rules: Option<&Label>, llm: Option<&Label>, acc: bool, ov: Option<&Override>, t0: &str| {
            effective(&Inputs {
                tier0_kind: t0,
                fact_facets: &fact,
                rules,
                llm,
                llm_accepted: acc,
                overlay: ov,
                kind_media: &kind_media,
            })
        };
    // fact only
    let e = run(None, None, false, None, "image");
    assert_eq!((e.kind.as_str(), e.category.clone()), ("image", None));
    assert_eq!(e.facets.len(), 2);
    // rules only
    let e = run(Some(&rules), None, false, None, "image");
    assert_eq!(
        (
            e.category.as_deref(),
            e.kind.as_str(),
            e.conf,
            e.provisional
        ),
        (Some("prop"), "tile", 0.9, false)
    );
    assert!(
        e.facets
            .contains(&("colour".into(), "blue".into(), "rules")),
        "rules beat fact"
    );
    assert!(e
        .facets
        .contains(&("tile_size".into(), "16".into(), "fact")));
    // un-accepted LLM (0.95) vs 0.9 rule: the LLM wins on conf only if higher; it is provisional
    let e = run(Some(&rules), Some(&llm), false, None, "image");
    assert_eq!(
        (e.category.as_deref(), e.provisional),
        (Some("terrain"), true),
        "higher conf, provisional"
    );
    let mut strong = rules.clone();
    strong.conf = 0.95;
    let e = run(Some(&strong), Some(&llm), false, None, "image");
    assert_eq!(
        (e.category.as_deref(), e.provisional),
        (Some("prop"), false),
        "tie goes to rules"
    );
    let mut weak_llm = llm.clone();
    weak_llm.conf = 0.82;
    let e = run(Some(&rules), Some(&weak_llm), false, None, "image");
    assert_eq!(
        e.category.as_deref(),
        Some("prop"),
        "an un-accepted LLM loses to a 0.9 rule"
    );
    assert!(
        e.tags.iter().any(|t| t.0 == "grass" && t.1 == "llm" && t.3),
        "its tags stay, provisional"
    );
    // accepted LLM beats rules and is not provisional
    let e = run(Some(&rules), Some(&weak_llm), true, None, "image");
    assert_eq!(
        (e.category.as_deref(), e.provisional),
        (Some("terrain"), false)
    );
    // override beats everything; removal drops the rules tag; override add stays
    let e = run(Some(&rules), Some(&llm), true, Some(&ov), "image");
    assert_eq!(
        (e.category.as_deref(), e.conf, e.provisional),
        (Some("sign-decor"), 1.0, false)
    );
    let names: Vec<(&str, &str)> = e.tags.iter().map(|t| (t.0.as_str(), t.1)).collect();
    assert_eq!(
        names,
        [("banner", "rules"), ("grass", "llm"), ("mine", "override")]
    );
    assert!(e
        .facets
        .contains(&("colour".into(), "green".into(), "override")));
    // kind: never across media; an override kind outside the media is ignored
    let e = run(Some(&rules), None, false, None, "model");
    assert_eq!(e.kind, "model", "tile is an image kind");
    let mut ovk = ov.clone();
    ovk.kind = Some("audio".into());
    assert_eq!(run(None, None, false, Some(&ovk), "image").kind, "image");
    ovk.kind = Some("icon".into());
    assert_eq!(
        run(Some(&rules), None, false, Some(&ovk), "image").kind,
        "icon"
    );
    // a folder-role-only rule label is provisional
    let mut prov = label(A, "prop", 0.7);
    prov.provisional = true;
    assert!(run(Some(&prov), None, false, None, "model").provisional);
}
