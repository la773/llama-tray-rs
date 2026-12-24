//! Domain errors.
//!
//! Library code returns `Result<T, DomainError>`; nothing fails silently.
//! The binary's top level turns these into stderr messages and tray
//! balloons. Errors are structured so the tray layer can decide how loud
//! to be without parsing strings.

use std::path::PathBuf;

/// The server command line is unusable (see the `cmdline` module).
#[derive(Debug, thiserror::Error)]
pub enum CmdlineError {
    /// No command configured (blank after trimming).
    #[error("no server command configured: set 'command' in llama-tray.ini or LLAMA_SERVER_CMD")]
    Empty,
    /// The command line could not be expanded or split (e.g. unbalanced
    /// quotes, malformed `$VAR`).
    #[error("cannot parse server command: {reason}")]
    Parse {
        /// What went wrong.
        reason: String,
    },
}

/// Starting or stopping the server process failed (see the `server` module).
#[derive(Debug, thiserror::Error)]
pub enum ServerError {
    /// The log file could not be opened for appending.
    #[error("cannot open log file {path}: {source}")]
    Log {
        /// Log file that failed.
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },
    /// The server process could not be spawned.
    #[error("failed to start server (log: {log}): {source}")]
    Spawn {
        /// Log file the server writes to.
        log: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },
}
