//! WP-75: fixes for QA-8's findings in the catalog crate, on generated files only.
//!
//! - N2 (contract v5 §19.25.9 item 3): the DOS 8.3 folder map is built once per manifest, not
//!   once per asset.
//! - N3 (§19.25.9 item 4): the CC0 suggestion guard, on QA-8's probe packs and on the true
//!   positives that must still suggest CC0-1.0.

#[path = "fixtures/wp43/env.rs"]
mod env;
#[path = "fixtures/wp72/formats.rs"]
mod fx;

use asset_catalog::license::detect;
use asset_catalog::preview::{manifest_folder_map_builds, thumb_versions, PreviewService};
use env::Env;

/// An OBJ whose MTL names its diffuse map by the 8.3 alias of `wood texture.png` beside it.
fn obj_files(dir: &str, k: usize) -> Vec<(String, Vec<u8>)> {
    vec![
        (
            format!("{dir}/crate{k}.obj"),
            format!(
                "mtllib crate{k}.mtl\nv 0 0 0\nv 1 0 0\nv 1 1 0\nvt 0 0\nvt 1 0\nvt 1 1\n\
                 usemtl wood\nf 1/1 2/2 3/3\n"
            )
            .into_bytes(),
        ),
        (
            format!("{dir}/crate{k}.mtl"),
            b"newmtl wood\nKd 1 1 1\nmap_Kd WOODTE~1.PNG\n".to_vec(),
        ),
        (
            format!("{dir}/wood texture.png"),
            fx::flat(4, 4, [k as u8 * 20, 40, 60, 255]),
        ),
    ]
}

fn add(e: &Env, pack: &str, files: &[(String, Vec<u8>)]) {
    let files: Vec<(&str, Vec<u8>)> = files.iter().map(|(p, b)| (p.as_str(), b.clone())).collect();
    e.add_pack(pack, &files);
}

/// QA-8 N2: every OBJ card version and every 3DS thumbnail of a pack resolves its 8.3 names
/// through one folder map per manifest (it was rebuilt over the whole manifest for every asset).
#[test]
fn n2_folder_map_is_built_once_per_manifest() {
    let e = Env::new();
    let mut many = Vec::new();
    for k in 0..8 {
        many.extend(obj_files(&format!("Obj/g{}", k % 4), k));
    }
    for k in 0..4 {
        many.push((format!("Tds/b{k}/barrel.3ds"), fx::tds("BARREL~1.PNG")));
        many.push((
            format!("Tds/b{k}/barrel_diffuse.png"),
            fx::flat(4, 4, [200, 10, k as u8 * 30, 255]),
        ));
    }
    add(&e, "many", &many);
    add(&e, "other", &obj_files("Obj", 0));

    let r = e.reader();
    let cat = r.catalog_dir().to_path_buf();
    // Assets by name: the OBJ models are `crate<k>`, the 3DS models `barrel`.
    let ids = |pack: &str, name: &str| -> Vec<String> {
        e.assets(&r, pack)
            .into_iter()
            .filter(|a| a.1.starts_with(name) && a.2 == "model")
            .map(|a| a.0)
            .collect()
    };
    let objs = ids("many", "crate");
    let tds = ids("many", "barrel");
    assert_eq!((objs.len(), tds.len()), (8, 4), "{objs:?} {tds:?}");

    // Card versions of every OBJ (the batched path of `get_cards` and the card-versions pass).
    let refs: Vec<&str> = objs.iter().map(String::as_str).collect();
    let versions = thumb_versions(&r, &refs);
    assert!(versions.iter().all(Option::is_some), "{versions:?}");
    assert_eq!(manifest_folder_map_builds(&cat, "many", "1.0.0"), Some(1));
    // Again, and one by one: still the same map.
    for id in &refs {
        assert!(thumb_versions(&r, &[id])[0].is_some());
    }
    // 3DS thumbnails resolve `BARREL~1.PNG` through the same manifest's map.
    let svc = PreviewService::new(&e.cfg).unwrap();
    for id in &tds {
        let t = svc.thumb(&r, id, 64).unwrap();
        assert!(t.problem.is_none(), "{:?}", t.problem);
    }
    assert_eq!(manifest_folder_map_builds(&cat, "many", "1.0.0"), Some(1));

    // Another release is another manifest: its own map, built once.
    assert_eq!(manifest_folder_map_builds(&cat, "other", "1.0.0"), None);
    let other = ids("other", "crate");
    let refs: Vec<&str> = other.iter().map(String::as_str).collect();
    assert!(thumb_versions(&r, &refs)[0].is_some());
    assert!(thumb_versions(&r, &refs)[0].is_some());
    assert_eq!(manifest_folder_map_builds(&cat, "other", "1.0.0"), Some(1));
    assert_eq!(manifest_folder_map_builds(&cat, "many", "1.0.0"), Some(1));
}

/// A pack folder with one licence file `name` holding `text`, and a model beside it.
fn licence_dir(name: &str, text: &str) -> (tempfile::TempDir, std::path::PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("pack");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join(name), text).unwrap();
    std::fs::write(root.join("crate.obj"), b"v 0 0 0\n").unwrap();
    (tmp, root)
}

fn suggested(name: &str, text: &str) -> Option<String> {
    let (_tmp, root) = licence_dir(name, text);
    let d = detect(&root);
    assert!(!d.ambiguous, "{name}: {d:?}");
    assert_eq!(d.candidates.len(), 1, "{name}: {d:?}");
    d.suggested
}

/// QA-8 N3 (M3 probe packs `negation` and `html-href`): no CC0 suggestion.
#[test]
fn n3_negated_or_linked_cc0_suggests_nothing() {
    let negation = "This pack is NOT CC0.\nThis End User License Agreement is a commercial \
                    licence. You may not redistribute the assets.\nCopyright 2026 Example Studio.";
    assert_eq!(suggested("License.txt", negation), None);
    let href = "<!DOCTYPE html><html><head><title>Licence</title></head><body>\
                <h1>Licence</h1><p>Commercial licence. All rights reserved by Example Studio.\
                <a href=\"https://example.invalid/shop/cc0-alternatives\">store</a></p>\
                </body></html>";
    assert_eq!(suggested("License.html", href), None);
    // The other negations of §19.25.9 item 4.
    for text in [
        "These assets are not released as CC0.",
        "This licence isn't CC0 or any open licence.",
        "This licence is not a CC0 dedication.",
        "A non-CC0 licence: personal use only.",
        "No CC0, no redistribution.",
    ] {
        assert_eq!(suggested("License.txt", text), None, "{text}");
    }
    // A plain-text link to a foreign page that happens to say cc0.
    assert_eq!(
        suggested(
            "License.txt",
            "Commercial licence. See https://example.invalid/faq/cc0-vs-commercial for details."
        ),
        None
    );
    // RTF or HTML with a bare cc0 but neither the publicdomain/zero URL nor "creative commons
    // zero" / "public domain".
    assert_eq!(
        suggested(
            "EULA.rtf",
            "{\\rtf1\\ansi{\\fonttbl{\\f0 Arial;}}\\pard License: CC0 1.0 Universal\\par}"
        ),
        None
    );
    assert_eq!(
        suggested(
            "License.html",
            "<html><body><p>CC0 1.0 Universal</p></body></html>"
        ),
        None
    );
}

/// The earlier true positives (QA-8 M3 `cc0-kenney`, `cc0-legalcode`, `cc0-readme`, `cc0-html`)
/// still suggest CC0-1.0.
#[test]
fn n3_true_positives_still_suggest_cc0() {
    let cc0 = Some("CC0-1.0".to_owned());
    let kenney = "\n\tKenney Game Assets\n\t\n\t-----------------------------\n\n\
                  \tLicense: (Creative Commons Zero, CC0)\n\
                  \thttp://creativecommons.org/publicdomain/zero/1.0/\n\n\
                  \tThis content is free to use in personal, educational and commercial projects.\n\
                  \tSupport us by crediting Kenney or www.kenney.nl (this is not mandatory)\n";
    assert_eq!(suggested("License.txt", kenney), cc0);
    let legalcode = "Creative Commons Legal Code\n\nCC0 1.0 Universal\n\n    CREATIVE COMMONS \
                     CORPORATION IS NOT A LAW FIRM AND DOES NOT PROVIDE\n    LEGAL SERVICES. \
                     DISTRIBUTION OF THIS DOCUMENT DOES NOT CREATE AN\n    ATTORNEY-CLIENT \
                     RELATIONSHIP.\n";
    assert_eq!(suggested("LICENSE", legalcode), cc0);
    let readme = "# Pack\n\nAll assets are released under CC0 1.0 (public domain).\n";
    assert_eq!(suggested("README.md", readme), cc0);
    let html = "<!DOCTYPE html><html><body><h1>Licence</h1><p>Public domain: \
                <a href=\"https://creativecommons.org/publicdomain/zero/1.0/\">CC0 1.0</a>\
                </p></body></html>";
    assert_eq!(suggested("License.html", html), cc0);
    // Kenney-style text with only the bare word, and Markdown link text.
    assert_eq!(
        suggested("License.txt", "License: (Creative Commons Zero, CC0)"),
        cc0
    );
    assert_eq!(
        suggested(
            "License.md",
            "No attribution required. Released under [CC0](https://example.invalid/cc0)."
        ),
        cc0
    );
    // RTF and HTML with "public domain" beside the bare word.
    assert_eq!(
        suggested(
            "EULA.rtf",
            "{\\rtf1\\ansi\\pard Public domain dedication: CC0 1.0 Universal\\par}"
        ),
        cc0
    );
    assert_eq!(
        suggested(
            "License.html",
            "<html><body><p>CC0 1.0 Universal (public domain)</p></body></html>"
        ),
        cc0
    );
}
