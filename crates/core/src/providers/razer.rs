//! Razer wireless mice/keyboards via the 90-byte Razer feature report (OpenRazer protocol).
//!
//! Verified on: Razer Mouse Dock Pro (1532:00A4) relaying the mouse battery, with Synapse 4
//! running at the same time. The dock only answers with transaction id 0xFF; other devices
//! use 0x1F or 0x3F. Until a device has answered, every id is tried; after that only the id
//! that worked is used, so a sleeping mouse costs one short query per poll instead of four.
//!
//! Many Razer devices (wired keyboards, mouse mats, headsets) have no battery and never
//! answer the battery query. A device is therefore only reported once it has returned a
//! battery reading. The product ids that did, and their transaction id, are kept in
//! `razer.json` (see [`crate::state`]), so a known mouse that is asleep at startup still
//! shows as "no response" instead of disappearing.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::thread::sleep;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::hid::{self, HidDevice};
use crate::logger::log;
use crate::model::{DeviceKind, Provider, Reading, Status};
use crate::state;

const RAZER_VID: u16 = 0x1532;
const REPORT_LEN: usize = 91; // report id + 90 bytes
const TRANSACTION_IDS: [u8; 4] = [0xFF, 0x1F, 0x3F, 0x9F];
const STATUS_BUSY: u8 = 0x01;
const STATUS_OK: u8 = 0x02;
const STATE_FILE: &str = "razer";

/// What `razer.json` keeps. Files written before `transaction_ids` existed still load.
#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Saved {
    /// Product ids that have returned a battery reading at least once.
    battery_pids: BTreeSet<u16>,
    /// Product id -> transaction id that answered.
    transaction_ids: BTreeMap<u16, u8>,
}

pub struct Razer {
    interval: Duration,
    /// What is persisted: devices known to have a battery and their transaction id.
    saved: Saved,
    /// Devices currently not answering (to log the reason once, not every poll).
    failing: HashSet<u16>,
}

impl Razer {
    pub fn new(interval: Duration) -> Self {
        Self {
            interval,
            saved: state::load(STATE_FILE),
            failing: HashSet::new(),
        }
    }

    /// Remembers that `pid` answered with `tid`, saving the state when it changed.
    fn remember(&mut self, pid: u16, tid: u8) {
        let new_device = self.saved.battery_pids.insert(pid);
        let new_tid = self.saved.transaction_ids.insert(pid, tid) != Some(tid);
        if (new_device || new_tid)
            && let Err(e) = state::save(STATE_FILE, &self.saved)
        {
            log(&format!("razer: could not save state: {e}"));
        }
    }
}

/// Transaction ids to try: only the one that worked before, or all of them.
fn transaction_order(known: Option<u8>) -> Vec<u8> {
    known.map_or_else(|| TRANSACTION_IDS.to_vec(), |tid| vec![tid])
}

/// What to show for a device after one poll: a reading, "no response" for a device known
/// to have a battery, or nothing for a device that has never answered.
fn status_for(reading: Option<(u8, bool)>, known: bool) -> Option<Status> {
    match reading {
        Some((percent, charging)) => Some(Status::Battery { percent, charging }),
        // Asleep and switched off look the same from the receiver.
        None if known => Some(Status::NoResponse),
        None => None,
    }
}

enum QueryError {
    Io,
    /// No usable answer: `Some(status)` when the device refused (timeout / not supported:
    /// wrong transaction id, or the wireless device behind the receiver is asleep or off),
    /// `None` when our answer never showed up in the shared buffer.
    Refused(Option<u8>),
}

fn build_request(tid: u8, class: u8, id: u8, size: u8) -> [u8; REPORT_LEN] {
    let mut r = [0u8; REPORT_LEN];
    {
        let p = &mut r[1..];
        p[1] = tid;
        p[5] = size;
        p[6] = class;
        p[7] = id;
        p[88] = p[2..88].iter().fold(0, |acc, b| acc ^ b);
    }
    r
}

/// Sends one command and returns the 90-byte answer.
///
/// The device has a single answer buffer shared with Synapse, which can stream lighting
/// commands (class 0x0F) about 20 times per second. Our answer is only visible for a few
/// milliseconds, so the buffer is read in a tight loop right after the request: "busy"
/// and answers to other commands are skipped until ours shows up (measured: ~8 ms).
fn query(dev: &HidDevice, tid: u8, class: u8, id: u8) -> Result<[u8; 90], QueryError> {
    let template = build_request(tid, class, id, 0x02);
    for _attempt in 0..3 {
        if !dev.set_feature(&template) {
            return Err(QueryError::Io);
        }
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(250) {
            let mut resp = [0u8; REPORT_LEN];
            if !dev.get_feature(&mut resp) {
                return Err(QueryError::Io);
            }
            let mut p = [0u8; 90];
            p.copy_from_slice(&resp[1..]);
            if p[6] == class && p[7] == id {
                match p[0] {
                    STATUS_OK => return Ok(p),
                    STATUS_BUSY => {}
                    s => return Err(QueryError::Refused(Some(s))),
                }
            }
            sleep(Duration::from_millis(1));
        }
        sleep(Duration::from_millis(50));
    }
    Err(QueryError::Refused(None))
}

/// Razer reports the charge as 0–255; rounds to the nearest percent.
fn raw_to_percent(raw: u8) -> u8 {
    u8::try_from((u32::from(raw) * 100 + 127) / 255).unwrap_or(100)
}

fn friendly_name(pid: u16, product: Option<String>) -> String {
    match pid {
        0x00A4 => "Razer (Mouse Dock Pro)".to_string(),
        _ => product.unwrap_or_else(|| format!("Razer {pid:04X}")),
    }
}

impl Razer {
    fn read_battery(
        &mut self,
        dev: &HidDevice,
        pid: u16,
    ) -> Result<Option<(u8, bool)>, QueryError> {
        let mut outcomes: Vec<String> = Vec::new();
        for tid in transaction_order(self.saved.transaction_ids.get(&pid).copied()) {
            match query(dev, tid, 0x07, 0x80) {
                Ok(p) => {
                    self.remember(pid, tid);
                    self.failing.remove(&pid);
                    let percent = raw_to_percent(p[9]);
                    let charging = query(dev, tid, 0x07, 0x84).is_ok_and(|c| c[9] == 1);
                    return Ok(Some((percent, charging)));
                }
                Err(QueryError::Refused(s)) => outcomes.push(match s {
                    Some(s) => format!("{tid:#04x}: status {s}"),
                    None => format!("{tid:#04x}: answer never seen"),
                }),
                Err(e) => return Err(e),
            }
        }
        if self.failing.insert(pid) {
            log(&format!(
                "razer {pid:04X}: no battery answer ({})",
                outcomes.join(", ")
            ));
        }
        Ok(None)
    }
}

impl Provider for Razer {
    fn name(&self) -> &'static str {
        "razer"
    }

    fn interval(&self) -> Duration {
        self.interval
    }

    fn poll(&mut self) -> Result<Vec<Reading>, String> {
        let mut readings: Vec<Reading> = Vec::new();
        let mut done: HashSet<u16> = HashSet::new();
        let mut candidates: Vec<hid::Interface> = hid::interfaces()
            .map_err(|e| e.to_string())?
            .into_iter()
            .filter(|i| i.vendor_id == RAZER_VID)
            .collect();
        // The battery report lives on the mouse (0x01/0x02) or keyboard (0x01/0x06) collection
        // (Windows lists each collection separately); interfaces without the 91-byte report
        // simply reject the request, and the next candidate is tried.
        candidates.sort_by_key(|i| match (i.usage_page, i.usage) {
            (0x01, 0x02 | 0x06) => 0,
            (0x01, _) => 1,
            _ => 2,
        });
        for iface in candidates {
            let pid = iface.product_id;
            if done.contains(&pid) {
                continue;
            }
            let Some(dev) = HidDevice::open(&iface) else {
                continue;
            };
            let kind = match (iface.usage_page, iface.usage) {
                (0x01, 0x06) => DeviceKind::Keyboard,
                (0x01, 0x02) => DeviceKind::Mouse,
                _ => DeviceKind::Other,
            };
            let Ok(reading) = self.read_battery(&dev, pid) else {
                continue; // not the battery interface: try the next one
            };
            done.insert(pid);
            let known = self.saved.battery_pids.contains(&pid);
            let Some(status) = status_for(reading, known) else {
                continue; // never had a battery reading: probably a device without battery
            };
            readings.push(Reading {
                key: format!("razer:{pid:04X}"),
                name: friendly_name(pid, iface.product.clone()),
                kind,
                status,
            });
        }
        Ok(readings)
    }
}

#[cfg(test)]
mod tests {
    use crate::model::Status;

    #[test]
    fn only_known_devices_are_reported_without_a_reading() {
        let battery = Status::Battery {
            percent: 84,
            charging: false,
        };
        assert_eq!(super::status_for(Some((84, false)), false), Some(battery));
        assert_eq!(super::status_for(None, true), Some(Status::NoResponse));
        assert_eq!(super::status_for(None, false), None);
    }

    #[test]
    fn only_the_known_transaction_id_is_tried() {
        assert_eq!(super::transaction_order(Some(0xFF)), vec![0xFF]);
        assert_eq!(
            super::transaction_order(None),
            super::TRANSACTION_IDS.to_vec()
        );
    }

    #[test]
    fn state_files_without_transaction_ids_still_load() {
        let old: super::Saved = serde_json::from_str(r#"{"battery_pids":[164]}"#).unwrap();
        assert!(old.battery_pids.contains(&0x00A4));
        assert!(old.transaction_ids.is_empty());
    }

    #[test]
    fn raw_charge_to_percent() {
        assert_eq!(super::raw_to_percent(0), 0);
        assert_eq!(super::raw_to_percent(240), 94); // read from the Mouse Dock Pro, Synapse showed 94 %
        assert_eq!(super::raw_to_percent(255), 100);
    }

    #[test]
    fn crc_matches_openrazer() {
        let r = super::build_request(0xFF, 0x07, 0x80, 0x02);
        // xor of bytes 2..88 of the payload: size(0x02) ^ class(0x07) ^ id(0x80)
        assert_eq!(r[1 + 88], 0x02 ^ 0x07 ^ 0x80);
        assert_eq!(r[1 + 1], 0xFF);
    }
}
