# AGENTS.md

Guidance for coding agents working in this repository.

## Project overview

`llama-tray-rs` (repo name) is a Rust port of the PySide6 system tray app
[`llama-tray`](../llama-tray) (`llama_tray.py`). It monitors a llama-server
instance and can start/stop it. The crate and binary are named
**`llama-tray`** — the same name as the Python app, so users install one or
the other as a drop-in replacement; only the repo name stays `llama-tray-rs`.
**Positioning: not just a port.** The crate config-compatibly replaces the
Python app *and* goes beyond it with features the original lacks — the
transitional busy state (blue icon; menu locked while
starting/stopping), non-blocking stop with background teardown,
multi-resolution ICO icons sharp at any DPI, single-instance guard,
panic-isolated polling. README / CHANGELOG and the GitHub repo description
must keep this "port plus advanced functionality" framing; parity claims
cover config and core UX, not the whole feature set.
The crate is split into a **library** (`src/lib.rs` + modules — all logic,
unit-testable without a tray or network) and a **thin binary**
(`src/main.rs` + `src/tray.rs` — the clap CLI and the platform-split tray
event loop).
Server control is unified across platforms: the app starts the command
configured in `llama-tray.ini` (or `LLAMA_SERVER_CMD`) as a child process,
appends its output to a log file, and stops it by terminating the tracked
process (`taskkill /T` on Windows, SIGTERM elsewhere; Linux also sets
`PR_SET_PDEATHSIG` so the server dies with the tray).

Status: feature-complete (tray app with full menu and actions, server
start/stop, status polling, config with env overrides, headless CLI,
single-instance guard, balloon + stderr error reporting, transitional
busy state) and packaged (GitHub Actions release matrix for Linux +
Windows, CI with fmt/clippy/test/windows/security jobs, `cargo audit`/
`cargo deny` gates, README/CHANGELOG/LICENSE, autostart helpers). All
local gates are green (fmt, clippy 0 warnings, 38 tests, build, `cargo
audit` 0 vulnerabilities, `cargo deny check` ok). User-tested on both
Linux and Windows — the Windows-only paths (tao message pump, ICO tray
icons, background-thread stop) are validated by the CI windows job.
First stable release: v1.0.0.

## Documentation

- **After changing project files, always update the documentation
  (`AGENTS.md`, and `README.md` / `CHANGELOG.md` when user-facing behavior
  changes) in the same change** — new features, changed behavior, or new
  requirements must be reflected there.

## Language conventions

- **All code comments, doc comments, documentation, and user-facing UI
  strings must be in English.**

## Pre-commit verification — ALWAYS before every `git commit`

**After every code change — and always again before every `git commit`** —
verify the code you just wrote against the code lens (**all** rust-analyzer /
pi-lens findings) and formatting, and get the Cargo gates green. The
checklist, in order:

1. **Formatting** — run `cargo fmt`, then `cargo fmt --check` to confirm it
   is clean. Never commit unformatted code.
2. **Code lens / rust-analyzer diagnostics — check ALL findings, none
   skipped.** After each edit, and again before committing, run
   `lens_diagnostics` (or read the inline snapshot) and go through **every**
   rust-analyzer / pi-lens finding for the changed files. Resolve each one:
   fix it if it is a **real** error; dismiss it if it is **tooling-side
   noise**. **Cargo is the authority:** rust-analyzer can report findings
   that are *not* real errors — most notably a **missing `rust-src`**
   (stdlib source) package, which makes it emit spurious `E0600` on `!bool`,
   `E0308` on trait/array coercions, and `non_snake_case` on `Option::None`
   match arms. (That was the cause of earlier false findings;
   `sudo pacman -S rust-src` cleared them — there is no rustup on this
   system.) Confirm suspicious findings with `cargo build` /
   `cargo clippy`; do **not** contort valid code. If rust-analyzer flags
   something Cargo accepts, verify `rust-src` is installed and restart the
   analyzer. A finding counts as resolved only when it is fixed or
   explicitly dismissed as Cargo-verified tooling noise.
3. **Cargo gates** — `cargo clippy --all-targets` (must be **0 warnings**),
   `cargo test` (all pass), `cargo build`. Only commit when all are green.

**Rule: fmt clean → ALL lens findings checked (each fixed, or dismissed as
a Cargo-verified false positive) → clippy 0 warnings → tests pass → commit.**
Never commit with a red gate, and never leave a lens finding unreviewed.

## Commits, CI, and releases — batch, verify, then tag

- **Batch all file changes for one piece of work into a single commit
  and push.** Never push twice for the same change (a docs follow-up
  counts too — fold it in before pushing). Each push re-triggers CI, and
  each tag move re-triggers the *full* release pipeline (both platform
  builds + draft release refresh).
- **After pushing, wait for the CI pipeline to go green before moving or
  creating a release tag.** A red CI means the tagged build is broken and
  the draft release is wasted churn. Verify the tag's pipeline completed
  successfully before triggering the next tag move.

## Running tests

```bash
cargo test
```

- Unit tests live in each module (`#[cfg(test)] mod tests`). The library is
  designed so tests run headless — no tray, no display, no network.
- HTTP is mocked via `status::MockHttp` (implements `HttpLike`); tests make
  no real requests. Filesystem tests use `testutil::TempDir` (auto-cleaned
  on drop).
- `unwrap` / `expect` are allowed inside `#[cfg(test)]` modules — the
  `clippy::unwrap_used` / `expect_used` deny is lifted there with a local
  `#[allow(...)]` on the test module. Production code must not use them.

## Linting & formatting

- **rustfmt** (`cargo fmt`) — default config; keep it clean (see the
  pre-commit section).
- **Clippy** (`cargo clippy --all-targets`): `clippy::unwrap_used` and
  `clippy::expect_used` are **deny**; `clippy::pedantic` is **warn** (fix
  pedantic lints — the project keeps clippy at 0 warnings).
- **`cargo audit` + `cargo deny check`** (CI security gates): RustSec
  advisories and the license/bans/sources policy in `deny.toml` (permissive
  licenses only, with justified transitive exceptions: Unlicense,
  CDLA-Permissive-2.0, Unicode-3.0, MPL-2.0). `cargo audit` currently
  reports 3 *unmaintained* warnings (zbus_names/zvariant/zvariant_derive via
  ksni — no fixed upgrade upstream); warnings do not fail the gate,
  vulnerabilities would.
- **`unsafe_code = "deny"`** crate-wide, with a single reviewed exception:
  the `pre_exec` / `PR_SET_PDEATHSIG` call in `server.rs`, scoped with
  `#[allow(unsafe_code)]` and a SAFETY comment.
- **`missing_docs = "warn"`** — every public item needs a doc comment;
  functions returning `Result` need a `# Errors` section (clippy
  `missing_errors_doc`).
- Release profile: `opt-level = "z"`, `lto = "fat"` (size-optimized binary).

## Architecture notes

- **lib + bin split**: all logic lives in the library crate and is
  unit-testable without a tray or network; `main.rs` is a thin shell (clap
  CLI: default = run tray, `status` / `start` / `stop` = headless control).
- **Event loop & data path** (platform-split): the main thread owns the tray
  icon and menu. A **poll thread** probes the server and pushes
  `StatusUpdate`s; tray/menu events are forwarded via
  `TrayIconEvent::set_event_handler` / `MenuEvent::set_event_handler` (tao
  0.38 has no menu/tray event variants of its own). The transport differs
  per platform, abstracted by `MainSender`:
  - **Linux**: tray-icon's ksni backend runs standalone (its own D-Bus
    threads); all messages flow through one `std::sync::mpsc` channel
    (`ChannelMsg`) that the main loop blocks on. **No tao, no GTK** — the
    binary links only libc (tao's Linux event loop is GTK-based and pulls
    `gtk` unconditionally, so it is a Windows-only dep now).
  - **Windows**: tao's event loop runs purely as the Win32 message pump that
    tray-icon's hidden window needs; messages arrive as tao user events via
    `EventLoopProxy`.
  Both paths share `TrayApp` (state + actions) and the poll thread. The poll
  thread is panic-isolated (`catch_unwind`) so a panic there never kills the
  tray.
- **Status polling**: `/health` every 3 s (parity with Python
  `POLL_INTERVAL_MS`); `/props` (model name, `n_ctx` from
  `default_generation_settings` — not top-level) only on the
  stopped→running transition. Uptime is measured from when *this app*
  started the server (`ProcessServer` `Instant`); an externally started
  server shows "unknown" uptime. A `/metrics` KV-usage probe was removed:
  current llama.cpp does not expose `llama_kv_self_usage_ratio` (the field
  was dropped upstream as "too internal"), so the usage percentage never
  resolved — the Context row shows the `n_ctx` capacity instead. (The
  Python app still carries the probe; it is dead there too.)
- **Configuration**: `llama-tray.ini` (`[server]`: `command`, `url`, `log`),
  searched at `$LLAMA_TRAY_CONFIG`, the app directory, and the user config
  dir (`~/.config/llama-tray`, `%APPDATA%\llama-tray`); env vars
  `LLAMA_SERVER_CMD` / `LLAMA_SERVER_URL` / `LLAMA_LOG_FILE` override it.
  The command string goes through variable expansion, then `~` expansion
  **per token** (parity with Python `expanduser` per token).
- **Menu**: a single **toggle** item (Start ↔ Stop server); info rows
  (model / context / uptime) are disabled, display-only, and shown **only
  while running**; then Open chat, Open logs, Quit. The menu is **rebuilt
  on every state change** (not every poll). App-initiated start/stop pass
  through a transitional **busy** state (`ServerState::Starting` /
  `Stopping`, blue icon): the menu is **locked while busy** and left
  click is locked, so no menu swap can ever land on a displayed menu (the
  Windows stale-menu bug — see the gotcha below). The lock is
  platform-split: Linux shows a **single disabled status row** ("Server is
  starting…" / "Server is stopping…"), Windows **detaches the menu
  entirely** (`set_menu(None)` — tao dispatches status events inside
  `TrackPopupMenu`'s modal loop, so a displayed placeholder could be
  destroyed by the settling `set_menu`). Busy states resolve via the poll
  or, as a safety net, via `START_TIMEOUT` / `STOP_TIMEOUT`. Left-click on
  the tray icon also opens the chat (on Windows the backend's
  menu-on-left-click default is disabled so left-click opens *only* the
  chat — see the tray-icon gotcha below).
- **Tray icons** (`tray.rs`): the 64×64 "AI" circle SVGs in `assets/`
  (red stopped / green running / blue busy) are rasterized by
  `assets/generate-icons.sh` (+ `assets/pack-ico.py`) into two committed
  forms per state. **Linux**: one 128×128 PNG per state,
  `Icon::from_rgba` — ksni scales it sharply. **Windows**: a multi-size
  PNG-compressed ICO (16–64 px frames, the SM_CXSMICON sizes across
  100–250% scaling), loaded via `Icon::from_path` → `LoadImageW`, which
  picks the frame matching the *actual* tray icon size — sharp at any
  DPI, unlike one 128 px bitmap the shell downscales itself (that looked
  pixelated). The ICO bytes are extracted to a temp file at startup,
  loaded, and deleted right after (the `HICON` owns its pixels); any
  failure falls back to the PNG. tao's event loop is built before the
  icons and sets Per-Monitor-V2 DPI awareness, so `GetSystemMetrics`
  reports the real tray size for the load.
- **Single-instance guard**: an exclusive `fs2` file lock in the config dir
  (`llama-tray.lock`) prevents two tray copies; a second instance exits with
  a clear message. `fs2` (flock on Unix, `LockFileEx` on Windows) is used on
  **both** platforms to avoid raw Win32 FFI / the `windows` crate; the lock
  is auto-released when the process dies.
- **Error reporting**: errors are **never silent** — they go to a desktop
  balloon (`notify-rust`) **and** stderr (`notify::report`). A start that
  dies before the server comes up (child exits during `Starting` — e.g. out
  of VRAM) is reported too ("server failed to start"; `Starting` only
  reaches `Stopped` via that child-died path), with the reason left in the
  log.
- **Process control** (`server.rs`): `ProcessServer` starts the command
  (output appended to the log), tracks the PID, sets `PR_SET_PDEATHSIG` on
  Linux (via `pre_exec` + `libc::prctl`, with a `getppid() != 1` race
  check), and stops via `taskkill /T` (Windows) or SIGTERM + kill-after-
  grace (Unix). **Stop is non-blocking**: signal *and* reap run on a
  detached background thread — `stop()` only takes the child handle and
  spawns the reaper, returning its `JoinHandle`. Both parts can be slow:
  `taskkill /T /F` itself takes seconds on a GPU-heavy server (tree
  unwind + waiting for the killed process to finish tearing down its
  memory), so waiting on it from the tray thread froze the icon for the
  whole teardown. The poll thread detects the stop via `/health` and
  flips the icon to red while the reaper works (the icon is blue — busy —
  from the moment Stop is pressed). `quit()` joins the handle for a
  clean shutdown; the Stop toggle deliberately does not. Children are
  reaped via `try_wait()`/`wait()` to avoid zombies.
- **Busy state** (`ServerState`): app-initiated Start/Stop enter
  `Starting`/`Stopping` (blue icon, tooltip `starting…`/`stopping…`,
  menu locked, left click locked) so the menu rebuild that follows always
  happens while no menu is displayed. The lock is platform-split:
  **Linux** replaces the menu with a single disabled status row ("Server
  is starting…" / "Server is stopping…") — ksni's `set_menu` is smooth
  (snapshot handle + menu-watcher re-export) and Plasma pops non-empty
  menus, so the lock is explicit rather than relying on the host hiding
  empty popups; **Windows** detaches the menu entirely (`set_menu(None)`)
  — tao dispatches status events inside `TrackPopupMenu`'s nested modal
  loop, so a *displayed* placeholder could be destroyed by the settling
  `set_menu` (the stale-menu bug), and with no menu there is nothing to
  destroy. Stopping an **externally started**
  server (no child to kill) does not enter busy — it reports and lets the
  poll keep the state truthful. Busy resolves via the poll (health
  up/down, child alive/dead) or via `START_TIMEOUT` (180 s) /
  `STOP_TIMEOUT` (60 s) safety deadlines; both main loops wake at the
  deadline (`recv_timeout` on Linux, `ControlFlow::WaitUntil` on Windows)
  and `check_busy_deadline()` force-resolves, so the lock lifts even if
  the poll thread died. A `Starting` timeout kills the child and moves to
  `Stopping` (its deadline then guarantees resolution); a `Stopping`
  timeout force-moves to `Stopped`.
- **"Open logs"** (`logs.rs`): live-tails the log in a terminal —
  `tail -n 50 -f` in the first available emulator on Linux (konsole,
  gnome-terminal, xfce4-terminal, kitty, alacritty, xterm,
  x-terminal-emulator), `Get-Content -Wait` in `wt`/PowerShell on Windows.
  No `which` pre-check (a `NotFound` from `spawn()` is equivalent) and no
  `LD_LIBRARY_PATH` scrub (that was a PyInstaller-frozen-app workaround).
- **Dependencies** (minimal): tray-icon 0.28 (**ksni** feature,
  default-features off), clap 4, thiserror 2, dirs 5, shellexpand 3,
  shell-words 1, ureq 2, serde_json 1, png 0.18 (icon decode; already
  transitive via tray-icon on Linux), open 5, notify-rust 4, fs2 0.4,
  libc 0.2 (Linux-only), **tao 0.38 (Windows-only** — purely the Win32
  message pump; see the tao gotcha below).

## Gotchas

- **rust-analyzer tooling-side findings — install `rust-src`.** The Arch
  `rust` package does **not** ship the stdlib source; without it
  rust-analyzer emits spurious `E0600` on `!bool`, `E0308` on trait/array
  coercions, and `non_snake_case` on `Option::None` match arms (this caused
  earlier false findings). Fix: `sudo pacman -S rust-src`, then restart the
  analyzer (VSCode: `rust-analyzer: Restart server`; pi-lens servers respawn
  on the next probe). **Cargo is the authority** — confirm with
  `cargo build` / `cargo clippy` and do **not** contort valid code. But
  **every finding must still be checked** after each change and before
  commit (see the pre-commit section): fix real errors, dismiss tooling-side
  noise via Cargo, never skip the check.
- **`typos` flags the `PN` substring inside `PNG`/`PNGs`** (a valid acronym)
  — whitelisted via the project-owned `typos.toml`
  (`[default.extend-identifiers]`). A project-owned config wins over
  pi-lens' bundled rules; the `typos-lsp` server must be restarted to pick
  it up.
- **tray-icon's Windows backend shows the menu on left click by
  default** (`menu_on_left_click: true` in `TrayIconAttributes`): it pops
  the HMENU on `WM_LBUTTONUP` *and* emits the `Click{Left,Up}` event, so
  a left click opened the chat **and** the menu at once. Fixed with
  `.with_menu_on_left_click(false)` on the builder (no-op on Linux — the
  ksni desktop shows the menu on right click itself); right-click menu
  display stays at the default.
- **KDE Plasma discards the SNI `ToolTip` when `ToolTip.title` is
  empty** (`statusnotifieritemsource.cpp`: `if (toolTip.title.isEmpty())`
  clears title *and* subtitle). Qt apps always show a tooltip because
  `QSystemTrayIcon::tooltip()` maps to the **title** field; ksni maps
  `set_title` → `title` and `set_tooltip` → `description` (Plasma's
  second line), so putting the hover text only in `description` (the
  obvious choice) made every tooltip invisible on Plasma. `TrayApp::
  set_tip` routes accordingly: title on Linux (a second copy in
  `description` would duplicate it), `set_tooltip` on Windows (which
  ignores `set_title` entirely).
- **muda `Menu` is `Rc`-based (thread-bound)** and `remove_at` *destroys*
  items. So **full rebuild with fresh `MenuItem`s on state transitions is
  safe; remove/insert is not.** `MenuSnapshotHandle` is `Clone` + Arc-based,
  so menu state survives the old menu being dropped. On Windows a rebuild
  is only safe while the menu is **not displayed** — see the stale-menu
  gotcha below.
- **Windows: a menu swap must never land on a displayed menu.** Replacing
  or dropping the `Menu` while `TrackPopupMenu` shows it destroys the
  HMENU under the shell → stale/empty menu until the next right-click
  (muda #129, tray-icon #402). `TrackPopupMenu` runs a nested modal loop
  that pumps the whole thread queue, so tao-dispatched events (poll
  transitions!) land *inside* it. Mutating items in place (`set_text`,
  `insert`/`remove`) avoids the swap but re-layouts the live HMENU →
  visible position jumps and stale sizing after row removal (both observed
  in testing). The fix is the **transitional busy state**
  (`ServerState::Starting`/`Stopping`): the menu is locked while busy and
  rebuilt only once the state settles. On Windows the menu is **detached**
  (`set_menu(None)`) while busy, so no menu can be displayed during a
  transition and the settling rebuild always lands on a closed menu.
  (Linux instead shows a disabled status row — ksni tolerates swaps on a
  displayed menu via snapshot + menu-watcher re-export — and Plasma pops
  non-empty menus, making the lock explicit there.)
- **tray-icon 0.28 has no notification/balloon API** — hence `notify-rust`
  (which shares the zbus 5.x already in-tree via ksni, low marginal cost).
- **tao pulled GTK at runtime — RESOLVED**: tao's Linux event loop is
  GTK-based and `gtk = "0.19"` is an **unconditional** Linux dep of tao (not
  behind any feature), so `default-features = false` could not drop it.
  Resolution: tao is now a **Windows-only** dep (purely the Win32 message
  pump tray-icon's hidden window needs); the Linux main loop is a
  channel-based loop over tray-icon(ksni) + muda, which are fully
  self-contained. `ldd` on the Linux binary shows only libc/libgcc_s —
  packaging no longer needs GTK. **The Windows path is verified in CI**
  (there is no Windows target on the dev machine).
- **The `libappindicator` tray-icon backend never registers with tao's event
  loop** (it needs a GTK main loop tao doesn't run) — use the **ksni**
  feature (D-Bus/SNI), which is what this crate does.
- **The `windows` crates pulled by `open` / `notify-rust` are
  `cfg(windows)`-only** — they are never compiled on Linux, so they do not
  violate the project's no-raw-Win32-FFI rule (our code does no raw Win32
  FFI itself). Verified via `cargo tree -i windows` (empty on Linux).
- **SIGTERM handling is intentionally skipped**: `PR_SET_PDEATHSIG` already
  makes the kernel signal the server when the tray dies, so explicit signal
  handling adds no orphan-prevention value.
- **Windows binaries are GUI-subsystem, not console**: `src/main.rs` carries
  `#![cfg_attr(windows, windows_subsystem = "windows")]`, so the exe never
  pops a console window (manual start or autostart) and closing a stray
  console can't kill the tray. The server child already spawns with
  `CREATE_NO_WINDOW` (`server.rs`), so it shows no window either. Headless
  subcommands (`status`/`start`/`stop`) still work from a terminal — stdout
  and exit codes are inherited.
