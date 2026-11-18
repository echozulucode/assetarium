//! WP-64 acceptance: the app's write actions and Phase 5 integration over the WP-61 fixture
//! catalog (contract v5 §19.4.5, §19.5.4): `tag_assets` writes `tags.yaml` and emits
//! `CatalogChanged`, an invalid category writes nothing; `list_related` mode `rig` answers from
//! the cached rig signatures while the core refuses that mode (§19.14).

#[path = "fixtures/wp61/common.rs"]
mod common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use asset_catalog::tagging::TagRequest;
use assetarium_app::commands::{self, Hooks};
use assetarium_app::dto::JobStatus;
use assetarium_app::AppEvent;
use common::*;

fn changed(rec: &Recorder) -> usize {
    rec.events
        .lock()
        .iter()
        .filter(|(_, e)| matches!(e, AppEvent::CatalogChanged { .. }))
        .count()
}

fn tags_yaml(fx: &Fx) -> std::path::PathBuf {
    fx.catalog().join("packs").join(PACK).join("tags.yaml")
}

#[test]
fn wp64_tag_from_app() {
    let fx = Fx::new();
    let rec = Arc::new(Recorder::default());
    let core = fx.start(fx.hooks(Arc::new(FakeThumbs::default())), rec.clone());
    let chest = card(&core, "chest").id;
    let torch = card(&core, "torch").id;
    let gen0 = commands::get_app_state(&core)
        .unwrap()
        .catalog
        .unwrap()
        .generation;

    // Invalid category: `invalid`, nothing written, no event (all or nothing, §19.4.5).
    let bad = TagRequest {
        ids: vec![chest.clone(), torch.clone()],
        add: vec!["loot".into()],
        category: Some("not-a-category".into()),
        ..Default::default()
    };
    assert_eq!(kind(commands::tag_assets(&core, &bad)), "invalid");
    assert!(!tags_yaml(&fx).exists(), "nothing written on invalid");
    assert_eq!(changed(&rec), 0);
    // Nothing to change and no IDs are refused the same way.
    assert_eq!(
        kind(commands::tag_assets(
            &core,
            &TagRequest {
                ids: vec![chest.clone()],
                ..Default::default()
            }
        )),
        "invalid"
    );
    assert_eq!(
        kind(commands::tag_assets(&core, &TagRequest::default())),
        "invalid"
    );
    assert!(!tags_yaml(&fx).exists());

    // A valid edit on two assets: tags.yaml, CatalogChanged, effective labels in the view.
    let ok = TagRequest {
        ids: vec![chest.clone(), torch.clone()],
        add: vec!["loot".into()],
        category: Some("prop".into()),
        reviewed: true,
        ..Default::default()
    };
    let r = commands::tag_assets(&core, &ok).unwrap();
    assert_eq!(r.files, vec![format!("packs/{PACK}/tags.yaml")]);
    assert!(r.not_found.is_empty());
    assert_eq!(r.updated.len(), 2);
    for u in &r.updated {
        assert!(u.tags.contains(&"loot".to_string()), "{u:?}");
        assert_eq!(u.category.as_deref(), Some("prop"));
    }
    let yaml = std::fs::read_to_string(tags_yaml(&fx)).unwrap();
    assert!(
        yaml.contains(&chest) && yaml.contains(&torch) && yaml.contains("loot"),
        "{yaml}"
    );
    assert!(yaml.contains("prop"), "{yaml}");
    assert_eq!(changed(&rec), 1, "one CatalogChanged");
    let st = commands::get_app_state(&core).unwrap().catalog.unwrap();
    assert!(st.generation > gen0);
    match &rec.events.lock().last().unwrap().1 {
        AppEvent::CatalogChanged { generation } => assert_eq!(*generation, st.generation),
        e => panic!("unexpected {e:?}"),
    }
    let view = commands::get_asset_view(&core, &chest).unwrap();
    assert_eq!(view.detail.category.as_deref(), Some("prop"));
    let loot: Vec<_> = view
        .detail
        .tags
        .iter()
        .filter(|t| t.tag == "loot")
        .collect();
    assert_eq!(loot.len(), 1, "{:?}", view.detail.tags);
    assert_eq!(loot[0].source, "override");
    assert!(!loot[0].provisional);
    // The search sees the override at once (same snapshot the UI re-runs on the event).
    let (_, cards) = all_cards(&core);
    let c = cards.iter().find(|c| c.id == chest).unwrap();
    assert!(c.tags.contains(&"loot".to_string()), "{c:?}");

    // Removing the tag again: one more event, the override's add is gone.
    let before = std::fs::read_to_string(tags_yaml(&fx)).unwrap();
    commands::tag_assets(
        &core,
        &TagRequest {
            ids: vec![chest.clone()],
            remove: vec!["loot".into()],
            ..Default::default()
        },
    )
    .unwrap();
    assert_ne!(before, std::fs::read_to_string(tags_yaml(&fx)).unwrap());
    assert_eq!(changed(&rec), 2);
    let view = commands::get_asset_view(&core, &chest).unwrap();
    assert!(view.detail.tags.iter().all(|t| t.tag != "loot"));

    // The bridge path: same function through `dispatch` with the camelCase request.
    let reply = commands::dispatch(
        &core,
        "tag_assets",
        &serde_json::json!({"req": {"ids": [torch], "category": "nope"}}),
    );
    assert_eq!(reply.err().map(|e| e.kind).as_deref(), Some("invalid"));
    core.shutdown();
}

fn wait_end(core: &assetarium_app::AppCore, job: &str) -> JobStatus {
    let t = Instant::now();
    loop {
        let st = commands::get_app_state(core).unwrap();
        let j = st.jobs.into_iter().find(|j| j.job == job).unwrap();
        if j.state != "running" {
            return j;
        }
        assert!(t.elapsed() < Duration::from_secs(30), "job did not end");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// `list_related` mode `rig` (the "related (rig) list for a character"): after analysis the hero
/// lists the animation file with the same skeleton and the reverse; an unrigged asset lists none;
/// the other modes still come from the core.
#[test]
fn wp64_related_by_rig() {
    let fx = Fx::new();
    let core = fx.start(
        Hooks {
            thumbs: None,
            analysis: None,
            ..fx.hooks(Arc::new(FakeThumbs::default()))
        },
        Arc::new(Quiet),
    );
    let (_, cards) = all_cards(&core);
    let id_of = |n: &str| cards.iter().find(|c| c.name == n).unwrap().id.clone();
    let (hero, anim, chest) = (id_of("hero"), id_of("hero_anim"), id_of("chest"));

    let r = commands::list_related(&core, &hero, "rig", 12).unwrap();
    assert_eq!(r.mode, "rig");
    assert!(r.related.is_empty(), "not analyzed yet: {r:?}");

    commands::start_job(&core, "analyze").unwrap();
    assert_eq!(wait_end(&core, "analyze").state, "done");

    let r = commands::list_related(&core, &hero, "rig", 12).unwrap();
    let names: Vec<&str> = r.related.iter().map(|x| x.hit.name.as_str()).collect();
    assert_eq!(names, vec!["hero_anim"], "{r:?}");
    assert_eq!(r.total, 1);
    assert_eq!(r.id, hero);
    assert!(r.related[0].why.starts_with("rig "), "{}", r.related[0].why);
    assert_eq!(r.related[0].hit.status, "active");
    assert!(r.related[0].hit.formats.contains(&"gltf".to_string()));
    let back = commands::list_related(&core, &anim, "rig", 12).unwrap();
    assert_eq!(back.related.len(), 1);
    assert_eq!(back.related[0].hit.id, hero);
    // limit applies after the sort, total does not
    let one = commands::list_related(&core, &anim, "rig", 1).unwrap();
    assert_eq!((one.related.len(), one.total), (1, 1));
    assert!(commands::list_related(&core, &chest, "rig", 12)
        .unwrap()
        .related
        .is_empty());
    // Through dispatch (the bridge) with the same answer.
    let v = match commands::dispatch(
        &core,
        "list_related",
        &serde_json::json!({"id": hero, "mode": "rig", "limit": 12}),
    )
    .unwrap()
    {
        commands::Reply::Json(v) => v,
        commands::Reply::Bytes(..) => panic!("json expected"),
    };
    assert_eq!(v["related"][0]["name"], "hero_anim");
    assert_eq!(v["mode"], "rig");
    // Family still comes from the core; an unknown mode is invalid; an unknown asset is an error.
    assert!(commands::list_related(&core, &hero, "family", 12).is_ok());
    assert_eq!(
        kind(commands::list_related(&core, &hero, "sideways", 12)),
        "invalid"
    );
    assert!(commands::list_related(&core, "ast_00000000", "rig", 12).is_err());
    core.shutdown();
}
