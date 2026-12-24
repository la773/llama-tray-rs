//! "Open logs": live-tail the server log in a terminal window.
//!
//! Each terminal emulator has its own syntax for running a command, so the
//! candidate list is built per terminal (parity with Python
//! `_tail_in_linux` / `_tail_in_windows`). The first candidate that spawns
//! wins; if none spawn, an error message is returned for the caller to
//! surface(never silent).
//!
//! Deviations from the Python original (minimal deps):
//! - No `which` pre-check: a `NotFound` from `spawn()` is equivalent to
//!   `shutil.which` returning `None`, so we just try each candidate and
//!   move on any spawn error.
//! - No `LD_LIBRARY_PATH` scrubbing: that was a PyInstaller-frozen-app
//!   workaround (the bundle's `libstdc++` shadowing the system's). A
//!   `cargo-dist` binary does not set it, so the inherited environment is
//!   correct as-is.

use std::path::Path;
use std::process::Command;

/// Tail `log` in the first available terminal emulator.
///
/// Returns `Ok(())` once a terminal has been spawned (detached).
///
/// # Errors
///
/// Returns an `Err` message when the log file does not exist, or when no
/// terminal emulator could be spawned (parity with Python `open_logs`).
pub fn open_logs(log: &Path) -> Result<(), String> {
    if !log.exists() {
        return Err(format!("Log file not found: {}", log.display()));
    }
    // Compile-time dispatch: only the current platform's tail exists, so
    // the other branch must be `#[cfg]`-gated out (not `cfg!`, which
    // would still type-check the missing function).
    #[cfg(windows)]
    {
        tail_windows(log)
    }
    #[cfg(not(windows))]
    {
        tail_linux(log)
    }
}

/// Windows: Windows Terminal (`wt`), falling back to PowerShell.
#[cfg(windows)]
fn tail_windows(log: &Path) -> Result<(), String> {
    let cmd = format!("Get-Content -Path '{}' -Wait -Tail 50", log.display());
    let candidates: &[&[&str]] = &[
        &["wt", "powershell", "-NoExit", "-Command", cmd.as_str()],
        &["powershell", "-NoExit", "-Command", cmd.as_str()],
    ];
    for argv in candidates {
        if spawn(argv).is_ok() {
            return Ok(());
        }
    }
    Err("No terminal found (need Windows Terminal or PowerShell)".to_owned())
}

/// Linux/Unix: the first terminal emulator that spawns.
#[cfg(not(windows))]
fn tail_linux(log: &Path) -> Result<(), String> {
    let path = log.display().to_string();
    // `tail -n 50 -f <log>`, spelled per emulator's argument syntax.
    let tail = ["tail", "-n", "50", "-f", path.as_str()];
    let joined = format!("tail -n 50 -f {path}");
    let candidates: Vec<Vec<&str>> = vec![
        vec!["konsole", "-e", tail[0], tail[1], tail[2], tail[3], tail[4]],
        vec![
            "gnome-terminal",
            "--",
            tail[0],
            tail[1],
            tail[2],
            tail[3],
            tail[4],
        ],
        vec!["xfce4-terminal", "-e", joined.as_str()],
        vec!["kitty", tail[0], tail[1], tail[2], tail[3], tail[4]],
        vec![
            "alacritty",
            "-e",
            tail[0],
            tail[1],
            tail[2],
            tail[3],
            tail[4],
        ],
        vec!["xterm", "-e", tail[0], tail[1], tail[2], tail[3], tail[4]],
        // Debian/Ubuntu wrapper; only works for xterm-like emulators.
        vec!["x-terminal-emulator", "-e", joined.as_str()],
    ];
    for argv in &candidates {
        if spawn(argv).is_ok() {
            return Ok(());
        }
    }
    Err(
        "No terminal emulator found (tried konsole, gnome-terminal, \
         xfce4-terminal, kitty, alacritty, xterm)"
            .to_owned(),
    )
}

/// Spawn a detached process; the child outlives this call (parity with
/// Python's `Popen` without `wait`). Any spawn error (including
/// `NotFound`) is returned so the caller can try the next candidate.
fn spawn(argv: &[&str]) -> Result<(), std::io::Error> {
    let (program, rest) = argv
        .split_first()
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "empty argv"))?;
    Command::new(program).args(rest).spawn().map(|child| {
        // Detach: dropping the handle does not kill the child.
        drop(child);
    })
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
    fn missing_log_file_is_reported() {
        let dir = TempDir::new("logs");
        let missing = dir.path().join("nope.log");
        let err = open_logs(&missing).unwrap_err();
        assert!(err.contains("Log file not found"), "got: {err}");
    }

    #[test]
    fn existing_log_file_does_not_error_on_missing_log() {
        // An existing file must pass the existence check; whether a
        // terminal is available is environment-dependent, so we only
        // assert the existence gate did not fire.
        let dir = TempDir::new("logs2");
        let log = dir.write("server.log", "line\n");
        let result = open_logs(&log);
        // Either it spawned a terminal (Ok) or no terminal exists (Err
        // mentioning "terminal"), but never "Log file not found".
        if let Err(err) = result {
            assert!(!err.contains("Log file not found"), "got: {err}");
        }
    }
}
