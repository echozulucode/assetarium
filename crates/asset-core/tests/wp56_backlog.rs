//! WP-56: backlog fixes (issue 26 D2, D5) and the embedded rule-pack tuning from the QA-5 audits.

use asset_core::classify::engine::{Engine, Unit};
use asset_core::classify::overlay::{apply_edits, read_overrides, TagEdit};
use asset_core::classify::schema::ClassRules;
use asset_core::clock::FixedClock;
use asset_core::search::lists::{list_taxonomy, Taxonomy};
use rusqlite::Connection;

fn cat_of(
    publisher: &str,
    name: &str,
    media: &str,
    kind: &str,
    pack: &str,
    folders: &[&str],
) -> Option<String> {
    let e = Engine::new(
        &ClassRules::resolve(publisher, None).unwrap(),
        &Taxonomy::v1(),
    )
    .unwrap();
    e.classify(&Unit {
        asset: "ast_7k3f9q2m",
        name,
        media,
        tier0_kind: kind,
        subpack_folder: pack,
        folders: folders.to_vec(),
        ext: None,
        facts: None,
        blob: None,
    })
    .category
}

#[test]
fn taxonomy_listing_counts_colorn_as_in_the_taxonomy() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE assets(id TEXT, status TEXT, kind TEXT, category TEXT, media TEXT, rig TEXT);
         CREATE TABLE facets(asset_id TEXT, name TEXT, value TEXT);
         INSERT INTO assets VALUES ('a','active','model','prop','model',NULL);
         INSERT INTO facets VALUES ('a','colour','color1'),('a','colour','purple'),('a','colour','mauve');",
    )
    .unwrap();
    let l = list_taxonomy(&conn, &Taxonomy::v1(), Some("colour")).unwrap();
    let f = &l.facets[0];
    let v = |n: &str| f.values.iter().find(|v| v.value == n).unwrap();
    assert!(v("color1").in_taxonomy);
    assert_eq!(v("color1").count, 1);
    assert!(!v("mauve").in_taxonomy);
}

#[test]
fn removing_a_tag_the_overlay_added_cancels_the_add() {
    let d = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(d.path().join("packs/p")).unwrap();
    let clock = FixedClock("2026-11-20T10:00:00Z".into());
    let edit = |add: &[&str], remove: &[&str]| TagEdit {
        asset: "ast_7k3f9q2m".into(),
        add: add.iter().map(|s| s.to_string()).collect(),
        remove: remove.iter().map(|s| s.to_string()).collect(),
        ..TagEdit::default()
    };
    apply_edits(d.path(), "p", &[edit(&["banner"], &[])], &clock).unwrap();
    apply_edits(d.path(), "p", &[edit(&[], &["banner"])], &clock).unwrap();
    let text = std::fs::read_to_string(d.path().join("packs/p/tags.yaml")).unwrap_or_default();
    assert!(!text.contains("remove"), "{text}");
    assert!(!text.contains("banner"), "{text}");
    let o = read_overrides(&d.path().join("packs/p")).unwrap();
    assert!(o
        .values()
        .all(|x| x.tags.remove.is_empty() && x.tags.add.is_empty()));
    // A tag the overlay did not add is still recorded as a removal.
    apply_edits(d.path(), "p", &[edit(&[], &["flag"])], &clock).unwrap();
    let text = std::fs::read_to_string(d.path().join("packs/p/tags.yaml")).unwrap();
    assert!(text.contains("flag") && text.contains("remove"), "{text}");
}

#[test]
fn audit_rule_tuning() {
    let k =
        |p: &str, n: &str, kind: &str, pack: &str, f: &[&str]| cat_of(p, n, "model", kind, pack, f);
    for n in ["ammo_crate", "ammo_crate_withLid"] {
        assert_eq!(
            k("kaykit", n, "model", "KayKit Adventurers 2.0", &[]).as_deref(),
            Some("container"),
            "{n}"
        );
    }
    assert_eq!(
        k("kaykit", "present_B_green", "model", "Holiday Bits", &[]).as_deref(),
        Some("prop")
    );
    assert_eq!(
        k("kaykit", "gift_box_red", "model", "Holiday Bits", &[]).as_deref(),
        Some("container")
    );
    assert_eq!(
        k("kenney", "windturbine_tall", "model", "Space Kit", &[]).as_deref(),
        Some("building")
    );
    assert_eq!(
        k(
            "kenney",
            "coaster-steel-straight-hill-beginning",
            "model",
            "Coaster Kit",
            &[]
        )
        .as_deref(),
        Some("road-path")
    );
    assert_eq!(
        k("kenney", "ramp-large-side", "model", "Prototype Kit", &[]).as_deref(),
        Some("terrain")
    );
    assert_eq!(
        k("kenney", "stone_small5", "model", "Nature Kit", &[]).as_deref(),
        Some("terrain")
    );
    assert_eq!(
        cat_of(
            "limezu",
            "ME_Singles_Vehicles_48x48_Hot_Dog_Cart_2",
            "image",
            "sprite",
            "Modern_Exteriors",
            &["10_Vehicles_Singles_48x48"]
        )
        .as_deref(),
        Some("vehicle")
    );
    // The default keeps ramps a building part and a hot dog food.
    assert_eq!(
        k("kaykit", "ramp_large", "model", "Platformer Pack", &[]).as_deref(),
        Some("building-part")
    );
    assert_eq!(
        k("kaykit", "hot_dog", "model", "Restaurant Bits", &[]).as_deref(),
        Some("food")
    );
}

#[test]
fn kenney_skins_folder_is_a_texture() {
    let r = ClassRules::resolve("kenney", None).unwrap();
    assert_eq!(
        r.kind_folder_roles.get("skins").map(String::as_str),
        Some("texture")
    );
}
