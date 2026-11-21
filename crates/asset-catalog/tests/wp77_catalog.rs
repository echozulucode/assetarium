//! WP-77C (FE-8 M1, L1, L5), catalog side: an SWF (here a `ZWS`) is decoded once for its
//! timeline, thumbnail, view and every frame, and concurrent frame requests share that decode; `.blend` analysis rows reach the pack's analysis marker; a
//! card-version call reads the index through one session. Every file is generated.
//!
//! `asset_catalog::preview::swf_decodes` and `version_index_sessions` are process-wide counters:
//! only one test of this file decodes SWF files, and only one uses a `VersionLookup`.

#[path = "fixtures/wp43/env.rs"]
mod env;
#[path = "wp76_preview_support/mod.rs"]
mod w;

use std::time::Duration;

use asset_catalog::analysis::{analyze, AnalyzeRequest};
use asset_catalog::preview::{
    set_version_max_hold_for_tests, swf_decodes, swf_view_timeline, version_index_sessions,
    CardVersion, PreviewService, VersionLookup, MAX_HOLD,
};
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

/// The same movie as an LZMA (`ZWS`) file, laid out as Flash writes it (5 property bytes, no
/// size field), as `asset-analyze`'s WP-76A2 fixtures do.
fn as_zws(fws: &[u8]) -> Vec<u8> {
    assert_eq!(&fws[..3], b"FWS");
    let body = &fws[8..];
    let mut lz = Vec::new();
    lzma_rs::lzma_compress(&mut &body[..], &mut lz).unwrap();
    let mut props_stream = lz[..5].to_vec();
    props_stream.extend(&lz[13..]);
    let mut v = b"ZWS".to_vec();
    v.push(fws[3]);
    v.extend(((body.len() + 8) as u32).to_le_bytes());
    v.extend(((props_stream.len() - 5) as u32).to_le_bytes());
    v.extend(props_stream);
    v
}

/// FE-8 M1: without an analysis row the timeline and the first frame share one decode, and every
/// later frame, size, the thumbnail and the view reuse it. The frames equal the `FWS` twin's.
#[test]
fn zws_is_inflated_once_per_blob() {
    let e = Env::new();
    let fws = w::swf_frames(10);
    e.add_pack(
        "pk",
        &[
            ("Anim/walk.swf", fws.clone()),
            ("Zws/walkz.swf", as_zws(&fws)),
            ("Zws/runz.swf", as_zws(&w::swf_frames(12))),
        ],
    );
    let r = e.reader();
    let svc = PreviewService::new(&e.cfg).unwrap();
    let walk = e.id_of(&r, "pk", "walk");
    let walkz = e.id_of(&r, "pk", "walkz");
    let d0 = swf_decodes();
    // The FWS twin: one decode for its four frames.
    let plain: Vec<Vec<u8>> = [1, 4, 7, 10]
        .iter()
        .map(|&f| svc.frame(&r, &walk, 512, f).unwrap().bytes)
        .collect();
    assert_eq!(swf_decodes() - d0, 1);
    let d0 = swf_decodes();
    // No `swf` row yet: the timeline comes from the file, the frames from the same decode.
    let t = swf_view_timeline(&r, &walkz).unwrap().unwrap();
    assert_eq!((t.frames, t.sample.len()), (10, 10));
    let zws: Vec<Vec<u8>> = [1, 4, 7, 10]
        .iter()
        .map(|&f| {
            let t = svc.frame(&r, &walkz, 512, f).unwrap();
            assert!(t.problem.is_none(), "{:?}", t.problem);
            t.bytes
        })
        .collect();
    assert_eq!(
        zws, plain,
        "frames drawn from the decoded body are the file's"
    );
    for f in [2, 3, 5] {
        svc.frame(&r, &walkz, 1024, f).unwrap();
    }
    let thumb = svc.thumb(&r, &walkz, 128).unwrap();
    assert!(thumb.problem.is_none(), "{:?}", thumb.problem);
    svc.view(&r, &walkz, 1024).unwrap();
    assert_eq!(swf_decodes() - d0, 1, "one decode for the whole blob");
    // Concurrent requests for another blob share one decode (QA-10): the first decodes, the
    // others wait for its result.
    let runz = e.id_of(&r, "pk", "runz");
    let d = swf_decodes();
    std::thread::scope(|sc| {
        for f in [1u32, 3, 5, 7, 9, 11] {
            let (svc, r, runz) = (&svc, &r, &runz);
            sc.spawn(move || {
                let t = svc.frame(r, runz, 512, f).unwrap();
                assert!(t.problem.is_none(), "{f}: {:?}", t.problem);
            });
        }
    });
    assert_eq!(swf_decodes() - d, 1, "six concurrent frames, one decode");
    // With the analysis row (the analyzer inflates on its own) the frames still decode nothing.
    analyze(&e.cfg, &req(), &|_| {}).unwrap();
    let r = e.reader();
    let d1 = swf_decodes();
    for f in [6, 8, 9] {
        assert!(svc.frame(&r, &walkz, 512, f).unwrap().problem.is_none());
    }
    assert_eq!(swf_decodes(), d1);
}

/// FE-8 L1 (contract v5 §19.26.3): `.blend` rows count in the pack's analysis marker, on the
/// index side and the build side alike, so a sync after the analysis that wrote them does not
/// reload the pack again.
#[test]
fn blend_rows_reach_the_marker() {
    let e = Env::new();
    e.add_pack(
        "pk",
        &[
            (
                "Source/kit.blend",
                w::blend(Some((4, 4, &w::corners(4, 4)))),
            ),
            ("Art/tile.png", w::flat(8, 8, [1, 2, 3, 255])),
        ],
    );
    analyze(&e.cfg, &req(), &|_| {}).unwrap();
    let rows = e.cache_count(
        "SELECT count(*) FROM analysis WHERE analyzer <> 'refs'",
        None,
    );
    let blend = e.cache_count(
        "SELECT count(*) FROM analysis WHERE analyzer = 'blend'",
        None,
    );
    assert_eq!((rows, blend), (2, 1));
    let index = asset_core::index::schema::open_reader(&e.cfg.index).unwrap();
    let sig: String = index
        .query_row("SELECT catalog_sig FROM packs WHERE slug = 'pk'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert!(sig.contains(&format!("+a{rows}.")), "{sig}");
    drop(index);
    let rep = asset_core::index::sync::sync(e.cfg.catalog.as_ref().unwrap(), &e.cfg.index).unwrap();
    assert!(rep.packs_updated.is_empty(), "{:?}", rep.packs_updated);
}

/// FE-8 L5: one index session per call, even when the session would be reopened at every check
/// (a zero hold): the asset rows and the OBJ maps come from the same index file.
#[test]
fn versions_use_one_index_session_per_call() {
    let e = Env::new();
    let mut files: Vec<(String, Vec<u8>)> = w::obj_short("Obj");
    files.push(("Art/tile.png".into(), w::flat(8, 8, [1, 2, 3, 255])));
    let files: Vec<(&str, Vec<u8>)> = files.iter().map(|(p, b)| (p.as_str(), b.clone())).collect();
    e.add_pack("pk", &files);
    let r = e.reader();
    let obj = e.id_of(&r, "pk", "crate");
    let png = e.id_of(&r, "pk", "tile");
    let mut l = VersionLookup::new();
    set_version_max_hold_for_tests(Duration::ZERO);
    let s0 = version_index_sessions();
    let v = l.versions(&r, &[obj.as_str(), png.as_str()]);
    let opened = version_index_sessions() - s0;
    set_version_max_hold_for_tests(MAX_HOLD);
    assert!(
        v.iter().all(|v| matches!(v, CardVersion::Known(_))),
        "{v:?}"
    );
    assert_eq!(opened, 1, "one session for the rows and the OBJ maps");
}
