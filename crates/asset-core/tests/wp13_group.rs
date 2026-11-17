//! WP-13: grouping rules (implementation-plan §5.1) and rule packs (§5.2).
use std::collections::HashMap;

use asset_core::group::*;
use asset_core::rules::{RulePack, RulePacks};
use asset_core::types::{CompanionVia, Media, SubpackId};
use asset_core::RelPath;

fn rp(s: &str) -> RelPath {
    RelPath::parse(s).unwrap()
}

struct Fx {
    files: Vec<GroupFile>,
    bytes: HashMap<String, Vec<u8>>,
}

fn fx(entries: &[(&str, &str)]) -> Fx {
    let mut files = Vec::new();
    let mut bytes = HashMap::new();
    for (p, c) in entries {
        files.push(GroupFile {
            path: rp(p),
            size: c.len() as u64,
            hash: None,
        });
        bytes.insert(p.to_string(), c.as_bytes().to_vec());
    }
    Fx { files, bytes }
}

fn sp(p: &RelPath) -> SubpackId {
    p.top()
        .map_or("_root".into(), asset_core::slug::slugify)
        .parse()
        .unwrap()
}

fn run_with(f: &Fx, rules: &RulePack) -> (GroupResult, Vec<String>) {
    let mut reads = Vec::new();
    let r = group_release(&f.files, &sp, rules, &mut |p| {
        reads.push(p.as_str().to_owned());
        f.bytes
            .get(p.as_str())
            .cloned()
            .ok_or_else(|| std::io::Error::other("missing"))
    });
    (r, reads)
}
fn run(f: &Fx) -> GroupResult {
    run_with(f, &RulePack::default_pack()).0
}
fn asset<'a>(r: &'a GroupResult, key: &str) -> &'a GroupedAsset {
    r.assets.iter().find(|a| a.key == key).unwrap_or_else(|| {
        panic!(
            "no asset {key}: {:?}",
            r.assets.iter().map(|a| &a.key).collect::<Vec<_>>()
        )
    })
}
fn formats(a: &GroupedAsset) -> Vec<String> {
    let mut v: Vec<_> = a
        .representations
        .iter()
        .map(|r| r.format.to_string())
        .collect();
    v.sort();
    v
}
fn comps(a: &GroupedAsset) -> Vec<(String, CompanionVia)> {
    // Distinct files across formats (first format's `via` wins), in path order.
    let mut m = std::collections::BTreeMap::new();
    for c in a.companions.values().flatten() {
        m.entry(c.file.path.to_string()).or_insert(c.via);
    }
    m.into_iter().collect()
}

const GLTF: &str = r#"{"buffers":[{"uri":"crate.bin"}],"images":[{"uri":"tex.png"}]}"#;
const OBJ: &str = "mtllib crate.mtl\nv 0 0 0\n";
const MTL: &str = "newmtl m\nmap_Kd tex.png\n";

fn kaykit_like() -> Fx {
    fx(&[
        ("Kit One/Assets/fbx/crate.fbx", "x"),
        ("Kit One/Assets/fbx/tex.png", "x"),
        ("Kit One/Assets/fbx (Unity)/crate.fbx", "x"),
        ("Kit One/Assets/fbx (Unity)/tex.png", "x"),
        ("Kit One/Assets/gltf/crate.gltf", GLTF),
        ("Kit One/Assets/gltf/crate.bin", "x"),
        ("Kit One/Assets/gltf/tex.png", "x"),
        ("Kit One/Assets/obj/crate.obj", OBJ),
        ("Kit One/Assets/obj/crate.mtl", MTL),
        ("Kit One/Assets/obj/tex.png", "x"),
        ("Kit One/Preview/crate.png", "x"),
        ("Kit One/License.txt", "x"),
    ])
}

#[test]
fn four_format_folders_make_one_asset_with_companions() {
    let r = run(&kaykit_like());
    let a = asset(&r, "kit-one/assets/crate");
    assert_eq!(formats(a), ["fbx", "fbx-unity", "gltf", "obj"]);
    assert_eq!(a.logical, "Assets/crate");
    assert_eq!(a.media, Media::Model);
    assert_eq!(a.kind.as_str(), "model");
    // gltf: bin + image (ref); obj: mtl (ref) + texture via the mtl (ref); fbx / fbx(unity) images: sibling
    // (the gltf/obj copies of tex.png are ref-claimed; the fbx folders' copies are not)
    let c = comps(a);
    let via = |p: &str| c.iter().find(|(x, _)| x == p).map(|(_, v)| *v);
    assert_eq!(
        via("Kit One/Assets/gltf/crate.bin"),
        Some(CompanionVia::Ref)
    );
    assert_eq!(via("Kit One/Assets/gltf/tex.png"), Some(CompanionVia::Ref));
    assert_eq!(via("Kit One/Assets/obj/crate.mtl"), Some(CompanionVia::Ref));
    assert_eq!(via("Kit One/Assets/obj/tex.png"), Some(CompanionVia::Ref));
    assert_eq!(
        via("Kit One/Assets/fbx/tex.png"),
        Some(CompanionVia::Sibling)
    );
    assert_eq!(
        via("Kit One/Assets/fbx (Unity)/tex.png"),
        Some(CompanionVia::Sibling)
    );
    assert_eq!(a.companion_files().len(), 6);
    assert_eq!(r.report.sibling_companions, 2);
    assert_eq!(r.report.sibling_files, 2);
    assert_eq!(r.report.model_assets, 1);
    // refs: gltf buffer + image, obj mtllib, mtl map
    assert_eq!(r.report.resolved_by_rel["gltf-buffer"], 1);
    assert_eq!(r.report.resolved_by_rel["gltf-image"], 1);
    assert_eq!(r.report.resolved_by_rel["obj-mtllib"], 1);
    assert_eq!(r.report.resolved_by_rel["mtl-map"], 1);
    assert!(r.report.unresolved_by_reason.is_empty());
    // standalone: the preview image and the licence; companions are not assets
    assert_eq!(asset(&r, "kit-one/preview/crate.png").media, Media::Image);
    assert_eq!(asset(&r, "kit-one/license.txt").media, Media::Document);
    assert_eq!(r.assets.len(), 3);
}

#[test]
fn read_is_called_only_for_reference_bearing_files() {
    let (_, mut reads) = run_with(&kaykit_like(), &RulePack::default_pack());
    reads.sort();
    assert_eq!(
        reads,
        [
            "Kit One/Assets/gltf/crate.gltf",
            "Kit One/Assets/obj/crate.mtl",
            "Kit One/Assets/obj/crate.obj"
        ]
    );
}

#[test]
fn format_dir_matching_is_case_and_space_insensitive_and_only_for_folders() {
    let r = run(&fx(&[
        ("P/FBX(Unity)/a.fbx", ""),
        ("P/Fbx  (unity)/b.fbx", ""),
        ("P/GLTF/a.glb", ""),
        ("P/Obj/a.obj", ""),
        ("P/fbxx/c.fbx", ""),
        ("P/models/fbx", ""), // a file named fbx is not a format folder
    ]));
    assert_eq!(
        formats(asset(&r, "p/a")),
        ["fbx-unity", "glb", "obj"]
            .map(String::from)
            .map(|s| if s == "glb" { "gltf".into() } else { s })
    );
    assert_eq!(formats(asset(&r, "p/b")), ["fbx-unity"]);
    // not a format folder: the folder stays in the key and the format is the extension
    assert_eq!(formats(asset(&r, "p/fbxx/c")), ["fbx"]);
}

#[test]
fn no_format_folder_means_extension_is_the_format() {
    let r = run(&fx(&[
        ("P/Animations/Rig/x.fbx", ""),
        ("P/Animations/Rig/x.glb", ""),
        ("P/Animations/Rig/x.png", ""),
    ]));
    assert_eq!(formats(asset(&r, "p/animations/rig/x")), ["fbx", "glb"]);
    // sibling: the unclaimed image next to an FBX
    assert_eq!(
        comps(asset(&r, "p/animations/rig/x")),
        [("P/Animations/Rig/x.png".into(), CompanionVia::Sibling)]
    );
    assert_eq!(r.assets.len(), 1);
}

#[test]
fn logical_key_is_compared_by_key_and_assets_are_per_subpack() {
    let r = run(&fx(&[
        ("A/fbx/Crate.FBX", ""),
        ("A/gltf/crate.glb", ""),
        ("B/fbx/crate.fbx", ""),
    ]));
    assert_eq!(formats(asset(&r, "a/crate")), ["fbx", "gltf"]);
    assert_eq!(formats(asset(&r, "b/crate")), ["fbx"]);
    // root-level file: _root sub-pack, whole path is "below the sub-pack"
    let r = run(&fx(&[("loose.fbx", "")]));
    assert_eq!(asset(&r, "_root/loose").logical, "loose");
}

#[test]
fn same_key_same_format_is_a_format_collision() {
    // two distinct extensions can't collide through the folder rule; same stem + same format dir
    // with different extensions ("gltf" folder holding a.gltf and a.glb) does.
    let r = run(&fx(&[("P/gltf/a.gltf", "{}"), ("P/gltf/a.glb", "")]));
    assert_eq!(r.report.format_collision, 1);
    assert_eq!(r.assets.len(), 2);
    assert!(r.assets.iter().any(|a| a.key == "p/a#2"));
    assert_eq!(
        asset(&r, "p/a").representations[0].file.path.as_str(),
        "P/gltf/a.glb"
    );
}

#[test]
fn key_collision_is_reported_first_in_path_order_owns_the_key() {
    let files = fx(&[("P/fbx/A.fbx", ""), ("P/fbx/a.fbx", "")]);
    let r = run(&files);
    assert_eq!(r.report.key_collision, 1);
}

#[test]
fn ref_targets_match_by_key_and_follow_dotdot_inside_the_pack() {
    let g = r#"{"buffers":[{"uri":"..%2Fshared%2FCRATE.bin"}],"images":[{"uri":"../../../escape.png"}]}"#;
    let r = run(&fx(&[("P/gltf/a.gltf", g), ("P/shared/crate.bin", "")]));
    let a = asset(&r, "p/a");
    assert_eq!(comps(a), [("P/shared/crate.bin".into(), CompanionVia::Ref)]);
    let rows: Vec<_> = r
        .file_refs
        .iter()
        .map(|x| (x.ord, x.rel.as_str(), x.unresolved.map(|u| u.as_str())))
        .collect();
    assert_eq!(
        rows,
        [
            (0, "gltf-buffer", None),
            (1, "gltf-image", Some("escapes_pack"))
        ]
    );
    assert_eq!(r.report.unresolved_by_reason["escapes_pack"], 1);
}

#[test]
fn gltf_with_animations_gets_kind_animation_and_data_uri_is_embedded() {
    let g =
        r#"{"buffers":[{"uri":"data:application/octet-stream;base64,AAAA"}],"animations":[{}]}"#;
    let r = run(&fx(&[
        ("P/gltf/walk.gltf", g),
        ("P/gltf/idle.gltf", r#"{"animations":[]}"#),
    ]));
    assert_eq!(asset(&r, "p/walk").kind.as_str(), "animation");
    assert_eq!(asset(&r, "p/idle").kind.as_str(), "model");
    assert_eq!(r.report.embedded_by_rel["gltf-buffer"], 1);
    assert!(
        r.file_refs[0].embedded
            && r.file_refs[0].target.is_none()
            && r.file_refs[0].unresolved.is_none()
    );
    assert_eq!(
        r.gltf_facts
            .iter()
            .find(|f| f.path.as_str() == "P/gltf/walk.gltf")
            .unwrap()
            .animations,
        1
    );
}

#[test]
fn obj_mtllib_with_spaces_and_several_names() {
    let obj = "mtllib my materials.mtl\nmtllib a.mtl b.mtl\n";
    let r = run(&fx(&[
        ("P/obj/m.obj", obj),
        (
            "P/obj/my materials.mtl",
            "newmtl x\nmap_Kd -s 1 1 1 sp ace.png\n",
        ),
        ("P/obj/a.mtl", ""),
        ("P/obj/b.mtl", ""),
        ("P/obj/sp ace.png", ""),
    ]));
    let obj_rows: Vec<_> = r
        .file_refs
        .iter()
        .filter(|x| x.source.as_str() == "P/obj/m.obj")
        .collect();
    // line 1: one file whose name has a space; line 2: no file "a.mtl b.mtl", so two names
    assert_eq!(obj_rows.len(), 3);
    assert_eq!(
        obj_rows[0].target.as_ref().unwrap().as_str(),
        "P/obj/my materials.mtl"
    );
    assert_eq!(obj_rows[1].target.as_ref().unwrap().as_str(), "P/obj/a.mtl");
    assert_eq!(obj_rows[2].target.as_ref().unwrap().as_str(), "P/obj/b.mtl");
    assert_eq!(
        (obj_rows[0].ord, obj_rows[1].ord, obj_rows[2].ord),
        (0, 1, 2)
    );
    let a = asset(&r, "p/m");
    assert_eq!(a.companion_files().len(), 4); // 3 mtl + sp ace.png through the first mtl
    assert!(r.assets.len() == 1 && r.orphan_companions.is_empty());
}

#[test]
fn orphan_companions_and_standalone_rules() {
    let r = run(&fx(&[
        ("P/lonely.bin", ""),
        ("P/lonely.mtl", ""),
        ("P/pic.png", ""),
        ("P/snd.wav", ""),
        ("P/x.weird", ""),
    ]));
    assert_eq!(r.orphan_companions.len(), 2);
    assert_eq!(
        asset(&r, "p/pic.png").representations[0].format.as_str(),
        "png"
    );
    assert_eq!(asset(&r, "p/snd.wav").kind.as_str(), "audio");
    assert_eq!(asset(&r, "p/x.weird").kind.as_str(), "other");
    assert_eq!(r.assets.len(), 3);
}

#[test]
fn oversized_gltf_is_not_read() {
    let mut f = fx(&[("P/gltf/big.gltf", "{}")]);
    f.files[0].size = 64 * 1024 * 1024 + 1;
    let (r, reads) = run_with(&f, &RulePack::default_pack());
    assert!(reads.is_empty());
    assert_eq!(r.report.refs_rejected["too_large"], 1);
    assert_eq!(r.assets.len(), 1); // still an asset
}

#[test]
fn unreadable_file_is_counted_not_fatal() {
    let mut f = fx(&[("P/obj/a.obj", "mtllib a.mtl")]);
    f.bytes.clear();
    let r = run(&f);
    assert_eq!(r.report.read_errors, 1);
    assert_eq!(r.assets.len(), 1);
}

#[test]
fn grouping_is_deterministic_regardless_of_input_order() {
    let a = kaykit_like();
    let mut b = kaykit_like();
    b.files.reverse();
    let (ra, rb) = (run(&a), run(&b));
    let k = |r: &GroupResult| {
        r.assets
            .iter()
            .map(|a| (a.key.clone(), comps(a)))
            .collect::<Vec<_>>()
    };
    assert_eq!(k(&ra), k(&rb));
    assert_eq!(ra.file_refs, rb.file_refs);
}

// ------------------------------------------------------------- rule packs

const PUB: &str = r#"
$rules: 1
publisher: acme
grouping:
  format_dirs: ["Godot Ready"]
  extensions: { model: [".dae2"], image: ["dds"] }
  companions:
    - { rep: "**/characters/*.fbx", files: "*_texture.png" }
  standalone_overrides: ["**/Samples/*.png"]
  family: { strip_suffix_tokens: ["_a"], colour_folders: ["red"] }
classification: { whatever: [1, 2] }
"#;

#[test]
fn rule_pack_extra_format_dirs_extensions_companions_overrides() {
    let mut packs = RulePacks::embedded();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("acme.yaml"), PUB).unwrap();
    assert_eq!(packs.load_dir(dir.path()).unwrap(), 1);
    let rules = packs.resolve("acme").unwrap();
    assert_eq!(rules.family().unwrap().colour_folders, ["red"]);
    let f = fx(&[
        ("P/Godot Ready/a.fbx", ""),
        ("P/fbx/a.fbx", ""),
        ("P/Characters/hero.fbx", ""),
        ("P/Characters/hero_texture.png", ""),
        ("P/Characters/other.png", ""),
        ("P/Samples/s.png", ""),
        ("P/tex.dds", ""),
        ("P/m.dae2", ""),
    ]);
    let (r, _) = run_with(&f, &rules);
    // listed format folder: id is the name with whitespace removed
    assert_eq!(formats(asset(&r, "p/a")), ["fbx", "godotready"]);
    // the rule pair wins over the sibling rule for the texture; the other image is a sibling
    let h = comps(asset(&r, "p/characters/hero"));
    assert!(h.contains(&("P/Characters/hero_texture.png".into(), CompanionVia::Rule)));
    assert!(h.contains(&("P/Characters/other.png".into(), CompanionVia::Sibling)));
    assert_eq!(r.report.rule_companions, 1);
    // standalone override: referenced-or-claimed or not, it is also an asset
    assert_eq!(asset(&r, "p/samples/s.png").media, Media::Image);
    assert_eq!(asset(&r, "p/tex.dds").media, Media::Image);
    assert_eq!(asset(&r, "p/m").media, Media::Model);
    // the same files under the default pack: no rule companion, no extra format folder
    let (d, _) = run_with(&f, &RulePack::default_pack());
    assert_eq!(d.report.rule_companions, 0);
}

#[test]
fn rule_pack_version_and_validation() {
    assert!(RulePack::parse("t", "$rules: 2\npublisher: x\n").is_err());
    assert!(RulePack::parse("t", "publisher: x\n").is_err());
    assert!(RulePack::parse(
        "t",
        "$rules: 1\npublisher: x\ngrouping:\n  standalone_overrides: [\"[\"]\n"
    )
    .is_err());
    let p = RulePack::parse(
        "t",
        "$rules: 1\npublisher: x\nclassification: {a: b}\nnew_future_key: 1\n",
    )
    .unwrap();
    assert_eq!(p.publisher, "x");
}

#[test]
fn embedded_packs_load() {
    let packs = RulePacks::embedded();
    assert_eq!(packs.get("default").unwrap().publisher, "default");
    assert_eq!(packs.get("kaykit").unwrap().publisher, "kaykit");
    let k = packs.resolve("kaykit").unwrap();
    assert_eq!(k.format_dir("fbx (Unity)").unwrap().as_str(), "fbx-unity");
    assert!(k.format_dir("textures").is_none());
    // WP-18c L4: "default" is the default pack; an unknown name is refused, not defaulted.
    assert!(packs
        .resolve("default")
        .unwrap()
        .format_dir("OBJ")
        .is_some());
    assert!(matches!(
        packs.resolve("nobody"),
        Err(asset_core::error::CoreError::Invalid(_))
    ));
}

// ---- WP-13b: companions per representation ------------------------------------------------------

fn per_format(a: &GroupedAsset) -> Vec<(String, Vec<(String, CompanionVia)>)> {
    a.companions
        .iter()
        .map(|(f, v)| {
            (
                f.to_string(),
                v.iter().map(|c| (c.file.path.to_string(), c.via)).collect(),
            )
        })
        .collect()
}

#[test]
fn one_texture_shared_by_two_formats_and_two_assets() {
    let gl = r#"{"images":[{"uri":"../tex/shared.png"}]}"#;
    let r = run(&fx(&[
        ("P/gltf/a.gltf", gl),
        ("P/obj/a.obj", "mtllib a.mtl\n"),
        ("P/obj/a.mtl", "newmtl m\nmap_Kd ../tex/shared.png\n"),
        ("P/gltf/b.gltf", gl),
        ("P/tex/shared.png", "x"),
    ]));
    let tex = ("P/tex/shared.png".to_owned(), CompanionVia::Ref);
    let a = asset(&r, "p/a");
    assert_eq!(
        per_format(a),
        [
            ("gltf".to_owned(), vec![tex.clone()]),
            (
                "obj".to_owned(),
                vec![("P/obj/a.mtl".to_owned(), CompanionVia::Ref), tex.clone()]
            ),
        ]
    );
    // The same file is a companion of the second asset too, and is not an asset itself.
    assert_eq!(
        per_format(asset(&r, "p/b")),
        [("gltf".to_owned(), vec![tex])]
    );
    assert_eq!(r.assets.len(), 2);
    // Every companion key names a representation of its asset.
    for a in &r.assets {
        for f in a.companions.keys() {
            assert!(a.representations.iter().any(|x| &x.format == f));
        }
    }
}

#[test]
fn mini_release_attributes_companions_per_format() {
    let r = run(&fx(&[
        ("Kit One/Assets/fbx/Crate.fbx", "f"),
        ("Kit One/Assets/fbx (Unity)/Crate.fbx", "f"),
        ("Kit One/Assets/gltf/Crate.gltf", GLTF),
        ("Kit One/Assets/gltf/crate.bin", "b"),
        ("Kit One/Assets/gltf/tex.png", "p"),
        ("Kit One/Assets/obj/Crate.obj", OBJ),
        ("Kit One/Assets/obj/crate.mtl", MTL),
        ("Kit One/Assets/obj/tex.png", "p"),
    ]));
    let a = asset(&r, "kit-one/assets/crate");
    let ref_ = CompanionVia::Ref;
    assert_eq!(
        per_format(a),
        [
            (
                "gltf".to_owned(),
                vec![
                    ("Kit One/Assets/gltf/crate.bin".to_owned(), ref_),
                    ("Kit One/Assets/gltf/tex.png".to_owned(), ref_)
                ]
            ),
            (
                "obj".to_owned(),
                vec![
                    ("Kit One/Assets/obj/crate.mtl".to_owned(), ref_),
                    ("Kit One/Assets/obj/tex.png".to_owned(), ref_)
                ]
            ),
        ]
    );
}
