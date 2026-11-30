//! User-facing text of peribatt's front-ends.
//!
//! English is the base language and Spanish is a translation. Every text is a `match` over
//! [`Lang`], so adding a language without translating everything does not compile.
//! Log lines are not translated: they are always English.
//!
//! To add a language: add a [`Lang`] variant, teach [`Lang::from_tag`] its code, and
//! complete every `match` the compiler then points at.

use peribatt_core::model::{DeviceKind, Status};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    En,
    Es,
}

impl Lang {
    /// From the `language` config value: `"auto"` (or empty) for the system language, or a
    /// language code such as `"en"`, `"es"` or `"es-AR"`. Unsupported codes fall back to
    /// English.
    pub fn from_setting(setting: &str) -> Self {
        let setting = setting.trim();
        if setting.is_empty() || setting.eq_ignore_ascii_case("auto") {
            Self::system()
        } else {
            Self::from_tag(setting)
        }
    }

    /// The user's interface language, English if it is not supported.
    pub fn system() -> Self {
        system_lang()
    }

    /// From a language tag such as `"es-AR"`, `"es_UY.UTF-8"` or `"en-US"`.
    fn from_tag(tag: &str) -> Self {
        match tag.get(..2).map(str::to_ascii_lowercase).as_deref() {
            Some("es") => Self::Es,
            _ => Self::En,
        }
    }
}

#[cfg(windows)]
fn system_lang() -> Lang {
    use windows_sys::Win32::Globalization::GetUserDefaultUILanguage;
    /// Primary language id of Spanish (`LANG_SPANISH`), the low 10 bits of a `LANGID`.
    const LANG_SPANISH: u16 = 0x0A;
    const PRIMARY_LANGUAGE_MASK: u16 = 0x3FF;
    // SAFETY: takes no arguments and only reads the current user's settings.
    let id = unsafe { GetUserDefaultUILanguage() };
    if id & PRIMARY_LANGUAGE_MASK == LANG_SPANISH {
        Lang::Es
    } else {
        Lang::En
    }
}

#[cfg(not(windows))]
fn system_lang() -> Lang {
    system_tag().map_or(Lang::En, |tag| Lang::from_tag(&tag))
}

#[cfg(not(windows))]
fn system_tag() -> Option<String> {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .filter_map(|var| std::env::var(var).ok())
        .find(|v| !v.is_empty() && v != "C" && v != "POSIX")
}

/// Fixed texts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Msg {
    MenuRefresh,
    MenuStartWithWindows,
    MenuOpenSettingsFolder,
    MenuQuit,
    MenuSearching,
    LowBatteryTitle,
    NoDevices,
    WindowsOnly,
    CliUsage,
}

/// Compact age for the widget, the same in every language: `"45m"`, `"5h"`, `"3d"`.
pub fn short_age(mins: u32) -> String {
    match mins {
        0..60 => format!("{mins}m"),
        60..2880 => format!("{}h", mins / 60),
        _ => format!("{}d", mins / 1440),
    }
}

/// All the wording for one language.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Text {
    lang: Lang,
}

impl Text {
    pub const fn new(lang: Lang) -> Self {
        Self { lang }
    }

    pub const fn lang(self) -> Lang {
        self.lang
    }

    pub const fn get(self, msg: Msg) -> &'static str {
        match self.lang {
            Lang::En => match msg {
                Msg::MenuRefresh => "Refresh now",
                Msg::MenuStartWithWindows => "Start with Windows",
                Msg::MenuOpenSettingsFolder => "Open settings folder",
                Msg::MenuQuit => "Quit",
                Msg::MenuSearching => "Looking for devices…",
                Msg::LowBatteryTitle => "Low battery",
                Msg::NoDevices => "no devices",
                Msg::WindowsOnly => {
                    "peribatt (the taskbar widget) only runs on Windows. On this system, use peribatt-cli."
                }
                Msg::CliUsage => {
                    "peribatt-cli: battery of wireless peripherals\n\n\
                     Usage:\n  \
                     peribatt-cli           one line per device\n  \
                     peribatt-cli --json    the same as JSON (for status bars and scripts)\n\n\
                     Settings are read from peribatt's folder (config.toml), shared with the widget."
                }
            },
            Lang::Es => match msg {
                Msg::MenuRefresh => "Actualizar ahora",
                Msg::MenuStartWithWindows => "Iniciar con Windows",
                Msg::MenuOpenSettingsFolder => "Abrir carpeta de configuración",
                Msg::MenuQuit => "Salir",
                Msg::MenuSearching => "Buscando dispositivos…",
                Msg::LowBatteryTitle => "Batería baja",
                Msg::NoDevices => "sin dispositivos",
                Msg::WindowsOnly => {
                    "peribatt (el widget de la barra de tareas) solo funciona en Windows. En este sistema, usá peribatt-cli."
                }
                Msg::CliUsage => {
                    "peribatt-cli: batería de periféricos inalámbricos\n\n\
                     Uso:\n  \
                     peribatt-cli           una línea por dispositivo\n  \
                     peribatt-cli --json    lo mismo en JSON (para barras de estado y scripts)\n\n\
                     La configuración se lee de la carpeta de peribatt (config.toml), la misma del widget."
                }
            },
        }
    }

    pub const fn kind(self, kind: DeviceKind) -> &'static str {
        match (self.lang, kind) {
            (_, DeviceKind::Mouse) => "Mouse",
            (Lang::En, DeviceKind::Headset) => "Headset",
            (Lang::En, DeviceKind::Keyboard) => "Keyboard",
            (Lang::En, DeviceKind::Other) => "Device",
            (Lang::Es, DeviceKind::Headset) => "Auriculares",
            (Lang::Es, DeviceKind::Keyboard) => "Teclado",
            (Lang::Es, DeviceKind::Other) => "Dispositivo",
        }
    }

    /// How long ago, for menus and tooltips: "5 h 3 min ago" / "hace 5 h 3 min".
    pub fn ago(self, mins: u32) -> String {
        let (d, h, m) = (mins / 1440, mins % 1440 / 60, mins % 60);
        match (self.lang, d, h, m) {
            (Lang::En, 0, 0, 0) => "less than a minute ago".into(),
            (Lang::En, 0, 0, _) => format!("{m} min ago"),
            (Lang::En, 0, _, _) => format!("{h} h {m} min ago"),
            (Lang::En, _, _, _) => format!("{d} d {h} h ago"),
            (Lang::Es, 0, 0, 0) => "hace menos de 1 min".into(),
            (Lang::Es, 0, 0, _) => format!("hace {m} min"),
            (Lang::Es, 0, _, _) => format!("hace {h} h {m} min"),
            (Lang::Es, _, _, _) => format!("hace {d} d {h} h"),
        }
    }

    /// One line describing a device state.
    pub fn status(self, status: Status) -> String {
        let es = self.lang == Lang::Es;
        match status {
            Status::Battery {
                percent,
                charging: true,
            } => format!("{percent}% · {}", if es { "cargando" } else { "charging" }),
            Status::Battery { percent, .. } => format!("{percent}%"),
            Status::Disconnected => if es {
                "apagado o desconectado"
            } else {
                "off or disconnected"
            }
            .into(),
            Status::NoResponse => if es { "sin respuesta" } else { "no response" }.into(),
            Status::Present { cable: true, .. } => if es {
                "enchufado por cable · batería no disponible"
            } else {
                "plugged in · battery not available"
            }
            .into(),
            Status::Present {
                cable: false,
                since_charge_min: Some(m),
            } => {
                if es {
                    format!("última carga {} · batería no disponible", self.ago(m))
                } else {
                    format!("last charged {} · battery not available", self.ago(m))
                }
            }
            Status::Present {
                cable: false,
                since_charge_min: None,
            } => if es {
                "receptor conectado · batería no disponible"
            } else {
                "receiver connected · battery not available"
            }
            .into(),
        }
    }

    /// A battery value kept on screen after the device stopped answering.
    pub fn stale(self, percent: u8, age_min: u32) -> String {
        match self.lang {
            Lang::En => format!(
                "{percent}% · no response, last reading {}",
                self.ago(age_min)
            ),
            Lang::Es => format!(
                "{percent}% · sin respuesta, última lectura {}",
                self.ago(age_min)
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_tags() {
        assert_eq!(Lang::from_tag("es-AR"), Lang::Es);
        assert_eq!(Lang::from_tag("ES_uy.UTF-8"), Lang::Es);
        assert_eq!(Lang::from_tag("en-US"), Lang::En);
        assert_eq!(Lang::from_tag("pt-BR"), Lang::En);
        assert_eq!(Lang::from_tag(""), Lang::En);
        assert_eq!(Lang::from_setting(" ES "), Lang::Es);
        assert_eq!(Lang::from_setting("en"), Lang::En);
    }

    #[test]
    fn short_ages() {
        assert_eq!(short_age(0), "0m");
        assert_eq!(short_age(59), "59m");
        assert_eq!(short_age(60), "1h");
        assert_eq!(short_age(47 * 60 + 59), "47h");
        assert_eq!(short_age(2 * 1440 + 300), "2d");
    }

    #[test]
    fn ages_in_both_languages() {
        let (en, es) = (Text::new(Lang::En), Text::new(Lang::Es));
        assert_eq!(en.ago(0), "less than a minute ago");
        assert_eq!(en.ago(45), "45 min ago");
        assert_eq!(en.ago(5 * 60 + 3), "5 h 3 min ago");
        assert_eq!(es.ago(3 * 1440 + 4 * 60), "hace 3 d 4 h");
        assert_eq!(es.ago(0), "hace menos de 1 min");
    }

    #[test]
    fn statuses() {
        let (en, es) = (Text::new(Lang::En), Text::new(Lang::Es));
        let charging = Status::Battery {
            percent: 52,
            charging: true,
        };
        assert_eq!(en.status(charging), "52% · charging");
        assert_eq!(es.status(charging), "52% · cargando");
        assert_eq!(en.status(Status::NoResponse), "no response");
        assert_eq!(
            es.stale(80, 5),
            "80% · sin respuesta, última lectura hace 5 min"
        );
        assert_eq!(en.kind(DeviceKind::Headset), "Headset");
        assert_eq!(es.kind(DeviceKind::Headset), "Auriculares");
    }
}
