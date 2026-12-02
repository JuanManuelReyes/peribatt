# peribatt

Shows the battery of your wireless peripherals inside the Windows taskbar, without opening
each vendor's app. Each device gets a small glyph (mouse, headset, keyboard) next to a battery
with a thin outline. The battery is filled in proportion to the charge, changes color with the
level, and gets a bolt while charging.

![Widget states on a dark and a light taskbar](docs/widget-states.png)

Windows 11 has no official way to add things to the taskbar, so the widget is a transparent
window placed inside it (the same technique TrafficMonitor uses). If it cannot be placed, or
a Windows update breaks it, peribatt falls back to one notification-area icon per device. You
can also choose that mode with `display = "tray"` in the settings.

In widget mode a small peribatt icon also stays in the notification area (usually hidden behind
`^`). Low-battery alerts come from it.

| Look | Meaning |
|---|---|
| Green | Above the yellow threshold (30% by default) |
| Yellow | At or below `warn_threshold` |
| Red | At or below `low_threshold` (15% by default); a notification is also shown, once per discharge |
| Blue + bolt | Charging |
| Same color, dimmed | The device stopped answering (for example, the mouse went to sleep): its last reading stays visible for `stale_minutes` (60 by default) |
| Grey with "–" | Off, disconnected, or not answering for longer than `stale_minutes` |
| Empty with "?" | Connected, but its battery cannot be read (NuPhy Halo75 V1). With a bolt: plugged in by cable |
| Empty with "5h", "2d"… | NuPhy on its receiver: time since it was last plugged into the PC |

Click the widget (or the tray icon) for a menu with every device and its state, "Refresh now",
"Start with Windows", the settings folder and "Quit". The interface follows the Windows
language (English and Spanish so far); set `language` in the settings to force one.

## Supported devices

| Provider | How it reads the battery | Verified with |
|---|---|---|
| `razer` | Razer HID feature report (OpenRazer protocol), straight to the receiver | Mouse Dock Pro (1532:00A4), with Synapse 4 running |
| `logitech` | Logitech G HUB's local API (`ws://127.0.0.1:9010`); G HUB must be running | PRO X Wireless Gaming Headset |
| `logitech_hidpp` | HID++ 2.0 ADC measurement (feature 0x1F20), straight to the USB dongle; no G HUB needed. On Windows and macOS it stays off while `logitech` is enabled | G733 (046D:0AFE), on Linux |
| `nuphy` | Presence only (off by default): the Halo75 V1 does not expose its battery, see `crates/core/src/providers/nuphy.rs` | Halo75 V1 |
| `bluetooth` | BlueZ over D-Bus (standard Bluetooth Battery Service). Linux only; no charging state | Razer Basilisk V3 Pro over Bluetooth, on Linux |

Each provider has been verified with one device on one PC. Reports from other devices are
welcome, especially from people who own a Razer or Logitech device that is not listed.

## Install

Download the latest version from the
[Releases page](https://github.com/JuanManuelReyes/peribatt/releases/latest). Every change
merged into `main` publishes a new release automatically.

**Windows** (the taskbar widget): download `peribatt-X.Y.Z-windows-x64.zip`, extract it to a
fixed folder such as `%LOCALAPPDATA%\Programs\peribatt`, and run `peribatt.exe`. Then click the
widget and choose "Start with Windows". The executables are not code-signed yet, so Windows
SmartScreen may warn the first time; choose "More info" → "Run anyway" if you trust the
download. Each file has a `.sha256` next to it to check it was not altered.

**Linux and macOS** (command line only): download `peribatt-cli-X.Y.Z-linux-x64.tar.gz` or
`peribatt-cli-X.Y.Z-macos-arm64.tar.gz`, extract it and run `peribatt-cli`.

## Command line

`peribatt-cli` prints one line per device, on Windows, Linux or macOS:

```powershell
peribatt-cli
```

With `--json` the output is data, meant for status bars and scripts (for example a waybar
custom module on Linux):

```powershell
peribatt-cli --json
```

## KDE Plasma panel (Linux)

`linux/plasma/peribatt` is a Plasma 6 panel widget that draws every device the way the Windows
widget does (glyph, battery, color, bolt), from `peribatt-cli --json` run once a minute. A
device that stops answering keeps its last reading, dimmed, for an hour. Click it for the list
with names and any provider error; right-click → "Refresh now".

```sh
cargo install --path crates/cli --root ~/.local   # peribatt-cli must be on the session's PATH
kpackagetool6 -t Plasma/Applet -i linux/plasma/peribatt
```

Then add "peribatt" to the panel (right-click the panel → Add Widgets). Update with
`kpackagetool6 -t Plasma/Applet -u linux/plasma/peribatt`, remove with
`kpackagetool6 -t Plasma/Applet -r io.github.peribatt`. The command, interval and color
thresholds are widget settings (`contents/config/main.xml`); the thresholds do not read
`config.toml`.

## Build from source (Windows)

```powershell
cargo build --release
New-Item -ItemType Directory -Force "$env:LOCALAPPDATA\Programs\peribatt" | Out-Null
Copy-Item .\target\release\peribatt.exe, .\target\release\peribatt-cli.exe "$env:LOCALAPPDATA\Programs\peribatt\" -Force
```

Close the running copy first (click the widget → Quit).

### Start with Windows

"Start with Windows" registers a per-user scheduled task named `peribatt` (at logon, with a
10 s delay so the taskbar exists). It records the path of the running `.exe`, so run peribatt
from a fixed folder like the one above. From a terminal:

```powershell
& "$env:LOCALAPPDATA\Programs\peribatt\peribatt.exe" --autostart on
```

```powershell
schtasks /Run /TN peribatt
```

## Settings and files

The folder is `%APPDATA%\peribatt` on Windows, `~/.config/peribatt` on Linux and
`~/Library/Application Support/peribatt` on macOS.

- `config.toml`: language, thresholds, intervals, custom names, enabled providers. Created with
  comments on first run.
- `peribatt.log`: detected devices and errors.
- `razer.json`, `nuphy.json`: small state the providers keep across restarts.

## Project layout

| Folder | Package | What it is | Platforms |
|---|---|---|---|
| `crates/core` | `peribatt-core` | Data model, providers, HID access (hidapi), settings, log | Windows, Linux, macOS |
| `crates/i18n` | `peribatt-i18n` | User-facing text (English, Spanish) | Windows, Linux, macOS |
| `crates/windows` | `peribatt` | Taskbar widget, tray icons, menu, alerts, autostart | Windows (a notice elsewhere) |
| `crates/cli` | `peribatt-cli` | Text and JSON output | Windows, Linux, macOS |
| `linux/plasma` | `io.github.peribatt` | KDE Plasma 6 panel widget (QML) on top of `peribatt-cli --json` | Linux |

On Linux the core and `peribatt-cli` build and pass the checks in CI (Ubuntu). Building needs
`libudev-dev` and `libdbus-1-dev`. On real devices (Kubuntu, 2026-12-01), `logitech_hidpp` read
a G733 headset and `bluetooth` a Razer Basilisk V3 Pro. The G HUB provider is off there, since
G HUB does not exist on Linux; `logitech_hidpp` reads the headset directly.

Bluetooth devices need nothing else. HID devices need read and write access to their
`/dev/hidraw*` node, for example with `/etc/udev/rules.d/70-peribatt.rules` holding one line
per device:

```
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="1532", TAG+="uaccess"
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="05ac", ATTRS{idProduct}=="0256|024f", TAG+="uaccess"
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="046d", ATTRS{idProduct}=="0afe", TAG+="uaccess"
```

The lines are for Razer, the NuPhy Halo75 and the Logitech G733. Load the rule with
`sudo udevadm control --reload && sudo udevadm trigger --subsystem-match=hidraw`.

## Contributing

The rules every change must follow, for people and AI coding tools alike, are in
[AGENTS.md](AGENTS.md). Before a change is done it must pass:

```powershell
powershell -ExecutionPolicy Bypass -File scripts\check.ps1
```

On Linux or macOS: `sh scripts/check.sh`. It runs rustfmt, Clippy in strict mode (every warning
is an error) and the tests.

### Adding a device

1. Create `crates/core/src/providers/<vendor>.rs` with a type implementing `model::Provider`
   (`name`, `interval`, `poll`). Talk to the device through `hid::interfaces()` and
   `hid::HidDevice` (cross-platform), never through an OS-specific API.
2. `poll` returns one `Reading` per device with a stable `key` (for example `"razer:00A4"`).
   Only report devices you have positively identified (see AGENTS.md, provider contract).
3. Register it in `providers::build` and add its settings section to `config.rs`.

The widget, colors, alerts, menu and command line need no changes.

### Developer tools

```powershell
cargo run --release -p peribatt -- --demo
```

Shows every widget state in the real taskbar for 10 seconds (close the installed app first).

```powershell
cargo run --release -p peribatt -- --snapshot widget.bmp
```

Draws the same states to an image, without touching the taskbar (dark and light, 100% and 150%).

`crates/windows/build.rs` embeds `peribatt.exe.manifest`. Without it, Windows refuses to create
the widget inside the taskbar: transparent child windows are only allowed for programs that
declare Windows 8 or later compatibility.

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion
in the work by you, as defined in the Apache-2.0 license, shall be dual licensed as above,
without any additional terms or conditions.

## Known limitations

- G HUB's API is undocumented; a G HUB update can break it. The device then turns grey and the
  error is written to the log.
- The Razer dock shares a single answer buffer with Synapse, which sends lighting commands about
  20 times per second. The battery answer is read right after the request (about 8 ms) so it is
  not overwritten.
- The NuPhy provider only sees charges made with the cable connected to this PC while peribatt
  is running.
