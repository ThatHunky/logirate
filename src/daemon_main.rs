//! Entry point of logirated; the service itself differs per system.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg_attr(windows, path = "daemon.rs")]
#[cfg_attr(target_os = "linux", path = "daemon_linux.rs")]
mod daemon;

fn main() {
    daemon::main()
}
