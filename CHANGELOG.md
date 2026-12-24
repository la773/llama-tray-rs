# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Fixed

- **Windows: stopping the server no longer freezes the tray.** The
  `taskkill /T /F` invocation (which itself can take several seconds on a
  GPU-heavy server) and the process reap now both run on the background
  reaper thread; the Stop toggle only spawns it. The icon flips to red as
  soon as the health probe confirms the server is down, instead of after
  the whole teardown.
- **Windows: the tray icon renders sharp at any display scaling.** The
  icons now ship as multi-size PNG-compressed ICO files (16–64 px, the
  system tray sizes across 100–250% scaling) loaded via `LoadImageW`, so
  the shell picks the frame matching the actual tray icon size instead of
  downscaling one 128 px bitmap, which looked pixelated. The Linux icon
  path is unchanged.

## [0.1.0] - 2026-12-24

First release of the Rust port of
[llama-tray](https://github.com/la773/llama-tray): feature parity with the
PySide6 original on Linux and Windows, plus reliability hardening
(panic-isolated polling, single-instance guard, child-death signal on
Linux).

### Added

- **Tray app**: status icon (green "AI" circle running / red stopped),
  tooltip (stopped / responding… / context usage %), right-click menu with
  Model / Context / Uptime info rows (visible only while running),
  Start/Stop server toggle, Open chat, Open logs, Quit. Left click opens
  the chat in the browser.
- **Server control**: starts the configured `llama-server` command as a
  child process (stdout/stderr appended to a log file), stops it on
  Stop/Quit (`taskkill /T /F` on Windows, SIGTERM + grace elsewhere).
  Stop is **non-blocking**: the kill signal goes out immediately and the
  process teardown is reaped on a background thread, so a slow cleanup
  (e.g. freeing GPU memory after a forced kill) never freezes the tray —
  the status icon flips to red as soon as the server stops responding,
  not after the teardown finishes. On Linux the server dies with the tray
  (`PR_SET_PDEATHSIG`); exited children are reaped to avoid zombies.
- **No console window (Windows)**: the binary is built as a GUI-subsystem
  app (`#![windows_subsystem = "windows"]`), so launching it — manually or
  via the autostart helper — shows no console window, and the server child
  is spawned with `CREATE_NO_WINDOW` so it never pops its own either.
  Headless subcommands still print to a terminal when run from one.
- **Status polling** every 3 s on a dedicated thread: `/health`
  (running/busy), `/metrics` (KV-cache usage), `/props` (model name +
  context size, fetched once per start). A server started outside the app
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

[0.1.0]: https://github.com/la773/llama-tray-rs/releases/tag/v0.1.0
