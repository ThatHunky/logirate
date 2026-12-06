//! logirate-gui.exe: see the mouse, edit rules and manage the background service.
#![windows_subsystem = "windows"]

use eframe::egui::{
    self, Align, Color32, ComboBox, CornerRadius, FontFamily, FontId, Frame, Layout, Margin, RichText, Sense, Stroke,
    StrokeKind, TextEdit, Ui, vec2,
};
use logirate::config::{Config, Rule, Target, VALID_RATES, When};
use logirate::foreground::running_exes;
use logirate::hidpp::{Battery, Charging, Device, Mode};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

const NO_WINDOW: u32 = 0x0800_0000;
const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";

/// Colours. One accent; green / amber / red only carry meaning.
mod c {
    use eframe::egui::Color32;
    pub const BG: Color32 = Color32::from_rgb(0x14, 0x16, 0x1b);
    pub const CARD: Color32 = Color32::from_rgb(0x1c, 0x1f, 0x26);
    pub const RAISED: Color32 = Color32::from_rgb(0x23, 0x27, 0x30);
    pub const BORDER: Color32 = Color32::from_rgb(0x2b, 0x30, 0x3a);
    pub const INPUT: Color32 = Color32::from_rgb(0x11, 0x13, 0x17);
    pub const BUTTON: Color32 = Color32::from_rgb(0x2a, 0x2f, 0x39);
    pub const BUTTON_HOVER: Color32 = Color32::from_rgb(0x34, 0x3a, 0x46);
    pub const TEXT: Color32 = Color32::from_rgb(0xe8, 0xea, 0xef);
    pub const WEAK: Color32 = Color32::from_rgb(0x8e, 0x96, 0xa4);
    pub const ACCENT: Color32 = Color32::from_rgb(0x5b, 0x8c, 0xff);
    pub const GREEN: Color32 = Color32::from_rgb(0x3f, 0xb9, 0x7a);
    pub const AMBER: Color32 = Color32::from_rgb(0xf0, 0xa8, 0x30);
    pub const RED: Color32 = Color32::from_rgb(0xf0, 0x60, 0x5a);
}

const SEMIBOLD: &str = "semibold";

fn main() -> eframe::Result {
    // One window: a second start (Start menu, tray) brings the open one to the front.
    let mutex_name: Vec<u16> = r"Local\logirate-gui-single-instance".encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
        windows_sys::Win32::System::Threading::CreateMutexW(std::ptr::null(), 0, mutex_name.as_ptr());
        if GetLastError() == ERROR_ALREADY_EXISTS {
            if let Some(hwnd) = logirate::foreground::app_window("logirate-gui.exe") {
                logirate::foreground::bring_to_front(hwnd);
            }
            return Ok(());
        }
    }

    // Never bigger than the screen (e.g. 1366x768, or 1080p at 150%): the right column
    // scrolls, so a short window still works.
    let (work_w, work_h) = work_area();
    let size = [1180f32.min(work_w - 40.0), 820f32.min(work_h - 60.0)];
    let min = [980f32.min(size[0]), 560f32.min(size[1])];
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("logirate")
            .with_icon(Arc::new(
                eframe::icon_data::from_png_bytes(include_bytes!("../assets/logirate-256.png")).unwrap_or_default(),
            ))
            .with_inner_size(size)
            .with_min_inner_size(min),
        ..Default::default()
    };
    eframe::run_native(
        "logirate",
        options,
        Box::new(|cc| {
            setup_fonts(&cc.egui_ctx);
            setup_style(&cc.egui_ctx);
            Ok(Box::new(App::new()))
        }),
    )
}

/// The primary monitor's work area (without the taskbar) in logical pixels, as window sizes use.
fn work_area() -> (f32, f32) {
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

/// Segoe UI, as in the rest of Windows; egui's own fonts stay as fallbacks (symbols, emoji).
fn setup_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let dir = PathBuf::from(std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into())).join("Fonts");
    let mut add = |key: &str, file: &str| -> bool {
        match std::fs::read(dir.join(file)) {
            Ok(bytes) => {
                fonts.font_data.insert(key.into(), Arc::new(egui::FontData::from_owned(bytes)));
                true
            }
            Err(_) => false,
        }
    };
    let regular = add("segoe", "segoeui.ttf");
    let semibold = add("segoe-semibold", "seguisb.ttf");
    let base = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let mut proportional = base.clone();
    if regular {
        proportional.insert(0, "segoe".into());
    }
    let mut strong = base;
    if semibold {
        strong.insert(0, "segoe-semibold".into());
    } else if regular {
        strong.insert(0, "segoe".into());
    }
    fonts.families.insert(FontFamily::Proportional, proportional);
    fonts.families.insert(FontFamily::Name(SEMIBOLD.into()), strong);
    ctx.set_fonts(fonts);
}

fn setup_style(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    ctx.set_zoom_factor(1.15);
    ctx.all_styles_mut(|style| {
        use egui::TextStyle;
        style.text_styles = [
            (TextStyle::Heading, FontId::new(20.0, FontFamily::Name(SEMIBOLD.into()))),
            (TextStyle::Body, FontId::proportional(14.5)),
            (TextStyle::Button, FontId::proportional(14.5)),
            (TextStyle::Small, FontId::proportional(12.0)),
            (TextStyle::Monospace, FontId::monospace(12.5)),
        ]
        .into();
        let s = &mut style.spacing;
        s.item_spacing = vec2(10.0, 8.0);
        s.button_padding = vec2(12.0, 6.0);
        s.interact_size.y = 30.0;
        s.combo_height = 420.0;
        // A visible scrollbar whenever something overflows, so hidden content is obvious.
        s.scroll = egui::style::ScrollStyle::solid();

        let v = &mut style.visuals;
        *v = egui::Visuals::dark();
        v.panel_fill = c::BG;
        v.window_fill = c::CARD;
        v.extreme_bg_color = c::INPUT;
        v.faint_bg_color = c::RAISED;
        v.window_stroke = Stroke::new(1.0, c::BORDER);
        v.window_corner_radius = CornerRadius::same(10);
        v.menu_corner_radius = CornerRadius::same(8);
        v.hyperlink_color = c::ACCENT;
        v.selection.bg_fill = c::ACCENT.gamma_multiply(0.45);
        v.selection.stroke = Stroke::new(1.0, c::TEXT);
        v.text_cursor.stroke = Stroke::new(2.0, c::ACCENT);
        let w = &mut v.widgets;
        let radius = CornerRadius::same(7);
        w.noninteractive.bg_stroke = Stroke::new(1.0, c::BORDER);
        w.noninteractive.fg_stroke = Stroke::new(1.0, c::TEXT);
        w.noninteractive.corner_radius = radius;
        for (state, fill, border) in [
            (&mut w.inactive, c::BUTTON, Stroke::new(1.0, c::BORDER)),
            (&mut w.hovered, c::BUTTON_HOVER, Stroke::new(1.0, c::ACCENT.gamma_multiply(0.6))),
            (&mut w.active, c::BUTTON_HOVER, Stroke::new(1.0, c::ACCENT)),
            (&mut w.open, c::BUTTON_HOVER, Stroke::new(1.0, c::ACCENT.gamma_multiply(0.6))),
        ] {
            state.weak_bg_fill = fill;
            state.bg_fill = fill;
            state.bg_stroke = border;
            state.fg_stroke = Stroke::new(1.0, c::TEXT);
            state.corner_radius = radius;
            state.expansion = 0.0;
        }
    });
}

// ---- small building blocks ----

fn strong(text: impl Into<String>, size: f32) -> RichText {
    RichText::new(text).size(size).family(FontFamily::Name(SEMIBOLD.into())).color(c::TEXT)
}

fn weak(text: impl Into<String>) -> RichText {
    RichText::new(text).color(c::WEAK)
}

fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    Frame::new()
        .fill(c::CARD)
        .stroke(Stroke::new(1.0, c::BORDER))
        .corner_radius(12)
        .inner_margin(Margin::same(18))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

fn primary_button(ui: &mut Ui, enabled: bool, text: &str) -> egui::Response {
    let fill = if enabled { c::ACCENT } else { c::BUTTON };
    let label = RichText::new(text).color(if enabled { Color32::WHITE } else { c::WEAK });
    ui.add_enabled(enabled, egui::Button::new(label).fill(fill).stroke(Stroke::NONE))
}

fn icon_button(ui: &mut Ui, enabled: bool, icon: &str, tip: &str) -> bool {
    ui.add_enabled(enabled, egui::Button::new(RichText::new(icon).size(15.0)).min_size(vec2(32.0, 30.0)))
        .on_hover_text(tip)
        .clicked()
}

/// A square button with a drawn circular arrow, exactly centred; it spins while `busy`.
fn refresh_button(ui: &mut Ui, busy: bool) -> bool {
    let response = ui
        .add_enabled(!busy, egui::Button::new("").min_size(vec2(34.0, 32.0)))
        .on_hover_text("Read the mouse again")
        .on_disabled_hover_text("Reading the mouse…");
    let color = if busy { c::WEAK } else { c::TEXT };
    let spin = if busy {
        ui.ctx().request_repaint();
        ui.input(|i| i.time) as f32 * 7.0
    } else {
        0.0
    };
    let center = response.rect.center();
    let (radius, start, sweep) = (6.5_f32, -0.6 + spin, 4.9_f32);
    let at = |a: f32| center + vec2(a.cos(), a.sin()) * radius;
    let arc: Vec<egui::Pos2> = (0..=24).map(|k| at(start + sweep * k as f32 / 24.0)).collect();
    let p = ui.painter();
    p.add(egui::Shape::line(arc, Stroke::new(1.8, color)));
    // Arrowhead at the end of the arc, pointing along it (clockwise).
    let end = start + sweep;
    let (tip, along, out) = (at(end), vec2(-end.sin(), end.cos()), vec2(end.cos(), end.sin()));
    p.add(egui::Shape::convex_polygon(
        vec![tip + along * 3.2, tip - along * 1.6 + out * 3.4, tip - along * 1.6 - out * 3.4],
        color,
        Stroke::NONE,
    ));
    response.clicked()
}

/// A pill-shaped on/off switch.
fn toggle(ui: &mut Ui, on: &mut bool) -> egui::Response {
    let (rect, mut response) = ui.allocate_exact_size(vec2(40.0, 22.0), Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    let t = ui.ctx().animate_bool_responsive(response.id, *on);
    let fill = if *on { c::ACCENT } else { c::BUTTON_HOVER };
    let p = ui.painter();
    p.rect_filled(rect, 11.0, fill);
    let x = egui::lerp((rect.left() + 11.0)..=(rect.right() - 11.0), t);
    p.circle_filled(egui::pos2(x, rect.center().y), 8.0, Color32::WHITE);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A coloured dot and a word on a tinted pill, e.g. "● Service running".
fn status_pill(ui: &mut Ui, color: Color32, text: &str) {
    let galley = ui.painter().layout_no_wrap(text.to_string(), FontId::proportional(14.5), color);
    let size = vec2(12.0 + 8.0 + 8.0 + galley.size().x + 14.0, 30.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, 15.0, color.gamma_multiply(0.14));
    p.circle_filled(egui::pos2(rect.left() + 16.0, rect.center().y), 4.0, color);
    p.galley(egui::pos2(rect.left() + 28.0, rect.center().y - galley.size().y / 2.0), galley, color);
}

fn battery_color(b: &Battery) -> Color32 {
    match b.charging {
        Charging::Charging | Charging::Full => c::GREEN,
        Charging::Error => c::RED,
        Charging::Discharging if b.percent <= 10 => c::RED,
        Charging::Discharging if b.percent <= 20 => c::AMBER,
        Charging::Discharging => c::GREEN,
    }
}

/// A drawn battery: outline, nub and a fill as long as the charge.
fn battery_gauge(ui: &mut Ui, b: Option<&Battery>) {
    let (rect, _) = ui.allocate_exact_size(vec2(62.0, 30.0), Sense::hover());
    let p = ui.painter();
    let body = egui::Rect::from_min_max(rect.min, egui::pos2(rect.right() - 5.0, rect.bottom()));
    let nub = egui::Rect::from_center_size(egui::pos2(rect.right() - 2.0, rect.center().y), vec2(4.0, 11.0));
    p.rect_stroke(body, 6.0, Stroke::new(1.5, c::WEAK), StrokeKind::Inside);
    p.rect_filled(nub, 1.5, c::WEAK);
    if let Some(b) = b {
        let inner = body.shrink(4.0);
        let w = (inner.width() * b.percent as f32 / 100.0).max(3.0);
        let fill = egui::Rect::from_min_size(inner.min, vec2(w, inner.height()));
        p.rect_filled(fill, 3.0, battery_color(b));
        if matches!(b.charging, Charging::Charging) {
            p.text(body.center(), egui::Align2::CENTER_CENTER, "⚡", FontId::proportional(15.0), Color32::WHITE);
        }
    }
}

fn stat_tile(ui: &mut Ui, width: f32, label: &str, value: &str, detail: &str) {
    Frame::new().fill(c::RAISED).corner_radius(9).inner_margin(Margin::symmetric(12, 10)).show(ui, |ui| {
        ui.set_width(width - 24.0);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.label(weak(label).small());
            ui.add(egui::Label::new(strong(value, 17.0)).truncate());
            ui.add(egui::Label::new(weak(if detail.is_empty() { " " } else { detail }).small()).truncate());
        });
    });
}

fn chip(ui: &mut Ui, text: &str, on: bool) {
    // Drawn at a fixed size so a wrapping row moves it to the next line whole.
    let (fill, color) = if on { (c::ACCENT.gamma_multiply(0.22), c::ACCENT) } else { (c::RAISED, c::WEAK) };
    let galley = ui.painter().layout_no_wrap(text.to_string(), FontId::proportional(12.0), color);
    let (rect, _) = ui.allocate_exact_size(galley.size() + vec2(16.0, 8.0), Sense::hover());
    ui.painter().rect_filled(rect, 6.0, fill);
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, color);
}

/// "10:13:25 UTC" (the log's clock) as local time, "12:13:25".
fn local_time(utc: &str) -> String {
    let Some(hms) = utc.strip_suffix(" UTC") else { return utc.to_string() };
    let parts: Vec<i64> = hms.split(':').filter_map(|p| p.parse().ok()).collect();
    let [h, m, s] = parts[..] else { return utc.to_string() };
    let t = (h * 3600 + m * 60 + s + utc_offset_secs()).rem_euclid(86_400);
    format!("{:02}:{:02}:{:02}", t / 3600, t / 60 % 60, t % 60)
}

/// Local time minus UTC, in seconds (daylight saving included).
fn utc_offset_secs() -> i64 {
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

// ---- rules being edited ----

#[derive(Clone, Default)]
struct EditRule {
    name: String,
    processes: String,
    title: String,
    running: bool,
    rate: Option<u32>,
    dpi: String,
}

impl EditRule {
    fn from_rule(r: &Rule) -> Self {
        let (rate, dpi) = split(r.target);
        EditRule {
            name: r.name.clone(),
            processes: r.processes.join(", "),
            title: r.title.clone().unwrap_or_default(),
            running: r.when == When::Running,
            rate,
            dpi,
        }
    }

    fn to_rule(&self, n: usize) -> Result<Rule, String> {
        let processes: Vec<String> =
            self.processes.split(',').map(|p| p.trim().to_lowercase()).filter(|p| !p.is_empty()).collect();
        let title = Some(self.title.trim().to_lowercase()).filter(|t| !t.is_empty());
        if processes.is_empty() && (title.is_none() || self.running) {
            return Err(format!("rule {n}: add an app (or a window title for focused rules)"));
        }
        let target = join(self.rate, &self.dpi).map_err(|e| format!("rule {n}: {e}"))?;
        let name = if self.name.trim().is_empty() { processes.join(", ") } else { self.name.trim().to_string() };
        Ok(Rule { name, processes, title, when: if self.running { When::Running } else { When::Focused }, target })
    }
}

fn split(t: Target) -> (Option<u32>, String) {
    match t {
        Target::Onboard => (None, String::new()),
        Target::Host { hz, dpi } => (Some(hz), dpi.map(|d| d.to_string()).unwrap_or_default()),
    }
}

fn join(rate: Option<u32>, dpi: &str) -> Result<Target, String> {
    let dpi = match dpi.trim() {
        "" => None,
        d => Some(d.parse::<u16>().map_err(|_| format!("DPI \"{d}\" isn't a number"))?),
    };
    Ok(match rate {
        None => Target::Onboard,
        Some(hz) => Target::Host { hz, dpi },
    })
}

// ---- the mouse ----

struct MouseInfo {
    name: String,
    receiver: String,
    rate: Option<u32>,
    dpi: Option<String>,
    battery: Option<Battery>,
    mode: Option<Mode>,
    rates: Vec<u32>,
}

fn read_mouse() -> Result<MouseInfo, String> {
    let mut d = Device::open().map_err(|e| format!("{e:#}"))?;
    Ok(MouseInfo {
        name: d.name().unwrap_or_else(|_| "Logitech mouse".into()),
        receiver: d.receiver(),
        rate: d.rate().ok(),
        dpi: d.dpi().ok().map(|v| v.to_string()),
        battery: d.battery().ok().flatten(),
        mode: d.mode().ok().flatten(),
        rates: d.supported_rates().unwrap_or_default(),
    })
}

/// The service's last "-> 8000 Hz  [rule CS2]" from the log, unless it stopped since.
fn applied_from_log(log: &str) -> Option<(String, String)> {
    for line in log.lines().rev() {
        if line.contains("] stopping:") {
            return None;
        }
        if let Some((_, rest)) = line.split_once("] -> ") {
            let (what, why) = rest.split_once("  [").unwrap_or((rest, ""));
            return Some((what.trim().to_string(), why.trim_end_matches(']').to_string()));
        }
    }
    None
}

// ---- the app ----

struct App {
    rules: Vec<EditRule>,
    default_rate: Option<u32>,
    default_dpi: String,
    poll_ms: u64,
    saved_snapshot: String,
    message: String,
    mouse: Option<Result<MouseInfo, String>>,
    /// Mouse status being read in the background (a sleeping mouse can take seconds to time out).
    mouse_reading: Option<Receiver<Result<MouseInfo, String>>>,
    last_mouse: Instant,
    running_apps: Vec<String>,
    service_running: bool,
    autostart: bool,
    log: String,
    last_poll: Instant,
}

impl App {
    fn new() -> Self {
        let mut app = App {
            rules: Vec::new(),
            default_rate: None,
            default_dpi: String::new(),
            poll_ms: 500,
            saved_snapshot: String::new(),
            message: String::new(),
            mouse: None,
            mouse_reading: None,
            last_mouse: Instant::now(),
            running_apps: Vec::new(),
            service_running: false,
            autostart: autostart_enabled(),
            log: String::new(),
            last_poll: Instant::now() - Duration::from_secs(60),
        };
        app.reload();
        app.refresh_mouse();
        app
    }

    fn reload(&mut self) {
        match Config::load() {
            Ok(c) => {
                self.rules = c.rules.iter().map(EditRule::from_rule).collect();
                (self.default_rate, self.default_dpi) = split(c.default);
                self.poll_ms = c.poll_ms;
                self.saved_snapshot = self.snapshot();
                self.message = format!("Config: {}", Config::path().display());
            }
            Err(e) => self.message = format!("Couldn't read the config: {e:#}"),
        }
    }

    fn snapshot(&self) -> String {
        let mut s = format!("{:?}|{}|{}", self.default_rate, self.default_dpi, self.poll_ms);
        for r in &self.rules {
            s += &format!("|{}~{}~{}~{}~{:?}~{}", r.name, r.processes, r.title, r.running, r.rate, r.dpi);
        }
        s
    }

    fn build_config(&self) -> Result<Config, String> {
        let rules = self.rules.iter().enumerate().map(|(i, r)| r.to_rule(i + 1)).collect::<Result<Vec<_>, _>>()?;
        Ok(Config { default: join(self.default_rate, &self.default_dpi)?, poll_ms: self.poll_ms, rules })
    }

    fn save(&mut self) {
        match self.build_config().and_then(|c| c.save().map_err(|e| format!("{e:#}"))) {
            Ok(()) => {
                self.saved_snapshot = self.snapshot();
                self.message = if self.service_running {
                    "Saved. The service picks it up within a second.".into()
                } else {
                    "Saved. Start the service to use it.".into()
                };
            }
            Err(e) => self.message = format!("Not saved: {e}"),
        }
    }

    fn refresh_mouse(&mut self) {
        if self.mouse_reading.is_some() {
            return;
        }
        self.last_mouse = Instant::now();
        let (tx, rx) = channel();
        self.mouse_reading = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(read_mouse());
        });
    }

    fn poll(&mut self) {
        if let Some(rx) = &self.mouse_reading
            && let Ok(result) = rx.try_recv()
        {
            self.mouse = Some(result);
            self.mouse_reading = None;
        }
        if self.last_poll.elapsed() < Duration::from_secs(2) {
            return;
        }
        self.last_poll = Instant::now();
        if self.last_mouse.elapsed() >= Duration::from_secs(30) {
            self.refresh_mouse();
        }
        let procs = running_exes();
        self.service_running = procs.contains("logirated.exe");
        let mut apps: Vec<String> = procs.into_iter().filter(|p| p.ends_with(".exe")).collect();
        apps.sort();
        self.running_apps = apps;
        self.log = read_log_tail(200);
    }

    fn header(&mut self, ui: &mut Ui) {
        egui::Sides::new().height(44.0).show(
            ui,
            |ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.label(strong("logirate", 22.0));
                    ui.label(weak("Per-app polling rate for Logitech mice").small());
                });
            },
            |ui| {
                // Right to left.
                let mut on = self.autostart;
                if toggle(ui, &mut on).changed() {
                    match set_autostart(on) {
                        Ok(()) => self.autostart = on,
                        Err(e) => self.message = e,
                    }
                }
                ui.label("Start at login");
                ui.add_space(14.0);
                if self.service_running {
                    if ui.button("Stop").on_hover_text("Stop the service and hand the mouse back to its own profile").clicked() {
                        stop_service();
                        // The service can't clean up after a forced stop; hand the mouse back ourselves.
                        self.message = match Device::open().and_then(|mut d| d.use_onboard()) {
                            Ok(()) => "Service stopped; the mouse is back on its own profile.".into(),
                            Err(e) => format!("Service stopped, but the mouse couldn't be reset: {e:#}"),
                        };
                        self.refresh_mouse();
                        self.last_poll = Instant::now() - Duration::from_secs(60);
                    }
                    status_pill(ui, c::GREEN, "Service running");
                } else {
                    if primary_button(ui, true, "Start service").clicked() {
                        self.message = start_service().err().unwrap_or_else(|| "Service started.".into());
                        self.last_poll = Instant::now() - Duration::from_secs(60);
                    }
                    status_pill(ui, c::AMBER, "Service stopped");
                }
            },
        );
    }

    fn mouse_card(&mut self, ui: &mut Ui) {
        card(ui, |ui| {
            let mut refresh = false;
            ui.horizontal(|ui| {
                let (title, sub) = match &self.mouse {
                    Some(Ok(m)) => (m.name.clone(), format!("on {}", m.receiver)),
                    _ => ("Mouse".into(), String::new()),
                };
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.set_max_width(ui.available_width() - 48.0);
                    ui.add(egui::Label::new(strong(title, 18.0)).truncate());
                    if !sub.is_empty() {
                        ui.add(egui::Label::new(weak(sub).small()).truncate());
                    }
                });
                // Vertically centred on the two lines beside it.
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    refresh = refresh_button(ui, self.mouse_reading.is_some());
                });
            });
            if refresh {
                self.refresh_mouse();
            }
            let m = match &self.mouse {
                None => {
                    ui.label(weak("Looking for the mouse…"));
                    return;
                }
                Some(Err(e)) => {
                    ui.add_space(4.0);
                    ui.label(RichText::new("Not reachable").color(c::AMBER));
                    ui.label(weak(e.as_str()).small());
                    ui.label(weak("Move the mouse to wake it, or check the receiver.").small());
                    return;
                }
                Some(Ok(m)) => m,
            };
            ui.add_space(12.0);

            ui.horizontal(|ui| {
                battery_gauge(ui, m.battery.as_ref());
                ui.add_space(4.0);
                match &m.battery {
                    Some(b) => {
                        ui.label(strong(format!("{}{}%", if b.exact { "" } else { "~" }, b.percent), 26.0).color(battery_color(b)));
                        let state = match b.charging {
                            Charging::Discharging if b.percent <= 20 => "Low, charge soon",
                            Charging::Discharging => "On battery",
                            Charging::Charging => "Charging",
                            Charging::Full => "Fully charged",
                            Charging::Error => "Charging error",
                        };
                        ui.label(weak(state));
                    }
                    None => {
                        ui.label(weak("Battery not reported"));
                    }
                }
            });
            ui.add_space(12.0);

            let applied = applied_from_log(&self.log).filter(|_| self.service_running);
            let half = (ui.available_width() - ui.spacing().item_spacing.x) / 2.0;
            let rate = m.rate.map(|r| format!("{r} Hz")).unwrap_or("?".into());
            let dpi = m.dpi.clone().unwrap_or("-".into());
            let (mode, mode_detail) = match m.mode {
                Some(Mode::Host) => ("Host", "set by logirate"),
                Some(Mode::Onboard) => ("Onboard", "mouse's own profile"),
                Some(Mode::Other(_)) => ("Unknown", ""),
                None => ("-", "no onboard profiles"),
            };
            let (now, now_detail) = match &applied {
                Some((what, why)) => {
                    let what = if what == "onboard profile" { "Onboard".to_string() } else { what.clone() };
                    let why = if why.starts_with("default") { "no rule matched".to_string() } else { why.clone() };
                    (what, why)
                }
                None if self.service_running => ("Starting…".into(), String::new()),
                None => ("Nothing".into(), "service stopped".into()),
            };
            ui.horizontal(|ui| {
                stat_tile(ui, half, "Polling rate", &rate, "");
                stat_tile(ui, half, "DPI", &dpi, "");
            });
            ui.horizontal(|ui| {
                stat_tile(ui, half, "Mode", mode, mode_detail);
                stat_tile(ui, half, "Applied now", &now, &now_detail);
            });
            if !m.rates.is_empty() {
                ui.add_space(8.0);
                ui.label(weak("Supported rates").small());
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                    for r in &m.rates {
                        chip(ui, &format!("{r}"), Some(*r) == m.rate);
                    }
                });
            }
        });
    }

    fn activity_card(&self, ui: &mut Ui) {
        card(ui, |ui| {
            ui.label(strong("Activity", 15.0));
            ui.add_space(4.0);
            // Leave room for the card's own bottom padding.
            let height = (ui.available_height() - 24.0).max(100.0);
            egui::ScrollArea::vertical().id_salt("activity").max_height(height).auto_shrink([false, false]).stick_to_bottom(true).show(ui, |ui| {
                if self.log.is_empty() {
                    ui.label(weak("No activity yet. Start the service.").small());
                }
                ui.spacing_mut().interact_size.y = 0.0;
                ui.spacing_mut().item_spacing.y = 5.0;
                let lines: Vec<&str> = self.log.lines().collect();
                for line in &lines[lines.len().saturating_sub(80)..] {
                    let (time, msg) = match line.split_once("] ") {
                        Some((t, m)) => (local_time(t.trim_start_matches('[')), m),
                        None => (String::new(), *line),
                    };
                    let color = if msg.starts_with("error") || msg.starts_with("crash") {
                        c::RED
                    } else if msg.starts_with("->") {
                        c::TEXT
                    } else {
                        c::WEAK
                    };
                    let mut job = egui::text::LayoutJob::default();
                    let fmt = |font: FontId, color: Color32| egui::TextFormat { font_id: font, color, ..Default::default() };
                    job.append(&time, 0.0, fmt(FontId::monospace(11.5), c::WEAK.gamma_multiply(0.75)));
                    job.append(msg, 10.0, fmt(FontId::proportional(12.5), color));
                    ui.add(egui::Label::new(job).truncate());
                }
            });
        });
    }

    fn rules_card(&mut self, ui: &mut Ui, list_height: f32) {
        card(ui, |ui| {
            // Below this width the rows stack instead of overflowing.
            let narrow = ui.available_width() < 640.0;
            let mut add: Option<EditRule> = None;
            let mut add_buttons = |ui: &mut Ui, running_apps: &[String]| {
                if primary_button(ui, true, "+ Add rule").clicked() {
                    add = Some(EditRule { rate: Some(8000), ..Default::default() });
                }
                ComboBox::from_id_salt("pick").width(200.0).selected_text("From a running app…").show_ui(ui, |ui| {
                    for app in running_apps {
                        if ui.selectable_label(false, app).clicked() {
                            add = Some(EditRule { processes: app.clone(), rate: Some(8000), ..Default::default() });
                        }
                    }
                });
            };
            ui.horizontal(|ui| {
                ui.label(strong("Rules", 17.0));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| add_buttons(ui, &self.running_apps));
            });
            if let Some(r) = add {
                self.rules.push(r);
            }
            ui.add_space(10.0);

            if self.rules.is_empty() {
                Frame::new().fill(c::RAISED).corner_radius(10).inner_margin(Margin::same(24)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.vertical_centered(|ui| {
                        ui.label(strong("No rules yet", 15.0));
                        ui.label(weak("Add one, for example cs2.exe at 8000 Hz while the game is running."));
                    });
                });
            }

            let (mut remove, mut swap) = (None, None);
            let count = self.rules.len();
            egui::ScrollArea::vertical().id_salt("rules").max_height(list_height).auto_shrink([false, true]).show(ui, |ui| {
                for (i, r) in self.rules.iter_mut().enumerate() {
                    let error = r.to_rule(i + 1).err();
                    let border = if error.is_some() { Stroke::new(1.0, c::RED.gamma_multiply(0.7)) } else { Stroke::NONE };
                    Frame::new().fill(c::RAISED).stroke(border).corner_radius(10).inner_margin(Margin::symmetric(14, 12)).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        let h = ui.spacing().interact_size.y;
                        let gap = ui.spacing().item_spacing.x;
                        let mut move_buttons = |ui: &mut Ui| {
                            if icon_button(ui, true, "🗑", "Remove") {
                                remove = Some(i);
                            }
                            if icon_button(ui, i + 1 < count, "↓", "Move down") {
                                swap = Some((i, i + 1));
                            }
                            if icon_button(ui, i > 0, "↑", "Move up") {
                                swap = Some((i, i - 1));
                            }
                        };
                        let rate_dpi = |ui: &mut Ui, r: &mut EditRule| {
                            // Right to left: DPI field, its label, then the rate.
                            ui.add_enabled(r.rate.is_some(), TextEdit::singleline(&mut r.dpi).desired_width(56.0).hint_text("keep"));
                            ui.add_enabled(r.rate.is_some(), egui::Label::new(weak("DPI")));
                            rate_combo(ui, ("rate", i), &mut r.rate);
                        };
                        let when = |ui: &mut Ui, r: &mut EditRule| {
                            ComboBox::from_id_salt(("when", i))
                                .width(140.0)
                                .selected_text(if r.running { "while running" } else { "when focused" })
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(&mut r.running, false, "when focused");
                                    ui.selectable_value(&mut r.running, true, "while running");
                                });
                        };
                        let name_font = FontId::new(15.0, FontFamily::Name(SEMIBOLD.into()));

                        ui.horizontal(|ui| {
                            Frame::new().fill(c::ACCENT.gamma_multiply(0.18)).corner_radius(6).inner_margin(Margin::symmetric(8, 3)).show(ui, |ui| {
                                ui.label(RichText::new(format!("{}", i + 1)).small().color(c::ACCENT));
                            });
                            let right = if narrow { 3.0 * 32.0 + 3.0 * gap } else { 128.0 + 56.0 + 30.0 + 3.0 * 32.0 + 6.0 * gap + 16.0 };
                            let w = (ui.available_width() - right - gap).max(80.0);
                            ui.add_sized([w, h], TextEdit::singleline(&mut r.name).hint_text("Name (optional)").font(name_font));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                move_buttons(ui);
                                if !narrow {
                                    ui.add_space(6.0);
                                    rate_dpi(ui, r);
                                }
                            });
                        });
                        if narrow {
                            ui.horizontal(|ui| {
                                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                    rate_combo(ui, ("rate", i), &mut r.rate);
                                    ui.add_enabled(r.rate.is_some(), egui::Label::new(weak("DPI")));
                                    ui.add_enabled(r.rate.is_some(), TextEdit::singleline(&mut r.dpi).desired_width(56.0).hint_text("keep"));
                                    when(ui, r);
                                });
                            });
                        }
                        ui.horizontal(|ui| {
                            ui.add_space(2.0);
                            ui.label(weak("Apps"));
                            let right = if narrow { 0.0 } else { 150.0 + 70.0 + 170.0 + 3.0 * gap };
                            let w = (ui.available_width() - right).max(120.0);
                            ui.add_sized([w, h], TextEdit::singleline(&mut r.processes).hint_text("cs2.exe, valorant*.exe, D:\\Games\\*"));
                            if !narrow {
                                when(ui, r);
                                ui.label(weak("title has"));
                                ui.add_sized([ui.available_width(), h], TextEdit::singleline(&mut r.title).hint_text("optional"));
                            }
                        });
                        if narrow {
                            ui.horizontal(|ui| {
                                ui.add_space(2.0);
                                ui.label(weak("Window title has"));
                                ui.add_sized([ui.available_width(), h], TextEdit::singleline(&mut r.title).hint_text("optional"));
                            });
                        }
                        if let Some(e) = error {
                            ui.label(RichText::new(e).small().color(c::RED));
                        }
                    });
                    ui.add_space(6.0);
                }
            });
            if let Some((a, b)) = swap {
                self.rules.swap(a, b);
            }
            if let Some(i) = remove {
                self.rules.remove(i);
            }
            ui.add_space(2.0);
            ui.label(
                weak("Checked top to bottom; the first match wins. Apps: comma-separated exe names; * and ? work; a pattern with \\ matches the full path. \"Onboard\" hands control back to the mouse's own profile.")
                    .small(),
            );
        });
    }

    fn defaults_card(&mut self, ui: &mut Ui) {
        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(strong("Otherwise", 17.0)).on_hover_text("Used when no rule matches");
                ui.add_space(12.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add(egui::DragValue::new(&mut self.poll_ms).range(100..=5000).speed(10).suffix(" ms"));
                    ui.label(weak("check every"));
                    ui.add_space(2.0);
                    let host = self.default_rate.is_some();
                    ui.add_enabled(host, TextEdit::singleline(&mut self.default_dpi).desired_width(56.0).hint_text("keep"));
                    ui.add_enabled(host, egui::Label::new(weak("DPI")));
                    rate_combo(ui, "default-rate", &mut self.default_rate);
                });
            });
        });
    }

    fn save_bar(&mut self, ui: &mut Ui) {
        let dirty = self.snapshot() != self.saved_snapshot;
        let message = self.message.clone();
        let (mut save, mut revert) = (false, false);
        egui::Sides::new().height(36.0).shrink_left().truncate().show(
            ui,
            |ui| {
                if dirty {
                    status_pill(ui, c::AMBER, "Unsaved changes");
                }
                ui.add(egui::Label::new(weak(message).small()).truncate());
            },
            |ui| {
                save = primary_button(ui, dirty, "Save").clicked();
                revert = ui.add_enabled(dirty, egui::Button::new("Revert")).clicked();
                if self.service_running {
                    ui.label(weak("Closing this window keeps logirate running in the tray.").small());
                }
            },
        );
        if save {
            self.save();
        }
        if revert {
            self.reload();
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.poll();
        ui.ctx().request_repaint_after(Duration::from_millis(if self.mouse_reading.is_some() { 200 } else { 2000 }));

        let edge = Frame::new().fill(c::BG);
        egui::Panel::top("header")
            .show_separator_line(false)
            .frame(edge.inner_margin(Margin { left: 22, right: 22, top: 16, bottom: 10 }))
            .show(ui, |ui| self.header(ui));
        egui::Panel::bottom("save")
            .show_separator_line(false)
            .frame(
                edge.fill(c::CARD)
                    .stroke(Stroke::new(1.0, c::BORDER))
                    .inner_margin(Margin { left: 22, right: 22, top: 10, bottom: 10 }),
            )
            .show(ui, |ui| self.save_bar(ui));
        egui::Panel::left("mouse")
            .resizable(false)
            // Narrower on small windows so the rules keep room.
            .exact_size((ui.available_width() * 0.34).clamp(300.0, 380.0))
            .show_separator_line(false)
            .frame(edge.inner_margin(Margin { left: 22, right: 8, top: 8, bottom: 16 }))
            .show(ui, |ui| {
                egui::ScrollArea::vertical().id_salt("mouse").auto_shrink([false, false]).show(ui, |ui| self.mouse_card(ui));
            });
        egui::CentralPanel::default()
            .frame(edge.inner_margin(Margin { left: 8, right: 22, top: 8, bottom: 16 }))
            .show(ui, |ui| {
                // Rules get up to about half the height (they scroll beyond that), the log the rest;
                // on a small window the whole column scrolls instead of cutting cards off.
                let rules_height = (ui.available_height() * 0.5).max(150.0);
                egui::ScrollArea::vertical().id_salt("main").auto_shrink([false, false]).show(ui, |ui| {
                    self.rules_card(ui, rules_height);
                    ui.add_space(12.0);
                    self.defaults_card(ui);
                    ui.add_space(12.0);
                    self.activity_card(ui);
                });
            });
    }
}

fn rate_combo(ui: &mut Ui, id: impl egui::AsIdSalt, rate: &mut Option<u32>) {
    let label = |r: Option<u32>| r.map(|hz| format!("{hz} Hz")).unwrap_or_else(|| "Onboard".into());
    ComboBox::from_id_salt(id).width(116.0).selected_text(label(*rate)).show_ui(ui, |ui| {
        ui.selectable_value(rate, None, "Onboard").on_hover_text("The mouse's own saved profile");
        for hz in VALID_RATES {
            ui.selectable_value(rate, Some(hz), format!("{hz} Hz"));
        }
    });
}

fn exe_dir() -> PathBuf {
    std::env::current_exe().ok().and_then(|p| p.parent().map(PathBuf::from)).unwrap_or_default()
}

fn daemon_path() -> PathBuf {
    exe_dir().join("logirated.exe")
}

fn start_service() -> Result<(), String> {
    Command::new(daemon_path())
        .creation_flags(NO_WINDOW)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Couldn't start {}: {e}", daemon_path().display()))
}

/// Asks the service to close (it resets the mouse itself); force-kills it if it doesn't go.
fn stop_service() {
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
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let _ = Command::new("taskkill").args(["/IM", "logirated.exe", "/F"]).creation_flags(NO_WINDOW).status();
}

fn autostart_enabled() -> bool {
    Command::new("reg")
        .args(["query", RUN_KEY, "/v", "logirate"])
        .creation_flags(NO_WINDOW)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn set_autostart(on: bool) -> Result<(), String> {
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

fn read_log_tail(lines: usize) -> String {
    match std::fs::read_to_string(logirate::paths::log_file()) {
        Ok(text) => {
            let all: Vec<&str> = text.lines().collect();
            all[all.len().saturating_sub(lines)..].join("\n")
        }
        Err(_) => String::new(),
    }
}
