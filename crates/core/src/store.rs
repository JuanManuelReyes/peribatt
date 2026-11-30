//! Device state shared by every front-end.
//!
//! [`DeviceStore`] merges provider updates, keeps a device's last battery value visible for a
//! while after it stops answering, decides when a low-battery alert is due, and orders the
//! devices for display. It has no UI and takes the current time as a parameter, so every rule
//! is unit-tested. Front-ends react to the [`Event`]s it returns (redraw an icon, show an
//! alert, write a log line).

use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::model::{DeviceKind, Reading, Status, Update};

/// Battery margin above the low threshold before a new low-battery alert can fire again.
const LOW_ALERT_HYSTERESIS: u8 = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rules {
    /// How long the last battery value stays visible after a device stops answering.
    pub stale_window: Duration,
    /// At or below this percentage (and not charging) a low-battery alert is due.
    pub low_threshold: u8,
}

/// One known device. Devices are never removed, so their index is stable.
#[derive(Clone, Debug)]
pub struct Device {
    /// Latest reading from the provider.
    pub reading: Reading,
    pub provider: &'static str,
    /// Last real battery value and when it was read.
    last_good: Option<(Status, Instant)>,
    /// A low-battery alert was already raised for the current discharge.
    low_alerted: bool,
}

/// What to display for a device after applying the "keep the last value" rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct View {
    pub status: Status,
    /// Set when `status` is an old battery value shown because the device stopped answering.
    pub stale_for: Option<Duration>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// A device was seen for the first time (index into [`DeviceStore::devices`]).
    Added(usize),
    /// A known device got a new reading. `from` is its previous status.
    Updated { index: usize, from: Status },
    /// A device just went low (fresh reading, not charging): show an alert.
    LowBattery { index: usize, percent: u8 },
    /// A provider failed, or failed differently than last time.
    ProviderFailed {
        provider: &'static str,
        message: String,
    },
    /// A provider that was failing works again.
    ProviderRecovered(&'static str),
}

pub struct DeviceStore {
    rules: Rules,
    devices: Vec<Device>,
    /// Last error per provider, to report each failure once.
    failing: HashMap<&'static str, String>,
}

impl DeviceStore {
    pub fn new(rules: Rules) -> Self {
        Self {
            rules,
            devices: Vec::new(),
            failing: HashMap::new(),
        }
    }

    pub fn devices(&self) -> &[Device] {
        &self.devices
    }

    /// Merges one provider update and returns what changed.
    pub fn apply(&mut self, update: Update, now: Instant) -> Vec<Event> {
        let mut events = Vec::new();
        let readings = match update.result {
            Ok(readings) => {
                if self.failing.remove(update.provider).is_some() {
                    events.push(Event::ProviderRecovered(update.provider));
                }
                readings
            }
            Err(message) => {
                if self.failing.get(update.provider) != Some(&message) {
                    self.failing.insert(update.provider, message.clone());
                    events.push(Event::ProviderFailed {
                        provider: update.provider,
                        message,
                    });
                }
                Vec::new()
            }
        };
        self.mark_missing(update.provider, &readings, now, &mut events);
        for reading in readings {
            match self.index_of(&reading.key) {
                Some(index) => self.update(index, reading, now, &mut events),
                None => self.add(update.provider, reading, now, &mut events),
            }
        }
        events
    }

    /// Devices of `provider` that it did not report this time count as not answering
    /// (unless they are known to be off).
    fn mark_missing(
        &mut self,
        provider: &str,
        readings: &[Reading],
        now: Instant,
        events: &mut Vec<Event>,
    ) {
        let missing: Vec<usize> = (0..self.devices.len())
            .filter(|&i| {
                let d = &self.devices[i];
                d.provider == provider && !readings.iter().any(|r| r.key == d.reading.key)
            })
            .collect();
        for index in missing {
            let mut reading = self.devices[index].reading.clone();
            if reading.status != Status::Disconnected {
                reading.status = Status::NoResponse;
            }
            self.update(index, reading, now, events);
        }
    }

    fn index_of(&self, key: &str) -> Option<usize> {
        self.devices.iter().position(|d| d.reading.key == key)
    }

    fn add(
        &mut self,
        provider: &'static str,
        reading: Reading,
        now: Instant,
        events: &mut Vec<Event>,
    ) {
        let index = self.devices.len();
        self.devices.push(Device {
            last_good: is_battery(reading.status).then_some((reading.status, now)),
            reading,
            provider,
            low_alerted: false,
        });
        events.push(Event::Added(index));
        self.check_low(index, events);
    }

    fn update(&mut self, index: usize, reading: Reading, now: Instant, events: &mut Vec<Event>) {
        let device = &mut self.devices[index];
        let from = device.reading.status;
        if is_battery(reading.status) {
            device.last_good = Some((reading.status, now));
        }
        device.reading = reading;
        events.push(Event::Updated { index, from });
        self.check_low(index, events);
    }

    /// Raises one alert per discharge. Only fresh readings count; the alert re-arms once the
    /// device charges or climbs `LOW_ALERT_HYSTERESIS` points above the threshold.
    fn check_low(&mut self, index: usize, events: &mut Vec<Event>) {
        let low = self.rules.low_threshold;
        let device = &mut self.devices[index];
        match device.reading.status {
            Status::Battery {
                percent,
                charging: false,
            } if percent <= low => {
                if !device.low_alerted {
                    device.low_alerted = true;
                    events.push(Event::LowBattery { index, percent });
                }
            }
            Status::Battery { percent, charging }
                if charging || percent > low.saturating_add(LOW_ALERT_HYSTERESIS) =>
            {
                device.low_alerted = false;
            }
            _ => {}
        }
    }

    /// What to show for device `index` at time `now`.
    pub fn view(&self, index: usize, now: Instant) -> View {
        let device = &self.devices[index];
        match (device.reading.status, device.last_good) {
            (Status::NoResponse, Some((status, at)))
                if now.saturating_duration_since(at) < self.rules.stale_window =>
            {
                View {
                    status,
                    stale_for: Some(now.saturating_duration_since(at)),
                }
            }
            (status, _) => View {
                status,
                stale_for: None,
            },
        }
    }

    /// Device indices in display order: mouse, keyboard, headset, others; then by key.
    pub fn display_order(&self) -> Vec<usize> {
        let mut order: Vec<usize> = (0..self.devices.len()).collect();
        order.sort_by(|&a, &b| {
            let (da, db) = (&self.devices[a].reading, &self.devices[b].reading);
            kind_rank(da.kind)
                .cmp(&kind_rank(db.kind))
                .then_with(|| da.key.cmp(&db.key))
        });
        order
    }
}

const fn is_battery(status: Status) -> bool {
    matches!(status, Status::Battery { .. })
}

const fn kind_rank(kind: DeviceKind) -> u8 {
    match kind {
        DeviceKind::Mouse => 0,
        DeviceKind::Keyboard => 1,
        DeviceKind::Headset => 2,
        DeviceKind::Other => 3,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RULES: Rules = Rules {
        stale_window: Duration::from_secs(3600),
        low_threshold: 15,
    };

    fn battery(percent: u8, charging: bool) -> Status {
        Status::Battery { percent, charging }
    }

    fn reading(key: &str, kind: DeviceKind, status: Status) -> Reading {
        Reading {
            key: key.into(),
            name: key.into(),
            kind,
            status,
        }
    }

    fn update(provider: &'static str, readings: Vec<Reading>) -> Update {
        Update {
            provider,
            result: Ok(readings),
        }
    }

    fn mouse(status: Status) -> Update {
        update("razer", vec![reading("razer:1", DeviceKind::Mouse, status)])
    }

    fn low_alerts(events: &[Event]) -> usize {
        events
            .iter()
            .filter(|e| matches!(e, Event::LowBattery { .. }))
            .count()
    }

    #[test]
    fn new_device_is_added_once() {
        let mut store = DeviceStore::new(RULES);
        let t = Instant::now();
        assert_eq!(
            store.apply(mouse(battery(80, false)), t),
            vec![Event::Added(0)]
        );
        let events = store.apply(mouse(battery(79, false)), t);
        assert_eq!(
            events,
            vec![Event::Updated {
                index: 0,
                from: battery(80, false)
            }]
        );
        assert_eq!(store.devices().len(), 1);
    }

    #[test]
    fn low_battery_alerts_once_per_discharge() {
        let mut store = DeviceStore::new(RULES);
        let t = Instant::now();
        assert_eq!(low_alerts(&store.apply(mouse(battery(14, false)), t)), 1);
        assert_eq!(low_alerts(&store.apply(mouse(battery(12, false)), t)), 0);
        // Recovering only slightly does not re-arm the alert…
        assert_eq!(low_alerts(&store.apply(mouse(battery(20, false)), t)), 0);
        assert_eq!(low_alerts(&store.apply(mouse(battery(14, false)), t)), 0);
        // …but climbing above threshold + hysteresis does.
        assert_eq!(low_alerts(&store.apply(mouse(battery(21, false)), t)), 0);
        assert_eq!(low_alerts(&store.apply(mouse(battery(15, false)), t)), 1);
    }

    #[test]
    fn charging_rearms_the_alert_and_never_alerts() {
        let mut store = DeviceStore::new(RULES);
        let t = Instant::now();
        assert_eq!(low_alerts(&store.apply(mouse(battery(10, false)), t)), 1);
        assert_eq!(low_alerts(&store.apply(mouse(battery(10, true)), t)), 0);
        assert_eq!(low_alerts(&store.apply(mouse(battery(9, false)), t)), 1);
    }

    #[test]
    fn last_value_stays_visible_until_the_stale_window_ends() {
        let mut store = DeviceStore::new(RULES);
        let t0 = Instant::now();
        store.apply(mouse(battery(84, false)), t0);
        store.apply(mouse(Status::NoResponse), t0 + Duration::from_secs(60));
        let soon = store.view(0, t0 + Duration::from_secs(600));
        assert_eq!(soon.status, battery(84, false));
        assert_eq!(soon.stale_for, Some(Duration::from_secs(600)));
        let later = store.view(0, t0 + RULES.stale_window + Duration::from_secs(1));
        assert_eq!(later.status, Status::NoResponse);
        assert_eq!(later.stale_for, None);
    }

    #[test]
    fn unreported_devices_stop_answering_but_off_devices_stay_off() {
        let mut store = DeviceStore::new(RULES);
        let t = Instant::now();
        store.apply(
            update(
                "logitech",
                vec![
                    reading("logitech:a", DeviceKind::Headset, battery(50, false)),
                    reading("logitech:b", DeviceKind::Headset, Status::Disconnected),
                ],
            ),
            t,
        );
        store.apply(update("logitech", Vec::new()), t);
        assert_eq!(store.devices()[0].reading.status, Status::NoResponse);
        assert_eq!(store.devices()[1].reading.status, Status::Disconnected);
    }

    #[test]
    fn provider_errors_are_reported_once_and_recovery_is_reported() {
        let mut store = DeviceStore::new(RULES);
        let t = Instant::now();
        let failed = || Update {
            provider: "logitech",
            result: Err("G HUB closed".into()),
        };
        let events = store.apply(failed(), t);
        assert!(matches!(events[..], [Event::ProviderFailed { .. }]));
        assert_eq!(
            store.apply(failed(), t),
            Vec::new(),
            "same error: reported only once"
        );
        let events = store.apply(update("logitech", Vec::new()), t);
        assert_eq!(events, vec![Event::ProviderRecovered("logitech")]);
    }

    #[test]
    fn display_order_is_mouse_keyboard_headset_then_key() {
        let mut store = DeviceStore::new(RULES);
        let t = Instant::now();
        store.apply(
            update(
                "x",
                vec![
                    reading("z-headset", DeviceKind::Headset, battery(1, false)),
                    reading("b-mouse", DeviceKind::Mouse, battery(1, false)),
                    reading("kbd", DeviceKind::Keyboard, battery(1, false)),
                    reading("a-mouse", DeviceKind::Mouse, battery(1, false)),
                ],
            ),
            t,
        );
        let keys: Vec<&str> = store
            .display_order()
            .into_iter()
            .map(|i| store.devices()[i].reading.key.as_str())
            .collect();
        assert_eq!(keys, ["a-mouse", "b-mouse", "kbd", "z-headset"]);
    }
}
