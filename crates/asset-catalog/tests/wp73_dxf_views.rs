//! WP-73 (contract v5 §19.25.8 item 2): DXF view sizes are cached under the render key plus
//! `-w2`, so 1-px views cached before the wider lines are never served again; thumbnails keep
//! their keys. Fixtures are generated; no asset file is read from anywhere.

#[path = "fixtures/wp43/env.rs"]
mod env;
#[path = "fixtures/wp72/formats.rs"]
mod fx;

use asset_catalog::preview::cache::{thumb_path, thumbs_dir};
use asset_catalog::preview::{format_view, PreviewService, DXF_VIEW_SUFFIX};
use asset_render::RENDERER_VERSION;
use env::Env;

#[test]
fn dxf_views_replace_old_cache_files_thumbnails_do_not() {
    let e = Env::new();
    e.add_pack(
        "dx",
        &[
            ("Plans/plan.dxf", fx::dxf()),
            ("Vector/icon.svg", fx::svg()),
        ],
    );
    let r = e.reader();
    let plan = e.id_of(&r, "dx", "plan");
    let icon = e.id_of(&r, "dx", "icon");
    let key = format_view(&r, &plan).unwrap().unwrap().key;
    let dir = thumbs_dir(&e.cfg.index);
    // A view cached before WP-73 (1 px lines) sits under the plain key.
    let old = fx::flat(16, 16, [1, 2, 3, 255]);
    let stale = thumb_path(&dir, &key, RENDERER_VERSION, 1024, "png");
    std::fs::create_dir_all(stale.parent().unwrap()).unwrap();
    std::fs::write(&stale, &old).unwrap();
    let svc = PreviewService::new(&e.cfg).unwrap();
    assert!(
        svc.cached_view(&r, &plan, 1024).unwrap().is_none(),
        "the old view is not served"
    );
    let v = svc.view(&r, &plan, 1024).unwrap();
    assert!(!v.placeholder, "{:?}", v.problem);
    assert_ne!(v.bytes, old);
    assert_eq!(v.key, key, "the render key itself is unchanged");
    let fresh = thumb_path(
        &dir,
        &format!("{key}{DXF_VIEW_SUFFIX}"),
        RENDERER_VERSION,
        1024,
        "png",
    );
    assert_eq!(std::fs::read(&fresh).unwrap(), v.bytes);
    assert_eq!(
        svc.cached_view(&r, &plan, 1024).unwrap().unwrap().bytes,
        v.bytes
    );
    // A DXF thumbnail and an SVG view keep the plain key.
    let t = svc.thumb(&r, &plan, 256).unwrap();
    assert!(!t.placeholder);
    let ext = asset_render::encode::THUMB_FORMAT.ext();
    assert_eq!(
        std::fs::read(thumb_path(&dir, &key, RENDERER_VERSION, 256, ext)).unwrap(),
        t.bytes
    );
    let ikey = format_view(&r, &icon).unwrap().unwrap().key;
    let iv = svc.view(&r, &icon, 1024).unwrap();
    assert_eq!(
        std::fs::read(thumb_path(&dir, &ikey, RENDERER_VERSION, 1024, "png")).unwrap(),
        iv.bytes
    );
}
