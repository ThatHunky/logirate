//! logirate: switch a Logitech mouse's polling rate per foreground game.
//!
//! Everything is done in the mouse's volatile "host mode" over HID++ 2.0.
//! Nothing is written to the mouse's flash: power-cycling or replugging the
//! mouse always brings back its own onboard profile.

pub mod config;
#[cfg_attr(target_os = "linux", path = "foreground_linux.rs")]
pub mod foreground;
pub mod hidpp;
#[cfg_attr(target_os = "linux", path = "paths_linux.rs")]
pub mod paths;
#[cfg_attr(target_os = "linux", path = "tray_linux.rs")]
pub mod tray;
mod tray_text;
pub mod watch;
