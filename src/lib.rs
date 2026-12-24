//! Core types and logic for `llama-tray` — the library half of the
//! lib+bin split.
//!
//! Holds the [`StatusUpdate`] payload that flows from the poll thread to
//! the main thread, plus config, server control, status polling, and log
//! handling as separate modules. Tray icons are committed 2× PNGs in
//! `assets/`, loaded by the binary (`tray.rs`).

pub mod cmdline;
pub mod config;
pub mod error;
pub mod lock;
pub mod logs;
pub mod notify;
pub mod server;
pub mod status;

pub use config::Config;
pub use server::ProcessServer;
pub use status::{Health, HttpClient, HttpLike, check_health, fetch_kv_usage, fetch_model_info};

/// Model information fetched once per server start (from `/props`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelInfo {
    /// Model name (basename of `model_path`).
    pub name: String,
    /// Context size (`n_ctx`), if the server reported one.
    pub n_ctx: Option<u32>,
}

/// A status snapshot pushed from the poll thread to the main thread.
#[derive(Debug, Clone, PartialEq)]
pub struct StatusUpdate {
    /// Whether the server is running.
    pub running: bool,
    /// Whether the server is busy serving a request (HTTP 503 + "no slot").
    pub busy: bool,
    /// KV cache usage ratio (0.0–1.0), if `/metrics` reported one.
    pub kv_usage: Option<f64>,
    /// Model info, once fetched.
    pub model: Option<ModelInfo>,
}

impl StatusUpdate {
    /// A stopped server with no extra info.
    #[must_use]
    pub const fn stopped() -> Self {
        Self {
            running: false,
            busy: false,
            kv_usage: None,
            model: None,
        }
    }
}

#[cfg(test)]
pub(crate) mod testutil {
    //! Shared test helpers.
    #![allow(clippy::unwrap_used, clippy::expect_used, missing_docs)]

    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    /// A unique temp dir per test, removed on drop.
    pub struct TempDir(PathBuf);

    impl TempDir {
        /// Create a fresh temp dir, tagged for debugging.
        pub fn new(tag: &str) -> Self {
            let n = COUNTER.fetch_add(1, Ordering::SeqCst);
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos());
            let mut path = std::env::temp_dir();
            path.push(format!(
                "llama-tray-test-{tag}-{}-{nanos}-{n}",
                std::process::id()
            ));
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        /// Write `content` to `name` inside the dir; return its path.
        pub fn write(&self, name: &str, content: &str) -> PathBuf {
            let path = self.0.join(name);
            std::fs::write(&path, content).unwrap();
            path
        }

        /// The dir path.
        pub fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

#[cfg(test)]
mod tests {
    // Tests may unwrap/expect; the deny only guards production code.
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    #[test]
    fn stopped_update_has_no_payload() {
        let update = StatusUpdate::stopped();
        assert!(!update.running);
        assert!(!update.busy);
        assert!(update.kv_usage.is_none());
        assert!(update.model.is_none());
    }
}
