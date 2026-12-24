//! Single-instance guard: an exclusive file lock in the user
//! config directory prevents two tray copies from fighting over the same
//! server.
//!
//! The lock is released automatically when the process dies (`flock` on
//! Unix, `LockFileEx` on Windows — both via [`fs2`]), so a crash never
//! leaves a stale lock that would block the next start. A second instance
//! that fails to acquire the lock exits with a clear message.
//!
//! `fs2` is chosen over a Windows named mutex to avoid raw Win32 FFI / the
//! `windows` crate (Q3); the single-instance behavior is identical on both
//! platforms (Q4's intent).

use std::fs::{File, OpenOptions};
use std::path::PathBuf;

use fs2::FileExt;

/// Acquire the single-instance lock at `path`.
///
/// Returns the lock file — **the caller must keep it alive for the whole
/// process lifetime**; dropping it releases the lock. Returns `Err` with a
/// user-facing message if another instance already holds the lock.
///
/// # Errors
///
/// - the lock file (or its directory) cannot be created/opened, or
/// - another process holds the exclusive lock.
pub fn acquire(path: &std::path::Path) -> Result<File, String> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
        && let Err(err) = std::fs::create_dir_all(parent)
    {
        return Err(format!(
            "cannot create config directory {}: {err}",
            parent.display()
        ));
    }
    let file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(path)
        .map_err(|err| format!("cannot open lock file {}: {err}", path.display()))?;
    file.try_lock_exclusive().map_err(|_| {
        format!(
            "another llama-tray instance is already running \
             (lock file: {})",
            path.display()
        )
    })?;
    Ok(file)
}

/// The lock file path in the user config directory:
/// `<config_dir>/llama-tray/llama-tray.lock`, next to `llama-tray.ini`.
///
/// `None` only when the platform exposes no config directory (then no
/// guard is installed — the app still runs, just without the guard).
#[must_use]
pub fn lock_path() -> Option<PathBuf> {
    dirs::config_dir().map(|dir| dir.join("llama-tray").join("llama-tray.lock"))
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::missing_docs_in_private_items
)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;

    #[test]
    fn lock_is_acquirable_and_released_on_drop() {
        let dir = TempDir::new("lock");
        let path = dir.path().join("llama-tray.lock");
        {
            let file = acquire(&path).expect("first acquire");
            // The lock file exists while held.
            assert!(path.exists());
            // Dropping the file releases the lock (scope end).
            drop(file);
        }
        // Re-acquiring after drop succeeds.
        let again = acquire(&path).expect("re-acquire after drop");
        drop(again);
    }

    #[test]
    fn second_lock_in_same_process_is_denied() {
        // flock treats two open file descriptions independently, so a
        // second exclusive lock from the same process is denied — this
        // mirrors the two-instance case.
        let dir = TempDir::new("lock2");
        let path = dir.path().join("llama-tray.lock");
        let _held = acquire(&path).expect("first acquire");
        let second = acquire(&path);
        assert!(second.is_err(), "second instance must be denied");
        let msg = second.unwrap_err();
        assert!(msg.contains("already running"), "got: {msg}");
    }

    #[test]
    fn lock_path_lives_under_config_dir() {
        if let Some(path) = lock_path() {
            assert!(path.ends_with("llama-tray/llama-tray.lock"));
        }
        // None is also acceptable (no config dir on the platform).
    }
}
