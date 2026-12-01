//! peribatt-core — the platform-independent part of peribatt.
//!
//! - [`model`]: the shared data types ([`model::Reading`], [`model::Status`]) and the
//!   [`model::Provider`] trait every device integration implements.
//! - [`providers`]: one provider per vendor / protocol (Razer, Logitech G HUB, Logitech HID++, NuPhy, Bluetooth through BlueZ on Linux).
//! - [`hid`]: cross-platform HID access (hidapi: hid.dll on Windows, hidraw on Linux, IOKit on macOS).
//! - [`config`]: user configuration (`config.toml`) and the app data folder.
//! - [`logger`]: small append-only log file.
//! - [`state`]: small JSON files where providers keep state across restarts.
//! - [`store`]: device state for the front-ends (stale values, low-battery alerts, order).
//!
//! Front-ends (the Windows taskbar widget, `peribatt-cli`) only depend on this crate and never
//! need to know which protocol produced a reading. This crate returns data, never user-facing
//! sentences: wording and translations live in `peribatt-i18n`.

pub mod config;
pub mod hid;
pub mod logger;
pub mod model;
pub mod providers;
pub mod state;
pub mod store;
