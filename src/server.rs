//! Server process control.
//!
//! [`ProcessServer`] owns the child process *this app started*. An
//! externally started server is invisible here — the tray learns about it
//! via the health probe and shows it as running but unstoppable.
//!
//! Spawn / stop / uptime, plus `PR_SET_PDEATHSIG` so a crashed tray
//! cannot orphan the server; child reaping via `try_wait()`.

use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Instant;
// `Duration` is only needed by the non-Windows stop path (kill grace).
#[cfg(not(windows))]
use std::time::Duration;

use crate::error::ServerError;

/// How long to wait after `terminate()` before `kill()`.
#[cfg(not(windows))]
const KILL_GRACE: Duration = Duration::from_secs(5);

/// Windows `CREATE_NO_WINDOW`: console apps we spawn (llama-server, the
/// `taskkill` stop signal) must never pop up a console window — the tray
/// itself is a GUI-subsystem app with no console to inherit.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Owns the server child process this app started.
#[derive(Debug)]
pub struct ProcessServer {
    child: Option<Child>,
    log: PathBuf,
    started_at: Option<Instant>,
}

impl ProcessServer {
    /// A server controller that appends output to `log`.
    #[must_use]
    pub fn new(log: PathBuf) -> Self {
        Self {
            child: None,
            log,
            started_at: None,
        }
    }

    /// The log file this server appends to.
    #[must_use]
    pub fn log_path(&self) -> &Path {
        &self.log
    }

    /// Start the server with a resolved argv.
    ///
    /// `argv` must be non-empty ( [`crate::cmdline::resolve_command`]
    /// guarantees this); an empty slice is rejected, never panicked on.
    ///
    /// # Errors
    ///
    /// [`ServerError::Log`] if the log dir/file cannot be prepared,
    /// [`ServerError::Spawn`] if the process cannot be launched.
    pub fn start(&mut self, argv: &[String]) -> Result<(), ServerError> {
        let Some((program, rest)) = argv.split_first() else {
            return Err(ServerError::Spawn {
                log: self.log.clone(),
                source: std::io::Error::new(std::io::ErrorKind::InvalidInput, "empty command line"),
            });
        };

        // Create the log directory (parity: os.makedirs(dirname, exist_ok)).
        if let Some(parent) = self.log.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent).map_err(|e| ServerError::Log {
                path: self.log.clone(),
                source: e,
            })?;
        }
        let log_file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.log)
            .map_err(|e| ServerError::Log {
                path: self.log.clone(),
                source: e,
            })?;
        // stderr merges into stdout (parity: stderr=STDOUT): two append
        // handles to the same file keep both streams in the log.
        let stdout = log_file.try_clone().map_err(|e| ServerError::Log {
            path: self.log.clone(),
            source: e,
        })?;

        let mut cmd = Command::new(program);
        cmd.args(rest)
            .stdout(Stdio::from(stdout))
            .stderr(Stdio::from(log_file));
        #[cfg(windows)]
        {
            // llama-server is a console app; don't flash a window.
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        #[cfg(target_os = "linux")]
        {
            // Kill the server if the tray dies; see `set_pdeathsig`.
            use std::os::unix::process::CommandExt;
            // SAFETY: `pre_exec` is unsafe because the closure runs in the
            // forked child between fork and exec, where only
            // async-signal-safe operations are allowed. `set_pdeathsig`
            // calls only async-signal-safe syscalls (prctl, getppid),
            // never panics, and returns `Err` on failure — the documented
            // contract for `pre_exec` closures.
            #[allow(unsafe_code)] // the one reviewed unsafe exception
            unsafe {
                cmd.pre_exec(set_pdeathsig);
            }
        }

        let child = cmd.spawn().map_err(|e| ServerError::Spawn {
            log: self.log.clone(),
            source: e,
        })?;
        self.child = Some(child);
        self.started_at = Some(Instant::now());
        Ok(())
    }

    /// Stop the server we started. No-op if none is running.
    ///
    /// Both the kill signal (Windows: `taskkill /T /F` on the whole tree;
    /// elsewhere `SIGTERM`, escalating to `SIGKILL` after [`KILL_GRACE`])
    /// and the reap — waiting for the process to fully exit — run on a
    /// background thread, and this call only takes the child handle and
    /// spawns it. A forced kill of a GPU-heavy server is slow in more ways
    /// than one: tearing down tens of GB of VRAM delays the process exit,
    /// and `taskkill` itself can take seconds to run and unwind the tree.
    /// Waiting on any of that from the tray thread would freeze the icon
    /// for the whole teardown; instead the poll thread detects the stop via
    /// `/health` and flips the icon while the reaper works. Returns the
    /// reaper's join handle so a caller that must observe full termination
    /// (e.g. quit) can wait for it; `None` when there was nothing to stop
    /// or the reaper thread could not be spawned (the kill is then never
    /// signalled, so check the handle in that case).
    pub fn stop(&mut self) -> Option<std::thread::JoinHandle<()>> {
        let mut child = self.child.take()?;
        self.started_at = None;
        // Already exited? Nothing to signal (parity: proc.poll() check).
        if let Ok(Some(_)) = child.try_wait() {
            return None;
        }
        // Signal *and* reap on a background thread. `taskkill /T /F` can
        // itself take seconds (tree unwind + waiting for the killed process
        // to finish tearing down its memory), and blocking the tray thread
        // on it froze the icon for that whole time; the reaper now owns the
        // entire teardown. The handle is returned for callers that need to
        // await full termination.
        std::thread::Builder::new()
            .name("llama-tray-kill".to_string())
            .spawn(move || {
                #[cfg(windows)]
                {
                    let pid = child.id();
                    let mut cmd = Command::new("taskkill");
                    cmd.args(["/PID", &pid.to_string(), "/T", "/F"]);
                    // GUI-subsystem app spawning a console app: suppress the
                    // console window taskkill would otherwise flash.
                    use std::os::windows::process::CommandExt;
                    cmd.creation_flags(CREATE_NO_WINDOW);
                    let _ = cmd.status();
                }
                #[cfg(not(windows))]
                {
                    // SIGTERM via the kill utility: std's Child has no
                    // terminate() (parity with Python's graceful
                    // proc.terminate()).
                    let pid = child.id();
                    let _ = Command::new("kill")
                        .args(["-TERM", &pid.to_string()])
                        .status();
                    let deadline = Instant::now() + KILL_GRACE;
                    loop {
                        match child.try_wait() {
                            Ok(Some(_)) => break,
                            Ok(None) if Instant::now() < deadline => {
                                std::thread::sleep(Duration::from_millis(50));
                            }
                            _ => {
                                let _ = child.kill();
                                let _ = child.wait();
                                break;
                            }
                        }
                    }
                }
                #[cfg(windows)]
                {
                    // taskkill has terminated the tree; reap the child it
                    // killed (fast — the teardown happened while taskkill
                    // ran, off this thread's critical path).
                    let _ = child.wait();
                }
            })
            .ok()
    }

    /// Whether a server we started is still alive.
    ///
    /// Forgets a server that exited on its own (parity: Python
    /// `uptime_s` poll-and-forget), so a self-exited server stops
    /// reporting as running.
    pub fn is_running(&mut self) -> bool {
        let mut running = false;
        let mut forget = false;
        if let Some(child) = self.child.as_mut() {
            match child.try_wait() {
                Ok(Some(_)) | Err(_) => forget = true,
                Ok(None) => running = true,
            }
        }
        if forget {
            self.child = None;
            self.started_at = None;
        }
        running
    }

    /// Whole seconds since start, or `None` if not running.
    #[must_use]
    pub fn uptime_s(&mut self) -> Option<u64> {
        if self.is_running() {
            self.started_at.map(|t| t.elapsed().as_secs())
        } else {
            None
        }
    }

    /// OS process id of the server this app started, or `None` if none is
    /// running. The headless CLI records it in a PID file for `stop`.
    #[must_use]
    pub fn pid(&self) -> Option<u32> {
        self.child.as_ref().map(std::process::Child::id)
    }
}

/// Set `PR_SET_PDEATHSIG` in the forked child so the kernel sends the
/// server a `SIGTERM` if the tray dies — prevents orphaned servers
/// when the tray crashes (the Python original orphans them).
///
/// Reviewed `unsafe` exception: `prctl`/`getppid` are FFI with no
/// safe wrapper in the dependency set. Both are async-signal-safe syscall
/// wrappers, and this closure runs only in the child between `fork` and
/// `exec` — the `pre_exec` contract.
///
/// Race mitigation: if the parent dies between `fork` and `prctl`,
/// the child is reparented to init and would never receive the death
/// signal. The `getppid() == 1` check after `prctl` detects that and the
/// child exits instead of running on as an orphan.
#[cfg(target_os = "linux")]
#[allow(unsafe_code)] // reviewed unsafe exception: PR_SET_PDEATHSIG FFI
fn set_pdeathsig() -> std::io::Result<()> {
    // SAFETY: child between fork and exec; prctl/getppid are
    // async-signal-safe.
    let rc = unsafe {
        libc::prctl(
            libc::PR_SET_PDEATHSIG,
            libc::SIGTERM as libc::c_ulong,
            0,
            0,
            0,
        )
    };
    if rc != 0 {
        return Err(std::io::Error::last_os_error());
    }
    if unsafe { libc::getppid() } == 1 {
        return Err(std::io::Error::other(
            "parent exited before PR_SET_PDEATHSIG was set",
        ));
    }
    Ok(())
}

/// Write the server PID to `path` (for headless `stop`).
///
/// # Errors
///
/// Propagates I/O errors from creating or writing the file.
pub fn write_pid_file(path: &Path, pid: u32) -> std::io::Result<()> {
    let mut file = std::fs::File::create(path)?;
    writeln!(file, "{pid}")
}

/// Read the server PID from `path`, if present and valid.
#[must_use]
pub fn read_pid_file(path: &Path) -> Option<u32> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| s.trim().parse().ok())
}

/// Terminate a process by PID, best-effort (used by the headless `stop`
/// command).
///
/// Windows uses `taskkill /F`; elsewhere `kill -TERM`. Returns `Ok(true)`
/// when the signal reached a live process, `Ok(false)` when no such process
/// exists (stale PID file). A stale PID file (process gone, PID reused) is
/// an inherent PID-file caveat.
///
/// # Errors
///
/// Returns `Err` only when the signaling utility (`kill`/`taskkill`) cannot
/// be run at all.
pub fn kill_pid(pid: u32) -> std::io::Result<bool> {
    #[cfg(windows)]
    let status = Command::new("taskkill")
        .args(["/PID", &pid.to_string(), "/F"])
        .status()?;
    #[cfg(not(windows))]
    let status = Command::new("kill")
        .args(["-TERM", &pid.to_string()])
        .status()?;
    Ok(status.success())
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::missing_docs_in_private_items,
    clippy::indexing_slicing
)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;

    // Spawns `sleep` and exercises the SIGTERM stop path — Unix-only.
    #[cfg(unix)]
    #[test]
    fn start_then_stop_a_process() {
        let dir = TempDir::new("server");
        let log = dir.path().join("out.log");
        let mut srv = ProcessServer::new(log);
        assert!(!srv.is_running());
        let argv = vec!["sleep".to_string(), "30".to_string()];
        srv.start(&argv).unwrap();
        assert!(srv.is_running());
        assert!(srv.uptime_s().is_some());
        srv.stop();
        assert!(!srv.is_running());
        assert!(srv.uptime_s().is_none());
    }

    // Spawns `echo` (a Unix utility) to verify log capture — Unix-only.
    #[cfg(unix)]
    #[test]
    fn log_file_receives_child_output() {
        let dir = TempDir::new("serverlog");
        let log = dir.path().join("nested").join("out.log");
        let mut srv = ProcessServer::new(log.clone());
        let argv = vec!["echo".to_string(), "hello-from-server".to_string()];
        srv.start(&argv).unwrap();
        // echo exits immediately; give it a moment, then refresh.
        std::thread::sleep(Duration::from_millis(300));
        assert!(!srv.is_running(), "self-exited server is forgotten");
        let content = std::fs::read_to_string(&log).unwrap();
        assert!(content.contains("hello-from-server"));
    }

    #[test]
    fn empty_argv_is_rejected_not_panicked() {
        let dir = TempDir::new("serverempty");
        let mut srv = ProcessServer::new(dir.path().join("out.log"));
        assert!(srv.start(&[]).is_err());
        assert!(!srv.is_running());
    }

    #[test]
    fn pid_file_roundtrips() {
        let dir = TempDir::new("pidfile");
        let path = dir.path().join("server.pid");
        assert!(read_pid_file(&path).is_none());
        write_pid_file(&path, 4321).unwrap();
        assert_eq!(read_pid_file(&path), Some(4321));
    }
}
