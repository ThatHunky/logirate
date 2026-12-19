//! The Linux side of the logirate window: fonts and the systemd user service.

use eframe::egui;
use std::fs::{File, TryLockError};
use std::process::{Command, Stdio};

const SERVICE: &str = "logirate.service";
pub const APPS_HINT: &str = "cs2, game*.exe";
pub const APPS_HELP: &str = "comma-separated program names, or the .exe name for Windows games; * and ? work.";

/// True if another logirate window is open; that one is brought to the front.
pub fn already_open() -> bool {
    let dir = logirate::paths::runtime_dir();
    let _ = std::fs::create_dir_all(&dir);
    let Ok(lock) = File::create(dir.join("logirate-gui.lock")) else { return false };
    if let Err(TryLockError::WouldBlock) = lock.try_lock() {
        raise_window();
        return true;
    }
    // Held until the window closes.
    std::mem::forget(lock);
    false
}

/// Wayland doesn't let a program raise its own window, so KWin is asked to do it.
/// On other desktops nothing happens.
fn raise_window() {
    const SCRIPT: &str = r#"for (const w of workspace.windowList()) {
    if (w.desktopFileName == "logirate") {
        w.minimized = false;
        workspace.activeWindow = w;
    }
}
"#;
    const NAME: &str = "logirate-raise";
    let path = logirate::paths::runtime_dir().join("raise.js");
    if std::fs::write(&path, SCRIPT).is_err() {
        return;
    }
    let call = |object: &str, interface: &str, args: &[&str]| -> Option<String> {
        let out = Command::new("busctl")
            .args(["--user", "call", "org.kde.KWin", object, interface])
            .args(args)
            .stderr(Stdio::null())
            .output()
            .ok()?;
        out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
    };
    let scripting = "org.kde.kwin.Scripting";
    if let Some(id) = call("/Scripting", scripting, &["loadScript", "ss", &path.to_string_lossy(), NAME]) {
        // The answer looks like "i 3".
        let id = id.trim_start_matches("i ");
        call(&format!("/Scripting/Script{id}"), "org.kde.kwin.Script", &["run"]);
        call("/Scripting", scripting, &["unloadScript", "s", NAME]);
    }
    let _ = std::fs::remove_file(path);
}

/// Unknown on Wayland; the window manager keeps the window on the screen.
pub fn work_area() -> (f32, f32) {
    (f32::MAX, f32::MAX)
}

/// The system's sans-serif font: regular and semibold.
pub fn fonts() -> (Option<egui::FontData>, Option<egui::FontData>) {
    let find = |pattern: &str| {
        let out = Command::new("fc-match").args(["-f", "%{index}\n%{file}", pattern]).output().ok()?;
        let text = String::from_utf8(out.stdout).ok()?;
        let (index, file) = text.split_once('\n')?;
        let mut data = egui::FontData::from_owned(std::fs::read(file).ok()?);
        // The upper bits select a variant of a variable font.
        data.index = index.parse::<u32>().ok()? & 0xffff;
        Some(data)
    };
    (find("sans-serif"), find("sans-serif:semibold"))
}

/// Local time minus UTC, in seconds (daylight saving included).
pub fn utc_offset_secs() -> i64 {
    unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&now, &mut tm).is_null() { 0 } else { tm.tm_gmtoff }
    }
}

fn systemctl(args: &[&str]) -> Result<(), String> {
    let out = Command::new("systemctl").arg("--user").args(args).output().map_err(|e| format!("systemctl: {e}"))?;
    if out.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&out.stderr).trim().to_string()) }
}

pub fn start_service() -> Result<(), String> {
    systemctl(&["start", SERVICE]).map_err(|e| format!("Couldn't start the service: {e}"))
}

/// Stops the service; it resets the mouse itself.
pub fn stop_service() -> Result<(), String> {
    systemctl(&["stop", SERVICE]).map_err(|e| format!("Couldn't stop the service: {e}"))?;
    if logirate::foreground::running_exes().contains("logirated") {
        return Err("logirated is still running: it was started outside the service. Stop it where you started it.".into());
    }
    Ok(())
}

pub fn autostart_enabled() -> bool {
    systemctl(&["is-enabled", "--quiet", SERVICE]).is_ok()
}

pub fn set_autostart(on: bool) -> Result<(), String> {
    systemctl(&[if on { "enable" } else { "disable" }, SERVICE]).map_err(|e| format!("Couldn't change the login setting: {e}"))
}

/// The service's last messages from the journal, as "[10:13:25 UTC] message" like the Windows log.
pub fn read_log_tail(lines: usize) -> String {
    let out = Command::new("journalctl")
        .args(["--user", "--quiet", "--no-pager", "-o", "short-unix", "-t", "logirated", "-n", &lines.to_string()])
        .stderr(Stdio::null())
        .output();
    let Ok(out) = out else { return String::new() };
    String::from_utf8_lossy(&out.stdout).lines().filter_map(log_line).collect::<Vec<_>>().join("\n")
}

/// Converts "1797438029.123456 host logirated[123]: message".
fn log_line(line: &str) -> Option<String> {
    let (head, message) = line.split_once("]: ")?;
    let secs: u64 = head.split('.').next()?.trim().parse().ok()?;
    Some(format!("[{:02}:{:02}:{:02} UTC] {message}", secs / 3600 % 24, secs / 60 % 60, secs % 60))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn journal_lines() {
        let line = "1797438029.123456 pc logirated[123]: -> 8000 Hz  [rule CS2]";
        assert_eq!(log_line(line).unwrap(), "[16:20:29 UTC] -> 8000 Hz  [rule CS2]");
        assert_eq!(log_line("-- Boot 1234 --"), None);
    }
}
