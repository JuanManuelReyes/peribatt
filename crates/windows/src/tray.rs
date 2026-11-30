//! The UI thread: owns the hidden window, the taskbar widget (or one tray icon per device when
//! the widget cannot be placed), the menu and the low-battery alerts.
//!
//! The device rules (stale values, alerts, order) live in `peribatt_core::store`; this module
//! only turns the store's events into icons, notifications and log lines. Providers talk to it
//! through a channel and wake it with `WM_UPDATE`.

use std::cell::RefCell;
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{GetLastError, HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, KillTimer, MSG,
    PostMessageW, PostQuitMessage, RegisterClassW, RegisterWindowMessageW, SW_SHOWNORMAL, SetTimer,
    TranslateMessage, WM_APP, WM_DESTROY, WM_DEVICECHANGE, WM_SETTINGCHANGE, WM_TIMER, WNDCLASSW,
    WS_OVERLAPPED,
};

use peribatt_core::store::{DeviceStore, Event, Rules, View};
use peribatt_i18n::{self as i18n, Lang, Msg, Text};

use crate::config::{self, Config};
use crate::gdi::Icon;
use crate::logger::log;
use crate::menu::{self, Choice};
use crate::model::{Reading, Status, Update};
use crate::notify_icon::{self, NotifyIcon};
use crate::palette::{self, Level, Thresholds};
use crate::render::{self, Font, Rect, Rgb};
use crate::widget::{Item, WM_WIDGET_CLICK, Widget};
use crate::{Command, autostart, icon};

pub const WM_TRAY: u32 = WM_APP + 1;
pub const WM_UPDATE: u32 = WM_APP + 2;
/// Result of a background autostart query or change: `wparam` is 1 when enabled.
const WM_AUTOSTART: u32 = WM_APP + 4;

const MAIN_ICON_UID: u32 = 1;
const TIMER_WIDGET: usize = 1;
const TIMER_WIDGET_MS: u32 = 2000;
/// One-shot timer that refreshes the providers after devices were plugged in or removed.
const TIMER_DEVICES: usize = 2;
/// A single plug produces a burst of device-change messages; wait for it to settle.
const DEVICES_SETTLE_MS: u32 = 1000;
/// After startup, keep retrying the widget on every tick for this long…
const WIDGET_FAST_RETRY: Duration = Duration::from_secs(120);
/// …then at most this often.
const WIDGET_SLOW_RETRY: Duration = Duration::from_secs(60);

fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Dims a color for a stale reading (halfway toward a dark grey).
fn dim(c: Rgb) -> Rgb {
    c.mix(Rgb(95, 95, 95), 0.5)
}

/// FNV-1a: stable icon id per device key, so Windows remembers each icon's visibility.
fn uid_for(key: &str) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for b in key.bytes() {
        h = (h ^ u32::from(b)).wrapping_mul(0x0100_0193);
    }
    h.max(MAIN_ICON_UID + 1)
}

/// Small white battery glyph for the app's own tray icon.
fn main_icon_image() -> Option<Icon> {
    let size = icon::tray_icon_size();
    let s = render::px_f32(size);
    let px = render::render(size, size, |p| {
        let font = Font {
            face: render::icon_font(),
            px: s * 15.0 / 16.0,
            bold: false,
        };
        p.text(
            "\u{E83F}",
            Rect::new(0.0, 0.0, s, s),
            &font,
            Rgb(255, 255, 255),
        );
    })?;
    render::icon(size, size, &px)
}

/// Queries (and first changes, if `set` is given) the autostart task on a background thread,
/// then posts `WM_AUTOSTART` with the result. Spawning `schtasks` on the UI thread would
/// stall the taskbar, whose input queue the widget shares.
fn autostart_job(hwnd: HWND, set: Option<bool>) {
    let target = hwnd as usize;
    let spawned = std::thread::Builder::new()
        .name("autostart".into())
        .spawn(move || {
            if let Some(on) = set
                && !autostart::set_enabled(on)
            {
                log("could not change the start-with-Windows setting");
            }
            let enabled = usize::from(autostart::is_enabled());
            // SAFETY: posting to a window handle is safe even if it no longer exists.
            unsafe { PostMessageW(target as HWND, WM_AUTOSTART, enabled, 0) };
        });
    if let Err(e) = spawned {
        log(&format!("could not start the autostart thread: {e}"));
    }
}

/// The tray-mode icon of one device (parallel to the store's device list).
struct DeviceIcon {
    tray: NotifyIcon,
    image: Option<Icon>,
    /// What `image` shows: (status, stale). Used to skip needless redraws.
    drawn: Option<(Status, bool)>,
}

pub struct App {
    hwnd: HWND,
    /// Wording in the configured language.
    text: Text,
    cfg: Config,
    rx: Receiver<Update>,
    workers: Vec<Sender<Command>>,
    store: DeviceStore,
    icons: Vec<DeviceIcon>,
    taskbar_created: u32,
    /// Taskbar widget. When `None` each device gets its own tray icon instead.
    widget: Option<Widget>,
    /// In widget mode, one small app icon stays in the tray: it carries the low-battery
    /// notifications and gives a second way to open the menu.
    main_tray: NotifyIcon,
    main_image: Option<Icon>,
    started: Instant,
    last_widget_try: Instant,
    /// Cached "start with Windows" state, refreshed off the UI thread (`WM_AUTOSTART`).
    autostart_on: bool,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|cell| {
        cell.try_borrow_mut()
            .ok()
            .and_then(|mut a| a.as_mut().map(f))
    })
}

impl App {
    fn display_name(&self, r: &Reading) -> String {
        self.cfg
            .general
            .names
            .get(&r.key)
            .cloned()
            .unwrap_or_else(|| r.name.clone())
    }

    fn state_text(&self, v: &View) -> String {
        match (v.status, v.stale_for) {
            (Status::Battery { percent, .. }, Some(age)) => {
                let mins = u32::try_from(age.as_secs() / 60).unwrap_or(u32::MAX);
                self.text.stale(percent, mins)
            }
            (status, _) => self.text.status(status),
        }
    }

    fn icon_image(&self, v: &View) -> Option<Icon> {
        const WHITE: Rgb = Rgb(255, 255, 255);
        let off = palette::off(false);
        match v.status {
            Status::Disconnected | Status::NoResponse => icon::badge("–", off, Rgb(235, 235, 235)),
            Status::Present { cable: true, .. } => {
                icon::badge("?", Level::Charging.colors().0, WHITE)
            }
            Status::Present {
                cable: false,
                since_charge_min,
            } => {
                let label = since_charge_min.map_or_else(|| "?".into(), i18n::short_age);
                icon::badge(&label, off, WHITE)
            }
            Status::Battery { percent, charging } => {
                let thresholds = Thresholds::from_config(&self.cfg.general);
                let (bg, fg) = Level::of(percent, charging, thresholds).colors();
                let (bg, fg) = if v.stale_for.is_some() {
                    (dim(bg), dim(fg))
                } else {
                    (bg, fg)
                };
                icon::badge(&percent.to_string(), bg, fg)
            }
        }
    }

    /// Adds, updates or removes the tray icon of device `index` so it matches its state.
    fn sync_icon(&mut self, index: usize, now: Instant) {
        let view = self.store.view(index, now);
        let off = matches!(view.status, Status::Disconnected | Status::NoResponse);
        if self.widget.is_some() || (self.cfg.general.hide_disconnected && off) {
            self.icons[index].tray.hide();
            return;
        }
        let drawn = (view.status, view.stale_for.is_some());
        if self.icons[index].image.is_none() || self.icons[index].drawn != Some(drawn) {
            let image = self.icon_image(&view);
            let slot = &mut self.icons[index];
            slot.drawn = image.is_some().then_some(drawn);
            slot.image = image; // the previous image is destroyed when replaced
        }
        let reading = &self.store.devices()[index].reading;
        let tip = format!("{}\n{}", self.display_name(reading), self.state_text(&view));
        let key = reading.key.clone();
        let slot = &mut self.icons[index];
        let handle = slot
            .image
            .as_ref()
            .map_or(std::ptr::null_mut(), Icon::handle);
        if !slot.tray.show(handle, &tip, WM_TRAY) {
            log(&format!("tray: the shell rejected the icon of {key}"));
        }
    }

    fn alert_low(&self, index: usize, percent: u8) {
        if !self.cfg.general.notify_low {
            return;
        }
        let reading = &self.store.devices()[index].reading;
        let from = if self.widget.is_some() {
            &self.main_tray
        } else {
            &self.icons[index].tray
        };
        let body = format!("{}: {percent}%", self.display_name(reading));
        let shown = from.warn(self.text.get(Msg::LowBatteryTitle), &body);
        log(&format!(
            "low battery alert: {} {percent}%{}",
            reading.key,
            if shown {
                ""
            } else {
                " (not shown: no tray icon)"
            }
        ));
    }

    fn handle(&mut self, events: Vec<Event>, now: Instant) {
        for event in events {
            match event {
                Event::Added(index) => {
                    let r = &self.store.devices()[index].reading;
                    log(&format!(
                        "new device: {} ({}) {:?}",
                        r.key, r.name, r.status
                    ));
                    self.icons.push(DeviceIcon {
                        tray: NotifyIcon::new(self.hwnd, uid_for(&r.key)),
                        image: None,
                        drawn: None,
                    });
                    self.sync_icon(index, now);
                }
                Event::Updated { index, from } => {
                    let r = &self.store.devices()[index].reading;
                    if std::mem::discriminant(&from) != std::mem::discriminant(&r.status) {
                        log(&format!("{}: {from:?} -> {:?}", r.key, r.status));
                    }
                    self.sync_icon(index, now);
                }
                Event::LowBattery { index, percent } => self.alert_low(index, percent),
                Event::ProviderFailed { provider, message } => {
                    log(&format!("{provider}: {message}"));
                }
                Event::ProviderRecovered(provider) => log(&format!("{provider}: recovered")),
            }
        }
    }

    fn drain_updates(&mut self) {
        let now = Instant::now();
        while let Ok(update) = self.rx.try_recv() {
            let events = self.store.apply(update, now);
            self.handle(events, now);
        }
        self.refresh_widget(now);
    }

    /// Pushes the current device states to the taskbar widget, in display order.
    fn refresh_widget(&mut self, now: Instant) {
        let Some(widget) = self.widget.as_mut() else {
            return;
        };
        let hide_off = self.cfg.general.hide_disconnected;
        let items: Vec<Item> = self
            .store
            .display_order()
            .into_iter()
            .map(|i| {
                let v = self.store.view(i, now);
                Item {
                    kind: self.store.devices()[i].reading.kind,
                    status: v.status,
                    stale: v.stale_for.is_some(),
                }
            })
            .filter(|it| {
                !(hide_off && matches!(it.status, Status::Disconnected | Status::NoResponse))
            })
            .collect();
        widget.set_items(items);
    }

    fn show_main_icon(&mut self, show: bool) {
        if !show {
            self.main_tray.hide();
            return;
        }
        if self.main_image.is_none() {
            self.main_image = main_icon_image();
        }
        let handle = self
            .main_image
            .as_ref()
            .map_or(std::ptr::null_mut(), Icon::handle);
        if !self.main_tray.show(handle, "peribatt", WM_TRAY) {
            log("tray: the shell rejected the app icon");
        }
    }

    /// Timer tick: keep the widget in place; fall back to tray icons if it cannot be kept.
    fn widget_tick(&mut self) {
        // Refresh "last reading N min ago" ages and the stale window even without updates.
        self.refresh_widget(Instant::now());
        let Some(widget) = self.widget.as_mut() else {
            self.try_widget(false);
            return;
        };
        if !widget.check() {
            log("widget: lost its place in the taskbar, switching to tray icons");
            self.widget = None;
            self.show_main_icon(false);
            self.readd_all();
        }
    }

    /// In tray mode (widget wanted but not placed yet, e.g. the taskbar did not exist at
    /// logon), retry placing the widget: every tick for the first 2 minutes, then every minute.
    /// `force` skips that limit (the taskbar was just recreated).
    fn try_widget(&mut self, force: bool) {
        if self.cfg.general.display.eq_ignore_ascii_case("tray") {
            return;
        }
        let throttled = self.started.elapsed() > WIDGET_FAST_RETRY
            && self.last_widget_try.elapsed() < WIDGET_SLOW_RETRY;
        if throttled && !force {
            return;
        }
        self.last_widget_try = Instant::now();
        let thresholds = Thresholds::from_config(&self.cfg.general);
        let Some(widget) = Widget::new(self.hwnd, thresholds) else {
            return;
        };
        log("widget: the taskbar is available now, switching from tray icons to the widget");
        for slot in &mut self.icons {
            slot.tray.hide();
        }
        self.widget = Some(widget);
        self.show_main_icon(true);
        self.refresh_widget(Instant::now());
    }

    /// Puts every icon back, e.g. after Explorer restarted and dropped them.
    fn readd_all(&mut self) {
        self.main_tray.forget();
        if self.widget.is_some() {
            self.show_main_icon(true);
        }
        let now = Instant::now();
        for index in 0..self.icons.len() {
            self.icons[index].tray.forget();
            self.sync_icon(index, now);
        }
    }

    fn theme_changed(&mut self) {
        if let Some(widget) = self.widget.as_mut() {
            widget.theme_changed();
        }
    }

    fn taskbar_recreated(&mut self) {
        if self.widget.is_none() {
            self.try_widget(true);
        }
        self.widget_tick();
        self.readd_all();
    }

    fn remove_all(&mut self) {
        self.show_main_icon(false);
        if let Some(widget) = self.widget.as_mut() {
            widget.destroy();
        }
        for slot in &mut self.icons {
            slot.tray.hide();
        }
        self.icons.clear(); // drops (destroys) every image
    }

    fn broadcast(&self, cmd: Command) {
        for tx in &self.workers {
            let _ = tx.send(cmd);
        }
    }

    /// One line per device, in display order.
    fn menu_lines(&self) -> Vec<String> {
        let now = Instant::now();
        self.store
            .display_order()
            .into_iter()
            .map(|i| {
                let reading = &self.store.devices()[i].reading;
                let state = self.state_text(&self.store.view(i, now));
                let name = self.display_name(reading);
                let kind = self.text.kind(reading.kind);
                if name.to_lowercase().contains(&kind.to_lowercase()) {
                    format!("{name}: {state}")
                } else {
                    format!("{kind} {name}: {state}")
                }
            })
            .collect()
    }
}

fn open_settings_folder(hwnd: HWND) {
    let dir = w(&config::app_dir().display().to_string());
    let verb = w("open");
    // SAFETY: the strings are NUL-terminated and outlive the call; `hwnd` is our window.
    unsafe {
        ShellExecuteW(
            hwnd,
            verb.as_ptr(),
            dir.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        );
    }
}

/// True when a `WM_SETTINGCHANGE` announces a light/dark theme change.
fn is_theme_change(lparam: LPARAM) -> bool {
    const AREA: &str = "ImmersiveColorSet";
    let text = lparam as *const u16;
    if text.is_null() {
        return false;
    }
    for (i, expected) in AREA.encode_utf16().chain(std::iter::once(0)).enumerate() {
        // SAFETY: for WM_SETTINGCHANGE a non-null `lparam` points to a NUL-terminated string
        // valid during the message. We stop at the first mismatch, and a NUL in the text
        // mismatches every non-NUL expected unit, so we never read past its end.
        if unsafe { *text.add(i) } != expected {
            return false;
        }
    }
    true
}

fn show_menu(hwnd: HWND) {
    // Collect what the menu needs first: the menu's modal loop re-enters the window
    // procedure, so the app state must not stay borrowed while it is open.
    let Some((lines, text, autostart_on)) =
        with_app(|app| (app.menu_lines(), app.text, app.autostart_on))
    else {
        return;
    };
    match menu::show(hwnd, &lines, text, autostart_on) {
        Choice::Refresh => {
            with_app(|app| app.broadcast(Command::Refresh));
        }
        Choice::ToggleAutostart => autostart_job(hwnd, Some(!autostart_on)),
        Choice::OpenSettingsFolder => open_settings_folder(hwnd),
        Choice::Quit => {
            // SAFETY: destroying our own window; WM_DESTROY cleans up.
            unsafe { DestroyWindow(hwnd) };
        }
        Choice::Nothing => {}
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_UPDATE => {
            with_app(App::drain_updates);
            0
        }
        WM_TRAY => {
            if notify_icon::is_menu_event(lparam) {
                show_menu(hwnd);
            }
            0
        }
        WM_WIDGET_CLICK => {
            show_menu(hwnd);
            0
        }
        WM_AUTOSTART => {
            with_app(|app| app.autostart_on = wparam != 0);
            0
        }
        WM_TIMER if wparam == TIMER_WIDGET => {
            with_app(App::widget_tick);
            0
        }
        WM_DEVICECHANGE => {
            // Broadcast to every top-level window when devices are added or removed.
            // (Re)starting the timer coalesces the burst into one refresh.
            // SAFETY: a timer on our own window, delivered as WM_TIMER (no callback).
            unsafe { SetTimer(hwnd, TIMER_DEVICES, DEVICES_SETTLE_MS, None) };
            1 // TRUE: the message was handled
        }
        WM_TIMER if wparam == TIMER_DEVICES => {
            // SAFETY: stopping our own timer on our own window.
            unsafe { KillTimer(hwnd, TIMER_DEVICES) };
            with_app(|app| app.broadcast(Command::Refresh));
            0
        }
        WM_SETTINGCHANGE if is_theme_change(lparam) => {
            with_app(App::theme_changed);
            0
        }
        WM_DESTROY => {
            // SAFETY: stopping our own timers on our own window.
            unsafe {
                KillTimer(hwnd, TIMER_WIDGET);
                KillTimer(hwnd, TIMER_DEVICES);
            }
            with_app(|app| {
                app.broadcast(Command::Stop);
                app.remove_all();
            });
            // SAFETY: ends this thread's message loop.
            unsafe { PostQuitMessage(0) };
            0
        }
        _ => {
            let taskbar_recreated =
                with_app(|app| app.taskbar_created != 0 && msg == app.taskbar_created)
                    .unwrap_or(false);
            if taskbar_recreated {
                // Explorer restarted: the taskbar and tray are new, put everything back now
                // instead of waiting for the next widget retry.
                with_app(App::taskbar_recreated);
                return 0;
            }
            // SAFETY: forwarding the unmodified arguments of this window procedure call.
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
    }
}

/// Creates the hidden window that owns the tray icons. Provider threads only receive it as a
/// `usize` and use it with `PostMessageW`.
pub fn create_window() -> HWND {
    let class = w("peribatt_tray");
    let title = w("peribatt");
    // SAFETY: the class name, title and `wc` outlive the calls; a null module name returns
    // this executable. Both results are checked and logged.
    unsafe {
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: GetModuleHandleW(std::ptr::null()),
            lpszClassName: class.as_ptr(),
            ..Default::default()
        };
        if RegisterClassW(&raw const wc) == 0 {
            log(&format!("RegisterClassW failed: {}", GetLastError()));
        }
        let hwnd = CreateWindowExW(
            0,
            class.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            wc.hInstance,
            std::ptr::null(),
        );
        if hwnd.is_null() {
            log(&format!("CreateWindowExW failed: {}", GetLastError()));
        }
        hwnd
    }
}

pub fn run(hwnd: HWND, cfg: Config, rx: Receiver<Update>, workers: Vec<Sender<Command>>) {
    let name = w("TaskbarCreated");
    // SAFETY: `name` is NUL-terminated and outlives the call.
    let taskbar_created = unsafe { RegisterWindowMessageW(name.as_ptr()) };
    let widget = if cfg.general.display.eq_ignore_ascii_case("tray") {
        None
    } else {
        let widget = Widget::new(hwnd, Thresholds::from_config(&cfg.general));
        if widget.is_none() {
            log("widget: taskbar not found, using tray icons");
        }
        widget
    };
    let widget_mode = widget.is_some();
    let rules = Rules {
        stale_window: Duration::from_secs(cfg.general.stale_minutes.saturating_mul(60)),
        low_threshold: cfg.general.low_threshold,
    };
    let text = Text::new(Lang::from_setting(&cfg.general.language));
    APP.with(|cell| {
        *cell.borrow_mut() = Some(App {
            hwnd,
            text,
            cfg,
            rx,
            workers,
            store: DeviceStore::new(rules),
            icons: Vec::new(),
            taskbar_created,
            widget,
            main_tray: NotifyIcon::new(hwnd, MAIN_ICON_UID),
            main_image: None,
            started: Instant::now(),
            last_widget_try: Instant::now(),
            autostart_on: false,
        });
    });
    if widget_mode {
        with_app(|app| app.show_main_icon(true));
    }
    autostart_job(hwnd, None); // learn the current state without blocking the UI thread
    // SAFETY: a timer on our own window, delivered as WM_TIMER (no callback).
    unsafe { SetTimer(hwnd, TIMER_WIDGET, TIMER_WIDGET_MS, None) };
    // Updates may have arrived before the window loop started.
    with_app(App::drain_updates);
    let mut msg = MSG::default();
    // SAFETY: standard message loop on this thread; `msg` outlives every call.
    unsafe {
        while GetMessageW(&raw mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&raw const msg);
            DispatchMessageW(&raw const msg);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setting_change(area: &str) -> (Vec<u16>, LPARAM) {
        let text = w(area);
        let lparam = text.as_ptr() as LPARAM;
        (text, lparam) // keep `text` alive while `lparam` is used
    }

    #[test]
    fn only_the_color_set_area_is_a_theme_change() {
        let (_keep, lparam) = setting_change("ImmersiveColorSet");
        assert!(is_theme_change(lparam));
        let (_keep, lparam) = setting_change("ImmersiveColorSetX");
        assert!(!is_theme_change(lparam));
        let (_keep, lparam) = setting_change("Immersive");
        assert!(!is_theme_change(lparam));
        let (_keep, lparam) = setting_change("intl");
        assert!(!is_theme_change(lparam));
        assert!(!is_theme_change(0));
    }
}
