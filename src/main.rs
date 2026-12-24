//! Thin binary entry point for `llama-tray`.
//!
//! The binary is a thin shell: with no subcommand it runs the tray app
//! ([`tray`]); the `status` / `start` / `stop` subcommands give headless
//! control for scripting and testing. All real logic lives in the
//! library crate, which is unit-testable without a tray or network.

// Build as a Windows GUI app (no console subsystem): launching the exe —
// manually or via the autostart helper — must not pop a console window,
// and closing a stray console must not kill the tray. Inert on Linux.
// The server child already spawns with CREATE_NO_WINDOW (see the `server`
// module), so it never shows its own console either. Headless subcommands
// still work from a terminal: stdout and exit codes are inherited.
#![cfg_attr(windows, windows_subsystem = "windows")]

use std::path::{Path, PathBuf};

use clap::{Parser, Subcommand};

use llama_tray::server::{kill_pid, read_pid_file, write_pid_file};
use llama_tray::status::HttpClient;
use llama_tray::{Config, Health, ProcessServer, check_health, cmdline::resolve_command, lock};

mod tray;

/// System tray app for the llama.cpp server (Linux + Windows).
#[derive(Parser)]
#[command(version, about)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Print whether the server is running.
    ///
    /// Exits 0 when the server is up (running or busy), 1 when stopped, so
    /// it can be used directly in scripts and health checks.
    Status,
    /// Start the server headlessly, detached, and record its PID.
    ///
    /// Refuses to double-start when the health endpoint already answers.
    Start,
    /// Stop the headless server started by `start` (via its PID file).
    Stop,
}

fn main() {
    let cli = Cli::parse();
    match cli.command {
        // Default: run the tray. `tray::run` blocks until the user quits
        // (tao's `run` returns `!`); it returns `Err` only if the tray or
        // event loop cannot be built.
        None => {
            // Single-instance guard first: a second instance
            // exits immediately, before loading config or building the
            // tray. The guard is held for the process lifetime (released
            // on drop when this scope ends after the user quits).
            let _guard = acquire_instance_lock();
            let config = Config::load();
            emit_warnings(&config);
            if let Err(err) = tray::run(config) {
                eprintln!("llama-tray: {err}");
                std::process::exit(1);
            }
        }
        Some(Command::Status) => std::process::exit(run_status()),
        Some(Command::Start) => std::process::exit(run_start()),
        Some(Command::Stop) => std::process::exit(run_stop()),
    }
}

/// `llama-tray status`: probe the health endpoint and print the result.
fn run_status() -> i32 {
    let config = Config::load();
    emit_warnings(&config);
    let http = HttpClient::new();
    match check_health(&http, &config.health_url()) {
        Health::Running => {
            println!("running");
            0
        }
        Health::Busy => {
            println!("running (busy)");
            0
        }
        Health::Stopped => {
            println!("stopped");
            1
        }
    }
}

/// `llama-tray start`: spawn the configured server, detached, and record
/// its PID so `stop` can find it.
fn run_start() -> i32 {
    let config = Config::load();
    emit_warnings(&config);

    // Already up? Don't double-start (parity with the Python app's start()).
    let http = HttpClient::new();
    if check_health(&http, &config.health_url()) != Health::Stopped {
        eprintln!("llama-tray: server already running at {}", config.url);
        return 1;
    }

    let argv = match resolve_command(&config.command) {
        Ok(argv) => argv,
        Err(err) => {
            eprintln!("llama-tray: {err}");
            return 1;
        }
    };

    let mut server = ProcessServer::new(config.log.clone());
    if let Err(err) = server.start(&argv) {
        eprintln!("llama-tray: {err}");
        return 1;
    }

    // The child is detached: dropping `server` (and this process exiting)
    // orphans it rather than killing it, so it keeps serving and logging.
    let pid_path = pid_file_path(&config);
    match server.pid() {
        Some(pid) => {
            if let Err(err) = write_pid_file(&pid_path, pid) {
                eprintln!(
                    "llama-tray: started (pid {pid}) but could not write PID file {}: {err}",
                    pid_path.display()
                );
            } else {
                println!("started (pid {pid})");
            }
        }
        None => println!("started"),
    }
    0
}

/// `llama-tray stop`: terminate the headless server recorded in the PID
/// file. Servers started externally (or by the tray) are out of scope.
fn run_stop() -> i32 {
    let config = Config::load();
    emit_warnings(&config);
    let pid_path = pid_file_path(&config);

    let Some(pid) = read_pid_file(&pid_path) else {
        eprintln!(
            "llama-tray: no headless server to stop (no PID file at {})",
            pid_path.display()
        );
        return 1;
    };

    match kill_pid(pid) {
        Ok(true) => {
            let _ = std::fs::remove_file(&pid_path);
            println!("stopped (pid {pid})");
            0
        }
        Ok(false) => {
            let _ = std::fs::remove_file(&pid_path);
            eprintln!("llama-tray: pid {pid} not running (stale PID file removed)");
            1
        }
        Err(err) => {
            let _ = std::fs::remove_file(&pid_path);
            eprintln!("llama-tray: could not signal pid {pid}: {err}");
            1
        }
    }
}

/// Acquire the single-instance lock, exiting the process if another
/// instance already holds it.
///
/// Returns the lock guard, which the caller must hold for the process
/// lifetime (dropping it releases the lock). Returns `None` only when the
/// platform exposes no config directory — then no guard is installed and
/// the app still runs(degrades gracefully rather than blocking).
fn acquire_instance_lock() -> Option<std::fs::File> {
    let path = lock::lock_path()?;
    match lock::acquire(&path) {
        Ok(file) => Some(file),
        Err(err) => {
            eprintln!("llama-tray: {err}");
            std::process::exit(1);
        }
    }
}

/// Print config warnings to stderr — never silent.
fn emit_warnings(config: &Config) {
    for warning in &config.warnings {
        eprintln!("llama-tray: {warning}");
    }
}

/// PID file for the headless server, kept next to the log file.
fn pid_file_path(config: &Config) -> PathBuf {
    config
        .log
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("server.pid")
}
