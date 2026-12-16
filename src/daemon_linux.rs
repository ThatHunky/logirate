//! logirated on Linux: the watcher as a systemd user service. Logs to stdout, i.e. the journal.
//!
//! On SIGTERM (service stopped, logging out, shutting down) it hands the mouse back to its
//! onboard profile first, so it never leaves the mouse stuck at a game's rate.
//! It also owns the tray icon (battery level, current rate, open / quit).

use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
use signal_hook::iterator::Signals;
use std::fs::{File, TryLockError};
use std::io::Write;

fn log(msg: &str) {
    // Not println!: that would panic if the output is closed.
    let _ = writeln!(std::io::stdout(), "{msg}");
}

pub fn main() {
    // One instance per user session. The lock is held until the process ends.
    let dir = logirate::paths::runtime_dir();
    let _ = std::fs::create_dir_all(&dir);
    let lock = File::create(dir.join("logirated.lock"));
    match lock.as_ref().map(File::try_lock) {
        Ok(Err(TryLockError::WouldBlock)) => {
            eprintln!("logirated is already running");
            std::process::exit(1);
        }
        Ok(_) => {}
        Err(e) => log(&format!("can't create a lock file in {}: {e}", dir.display())),
    }

    let mut signals = match Signals::new([SIGTERM, SIGINT, SIGHUP]) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("can't listen for signals: {e}");
            std::process::exit(1);
        }
    };
    std::thread::spawn(|| {
        // Without the watcher the service is useless: exit so systemd restarts it.
        let _ = std::panic::catch_unwind(|| logirate::watch::run(&mut log));
        std::process::exit(1);
    });
    std::thread::spawn(|| logirate::tray::run(&mut log));
    if signals.forever().next().is_some() {
        logirate::watch::shutdown(&mut log);
    }
}
