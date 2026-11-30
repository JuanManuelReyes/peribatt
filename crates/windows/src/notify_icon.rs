//! One icon in the notification area (system tray), with the shell calls behind it.

use windows_sys::Win32::Foundation::{HWND, LPARAM};
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIIF_WARNING, NIM_ADD, NIM_DELETE,
    NIM_MODIFY, NIM_SETVERSION, NIN_SELECT, NOTIFYICON_VERSION_4, NOTIFYICONDATAW,
    Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{HICON, WM_CONTEXTMENU};

/// `NIN_SELECT | NINF_KEY` (shellapi.h): icon selected with the keyboard. Not exported by
/// windows-sys.
const NIN_KEYSELECT: u32 = NIN_SELECT | 1;

/// True for the callback events that should open the menu. With `NOTIFYICON_VERSION_4` the
/// low word of `lparam` is the event; the shell also sends the raw mouse messages, and handling
/// only these avoids opening the menu twice.
pub fn is_menu_event(lparam: LPARAM) -> bool {
    let event = u32::try_from(lparam & 0xFFFF).unwrap_or(0);
    matches!(event, WM_CONTEXTMENU | NIN_SELECT | NIN_KEYSELECT)
}

/// Copies `s` into a fixed UTF-16 buffer, truncating it and always NUL-terminating it.
fn copy_wstr(dst: &mut [u16], s: &str) {
    let Some(max) = dst.len().checked_sub(1) else {
        return;
    };
    let mut n = 0;
    for (d, c) in dst.iter_mut().zip(s.encode_utf16()).take(max) {
        *d = c;
        n += 1;
    }
    dst[n] = 0;
}

/// A notification-area icon owned by window `hwnd` with id `uid`.
pub struct NotifyIcon {
    hwnd: HWND,
    uid: u32,
    /// Whether the shell currently has it.
    shown: bool,
}

impl NotifyIcon {
    pub const fn new(hwnd: HWND, uid: u32) -> Self {
        Self {
            hwnd,
            uid,
            shown: false,
        }
    }

    fn data(&self) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW {
            cbSize: u32::try_from(size_of::<NOTIFYICONDATAW>()).unwrap_or(0),
            hWnd: self.hwnd,
            uID: self.uid,
            ..Default::default()
        }
    }

    /// Adds or updates the icon. If an update fails (the shell lost the icon, for example
    /// after Explorer restarted) it is added again. Returns whether the shell accepted it.
    pub fn show(&mut self, icon: HICON, tip: &str, callback_message: u32) -> bool {
        let mut nid = self.data();
        nid.uFlags = NIF_ICON | NIF_TIP | NIF_MESSAGE | NIF_SHOWTIP;
        nid.uCallbackMessage = callback_message;
        nid.hIcon = icon;
        copy_wstr(&mut nid.szTip, tip);
        // SAFETY: `nid` is fully initialized and outlives each call.
        self.shown = unsafe {
            if self.shown && Shell_NotifyIconW(NIM_MODIFY, &raw const nid) != 0 {
                true
            } else if Shell_NotifyIconW(NIM_ADD, &raw const nid) == 0 {
                false
            } else {
                nid.Anonymous.uVersion = NOTIFYICON_VERSION_4;
                Shell_NotifyIconW(NIM_SETVERSION, &raw const nid);
                true
            }
        };
        self.shown
    }

    pub fn hide(&mut self) {
        if self.shown {
            let nid = self.data();
            // SAFETY: `nid` identifies our icon and outlives the call.
            unsafe { Shell_NotifyIconW(NIM_DELETE, &raw const nid) };
        }
        self.shown = false;
    }

    /// The shell dropped every icon (Explorer restarted); the next `show` adds it again.
    pub const fn forget(&mut self) {
        self.shown = false;
    }

    /// Shows a warning notification from this icon. Returns whether the shell accepted it.
    pub fn warn(&self, title: &str, body: &str) -> bool {
        if !self.shown {
            return false;
        }
        let mut nid = self.data();
        nid.uFlags = NIF_INFO;
        nid.dwInfoFlags = NIIF_WARNING;
        copy_wstr(&mut nid.szInfoTitle, title);
        copy_wstr(&mut nid.szInfo, body);
        // SAFETY: `nid` identifies our icon and outlives the call.
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &raw const nid) != 0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_wstr_truncates_and_terminates() {
        let mut buf = [0xFFFF_u16; 4];
        copy_wstr(&mut buf, "abcdef");
        assert_eq!(buf, [u16::from(b'a'), u16::from(b'b'), u16::from(b'c'), 0]);
        let mut empty: [u16; 0] = [];
        copy_wstr(&mut empty, "x"); // must not panic
    }

    #[test]
    fn only_select_and_context_menu_open_the_menu() {
        use windows_sys::Win32::UI::WindowsAndMessaging::{WM_LBUTTONUP, WM_RBUTTONUP};
        let lparam = |event: u32| LPARAM::try_from(event).unwrap_or(0);
        assert!(is_menu_event(lparam(WM_CONTEXTMENU)));
        assert!(is_menu_event(lparam(NIN_SELECT)));
        assert!(is_menu_event(lparam(NIN_KEYSELECT)));
        assert!(!is_menu_event(lparam(WM_LBUTTONUP)));
        assert!(!is_menu_event(lparam(WM_RBUTTONUP)));
    }
}
