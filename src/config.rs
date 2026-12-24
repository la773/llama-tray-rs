//! Configuration loading.
//!
//! Search order: `$LLAMA_TRAY_CONFIG` → app dir → user config dir. Env
//! vars `LLAMA_SERVER_CMD` / `LLAMA_SERVER_URL` / `LLAMA_LOG_FILE`
//! override the file. A missing or corrupt config is never fatal:
//! defaults apply and a warning is collected(parity with Python).
//!
//! The INI format here is one `[server]` section with three keys, so it
//! is hand-rolled rather than pulling in a macro-based crate that panics
//! on failure.

use std::borrow::Cow;
use std::path::{Path, PathBuf};

/// Resolved application configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// Raw server command line. Expanded at start time (see the
    /// `cmdline` module),
    /// not here, so `~` and `$VAR` survive until the moment of launch.
    pub command: String,
    /// Server base URL, trailing slash as configured.
    pub url: String,
    /// Where server stdout+stderr are appended.
    pub log: PathBuf,
    /// Non-fatal issues to surface to the user.
    pub warnings: Vec<String>,
}

/// The `[server]` section as read from a file (raw, unexpanded strings).
#[derive(Debug, Default, PartialEq, Eq)]
struct ServerSection {
    command: Option<String>,
    url: Option<String>,
    log: Option<String>,
}

impl Config {
    /// Load with the real environment and real candidate paths.
    #[must_use]
    pub fn load() -> Self {
        let env = |key: &str| std::env::var(key).ok();
        let candidates = config_candidates(&env);
        Self::load_with(&env, &candidates)
    }

    /// Testable core: injected env lookup and candidate paths.
    #[must_use]
    pub fn load_with(env: &dyn Fn(&str) -> Option<String>, candidates: &[PathBuf]) -> Self {
        let mut warnings = Vec::new();
        let section = read_first_existing(candidates, &mut warnings);

        // Precedence: env > file > default.
        let url = env("LLAMA_SERVER_URL")
            .or_else(|| section.url.clone())
            .unwrap_or_else(|| "http://127.0.0.1:8080/".to_owned());
        let command = env("LLAMA_SERVER_CMD")
            .or_else(|| section.command.clone())
            .unwrap_or_default();
        let log_raw = env("LLAMA_LOG_FILE")
            .or_else(|| section.log.clone())
            .unwrap_or_else(default_log_file);
        let log = expand_vars(&log_raw, &mut warnings);

        Self {
            command,
            url,
            log,
            warnings,
        }
    }

    /// `/health` URL derived from the base URL.
    #[must_use]
    pub fn health_url(&self) -> String {
        self.endpoint("health")
    }

    /// `/props` URL derived from the base URL(model info).
    #[must_use]
    pub fn props_url(&self) -> String {
        self.endpoint("props")
    }

    /// `/metrics` URL derived from the base URL(KV usage).
    #[must_use]
    pub fn metrics_url(&self) -> String {
        self.endpoint("metrics")
    }

    /// Join the base URL (trailing slash stripped) with `path`.
    fn endpoint(&self, path: &str) -> String {
        format!("{}/{}", self.url.trim_end_matches('/'), path)
    }
}

/// Build the config candidate list in priority order.
fn config_candidates(env: &dyn Fn(&str) -> Option<String>) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(path) = env("LLAMA_TRAY_CONFIG") {
        // expandvars on the env path (parity: os.path.expandvars).
        let expanded = shellexpand::env(&path).map(Cow::into_owned).unwrap_or(path);
        candidates.push(PathBuf::from(expanded));
    }
    if let Some(dir) = app_dir() {
        candidates.push(dir.join("llama-tray.ini"));
    }
    if let Some(config) = dirs::config_dir() {
        candidates.push(config.join("llama-tray").join("llama-tray.ini"));
    }
    candidates
}

/// Directory of the running executable (parity: Python `_app_dir`).
fn app_dir() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
}

/// Default log file per platform, matching Python `_default_log_file`
/// exactly: `~/.local/state/llama-tray/…` on Linux (hardcoded, *not*
/// `XDG_STATE_HOME`), `%LOCALAPPDATA%\llama-tray\…` on Windows.
fn default_log_file() -> String {
    let dir = if cfg!(windows) {
        dirs::data_local_dir()
    } else {
        dirs::home_dir().map(|h| h.join(".local").join("state"))
    };
    match dir {
        Some(d) => d
            .join("llama-tray")
            .join("llama-server.log")
            .to_string_lossy()
            .into_owned(),
        None => "llama-server.log".to_owned(),
    }
}

/// Read the first existing candidate; warn + defaults on failure.
/// Missing file is not an error (parity with Python).
fn read_first_existing(candidates: &[PathBuf], warnings: &mut Vec<String>) -> ServerSection {
    for path in candidates {
        if !path.is_file() {
            continue;
        }
        return match std::fs::read_to_string(path) {
            Ok(text) => parse_server_section(&text),
            Err(e) => {
                warnings.push(format!("cannot read config {}: {e}", path.display()));
                ServerSection::default()
            }
        };
    }
    ServerSection::default()
}

/// Parse the `[server]` section out of INI text.
///
/// Sections are case-sensitive (parity with Python configparser); keys
/// are lowercased. Supports `=` and `:` delimiters, `;`/`#` comments.
fn parse_server_section(text: &str) -> ServerSection {
    let mut section = ServerSection::default();
    let mut in_server = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with(';') || trimmed.starts_with('#') {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix('[') {
            if let Some(name) = rest.strip_suffix(']') {
                in_server = name.trim() == "server";
            }
            continue;
        }
        if !in_server {
            continue;
        }
        if let Some((key, value)) = trimmed.split_once(['=', ':']) {
            let key = key.trim().to_lowercase();
            let value = value.trim().to_owned();
            match key.as_str() {
                "command" => section.command = Some(value),
                "url" => section.url = Some(value),
                "log" => section.log = Some(value),
                _ => {} // unknown keys ignored (parity)
            }
        }
    }
    section
}

/// Expand `$VAR`/`${VAR}` in a path; on malformed input keep it raw and
/// warn (parity: Python `os.path.expandvars` is lenient).
fn expand_vars(raw: &str, warnings: &mut Vec<String>) -> PathBuf {
    match shellexpand::env(raw) {
        Ok(expanded) => PathBuf::from(expanded.as_ref()),
        Err(e) => {
            warnings.push(format!("cannot expand variables in log path {raw:?}: {e}"));
            PathBuf::from(raw)
        }
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::missing_docs_in_private_items
)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;

    fn no_env(_key: &str) -> Option<String> {
        None
    }

    fn env_from(pairs: &[(&'static str, &'static str)]) -> impl Fn(&str) -> Option<String> {
        let owned: Vec<(&'static str, String)> =
            pairs.iter().map(|(k, v)| (*k, (*v).to_owned())).collect();
        move |key: &str| {
            owned
                .iter()
                .find(|(k, _)| *k == key)
                .map(|(_, v)| v.clone())
        }
    }

    #[test]
    fn parse_server_section_reads_all_keys() {
        let text = "[server]\ncommand = llama-server -m x\nurl = http://h:1/\nlog = /tmp/l\n";
        let s = parse_server_section(text);
        assert_eq!(s.command.as_deref(), Some("llama-server -m x"));
        assert_eq!(s.url.as_deref(), Some("http://h:1/"));
        assert_eq!(s.log.as_deref(), Some("/tmp/l"));
    }

    #[test]
    fn parse_server_section_colon_delimiter_and_comments() {
        let text = "; comment\n# another\n[server]\ncommand: a\nurl: b\n";
        let s = parse_server_section(text);
        assert_eq!(s.command.as_deref(), Some("a"));
        assert_eq!(s.url.as_deref(), Some("b"));
        assert_eq!(s.log, None);
    }

    #[test]
    fn parse_server_section_ignores_other_sections_and_unknown_keys() {
        let text = "[other]\ncommand = wrong\n[server]\ncommand = right\nbogus = x\n";
        let s = parse_server_section(text);
        assert_eq!(s.command.as_deref(), Some("right"));
    }

    #[test]
    fn parse_server_section_keys_are_case_insensitive() {
        let text = "[server]\nCOMMAND = up\nUrl = http://x\n";
        let s = parse_server_section(text);
        assert_eq!(s.command.as_deref(), Some("up"));
        assert_eq!(s.url.as_deref(), Some("http://x"));
    }

    #[test]
    fn url_with_colon_survives() {
        let text = "[server]\nurl = http://127.0.0.1:8080/\n";
        let s = parse_server_section(text);
        assert_eq!(s.url.as_deref(), Some("http://127.0.0.1:8080/"));
    }

    #[test]
    fn health_url_strips_trailing_slash() {
        let cfg = Config {
            command: String::new(),
            url: "http://127.0.0.1:8080/".to_owned(),
            log: PathBuf::from("/tmp/l"),
            warnings: vec![],
        };
        assert_eq!(cfg.health_url(), "http://127.0.0.1:8080/health");
        let cfg2 = Config {
            url: "http://x:1".to_owned(),
            ..cfg
        };
        assert_eq!(cfg2.health_url(), "http://x:1/health");
    }

    #[test]
    fn defaults_when_no_file_and_no_env() {
        let dir = TempDir::new("defaults");
        let missing = dir.path().join("nope.ini");
        let cfg = Config::load_with(&no_env, &[missing]);
        assert_eq!(cfg.url, "http://127.0.0.1:8080/");
        assert_eq!(cfg.command, "");
        assert!(cfg.warnings.is_empty(), "missing file is not an error");
    }

    #[test]
    fn env_overrides_file() {
        let dir = TempDir::new("envwin");
        let path = dir.write("llama-tray.ini", "[server]\nurl = http://file/\n");
        let env = env_from(&[("LLAMA_SERVER_URL", "http://env/")]);
        let cfg = Config::load_with(&env, &[path]);
        assert_eq!(cfg.url, "http://env/");
    }

    #[test]
    fn first_existing_file_wins() {
        let dir = TempDir::new("order");
        let a = dir.write("a.ini", "[server]\nurl = http://a/\n");
        let b = dir.write("b.ini", "[server]\nurl = http://b/\n");
        let cfg = Config::load_with(&no_env, &[a, b]);
        assert_eq!(cfg.url, "http://a/");
    }

    #[test]
    fn corrupt_file_falls_back_to_defaults_with_warning() {
        let dir = TempDir::new("corrupt");
        // Invalid UTF-8 makes read_to_string fail → warn + defaults.
        let path = dir.path().join("bad.ini");
        std::fs::write(&path, [0xff, 0xfe, 0xfd]).unwrap();
        let mut warnings = Vec::new();
        let section = read_first_existing(&[path], &mut warnings);
        assert_eq!(section, ServerSection::default());
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains("cannot read config"));
    }

    #[test]
    fn expand_vars_expands_known_var() {
        // HOME on unix, USERPROFILE on Windows — always set; expand_vars
        // does not split, so spaces in the value are fine here.
        #[cfg(unix)]
        let var = "HOME";
        #[cfg(windows)]
        let var = "USERPROFILE";
        let home = std::env::var(var).unwrap();
        let mut warnings = Vec::new();
        let out = expand_vars(&format!("${var}/x.log"), &mut warnings);
        assert_eq!(out, PathBuf::from(format!("{home}/x.log")));
        assert_eq!(warnings, Vec::<String>::new());
    }

    #[test]
    fn expand_vars_plain_path_is_noop() {
        let mut warnings = Vec::new();
        let out = expand_vars("/tmp/plain.log", &mut warnings);
        assert_eq!(out, PathBuf::from("/tmp/plain.log"));
        assert_eq!(warnings, Vec::<String>::new());
    }
}
