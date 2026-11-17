//! The WP-16 fixture pack: a few hand-written glTF/OBJ/MTL files and PNG placeholders (plain text
//! bytes, never decoded). Written from constants so line endings and hashes never depend on how
//! the repository was checked out. Shared by the catalog and CLI tests.
#![allow(dead_code)]

use std::fs;
use std::path::Path;

pub const GLTF_BANNER: &str = r#"{"asset":{"version":"2.0"},"buffers":[{"uri":"banner.bin","byteLength":4}],"images":[{"uri":"banner_tex.png"}]}"#;
pub const GLTF_TORCH: &str = r#"{"asset":{"version":"2.0"},"buffers":[{"uri":"torch.bin","byteLength":4}],"animations":[{"name":"flicker"}]}"#;

/// (pack-relative path, content). Ten files are indexed; `Thumbs.db` is a built-in ignore.
pub const FILES: &[(&str, &str)] = &[
    ("Dungeon/gltf/banner.gltf", GLTF_BANNER),
    ("Dungeon/gltf/banner.bin", "BIN0"),
    ("Dungeon/gltf/banner_tex.png", "PNG-PLACEHOLDER-A"),
    ("Dungeon/gltf/torch.gltf", GLTF_TORCH),
    ("Dungeon/gltf/torch.bin", "BIN1"),
    (
        "Dungeon/obj/banner.obj",
        "mtllib banner.mtl\nv 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n",
    ),
    (
        "Dungeon/obj/banner.mtl",
        "newmtl banner\nmap_Kd banner_tex.png\n",
    ),
    ("Dungeon/obj/banner_tex.png", "PNG-PLACEHOLDER-A"),
    ("Dungeon/Textures/stone.png", "PNG-PLACEHOLDER-B"),
    ("License.txt", "Test license text.\n"),
    ("Thumbs.db", "ignored"),
];

pub fn write_pack(root: &Path) {
    for (rel, content) in FILES {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, content).unwrap();
    }
}

/// A second, tiny pack for tests that change the catalog.
pub fn write_second_pack(root: &Path) {
    for (rel, content) in [
        ("Props/crate.obj", "v 0 0 0\n"),
        ("Props/barrel.obj", "v 1 1 1\n"),
    ] {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, content).unwrap();
    }
}
