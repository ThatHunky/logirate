//! Entry point of logirate-gui.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod gui;

fn main() -> eframe::Result {
    gui::main()
}
