//! Cross-platform HID access through hidapi (hid.dll on Windows, hidraw on Linux, IOKit on macOS).
//!
//! On Windows every top-level collection of a device is its own interface (with its own
//! usage page / usage); on Linux each hidraw node is a whole USB interface. Providers should
//! therefore match on vendor/product id and, when it matters, try candidate interfaces in turn.

use std::ffi::CString;
use std::fmt;
use std::sync::Mutex;

use hidapi::HidApi;

/// A present HID interface.
#[derive(Clone, Debug)]
pub struct Interface {
    pub path: CString,
    pub vendor_id: u16,
    pub product_id: u16,
    pub usage_page: u16,
    pub usage: u16,
    pub product: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HidError {
    /// The HID library could not start (it is retried on the next call).
    Init(String),
    /// Listing the devices failed. The device list is unknown, not empty.
    Enumerate(String),
}

impl fmt::Display for HidError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Init(e) => write!(f, "HID library unavailable: {e}"),
            Self::Enumerate(e) => write!(f, "listing HID devices failed: {e}"),
        }
    }
}

impl std::error::Error for HidError {}

/// hidapi keeps global state, so one instance is shared by every provider thread.
/// `None` until it starts successfully; a failed start is retried on the next call.
static API: Mutex<Option<HidApi>> = Mutex::new(None);

fn with_api<R>(f: impl FnOnce(&mut HidApi) -> Result<R, HidError>) -> Result<R, HidError> {
    // A poisoned lock only means another thread panicked mid-call; the HidApi itself is
    // still usable, so recover it instead of failing every later call.
    let mut guard = API
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if guard.is_none() {
        *guard = Some(HidApi::new().map_err(|e| HidError::Init(e.to_string()))?);
    }
    match guard.as_mut() {
        Some(api) => f(api),
        None => Err(HidError::Init("not initialized".into())),
    }
}

/// Every HID interface currently present.
pub fn interfaces() -> Result<Vec<Interface>, HidError> {
    with_api(|api| {
        api.refresh_devices()
            .map_err(|e| HidError::Enumerate(e.to_string()))?;
        Ok(api
            .device_list()
            .map(|d| Interface {
                path: d.path().to_owned(),
                vendor_id: d.vendor_id(),
                product_id: d.product_id(),
                usage_page: d.usage_page(),
                usage: d.usage(),
                product: d
                    .product_string()
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty()),
            })
            .collect())
    })
}

pub struct HidDevice(hidapi::HidDevice);

impl HidDevice {
    /// On Windows hidapi falls back to opening without read/write access, which still allows
    /// feature reports on collections the system keeps for itself (mice, keyboards).
    pub fn open(interface: &Interface) -> Option<Self> {
        with_api(|api| {
            api.open_path(&interface.path)
                .map_err(|e| HidError::Enumerate(e.to_string()))
        })
        .ok()
        .map(HidDevice)
    }

    /// `buf[0]` must hold the report id (0 if the device does not use report ids).
    pub fn set_feature(&self, buf: &[u8]) -> bool {
        self.0.send_feature_report(buf).is_ok()
    }

    /// `buf[0]` must hold the report id; the answer overwrites `buf`.
    pub fn get_feature(&self, buf: &mut [u8]) -> bool {
        self.0.get_feature_report(buf).is_ok()
    }

    /// Sends an output report. `buf[0]` must hold the report id.
    pub fn write(&self, buf: &[u8]) -> bool {
        self.0.write(buf).is_ok()
    }

    /// Reads one input report: `Some(0)` when nothing arrived within `timeout_ms`, `None` on error.
    pub fn read_timeout(&self, buf: &mut [u8], timeout_ms: i32) -> Option<usize> {
        self.0.read_timeout(buf, timeout_ms).ok()
    }
}
