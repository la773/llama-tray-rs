# llama-tray

A system tray icon for [llama-server](https://github.com/ggml-org/llama.cpp)
(Linux and Windows, Rust). This is a from-scratch port of the PySide6 app
[llama-tray](https://github.com/la773/llama-tray) — config-compatible, so
it is a drop-in replacement — that goes beyond the original: a transitional
busy state (blue icon, menu locked while the server
starts/stops), non-blocking stop, icons sharp at any display scaling, a
single-instance guard, and panic-isolated polling.

![running icon](assets/icon-running.png) ![stopped icon](assets/icon-stopped.png) ![busy icon](assets/icon-busy.png)

- 🟢 Green "AI" icon — server running
- 🔴 Red "AI" icon — server stopped
- 🔵 Blue "AI" icon — server starting/stopping (menu and left click
  briefly locked until the state settles)
- Hover tooltip shows status details:
  - busy vs. idle (`running, responding…` while a generation is running)
  - KV-cache (context) usage in percent
- Right-click menu:
  - Model, context usage, and uptime info rows (only while running)
  - Start/stop the server (the app runs your configured command as a
    child process and terminates it on stop)
  - Open the chat in the browser
  - Open the server log (live tail in a terminal)
  - Quit (also stops the server, since the app owns the process)
- Left click also opens the chat
- Headless control for scripts: `llama-tray status` / `start` / `stop`

On Windows the icons ship as multi-resolution ICO files and render sharp
at any display scaling; on Linux they are high-resolution PNGs that the
tray scales cleanly.

The same mechanism works on Linux and Windows — no systemd, no service
name. You just tell the app which command starts your server. On Linux the
binary is standalone (it links only libc) and uses ~7 MB RSS; the server
process dies with the tray app.

## Requirements

- `llama-server` on your PATH, or its full path in the config
- Linux: a terminal emulator for "Open logs" — konsole,
  gnome-terminal, xfce4-terminal, kitty, alacritty, xterm, or
  `x-terminal-emulator` (the first one found is used)
- Windows: Windows Terminal (`wt`) or PowerShell for "Open logs"

## Install

Each release provides a bundle per platform with the binary, a
ready-to-edit config, the docs, and autostart helpers — no installer, no
runtime dependencies. Download the bundle for your platform from the
[latest release](https://github.com/la773/llama-tray-rs/releases), then
follow the steps below.

### Windows

1. Download `llama-tray-windows-x86_64.zip` from the latest release and
   extract it to a permanent folder (e.g. `C:\llama-tray\`). Extraction
   creates a `llama-tray` folder containing `llama-tray.exe`, a
   ready-to-edit `llama-tray.ini`, the README, and the autostart helper
   scripts — there is no installer and nothing else to install.
2. Edit `llama-tray.ini` in that folder (see
   [Configuration](#configuration)) and set `command` to the command that
   starts your server.
3. Double-click `llama-tray.exe`.
4. If Windows shows "Windows protected your PC" (SmartScreen), click
   "More info", then "Run anyway". The app is not code-signed, so this
   warning is expected.
5. A red, green, or blue "AI" icon appears in the tray near the clock;
   right-click it for the menu.

The app runs as a Windows GUI application: no console window appears on
launch (manually or via autostart), and the server it starts never pops up
its own window either.

To start the app automatically at login, run `enable-autostart.bat` from
the folder — it creates a shortcut in the Windows Startup folder
(`shell:startup`) pointing at `llama-tray.exe`.
`disable-autostart.bat` removes it again.

### Linux

From a release — `llama-tray-linux-x86_64.tar.gz` contains the
standalone binary, a ready-to-edit config, the desktop file for autostart,
and the docs:

```bash
tar xzf llama-tray-linux-x86_64.tar.gz
chmod +x llama-tray/llama-tray
mkdir -p ~/.local/bin
mv llama-tray/llama-tray ~/.local/bin/
llama-tray
```

Then edit the `llama-tray.ini` from the bundle (see
[Configuration](#configuration)) and set `command` — move it to
`~/.config/llama-tray/llama-tray.ini`, since the binary now lives in
`~/.local/bin` on its own. A red, green, or blue "AI" icon appears in
the tray.
`~/.local/bin` is on the PATH by default on most distros.

Autostart via the provided desktop file — copy it into your autostart
directory:

```bash
mkdir -p ~/.config/autostart
cp llama-tray/llama-tray.desktop ~/.config/autostart/
```

On KDE Plasma, autostart entries are processed by systemd's XDG autostart
generator, which resolves `Exec=` against system paths only — not
`~/.local/bin`. If your binary lives in `~/.local/bin`, point the desktop
file at it absolutely:

```bash
sed -i "s|^Exec=.*|Exec=$HOME/.local/bin/llama-tray|" \
    ~/.config/autostart/llama-tray.desktop
```

### From source

Requires a Rust toolchain (1.85+, edition 2024). No system libraries are
needed on Linux — the build is pure Rust:

```bash
cargo build --release
# binary: target/release/llama-tray
```

## Configuration

Everything lives in a single `llama-tray.ini`. The app looks for it in
this order (first existing file wins; a missing file is fine):

1. `$LLAMA_TRAY_CONFIG`
2. next to the app (the `.exe`'s directory, or the checkout's directory)
3. the user config directory:
   - Linux: `~/.config/llama-tray/llama-tray.ini`
   - Windows: `%APPDATA%\llama-tray\llama-tray.ini`

See [`packaging/llama-tray.ini`](packaging/llama-tray.ini) for a template
(the release bundles ship a copy of it):

```ini
[server]
command = llama-server -m ~/models/Qwen3-14B-Q8_K_M.gguf --port 8080
```

Only `command` is required — it's the command line that starts your
server, exactly as you would type it in a terminal. `~` and `$VARS` are
expanded; quotes are handled on both platforms (Windows paths with
backslashes work as-is).

| Key       | Default                                      | Description                      |
| --------- | -------------------------------------------- | -------------------------------- |
| `command` | *(empty — "Start" does nothing without it)*  | Command that starts llama-server |
| `url`     | `http://127.0.0.1:8080/`                     | Base URL of the server           |
| `log`     | `~/.local/state/llama-tray/llama-server.log` | Where server output is logged    |

On Windows the default log file is
`%LOCALAPPDATA%\llama-tray\llama-server.log`.

Environment variables override the file:

| Variable            | Overrides        |
| ------------------- | ---------------- |
| `LLAMA_SERVER_CMD`  | `command`        |
| `LLAMA_SERVER_URL`  | `url`            |
| `LLAMA_LOG_FILE`    | `log`            |
| `LLAMA_TRAY_CONFIG` | config file path |

## Command line

Next to the tray app, the binary offers headless control for scripting
and health checks:

```bash
llama-tray status   # exit 0 while the server answers, 1 when stopped
llama-tray start    # start the server detached, record its PID
llama-tray stop     # stop the server started by `start` (via PID file)
```

`start`/`stop` are independent of a running tray instance; they use the
same config and log file.

## How it works

The server status is polled every 3 seconds in a background worker
thread, so the tray menu stays responsive even while the server is slow
to answer or unreachable:

- `GET <url>/health` — running state and busy/idle
  (503 with `"no slot available"` means busy)
- `GET <url>/metrics` — KV-cache usage (`llama_kv_self_usage_ratio`;
  older llama.cpp versions may not expose it, then it is simply omitted)
- `GET <url>/props` — model name and context size
  (`default_generation_settings.n_ctx`), fetched once after the server
  starts

"Start" launches `command` as a child process of the app, appending its
output to the log file; "Open logs" live-tails that file (`tail -f` in
the first available terminal emulator on Linux — konsole,
gnome-terminal, xfce4-terminal, kitty, alacritty, xterm, or
`x-terminal-emulator`; `Get-Content -Wait` in Windows
Terminal/PowerShell on Windows). If the log file is missing or no
terminal is found, the app reports an error (desktop notification +
stderr) instead of failing silently. "Stop" and "Quit" terminate the
tracked process (with its whole process tree on Windows, via `taskkill`).
Stop is non-blocking: the kill signal *and* the teardown/reap both run on
a background thread — `taskkill` itself can take seconds on a GPU-heavy
server — so the tray never freezes: the icon turns blue while the stop is
in flight and flips to red as soon as the server stops responding to the
health probe. Uptime is measured from the moment the app started the
server.

After pressing Start or Stop, the app shows a blue "busy" icon while the
server comes up or tears down, and the tooltip says `starting…` /
`stopping…`. The menu is locked while the transition runs and left click
is disabled, so nothing can be activated mid-transition: on Linux the menu
shows a single disabled status row ("Server is starting…" / "Server is
stopping…") instead of the usual items, on Windows the menu is detached
entirely (status events are dispatched inside the menu's modal loop, so a
displayed placeholder could be destroyed by the settling rebuild). The
lock always lifts — the busy state resolves as soon as the health probe
confirms the new state, or after a safety timeout if the server never
answers.

If llama-server is already running when the app starts (e.g. you started
it yourself), it still shows as running — but the app didn't start it, so
it cannot stop it.

Reliability details: only one tray instance can run at a time (a lock
file in the config dir guards against duplicates); the polling thread is
panic-isolated so a bug there never kills the tray; on Linux the server
receives a death signal from the kernel if the tray dies, so no orphaned
servers are left behind.

## Tests

The library logic (config, command line, status parsing, process control)
is unit-tested without a tray, display, or network — HTTP is mocked and
the tests run headless on both platforms:

```bash
cargo test
```

## Manual test checklist

Run through this after installing or changing anything tray-related:

- [ ] Tray icon appears (red "AI" circle) and the tooltip says
      `llama-server: stopped`
- [ ] Menu shows only Start / Open chat / Open logs / Quit while stopped
- [ ] `Start server` turns the icon blue with `llama-server: starting…`
      (menu and left click locked), then green with `running, responding…`
      and info rows (Model / Context / Uptime) once the server answers
- [ ] While a generation runs, the tooltip shows the context percentage
- [ ] Left click on the icon opens the chat in the browser
- [ ] `Open logs` tails the log file in a terminal
- [ ] `Stop server` turns the icon blue (`stopping…`), then red once the
      process stops answering the health probe; info rows disappear
- [ ] Killing the server externally flips the icon back to red without
      the app noticing a crash
- [ ] Starting a second tray instance exits with a clear message
- [ ] On Linux: killing the tray (`kill <pid>`) also kills the server
- [ ] Quit stops a running server and exits cleanly

## CI and releases

- `.github/workflows/ci.yml` runs `cargo fmt --check`,
  `cargo clippy --all-targets -- -D warnings`, and `cargo test` on
  Ubuntu and Windows on every push and pull request, plus `cargo audit`
  and `cargo deny check` for dependency security/licenses.
- `.github/workflows/release.yml` builds both platforms on version tags
  (`v*`), packages one bundle per platform
  (`llama-tray-windows-x86_64.zip`,
  `llama-tray-linux-x86_64.tar.gz`, each with a `.sha256` sidecar),
  and attaches them to a draft GitHub Release. The release notes are
  the matching `CHANGELOG.md` section for the tag (falling back to
  GitHub's generated notes if the tag has no section).

## License

MIT — see [LICENSE](LICENSE). © la773.
