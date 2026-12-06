//! logirated.exe: the watcher without a console window, for autostart.
//!
//! It owns a hidden window so it can be asked to close (by the logirate window, the
//! installer, or Windows signing out / shutting down). On close it hands the mouse back
//! to its onboard profile first, so it never leaves the mouse stuck at a game's rate.
//! The same window owns the tray icon (battery level, current rate, open / quit).
#![windows_subsystem = "windows"]

use logirate::tray::{CMD_OPEN, CMD_QUIT, Tray, WM_TRAY};
use std::cell::RefCell;
use std::io::Write;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering};
use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_SYSTEM_AWARE, SetProcessDpiAwarenessContext};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    ASFW_ANY, AllowSetForegroundWindow, CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, MSG,
    PostMessageW, RegisterClassW, RegisterWindowMessageW, SetTimer, TranslateMessage, WM_CLOSE, WM_CONTEXTMENU,
    WM_ENDSESSION, WM_LBUTTONUP, WM_QUERYENDSESSION, WM_RBUTTONUP, WM_TIMER, WNDCLASSW,
};

const MAX_LOG: u64 = 1024 * 1024;
/// Window class the logirate window looks for to ask the service to stop.
pub const WINDOW_CLASS: &str = "logirated-window";

static LOG_PATH: OnceLock<PathBuf> = OnceLock::new();
/// Sent to every window when Explorer (and so the taskbar) restarts.
static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);
const TRAY_TIMER: usize = 1;

thread_local! {
    static TRAY: RefCell<Option<Tray>> = const { RefCell::new(None) };
}

/// Runs `f` on the tray icon. Shell calls can deliver messages to this window while they run;
/// such a nested call is skipped (the next timer tick catches up) instead of panicking.
fn with_tray(f: impl FnOnce(&mut Tray)) {
    TRAY.with(|t| {
        if let Ok(mut tray) = t.try_borrow_mut()
            && let Some(tray) = tray.as_mut()
        {
            f(tray)
        }
    });
}

fn stop() -> ! {
    with_tray(|t| t.remove());
    logirate::watch::shutdown(&mut log);
    std::process::exit(0);
}

/// Brings the logirate window to the front, or starts it.
fn open_gui() {
    if let Some(hwnd) = logirate::foreground::app_window("logirate-gui.exe") {
        logirate::foreground::bring_to_front(hwnd);
        return;
    }
    let exe = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("logirate-gui.exe")));
    let Some(exe) = exe else { return };
    unsafe { AllowSetForegroundWindow(ASFW_ANY) };
    if let Err(e) = std::process::Command::new(&exe).creation_flags(0x0800_0000).spawn() {
        log(&format!("couldn't start {}: {e}", exe.display()));
    }
}

fn log(msg: &str) {
    let Some(path) = LOG_PATH.get() else { return };
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let line = format!("[{:02}:{:02}:{:02} UTC] {msg}\n", secs / 3600 % 24, secs / 60 % 60, secs % 60);
    let written = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .and_then(|mut f| f.write_all(line.as_bytes()));
    if let Err(e) = written {
        // Leave a trace somewhere if the real log can't be written.
        let fallback = std::env::temp_dir().join("logirated-error.txt");
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(fallback) {
            let _ = writeln!(f, "can't write {}: {e}; message was: {msg}", path.display());
        }
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_CLOSE => stop(),
        WM_QUERYENDSESSION => 1,
        WM_ENDSESSION if wparam != 0 => stop(),
        WM_TIMER if wparam == TRAY_TIMER => {
            let status = logirate::watch::status();
            with_tray(|t| {
                let before = t.shown();
                t.update(&status);
                if t.shown() != before {
                    log(if t.shown() { "tray icon shown" } else { "tray icon lost, retrying" });
                }
            });
            0
        }
        WM_TRAY => {
            match lparam as u32 {
                WM_LBUTTONUP => open_gui(),
                WM_RBUTTONUP | WM_CONTEXTMENU => {
                    // The menu runs its own message loop: don't hold the tray while it's open.
                    match logirate::tray::menu(hwnd, &logirate::watch::status()) {
                        CMD_OPEN => open_gui(),
                        CMD_QUIT => unsafe {
                            PostMessageW(hwnd, WM_CLOSE, 0, 0);
                        },
                        _ => {}
                    }
                }
                _ => {}
            }
            0
        }
        m if m != 0 && m == TASKBAR_CREATED.load(Ordering::Relaxed) => {
            let status = logirate::watch::status();
            with_tray(|t| {
                t.reset();
                t.update(&status);
                log(if t.shown() { "taskbar restarted: tray icon back" } else { "taskbar restarted: tray icon not back yet, retrying" });
            });
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn main() {
    std::panic::set_hook(Box::new(|info| log(&format!("crash: {}", info.to_string().replace('\n', " ")))));
    // Crisp tray icon at the screen's scaling instead of a blurry upscaled 16x16.
    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_SYSTEM_AWARE) };
    // One instance per user session.
    let mutex_name = wide("Local\\logirated-single-instance");
    unsafe {
        CreateMutexW(std::ptr::null(), 0, mutex_name.as_ptr());
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return;
        }
    }

    let dir = logirate::paths::data_dir();
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("logirate.log");
    if std::fs::metadata(&path).map(|m| m.len() > MAX_LOG).unwrap_or(false) {
        let _ = std::fs::rename(&path, dir.join("logirate.old.log"));
    }
    let _ = LOG_PATH.set(path);

    std::thread::spawn(|| logirate::watch::run(&mut log));

    unsafe {
        let class = wide(WINDOW_CLASS);
        let instance = GetModuleHandleW(std::ptr::null());
        let mut wc: WNDCLASSW = std::mem::zeroed();
        wc.lpfnWndProc = Some(window_proc);
        wc.hInstance = instance;
        wc.lpszClassName = class.as_ptr();
        RegisterClassW(&wc);
        // A real (never shown) top-level window: installers and taskkill-style tools only
        // send WM_CLOSE to top-level windows, not to message-only ones.
        let title = wide("logirate service");
        let hwnd = CreateWindowExW(0, class.as_ptr(), title.as_ptr(), 0, 0, 0, 0, 0, std::ptr::null_mut(), std::ptr::null_mut(), instance, std::ptr::null());

        TASKBAR_CREATED.store(RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()), Ordering::Relaxed);
        let mut tray = Tray::new(hwnd);
        tray.update(&logirate::watch::status());
        log(if tray.shown() { "tray icon shown" } else { "no taskbar yet, will add the tray icon when it's there" });
        TRAY.with(|t| *t.borrow_mut() = Some(tray));
        SetTimer(hwnd, TRAY_TIMER, 2000, None);

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
