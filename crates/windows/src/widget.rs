//! Battery widget embedded in the Windows taskbar, just left of the notification area.
//!
//! Windows 11 has no official API for this. Like TrafficMonitor, the widget is a layered
//! child window of `Shell_TrayWnd`, positioned next to `TrayNotifyWnd` and drawn with
//! per-pixel alpha. If the taskbar cannot be found, or is vertical (Windows 10), the app
//! falls back to tray icons.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use windows_sys::Win32::Foundation::{
    GetLastError, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM,
};
use windows_sys::Win32::Graphics::Gdi::{AC_SRC_ALPHA, AC_SRC_OVER, BLENDFUNCTION};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, FindWindowExW, FindWindowW, GetParent,
    GetWindowRect, HWND_TOP, IsWindow, MA_NOACTIVATE, PostMessageW, RegisterClassW, SWP_NOACTIVATE,
    SWP_SHOWWINDOW, SetWindowPos, ULW_ALPHA, UpdateLayeredWindow, WM_APP, WM_LBUTTONUP,
    WM_MOUSEACTIVATE, WM_RBUTTONUP, WNDCLASSW, WS_CHILD, WS_CLIPSIBLINGS, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_VISIBLE,
};

use crate::gdi::{Dib, MemDc};
use crate::logger::log;
use crate::model::{DeviceKind, Status};
use crate::palette::{self, Level, Thresholds};
use crate::render::{self, Font, Painter, Rect, Rgb};

/// Posted to the main window when the widget is clicked.
pub const WM_WIDGET_CLICK: u32 = WM_APP + 3;

static MAIN_HWND: AtomicUsize = AtomicUsize::new(0);
static VERTICAL_LOGGED: AtomicBool = AtomicBool::new(false);

const CLASS: &str = "peribatt_widget";
const BASE_DPI: f32 = 96.0;

// Layout in 96-DPI pixels.
const PAD: f32 = 6.0;
const GLYPH_W: f32 = 22.0;
const GAP: f32 = 2.0;
const BATT_W: f32 = 36.0;
const BATT_H: f32 = 17.0;
const BOLT_W: f32 = 13.0;
const ITEM_GAP: f32 = 12.0;
/// Battery outline thickness.
const STROKE: f32 = 1.25;
/// Gap between the widget and the notification area.
const NOTIFY_GAP: f32 = 4.0;
/// Where to put the widget when the notification area cannot be found.
const FALLBACK_RIGHT_MARGIN: f32 = 300.0;
/// Solid lightning bolt in a 11x17 box (96-DPI units), drawn as a polygon so it is filled.
const BOLT_SHAPE: [(f32, f32); 7] = [
    (5.0, 0.0),
    (9.5, 0.0),
    (7.0, 6.5),
    (10.5, 6.5),
    (3.0, 17.0),
    (4.8, 9.5),
    (0.5, 9.5),
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Item {
    pub kind: DeviceKind,
    /// `Battery`, `Present` (battery unknown), `Disconnected` or `NoResponse`
    /// (after the stale window expired).
    pub status: Status,
    /// The value is an old reading (device stopped answering).
    pub stale: bool,
}

/// What the current bitmap was drawn for; any change needs a redraw.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
struct Layout {
    dpi: u32,
    height: i32,
    light: bool,
}

pub struct Widget {
    hwnd: HWND,
    taskbar: HWND,
    items: Vec<Item>,
    thresholds: Thresholds,
    size: (i32, i32),
    layout: Layout,
    /// Light taskbar theme. Read from the registry only when attaching and when Windows
    /// announces a theme change (`theme_changed`), never on the periodic check.
    light: bool,
    /// Last position set with `SetWindowPos`, to skip identical moves.
    placed: Option<(i32, i32, i32, i32)>,
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn module() -> windows_sys::Win32::Foundation::HINSTANCE {
    // SAFETY: a null name returns the handle of the running executable.
    unsafe { GetModuleHandleW(std::ptr::null()) }
}

/// True when the taskbar uses the light theme.
fn light_taskbar() -> bool {
    let mut value: u32 = 0;
    let mut len: u32 = 4;
    let key = wide(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    let name = wide("SystemUsesLightTheme");
    // SAFETY: `key` and `name` are NUL-terminated; `value` is a 4-byte buffer and `len` says
    // so; RRF_RT_REG_DWORD guarantees at most 4 bytes are written.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&raw mut value).cast(),
            &raw mut len,
        )
    };
    status == 0 && value == 1
}

fn window_rect(hwnd: HWND) -> Option<RECT> {
    let mut r = RECT::default();
    // SAFETY: `r` is a valid out-pointer; an invalid `hwnd` makes the call fail, not crash.
    (unsafe { GetWindowRect(hwnd, &raw mut r) } != 0).then_some(r)
}

fn is_vertical(taskbar: HWND) -> bool {
    window_rect(taskbar).is_some_and(|r| r.bottom - r.top > r.right - r.left)
}

const fn glyph(kind: DeviceKind) -> &'static str {
    match kind {
        DeviceKind::Mouse => "\u{E962}",
        DeviceKind::Headset => "\u{E95B}",
        DeviceKind::Keyboard => "\u{E765}",
        DeviceKind::Other => "\u{E772}",
    }
}

/// Charging, or plugged in by cable when the battery level is unknown.
const fn shows_bolt(status: Status) -> bool {
    matches!(
        status,
        Status::Battery { charging: true, .. } | Status::Present { cable: true, .. }
    )
}

fn item_width(it: &Item) -> f32 {
    GLYPH_W + GAP + BATT_W + if shows_bolt(it.status) { BOLT_W } else { 0.0 }
}

/// `(fill, text over the fill, label)` for one device.
fn battery_look(status: Status, light: bool, t: Thresholds) -> (Rgb, Rgb, String) {
    match status {
        Status::Battery { percent, charging } => {
            let (fill, text) = Level::of(percent, charging, t).colors();
            (fill, text, percent.to_string())
        }
        // Battery unknown: empty outline (no fill is drawn) with the time since the last
        // charge, or a question mark while plugged in or when that time is unknown.
        Status::Present {
            cable,
            since_charge_min,
        } => {
            let label = match since_charge_min {
                Some(m) if !cable => peribatt_i18n::short_age(m),
                _ => "?".to_string(),
            };
            (Rgb(0, 0, 0), Rgb(255, 255, 255), label)
        }
        Status::Disconnected | Status::NoResponse => {
            (palette::off(light), Rgb(235, 235, 235), "–".to_string())
        }
    }
}

/// Fill width for a charge level, given the inner width of the battery.
fn fill_width(status: Status, inner_w: f32) -> f32 {
    match status {
        Status::Battery { percent, .. } if percent > 0 => {
            (inner_w * f32::from(percent.min(100)) / 100.0).max(2.0)
        }
        _ => 0.0,
    }
}

/// Draws one device at horizontal position `x` (96-DPI units); `cy` is the vertical center.
fn draw_item(p: &Painter, it: &Item, x: f32, cy: f32, k: f32, light: bool, t: Thresholds) {
    let fg = if light {
        Rgb(20, 20, 20)
    } else {
        Rgb(255, 255, 255)
    };
    let (mut fill, mut fill_text, label) = battery_look(it.status, light, t);
    let mut ink = fg;
    if it.stale {
        let gray = if light {
            Rgb(200, 200, 200)
        } else {
            Rgb(70, 70, 70)
        };
        fill = fill.mix(gray, 0.55);
        fill_text = fill_text.mix(gray, 0.35);
        ink = ink.mix(gray, 0.4);
    }
    let glyph_font = Font {
        face: render::icon_font(),
        px: 19.0 * k,
        bold: false,
    };
    let glyph_box = Rect::new(x, cy - 12.0, GLYPH_W, 24.0).scaled(k);
    p.text(glyph(it.kind), glyph_box, &glyph_font, ink);

    // Thin outline in the taskbar's text color (white on a dark taskbar); grey when off.
    if matches!(it.status, Status::Disconnected | Status::NoResponse) {
        ink = fill;
    }
    let bx = x + GLYPH_W + GAP;
    let by = cy - BATT_H / 2.0;
    let body_w = BATT_W - 3.0;
    p.outline_round_rect(
        Rect::new(bx, by, body_w, BATT_H).scaled(k),
        3.5 * k,
        STROKE * k,
        ink,
    );
    p.fill_round_rect(
        Rect::new(bx + body_w + 0.5, cy - 3.0, 2.5, 6.0).scaled(k),
        k,
        ink,
    );

    // Fill anchored on the left that shrinks with the charge.
    let inset = STROKE + 1.0;
    let inner = Rect::new(
        bx + inset,
        by + inset,
        body_w - inset * 2.0,
        BATT_H - inset * 2.0,
    );
    let fill_w = fill_width(it.status, inner.w);
    if fill_w > 0.0 {
        p.fill_round_rect(
            Rect::new(inner.x, inner.y, fill_w, inner.h).scaled(k),
            1.8 * k,
            fill,
        );
    }

    // The label is drawn twice: contrasting color over the fill, taskbar color elsewhere.
    let text_box = Rect::new(bx, by + 0.5, body_w, BATT_H).scaled(k);
    let split = (inner.x + fill_w) * k;
    let label_font = Font {
        face: "Segoe UI",
        px: 12.5 * k,
        bold: true,
    };
    let over_fill = Rect::new(text_box.x, text_box.y, split - text_box.x, text_box.h);
    let over_empty = Rect::new(
        split,
        text_box.y,
        text_box.x + text_box.w - split,
        text_box.h,
    );
    p.clipped(over_fill, |p| {
        p.text(&label, text_box, &label_font, fill_text);
    });
    p.clipped(over_empty, |p| p.text(&label, text_box, &label_font, ink));

    if shows_bolt(it.status) {
        let bolt = if it.stale {
            palette::bolt(light).mix(Rgb(90, 90, 90), 0.5)
        } else {
            palette::bolt(light)
        };
        let (ox, oy) = (bx + BATT_W + 1.0, cy - 8.5);
        let pts: Vec<(f32, f32)> = BOLT_SHAPE
            .iter()
            .map(|&(px, py)| ((ox + px) * k, (oy + py) * k))
            .collect();
        p.polygon(&pts, bolt);
    }
}

impl Widget {
    pub fn new(main: HWND, thresholds: Thresholds) -> Option<Self> {
        MAIN_HWND.store(main as usize, Ordering::Relaxed);
        let class = wide(CLASS);
        let wc = WNDCLASSW {
            lpfnWndProc: Some(widget_proc),
            hInstance: module(),
            lpszClassName: class.as_ptr(),
            ..Default::default()
        };
        // SAFETY: `wc` and the class name it points to outlive the call. Registering twice
        // fails harmlessly (the class already exists), so the result is not checked.
        unsafe { RegisterClassW(&raw const wc) };
        let mut wdg = Self {
            hwnd: std::ptr::null_mut(),
            taskbar: std::ptr::null_mut(),
            items: Vec::new(),
            thresholds,
            size: (1, 1),
            layout: Layout::default(),
            light: light_taskbar(),
            placed: None,
        };
        wdg.attach().then_some(wdg)
    }

    /// Finds the taskbar and (re)creates the widget window inside it.
    fn attach(&mut self) -> bool {
        let class = wide("Shell_TrayWnd");
        // SAFETY: `class` is NUL-terminated; a null title matches any window.
        let taskbar = unsafe { FindWindowW(class.as_ptr(), std::ptr::null()) };
        if taskbar.is_null() {
            return false;
        }
        if is_vertical(taskbar) {
            if !VERTICAL_LOGGED.swap(true, Ordering::Relaxed) {
                log("widget: vertical taskbar is not supported, using tray icons");
            }
            return false;
        }
        self.destroy();
        let (class, title) = (wide(CLASS), wide("peribatt"));
        // SAFETY: the class was registered in `new`; the strings outlive the call and
        // `taskbar` is a live window. The result is checked below.
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                class.as_ptr(),
                title.as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS,
                0,
                0,
                1,
                1,
                taskbar,
                std::ptr::null_mut(),
                module(),
                std::ptr::null(),
            )
        };
        if hwnd.is_null() {
            // SAFETY: no arguments; reads this thread's last error.
            let err = unsafe { GetLastError() };
            log(&format!(
                "widget: could not be created inside the taskbar ({err})"
            ));
            return false;
        }
        self.hwnd = hwnd;
        self.taskbar = taskbar;
        self.light = light_taskbar();
        self.placed = None;
        log("widget: placed in the taskbar");
        self.redraw();
        true
    }

    fn alive(&self) -> bool {
        // SAFETY: `IsWindow` and `GetParent` accept any handle value, valid or not.
        unsafe {
            !self.hwnd.is_null()
                && IsWindow(self.hwnd) != 0
                && IsWindow(self.taskbar) != 0
                && GetParent(self.hwnd) == self.taskbar
        }
    }

    /// Called periodically and when the taskbar is recreated. Returns false if the
    /// widget could not be kept in the taskbar.
    pub fn check(&mut self) -> bool {
        if !self.alive() && !self.attach() {
            return false;
        }
        if is_vertical(self.taskbar) {
            return false;
        }
        if self.current_layout() == self.layout {
            self.place();
        } else {
            self.redraw();
        }
        true
    }

    /// Windows announced a light/dark theme change.
    pub fn theme_changed(&mut self) {
        let light = light_taskbar();
        if light != self.light {
            self.light = light;
            self.redraw();
        }
    }

    pub fn set_items(&mut self, items: Vec<Item>) {
        if items != self.items {
            self.items = items;
            self.redraw();
        }
    }

    fn current_layout(&self) -> Layout {
        Layout {
            // SAFETY: any handle value is accepted; 0 is returned for an invalid one.
            dpi: unsafe { GetDpiForWindow(self.taskbar) },
            height: window_rect(self.taskbar).map_or(1, |r| (r.bottom - r.top).max(1)),
            light: self.light,
        }
    }

    fn scale(layout: Layout) -> f32 {
        if layout.dpi == 0 {
            1.0
        } else {
            f32::from(u16::try_from(layout.dpi).unwrap_or(u16::MAX)) / BASE_DPI
        }
    }

    /// Moves the widget next to the notification area (it shifts when tray icons change).
    fn place(&mut self) {
        let Some(tb) = window_rect(self.taskbar) else {
            return;
        };
        let k = Self::scale(self.layout);
        let notify_class = wide("TrayNotifyWnd");
        // SAFETY: `notify_class` is NUL-terminated; `self.taskbar` is a live window.
        let notify = unsafe {
            FindWindowExW(
                self.taskbar,
                std::ptr::null_mut(),
                notify_class.as_ptr(),
                std::ptr::null(),
            )
        };
        let right = window_rect(notify).map_or_else(
            || tb.right - tb.left - render::ceil_px(FALLBACK_RIGHT_MARGIN * k),
            |nr| nr.left - tb.left,
        );
        let (wd, ht) = self.size;
        let pos = (
            right - wd - render::ceil_px(NOTIFY_GAP * k),
            ((tb.bottom - tb.top) - ht) / 2,
            wd,
            ht,
        );
        if self.placed == Some(pos) {
            return;
        }
        // SAFETY: `self.hwnd` is our live child window.
        unsafe {
            SetWindowPos(
                self.hwnd,
                HWND_TOP,
                pos.0,
                pos.1,
                pos.2,
                pos.3,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
        self.placed = Some(pos);
    }

    fn redraw(&mut self) {
        if self.hwnd.is_null() {
            return;
        }
        self.layout = self.current_layout();
        let ht = self.layout.height;
        let k = Self::scale(self.layout);
        let Some((wd, pixels)) =
            Self::paint(&self.items, self.layout.light, k, ht, self.thresholds)
        else {
            log("widget: could not draw (out of GDI resources?)");
            return;
        };
        self.present(wd, ht, &pixels);
        self.size = (wd, ht);
        self.place();
    }

    /// Draws the items for a taskbar of height `ht` pixels at scale `k`; returns the width
    /// and the premultiplied BGRA pixels.
    pub fn paint(
        items: &[Item],
        light: bool,
        k: f32,
        ht: i32,
        t: Thresholds,
    ) -> Option<(i32, Vec<u32>)> {
        let gaps = ITEM_GAP * render::px_f32(i32::try_from(items.len()).unwrap_or(0) - 1).max(0.0);
        let content = items.iter().map(item_width).sum::<f32>() + gaps + PAD * 2.0;
        let wd = render::ceil_px(content.max(PAD * 2.0) * k);
        let cy = render::px_f32(ht) / k / 2.0; // vertical center in 96-DPI units
        let pixels = render::render(wd, ht, |p: &Painter| {
            let mut x = PAD;
            for it in items {
                draw_item(p, it, x, cy, k, light, t);
                x += item_width(it) + ITEM_GAP;
            }
        })?;
        Some((wd, pixels))
    }

    fn present(&self, wd: i32, ht: i32, pixels: &[u32]) {
        let (Some(dc), Some(mut dib)) = (MemDc::new(), Dib::new(wd, ht)) else {
            log("widget: could not allocate the drawing surface");
            return;
        };
        let dst = dib.pixels();
        if dst.len() != pixels.len() {
            log("widget: bitmap size mismatch, skipping this frame");
            return;
        }
        dst.copy_from_slice(pixels);
        let _bitmap = dc.select(dib.bitmap());
        let size = SIZE { cx: wd, cy: ht };
        let src = POINT { x: 0, y: 0 };
        let blend = BLENDFUNCTION {
            BlendOp: u8::try_from(AC_SRC_OVER).unwrap_or(0),
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: u8::try_from(AC_SRC_ALPHA).unwrap_or(1),
        };
        // SAFETY: `self.hwnd` is our layered window; the DC holds a 32-bpp premultiplied
        // bitmap of exactly `size`; all pointers reference locals that outlive the call.
        let ok = unsafe {
            UpdateLayeredWindow(
                self.hwnd,
                std::ptr::null_mut(),
                std::ptr::null(),
                &raw const size,
                dc.handle(),
                &raw const src,
                0,
                &raw const blend,
                ULW_ALPHA,
            )
        };
        if ok == 0 {
            // SAFETY: no arguments; reads this thread's last error.
            let err = unsafe { GetLastError() };
            log(&format!("widget: UpdateLayeredWindow failed ({err})"));
        }
    }

    pub fn destroy(&mut self) {
        // SAFETY: `IsWindow` accepts any value; we only destroy our own window.
        unsafe {
            if !self.hwnd.is_null() && IsWindow(self.hwnd) != 0 {
                DestroyWindow(self.hwnd);
            }
        }
        self.hwnd = std::ptr::null_mut();
    }
}

unsafe extern "system" fn widget_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => LRESULT::try_from(MA_NOACTIVATE).unwrap_or(0),
        WM_LBUTTONUP | WM_RBUTTONUP => {
            let main = MAIN_HWND.load(Ordering::Relaxed);
            // SAFETY: posting to a window handle is safe even if it no longer exists.
            unsafe { PostMessageW(main as HWND, WM_WIDGET_CLICK, 0, 0) };
            0
        }
        // SAFETY: forwarding the unmodified arguments of this window procedure call.
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fill_is_proportional_with_a_visible_minimum() {
        let b = |percent| Status::Battery {
            percent,
            charging: false,
        };
        assert!((fill_width(b(100), 28.0) - 28.0).abs() < f32::EPSILON);
        assert!((fill_width(b(50), 28.0) - 14.0).abs() < f32::EPSILON);
        assert!((fill_width(b(1), 28.0) - 2.0).abs() < f32::EPSILON);
        assert!(fill_width(b(0), 28.0).abs() < f32::EPSILON);
        assert!(fill_width(Status::NoResponse, 28.0).abs() < f32::EPSILON);
    }

    #[test]
    fn widget_uses_the_configured_thresholds() {
        let t = Thresholds { low: 25, warn: 50 };
        let (fill, _, label) = battery_look(
            Status::Battery {
                percent: 40,
                charging: false,
            },
            false,
            t,
        );
        assert_eq!(fill, Level::Warn.colors().0);
        assert_eq!(label, "40");
    }
}
