# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [1.0.0] - 2026-12-25

First release of the Rust port of
[llama-tray](https://github.com/la773/llama-tray): config- and UX-compatible
with the PySide6 original on Linux and Windows, plus features and
reliability hardening that go beyond it — a transitional busy state,
non-blocking stop, multi-resolution icons, panic-isolated polling,
single-instance guard, child-death signal on Linux.

### Added

- **Tray app**: status icon (green "AI" circle running / red stopped /
  blue busy while starting or stopping), tooltip (stopped / starting… /
  stopping… / responding…), right-click menu with
  Model / Context / Uptime info rows (visible only while running),
  Start/Stop server toggle, Open chat, Open logs, Quit. Left click opens
  the chat in the browser; on Windows the context menu appears on right
  click only (the library's menu-on-left-click default is disabled, which
  otherwise opened the menu *and* the chat on one click). On Windows the
  icons ship as multi-resolution ICO files and render sharp at any
  display scaling; on Linux they are high-resolution PNGs the tray scales
  cleanly.
- **Server control**: starts the configured `llama-server` command as a
  child process (stdout/stderr appended to a log file), stops it on
  Stop/Quit (`taskkill /T /F` on Windows, SIGTERM + grace elsewhere).
  Stop is **non-blocking**: the kill signal *and* the process teardown
  run on a background thread — `taskkill` itself can take seconds on a
  GPU-heavy server — so a slow cleanup (e.g. freeing GPU memory after a
  forced kill) never freezes the tray; the status icon turns blue while
  the stop is in flight and flips to red as soon as the server stops
  responding to the health probe, while the reaper works. On Linux the
  server dies with the tray (`PR_SET_PDEATHSIG`); exited children are
  reaped to avoid zombies.
- **Busy state**: app-initiated Start/Stop pass through a transitional
  busy state (blue icon, tooltip `starting…` / `stopping…`): the menu is
  locked while busy and left click is disabled, so the menu rebuild that
  follows always happens while no menu is displayed — which also fixes the
  Windows stale-menu bug, where a menu swap could land on a displayed menu
  and leave it stale/empty. The lock is platform-split: on Linux the menu
  shows a single disabled status row ("Server is starting…" / "stopping…"),
  on Windows the menu is detached entirely (status events are dispatched
  inside the menu's modal loop, so a displayed placeholder could be
  destroyed by the settling rebuild). Busy resolves via the health probe,
  or via safety timeouts if the server never comes up or ignores the stop.
  Stopping a server that llama-tray did not start no longer locks the tray.
- **Start-failure reporting**: a start whose server exits before it becomes
  ready (e.g. out of VRAM, a corrupt model file) raises a desktop
  notification — "server failed to start, check the log" — instead of
  silently dropping back to stopped; the underlying error stays in the log
  (Open logs).
- **Tray tooltip on every state**: the hover text shows the server state
  (`stopped` / `starting…` / `running` / `stopping…`).
  KDE Plasma only renders a status-notifier tooltip when its title field
  is non-empty (Qt apps fill it from `QSystemTrayIcon::tooltip()`), so
  the text is routed to the title on Linux and to the tooltip field on
  Windows — visible on both.
- **No console window (Windows)**: the binary is built as a GUI-subsystem
  app (`#![windows_subsystem = "windows"]`), so launching it — manually or
  via the autostart helper — shows no console window, and the server child
  is spawned with `CREATE_NO_WINDOW` so it never pops its own either.
  Headless subcommands still print to a terminal when run from one.
- **Status polling** every 3 s on a dedicated thread: `/health`
  (running/busy), `/props` (model name + context size, fetched once
  per start). A server started outside the app
  shows as running but cannot be stopped by it.
- **Configuration**: `llama-tray.ini` — drop-in compatible with the Python
  app (same file name, `[server]` keys, search order, and environment
  overrides `LLAMA_SERVER_CMD`, `LLAMA_SERVER_URL`, `LLAMA_LOG_FILE`,
  `LLAMA_TRAY_CONFIG`).
- **Open logs**: live tail in a terminal — `tail -n 50 -f` in the first
  available emulator on Linux (konsole, gnome-terminal, xfce4-terminal,
  kitty, alacritty, xterm, x-terminal-emulator), `Get-Content -Wait` in
  Windows Terminal / PowerShell on Windows.
- **Headless CLI**: `llama-tray status` / `start` / `stop` for
  scripting and health checks (`status` exits 0 when the server is up,
  1 when stopped).
- **Single-instance guard**: an exclusive lock file in the config dir
  keeps a second tray copy from fighting over the same server; it exits
  with a clear message.
- **Error reporting**: desktop notification plus stderr — errors are
  never silent.
- **Packaging & CI**: per-platform release bundles (binary + ready-to-edit
  config + docs + autostart helpers), CI quality gates (fmt, clippy with
  `-D warnings`, tests, `cargo audit`, `cargo deny`), cross-platform
  release builds on version tags.

[1.0.0]: https://github.com/la773/llama-tray-rs/releases/tag/v1.0.0
