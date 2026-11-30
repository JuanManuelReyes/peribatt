//! NuPhy Halo75 V1: shows whether the keyboard is there, without a battery percentage.
//!
//! What is known (verified 2026-11-28 on one Halo75 V1, Windows 11):
//! - Wired it enumerates as 05AC:024F, through the 2.4 GHz dongle as 05AC:0256
//!   (NuPhy reuses Apple's vendor id). The dongle's product string is the generic
//!   "2.4G Wireless Receiver", so it cannot be used to identify the keyboard.
//! - 05AC:024F is also Apple's own "Aluminium Keyboard (ANSI)" id, and other keyboards reuse
//!   it in Mac mode. So the ids alone are not enough. The keyboard is only reported when its
//!   vendor collection is present too: usage page 0xFF00 / usage 0x0001 on the wired
//!   keyboard (the BY916 configuration channel used by NuPhy Console) and usage page
//!   0xFF02 / usage 0x0002 on the dongle.
//! - It does not expose a standard HID battery usage, so Windows cannot read it.
//! - NuPhy Console (generic "BY916" OEM driver) has a `ReadPower` hook, but for this
//!   keyboard family (`CDrv916RGB`) it is a stub that returns no data.
//! - The dongle answers vendor feature report 0x06 (page 0xFF02) with
//!   `06 00 02 00 00 00 41 f9`. Byte 6 (0x41 = 65) looked like a percentage but stayed
//!   identical over ~1 h of use on the dongle and after ~1 h of charging by cable, so it is
//!   not the battery.
//! - The only battery query in NuPhy Console is for the OEM "8948" family: `SET_FEATURE`
//!   `05 90 00..` then `GET` id 5 → `05 90 <10 cable | 11 wireless> <percent>`. On the
//!   Halo75 V1 the wired channel (report 5, 6 bytes) ignores it and keeps answering
//!   `05 01 02 00 00 00`; the dongle (report 6) only echoes the command byte. No battery.
//! - Open-source tools for this protocol (nudelta, nuga-lib) have no battery command, and
//!   NuPhy's web driver only supports VID 0x19F5 (V2 and later) boards. Untested:
//!   Bluetooth (V2 boards expose their battery to Windows over BLE).
//!
//! So this provider only reports presence, plus the time since the last charge:
//! - wired keyboard present → `Present { cable: true }` (plugged in = charging or full);
//! - only the dongle present → `Present { cable: false, since_charge_min }`, counted from the
//!   last moment the cable was seen. The dongle enumerates even when the keyboard is off,
//!   so this does not prove the keyboard is on;
//! - neither → nothing is reported.
//!
//! The last-cable time is kept in `nuphy.json` (see [`crate::state`]), so it survives
//! restarts. Charging from a wall charger, or while the PC is off, is not seen.
//! The provider is disabled by default.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::hid::{self, Interface};
use crate::logger::log;
use crate::model::{DeviceKind, Provider, Reading, Status};
use crate::state;

const VID: u16 = 0x05AC;
const WIRED_PID: u16 = 0x024F;
const DONGLE_PID: u16 = 0x0256;
/// Vendor collection that only the NuPhy firmware exposes (usage page, usage).
const WIRED_SIGNATURE: (u16, u16) = (0xFF00, 0x0001);
const DONGLE_SIGNATURE: (u16, u16) = (0xFF02, 0x0002);
/// While plugged in, persist the last-cable time at most this often.
const SAVE_EVERY_SECS: u64 = 300;
const STATE_FILE: &str = "nuphy";
const KEY: &str = "nuphy:halo75";
const NAME: &str = "NuPhy Halo75";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Connection {
    Absent,
    Dongle,
    Cable,
}

fn has(ifaces: &[Interface], pid: u16, (page, usage): (u16, u16)) -> bool {
    ifaces.iter().any(|i| {
        i.vendor_id == VID && i.product_id == pid && i.usage_page == page && i.usage == usage
    })
}

fn detect(ifaces: &[Interface]) -> Connection {
    if has(ifaces, WIRED_PID, WIRED_SIGNATURE) {
        Connection::Cable
    } else if has(ifaces, DONGLE_PID, DONGLE_SIGNATURE) {
        Connection::Dongle
    } else {
        Connection::Absent
    }
}

#[derive(Serialize, Deserialize, Default)]
struct Saved {
    /// Unix seconds when the cable was last seen connected.
    last_cable: Option<u64>,
}

/// Remembers when the cable was last seen, to report the time since the last charge.
#[derive(Debug, Default)]
struct ChargeTracker {
    last_cable: Option<u64>,
    saved_at: u64,
    was_cable: Option<bool>,
}

/// What [`ChargeTracker::update`] wants the caller to do.
#[derive(Debug, PartialEq, Eq)]
struct TrackResult {
    since_charge_min: Option<u32>,
    save: bool,
    /// `Some(true)` when the cable was just plugged in, `Some(false)` when just unplugged.
    changed: Option<bool>,
}

impl ChargeTracker {
    fn update(&mut self, cable: bool, now: u64) -> TrackResult {
        let changed = self.was_cable.filter(|&was| was != cable).map(|_| cable);
        let save = if cable {
            self.last_cable = Some(now);
            self.was_cable != Some(true) || now.saturating_sub(self.saved_at) >= SAVE_EVERY_SECS
        } else {
            // Just unplugged: the last poll with the cable (at most one interval ago) is the
            // end of the charge.
            self.was_cable == Some(true)
        };
        if save {
            self.saved_at = now;
        }
        self.was_cable = Some(cable);
        let since_charge_min = if cable {
            None
        } else {
            self.last_cable
                .map(|t| u32::try_from(now.saturating_sub(t) / 60).unwrap_or(u32::MAX))
        };
        TrackResult {
            since_charge_min,
            save,
            changed,
        }
    }
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

pub struct NuPhy {
    interval: Duration,
    tracker: ChargeTracker,
}

impl NuPhy {
    pub fn new(interval: Duration) -> Self {
        let saved: Saved = state::load(STATE_FILE);
        Self {
            interval,
            tracker: ChargeTracker {
                last_cable: saved.last_cable,
                ..ChargeTracker::default()
            },
        }
    }
}

impl Provider for NuPhy {
    fn name(&self) -> &'static str {
        "nuphy"
    }

    fn interval(&self) -> Duration {
        self.interval
    }

    fn poll(&mut self) -> Result<Vec<Reading>, String> {
        // An enumeration error must not look like "unplugged": report it and change nothing.
        let ifaces = hid::interfaces().map_err(|e| e.to_string())?;
        let connection = detect(&ifaces);
        if connection == Connection::Absent {
            return Ok(Vec::new());
        }
        let cable = connection == Connection::Cable;
        let track = self.tracker.update(cable, now_secs());
        if let Some(plugged) = track.changed {
            log(if plugged {
                "nuphy: cable plugged in"
            } else {
                "nuphy: cable unplugged"
            });
        }
        if track.save {
            let saved = Saved {
                last_cable: self.tracker.last_cable,
            };
            if let Err(e) = state::save(STATE_FILE, &saved) {
                log(&format!("nuphy: could not save state: {e}"));
            }
        }
        Ok(vec![Reading {
            key: KEY.into(),
            name: NAME.into(),
            kind: DeviceKind::Keyboard,
            status: Status::Present {
                cable,
                since_charge_min: track.since_charge_min,
            },
        }])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn iface(pid: u16, page: u16, usage: u16) -> Interface {
        Interface {
            path: c"x".to_owned(),
            vendor_id: VID,
            product_id: pid,
            usage_page: page,
            usage,
            product: None,
        }
    }

    #[test]
    fn detects_only_with_the_vendor_collection() {
        assert_eq!(detect(&[]), Connection::Absent);
        // Same ids as the NuPhy, but a plain keyboard collection only (Apple / Mac-mode boards).
        assert_eq!(detect(&[iface(WIRED_PID, 0x01, 0x06)]), Connection::Absent);
        assert_eq!(detect(&[iface(DONGLE_PID, 0x01, 0x06)]), Connection::Absent);
        assert_eq!(
            detect(&[iface(DONGLE_PID, 0xFF02, 0x0002)]),
            Connection::Dongle
        );
        assert_eq!(
            detect(&[
                iface(DONGLE_PID, 0xFF02, 0x0002),
                iface(WIRED_PID, 0xFF00, 0x0001)
            ]),
            Connection::Cable
        );
    }

    #[test]
    fn tracker_counts_from_the_last_cable_poll() {
        let mut t = ChargeTracker::default();
        // First poll on the dongle with no history: age unknown, nothing to save.
        let r = t.update(false, 1_000);
        assert_eq!((r.since_charge_min, r.save, r.changed), (None, false, None));
        // Plugged in: saved, no age while plugged.
        let r = t.update(true, 2_000);
        assert_eq!(
            (r.since_charge_min, r.save, r.changed),
            (None, true, Some(true))
        );
        // Still plugged, less than SAVE_EVERY_SECS later: no save.
        assert!(!t.update(true, 2_100).save);
        // Unplugged: saved, age counts from the last plugged poll (2_100).
        let r = t.update(false, 2_160);
        assert_eq!(
            (r.since_charge_min, r.save, r.changed),
            (Some(1), true, Some(false))
        );
        assert_eq!(
            t.update(false, 2_100 + 3 * 3600).since_charge_min,
            Some(180)
        );
    }

    #[test]
    fn tracker_saves_periodically_while_plugged() {
        let mut t = ChargeTracker::default();
        assert!(t.update(true, 0).save);
        assert!(!t.update(true, SAVE_EVERY_SECS - 1).save);
        assert!(t.update(true, SAVE_EVERY_SECS).save);
    }
}
