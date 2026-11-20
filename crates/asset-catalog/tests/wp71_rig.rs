//! WP-71C (contract v5 §19.24.2): the rig relation (`exact` / `compatible` / `incompatible`) from
//! cached analysis facts, `CatalogReader::asset_rig` and `find_related` mode `rig`. Synthetic
//! KayKit-like rigs only; nothing is written to the ledger or the index.

#[path = "fixtures/wp43/env.rs"]
mod env;
#[path = "fixtures/wp71/rigs.rs"]
mod rigs;

use std::fs;

use asset_catalog::analysis::{self, AnalyzeRequest};
use asset_catalog::dto::RigMatch;
use asset_catalog::reader::CatalogReader;
use asset_catalog::CatalogError;
use asset_core::index::read::{rig_rows, RigRow};
use asset_core::index::schema;
use asset_core::search::related::RelatedMode;
use env::Env;

/// Golden rig signatures of the synthetic rigs (`rig_signature` must never change, §19.24.2).
const SIG_MEDIUM: &str = "rig:27deef3a56a7da36";
const SIG_LARGE: &str = "rig:aa3da1fafb6f91c8";

fn setup() -> (Env, CatalogReader) {
    let e = Env::new();
    let mut owned = rigs::kaykit_like();
    owned.push(("Textures/plain.png".into(), env_png()));
    let files: Vec<(&str, Vec<u8>)> = owned.iter().map(|(p, b)| (p.as_str(), b.clone())).collect();
    e.add_pack("kk", &files);
    let rep = analysis::analyze(
        &e.cfg,
        &AnalyzeRequest {
            packs: vec![],
            budget: None,
            threads: 2,
            force: false,
            limits: Default::default(),
        },
        &|_| {},
    )
    .unwrap();
    assert!(rep.complete, "{rep:?}");
    let r = e.reader();
    (e, r)
}

fn index_rigs(e: &Env) -> Vec<RigRow> {
    let conn = schema::open_reader(&e.cfg.index).unwrap();
    rig_rows(&conn).unwrap()
}

fn find<'a>(ms: &'a [RigMatch], sig: &str) -> Option<&'a RigMatch> {
    ms.iter().find(|m| m.signature == sig)
}

#[test]
fn rig_kaykit_like() {
    let (e, r) = setup();
    let id = |n: &str| e.id_of(&r, "kk", n);
    let (medium, large, anim, root, snake) = (
        id("Mannequin_Medium"),
        id("Mannequin_Large"),
        id("Rig_Medium_General"),
        id("Root_Only"),
        id("Snake"),
    );
    let ledger = e.base().join("catalog/packs/kk/assets.ndjson");
    let ledger_before = fs::read(&ledger).unwrap();
    let rows_before = index_rigs(&e);

    // Signatures are the golden ones (rig_signature unchanged by WP-71).
    let sig_of = |id: &str| {
        rows_before
            .iter()
            .find(|x| x.id == id)
            .map(|x| x.rig.clone())
            .unwrap_or_default()
    };
    assert_eq!(sig_of(&medium), SIG_MEDIUM);
    assert_eq!(sig_of(&large), SIG_LARGE);
    assert_eq!(sig_of(&anim), SIG_LARGE);
    assert_eq!(
        asset_analyze::rig::rig_signature(rigs::MEDIUM.iter().copied()).as_deref(),
        Some(SIG_MEDIUM)
    );
    assert_eq!(
        asset_analyze::rig::rig_signature(rigs::large().into_iter()).as_deref(),
        Some(SIG_LARGE)
    );
    assert_eq!(
        rows_before.iter().find(|x| x.id == anim).unwrap().kind,
        "animation"
    );

    // Medium -> the 23-joint rig is compatible, missing the hand slots here.
    let m = r.asset_rig(&medium).unwrap().expect("medium has a rig");
    assert_eq!(m.signature, SIG_MEDIUM);
    assert_eq!(m.joints, 21);
    assert!(m.complete);
    assert_eq!(m.matches.len(), 1, "{m:?}");
    let c = &m.matches[0];
    assert_eq!(c.signature, SIG_LARGE);
    assert_eq!(c.relation, "compatible");
    assert_eq!(c.joints, 23);
    assert_eq!((c.assets, c.animations), (2, 1));
    assert_eq!(c.missing_here, vec!["handslot.l", "handslot.r"]);
    assert!(c.missing_there.is_empty());
    assert!(!c.missing_truncated && !m.matches_truncated);
    // By handle too.
    let handle = r.asset(&medium).unwrap().handle;
    assert_eq!(r.asset_rig(&handle).unwrap().unwrap(), m);

    // Large -> exact with the animation rig; compatible with the medium rig the other way round.
    let l = r.asset_rig(&large).unwrap().unwrap();
    assert_eq!(l.signature, SIG_LARGE);
    assert_eq!(l.matches[0].relation, "exact");
    assert_eq!(l.matches[0].signature, SIG_LARGE);
    assert_eq!((l.matches[0].assets, l.matches[0].animations), (1, 1));
    let back = find(&l.matches, SIG_MEDIUM).expect("medium listed for large");
    assert_eq!(back.relation, "compatible");
    assert!(back.missing_here.is_empty());
    assert_eq!(back.missing_there, vec!["handslot.l", "handslot.r"]);

    // The one-bone root rig and the disjoint rig are never listed, and list nothing themselves.
    let root_sig = sig_of(&root);
    let snake_sig = sig_of(&snake);
    for s in [&m, &l] {
        assert!(find(&s.matches, &root_sig).is_none(), "{s:?}");
        assert!(find(&s.matches, &snake_sig).is_none(), "{s:?}");
    }
    let rs = r.asset_rig(&root).unwrap().unwrap();
    assert_eq!(rs.joints, 1);
    assert!(rs.matches.is_empty(), "{rs:?}");
    assert!(r.asset_rig(&snake).unwrap().unwrap().matches.is_empty());

    // Nothing was written: ledger bytes and index rig column are unchanged.
    let _ = r.related(&medium, RelatedMode::Rig, 50).unwrap();
    assert_eq!(fs::read(&ledger).unwrap(), ledger_before);
    assert_eq!(index_rigs(&e), rows_before);
    // `asset` (the internal callers' detail) does not carry the rig.
    assert!(r.asset(&medium).unwrap().rig.is_none());
}

#[test]
fn related_rig_mode() {
    let (e, r) = setup();
    let id = |n: &str| e.id_of(&r, "kk", n);
    let (medium, large, anim) = (
        id("Mannequin_Medium"),
        id("Mannequin_Large"),
        id("Rig_Medium_General"),
    );

    // Medium: only compatible ones; the animation first, then by name.
    let rel = r.related(&medium, RelatedMode::Rig, 50).unwrap();
    assert_eq!(rel.mode, "rig");
    assert_eq!(rel.id, medium);
    let got: Vec<(&str, &str)> = rel
        .related
        .iter()
        .map(|x| (x.hit.name.as_str(), x.why.as_str()))
        .collect();
    assert_eq!(
        got,
        vec![
            (
                "Rig_Medium_General",
                "rig compatible: missing here handslot.l, handslot.r"
            ),
            (
                "Mannequin_Large",
                "rig compatible: missing here handslot.l, handslot.r"
            ),
        ]
    );
    assert_eq!(rel.total, 2);
    let m = rel.related[0].rig.as_ref().unwrap();
    assert_eq!(
        (m.relation.as_str(), m.signature.as_str()),
        ("compatible", SIG_LARGE)
    );

    // Large: exact first, then compatible.
    let rel = r.related(&large, RelatedMode::Rig, 50).unwrap();
    let got: Vec<(&str, &str, &str)> = rel
        .related
        .iter()
        .map(|x| {
            (
                x.hit.name.as_str(),
                x.why.as_str(),
                x.rig.as_ref().unwrap().relation.as_str(),
            )
        })
        .collect();
    assert_eq!(
        got,
        vec![
            ("Rig_Medium_General", "rig exact", "exact"),
            (
                "Mannequin_Medium",
                "rig compatible: missing there handslot.l, handslot.r",
                "compatible"
            ),
        ]
    );
    // The animation's own view: exact large, then compatible medium.
    let rel = r.related(&anim, RelatedMode::Rig, 50).unwrap();
    let names: Vec<&str> = rel.related.iter().map(|x| x.hit.name.as_str()).collect();
    assert_eq!(names, vec!["Mannequin_Large", "Mannequin_Medium"]);

    // limit applies after the order, total does not.
    let one = r.related(&large, RelatedMode::Rig, 1).unwrap();
    assert_eq!((one.related.len(), one.total), (1, 2));
    assert_eq!(one.related[0].hit.name, "Rig_Medium_General");
    // Limits and unknown assets as for the other modes.
    assert!(matches!(
        r.related(&large, RelatedMode::Rig, 0),
        Err(CatalogError::Invalid(_))
    ));
    assert!(matches!(
        r.related(&large, RelatedMode::Rig, 51),
        Err(CatalogError::Invalid(_))
    ));
    assert!(matches!(
        r.related("ast_00000000", RelatedMode::Rig, 5),
        Err(CatalogError::Invalid(_))
    ));
    // An asset without a rig relates to nothing.
    let plain = id("plain");
    let none = r.related(&plain, RelatedMode::Rig, 5).unwrap();
    assert_eq!((none.related.len(), none.total), (0, 0));
    assert!(r.asset_rig(&plain).unwrap().is_none());
    // The wide variant the app's clip picker uses.
    let wide = asset_catalog::rig::related(&r, &medium, 500).unwrap();
    assert_eq!(wide.total, 2);
}

fn env_png() -> Vec<u8> {
    // A 1x1 PNG.
    vec![
        0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 0x0D, b'I', b'H', b'D', b'R', 0,
        0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0, 0x1F, 0x15, 0xC4, 0x89, 0, 0, 0, 0x0D, b'I', b'D',
        b'A', b'T', 0x78, 0x9C, 0x63, 0xF8, 0xCF, 0xC0, 0xF0, 0x1F, 0, 0x05, 0, 0x01, 0xFF, 0x89,
        0x99, 0x3D, 0x1D, 0, 0, 0, 0, b'I', b'E', b'N', b'D', 0xAE, 0x42, 0x60, 0x82,
    ]
}
