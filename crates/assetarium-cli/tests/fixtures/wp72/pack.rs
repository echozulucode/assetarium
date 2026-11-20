//! WP-72S fixtures: pack `mx`, built through the binary from WP-72C's generated display-format
//! files (SVG, STL, TMX/TSX, Unity MAT with its `.meta`) plus hidden-format assets (`.url`,
//! `.xml`), and the machine-local `[search] hidden_formats` setting the child process reads.
//! Every byte is generated; no asset file is copied from anywhere.
#![allow(dead_code)]

use std::fs;
use std::path::PathBuf;

use asset_catalog::config::{read_hidden_formats, APP_ID, CONFIG_FILE};

use super::env::Env;
use super::fx;

/// Assets of pack `mx` whose only format is hidden by default (two `url`, one `xml`, and the
/// Unity `.meta` file, hidden by default since contract v5 §19.25.8 item 3).
pub const HIDDEN_BY_DEFAULT: [&str; 4] = ["atlas", "readme", "red.png", "site"];

/// The default hidden formats (`["meta", "url", "xml"]`, §19.25.8 item 3).
pub const DEFAULT_HIDDEN: [&str; 3] = asset_catalog::config::DEFAULT_HIDDEN_FORMATS;

/// Write pack `mx` and add it through `pack add`.
pub fn add_mixed_pack(e: &Env) {
    let src = e.root.join("src/mx");
    let files: Vec<(&str, Vec<u8>)> = vec![
        ("Vector/icon.svg", fx::svg()),
        ("Mesh/cube.stl", fx::stl_ascii()),
        ("Maps/level.tmx", fx::tmx("tiles.tsx")),
        ("Maps/tiles.tsx", fx::tsx("tilesheet.png")),
        (
            "Maps/tilesheet.png",
            fx::tilesheet([200, 30, 30, 255], [30, 30, 200, 255]),
        ),
        ("Materials/Red.mat", fx::unity_mat("Red", fx::RED_GUID)),
        ("Textures/red.png", fx::flat(8, 8, [255, 255, 255, 255])),
        ("Textures/red.png.meta", fx::unity_meta(fx::RED_GUID)),
        (
            "Docs/site.url",
            b"[InternetShortcut]\nURL=https://example.invalid/\n".to_vec(),
        ),
        (
            "Docs/readme.url",
            b"[InternetShortcut]\nURL=https://example.invalid/r\n".to_vec(),
        ),
        (
            "Data/atlas.xml",
            b"<TextureAtlas imagePath=\"none.png\"></TextureAtlas>".to_vec(),
        ),
        ("Art/Wall.png", fx::flat(4, 4, [9, 9, 9, 255])),
    ];
    for (rel, bytes) in files {
        let p = src.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, bytes).unwrap();
    }
    let o = e.run(&[
        "pack",
        "add",
        "mx",
        "--from",
        src.to_str().unwrap(),
        "--version",
        "1.0.0",
        "--json",
    ]);
    assert_eq!(o.code, 0, "pack add mx: {} {}", o.stdout, o.stderr);
}

/// ID of the asset `name` in pack `mx` (CLI search shows every format).
pub fn id_of(e: &Env, name: &str) -> String {
    let o = e.run(&["search", "--json", "--limit", "100", "-p", "mx"]);
    o.json()["hits"]
        .as_array()
        .unwrap()
        .iter()
        .find(|h| h["name"] == name)
        .unwrap_or_else(|| panic!("no asset {name} in {}", o.stdout))["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// The data folder the child process reads `config.toml` from. Linux (`XDG_DATA_HOME`) and macOS
/// (`HOME`) point it into the test's temporary folder; Windows has no such override.
pub fn child_data_dir(e: &Env) -> PathBuf {
    if cfg!(target_os = "linux") {
        e.root.join("xdg").join(APP_ID)
    } else if cfg!(target_os = "macos") {
        e.root.join("Library/Application Support").join(APP_ID)
    } else {
        asset_catalog::config::default_data_dir().unwrap()
    }
}

/// Make the child's hidden formats `list` when its data folder is the test's own; otherwise
/// leave this machine's real setting alone. True when the child will hide exactly `list`.
pub fn hidden_formats_are(e: &Env, list: &[&str]) -> bool {
    let dir = child_data_dir(e);
    if dir.starts_with(&e.root) {
        asset_catalog::config::write_hidden_formats(&dir, list).unwrap();
    }
    let now = read_hidden_formats(&dir.join(CONFIG_FILE));
    let ok = now == list;
    if !ok {
        eprintln!("skipped: this machine hides {now:?} and the test may not change that");
    }
    ok
}

/// The child will hide the default list: when its data folder is the test's own, its
/// `config.toml` has no `[search] hidden_formats` key (any written before is removed); on a
/// machine whose real setting is used (Windows), true only when that setting is the default.
pub fn hidden_formats_default(e: &Env) -> bool {
    let dir = child_data_dir(e);
    let file = dir.join(CONFIG_FILE);
    if dir.starts_with(&e.root) && file.exists() {
        fs::remove_file(&file).unwrap();
    }
    let now = read_hidden_formats(&file);
    let ok = now == DEFAULT_HIDDEN;
    if !ok {
        eprintln!("skipped: this machine hides {now:?} and the test may not change that");
    }
    ok
}
