//! The tray icon of logirated.exe: the mouse's battery as a number, a tooltip with the current
//! rate, and a menu to open the logirate window or stop.

use crate::config::Target;
use crate::hidpp::{Battery, Charging};
use crate::watch::Status;
use std::time::Duration;
use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    ANTIALIASED_QUALITY, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CLIP_DEFAULT_PRECIS, CreateBitmap, CreateCompatibleDC,
    CreateDIBSection, CreateFontW, DEFAULT_CHARSET, DEFAULT_PITCH, DIB_RGB_COLORS, DT_CENTER, DT_NOCLIP, DT_SINGLELINE,
    DT_VCENTER, DeleteDC, DeleteObject, DrawTextW, FW_BOLD, GdiFlush, HBITMAP, HGDIOBJ, OUT_DEFAULT_PRECIS,
    SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CopyIcon, CreateIconIndirect, CreatePopupMenu, DestroyIcon, DestroyMenu, GetCursorPos, GetSystemMetrics, HICON,
    ICONINFO, IDI_APPLICATION, IMAGE_ICON, LR_DEFAULTCOLOR, LoadIconW, LoadImageW, MF_GRAYED, MF_SEPARATOR, MF_STRING,
    PostMessageW, SM_CXSMICON, SetForegroundWindow, SetMenuDefaultItem, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON,
    TrackPopupMenu, WM_APP, WM_NULL,
};

/// The message the tray icon sends to the service window.
pub const WM_TRAY: u32 = WM_APP + 1;
const ID: u32 = 1;
pub const CMD_OPEN: usize = 1;
pub const CMD_QUIT: usize = 2;

pub struct Tray {
    hwnd: HWND,
    added: bool,
    shown: String,
    icon: HICON,
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Copies `s` into a fixed UTF-16 buffer, cut to fit with a terminating zero.
fn fill(buf: &mut [u16], s: &str) {
    let units: Vec<u16> = s.encode_utf16().take(buf.len() - 1).collect();
    buf[..units.len()].copy_from_slice(&units);
    buf[units.len()] = 0;
}

impl Tray {
    pub fn new(hwnd: HWND) -> Self {
        Tray { hwnd, added: false, shown: String::new(), icon: std::ptr::null_mut() }
    }

    fn data(&self) -> NOTIFYICONDATAW {
        let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
        nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = self.hwnd;
        nid.uID = ID;
        nid
    }

    /// Explorer restarted: the icon is gone and has to be added again.
    pub fn reset(&mut self) {
        self.added = false;
        self.shown.clear();
    }

    /// Shows `status`; does nothing if nothing visible changed. Adding retries on every call,
    /// since at login the service can start before the taskbar exists.
    pub fn update(&mut self, status: &Status) {
        let light = light_taskbar();
        let tip = tooltip(status);
        let look = battery_look(status, light);
        let key = format!("{tip}|{look:?}");
        if self.added && key == self.shown {
            return;
        }
        let icon = match &look {
            Some((text, rgb)) => number_icon(text, *rgb),
            None => std::ptr::null_mut(),
        };
        let icon = if icon.is_null() { app_icon() } else { icon };

        let mut nid = self.data();
        nid.uFlags = NIF_ICON | NIF_TIP | NIF_MESSAGE;
        nid.uCallbackMessage = WM_TRAY;
        nid.hIcon = icon;
        fill(&mut nid.szTip, &tip);
        // TaskbarCreated also comes when the icon still exists (e.g. a display DPI change):
        // then adding fails and modifying works, so always try both.
        let (first, second) = if self.added { (NIM_MODIFY, NIM_ADD) } else { (NIM_ADD, NIM_MODIFY) };
        let ok = unsafe { Shell_NotifyIconW(first, &nid) != 0 || Shell_NotifyIconW(second, &nid) != 0 };
        if ok {
            if !self.icon.is_null() {
                unsafe { DestroyIcon(self.icon) };
            }
            self.icon = icon;
            self.added = true;
            self.shown = key;
        } else {
            unsafe { DestroyIcon(icon) };
            self.added = false;
        }
    }

    /// True once the taskbar has the icon.
    pub fn shown(&self) -> bool {
        self.added
    }

    pub fn remove(&mut self) {
        if self.added {
            unsafe { Shell_NotifyIconW(NIM_DELETE, &self.data()) };
            self.added = false;
        }
    }

}

/// Shows the right-click menu; returns the chosen command (0 for none).
// `hwnd` is an opaque window handle, only passed on to Windows.
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub fn menu(hwnd: HWND, status: &Status) -> usize {
    unsafe {
        let menu = CreatePopupMenu();
        let battery = wide(&battery_line(status));
        AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, battery.as_ptr());
        let rate = wide(&rate_line(status));
        AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, rate.as_ptr());
        AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
        let open = wide("Open logirate");
        AppendMenuW(menu, MF_STRING, CMD_OPEN, open.as_ptr());
        let quit = wide("Quit (mouse back to its own profile)");
        AppendMenuW(menu, MF_STRING, CMD_QUIT, quit.as_ptr());
        SetMenuDefaultItem(menu, CMD_OPEN as u32, 0);

        let mut pt = POINT { x: 0, y: 0 };
        GetCursorPos(&mut pt);
        // Without these two the menu doesn't close when clicking elsewhere.
        SetForegroundWindow(hwnd);
        let cmd = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
            pt.x,
            pt.y,
            0,
            hwnd,
            std::ptr::null(),
        );
        PostMessageW(hwnd, WM_NULL, 0, 0);
        DestroyMenu(menu);
        cmd.max(0) as usize
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        self.remove();
    }
}

fn ago(d: Duration) -> String {
    match d.as_secs() / 60 {
        0 => "just now".into(),
        1 => "1 min ago".into(),
        m if m < 120 => format!("{m} min ago"),
        m => format!("{} h ago", m / 60),
    }
}

fn battery_line(s: &Status) -> String {
    match (&s.battery, &s.mouse) {
        (Some((b, at)), _) if s.unreachable => format!("Battery {b} (mouse asleep, read {})", ago(at.elapsed())),
        (Some((b, _)), _) => format!("Battery {b}"),
        (None, Some(_)) if s.unreachable => "Mouse asleep or off".into(),
        (None, Some(_)) => "Battery not reported by this mouse".into(),
        (None, None) => "Mouse not found".into(),
    }
}

fn rate_line(s: &Status) -> String {
    match s.applied {
        Some(Target::Onboard) => format!("Onboard profile ({})", s.why),
        Some(t) => format!("{t} ({})", s.why),
        None => "Not controlling the mouse right now".into(),
    }
}

fn tooltip(s: &Status) -> String {
    let name = s.mouse.as_deref().unwrap_or("logirate");
    format!("{name}\n{}\n{}", battery_line(s), rate_line(s))
}

/// The number to draw and its colour, or `None` for the plain app icon.
fn battery_look(s: &Status, light: bool) -> Option<(String, (u8, u8, u8))> {
    let (b, _) = s.battery.as_ref()?;
    let rgb = match (b, light) {
        _ if s.unreachable => (128, 128, 128),
        (Battery { charging: Charging::Error, .. }, false) => (255, 99, 90),
        (Battery { charging: Charging::Error, .. }, true) => (196, 43, 28),
        (Battery { charging: Charging::Charging | Charging::Full, .. }, false) => (108, 203, 95),
        (Battery { charging: Charging::Charging | Charging::Full, .. }, true) => (16, 124, 16),
        (b, false) if b.percent <= 10 && b.is_low() => (255, 99, 90),
        (b, true) if b.percent <= 10 && b.is_low() => (196, 43, 28),
        (b, false) if b.is_low() => (252, 185, 0),
        (b, true) if b.is_low() => (170, 100, 0),
        (_, false) => (255, 255, 255),
        (_, true) => (28, 28, 28),
    };
    Some((b.percent.to_string(), rgb))
}

/// True when the taskbar uses the light theme (dark text is needed there).
fn light_taskbar() -> bool {
    let key = wide(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    let name = wide("SystemUsesLightTheme");
    let mut value = 0u32;
    let mut size = 4u32;
    let err = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            &mut value as *mut u32 as *mut _,
            &mut size,
        )
    };
    err == 0 && value != 0
}

fn app_icon() -> HICON {
    unsafe {
        let size = GetSystemMetrics(SM_CXSMICON);
        // winresource embeds the .ico as icon resource 1.
        let icon = LoadImageW(GetModuleHandleW(std::ptr::null()), 1 as _, IMAGE_ICON, size, size, LR_DEFAULTCOLOR);
        // An owned copy: the stock icon is shared and must never be destroyed.
        if icon.is_null() { CopyIcon(LoadIconW(std::ptr::null_mut(), IDI_APPLICATION)) } else { icon }
    }
}

fn dib(dc: *mut core::ffi::c_void, w: i32, h: i32) -> (HBITMAP, *mut u32) {
    unsafe {
        let mut bmi: BITMAPINFO = std::mem::zeroed();
        bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = w;
        bmi.bmiHeader.biHeight = -h; // top-down
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB;
        let mut bits = std::ptr::null_mut();
        let bmp = CreateDIBSection(dc, &bmi, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
        (bmp, bits as *mut u32)
    }
}

/// A small-icon-sized icon showing `text` as big as fits, in `rgb`, on a transparent background.
pub fn number_icon(text: &str, (r, g, b): (u8, u8, u8)) -> HICON {
    unsafe {
        let size = GetSystemMetrics(SM_CXSMICON).max(16);
        // Draw white text on black on a tall canvas, then use the brightness as alpha and
        // centre the glyphs' actual pixels (font metrics leave uneven space above and below).
        let (cw, ch) = (size * 2, size * 2);
        let dc = CreateCompatibleDC(std::ptr::null_mut());
        let (canvas, px) = dib(dc, cw, ch);
        if canvas.is_null() {
            DeleteDC(dc);
            return std::ptr::null_mut();
        }
        let old_bmp = SelectObject(dc, canvas);
        SetBkMode(dc, TRANSPARENT as _);
        SetTextColor(dc, 0x00FF_FFFF);
        let mut wtext: Vec<u16> = text.encode_utf16().collect();
        let face = wide("Segoe UI");
        let mut font: HGDIOBJ = std::ptr::null_mut();
        let mut old_font: HGDIOBJ = std::ptr::null_mut();
        let canvas_px = std::slice::from_raw_parts_mut(px, (cw * ch) as usize);
        let (mut x0, mut x1, mut y0, mut y1) = (0, -1, 0, -1);
        // The biggest bold font whose drawn pixels fit the icon.
        for em in (size / 2..=size * 5 / 4).rev() {
            let f = CreateFontW(
                -em,
                0,
                0,
                0,
                FW_BOLD as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET as _,
                OUT_DEFAULT_PRECIS as _,
                CLIP_DEFAULT_PRECIS as _,
                ANTIALIASED_QUALITY as _,
                DEFAULT_PITCH as _,
                face.as_ptr(),
            );
            let prev = SelectObject(dc, f);
            if old_font.is_null() {
                old_font = prev;
            } else {
                DeleteObject(prev);
            }
            font = f;
            canvas_px.fill(0);
            let mut rect = RECT { left: 0, top: 0, right: cw, bottom: ch };
            DrawTextW(dc, wtext.as_mut_ptr(), wtext.len() as i32, &mut rect, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOCLIP);
            GdiFlush();
            (x0, x1, y0, y1) = (cw, -1, ch, -1);
            for y in 0..ch {
                for x in 0..cw {
                    if canvas_px[(y * cw + x) as usize] & 0xff00 != 0 {
                        (x0, x1, y0, y1) = (x0.min(x), x1.max(x), y0.min(y), y1.max(y));
                    }
                }
            }
            if x1 - x0 < size - 1 && y1 - y0 < size {
                break;
            }
        }
        let cover = |x: i32, y: i32| ((canvas_px[(y * cw + x) as usize] >> 8) & 0xff) as u8;

        let (icon_bmp, out) = dib(dc, size, size);
        let mut icon = std::ptr::null_mut();
        if !icon_bmp.is_null() && x1 >= 0 {
            let out = std::slice::from_raw_parts_mut(out, (size * size) as usize);
            let dx = (size - (x1 - x0 + 1)) / 2 - x0;
            let dy = (size - (y1 - y0 + 1)) / 2 - y0;
            for y in 0..size {
                for x in 0..size {
                    let (sx, sy) = (x - dx, y - dy);
                    let a = if (0..cw).contains(&sx) && (0..ch).contains(&sy) { cover(sx, sy) } else { 0 };
                    // BGRA, straight alpha.
                    out[(y * size + x) as usize] =
                        (a as u32) << 24 | (r as u32) << 16 | (g as u32) << 8 | b as u32;
                }
            }
            let mask_row = ((size + 15) / 16 * 2) as usize;
            let zeros = vec![0u8; mask_row * size as usize];
            let mask = CreateBitmap(size, size, 1, 1, zeros.as_ptr() as *const _);
            let info = ICONINFO { fIcon: 1, xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: icon_bmp };
            icon = CreateIconIndirect(&info);
            DeleteObject(mask);
        }

        SelectObject(dc, old_font);
        DeleteObject(font);
        SelectObject(dc, old_bmp);
        DeleteObject(canvas);
        if !icon_bmp.is_null() {
            DeleteObject(icon_bmp);
        }
        DeleteDC(dc);
        icon
    }
}
