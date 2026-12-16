//! What the tray icon says and shows, the same on every system.

use crate::config::Target;
use crate::hidpp::{Battery, Charging};
use crate::watch::Status;
use std::time::Duration;

fn ago(d: Duration) -> String {
    match d.as_secs() / 60 {
        0 => "just now".into(),
        1 => "1 min ago".into(),
        m if m < 120 => format!("{m} min ago"),
        m => format!("{} h ago", m / 60),
    }
}

pub(crate) fn battery_line(s: &Status) -> String {
    match (&s.battery, &s.mouse) {
        (Some((b, at)), _) if s.unreachable => format!("Battery {b} (mouse asleep, read {})", ago(at.elapsed())),
        (Some((b, _)), _) => format!("Battery {b}"),
        (None, Some(_)) if s.unreachable => "Mouse asleep or off".into(),
        (None, Some(_)) => "Battery not reported by this mouse".into(),
        (None, None) => "Mouse not found".into(),
    }
}

pub(crate) fn rate_line(s: &Status) -> String {
    match s.applied {
        Some(Target::Onboard) => format!("Onboard profile ({})", s.why),
        Some(t) => format!("{t} ({})", s.why),
        None => "Not controlling the mouse right now".into(),
    }
}

#[cfg(windows)]
pub(crate) fn tooltip(s: &Status) -> String {
    let name = s.mouse.as_deref().unwrap_or("logirate");
    format!("{name}\n{}\n{}", battery_line(s), rate_line(s))
}

/// The number to draw and its colour, or `None` for the plain app icon.
pub(crate) fn battery_look(s: &Status, light: bool) -> Option<(String, (u8, u8, u8))> {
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
