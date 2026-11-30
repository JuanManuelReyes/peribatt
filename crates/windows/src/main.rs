//! peribatt — battery of wireless peripherals inside the Windows taskbar.
//!
//! Run without arguments to start the widget, or see `app::main` for the diagnostic flags
//! (`--once`, `--demo`, `--snapshot`, `--autostart`). The device logic lives in
//! `peribatt-core`; this crate is only the Windows front-end.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

// Re-exported so the Windows modules can keep using `crate::model`, `crate::config`, …
pub use peribatt_core::{config, logger, model, providers};

#[cfg(windows)]
mod app;
#[cfg(windows)]
mod autostart;
#[cfg(windows)]
mod gdi;
#[cfg(windows)]
mod icon;
#[cfg(windows)]
mod menu;
#[cfg(windows)]
mod notify_icon;
#[cfg(windows)]
mod palette;
#[cfg(windows)]
mod render;
#[cfg(windows)]
mod tray;
#[cfg(windows)]
mod widget;

#[cfg(windows)]
pub use app::Command;

#[cfg(windows)]
fn main() {
    app::main();
}

#[cfg(not(windows))]
fn main() {
    use peribatt_i18n::{Lang, Msg, Text};
    eprintln!("{}", Text::new(Lang::system()).get(Msg::WindowsOnly));
}
