//! What the user is doing: the foreground window's process and title, and the running processes.

use std::collections::HashSet;
use windows_sys::Win32::Foundation::{BOOL, CloseHandle, HWND, INVALID_HANDLE_VALUE, LPARAM};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GW_OWNER, GetForegroundWindow, GetWindow, GetWindowTextW, GetWindowThreadProcessId, IsIconic,
    IsWindowVisible, SW_RESTORE, SetForegroundWindow, ShowWindow,
};

#[derive(Debug, Default, Clone)]
pub struct Foreground {
    /// Lower-case full path, e.g. `c:\program files (x86)\steam\...\cs2.exe`.
    pub path: String,
    /// Lower-case file name, e.g. `cs2.exe`.
    pub exe: String,
    /// Lower-case window title.
    pub title: String,
}

pub fn foreground() -> Option<Foreground> {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == 0 {
            return None;
        }
        let mut title = [0u16; 512];
        let tlen = GetWindowTextW(hwnd, title.as_mut_ptr(), title.len() as i32).max(0) as usize;

        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return None;
        }
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(process, 0, buf.as_mut_ptr(), &mut len);
        CloseHandle(process);
        if ok == 0 {
            return None;
        }
        let path = String::from_utf16_lossy(&buf[..len as usize]).to_lowercase();
        let exe = path.rsplit('\\').next().unwrap_or_default().to_string();
        Some(Foreground { path, exe, title: String::from_utf16_lossy(&title[..tlen]).to_lowercase() })
    }
}

/// Lower-case file names of all running processes.
pub fn running_exes() -> HashSet<String> {
    processes().into_iter().map(|(_, exe)| exe).collect()
}

/// The running programs to offer for new rules, sorted.
pub fn running_apps() -> Vec<String> {
    let mut apps: Vec<String> = running_exes().into_iter().filter(|p| p.ends_with(".exe")).collect();
    apps.sort();
    apps
}

/// (process id, lower-case file name) of every running process.
fn processes() -> Vec<(u32, String)> {
    let mut out = Vec::new();
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return out;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut ok = Process32FirstW(snap, &mut entry);
        while ok != 0 {
            let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
            out.push((entry.th32ProcessID, String::from_utf16_lossy(&entry.szExeFile[..len]).to_lowercase()));
            ok = Process32NextW(snap, &mut entry);
        }
        CloseHandle(snap);
    }
    out
}

/// A visible top-level window of another process running `exe` (lower-case file name).
pub fn app_window(exe: &str) -> Option<HWND> {
    struct Search {
        pids: Vec<u32>,
        found: HWND,
    }
    unsafe extern "system" fn each(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let s = unsafe { &mut *(lparam as *mut Search) };
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
        if s.pids.contains(&pid) && unsafe { IsWindowVisible(hwnd) != 0 && GetWindow(hwnd, GW_OWNER).is_null() } {
            s.found = hwnd;
            return 0;
        }
        1
    }
    let me = std::process::id();
    let pids: Vec<u32> = processes().into_iter().filter(|(pid, e)| e == exe && *pid != me).map(|(pid, _)| pid).collect();
    if pids.is_empty() {
        return None;
    }
    let mut search = Search { pids, found: std::ptr::null_mut() };
    unsafe { EnumWindows(Some(each), &mut search as *mut Search as LPARAM) };
    (!search.found.is_null()).then_some(search.found)
}

/// Restores a window if minimized and brings it to the front.
// `hwnd` is an opaque window handle, only passed on to Windows.
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub fn bring_to_front(hwnd: HWND) {
    unsafe {
        if IsIconic(hwnd) != 0 {
            ShowWindow(hwnd, SW_RESTORE);
        }
        SetForegroundWindow(hwnd);
    }
}
