//! Error reporting: surface errors to the user via a desktop
//! notification (balloon) *and* log them to stderr.
//!
//! `tray-icon` has no notification API, so this uses `notify-rust`, which
//! shares the zbus 5.x already in the dependency tree via `ksni` (low
//! marginal cost). The stderr log is the guaranteed channel (errors are
//! never silent); the balloon is a convenience for desktop users.
//! On a headless system with no notification daemon the balloon fails
//! silently and stderr remains the fallback.

use notify_rust::Notification;

/// Report an error to the user: log it to stderr and try to show a desktop
/// notification.
///
/// Both channels are best-effort and neither panics. The stderr line is the
/// guaranteed channel; the balloon is best-effort and is
/// ignored on failure (the error is already on stderr).
pub fn report(summary: &str, body: &str) {
    // stderr: the guaranteed channel, visible when run from a
    // terminal and captured by any log manager.
    eprintln!("llama-tray: {summary}: {body}");
    // Desktop notification: best-effort. `show()` sends the
    // notification via the platform daemon and the handle is only needed
    // for interaction, so dropping it is fine (fire-and-forget).
    let _ = Notification::new()
        .appname("llama-tray")
        .summary(summary)
        .body(body)
        .show();
}
