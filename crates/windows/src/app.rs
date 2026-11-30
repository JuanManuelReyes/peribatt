//! The Windows app: command-line flags, provider threads and the tray / widget loop.
//!
//! Run without arguments to start the widget. Flags:
//! - `--once`: print one reading per device to the console (diagnostics);
//! - `--demo`: show every widget state in the real taskbar for 10 seconds;
//! - `--snapshot <file.bmp>`: draw every widget state to an image, without the taskbar;
//! - `--autostart on|off`: register / remove the logon task.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::{self, RecvTimeoutError};

use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
use windows_sys::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW;

use peribatt_i18n::{Lang, Msg, Text};

use crate::logger::log;
use crate::model::{self, Provider, Status, Update};
use crate::palette::Thresholds;
use crate::{autostart, config, providers, render, tray, widget};

#[derive(Clone, Copy)]
pub enum Command {
    Refresh,
    Stop,
}

/// Lets a GUI-subsystem build print to the console it was started from (if any).
fn attach_console() {
    // SAFETY: no pointers; fails harmlessly when there is no parent console.
    unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
}

fn run_once(cfg: &config::Config) {
    attach_console();
    let text = Text::new(Lang::from_setting(&cfg.general.language));
    for (name, result) in providers::poll_all(cfg) {
        match result {
            Ok(list) if list.is_empty() => println!("[{name}] {}", text.get(Msg::NoDevices)),
            Ok(list) => {
                for r in list {
                    println!(
                        "[{name}] {:<45} {:<12} {:<40} {}",
                        r.key,
                        text.kind(r.kind),
                        r.name,
                        text.status(r.status)
                    );
                }
            }
            Err(e) => println!("[{name}] error: {e}"),
        }
    }
}

/// One item per visual state, for `--demo` and `--snapshot`.
fn demo_items() -> Vec<widget::Item> {
    use model::DeviceKind;
    use widget::Item;
    let b = |percent, charging| Status::Battery { percent, charging };
    vec![
        Item {
            kind: DeviceKind::Mouse,
            status: b(12, false),
            stale: false,
        },
        Item {
            kind: DeviceKind::Headset,
            status: b(52, true),
            stale: false,
        },
        Item {
            kind: DeviceKind::Mouse,
            status: b(27, false),
            stale: false,
        },
        Item {
            kind: DeviceKind::Mouse,
            status: b(100, false),
            stale: false,
        },
        Item {
            kind: DeviceKind::Headset,
            status: b(80, false),
            stale: true,
        },
        Item {
            kind: DeviceKind::Keyboard,
            status: Status::Disconnected,
            stale: false,
        },
        Item {
            kind: DeviceKind::Keyboard,
            status: Status::Present {
                cable: false,
                since_charge_min: Some(2 * 1440 + 300),
            },
            stale: false,
        },
        Item {
            kind: DeviceKind::Keyboard,
            status: Status::Present {
                cable: true,
                since_charge_min: None,
            },
            stale: false,
        },
    ]
}

/// Composites premultiplied pixels over an opaque background color.
fn over_background(px: &[u32], bg: u32) -> Vec<u32> {
    px.iter()
        .map(|&p| {
            let a = p >> 24;
            let ch = |shift: u32| ((p >> shift) & 0xFF) + ((bg >> shift) & 0xFF) * (255 - a) / 255;
            ch(16).min(255) << 16 | ch(8).min(255) << 8 | ch(0).min(255)
        })
        .collect()
}

/// A 32-bit top-down BMP file, or `None` if the image is too large for the format.
fn bmp(width: usize, height: usize, pixels: &[u32]) -> Option<Vec<u8>> {
    const HEADER_LEN: u32 = 54;
    const INFO_LEN: u32 = 40;
    let data_len = u32::try_from(width.checked_mul(height)?.checked_mul(4)?).ok()?;
    let mut out = Vec::with_capacity(usize::try_from(HEADER_LEN + data_len).ok()?);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(HEADER_LEN + data_len).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&HEADER_LEN.to_le_bytes());
    out.extend_from_slice(&INFO_LEN.to_le_bytes());
    out.extend_from_slice(&i32::try_from(width).ok()?.to_le_bytes());
    out.extend_from_slice(&(-i32::try_from(height).ok()?).to_le_bytes()); // top-down
    out.extend_from_slice(&1u16.to_le_bytes()); // planes
    out.extend_from_slice(&32u16.to_le_bytes()); // bits per pixel
    out.extend_from_slice(&[0u8; 24]);
    for p in pixels {
        out.extend_from_slice(&(p | 0xFF00_0000).to_le_bytes());
    }
    Some(out)
}

/// Writes the demo states to a BMP (dark and light taskbar, 100 % and 150 % scale)
/// without touching the real taskbar.
fn run_snapshot(path: &str) {
    attach_console();
    let items = demo_items();
    let mut rows: Vec<(usize, usize, Vec<u32>)> = Vec::new();
    for (light, bg) in [(false, 0x0020_2020_u32), (true, 0x00F3_F3F3_u32)] {
        for k in [1.0_f32, 1.5] {
            let ht = render::ceil_px(48.0 * k);
            let Some((wd, px)) = widget::Widget::paint(&items, light, k, ht, Thresholds::default())
            else {
                println!("could not draw the widget");
                return;
            };
            let (Ok(w), Ok(h)) = (usize::try_from(wd), usize::try_from(ht)) else {
                return;
            };
            rows.push((w, h, over_background(&px, bg)));
        }
    }
    let width = rows.iter().map(|r| r.0).max().unwrap_or(1);
    let height: usize = rows.iter().map(|r| r.1).sum();
    let mut canvas = vec![0x0080_8080_u32; width * height];
    let mut top = 0;
    for (w, h, px) in &rows {
        for y in 0..*h {
            let dst = (top + y) * width;
            canvas[dst..dst + w].copy_from_slice(&px[y * w..(y + 1) * w]);
        }
        top += h;
    }
    let Some(bytes) = bmp(width, height, &canvas) else {
        println!("the image is too large");
        return;
    };
    match std::fs::write(path, bytes) {
        Ok(()) => println!("saved to {path}"),
        Err(e) => println!("could not save {path}: {e}"),
    }
}

fn enable_per_monitor_dpi() {
    // SAFETY: plain value argument; only changes how this process is scaled.
    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
}

/// Shows every widget state in the real taskbar for 10 seconds (visual check).
fn run_demo() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, TranslateMessage,
    };
    attach_console();
    enable_per_monitor_dpi();
    let hwnd = tray::create_window();
    let Some(mut wdg) = widget::Widget::new(hwnd, Thresholds::default()) else {
        println!("could not place the widget in the taskbar");
        return;
    };
    wdg.set_items(demo_items());
    // Keep pumping messages: the widget shares its input queue with the taskbar.
    let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let mut msg = MSG::default();
    while std::time::Instant::now() < end {
        // SAFETY: standard message pump on this thread; `msg` outlives every call.
        unsafe {
            while PeekMessageW(&raw mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&raw const msg);
                DispatchMessageW(&raw const msg);
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(30));
    }
    wdg.destroy();
}

fn spawn_worker(
    mut p: Box<dyn Provider>,
    hwnd: usize,
    ui_tx: mpsc::Sender<Update>,
) -> mpsc::Sender<Command> {
    let (tx, rx) = mpsc::channel::<Command>();
    std::thread::Builder::new()
        .name(format!("provider-{}", p.name()))
        .spawn(move || {
            loop {
                let result = catch_unwind(AssertUnwindSafe(|| p.poll()))
                    .unwrap_or_else(|_| Err("the provider panicked".into()));
                if ui_tx
                    .send(Update {
                        provider: p.name(),
                        result,
                    })
                    .is_err()
                {
                    break;
                }
                // SAFETY: posting to a window handle is safe even if it no longer exists.
                unsafe { PostMessageW(hwnd as _, tray::WM_UPDATE, 0, 0) };
                match rx.recv_timeout(p.interval()) {
                    Ok(Command::Refresh) | Err(RecvTimeoutError::Timeout) => {}
                    Ok(Command::Stop) | Err(RecvTimeoutError::Disconnected) => break,
                }
            }
        })
        .expect("spawn provider thread");
    tx
}

/// Writes every panic (message and location) to the log. A panic inside a window procedure
/// aborts the process, so without this nothing would explain the crash.
fn log_panics() {
    std::panic::set_hook(Box::new(|info| log(&format!("panic: {info}"))));
}

pub fn main() {
    log_panics();
    let cfg = config::load();

    if std::env::args().any(|a| a == "--once") {
        run_once(&cfg);
        return;
    }
    if let Some(i) = std::env::args().position(|a| a == "--snapshot") {
        let path = std::env::args()
            .nth(i + 1)
            .unwrap_or_else(|| "peribatt-snapshot.bmp".into());
        run_snapshot(&path);
        return;
    }
    if std::env::args().any(|a| a == "--demo") {
        run_demo();
        return;
    }
    // `--autostart on|off`: register / remove the logon task for this executable.
    let args: Vec<String> = std::env::args().collect();
    if let Some(i) = args.iter().position(|a| a == "--autostart") {
        attach_console();
        let on = args.get(i + 1).is_none_or(|v| v != "off");
        let ok = autostart::set_enabled(on);
        let line = format!(
            "--autostart {}: {}",
            if on { "on" } else { "off" },
            if ok { "ok" } else { "failed" }
        );
        println!("{line}");
        log(&line);
        return;
    }

    let mutex_name: Vec<u16> = "Local\\peribatt-single-instance\0".encode_utf16().collect();
    // SAFETY: `mutex_name` is NUL-terminated and outlives the call. The handle is kept open
    // on purpose (never closed) so the mutex marks this process until it exits.
    let already_running = unsafe {
        CreateMutexW(std::ptr::null(), 0, mutex_name.as_ptr());
        GetLastError() == ERROR_ALREADY_EXISTS
    };
    if already_running {
        return;
    }
    enable_per_monitor_dpi();

    log("start");
    let hwnd = tray::create_window();
    let (ui_tx, ui_rx) = mpsc::channel::<Update>();
    let workers = providers::build(&cfg)
        .into_iter()
        .map(|p| spawn_worker(p, hwnd as usize, ui_tx.clone()))
        .collect();
    drop(ui_tx);
    tray::run(hwnd, cfg, ui_rx, workers);
    log("stop");
}
