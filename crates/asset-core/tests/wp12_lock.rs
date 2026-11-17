//! WP-12 acceptance: catalog lock, atomic write, compare-then-rename.

use std::fs;
use std::time::{Duration, Instant};

use asset_core::error::{CoreError, GuardError};
use asset_core::lock::{atomic_write, compare_then_rename, hash_file, CatalogLock};
use asset_core::types::BlobHash;

fn names(dir: &std::path::Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

#[test]
fn second_acquire_times_out_with_locked_then_succeeds_after_release() {
    let d = tempfile::tempdir().unwrap();
    let first = CatalogLock::acquire(d.path(), Duration::from_millis(100)).unwrap();
    let t = Instant::now();
    match CatalogLock::acquire(d.path(), Duration::from_millis(200)) {
        Err(CoreError::Guard(GuardError::Locked)) => {}
        other => panic!("{other:?}"),
    }
    assert!(t.elapsed() >= Duration::from_millis(200));
    drop(first);
    CatalogLock::acquire(d.path(), Duration::from_millis(100)).unwrap();
}

#[test]
fn waiter_gets_the_lock_when_holder_releases_within_the_wait() {
    let d = tempfile::tempdir().unwrap();
    let first = CatalogLock::acquire(d.path(), Duration::from_millis(100)).unwrap();
    let h = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(150));
        drop(first);
    });
    CatalogLock::acquire(d.path(), Duration::from_secs(5)).unwrap();
    h.join().unwrap();
}

#[test]
fn atomic_write_replaces_and_leaves_no_temp_files() {
    let d = tempfile::tempdir().unwrap();
    let f = d.path().join("x.yaml");
    atomic_write(&f, b"one").unwrap();
    atomic_write(&f, b"two").unwrap();
    assert_eq!(fs::read(&f).unwrap(), b"two");
    assert_eq!(names(d.path()), ["x.yaml"]);
}

#[test]
fn atomic_write_failure_cleans_up_its_temp_file() {
    let d = tempfile::tempdir().unwrap();
    let target = d.path().join("dir");
    fs::create_dir(&target).unwrap(); // renaming a file over a directory fails
    assert!(atomic_write(&target, b"x").is_err());
    assert_eq!(names(d.path()), ["dir"]);
}

#[test]
fn compare_then_rename_refuses_when_the_file_changed() {
    let d = tempfile::tempdir().unwrap();
    let f = d.path().join("tags.yaml");
    // None = must not exist.
    compare_then_rename(&f, None, b"v1").unwrap();
    assert!(matches!(
        compare_then_rename(&f, None, b"again"),
        Err(CoreError::Guard(GuardError::FileChanged(_)))
    ));
    let seen = hash_file(&f).unwrap();
    assert_eq!(seen, Some(BlobHash::of(b"v1")));
    // Someone else edits it between our read and our write.
    fs::write(&f, b"edited by hand").unwrap();
    match compare_then_rename(&f, seen, b"v2") {
        Err(CoreError::Guard(GuardError::FileChanged(p))) => assert!(p.ends_with("tags.yaml")),
        other => panic!("{other:?}"),
    }
    assert_eq!(fs::read(&f).unwrap(), b"edited by hand");
    assert_eq!(names(d.path()), ["tags.yaml"]); // temp removed
                                                // Unchanged file: allowed.
    compare_then_rename(&f, Some(BlobHash::of(b"edited by hand")), b"v3").unwrap();
    assert_eq!(fs::read(&f).unwrap(), b"v3");
    // File deleted under us while we expected content.
    fs::remove_file(&f).unwrap();
    assert!(matches!(
        compare_then_rename(&f, Some(BlobHash::of(b"v3")), b"v4"),
        Err(CoreError::Guard(GuardError::FileChanged(_)))
    ));
}
