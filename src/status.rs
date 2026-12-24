//! Server status probing.
//!
//! The `/health` probe sits behind an [`HttpLike`] seam so tests inject
//! canned responses. `/props` (model info) and `/metrics` (KV usage)
//! parsing plus uptime formatting live here too; the poll thread that
//! drives them lives in `tray.rs`.

use std::time::Duration;

use crate::ModelInfo;

/// HTTP GET seam so tests inject canned responses.
pub trait HttpLike {
    /// GET `url`, returning `(status, body)`.
    ///
    /// `timeout` caps the wait.
    ///
    /// # Errors
    ///
    /// Implementations map transport errors to `Err`; HTTP error statuses
    /// (4xx/5xx) come back as `Ok` with the status code so the caller can
    /// classify them.
    fn get(&self, url: &str, timeout: Duration) -> Result<(u16, String), String>;
}

/// Result of a `/health` probe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Health {
    /// HTTP 200 — up and idle.
    Running,
    /// HTTP 503 with "no slot" in the body — up but busy.
    Busy,
    /// Anything else (error, timeout, unexpected status) — stopped.
    Stopped,
}

/// Probe `/health` and classify.
///
/// Never fails: every error and unexpected status maps to [`Health::Stopped`],
/// parity with Python `check_server` (a down server is the normal state,
/// not an error to surface).
#[must_use]
pub fn check_health(http: &dyn HttpLike, health_url: &str) -> Health {
    match http.get(health_url, Duration::from_millis(1500)) {
        Ok((200, _)) => Health::Running,
        Ok((503, body)) if body.contains("no slot") => Health::Busy,
        _ => Health::Stopped,
    }
}

/// Fetch model name + context size from `/props`(parity with
/// Python `fetch_model_info`).
///
/// `n_ctx` lives in `default_generation_settings`, **not** at the top
/// level — a parity gotcha. Returns `None` on any transport error,
/// non-200 status, malformed JSON, or a missing/empty `model_path` (a
/// model with no usable name carries no information).
pub fn fetch_model_info(http: &dyn HttpLike, props_url: &str) -> Option<ModelInfo> {
    let (status, body) = http.get(props_url, Duration::from_millis(1500)).ok()?;
    if status != 200 {
        return None;
    }
    let data: serde_json::Value = serde_json::from_str(&body).ok()?;
    let model_path = data
        .get("model_path")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("");
    if model_path.is_empty() {
        return None;
    }
    let name = std::path::Path::new(model_path)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())?;
    let n_ctx = data
        .get("default_generation_settings")
        .and_then(|settings| settings.get("n_ctx"))
        .and_then(serde_json::Value::as_u64)
        .and_then(|v| u32::try_from(v).ok());
    Some(ModelInfo { name, n_ctx })
}

/// Fetch the KV-cache usage ratio (0.0–1.0) from `/metrics`(parity
/// with Python `fetch_kv_usage`).
///
/// `/metrics` is plain text (Prometheus-style), scanned line-by-line for
/// `llama_kv_self_usage_ratio`; the value is the second whitespace token.
/// Returns `None` on any transport error, non-200 status, or a missing /
/// unparsable metric.
pub fn fetch_kv_usage(http: &dyn HttpLike, metrics_url: &str) -> Option<f64> {
    let (status, body) = http.get(metrics_url, Duration::from_millis(1500)).ok()?;
    if status != 200 {
        return None;
    }
    for line in body.lines() {
        if line.starts_with("llama_kv_self_usage_ratio") {
            let mut tokens = line.split_whitespace();
            tokens.next()?; // metric name
            let value = tokens.next()?;
            return value.parse::<f64>().ok();
        }
    }
    None
}

/// Format a duration in seconds for display(parity with Python
/// `format_uptime`): `N d H h`, then `H h M min`, then `M min`.
#[must_use]
pub fn format_uptime(seconds: u64) -> String {
    let days = seconds / 86_400;
    let hours = (seconds % 86_400) / 3_600;
    let minutes = (seconds % 3_600) / 60;
    if days > 0 {
        format!("{days} d {hours} h")
    } else if hours > 0 {
        format!("{hours} h {minutes} min")
    } else {
        format!("{minutes} min")
    }
}

/// ureq-backed [`HttpLike`]: one reused agent with a 1.5 s timeout.
pub struct HttpClient {
    agent: ureq::Agent,
}

impl HttpClient {
    /// Build a client with the standard timeout baked in.
    #[must_use]
    pub fn new() -> Self {
        Self {
            agent: ureq::AgentBuilder::new()
                .timeout(Duration::from_millis(1500))
                .build(),
        }
    }
}

impl Default for HttpClient {
    fn default() -> Self {
        Self::new()
    }
}

impl HttpLike for HttpClient {
    fn get(&self, url: &str, _timeout: Duration) -> Result<(u16, String), String> {
        match self.agent.get(url).call() {
            Ok(resp) => {
                let status = resp.status();
                let body = resp.into_string().unwrap_or_default();
                Ok((status, body))
            }
            // 4xx/5xx: hand status + body back so the caller classifies
            // (e.g. 503 + "no slot" → Busy).
            Err(ureq::Error::Status(code, resp)) => {
                let body = resp.into_string().unwrap_or_default();
                Ok((code, body))
            }
            Err(e) => Err(e.to_string()),
        }
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::missing_docs_in_private_items
)]
mod tests {
    use super::*;

    /// Canned-response mock.
    struct MockHttp {
        result: Result<(u16, String), String>,
    }

    impl MockHttp {
        fn ok(status: u16, body: &str) -> Self {
            Self {
                result: Ok((status, body.to_owned())),
            }
        }
        fn err() -> Self {
            Self {
                result: Err("connection refused".to_owned()),
            }
        }
    }

    impl HttpLike for MockHttp {
        fn get(&self, _url: &str, _timeout: Duration) -> Result<(u16, String), String> {
            self.result.clone()
        }
    }

    #[test]
    fn http_200_is_running() {
        assert_eq!(
            check_health(&MockHttp::ok(200, "ok"), "http://x/health"),
            Health::Running
        );
    }

    #[test]
    fn http_503_with_no_slot_is_busy() {
        let mock = MockHttp::ok(503, r#"{"error":{"message":"no slot available"}}"#);
        assert_eq!(check_health(&mock, "http://x/health"), Health::Busy);
    }

    #[test]
    fn http_503_without_no_slot_is_stopped() {
        let mock = MockHttp::ok(503, r#"{"error":{"message":"overloaded"}}"#);
        assert_eq!(check_health(&mock, "http://x/health"), Health::Stopped);
    }

    #[test]
    fn other_statuses_are_stopped() {
        assert_eq!(
            check_health(&MockHttp::ok(500, "err"), "http://x/health"),
            Health::Stopped
        );
        assert_eq!(
            check_health(&MockHttp::ok(404, "nf"), "http://x/health"),
            Health::Stopped
        );
    }

    #[test]
    fn transport_error_is_stopped() {
        assert_eq!(
            check_health(&MockHttp::err(), "http://x/health"),
            Health::Stopped
        );
    }

    #[test]
    fn model_info_parses_name_and_n_ctx() {
        let body = r#"{
            "model_path": "/models/llama-3-8b.gguf",
            "default_generation_settings": {"n_ctx": 4096}
        }"#;
        assert_eq!(
            fetch_model_info(&MockHttp::ok(200, body), "http://x/props"),
            Some(ModelInfo {
                name: "llama-3-8b.gguf".to_owned(),
                n_ctx: Some(4096),
            })
        );
    }

    #[test]
    fn model_info_ignores_top_level_n_ctx() {
        // n_ctx at the top level must be ignored (parity gotcha).
        let body = r#"{"model_path": "/m.gguf", "n_ctx": 999}"#;
        assert_eq!(
            fetch_model_info(&MockHttp::ok(200, body), "http://x/props"),
            Some(ModelInfo {
                name: "m.gguf".to_owned(),
                n_ctx: None,
            })
        );
    }

    #[test]
    fn model_info_missing_or_empty_path_is_none() {
        let no_path = r#"{"default_generation_settings": {"n_ctx": 1}}"#;
        assert_eq!(
            fetch_model_info(&MockHttp::ok(200, no_path), "http://x/props"),
            None
        );
        let empty_path = r#"{"model_path": ""}"#;
        assert_eq!(
            fetch_model_info(&MockHttp::ok(200, empty_path), "http://x/props"),
            None
        );
    }

    #[test]
    fn model_info_bad_json_or_status_is_none() {
        assert_eq!(
            fetch_model_info(&MockHttp::ok(200, "not json"), "http://x/props"),
            None
        );
        assert_eq!(
            fetch_model_info(&MockHttp::ok(500, "{}"), "http://x/props"),
            None
        );
        assert_eq!(fetch_model_info(&MockHttp::err(), "http://x/props"), None);
    }

    #[test]
    fn kv_usage_parses_metric_line() {
        let body = "llama_tokens_max 2048\nllama_kv_self_usage_ratio 0.42\nllama_other 1\n";
        assert_eq!(
            fetch_kv_usage(&MockHttp::ok(200, body), "http://x/metrics"),
            Some(0.42)
        );
    }

    #[test]
    fn kv_usage_missing_or_unparsable_is_none() {
        let no_metric = "llama_tokens_max 2048\n";
        assert_eq!(
            fetch_kv_usage(&MockHttp::ok(200, no_metric), "http://x/metrics"),
            None
        );
        let bad_value = "llama_kv_self_usage_ratio abc\n";
        assert_eq!(
            fetch_kv_usage(&MockHttp::ok(200, bad_value), "http://x/metrics"),
            None
        );
        let no_value = "llama_kv_self_usage_ratio\n";
        assert_eq!(
            fetch_kv_usage(&MockHttp::ok(200, no_value), "http://x/metrics"),
            None
        );
    }

    #[test]
    fn uptime_formats_days_hours_minutes() {
        assert_eq!(format_uptime(0), "0 min");
        assert_eq!(format_uptime(59), "0 min");
        assert_eq!(format_uptime(60), "1 min");
        assert_eq!(format_uptime(3_600), "1 h 0 min");
        assert_eq!(format_uptime(5_400), "1 h 30 min");
        assert_eq!(format_uptime(86_400), "1 d 0 h");
        assert_eq!(format_uptime(90_000), "1 d 1 h");
    }
}
