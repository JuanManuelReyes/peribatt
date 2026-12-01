//! Logitech headsets straight through their USB dongle, with HID++ 2.0 and no G HUB.
//!
//! G HUB (see `logitech.rs`) only exists on Windows and macOS. Its headsets also answer the
//! HID++ 2.0 "ADC measurement" feature (0x1F20), which returns the battery voltage and the
//! charging state. Both requests below only read; nothing is written to the headset.
//!
//! Every message is a long HID++ report: report id `0x11`, 20 bytes in total, device index
//! `0xFF` (the dongle addresses the headset directly), on the interface whose usage page is
//! `0xFF43`. Byte 3 is `function << 4 | software id`; the software id is `0x0A`, the same one
//! HeadsetControl uses, so answers to G HUB or the kernel are not mistaken for ours.
//!
//! 1. Root `getFeature(0x1F20)`: `11 FF 00 0A 1F 20 00…` → `11 FF 00 0A <index> …`. An index
//!    of 0 means the device has no such feature, and it is not reported.
//! 2. ADC measurement, function 0: `11 FF <index> 0A 00…` → `11 FF <index> 0A <mV hi> <mV lo>
//!    <flags> …`. Flags: `0x01` discharging, `0x03` charging, `0x07` full; anything else is
//!    unknown. Voltage to percent uses the Linux kernel's curve.
//!
//! Other input reports (media keys on report id `0x02`, HID++ events) arrive on the same
//! interface and are skipped while waiting for the answer.
//!
//! Verified on 2026-12-01 on Linux with a Logitech G733 dongle (046D:0AFE): getFeature returned
//! index 0x08, and the measurement returned 3732 mV with flags 0x01 (about 64 %).
//!
//! Not verified on hardware: the HID++ error answer (`11 FF FF <index> <byte 3> <code>`),
//! assumed to mean the headset is off and shown as disconnected; the other G733 product ids;
//! Windows and macOS.
//!
//! Sources:
//! - Linux kernel, `drivers/hid/hid-logitech-hidpp.c` (`hidpp_root_get_feature`,
//!   `hidpp20_get_adc_measurement_1f20`, `hidpp20_map_adc_measurement_1f20` and the voltage
//!   table in `hidpp20_map_adc_measurement_1f20_capacity`):
//!   <https://github.com/torvalds/linux/blob/master/drivers/hid/hid-logitech-hidpp.c>
//! - HeadsetControl, `lib/devices/logitech_g633_g933_935.hpp` (G733 product ids, the same
//!   request with a fixed feature index 0x08): <https://github.com/Sapd/HeadsetControl>

use std::collections::HashSet;
use std::time::{Duration, Instant};

use crate::hid::{self, HidDevice};
use crate::logger::log;
use crate::model::{DeviceKind, Provider, Reading, Status};

const LOGITECH_VID: u16 = 0x046D;
const HIDPP_USAGE_PAGE: u16 = 0xFF43;
const REPORT_SHORT: u8 = 0x10;
const REPORT_LONG: u8 = 0x11;
const REPORT_LEN: usize = 20;
const DEVICE_INDEX: u8 = 0xFF;
const SOFTWARE_ID: u8 = 0x0A;
const ROOT_FEATURE_INDEX: u8 = 0x00;
/// HID++ 2.0 error answers put this in the feature index byte.
const ERROR_FEATURE_INDEX: u8 = 0xFF;
const FN_ROOT_GET_FEATURE: u8 = 0;
const FN_ADC_GET_MEASUREMENT: u8 = 0;
const FEATURE_ADC_MEASUREMENT: u16 = 0x1F20;

const ADC_DISCHARGING: u8 = 0x01;
const ADC_CHARGING: u8 = 0x03;
const ADC_FULL: u8 = 0x07;

const ANSWER_TIMEOUT: Duration = Duration::from_millis(1000);
const READ_SLICE_MS: i32 = 100;
/// Bounds the wait even if the dongle keeps sending unrelated reports.
const MAX_READS: usize = 32;
/// Larger than any report on these dongles (the longest is 62 bytes).
const READ_BUF_LEN: usize = 64;

/// Product id and name. Only 0x0AFE was verified; the other two come from HeadsetControl.
const KNOWN_DEVICES: [(u16, &str); 3] = [
    (0x0AFE, "Logitech G733"),
    (0x0AB5, "Logitech G733"),
    (0x0B1F, "Logitech G733"),
];

/// Lowest voltage (mV) for 100 %, 99 % … 1 %, copied from the Linux kernel
/// (`hidpp20_map_adc_measurement_1f20_capacity`).
const VOLTAGE_CURVE_MV: [u16; 100] = [
    4030, 4024, 4018, 4011, 4003, 3994, 3985, 3975, 3963, 3951, 3937, 3922, 3907, 3893, 3880, 3868,
    3857, 3846, 3837, 3828, 3820, 3812, 3805, 3798, 3791, 3785, 3779, 3773, 3768, 3762, 3757, 3752,
    3747, 3742, 3738, 3733, 3729, 3724, 3720, 3716, 3712, 3708, 3704, 3700, 3696, 3692, 3688, 3685,
    3681, 3677, 3674, 3670, 3667, 3663, 3660, 3657, 3653, 3650, 3646, 3643, 3640, 3637, 3633, 3630,
    3627, 3624, 3620, 3617, 3614, 3611, 3608, 3604, 3601, 3598, 3595, 3592, 3589, 3585, 3582, 3579,
    3576, 3573, 3569, 3566, 3563, 3560, 3556, 3553, 3550, 3546, 3543, 3539, 3536, 3532, 3529, 3525,
    3499, 3466, 3433, 3399,
];

/// The device I/O this provider needs, so tests can replace the dongle with a script.
trait Link {
    fn send(&mut self, report: &[u8]) -> bool;
    /// Same contract as [`HidDevice::read_timeout`].
    fn recv(&mut self, buf: &mut [u8], timeout_ms: i32) -> Option<usize>;
}

impl Link for HidDevice {
    fn send(&mut self, report: &[u8]) -> bool {
        self.write(report)
    }

    fn recv(&mut self, buf: &mut [u8], timeout_ms: i32) -> Option<usize> {
        self.read_timeout(buf, timeout_ms)
    }
}

fn request(feature_index: u8, function: u8, params: &[u8]) -> [u8; REPORT_LEN] {
    let mut r = [0u8; REPORT_LEN];
    r[0] = REPORT_LONG;
    r[1] = DEVICE_INDEX;
    r[2] = feature_index;
    r[3] = (function << 4) | SOFTWARE_ID;
    for (slot, p) in r[4..].iter_mut().zip(params) {
        *slot = *p;
    }
    r
}

#[derive(Debug, PartialEq, Eq)]
enum Answer {
    Match,
    Error(u8),
    Other,
}

fn classify(request: &[u8; REPORT_LEN], answer: &[u8]) -> Answer {
    let [report_id, device, index, function, rest @ ..] = answer else {
        return Answer::Other;
    };
    if !matches!(*report_id, REPORT_SHORT | REPORT_LONG) || *device != DEVICE_INDEX {
        return Answer::Other;
    }
    if *index == request[2] && *function == request[3] {
        return Answer::Match;
    }
    if *index == ERROR_FEATURE_INDEX
        && *function == request[2]
        && let [failed_function, code, ..] = rest
        && *failed_function == request[3]
    {
        return Answer::Error(*code);
    }
    Answer::Other
}

#[derive(Debug, PartialEq, Eq)]
enum Exchange {
    Io,
    Timeout,
    /// HID++ error code.
    Error(u8),
}

fn transact(link: &mut impl Link, req: &[u8; REPORT_LEN]) -> Result<[u8; REPORT_LEN], Exchange> {
    if !link.send(req) {
        return Err(Exchange::Io);
    }
    let start = Instant::now();
    for _ in 0..MAX_READS {
        if start.elapsed() >= ANSWER_TIMEOUT {
            break;
        }
        let mut buf = [0u8; READ_BUF_LEN];
        let n = link.recv(&mut buf, READ_SLICE_MS).ok_or(Exchange::Io)?;
        let answer = buf.get(..n).unwrap_or(&buf);
        match classify(req, answer) {
            Answer::Match => {
                let mut out = [0u8; REPORT_LEN];
                for (slot, b) in out.iter_mut().zip(answer) {
                    *slot = *b;
                }
                return Ok(out);
            }
            Answer::Error(code) => return Err(Exchange::Error(code)),
            Answer::Other => {}
        }
    }
    Err(Exchange::Timeout)
}

fn voltage_to_percent(mv: u16) -> u8 {
    VOLTAGE_CURVE_MV
        .iter()
        .position(|&floor| mv >= floor)
        .map_or(0, |i| {
            u8::try_from(VOLTAGE_CURVE_MV.len() - i).expect("the curve has 100 entries")
        })
}

fn status_from_adc(mv: u16, flags: u8) -> Status {
    if mv == 0 {
        return Status::NoResponse;
    }
    match flags {
        ADC_DISCHARGING => Status::Battery {
            percent: voltage_to_percent(mv),
            charging: false,
        },
        ADC_CHARGING => Status::Battery {
            percent: voltage_to_percent(mv),
            charging: true,
        },
        ADC_FULL => Status::Battery {
            percent: 100,
            charging: true,
        },
        _ => Status::NoResponse,
    }
}

/// `Ok(None)`: the device has no ADC measurement feature, so it is not a supported headset.
fn read_status(link: &mut impl Link) -> Result<Option<Status>, Exchange> {
    let get_feature = request(
        ROOT_FEATURE_INDEX,
        FN_ROOT_GET_FEATURE,
        &FEATURE_ADC_MEASUREMENT.to_be_bytes(),
    );
    let index = transact(link, &get_feature)?[4];
    if index == 0 {
        return Ok(None);
    }
    let answer = transact(link, &request(index, FN_ADC_GET_MEASUREMENT, &[]))?;
    let mv = u16::from_be_bytes([answer[4], answer[5]]);
    Ok(Some(status_from_adc(mv, answer[6])))
}

/// What to show when an exchange failed. `None`: the dongle could not be used at all.
fn status_after_failure(e: &Exchange) -> Option<Status> {
    match e {
        Exchange::Error(_) => Some(Status::Disconnected),
        Exchange::Timeout => Some(Status::NoResponse),
        Exchange::Io => None,
    }
}

fn known_name(pid: u16) -> Option<&'static str> {
    KNOWN_DEVICES
        .iter()
        .find(|(known, _)| *known == pid)
        .map(|(_, name)| *name)
}

pub struct LogitechHidpp {
    interval: Duration,
    /// Devices currently failing, to log the reason once per outage.
    failing: HashSet<u16>,
}

impl LogitechHidpp {
    pub fn new(interval: Duration) -> Self {
        Self {
            interval,
            failing: HashSet::new(),
        }
    }

    fn note_failure(&mut self, pid: u16, reason: &str) {
        if self.failing.insert(pid) {
            log(&format!("logitech_hidpp {pid:04X}: {reason}"));
        }
    }

    fn poll_device(&mut self, iface: &hid::Interface) -> Option<Status> {
        let pid = iface.product_id;
        let Some(mut dev) = HidDevice::open(iface) else {
            self.note_failure(pid, "could not open the HID++ interface");
            return None;
        };
        match read_status(&mut dev) {
            Ok(status) => {
                self.failing.remove(&pid);
                status
            }
            Err(e) => {
                self.note_failure(pid, &format!("no battery answer ({e:?})"));
                status_after_failure(&e)
            }
        }
    }
}

impl Provider for LogitechHidpp {
    fn name(&self) -> &'static str {
        "logitech_hidpp"
    }

    fn interval(&self) -> Duration {
        self.interval
    }

    fn poll(&mut self) -> Result<Vec<Reading>, String> {
        let mut done: HashSet<u16> = HashSet::new();
        let mut readings = Vec::new();
        for iface in hid::interfaces().map_err(|e| e.to_string())? {
            if iface.vendor_id != LOGITECH_VID || iface.usage_page != HIDPP_USAGE_PAGE {
                continue;
            }
            let pid = iface.product_id;
            let Some(name) = known_name(pid) else {
                continue;
            };
            if !done.insert(pid) {
                continue;
            }
            if let Some(status) = self.poll_device(&iface) {
                readings.push(Reading {
                    key: format!("logitech_hidpp:{pid:04X}"),
                    name: name.to_string(),
                    kind: DeviceKind::Headset,
                    status,
                });
            }
        }
        Ok(readings)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use super::*;

    /// Answers recorded from a G733 dongle on 2026-12-01.
    const ROOT_ANSWER: [u8; 20] = [
        0x11, 0xFF, 0x00, 0x0A, 0x08, 0x00, 0x04, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    ];
    const ADC_ANSWER: [u8; 20] = [
        0x11, 0xFF, 0x08, 0x0A, 0x0E, 0x94, 0x01, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    ];
    /// A media key report that can arrive between a request and its answer.
    const NOISE: [u8; 3] = [0x02, 0x00, 0x00];

    /// Plays back scripted input reports; an empty script means nothing arrives.
    struct FakeLink {
        script: VecDeque<Vec<u8>>,
        sent: Vec<Vec<u8>>,
    }

    impl FakeLink {
        fn new(script: &[&[u8]]) -> Self {
            Self {
                script: script.iter().map(|r| r.to_vec()).collect(),
                sent: Vec::new(),
            }
        }
    }

    impl Link for FakeLink {
        fn send(&mut self, report: &[u8]) -> bool {
            self.sent.push(report.to_vec());
            true
        }

        fn recv(&mut self, buf: &mut [u8], _timeout_ms: i32) -> Option<usize> {
            let Some(report) = self.script.pop_front() else {
                return Some(0);
            };
            buf[..report.len()].copy_from_slice(&report);
            Some(report.len())
        }
    }

    fn error_answer(req: &[u8; REPORT_LEN], code: u8) -> Vec<u8> {
        let mut a = vec![0u8; REPORT_LEN];
        a[0] = REPORT_LONG;
        a[1] = DEVICE_INDEX;
        a[2] = ERROR_FEATURE_INDEX;
        a[3] = req[2];
        a[4] = req[3];
        a[5] = code;
        a
    }

    #[test]
    fn requests_match_the_recorded_bytes() {
        let root = request(0x00, 0, &[0x1F, 0x20]);
        assert_eq!(root[..6], [0x11, 0xFF, 0x00, 0x0A, 0x1F, 0x20]);
        assert!(root[6..].iter().all(|b| *b == 0));
        let adc = request(0x08, 0, &[]);
        assert_eq!(adc[..4], [0x11, 0xFF, 0x08, 0x0A]);
        assert!(adc[4..].iter().all(|b| *b == 0));
    }

    #[test]
    fn answers_are_classified() {
        let req = request(0x08, 0, &[]);
        assert_eq!(classify(&req, &ADC_ANSWER), Answer::Match);
        assert_eq!(classify(&req, &NOISE), Answer::Other);
        assert_eq!(classify(&req, &ROOT_ANSWER), Answer::Other);
        assert_eq!(
            classify(&req, &error_answer(&req, 0x05)),
            Answer::Error(0x05)
        );
        assert_eq!(classify(&req, &[]), Answer::Other);
    }

    #[test]
    fn voltage_follows_the_kernel_curve() {
        assert_eq!(voltage_to_percent(4100), 100);
        assert_eq!(voltage_to_percent(4030), 100);
        assert_eq!(voltage_to_percent(4024), 99);
        assert_eq!(voltage_to_percent(3732), 64);
        assert_eq!(voltage_to_percent(3400), 1);
        assert_eq!(voltage_to_percent(3399), 1);
        assert_eq!(voltage_to_percent(3398), 0);
        assert_eq!(voltage_to_percent(0), 0);
    }

    #[test]
    fn adc_flags_give_the_status() {
        let discharging = Status::Battery {
            percent: 64,
            charging: false,
        };
        let charging = Status::Battery {
            percent: 64,
            charging: true,
        };
        let full = Status::Battery {
            percent: 100,
            charging: true,
        };
        assert_eq!(status_from_adc(3732, 0x01), discharging);
        assert_eq!(status_from_adc(3732, 0x03), charging);
        assert_eq!(status_from_adc(3732, 0x07), full);
        assert_eq!(status_from_adc(3732, 0x0F), Status::NoResponse);
        assert_eq!(status_from_adc(0, 0x01), Status::NoResponse);
    }

    #[test]
    fn recorded_answers_give_the_battery() {
        let mut link = FakeLink::new(&[&ROOT_ANSWER, &ADC_ANSWER]);
        let battery = Status::Battery {
            percent: 64,
            charging: false,
        };
        assert_eq!(read_status(&mut link), Ok(Some(battery)));
        assert_eq!(link.sent.len(), 2);
        assert_eq!(link.sent[1][2], 0x08);
    }

    #[test]
    fn unrelated_reports_are_skipped() {
        let mut link = FakeLink::new(&[&NOISE, &ROOT_ANSWER, &NOISE, &ADC_ANSWER]);
        assert!(matches!(
            read_status(&mut link),
            Ok(Some(Status::Battery { .. }))
        ));
    }

    #[test]
    fn a_device_without_the_feature_is_not_reported() {
        let mut root = ROOT_ANSWER;
        root[4] = 0;
        let mut link = FakeLink::new(&[&root]);
        assert_eq!(read_status(&mut link), Ok(None));
    }

    #[test]
    fn an_error_answer_means_disconnected() {
        let req = request(0x00, 0, &[0x1F, 0x20]);
        let mut link = FakeLink::new(&[&error_answer(&req, 0x09)]);
        let e = read_status(&mut link).unwrap_err();
        assert_eq!(e, Exchange::Error(0x09));
        assert_eq!(status_after_failure(&e), Some(Status::Disconnected));
    }

    #[test]
    fn silence_means_no_response() {
        let mut link = FakeLink::new(&[]);
        let e = read_status(&mut link).unwrap_err();
        assert_eq!(e, Exchange::Timeout);
        assert_eq!(status_after_failure(&e), Some(Status::NoResponse));
    }
}
