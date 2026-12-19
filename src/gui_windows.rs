//! The Windows side of the logirate window: fonts, login setting and the background service.

use eframe::egui;
use logirate::foreground::running_exes;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

const NO_WINDOW: u32 = 0x0800_0000;
const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
pub const APPS_HINT: &str = r"cs2.exe, valorant*.exe, D:\Games\*";
pub const APPS_HELP: &str = r"comma-separated exe names; * and ? work; a pattern with \ matches the full path.";

/// True if another logirate window is open; that one is brought to the front.
pub fn already_open() -> bool {
    let mutex_name: Vec<u16> = r"Local\logirate-gui-single-instance".encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
        windows_sys::Win32::System::Threading::CreateMutexW(std::ptr::null(), 0, mutex_name.as_ptr());
        if GetLastError() != ERROR_ALREADY_EXISTS {
            return false;
        }
    }
    if let Some(hwnd) = logirate::foreground::app_window("logirate-gui.exe") {
        logirate::foreground::bring_to_front(hwnd);
    }
    true
}

/// The primary monitor's work area (without the taskbar) in logical pixels, as window sizes use.
pub fn work_area() -> (f32, f32) {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::UI::HiDpi::GetDpiForSystem;
    use windows_sys::Win32::UI::WindowsAndMessaging::{SPI_GETWORKAREA, SystemParametersInfoW};
    let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    let ok = unsafe { SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut r as *mut RECT as *mut _, 0) } != 0;
    // Both answers are in the same units: physical if this process is DPI aware, scaled if not.
    let scale = unsafe { GetDpiForSystem() }.max(96) as f32 / 96.0;
    if !ok || r.right <= r.left || r.bottom <= r.top {
        return (f32::MAX, f32::MAX);
    }
    ((r.right - r.left) as f32 / scale, (r.bottom - r.top) as f32 / scale)
}

/// Segoe UI, as in the rest of Windows: regular and semibold.
pub fn fonts() -> (Option<egui::FontData>, Option<egui::FontData>) {
    let dir = PathBuf::from(std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into())).join("Fonts");
    let read = |file: &str| std::fs::read(dir.join(file)).ok().map(egui::FontData::from_owned);
    (read("segoeui.ttf"), read("seguisb.ttf"))
}

/// Local time minus UTC, in seconds (daylight saving included).
pub fn utc_offset_secs() -> i64 {
    use windows_sys::Win32::Foundation::SYSTEMTIME;
    use windows_sys::Win32::System::SystemInformation::{GetLocalTime, GetSystemTime};
    let (mut local, mut utc): (SYSTEMTIME, SYSTEMTIME) = unsafe { (std::mem::zeroed(), std::mem::zeroed()) };
    unsafe {
        GetLocalTime(&mut local);
        GetSystemTime(&mut utc);
    }
    let secs = |t: &SYSTEMTIME| (t.wHour as i64 * 60 + t.wMinute as i64) * 60;
    let mut diff = secs(&local) - secs(&utc);
    if local.wDay != utc.wDay {
        // Crossed midnight: the local day is ahead (east of UTC) or behind.
        diff += if (local.wYear, local.wMonth, local.wDay) > (utc.wYear, utc.wMonth, utc.wDay) { 86_400 } else { -86_400 };
    }
    diff
}

fn exe_dir() -> PathBuf {
    std::env::current_exe().ok().and_then(|p| p.parent().map(PathBuf::from)).unwrap_or_default()
}

fn daemon_path() -> PathBuf {
    exe_dir().join("logirated.exe")
}

pub fn start_service() -> Result<(), String> {
    Command::new(daemon_path())
        .creation_flags(NO_WINDOW)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Couldn't start {}: {e}", daemon_path().display()))
}

/// Asks the service to close (it resets the mouse itself); force-kills it if it doesn't go.
pub fn stop_service() -> Result<(), String> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, PostMessageW, WM_CLOSE};
    let class: Vec<u16> = "logirated-window".encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let hwnd = FindWindowW(class.as_ptr(), std::ptr::null());
        if !hwnd.is_null() {
            PostMessageW(hwnd, WM_CLOSE, 0, 0);
        }
    }
    for _ in 0..30 {
        if !running_exes().contains("logirated.exe") {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    match Command::new("taskkill").args(["/IM", "logirated.exe", "/F"]).creation_flags(NO_WINDOW).status() {
        Ok(s) if s.success() => Ok(()),
        // It may have closed by itself just before.
        _ if !running_exes().contains("logirated.exe") => Ok(()),
        _ => Err("Couldn't stop the service".into()),
    }
}

pub fn autostart_enabled() -> bool {
    Command::new("reg")
        .args(["query", RUN_KEY, "/v", "logirate"])
        .creation_flags(NO_WINDOW)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

pub fn set_autostart(on: bool) -> Result<(), String> {
    let status = if on {
        let value = format!("\"{}\"", daemon_path().display());
        Command::new("reg").args(["add", RUN_KEY, "/v", "logirate", "/t", "REG_SZ", "/d", &value, "/f"]).creation_flags(NO_WINDOW).status()
    } else {
        Command::new("reg").args(["delete", RUN_KEY, "/v", "logirate", "/f"]).creation_flags(NO_WINDOW).status()
    };
    match status {
        Ok(s) if s.success() => Ok(()),
        _ => Err("Couldn't change the login setting".into()),
    }
}

pub fn read_log_tail(lines: usize) -> String {
    match std::fs::read_to_string(logirate::paths::log_file()) {
        Ok(text) => {
            let all: Vec<&str> = text.lines().collect();
            all[all.len().saturating_sub(lines)..].join("\n")
        }
        Err(_) => String::new(),
    }
}
