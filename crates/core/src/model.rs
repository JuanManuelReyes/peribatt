//! Shared data types. Every provider reports devices in this format, so the front-ends
//! never need to know which vendor protocol produced a reading.
//!
//! These are data only: wording and translations live in `peribatt-i18n`.

use std::time::Duration;

use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum DeviceKind {
    Mouse,
    Headset,
    Keyboard,
    Other,
}

/// Serialized as `{"state": "battery", "percent": 80, "charging": false}`,
/// `{"state": "disconnected"}`, `{"state": "present", "cable": false, "since_charge_min": 18}`…
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Status {
    Battery {
        percent: u8,
        charging: bool,
    },
    /// The device is known to be off / not connected (e.g. G HUB reports `NOT_CONNECTED`).
    Disconnected,
    /// No answer right now (device asleep, busy, or its software closed). The UI keeps
    /// showing the last known value for a while instead of jumping to "disconnected".
    NoResponse,
    /// The device is there but its battery cannot be read (NuPhy Halo75 V1).
    /// `cable`: plugged in by USB, so it is charging or already full.
    /// `since_charge_min`: minutes since the cable was last unplugged (None if unknown or
    /// plugged in).
    Present {
        cable: bool,
        since_charge_min: Option<u32>,
    },
}

#[derive(Clone, Debug, Serialize)]
pub struct Reading {
    /// Stable, unique id (`"razer:00A4"`, `"logitech:pro_71_gaming_wireless_headset"`).
    /// It is also used to derive the tray icon id, so keep it stable across runs.
    pub key: String,
    /// Product name as reported by the device or vendor software (not translated).
    pub name: String,
    pub kind: DeviceKind,
    pub status: Status,
}

/// A source of battery readings (one per vendor / protocol).
///
/// To support a new device, implement this trait in `crates/core/src/providers/` and
/// register it in `providers::build`.
pub trait Provider: Send {
    fn name(&self) -> &'static str;
    fn interval(&self) -> Duration;
    /// Current state of every device this provider knows about.
    /// Devices that disappear from the list are shown as disconnected.
    fn poll(&mut self) -> Result<Vec<Reading>, String>;
}

/// Message sent from a provider thread to the UI thread.
pub struct Update {
    pub provider: &'static str,
    pub result: Result<Vec<Reading>, String>,
}
