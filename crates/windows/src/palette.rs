//! Battery colors, shared by the taskbar widget and the tray icons so both always agree.

use crate::config::General;
use crate::render::Rgb;

/// The two configurable thresholds, in percent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Thresholds {
    /// At or below: red, and a low-battery alert.
    pub low: u8,
    /// At or below: yellow.
    pub warn: u8,
}

impl Thresholds {
    pub const fn from_config(general: &General) -> Self {
        Self {
            low: general.low_threshold,
            warn: general.warn_threshold,
        }
    }
}

impl Default for Thresholds {
    fn default() -> Self {
        Self::from_config(&General::default())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Charging,
    Low,
    Warn,
    Good,
}

impl Level {
    pub const fn of(percent: u8, charging: bool, t: Thresholds) -> Self {
        if charging {
            Self::Charging
        } else if percent <= t.low {
            Self::Low
        } else if percent <= t.warn {
            Self::Warn
        } else {
            Self::Good
        }
    }

    /// `(fill, text drawn over the fill)`.
    pub const fn colors(self) -> (Rgb, Rgb) {
        const WHITE: Rgb = Rgb(255, 255, 255);
        match self {
            Self::Charging => (Rgb(30, 120, 220), WHITE),
            Self::Low => (Rgb(205, 40, 40), WHITE),
            Self::Warn => (Rgb(240, 175, 20), Rgb(25, 25, 25)),
            Self::Good => (Rgb(40, 150, 70), WHITE),
        }
    }
}

/// Grey for devices that are off or not answering.
pub const fn off(light_taskbar: bool) -> Rgb {
    if light_taskbar {
        Rgb(165, 165, 170)
    } else {
        Rgb(95, 95, 100)
    }
}

/// The charging bolt, darker on a light taskbar so it stays visible.
pub const fn bolt(light_taskbar: bool) -> Rgb {
    if light_taskbar {
        Rgb(215, 150, 0)
    } else {
        Rgb(255, 205, 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_follow_the_thresholds() {
        let t = Thresholds { low: 15, warn: 30 };
        assert_eq!(Level::of(15, false, t), Level::Low);
        assert_eq!(Level::of(16, false, t), Level::Warn);
        assert_eq!(Level::of(30, false, t), Level::Warn);
        assert_eq!(Level::of(31, false, t), Level::Good);
        assert_eq!(Level::of(5, true, t), Level::Charging);
        let custom = Thresholds { low: 25, warn: 50 };
        assert_eq!(Level::of(20, false, custom), Level::Low);
        assert_eq!(Level::of(45, false, custom), Level::Warn);
    }
}
