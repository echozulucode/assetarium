//! WP-12 acceptance: structured YAML/TOML writers and pack.yaml.

use std::fs;
use std::path::Path;

use asset_core::error::{CoreError, GuardError};
use asset_core::pack::{CommitToRepo, PackYaml};
use asset_core::yamlio::{
    bak_path, load_toml, toml_set, update_toml, update_yaml, update_yaml_or_default,
    update_yaml_value,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

const PACK: &str = r#"# hand-written, with a comment
assetarium: 1
pack: kaykit-complete
title: The Complete KayKit Collection
publisher: Kay Lousberg
homepage: https://kaylousberg.com          # optional
license: { id: CC0-1.0, file: License.txt, commit_to_repo: allowed }
rules: kaykit
hashes: [blake3, sha256]
ignore: ["*.url"]
future_key: { nested: [1, 2, 3] }
subpacks:
  kaykit-dungeon-remastered-1-1: { alias: dungeon, title: Dungeon Pack, note: keep me }
"#;

fn write(dir: &Path, name: &str, text: &str) -> std::path::PathBuf {
    let p = dir.join(name);
    fs::write(&p, text).unwrap();
    p
}

#[test]
fn pack_yaml_loads_every_field_and_keeps_unknown_keys() {
    let d = tempfile::tempdir().unwrap();
    let f = write(d.path(), "pack.yaml", PACK);
    let p = PackYaml::load(&f).unwrap();
    assert_eq!(p.pack.as_str(), "kaykit-complete");
    assert_eq!(p.homepage.as_deref(), Some("https://kaylousberg.com"));
    let lic = p.license.as_ref().unwrap();
    assert_eq!(lic.commit_to_repo, CommitToRepo::Allowed);
    assert_eq!(lic.file.as_deref(), Some("License.txt"));
    assert_eq!(p.rules.as_deref(), Some("kaykit"));
    assert!(p.wants_sha256());
    let o = p.scan_options();
    assert!(o.sha256);
    assert_eq!(o.ignore, ["*.url"]);
    assert!(p.extra.contains_key("future_key"));
    let sub = &p.subpacks.iter().next().unwrap().1;
    assert_eq!(sub.alias.as_deref(), Some("dungeon"));
    assert!(sub.extra.contains_key("note"));
}

#[test]
fn pack_update_keeps_unknown_keys_writes_bak_and_is_canonical() {
    let d = tempfile::tempdir().unwrap();
    let f = write(d.path(), "pack.yaml", PACK);
    let ch = PackYaml::update(&f, |p| p.title = Some("Renamed".into())).unwrap();
    assert!(ch.written && ch.backed_up);
    assert_eq!(fs::read_to_string(bak_path(&f)).unwrap(), PACK);
    let back = PackYaml::load(&f).unwrap();
    assert_eq!(back.title.as_deref(), Some("Renamed"));
    assert_eq!(back.extra["future_key"]["nested"][2], 3);
    assert!(back
        .subpacks
        .values()
        .next()
        .unwrap()
        .extra
        .contains_key("note"));
    // Top-level keys are sorted in the file.
    let text = fs::read_to_string(&f).unwrap();
    let keys: Vec<&str> = text
        .lines()
        .filter(|l| !l.starts_with(' ') && !l.starts_with('-') && l.contains(':'))
        .map(|l| l.split(':').next().unwrap())
        .collect();
    let mut sorted = keys.clone();
    sorted.sort_unstable();
    assert_eq!(keys, sorted, "{text}");
    // Second edit: file is already canonical, so no new .bak content and byte-stable output.
    let bak_before = fs::read(bak_path(&f)).unwrap();
    let ch = PackYaml::update(&f, |p| p.title = Some("Renamed again".into())).unwrap();
    assert!(ch.written && !ch.backed_up);
    assert_eq!(fs::read(bak_path(&f)).unwrap(), bak_before);
    // A no-op edit writes nothing.
    let before = fs::read(&f).unwrap();
    let ch = PackYaml::update(&f, |_| {}).unwrap();
    assert!(!ch.written);
    assert_eq!(fs::read(&f).unwrap(), before);
}

#[test]
fn no_bak_when_original_is_already_canonical() {
    let d = tempfile::tempdir().unwrap();
    let f = d.path().join("pack.yaml");
    PackYaml::new("p1".parse().unwrap()).create(&f).unwrap();
    assert!(PackYaml::create(&PackYaml::new("p1".parse().unwrap()), &f).is_err()); // must not exist
    let ch = PackYaml::update(&f, |p| p.publisher = Some("Me".into())).unwrap();
    assert!(ch.written && !ch.backed_up);
    assert!(!bak_path(&f).exists());
    // Only the pack file (and no temp files) in the folder.
    assert_eq!(fs::read_dir(d.path()).unwrap().count(), 1);
}

#[test]
fn refuses_newer_version_unparsable_and_wrong_shape() {
    let d = tempfile::tempdir().unwrap();
    let newer = write(d.path(), "newer.yaml", "assetarium: 2\npack: p1\n");
    let r = PackYaml::update(&newer, |p| p.title = Some("x".into()));
    assert!(matches!(
        r,
        Err(CoreError::Guard(GuardError::NewerFormat {
            found: 2,
            supported: 1,
            ..
        }))
    ));
    assert!(matches!(
        PackYaml::load(&newer),
        Err(CoreError::Guard(GuardError::NewerFormat { .. }))
    ));
    assert_eq!(
        fs::read_to_string(&newer).unwrap(),
        "assetarium: 2\npack: p1\n"
    );
    assert!(!bak_path(&newer).exists());

    let broken = write(d.path(), "broken.yaml", "pack: [unclosed\n  - : :\n");
    assert!(matches!(
        PackYaml::load(&broken),
        Err(CoreError::Yaml { .. })
    ));
    assert!(matches!(
        update_yaml_value(&broken, |_| {}),
        Err(CoreError::Yaml { .. })
    ));
    let list = write(d.path(), "list.yaml", "- a\n- b\n");
    assert!(matches!(PackYaml::load(&list), Err(CoreError::Yaml { .. })));
    let nopack = write(d.path(), "nopack.yaml", "assetarium: 1\ntitle: x\n");
    assert!(matches!(
        PackYaml::load(&nopack),
        Err(CoreError::Yaml { .. })
    ));
    let nob3 = write(
        d.path(),
        "nob3.yaml",
        "assetarium: 1\npack: p1\nhashes: [sha256]\n",
    );
    assert!(matches!(PackYaml::load(&nob3), Err(CoreError::Yaml { .. })));
    let missing = d.path().join("missing.yaml");
    assert!(matches!(
        update_yaml_value(&missing, |_| {}),
        Err(CoreError::Io(_))
    ));
}

#[derive(Serialize, Deserialize, Default)]
struct Tags {
    assetarium: u32,
    #[serde(default)]
    assets: std::collections::BTreeMap<String, Value>,
    #[serde(flatten)]
    extra: std::collections::BTreeMap<String, Value>,
}

#[test]
fn tags_style_file_round_trips_dates_floats_and_nested_keys() {
    let d = tempfile::tempdir().unwrap();
    let f = write(
        d.path(),
        "tags.yaml",
        "assetarium: 1\nassets:\n  ast_7k3f9q2m:\n    kind: model\n    facets: { theme: dungeon, colour: blue }\n    reviewed: 2026-11-20\n    grid: 4.0\n    note: \"pattern A variant\"\nunknown: true\n",
    );
    update_yaml::<Tags>(&f, |t| {
        t.assets
            .insert("ast_aaaaaaaa".into(), serde_json::json!({"kind": "image"}));
    })
    .unwrap();
    let t: Tags = asset_core::yamlio::load_yaml(&f).unwrap();
    let a = &t.assets["ast_7k3f9q2m"];
    assert_eq!(a["facets"]["colour"], "blue");
    assert_eq!(a["reviewed"], "2026-11-20");
    assert_eq!(a["grid"], 4.0);
    assert_eq!(t.extra["unknown"], true);
    assert_eq!(t.assets["ast_aaaaaaaa"]["kind"], "image");
    // Rendering is deterministic: same logical content, same bytes.
    let bytes = fs::read(&f).unwrap();
    update_yaml::<Tags>(&f, |t| {
        t.assets.remove("ast_aaaaaaaa");
        t.assets
            .insert("ast_aaaaaaaa".into(), serde_json::json!({"kind": "image"}));
    })
    .unwrap();
    assert_eq!(fs::read(&f).unwrap(), bytes);
}

#[test]
fn update_or_default_creates_and_value_editor_keeps_everything() {
    let d = tempfile::tempdir().unwrap();
    let f = d.path().join("kits.yaml");
    let ch = update_yaml_or_default::<Tags>(&f, |t| {
        t.assetarium = 1;
    })
    .unwrap();
    assert!(ch.written && !ch.backed_up);
    let g = write(d.path(), "raw.yaml", "assetarium: 1\nz: 1\na: { b: 2 }\n");
    update_yaml_value(&g, |v| {
        v["a"]["c"] = serde_json::json!(3);
    })
    .unwrap();
    let v: Value = asset_core::yamlio::load_yaml(&g).unwrap();
    assert_eq!(
        (v["z"].as_i64(), v["a"]["b"].as_i64(), v["a"]["c"].as_i64()),
        (Some(1), Some(2), Some(3))
    );
}

#[test]
fn concurrent_edit_between_read_and_rename_is_refused() {
    // The closure runs between our read and our rename, standing in for another writer.
    let d = tempfile::tempdir().unwrap();
    let f = write(d.path(), "pack.yaml", "assetarium: 1\npack: p1\n");
    let f2 = f.clone();
    let r = update_yaml::<PackYaml>(&f, move |p| {
        p.title = Some("mine".into());
        fs::write(&f2, "assetarium: 1\npack: p1\ntitle: theirs\n").unwrap();
    });
    assert!(matches!(
        r,
        Err(CoreError::Guard(GuardError::FileChanged(_)))
    ));
    assert!(fs::read_to_string(&f).unwrap().contains("theirs"));
    let leftovers: Vec<_> = fs::read_dir(d.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".tmp"))
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");
}

#[test]
fn oversized_yaml_is_refused_before_parsing() {
    let d = tempfile::tempdir().unwrap();
    let f = d.path().join("big.yaml");
    let big = vec![b'#'; (asset_core::yamlio::MAX_FILE_BYTES + 1) as usize];
    fs::write(&f, big).unwrap();
    assert!(matches!(
        update_yaml_value(&f, |_| {}),
        Err(CoreError::Limit(_))
    ));
}

// ---- TOML

#[derive(Deserialize)]
struct Config {
    assetarium: u32,
    catalog: String,
}

#[test]
fn toml_keeps_comments_adds_version_and_refuses_newer() {
    let d = tempfile::tempdir().unwrap();
    let f = d.path().join("config.toml");
    // Missing file: created with the version.
    let ch = update_toml(&f, |doc| {
        doc["catalog"] = toml_edit::value(r"C:\Projects\assetarium-catalog");
    })
    .unwrap();
    assert!(ch.written);
    let c: Config = load_toml(&f).unwrap();
    assert_eq!(
        (c.assetarium, c.catalog.as_str()),
        (1, r"C:\Projects\assetarium-catalog")
    );
    assert!(fs::read_to_string(&f)
        .unwrap()
        .starts_with("assetarium = 1\n"));

    fs::write(
        &f,
        "# my machine\nassetarium = 1\ncatalog = 'D:\\cat'   # moved\n\n[extra]\nx = 1 # keep\n",
    )
    .unwrap();
    update_toml(&f, |doc| {
        toml_set(doc.as_table_mut(), "catalog", "E:\\cat".into())
    })
    .unwrap();
    let text = fs::read_to_string(&f).unwrap();
    assert!(
        text.contains("# my machine") && text.contains("x = 1 # keep") && text.contains("# moved"),
        "{text}"
    );
    assert!(text.contains("E:\\\\cat") || text.contains("E:\\cat"));
    // No-op edit writes nothing.
    assert!(!update_toml(&f, |_| {}).unwrap().written);
    // Legacy file without the version gets it, comments intact.
    fs::write(&f, "# old\ncatalog = 'x'\n").unwrap();
    update_toml(&f, |_| {}).unwrap();
    let text = fs::read_to_string(&f).unwrap();
    assert!(
        text.starts_with("assetarium = 1\n") && text.contains("# old"),
        "{text}"
    );

    fs::write(&f, "assetarium = 2\ncatalog = 'x'\n").unwrap();
    assert!(matches!(
        update_toml(&f, |_| {}),
        Err(CoreError::Guard(GuardError::NewerFormat { found: 2, .. }))
    ));
    assert!(matches!(
        load_toml::<Config>(&f),
        Err(CoreError::Guard(GuardError::NewerFormat { .. }))
    ));
    fs::write(&f, "assetarium = [").unwrap();
    assert!(matches!(
        update_toml(&f, |_| {}),
        Err(CoreError::Toml { .. })
    ));
}
