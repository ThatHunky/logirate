//! The tray icon of logirated on Linux, as a StatusNotifierItem (KDE's tray protocol): the mouse's
//! battery as a number, a tooltip with the current rate, and a menu to open the window or stop.

use crate::tray_text::{battery_line, battery_look, rate_line};
use crate::watch;
use ab_glyph::{Font, FontVec, GlyphId, PxScale, ScaleFont, point};
use ksni::blocking::TrayMethods;
use ksni::menu::StandardItem;
use ksni::{Category, Icon, MenuItem, OfflineReason, ToolTip};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

type Rgb = (u8, u8, u8);

/// Everything visible; the icon is only sent again when this changes.
#[derive(Clone, PartialEq)]
struct View {
    mouse: String,
    battery: String,
    rate: String,
    look: Option<(String, Rgb)>,
}

impl View {
    fn now() -> View {
        let s = watch::status();
        View {
            mouse: s.mouse.clone().unwrap_or_else(|| "logirate".into()),
            battery: battery_line(&s),
            rate: rate_line(&s),
            look: battery_look(&s, light_panel()),
        }
    }
}

struct Tray {
    view: View,
    font: Option<FontVec>,
}

impl ksni::Tray for Tray {
    fn id(&self) -> String {
        "logirate".into()
    }

    fn title(&self) -> String {
        "logirate".into()
    }

    fn category(&self) -> Category {
        Category::Hardware
    }

    /// The app icon, when there is no number to show.
    fn icon_name(&self) -> String {
        if self.view.look.is_some() && self.font.is_some() { String::new() } else { "logirate".into() }
    }

    fn icon_pixmap(&self) -> Vec<Icon> {
        let (Some((text, rgb)), Some(font)) = (&self.view.look, &self.font) else { return Vec::new() };
        [22, 32, 44, 64].iter().filter_map(|&size| number_icon(font, text, *rgb, size)).collect()
    }

    fn tool_tip(&self) -> ToolTip {
        ToolTip {
            title: self.view.mouse.clone(),
            description: format!("{}<br/>{}", escape(&self.view.battery), escape(&self.view.rate)),
            ..Default::default()
        }
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        open_window();
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let info = |label: &str| StandardItem { label: menu_text(label), enabled: false, ..Default::default() }.into();
        vec![
            info(&self.view.battery),
            info(&self.view.rate),
            MenuItem::Separator,
            StandardItem { label: "Open logirate".into(), activate: Box::new(|_| open_window()), ..Default::default() }.into(),
            StandardItem {
                label: "Quit (mouse back to its own profile)".into(),
                // The same clean way out as stopping the service.
                activate: Box::new(|_| {
                    let _ = signal_hook::low_level::raise(signal_hook::consts::SIGTERM);
                }),
                ..Default::default()
            }
            .into(),
        ]
    }

    fn watcher_offline(&self, _reason: OfflineReason) -> bool {
        // The panel isn't there yet or restarts: wait for it.
        true
    }
}

/// Shows the tray icon and keeps it current.
pub fn run(log: &mut dyn FnMut(&str)) -> ! {
    let font = number_font();
    if font.is_none() {
        log("no font found for the battery number; the tray shows the app icon");
    }
    let mut tray = Tray { view: View::now(), font };
    let mut last_error = String::new();
    let handle = loop {
        // Cloning a font isn't possible, so read it again for the next try.
        match tray.assume_sni_available(true).spawn() {
            Ok(h) => break h,
            Err(e) => {
                let e = e.to_string();
                if e != last_error {
                    log(&format!("no tray icon, retrying: {e}"));
                    last_error = e;
                }
            }
        }
        std::thread::sleep(Duration::from_secs(10));
        tray = Tray { view: View::now(), font: number_font() };
    };
    log("tray icon ready");
    let mut shown = View::now();
    handle.update(|t| t.view = shown.clone());
    loop {
        std::thread::sleep(Duration::from_secs(2));
        let view = View::now();
        if view != shown {
            shown = view.clone();
            handle.update(|t| t.view = view);
        }
    }
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// In menus an underscore marks the shortcut letter; two are a plain one.
fn menu_text(s: &str) -> String {
    s.replace('_', "__")
}

/// Opens the logirate window (a second start brings an open window to the front).
fn open_window() {
    let Some(exe) = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("logirate-gui"))) else { return };
    let token = ksni::current_xdg_activation_token();
    // In its own unit: as a child of this service it would be closed together with it.
    let mut cmd = Command::new("systemd-run");
    cmd.args(["--user", "--quiet", "--collect"]);
    if let Some(t) = &token {
        cmd.arg(format!("--setenv=XDG_ACTIVATION_TOKEN={t}"));
    }
    cmd.arg("--").arg(&exe).stdin(Stdio::null());
    std::thread::spawn(move || {
        if !cmd.status().is_ok_and(|s| s.success()) {
            let mut direct = Command::new(exe);
            if let Some(t) = token {
                direct.env("XDG_ACTIVATION_TOKEN", t);
            }
            let _ = direct.stdin(Stdio::null()).status();
        }
    });
}

/// True when the panel is light (dark text is needed there), from KDE's settings.
fn light_panel() -> bool {
    // The user's own settings, those of the chosen global theme, then the system's.
    let config = std::env::home_dir().unwrap_or_default().join(".config");
    let read = |name: &str| -> Vec<String> {
        [config.join(name), config.join("kdedefaults").join(name), Path::new("/etc/xdg").join(name)]
            .iter()
            .filter_map(|p| std::fs::read_to_string(p).ok())
            .collect()
    };
    panel_is_light(&read("plasmarc"), &read("kdeglobals"))
}

/// The first value of `key` in `[group]` among KDE config files.
fn setting<'a>(files: &'a [String], group: &str, key: &str) -> Option<&'a str> {
    files.iter().find_map(|text| {
        text.lines()
            .skip_while(|l| l.trim() != group)
            .skip(1)
            .take_while(|l| !l.starts_with('['))
            .find_map(|l| l.strip_prefix(key)?.strip_prefix('='))
    })
}

fn panel_is_light(plasmarc: &[String], kdeglobals: &[String]) -> bool {
    // A Plasma style with its own colours, e.g. breeze-dark in Breeze Twilight; others follow the colour scheme.
    let style = setting(plasmarc, "[Theme]", "name").unwrap_or_default().to_lowercase();
    if style.contains("dark") {
        return false;
    }
    if style.contains("light") {
        return true;
    }
    let background = setting(kdeglobals, "[Colors:Window]", "BackgroundNormal").unwrap_or_default();
    let rgb: Vec<u32> = background.split(',').filter_map(|v| v.trim().parse().ok()).collect();
    if let [r, g, b] = rgb[..] {
        return (r * 299 + g * 587 + b * 114) / 1000 > 128;
    }
    // Colours never changed: KDE is light unless the scheme's name says otherwise. Other desktops
    // without any KDE settings usually have a dark panel.
    let scheme = setting(kdeglobals, "[General]", "ColorScheme").unwrap_or_default().to_lowercase();
    !kdeglobals.is_empty() && !scheme.contains("dark")
}

/// The system's bold sans-serif font.
fn number_font() -> Option<FontVec> {
    let out = Command::new("fc-match").args(["-f", "%{index}\n%{file}", "sans-serif:bold"]).output().ok()?;
    let text = String::from_utf8(out.stdout).ok()?;
    let (index, file) = text.split_once('\n')?;
    // The upper bits of the index select a variant of a variable font.
    let index = index.parse::<u32>().ok()? & 0xffff;
    FontVec::try_from_vec_and_index(std::fs::read(file).ok()?, index).ok()
}

/// `text` as big as fits a `size` x `size` icon, in `rgb`, on a transparent background.
fn number_icon(font: &FontVec, text: &str, (r, g, b): Rgb, size: usize) -> Option<Icon> {
    let outlines = |scale: f32| -> Vec<ab_glyph::OutlinedGlyph> {
        let scaled = font.as_scaled(PxScale::from(scale));
        let (mut x, mut last, mut out) = (0.0, None::<GlyphId>, Vec::new());
        for ch in text.chars() {
            let id = scaled.glyph_id(ch);
            x += last.map_or(0.0, |l| scaled.kern(l, id));
            out.extend(font.outline_glyph(id.with_scale_and_position(PxScale::from(scale), point(x, 0.0))));
            x += scaled.h_advance(id);
            last = Some(id);
        }
        out
    };
    let bounds = |glyphs: &[ab_glyph::OutlinedGlyph]| {
        glyphs.iter().map(|g| g.px_bounds()).reduce(|a, b| ab_glyph::Rect {
            min: point(a.min.x.min(b.min.x), a.min.y.min(b.min.y)),
            max: point(a.max.x.max(b.max.x), a.max.y.max(b.max.y)),
        })
    };
    let side = size as f32;
    // Measured big, then scaled to fit; whole-pixel bounds can still be a little too big.
    let big = bounds(&outlines(1000.0))?;
    let mut scale = 1000.0 * side / big.width().max(big.height());
    let (glyphs, area) = loop {
        let glyphs = outlines(scale);
        let area = bounds(&glyphs)?;
        if area.width() <= side && area.height() <= side {
            break (glyphs, area);
        }
        scale *= 0.98;
    };
    let dx = ((side - area.width()) / 2.0).floor() - area.min.x;
    let dy = ((side - area.height()) / 2.0).floor() - area.min.y;
    // ARGB, straight alpha.
    let mut data: Vec<u8> = [0, r, g, b].repeat(size * size);
    for glyph in &glyphs {
        let min = glyph.px_bounds().min;
        glyph.draw(|x, y, cover| {
            let (px, py) = ((min.x + dx) as i32 + x as i32, (min.y + dy) as i32 + y as i32);
            if (0..size as i32).contains(&px) && (0..size as i32).contains(&py) {
                let a = &mut data[(py as usize * size + px as usize) * 4];
                *a = (*a).max((cover.clamp(0.0, 1.0) * 255.0) as u8);
            }
        });
    }
    Some(Icon { width: size as i32, height: size as i32, data })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panel_colour() {
        let colors = |rgb: &str| vec![format!("[Colors:View]\nBackgroundNormal=1,1,1\n[Colors:Window]\nX=1\nBackgroundNormal={rgb}\n[WM]\n")];
        let style = |name: &str| vec![format!("[Theme]\nname={name}\n")];
        let general = |s: &str| vec![format!("[General]\n{s}\n")];
        assert!(!panel_is_light(&[], &colors("32,35,38")));
        assert!(panel_is_light(&[], &colors("239,240,241")));
        // The Plasma style wins over the windows' colours.
        assert!(!panel_is_light(&style("breeze-dark"), &colors("239,240,241")));
        assert!(panel_is_light(&style("breeze-light"), &colors("32,35,38")));
        assert!(!panel_is_light(&style("default"), &colors("32,35,38")));
        // A fresh KDE without colours, and a desktop without KDE.
        assert!(panel_is_light(&[], &general("ColorScheme=BreezeClassic")));
        assert!(!panel_is_light(&[], &general("ColorScheme=BreezeDark")));
        assert!(!panel_is_light(&[], &[]));
    }

    #[test]
    fn numbers_fill_the_icon() {
        let Some(font) = number_font() else { return };
        for text in ["5", "66", "100"] {
            for size in [22, 64] {
                let icon = number_icon(&font, text, (255, 255, 255), size).unwrap();
                assert_eq!(icon.data.len(), size * size * 4);
                let inked = |x: usize| (0..size).any(|y| icon.data[(y * size + x) * 4] > 0);
                let (first, last) = ((0..size).find(|&x| inked(x)).unwrap(), (0..size).rfind(|&x| inked(x)).unwrap());
                if text != "5" {
                    assert!(last - first + 1 >= size * 8 / 10, "{text} at {size}: {first}..{last}");
                }
            }
        }
    }
}
