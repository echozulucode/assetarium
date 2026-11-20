//! WP-73 (contract v5 §19.25.8 item 1): DOS 8.3 texture names in a 3DS resolve through the
//! catalog fetcher within the 3DS file's folder, and the render key covers the resolved blob.
//!
//! Fixtures are generated (`fixtures/wp72/formats.rs`); no asset file is read from anywhere.

#[path = "fixtures/wp43/env.rs"]
mod env;
#[path = "fixtures/wp72/formats.rs"]
mod fx;

use asset_catalog::analysis::{analyze, AnalyzeRequest};
use asset_catalog::preview::format_view;
use env::Env;

fn req() -> AnalyzeRequest {
    AnalyzeRequest {
        packs: vec![],
        budget: None,
        threads: 2,
        force: false,
        limits: Default::default(),
    }
}

fn tds_pack(texture: &str, diffuse: [u8; 4]) -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("Mesh/barrel.3ds", fx::tds(texture)),
        ("Mesh/barrel_diffuse.png", fx::flat(8, 8, diffuse)),
        // Qualifies by name, but in another folder: never a candidate.
        ("Other/barrel_other.png", fx::flat(8, 8, [9, 9, 9, 255])),
    ]
}

fn tds_id(e: &Env, pack: &str) -> String {
    let r = e.reader();
    e.assets(&r, pack)
        .into_iter()
        .find(|a| {
            format_view(&r, &a.0)
                .unwrap()
                .is_some_and(|v| v.ext == "3ds")
        })
        .unwrap()
        .0
}

#[test]
fn short_texture_name_resolves_and_keys_the_resolved_blob() {
    let e = Env::new();
    e.add_pack("pa", &tds_pack("BARREL~1.PNG", [200, 10, 10, 255]));
    e.add_pack("pb", &tds_pack("BARREL~1.PNG", [10, 200, 10, 255]));
    let (a, b) = (tds_id(&e, "pa"), tds_id(&e, "pb"));
    let r = e.reader();
    let va = format_view(&r, &a).unwrap().unwrap();
    let vb = format_view(&r, &b).unwrap().unwrap();
    assert_eq!(va.deps.len(), 1, "{:?}", va.deps);
    assert_eq!(va.deps[0].uri, "BARREL~1.PNG");
    assert_eq!(va.deps[0].rel.as_deref(), Some("Mesh/barrel_diffuse.png"));
    let png = r
        .asset(&e.id_of(&r, "pa", "barrel_diffuse"))
        .ok()
        .map(|d| d.reps[0].hash.clone());
    if let Some(h) = png {
        assert_eq!(va.deps[0].hash, h, "the resolved file's blob");
    }
    // Same 3DS bytes, different texture blob: different render keys.
    assert_eq!(
        r.asset(&a).unwrap().reps[0].hash,
        r.asset(&b).unwrap().reps[0].hash
    );
    assert_ne!(va.key, vb.key, "the key covers the resolved texture");
    // After analysis (deps from the row) the key is the same, and the texture is found.
    analyze(&e.cfg, &req(), &|_| {}).unwrap();
    let r = e.reader();
    assert_eq!(format_view(&r, &a).unwrap().unwrap().key, va.key);
    let an = asset_catalog::analysis::asset_analysis(&r, &a).unwrap();
    let text = an.reps[0].facts.to_string();
    assert!(text.contains("\"found\":true"), "{text}");
    assert!(!text.contains("\"found\":false"), "{text}");
}

#[test]
fn second_alias_and_missing_nth_match() {
    let e = Env::new();
    e.add_pack(
        "pc",
        &[
            ("Mesh/barrel.3ds", fx::tds("BARREL~2.PNG")),
            ("Mesh/barrel_a.png", fx::flat(8, 8, [1, 1, 1, 255])),
            ("Mesh/barrel_b.png", fx::flat(8, 8, [2, 2, 2, 255])),
        ],
    );
    // Lowercase spelling: other 3DS bytes than in `pc` (analysis rows are per blob).
    e.add_pack("pd", &tds_pack("barrel~2.png", [3, 3, 3, 255]));
    let r = e.reader();
    let vc = format_view(&r, &tds_id(&e, "pc")).unwrap().unwrap();
    assert_eq!(
        vc.deps[0].rel.as_deref(),
        Some("Mesh/barrel_b.png"),
        "~2 is the second match in byte order"
    );
    let vd = format_view(&r, &tds_id(&e, "pd")).unwrap().unwrap();
    assert_eq!(vd.deps[0].rel, None, "one match in the folder: no ~2");
    analyze(&e.cfg, &req(), &|_| {}).unwrap();
    let r = e.reader();
    let an = asset_catalog::analysis::asset_analysis(&r, &tds_id(&e, "pd")).unwrap();
    let text = an.reps[0].facts.to_string();
    assert!(text.contains("\"found\":false"), "{text}");
}
