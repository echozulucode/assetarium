//! Check every resolved version, including Linux dependencies absent from Windows builds.
use semver::Version;
use serde::Deserialize;

#[derive(Deserialize)]
struct Lock {
    package: Vec<Package>,
}

#[derive(Deserialize)]
struct Package {
    name: String,
    version: String,
}

fn check_lock(path: &str, text: &str) {
    let lock: Lock = toml::from_str(text).unwrap();
    assert!(lock.package.iter().any(|p| p.name == "tauri"), "{path}");
    for package in lock.package {
        let floor = match package.name.as_str() {
            "glib" => Version::new(0, 20, 0),   // RUSTSEC-2024-0429
            "cookie" => Version::new(0, 18, 3), // RUSTSEC-2026-0594
            _ => continue,
        };
        let version = Version::parse(&package.version).unwrap();
        assert!(
            version >= floor,
            "{path} resolves {} {version}, expected at least {floor}",
            package.name
        );
    }
}

#[test]
fn desktop_dependency_floors() {
    check_lock("desktop", include_str!("../../Cargo.lock"));
}

#[test]
fn viewer_dependency_floors() {
    check_lock(
        "viewer",
        include_str!("../../spikes/s3-viewer/tauri-shell/Cargo.lock"),
    );
}
