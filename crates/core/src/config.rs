//! User configuration, stored as TOML in `config.toml` inside [`app_dir`].

use serde::Deserialize;
use std::collections::HashMap;
use std::path::PathBuf;

use crate::logger::log;

const DEFAULT_CONFIG: &str = r#"# peribatt configuration
# After editing this file, restart peribatt (click the widget -> Quit, then start it again).

[general]
# Interface language: "auto" follows the system, "en" or "es" force one.
language = "auto"
# "widget": the battery of every device inside the taskbar, next to the tray.
# "tray": one notification-area icon per device (also used when the widget cannot be placed).
display = "widget"
# At or below this percentage the battery turns red and an alert is shown.
low_threshold = 15
# At or below this percentage the battery turns yellow.
warn_threshold = 30
# Show a notification when a device runs low.
notify_low = true
# Hide devices that are off or disconnected (otherwise they are shown in grey).
hide_disconnected = false
# When a device stops answering (for example, the mouse went to sleep), its last reading
# stays visible, dimmed, for this many minutes. After that it turns grey.
stale_minutes = 60

# Custom names. The key is the device id (listed in peribatt.log).
[general.names]
# "razer:00A4" = "Mouse"

[razer]
enabled = true
interval_secs = 60

[logitech]
# Reads the battery from Logitech G HUB, which must be running (Windows and macOS only).
enabled = true
interval_secs = 60
url = "ws://127.0.0.1:9010"

[logitech_hidpp]
# Logitech headsets straight through their USB dongle (HID++), without G HUB. Verified with
# the G733. On Windows and macOS it stays off while [logitech] (G HUB) is enabled, so the
# headset is not shown twice.
enabled = true
interval_secs = 60

[bluetooth]
# Linux only: the battery BlueZ reads from Bluetooth devices (standard Battery Service).
# It cannot tell whether the device is charging.
enabled = true
interval_secs = 60

[nuphy]
# NuPhy Halo75 V1. Its battery cannot be read: when enabled, the keyboard shows "?" and a
# bolt while plugged in, and the time since it was last unplugged otherwise. Plugging and
# unplugging are noticed right away; this interval only refreshes that time.
enabled = false
interval_secs = 60
"#;

#[derive(Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(default)]
pub struct Config {
    pub general: General,
    pub razer: ProviderCfg,
    pub logitech: LogitechCfg,
    pub logitech_hidpp: ProviderCfg,
    pub bluetooth: ProviderCfg,
    pub nuphy: ProviderCfg,
}

#[derive(Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(default)]
pub struct General {
    /// "auto", "en" or "es" (interpreted by the front-ends).
    pub language: String,
    pub display: String,
    pub low_threshold: u8,
    pub warn_threshold: u8,
    pub notify_low: bool,
    pub hide_disconnected: bool,
    pub stale_minutes: u64,
    pub names: HashMap<String, String>,
}

#[derive(Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(default)]
pub struct ProviderCfg {
    pub enabled: bool,
    pub interval_secs: u64,
}

#[derive(Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(default)]
pub struct LogitechCfg {
    pub enabled: bool,
    pub interval_secs: u64,
    pub url: String,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            general: General::default(),
            razer: ProviderCfg {
                enabled: true,
                interval_secs: 60,
            },
            logitech: LogitechCfg::default(),
            logitech_hidpp: ProviderCfg::default(),
            bluetooth: ProviderCfg::default(),
            nuphy: ProviderCfg {
                enabled: false,
                interval_secs: 60,
            },
        }
    }
}

impl Default for General {
    fn default() -> Self {
        General {
            language: "auto".into(),
            display: "widget".into(),
            low_threshold: 15,
            warn_threshold: 30,
            notify_low: true,
            hide_disconnected: false,
            stale_minutes: 60,
            names: HashMap::new(),
        }
    }
}

impl Default for ProviderCfg {
    fn default() -> Self {
        ProviderCfg {
            enabled: true,
            interval_secs: 60,
        }
    }
}

impl Default for LogitechCfg {
    fn default() -> Self {
        LogitechCfg {
            enabled: true,
            interval_secs: 60,
            url: "ws://127.0.0.1:9010".into(),
        }
    }
}

/// The peribatt data folder (config, log, saved state):
/// - Windows: `%APPDATA%\peribatt`. `dirs` asks the shell (`SHGetKnownFolderPath`), which also
///   works for processes started by Task Scheduler that lack the APPDATA variable;
/// - Linux: `$XDG_CONFIG_HOME/peribatt` or `~/.config/peribatt`;
/// - macOS: `~/Library/Application Support/peribatt`.
pub fn app_dir() -> PathBuf {
    dirs::config_dir()
        .or_else(|| std::env::var_os("APPDATA").map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("."))
        .join("peribatt")
}

pub fn config_path() -> PathBuf {
    app_dir().join("config.toml")
}

pub fn load() -> Config {
    let path = config_path();
    if !path.exists() {
        let _ = std::fs::create_dir_all(app_dir());
        if let Err(e) = std::fs::write(&path, DEFAULT_CONFIG) {
            log(&format!("could not create {}: {e}", path.display()));
        }
    }
    match std::fs::read_to_string(&path) {
        Ok(text) => match toml::from_str::<Config>(&text) {
            Ok(cfg) => cfg,
            Err(e) => {
                log(&format!("invalid config.toml, using defaults: {e}"));
                Config::default()
            }
        },
        Err(e) => {
            log(&format!("could not read {}: {e}", path.display()));
            Config::default()
        }
    }
}

#[cfg(test)]
mod tests {
    /// The commented file written on first run must mean exactly the built-in defaults.
    #[test]
    fn default_config_file_matches_defaults() {
        let cfg: super::Config = toml::from_str(super::DEFAULT_CONFIG).unwrap();
        assert_eq!(cfg, super::Config::default());
    }
}
