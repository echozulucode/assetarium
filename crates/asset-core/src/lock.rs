//! Catalog lock (`<catalog>/.assetarium.lock`) and atomic writes. Owner: WP-12. Contract: implementation-plan §4.0.
//!
//! Callers take the [`CatalogLock`] before their first guard check and hold it until their last
//! rename (I9). The functions here do not take the lock themselves.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use crate::error::{CoreError, GuardError};
use crate::types::BlobHash;

/// File name of the lock inside the catalog folder.
pub const LOCK_FILE: &str = ".assetarium.lock";
/// How long a second writer waits before failing with `GuardError::Locked` (§4.0).
pub const DEFAULT_WAIT: Duration = Duration::from_secs(10);
/// Windows rename retries (§4.0): 10 retries after the first attempt, 50 ms apart.
pub const RENAME_RETRIES: u32 = 10;
pub const RENAME_RETRY_DELAY: Duration = Duration::from_millis(50);

const POLL: Duration = Duration::from_millis(20);

/// Exclusive advisory lock on the catalog. Released on drop.
#[derive(Debug)]
pub struct CatalogLock {
    file: File,
}

impl CatalogLock {
    /// Take the exclusive lock, polling until `wait` has passed, then `GuardError::Locked`.
    pub fn acquire(catalog: &Path, wait: Duration) -> Result<CatalogLock, CoreError> {
        let path = catalog.join(LOCK_FILE);
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&path)?;
        let deadline = Instant::now() + wait;
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(CatalogLock { file }),
                Err(TryLockError::WouldBlock) => {
                    if Instant::now() >= deadline {
                        return Err(GuardError::Locked.into());
                    }
                    thread::sleep(POLL);
                }
                Err(TryLockError::Error(e)) => return Err(e.into()),
            }
        }
    }

    /// `acquire` with the default 10 s wait.
    /// Waits `DEFAULT_WAIT`, or `ASSETARIUM_LOCK_WAIT_MS` milliseconds when that variable is set
    /// (contract §19.16; every catalog-lock user honours it).
    pub fn acquire_default(catalog: &Path) -> Result<CatalogLock, CoreError> {
        let wait = std::env::var("ASSETARIUM_LOCK_WAIT_MS")
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
            .map(std::time::Duration::from_millis)
            .unwrap_or(DEFAULT_WAIT);
        Self::acquire(catalog, wait)
    }
}

impl Drop for CatalogLock {
    fn drop(&mut self) {
        let _ = self.file.unlock();
    }
}

/// True for the errors a Windows rename reports while an editor or scanner holds the target open:
/// access denied (5), sharing violation (32), lock violation (33), or `PermissionDenied`.
pub fn is_sharing_error(e: &io::Error) -> bool {
    matches!(e.raw_os_error(), Some(5 | 32 | 33)) || e.kind() == io::ErrorKind::PermissionDenied
}

/// Rename with retry. `rename` and `sleep` are injected so the loop is unit-testable on any OS.
/// Makes one attempt plus up to `retries` more, only while `retryable(error)` holds.
pub fn rename_with_retry(
    from: &Path,
    to: &Path,
    retries: u32,
    delay: Duration,
    rename: &mut dyn FnMut(&Path, &Path) -> io::Result<()>,
    retryable: &dyn Fn(&io::Error) -> bool,
    sleep: &mut dyn FnMut(Duration),
) -> io::Result<()> {
    let mut attempt = 0;
    loop {
        match rename(from, to) {
            Ok(()) => return Ok(()),
            Err(e) if attempt < retries && retryable(&e) => {
                attempt += 1;
                sleep(delay);
            }
            Err(e) => return Err(e),
        }
    }
}

/// The real rename: retried on Windows only; a plain rename elsewhere.
fn rename_platform(from: &Path, to: &Path) -> io::Result<()> {
    #[cfg(windows)]
    {
        rename_with_retry(
            from,
            to,
            RENAME_RETRIES,
            RENAME_RETRY_DELAY,
            &mut |a, b| fs::rename(a, b),
            &is_sharing_error,
            &mut thread::sleep,
        )
    }
    #[cfg(not(windows))]
    {
        fs::rename(from, to)
    }
}

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Create a uniquely named `.<name>.<pid>.<n>.tmp` beside `path` (covered by the catalog `.gitignore`).
fn create_temp(path: &Path) -> io::Result<(File, PathBuf)> {
    let dir = path.parent().filter(|p| !p.as_os_str().is_empty());
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "path has no file name"))?
        .to_string_lossy();
    for _ in 0..100 {
        let n = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let tmp_name = format!(".{name}.{}.{n}.tmp", std::process::id());
        let tmp = match dir {
            Some(d) => d.join(tmp_name),
            None => PathBuf::from(tmp_name),
        };
        match OpenOptions::new().write(true).create_new(true).open(&tmp) {
            Ok(f) => return Ok((f, tmp)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "no free temp file name",
    ))
}

fn sync_dir(path: &Path) {
    #[cfg(unix)]
    if let Some(dir) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        if let Ok(d) = File::open(dir) {
            let _ = d.sync_all();
        }
    }
    #[cfg(not(unix))]
    let _ = path;
}

/// Write temp, fsync, run `check` (under the caller's lock, just before the rename), rename.
fn write_checked(
    path: &Path,
    bytes: &[u8],
    check: &dyn Fn() -> Result<(), CoreError>,
) -> Result<(), CoreError> {
    let (mut file, tmp) = create_temp(path)?;
    let result = (|| -> Result<(), CoreError> {
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        check()?;
        rename_platform(&tmp, path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    } else {
        sync_dir(path);
    }
    result
}

/// Unique temp file in the target folder, fsync, rename. The temp file is removed on failure.
pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), CoreError> {
    write_checked(path, bytes, &|| Ok(()))
}

/// BLAKE3 of a file, or `None` if it does not exist.
pub fn hash_file(path: &Path) -> Result<Option<BlobHash>, CoreError> {
    match File::open(path) {
        Ok(mut f) => {
            let mut h = blake3::Hasher::new();
            io::copy(&mut f, &mut h)?;
            Ok(Some(BlobHash::from_hasher(h)))
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// Write `bytes` unless the file's current BLAKE3 differs from `expected` (`None` = the file must
/// not exist), checked after the temp file is durable and just before the rename. The caller holds
/// the catalog lock.
pub fn compare_then_rename(
    path: &Path,
    expected: Option<BlobHash>,
    bytes: &[u8],
) -> Result<(), CoreError> {
    write_checked(path, bytes, &|| {
        if hash_file(path)? == expected {
            Ok(())
        } else {
            Err(GuardError::FileChanged(path.display().to_string()).into())
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn denied() -> io::Error {
        io::Error::from_raw_os_error(32)
    }

    #[test]
    fn retries_then_succeeds() {
        let calls = Cell::new(0u32);
        let slept = Cell::new(0u32);
        let r = rename_with_retry(
            Path::new("a"),
            Path::new("b"),
            10,
            Duration::from_millis(50),
            &mut |_, _| {
                calls.set(calls.get() + 1);
                if calls.get() <= 3 {
                    Err(denied())
                } else {
                    Ok(())
                }
            },
            &is_sharing_error,
            &mut |d| {
                assert_eq!(d, Duration::from_millis(50));
                slept.set(slept.get() + 1);
            },
        );
        assert!(r.is_ok());
        assert_eq!((calls.get(), slept.get()), (4, 3));
    }

    #[test]
    fn gives_up_after_ten_retries() {
        let calls = Cell::new(0u32);
        let r = rename_with_retry(
            Path::new("a"),
            Path::new("b"),
            RENAME_RETRIES,
            RENAME_RETRY_DELAY,
            &mut |_, _| {
                calls.set(calls.get() + 1);
                Err(denied())
            },
            &is_sharing_error,
            &mut |_| {},
        );
        assert!(r.is_err());
        assert_eq!(calls.get(), 11); // first attempt plus 10 retries
    }

    #[test]
    fn other_errors_are_not_retried() {
        let calls = Cell::new(0u32);
        let r = rename_with_retry(
            Path::new("a"),
            Path::new("b"),
            10,
            Duration::ZERO,
            &mut |_, _| {
                calls.set(calls.get() + 1);
                Err(io::Error::from(io::ErrorKind::NotFound))
            },
            &is_sharing_error,
            &mut |_| {},
        );
        assert_eq!(r.unwrap_err().kind(), io::ErrorKind::NotFound);
        assert_eq!(calls.get(), 1);
    }

    #[test]
    fn sharing_error_classification() {
        assert!(is_sharing_error(&io::Error::from_raw_os_error(5)));
        assert!(is_sharing_error(&io::Error::from_raw_os_error(32)));
        assert!(is_sharing_error(&io::Error::from(
            io::ErrorKind::PermissionDenied
        )));
        assert!(!is_sharing_error(&io::Error::from(io::ErrorKind::NotFound)));
    }
}
