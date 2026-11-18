//! v5b (contract §19.4.10): `format_dir_ids` and the embedded `kenney` / `limezu` packs.

use asset_core::rules::{RulePack, RulePacks};

/// Digests recorded at 6f99b7a, before `format_dir_ids` existed.
const KAYKIT_DIGEST: &str = "b3:a18fd3edb778a1d30935bb28a4e2dbcb2c40aef578ac92cad34b940de11d6770";
const DEFAULT_DIGEST: &str = "b3:ac57f8f494e4b311f062483c22a99fcc5f922105e186ae70fa84ed6e69bad689";

#[test]
fn kaykit_and_default_digests_unchanged() {
    let packs = RulePacks::embedded();
    assert_eq!(
        packs.resolve("kaykit").unwrap().digest().to_string(),
        KAYKIT_DIGEST
    );
    assert_eq!(
        packs.resolve("default").unwrap().digest().to_string(),
        DEFAULT_DIGEST
    );
}

#[test]
fn embedded_has_kenney_and_limezu() {
    let packs = RulePacks::embedded();
    for p in ["kenney", "limezu"] {
        assert!(packs.get(p).is_some(), "{p}");
        packs.resolve(p).unwrap();
    }
}

#[test]
fn kenney_format_dirs_map_to_ids() {
    let k = RulePacks::embedded().resolve("kenney").unwrap();
    for (dir, id) in [
        ("GLB format", "glb"),
        ("GLTF format", "gltf"),
        ("FBX format", "fbx"),
        ("OBJ format", "obj"),
        ("fbx", "fbx"),
    ] {
        assert_eq!(k.format_dir(dir).unwrap().to_string(), id, "{dir}");
    }
    assert!(k.format_dir("Previews").is_none());
    // The default pack does not know the folder; a listed folder without a map entry keeps the
    // whitespace-stripped name.
    let d = RulePacks::embedded().resolve("default").unwrap();
    assert!(d.format_dir("GLB format").is_none());
}

#[test]
fn format_dir_ids_digest_only_when_present() {
    let base = "$rules: 1\npublisher: x\ngrouping:\n  format_dirs: [\"a format\"]\n";
    let with = format!("{base}  format_dir_ids: {{ \"a format\": a }}\n");
    let p0 = RulePack::parse("x", base).unwrap();
    let p1 = RulePack::parse("x", &with).unwrap();
    assert_ne!(p0.digest(), p1.digest());
    assert_eq!(p0.format_dir("A Format").unwrap().to_string(), "aformat");
    assert_eq!(p1.format_dir("A Format").unwrap().to_string(), "a");
    let bad = format!("{base}  format_dir_ids: {{ \"a format\": \"Not Valid!\" }}\n");
    assert!(RulePack::parse("x", &bad).is_err());
}
