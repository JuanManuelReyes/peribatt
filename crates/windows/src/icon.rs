//! Tray icons: a rounded badge with a short label (battery number, age, "?"), sized for the
//! current DPI and drawn with the same renderer as the widget.

use windows_sys::Win32::UI::HiDpi::{GetDpiForSystem, GetSystemMetricsForDpi};
use windows_sys::Win32::UI::WindowsAndMessaging::SM_CXSMICON;

use crate::gdi::Icon;
use crate::render::{self, Font, Rect, Rgb};

/// Side of a notification-area icon in pixels.
pub fn tray_icon_size() -> i32 {
    // SAFETY: plain value arguments; both functions only read system settings.
    unsafe { GetSystemMetricsForDpi(SM_CXSMICON, GetDpiForSystem()) }.clamp(16, 64)
}

/// An icon showing `text` on a rounded `bg` badge.
pub fn badge(text: &str, bg: Rgb, fg: Rgb) -> Option<Icon> {
    let size = tray_icon_size();
    let s = render::px_f32(size);
    // Big for one or two characters, smaller for "100".
    let font_px = if text.chars().count() <= 2 {
        s * 0.82
    } else {
        s * 0.60
    };
    let pixels = render::render(size, size, |p| {
        p.fill_round_rect(Rect::new(0.0, 0.0, s, s), s * 0.22, bg);
        let font = Font {
            face: "Segoe UI",
            px: font_px,
            bold: true,
        };
        p.text(text, Rect::new(-2.0, 0.0, s + 4.0, s), &font, fg);
    })?;
    render::icon(size, size, &pixels)
}

#[cfg(test)]
mod tests {
    #[test]
    fn badges_are_created_for_every_label_length() {
        let (bg, fg) = (super::Rgb(40, 150, 70), super::Rgb(255, 255, 255));
        for label in ["?", "84", "100", "2d"] {
            assert!(super::badge(label, bg, fg).is_some(), "badge {label}");
        }
    }
}
