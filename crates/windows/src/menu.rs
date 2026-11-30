//! The popup menu opened from the widget or a tray icon.

use windows_sys::Win32::Foundation::{HWND, POINT};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, GetCursorPos, HMENU, MENU_ITEM_FLAGS, MF_CHECKED,
    MF_GRAYED, MF_SEPARATOR, MF_STRING, PostMessageW, SetForegroundWindow, TPM_RETURNCMD,
    TPM_RIGHTBUTTON, TrackPopupMenu, WM_NULL,
};

use peribatt_i18n::{Msg, Text};

/// What the user picked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Refresh,
    ToggleAutostart,
    OpenSettingsFolder,
    Quit,
    /// The menu was dismissed.
    Nothing,
}

const ID_REFRESH: usize = 1;
const ID_AUTOSTART: usize = 2;
const ID_SETTINGS: usize = 3;
const ID_QUIT: usize = 4;

impl Choice {
    const fn from_id(id: usize) -> Self {
        match id {
            ID_REFRESH => Self::Refresh,
            ID_AUTOSTART => Self::ToggleAutostart,
            ID_SETTINGS => Self::OpenSettingsFolder,
            ID_QUIT => Self::Quit,
            _ => Self::Nothing,
        }
    }
}

/// Owns a popup menu and destroys it on drop.
struct Menu(HMENU);

impl Menu {
    fn new() -> Option<Self> {
        // SAFETY: no arguments; the result is checked.
        let handle = unsafe { CreatePopupMenu() };
        (!handle.is_null()).then_some(Self(handle))
    }

    fn item(&self, flags: MENU_ITEM_FLAGS, id: usize, label: &str) {
        let label: Vec<u16> = label.encode_utf16().chain(std::iter::once(0)).collect();
        // SAFETY: the menu is live and `label` is NUL-terminated; the menu copies the text.
        unsafe { AppendMenuW(self.0, flags, id, label.as_ptr()) };
    }

    fn separator(&self) {
        // SAFETY: the menu is live; separators take no text.
        unsafe { AppendMenuW(self.0, MF_SEPARATOR, 0, std::ptr::null()) };
    }
}

impl Drop for Menu {
    fn drop(&mut self) {
        // SAFETY: we own the menu and it is no longer displayed.
        unsafe { DestroyMenu(self.0) };
    }
}

/// Shows the menu at the cursor and returns the user's choice. `devices` are the greyed-out
/// lines at the top, one per device. This runs a modal loop that re-enters the window
/// procedure of `owner`, so callers must not hold any borrow of the app state.
pub fn show(owner: HWND, devices: &[String], text: Text, autostart_on: bool) -> Choice {
    let Some(menu) = Menu::new() else {
        return Choice::Nothing;
    };
    if devices.is_empty() {
        menu.item(MF_STRING | MF_GRAYED, 0, text.get(Msg::MenuSearching));
    }
    for line in devices {
        menu.item(MF_STRING | MF_GRAYED, 0, line);
    }
    menu.separator();
    menu.item(MF_STRING, ID_REFRESH, text.get(Msg::MenuRefresh));
    let autostart_flags = if autostart_on {
        MF_STRING | MF_CHECKED
    } else {
        MF_STRING
    };
    menu.item(
        autostart_flags,
        ID_AUTOSTART,
        text.get(Msg::MenuStartWithWindows),
    );
    menu.item(
        MF_STRING,
        ID_SETTINGS,
        text.get(Msg::MenuOpenSettingsFolder),
    );
    menu.separator();
    menu.item(MF_STRING, ID_QUIT, text.get(Msg::MenuQuit));

    let mut pt = POINT { x: 0, y: 0 };
    // SAFETY: `pt` is a valid out-pointer; the menu and `owner` are live. The foreground
    // window and the WM_NULL post are the documented way to make the menu close properly.
    let id = unsafe {
        GetCursorPos(&raw mut pt);
        SetForegroundWindow(owner);
        let id = TrackPopupMenu(
            menu.0,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            pt.x,
            pt.y,
            0,
            owner,
            std::ptr::null(),
        );
        PostMessageW(owner, WM_NULL, 0, 0);
        id
    };
    Choice::from_id(usize::try_from(id).unwrap_or(0))
}
