//! Battery providers, one per vendor / protocol.

#[cfg(target_os = "linux")]
mod bluetooth;
mod logitech;
mod logitech_hidpp;
mod nuphy;
mod razer;

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::Duration;

use crate::config::Config;
use crate::model::{Provider, Reading};

/// Builds every provider enabled in the config. Register new providers here.
pub fn build(cfg: &Config) -> Vec<Box<dyn Provider>> {
    let mut out: Vec<Box<dyn Provider>> = Vec::new();
    if cfg.razer.enabled {
        out.push(Box::new(razer::Razer::new(secs(cfg.razer.interval_secs))));
    }
    // G HUB only exists on Windows and macOS.
    if cfg.logitech.enabled && cfg!(any(windows, target_os = "macos")) {
        out.push(Box::new(logitech::Logitech::new(
            cfg.logitech.url.clone(),
            secs(cfg.logitech.interval_secs),
        )));
    }
    // On Windows and macOS G HUB already reports the same headset.
    let ghub_active = cfg.logitech.enabled && cfg!(any(windows, target_os = "macos"));
    if cfg.logitech_hidpp.enabled && !ghub_active {
        out.push(Box::new(logitech_hidpp::LogitechHidpp::new(secs(
            cfg.logitech_hidpp.interval_secs,
        ))));
    }
    if cfg.nuphy.enabled {
        out.push(Box::new(nuphy::NuPhy::new(secs(cfg.nuphy.interval_secs))));
    }
    #[cfg(target_os = "linux")]
    if cfg.bluetooth.enabled {
        out.push(Box::new(bluetooth::Bluetooth::new(secs(
            cfg.bluetooth.interval_secs,
        ))));
    }
    out
}

/// Polls every enabled provider once (for one-shot tools such as `peribatt-cli` or `--once`).
/// A provider that panics is reported as an error instead of taking the caller down.
pub fn poll_all(cfg: &Config) -> Vec<(&'static str, Result<Vec<Reading>, String>)> {
    build(cfg)
        .into_iter()
        .map(|mut p| {
            let result = catch_unwind(AssertUnwindSafe(|| p.poll()))
                .unwrap_or_else(|_| Err("the provider panicked".into()));
            (p.name(), result)
        })
        .collect()
}

fn secs(s: u64) -> Duration {
    Duration::from_secs(s.max(10))
}
