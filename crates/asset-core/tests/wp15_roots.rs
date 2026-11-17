//! WP-15: roots.toml, `resolve`, display paths.
use asset_core::error::{CoreError, PathError};
use asset_core::paths::{display_path, resolve, set_root, strip_verbatim, Roots};
use asset_core::relpath::RelPath;
use asset_core::types::PackId;
use std::path::{Path, PathBuf};

fn pid(s: &str) -> PackId {
    s.parse().unwrap()
}
fn rel(s: &str) -> RelPath {
    RelPath::parse(s).unwrap()
}
fn base() -> (tempfile::TempDir, PathBuf) {
    let td = tempfile::tempdir().unwrap();
    let b = td.path().canonicalize().unwrap();
    (td, b)
}
fn mk_pack(b: &Path) -> PathBuf {
    let pack = b.join("pack");
    std::fs::create_dir_all(pack.join("sub")).unwrap();
    std::fs::write(pack.join("sub/a.glb"), b"A").unwrap();
    std::fs::write(b.join("secret.png"), b"S").unwrap();
    pack
}

#[test]
fn resolves_existing_and_missing() {
    let (_td, b) = base();
    let pack = mk_pack(&b);
    let roots = Roots::from_map([(pid("p1"), pack.clone())]);
    let r = resolve(&roots, &pid("p1"), &rel("sub/a.glb")).unwrap();
    assert!(r.exists);
    assert_eq!(
        r.path,
        pack.canonicalize().unwrap().join("sub").join("a.glb")
    );
    let r = resolve(&roots, &pid("p1"), &rel("sub/new/none.glb")).unwrap();
    assert!(!r.exists);
    assert!(r.path.ends_with("sub/new/none.glb") || r.path.ends_with(r"sub\new\none.glb"));
    assert!(r.path.starts_with(roots.root(&pid("p1")).unwrap()));
}

#[test]
fn unknown_pack_and_missing_root() {
    let (_td, b) = base();
    let roots = Roots::from_map([(pid("p1"), b.join("vanished"))]);
    assert!(matches!(
        resolve(&roots, &pid("zz"), &rel("a.png")),
        Err(PathError::UnknownPack(_))
    ));
    assert!(matches!(
        resolve(&roots, &pid("p1"), &rel("a.png")),
        Err(PathError::RootMissing(_))
    ));
    assert!(matches!(
        roots.root(&pid("p1")),
        Err(PathError::RootMissing(_))
    ));
}

#[cfg(unix)]
mod unix {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn symlink_file_escape() {
        let (_td, b) = base();
        let pack = mk_pack(&b);
        symlink(b.join("secret.png"), pack.join("link.png")).unwrap();
        let roots = Roots::from_map([(pid("p1"), pack)]);
        assert!(matches!(
            resolve(&roots, &pid("p1"), &rel("link.png")),
            Err(PathError::OutsideRoot)
        ));
    }

    #[test]
    fn symlink_dir_escape() {
        let (_td, b) = base();
        let pack = mk_pack(&b);
        symlink(&b, pack.join("linkdir")).unwrap();
        let roots = Roots::from_map([(pid("p1"), pack)]);
        assert!(matches!(
            resolve(&roots, &pid("p1"), &rel("linkdir/secret.png")),
            Err(PathError::OutsideRoot)
        ));
    }

    #[test]
    fn missing_file_under_escaping_symlink_dir() {
        let (_td, b) = base();
        let pack = mk_pack(&b);
        symlink(&b, pack.join("linkdir")).unwrap();
        let roots = Roots::from_map([(pid("p1"), pack)]);
        assert!(matches!(
            resolve(&roots, &pid("p1"), &rel("linkdir/nothing/new.png")),
            Err(PathError::OutsideRoot)
        ));
    }

    #[test]
    fn dangling_symlink_is_refused() {
        let (_td, b) = base();
        let pack = mk_pack(&b);
        symlink(b.join("nowhere"), pack.join("dangling.png")).unwrap();
        let roots = Roots::from_map([(pid("p1"), pack)]);
        assert!(matches!(
            resolve(&roots, &pid("p1"), &rel("dangling.png")),
            Err(PathError::OutsideRoot)
        ));
    }

    #[test]
    fn symlink_inside_root_is_fine() {
        let (_td, b) = base();
        let pack = mk_pack(&b);
        symlink(pack.join("sub"), pack.join("alias")).unwrap();
        let roots = Roots::from_map([(pid("p1"), pack)]);
        let r = resolve(&roots, &pid("p1"), &rel("alias/a.glb")).unwrap();
        assert!(r.exists);
    }
}

#[test]
fn moved_root_gives_same_relative_results() {
    let (_td, b) = base();
    let one = mk_pack(&b);
    let two = b.join("moved").join("elsewhere");
    std::fs::create_dir_all(&two).unwrap();
    std::fs::create_dir_all(two.join("sub")).unwrap();
    std::fs::copy(one.join("sub/a.glb"), two.join("sub/a.glb")).unwrap();
    let toml = b.join("roots.toml");
    set_root(&toml, &pid("p1"), &one).unwrap();
    let r1 = Roots::load(&toml).unwrap();
    set_root(&toml, &pid("p1"), &two).unwrap();
    let r2 = Roots::load(&toml).unwrap();
    for (name, exists) in [("sub/a.glb", true), ("sub/b.glb", false)] {
        let a = resolve(&r1, &pid("p1"), &rel(name)).unwrap();
        let c = resolve(&r2, &pid("p1"), &rel(name)).unwrap();
        assert_eq!(a.exists, exists);
        assert_eq!(c.exists, exists);
        let ra = RelPath::from_fs(r1.root(&pid("p1")).unwrap(), &a.path).unwrap();
        let rc = RelPath::from_fs(r2.root(&pid("p1")).unwrap(), &c.path).unwrap();
        assert_eq!(ra, rc);
    }
}

#[test]
fn load_reads_roots_and_records_missing() {
    let (_td, b) = base();
    let pack = mk_pack(&b);
    let toml = b.join("roots.toml");
    let text = format!(
        "assetarium = 1\n\n[packs.p1]\npath = '{}'\nverified = 1700000000\n\n[packs.gone]\npath = '{}'\n",
        pack.display(),
        b.join("nope").display()
    );
    std::fs::write(&toml, text).unwrap();
    let roots = Roots::load(&toml).unwrap();
    assert_eq!(
        roots.root(&pid("p1")).unwrap(),
        pack.canonicalize().unwrap()
    );
    assert!(matches!(
        roots.root(&pid("gone")),
        Err(PathError::RootMissing(_))
    ));
    assert!(matches!(
        roots.root(&pid("other")),
        Err(PathError::UnknownPack(_))
    ));
    assert!(roots.mtime().is_some());
    assert_eq!(roots.packs().count(), 2);
}

#[test]
fn missing_file_loads_empty() {
    let (_td, b) = base();
    let roots = Roots::load(&b.join("none.toml")).unwrap();
    assert!(matches!(
        roots.root(&pid("p1")),
        Err(PathError::UnknownPack(_))
    ));
}

#[test]
fn newer_version_refused() {
    let (_td, b) = base();
    let toml = b.join("roots.toml");
    std::fs::write(&toml, "assetarium = 99\n").unwrap();
    assert!(Roots::load(&toml).is_err());
}

#[test]
fn bad_pack_id_is_an_error() {
    let (_td, b) = base();
    let toml = b.join("roots.toml");
    std::fs::write(&toml, "assetarium = 1\n[packs.\"Bad Id\"]\npath = 'x'\n").unwrap();
    assert!(matches!(Roots::load(&toml), Err(CoreError::Invalid(_))));
}

#[test]
fn reload_on_mtime_change() {
    let (_td, b) = base();
    let one = mk_pack(&b);
    let toml = b.join("roots.toml");
    set_root(&toml, &pid("p1"), &one).unwrap();
    let mut roots = Roots::load(&toml).unwrap();
    assert!(!roots.is_stale());
    assert!(!roots.reload_if_changed().unwrap());
    // Ensure a distinct mtime, then add a pack.
    std::thread::sleep(std::time::Duration::from_millis(1100));
    set_root(&toml, &pid("p2"), &one).unwrap();
    assert!(roots.is_stale());
    assert!(roots.root(&pid("p2")).is_err());
    assert!(roots.reload_if_changed().unwrap());
    assert!(roots.root(&pid("p2")).is_ok());
    assert!(!roots.is_stale());
}

#[test]
fn from_map_is_never_stale() {
    let roots = Roots::from_map([]);
    assert!(!roots.is_stale());
    assert!(roots.mtime().is_none());
}

#[test]
fn set_root_keeps_comments_and_updates() {
    let (_td, b) = base();
    let toml = b.join("roots.toml");
    std::fs::write(
        &toml,
        "# machine roots\nassetarium = 1\n\n# kaykit\n[packs.p1]\npath = '/old' # was here\nverified = 5\n",
    )
    .unwrap();
    set_root(&toml, &pid("p1"), Path::new("/new/place")).unwrap();
    set_root(&toml, &pid("p2"), Path::new("/second")).unwrap();
    let s = std::fs::read_to_string(&toml).unwrap();
    assert!(s.contains("# machine roots"), "{s}");
    assert!(s.contains("# kaykit"), "{s}");
    assert!(s.contains("# was here"), "{s}");
    assert!(s.contains("verified = 5"), "{s}");
    assert!(s.contains("/new/place") && !s.contains("/old"), "{s}");
    let roots = Roots::load(&toml).unwrap();
    assert_eq!(
        roots.configured(&pid("p1")).unwrap(),
        Path::new("/new/place")
    );
    assert_eq!(roots.configured(&pid("p2")).unwrap(), Path::new("/second"));
}

#[test]
fn set_root_creates_file_with_version() {
    let (_td, b) = base();
    let toml = b.join("sub-roots.toml");
    set_root(&toml, &pid("p1"), Path::new("/x")).unwrap();
    let s = std::fs::read_to_string(&toml).unwrap();
    assert!(s.starts_with("assetarium = 1"), "{s}");
    assert!(Roots::load(&toml).is_ok());
}

#[test]
fn set_root_windows_style_path_round_trips() {
    let (_td, b) = base();
    let toml = b.join("roots.toml");
    let p = r"C:\resources\game-assets\Kay Kit";
    set_root(&toml, &pid("p1"), Path::new(p)).unwrap();
    // The string round-trips through the file; on a machine where it is not an absolute path
    // (any non-Windows one) `load` refuses it (WP-18c L5).
    #[cfg(windows)]
    {
        let roots = Roots::load(&toml).unwrap();
        assert_eq!(roots.configured(&pid("p1")).unwrap(), Path::new(p));
    }
    #[cfg(not(windows))]
    assert!(matches!(
        Roots::load(&toml),
        Err(asset_core::error::CoreError::Invalid(_))
    ));
}

#[test]
fn verbatim_display() {
    assert_eq!(strip_verbatim(r"\\?\C:\a\b"), r"C:\a\b");
    assert_eq!(strip_verbatim(r"\\?\UNC\srv\sh\a"), r"\\srv\sh\a");
    let long = format!(r"\\?\C:\{}", "x".repeat(300));
    assert_eq!(strip_verbatim(&long), long);
    #[cfg(not(windows))]
    assert_eq!(display_path(Path::new("/a/b")), "/a/b");
}

#[cfg(windows)]
mod windows {
    use super::*;

    #[test]
    fn long_path_resolves_and_displays_verbatim() {
        let (_td, b) = base();
        let pack = b.join("pack");
        let mut deep = pack.clone();
        let mut relp = Vec::new();
        for _ in 0..12 {
            deep.push("d".repeat(30));
            relp.push("d".repeat(30));
        }
        let verbatim = PathBuf::from(format!(r"\\?\{}", deep.display()));
        std::fs::create_dir_all(&verbatim).unwrap();
        std::fs::write(verbatim.join("deep.png"), b"D").unwrap();
        let roots = Roots::from_map([(pid("p1"), pack)]);
        let r = resolve(
            &roots,
            &pid("p1"),
            &rel(&format!("{}/deep.png", relp.join("/"))),
        )
        .unwrap();
        assert!(r.exists);
        assert!(r.path.to_string_lossy().len() > 260);
        assert!(display_path(&r.path).starts_with(r"\\?\"));
        let short = resolve(&roots, &pid("p1"), &rel(&format!("{}", relp[0]))).unwrap();
        assert!(!display_path(&short.path).starts_with(r"\\?\"));
    }

    #[test]
    fn junction_escape_is_outside_root() {
        let (_td, b) = base();
        let pack = mk_pack(&b);
        let status = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(pack.join("junc"))
            .arg(&b)
            .status()
            .unwrap();
        assert!(status.success());
        let roots = Roots::from_map([(pid("p1"), pack)]);
        assert!(matches!(
            resolve(&roots, &pid("p1"), &rel("junc/secret.png")),
            Err(PathError::OutsideRoot)
        ));
        assert!(matches!(
            resolve(&roots, &pid("p1"), &rel("junc/new/none.png")),
            Err(PathError::OutsideRoot)
        ));
    }
}
