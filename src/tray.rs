//! Tray app: the main thread owns the tray icon and
//! menu, while a poll thread probes the server and pushes [`StatusUpdate`]s.
//!
//! Event delivery is platform-split:
//!
//! - **Linux**: tray-icon's ksni backend runs standalone (its own D-Bus
//!   threads); tray, menu, and status events flow through one
//!   `std::sync::mpsc` channel that the main loop blocks on. No tao, no
//!   GTK at runtime — the binary only links libdbus.
//! - **Windows**: tray-icon's Win32 backend creates a hidden window and
//!   needs a message pump on the thread that created it; tao's event loop
//!   provides exactly that. tao is a Windows-only dependency purely for
//!   the pump (see Cargo.toml).
//!
//! Both paths share [`TrayApp`] (state + actions) and the poll thread; only
//! the message transport differs. The full menu and actions:
//! a single **toggle** item (Start ↔ Stop server, parity with the Python
//! app), Open chat, Open logs, Quit; info rows (model / context / uptime)
//! are shown only while running and the menu is rebuilt on
//! running↔stopped transitions. Errors are never silent: they go to
//! a desktop balloon **and** stderr.

use std::error::Error;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread::JoinHandle;
use std::time::Duration;

#[cfg(windows)]
use tao::event::Event;
#[cfg(windows)]
use tao::event_loop::{ControlFlow, EventLoop, EventLoopBuilder, EventLoopProxy};

use tray_icon::menu::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use llama_tray::cmdline::resolve_command;
use llama_tray::{
    Config, Health, HttpClient, ModelInfo, ProcessServer, StatusUpdate, check_health,
    fetch_kv_usage, fetch_model_info, logs, notify,
};

/// Messages delivered to the main loop(data path).
///
/// tray-icon's global handlers forward tray/menu events into this enum;
/// the poll thread pushes status snapshots. The transport differs per
/// platform (see [`MainSender`]), the messages do not.
enum ChannelMsg {
    /// Status pushed by the poll thread.
    Status(StatusUpdate),
    /// Tray icon click, forwarded from [`TrayIconEvent`]'s handler.
    Tray(TrayIconEvent),
    /// Menu item activation, forwarded from [`MenuEvent`]'s handler.
    Menu(MenuEvent),
}

/// Handle for delivering [`ChannelMsg`]s to the main loop.
///
/// Unix: an `mpsc::Sender` the main loop blocks on. Windows: tao's
/// `EventLoopProxy`, which wakes the Win32 message pump. `Clone` so the
/// tray/menu event handlers and the poll thread can each hold one.
#[derive(Clone)]
struct MainSender {
    #[cfg(unix)]
    tx: Sender<ChannelMsg>,
    #[cfg(windows)]
    proxy: EventLoopProxy<ChannelMsg>,
}

impl MainSender {
    /// Deliver one message; returns `false` once the main loop is gone.
    fn send(&self, msg: ChannelMsg) -> bool {
        #[cfg(unix)]
        {
            self.tx.send(msg).is_ok()
        }
        #[cfg(windows)]
        {
            self.proxy.send_event(msg).is_ok()
        }
    }
}

/// Stable menu-item ids. Event routing matches on these, so they
/// must stay constant across menu rebuilds.
const ID_MODEL: &str = "model";
const ID_CONTEXT: &str = "context";
const ID_UPTIME: &str = "uptime";
const ID_TOGGLE: &str = "toggle";
const ID_CHAT: &str = "chat";
const ID_LOGS: &str = "logs";
const ID_QUIT: &str = "quit";

/// Committed 2× tray icons: 128×128 PNGs generated from the SVG
/// sources in `assets/` by `assets/generate-icons.sh` (rsvg-convert),
/// embedded at compile time.
const RUNNING_ICON_PNG: &[u8] = include_bytes!("../assets/icon-running.png");
const STOPPED_ICON_PNG: &[u8] = include_bytes!("../assets/icon-stopped.png");

/// Poll interval(parity with Python `POLL_INTERVAL_MS = 3000`).
const POLL_INTERVAL: Duration = Duration::from_secs(3);

/// Signals to the poll thread(data path).
///
/// A single channel carries both the periodic wake and the stop signal;
/// `recv_timeout` supplies the 3 s interval, so no `select!` (and no
/// crossbeam dependency) is needed.
enum Wake {
    /// Re-poll now (after a start/stop toggle), parity with Python's
    /// `QTimer.singleShot(1500, refresh_status)`.
    Repoll,
    /// Quit: stop polling and let the thread exit.
    Stop,
}

/// Handles to the menu items whose state the app updates in place.
///
/// The three info rows exist only while the server is running (hidden
/// when stopped); `None` otherwise. Action items are always present.
struct MenuItems {
    model: Option<MenuItem>,
    context: Option<MenuItem>,
    uptime: Option<MenuItem>,
    toggle: MenuItem,
    chat: MenuItem,
    logs: MenuItem,
    quit: MenuItem,
}

/// The tray application state, owned by the main loop.
struct TrayApp {
    tray: TrayIcon,
    items: MenuItems,
    running_icon: Icon,
    stopped_icon: Icon,
    config: Config,
    server: ProcessServer,
    /// Last known running state, for transition detection.
    was_running: bool,
    /// Wakes the poll thread after a toggle.
    wake_tx: Sender<Wake>,
    /// Join handle of the detached poll thread, for graceful drain on quit.
    poll_handle: Option<JoinHandle<()>>,
}

/// Run the tray. Blocks until the user quits; returns `Err` only if the
/// tray or the icons cannot be built.
pub fn run(config: Config) -> Result<(), Box<dyn Error>> {
    // Platform-specific main-loop transport: Unix blocks on a
    // channel; Windows runs tao's event loop as the Win32 message pump.
    #[cfg(unix)]
    let (main_tx, main_rx) = channel::<ChannelMsg>();
    #[cfg(windows)]
    let event_loop = EventLoopBuilder::<ChannelMsg>::with_user_event().build();

    #[cfg(unix)]
    let sender = MainSender { tx: main_tx };
    #[cfg(windows)]
    let sender = MainSender {
        proxy: event_loop.create_proxy(),
    };

    // Forward tray-icon events into the main loop; sending fails only once
    // the loop is gone, and then there is nothing left to notify.
    TrayIconEvent::set_event_handler(Some({
        let sender = sender.clone();
        move |event: TrayIconEvent| {
            sender.send(ChannelMsg::Tray(event));
        }
    }));
    MenuEvent::set_event_handler(Some(Arc::new({
        let sender = sender.clone();
        move |event: MenuEvent| {
            sender.send(ChannelMsg::Menu(event));
        }
    })));

    // Poll thread + wake channel.
    let (wake_tx, wake_rx) = channel::<Wake>();
    let poll_handle = spawn_poll_thread(sender.clone(), config.clone(), wake_rx);

    // Initial menu: stopped state (info rows hidden), parity with the
    // Python app's initial `running = False`.
    let stopped_icon = icon_from_png(STOPPED_ICON_PNG)?;
    let (menu, items) = build_menu(false)?;
    let tray = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip("llama-server: stopped")
        .with_icon(stopped_icon.clone())
        .build()?;

    // Build the server handle before `config` is moved into the app.
    let server = ProcessServer::new(config.log.clone());
    // `app` is moved into the platform loop, which owns the mutation of
    // the app state (icon/menu/tooltip) across events.
    let app = TrayApp {
        tray,
        items,
        running_icon: icon_from_png(RUNNING_ICON_PNG)?,
        stopped_icon,
        config,
        server,
        was_running: false,
        wake_tx,
        poll_handle,
    };

    eprintln!("llama-tray: tray up; poll thread probes the server every 3 s");

    #[cfg(unix)]
    run_loop(app, &main_rx);
    #[cfg(windows)]
    run_loop(app, event_loop);
    Ok(())
}

impl TrayApp {
    /// Apply one status update: swap icon + rebuild menu on a
    /// running↔stopped transition, update tooltip, toggle text, and the
    /// info rows. Mirrors the Python app's `_apply_status()`.
    fn on_status(&mut self, update: &StatusUpdate) {
        if update.running != self.was_running {
            self.was_running = update.running;
            // Transition: rebuild the menu (show/hide info rows) and swap
            // the icon(rebuild only on transitions, not every poll).
            let (menu, items) = match build_menu(update.running) {
                Ok(built) => built,
                Err(err) => {
                    notify::report("menu rebuild failed", &err.to_string());
                    return;
                }
            };
            self.items = items;
            self.tray.set_menu(Some(Box::new(menu)));
            let icon = if update.running {
                &self.running_icon
            } else {
                &self.stopped_icon
            };
            if let Err(err) = self.tray.set_icon(Some(icon.clone())) {
                notify::report("tray icon update failed", &err.to_string());
            }
        }

        // Tooltip (every update): stopped / responding… / Context NN%.
        if let Err(err) = self.tray.set_tooltip(Some(tooltip_for(update))) {
            notify::report("tooltip update failed", &err.to_string());
        }

        // Toggle text reflects the running state (parity: _apply_status).
        self.items.toggle.set_text(if update.running {
            "Stop server"
        } else {
            "Start server"
        });

        // Info rows only exist (and only update) while running.
        if update.running {
            if let Some(model) = &self.items.model {
                model.set_text(model_text(update));
            }
            if let Some(context) = &self.items.context {
                context.set_text(context_text(update));
            }
            if let Some(uptime) = &self.items.uptime {
                uptime.set_text(uptime_text(&mut self.server));
            }
        }
    }

    /// Dispatch a menu activation by id; returns `true` when the
    /// app should quit.
    fn on_menu(&mut self, menu_event: &MenuEvent) -> bool {
        if menu_event.id == *self.items.quit.id() {
            self.quit();
            return true;
        }
        if menu_event.id == *self.items.toggle.id() {
            self.toggle_server();
        } else if menu_event.id == *self.items.chat.id() {
            self.open_chat();
        } else if menu_event.id == *self.items.logs.id() {
            self.open_logs();
        }
        // Info rows are disabled (display-only); no action for their ids.
        false
    }

    /// Start or stop the server (parity: `toggle_server`). A single toggle
    /// item flips between the two; after either, the poll thread re-checks
    /// status so the menu/icon catch up quickly.
    fn toggle_server(&mut self) {
        if self.was_running {
            self.server.stop();
        } else {
            let argv = match resolve_command(&self.config.command) {
                Ok(argv) => argv,
                Err(err) => {
                    notify::report("cannot start server", &err.to_string());
                    return;
                }
            };
            if let Err(err) = self.server.start(&argv) {
                notify::report("failed to start server", &err.to_string());
                return;
            }
        }
        // Re-check status promptly (parity: singleShot(1500, refresh)).
        let _ = self.wake_tx.send(Wake::Repoll);
    }

    /// Open the server URL in the default browser (parity: `open_chat`).
    fn open_chat(&self) {
        if let Err(err) = open::that(&self.config.url) {
            notify::report("cannot open chat", &format!("{}: {err}", self.config.url));
        }
    }

    /// Live-tail the server log in a terminal (parity: `open_logs`).
    fn open_logs(&self) {
        if let Err(err) = logs::open_logs(&self.config.log) {
            notify::report("cannot open logs", &err);
        }
    }

    /// Quit: stop the server we own, drain the in-flight poll (≤2 s), and
    /// hide the icon (parity: `quit`, graceful shutdown).
    fn quit(&mut self) {
        // Stop the server and await the reap (bounded by the kill grace) so
        // it is fully down before we exit — a clean shutdown, not fire-and-
        // forget. The toggle path deliberately does *not* join, so a slow
        // teardown never freezes the menu.
        if let Some(reaper) = self.server.stop() {
            let _ = reaper.join();
        }
        // Signal the poll thread to stop, then drain it (it finishes its
        // current probe within the HTTP timeout, ≤ ~1.5 s, so the join is
        // bounded well under the 2 s budget).
        let _ = self.wake_tx.send(Wake::Stop);
        if let Some(handle) = self.poll_handle.take() {
            let _ = handle.join();
        }
        // Hide the icon so it does not linger in the tray after exit
        // (best-effort; the process is exiting regardless).
        let _ = self.tray.set_icon(None);
    }
}

/// Build a context menu for the given running state.
///
/// Running: model / context / uptime (disabled, display-only) → separator →
/// toggle → chat → logs → separator → quit. Stopped: the same minus the
/// info rows. Returns the menu and handles to its items for in-place
/// updates.
fn build_menu(running: bool) -> Result<(Menu, MenuItems), Box<dyn Error>> {
    let menu = Menu::new();
    let toggle_text = if running {
        "Stop server"
    } else {
        "Start server"
    };
    let toggle = MenuItem::with_id(MenuId::new(ID_TOGGLE), toggle_text, true, None);
    let chat = MenuItem::with_id(MenuId::new(ID_CHAT), "Open chat", true, None);
    let logs = MenuItem::with_id(MenuId::new(ID_LOGS), "Open logs", true, None);
    let quit = MenuItem::with_id(MenuId::new(ID_QUIT), "Quit", true, None);

    let items = if running {
        // Info rows are disabled (display-only), parity with Python
        // `setEnabled(False)`.
        let model = MenuItem::with_id(MenuId::new(ID_MODEL), "Model: unknown", false, None);
        let context = MenuItem::with_id(MenuId::new(ID_CONTEXT), "Context: unknown", false, None);
        let uptime = MenuItem::with_id(MenuId::new(ID_UPTIME), "Uptime: unknown", false, None);
        menu.append_items(&[
            &model,
            &context,
            &uptime,
            &PredefinedMenuItem::separator(),
            &toggle,
            &chat,
            &logs,
            &PredefinedMenuItem::separator(),
            &quit,
        ])?;
        MenuItems {
            model: Some(model),
            context: Some(context),
            uptime: Some(uptime),
            toggle,
            chat,
            logs,
            quit,
        }
    } else {
        menu.append_items(&[
            &toggle,
            &chat,
            &logs,
            &PredefinedMenuItem::separator(),
            &quit,
        ])?;
        MenuItems {
            model: None,
            context: None,
            uptime: None,
            toggle,
            chat,
            logs,
            quit,
        }
    };
    Ok((menu, items))
}

/// Tooltip text for one status: stopped / responding… / Context NN%.
fn tooltip_for(update: &StatusUpdate) -> String {
    if !update.running {
        return "llama-server: stopped".to_string();
    }
    if update.busy {
        return "llama-server: running, responding…".to_string();
    }
    match update.kv_usage {
        Some(kv) => format!("llama-server: running · Context {:.0}%", kv * 100.0),
        None => "llama-server: running".to_string(),
    }
}

/// "Model: …" row text(parity with Python `_update_info_rows`).
fn model_text(update: &StatusUpdate) -> String {
    match &update.model {
        Some(model) => format!("Model: {}", model.name),
        None => "Model: unknown".to_string(),
    }
}

/// "Context: …" row text: KV usage %, else `n_ctx` tokens, else
/// unknown (parity with Python `_update_info_rows`).
fn context_text(update: &StatusUpdate) -> String {
    if let Some(kv) = update.kv_usage {
        return format!("Context: {:.0}%", kv * 100.0);
    }
    match update.model.as_ref().and_then(|m| m.n_ctx) {
        Some(n_ctx) => format!("Context: {n_ctx} tok"),
        None => "Context: unknown".to_string(),
    }
}

/// "Uptime: …" row text. Uptime is measured from when *this app*
/// started the server; an externally started server has no uptime and shows
/// "unknown" (parity with Python `uptime_s` / `_start_mono`).
fn uptime_text(server: &mut ProcessServer) -> String {
    match server.uptime_s() {
        Some(secs) => format!("Uptime: {}", llama_tray::status::format_uptime(secs)),
        None => "Uptime: unknown".to_string(),
    }
}

/// Decode an embedded PNG icon into the RGBA buffer
/// [`Icon::from_rgba`] wants.
///
/// The committed icons are 8-bit RGBA PNGs; this validates the decoded
/// format so a swapped asset fails loudly instead of producing a silently
/// wrong icon.
fn icon_from_png(png: &[u8]) -> Result<Icon, Box<dyn Error>> {
    let mut reader = png::Decoder::new(std::io::Cursor::new(png))
        .read_info()
        .map_err(|err| format!("PNG header invalid: {err}"))?;
    let Some(size) = reader.output_buffer_size() else {
        return Err("PNG output buffer size overflow".into());
    };
    let mut rgba = vec![0u8; size];
    let info = reader
        .next_frame(&mut rgba)
        .map_err(|err| format!("PNG decode failed: {err}"))?;
    if info.color_type != png::ColorType::Rgba || info.bit_depth != png::BitDepth::Eight {
        return Err(format!(
            "unexpected PNG format: {:?} {:?}",
            info.color_type, info.bit_depth
        )
        .into());
    }
    Icon::from_rgba(rgba, info.width, info.height)
        .map_err(|err| format!("icon dimensions invalid: {err}").into())
}

/// Spawn the poll thread. Returns its join handle so quit can drain
/// it. The thread is panic-isolated: a panic here must not
/// kill the tray.
fn spawn_poll_thread(
    sender: MainSender,
    config: Config,
    wake_rx: Receiver<Wake>,
) -> Option<JoinHandle<()>> {
    let spawned = std::thread::Builder::new()
        .name("llama-tray-poll".to_string())
        .spawn(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                poll_loop(&sender, &config, &wake_rx);
            }));
            if result.is_err() {
                eprintln!("llama-tray: poll thread panicked; tray keeps running");
            }
        });
    match spawned {
        Ok(handle) => Some(handle),
        Err(err) => {
            eprintln!("llama-tray: failed to spawn poll thread: {err}");
            None
        }
    }
}

/// The poll loop(parity with Python `_PollWorker`): probe health
/// every [`POLL_INTERVAL`], fetch KV only while running, and fetch model
/// info only on the stopped→running transition. Polls immediately on start
/// (so the initial state lands fast), then wakes early on [`Wake::Repoll`]
/// and exits on [`Wake::Stop`]. The model is retained across polls and
/// reset when the server stops.
fn poll_loop(sender: &MainSender, config: &Config, wake_rx: &Receiver<Wake>) {
    let http = HttpClient::new();
    let mut was_running = false;
    let mut model: Option<ModelInfo> = None;
    loop {
        let health = check_health(&http, &config.health_url());
        let running = health != Health::Stopped;
        let busy = health == Health::Busy;

        let kv_usage = if running {
            fetch_kv_usage(&http, &config.metrics_url())
        } else {
            None
        };

        if running && !was_running {
            model = fetch_model_info(&http, &config.props_url());
        } else if !running {
            model = None;
        }

        let update = StatusUpdate {
            running,
            busy,
            kv_usage,
            model: model.clone(),
        };
        // Sending fails only once the main loop is gone; then we're done.
        if !sender.send(ChannelMsg::Status(update)) {
            break;
        }
        was_running = running;

        // Wait for the next interval, an early re-poll, or the stop signal.
        match wake_rx.recv_timeout(POLL_INTERVAL) {
            // Explicit stop, or the sender is gone (app quitting): stop
            // polling. An early re-poll or the interval elapsing: loop.
            Ok(Wake::Stop) | Err(RecvTimeoutError::Disconnected) => break,
            Ok(Wake::Repoll) | Err(RecvTimeoutError::Timeout) => {}
        }
    }
}

/// Unix main loop: block on the channel until quit.
#[cfg(unix)]
fn run_loop(mut app: TrayApp, rx: &Receiver<ChannelMsg>) {
    while let Ok(msg) = rx.recv() {
        let quit = match msg {
            ChannelMsg::Status(update) => {
                app.on_status(&update);
                false
            }
            ChannelMsg::Menu(menu_event) => app.on_menu(&menu_event),
            ChannelMsg::Tray(TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            }) => {
                // Left click also opens the chat (parity: on_activated).
                app.open_chat();
                false
            }
            ChannelMsg::Tray(_) => false,
        };
        if quit {
            break;
        }
    }
}

/// Windows main loop: tao's event loop, which doubles as the Win32 message
/// pump tray-icon's hidden window needs.
#[cfg(windows)]
fn run_loop(mut app: TrayApp, event_loop: EventLoop<ChannelMsg>) {
    event_loop.run(move |event, _elwt, control_flow| {
        // tao's default is Poll (busy-spin); park between events instead.
        *control_flow = ControlFlow::Wait;
        let quit = match event {
            Event::UserEvent(ChannelMsg::Status(update)) => {
                app.on_status(&update);
                false
            }
            Event::UserEvent(ChannelMsg::Menu(menu_event)) => app.on_menu(&menu_event),
            Event::UserEvent(ChannelMsg::Tray(TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            })) => {
                // Left click also opens the chat (parity: on_activated).
                app.open_chat();
                false
            }
            _ => false,
        };
        if quit {
            *control_flow = ControlFlow::Exit;
        }
    })
}
