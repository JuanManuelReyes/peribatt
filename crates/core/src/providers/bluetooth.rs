//! Bluetooth devices on Linux, through BlueZ on the system D-Bus.
//!
//! BlueZ reads the standard Bluetooth Battery Service of every connected device and publishes
//! it as `org.bluez.Battery1.Percentage` next to the device's `org.bluez.Device1` object. One
//! `GetManagedObjects` call on `/` returns every device at once. This covers devices that the
//! vendor providers cannot reach over Bluetooth, such as a Razer mouse paired without its
//! receiver. BlueZ gives no charging state, so `charging` is always false.
//!
//! The key comes from `Device1.Modalias` (`usb:v068Ep00ACd0001` → `bluetooth:068E:00AC`),
//! or from the device name when there is none. The Bluetooth address is personal data: it is
//! never used as key and never logged.
//!
//! Linux only: Windows and macOS publish the same value through their own APIs, not done yet.
//!
//! Verified on 2026-12-01 on Kubuntu with a Razer Basilisk V3 Pro over Bluetooth LE
//! (Modalias `usb:v068Ep00ACd0001`, `Icon` `input-mouse`, 62 %, same value as UPower).
//!
//! References: <https://github.com/bluez/bluez/blob/master/doc/org.bluez.Battery.rst> and
//! <https://github.com/bluez/bluez/blob/master/doc/org.bluez.Device.rst>.

use std::collections::HashMap;
use std::time::Duration;

use dbus::arg::{PropMap, prop_cast};
use dbus::blocking::Connection;
use dbus::blocking::stdintf::org_freedesktop_dbus::ObjectManager;

use crate::logger::log;
use crate::model::{DeviceKind, Provider, Reading, Status};

const BLUEZ_SERVICE: &str = "org.bluez";
const DEVICE_IFACE: &str = "org.bluez.Device1";
const BATTERY_IFACE: &str = "org.bluez.Battery1";
const DBUS_TIMEOUT: Duration = Duration::from_secs(2);

/// What this provider needs from one BlueZ device object.
#[derive(Clone, Debug, Default)]
struct BtDevice {
    alias: Option<String>,
    name: Option<String>,
    icon: Option<String>,
    modalias: Option<String>,
    connected: bool,
    percentage: Option<u8>,
}

/// `usb:v068Ep00ACd0001` or `bluetooth:v068Ep00ACd0001` → `068E:00AC`.
fn key_from_modalias(modalias: &str) -> Option<String> {
    let (_, ids) = modalias.split_once(':')?;
    let vendor = ids.strip_prefix('v')?.get(..4)?;
    let product = ids.get(5..)?.strip_prefix('p')?.get(..4)?;
    let is_hex = |s: &str| s.chars().all(|c| c.is_ascii_hexdigit());
    (is_hex(vendor) && is_hex(product)).then(|| {
        format!(
            "{}:{}",
            vendor.to_ascii_uppercase(),
            product.to_ascii_uppercase()
        )
    })
}

/// Icon names follow the freedesktop naming spec, which BlueZ uses.
fn kind_from_icon(icon: Option<&str>) -> DeviceKind {
    match icon {
        Some("input-mouse") => DeviceKind::Mouse,
        Some("input-keyboard") => DeviceKind::Keyboard,
        Some("audio-headset" | "audio-headphones") => DeviceKind::Headset,
        _ => DeviceKind::Other,
    }
}

fn key_from_name(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect()
}

fn reading(device: &BtDevice) -> Option<Reading> {
    let percent = device.percentage.filter(|_| device.connected)?;
    let name = device.alias.clone().or_else(|| device.name.clone())?;
    let id = device
        .modalias
        .as_deref()
        .and_then(key_from_modalias)
        .unwrap_or_else(|| key_from_name(&name));
    Some(Reading {
        key: format!("bluetooth:{id}"),
        name,
        kind: kind_from_icon(device.icon.as_deref()),
        status: Status::Battery {
            percent: percent.min(100),
            charging: false,
        },
    })
}

/// Only connected devices with a battery; vanished ones are shown as disconnected by the store.
fn readings(devices: &[BtDevice]) -> Vec<Reading> {
    let mut out: Vec<Reading> = devices.iter().filter_map(reading).collect();
    out.sort_by(|a, b| a.key.cmp(&b.key));
    out
}

fn device_from_props(interfaces: &HashMap<String, PropMap>) -> Option<BtDevice> {
    let device = interfaces.get(DEVICE_IFACE)?;
    let text = |key: &str| prop_cast::<String>(device, key).cloned();
    Some(BtDevice {
        alias: text("Alias"),
        name: text("Name"),
        icon: text("Icon"),
        modalias: text("Modalias"),
        connected: prop_cast::<bool>(device, "Connected")
            .copied()
            .unwrap_or(false),
        percentage: interfaces
            .get(BATTERY_IFACE)
            .and_then(|battery| prop_cast::<u8>(battery, "Percentage").copied()),
    })
}

fn fetch(conn: &Connection) -> Result<Vec<BtDevice>, dbus::Error> {
    let objects = conn
        .with_proxy(BLUEZ_SERVICE, "/", DBUS_TIMEOUT)
        .get_managed_objects()?;
    Ok(objects.values().filter_map(device_from_props).collect())
}

pub struct Bluetooth {
    interval: Duration,
    /// Created on first use and dropped after an error, so a restarted D-Bus or BlueZ recovers.
    conn: Option<Connection>,
    /// Set while BlueZ is failing, to log the reason once per outage.
    failing: bool,
}

impl Bluetooth {
    pub fn new(interval: Duration) -> Self {
        Self {
            interval,
            conn: None,
            failing: false,
        }
    }

    fn query(&mut self) -> Result<Vec<BtDevice>, dbus::Error> {
        let conn = match self.conn.take() {
            Some(conn) => conn,
            None => Connection::new_system()?,
        };
        let devices = fetch(&conn)?;
        self.conn = Some(conn);
        Ok(devices)
    }
}

impl Provider for Bluetooth {
    fn name(&self) -> &'static str {
        "bluetooth"
    }

    fn interval(&self) -> Duration {
        self.interval
    }

    fn poll(&mut self) -> Result<Vec<Reading>, String> {
        match self.query() {
            Ok(devices) => {
                self.failing = false;
                Ok(readings(&devices))
            }
            Err(e) => {
                let reason = format!(
                    "BlueZ is not answering on D-Bus: {}",
                    e.message().unwrap_or("unknown error")
                );
                if !self.failing {
                    self.failing = true;
                    log(&format!("bluetooth: {reason}"));
                }
                Err(reason)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The Basilisk V3 Pro as BlueZ showed it on 2026-12-01.
    fn basilisk() -> BtDevice {
        BtDevice {
            alias: Some("BSK V3 PRO".into()),
            name: Some("BSK V3 PRO".into()),
            icon: Some("input-mouse".into()),
            modalias: Some("usb:v068Ep00ACd0001".into()),
            connected: true,
            percentage: Some(62),
        }
    }

    #[test]
    fn a_connected_device_with_battery_is_reported() {
        let out = readings(&[basilisk()]);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].key, "bluetooth:068E:00AC");
        assert_eq!(out[0].name, "BSK V3 PRO");
        assert_eq!(out[0].kind, DeviceKind::Mouse);
        assert_eq!(
            out[0].status,
            Status::Battery {
                percent: 62,
                charging: false
            }
        );
    }

    #[test]
    fn disconnected_or_battery_less_devices_are_not_reported() {
        let off = BtDevice {
            connected: false,
            ..basilisk()
        };
        let no_battery = BtDevice {
            percentage: None,
            ..basilisk()
        };
        assert!(readings(&[off, no_battery]).is_empty());
    }

    #[test]
    fn without_modalias_the_key_comes_from_the_name() {
        let device = BtDevice {
            modalias: None,
            ..basilisk()
        };
        assert_eq!(readings(&[device])[0].key, "bluetooth:bsk_v3_pro");
    }

    #[test]
    fn a_device_without_any_name_is_skipped() {
        let device = BtDevice {
            alias: None,
            name: None,
            ..basilisk()
        };
        assert!(readings(&[device]).is_empty());
    }

    #[test]
    fn percentage_is_capped() {
        let device = BtDevice {
            percentage: Some(150),
            ..basilisk()
        };
        assert_eq!(
            readings(&[device])[0].status,
            Status::Battery {
                percent: 100,
                charging: false
            }
        );
    }

    #[test]
    fn modalias_is_parsed() {
        assert_eq!(
            key_from_modalias("usb:v068Ep00ACd0001").as_deref(),
            Some("068E:00AC")
        );
        assert_eq!(
            key_from_modalias("bluetooth:v046dpb023d0001").as_deref(),
            Some("046D:B023")
        );
        assert_eq!(key_from_modalias("garbage"), None);
        assert_eq!(key_from_modalias("usb:v068E"), None);
        assert_eq!(key_from_modalias("usb:vZZZZp00ACd0001"), None);
    }

    #[test]
    fn icons_give_the_kind() {
        assert_eq!(kind_from_icon(Some("input-keyboard")), DeviceKind::Keyboard);
        assert_eq!(
            kind_from_icon(Some("audio-headphones")),
            DeviceKind::Headset
        );
        assert_eq!(kind_from_icon(Some("phone")), DeviceKind::Other);
        assert_eq!(kind_from_icon(None), DeviceKind::Other);
    }
}
