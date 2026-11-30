use std::cell::Cell;
use std::iter;

use ::windows::Win32::Foundation::{E_FAIL, HWND, LPARAM, WPARAM};
use ::windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_SETVERSION, NIN_SELECT,
    NINF_KEY, NOTIFYICON_VERSION_4, NOTIFYICONDATAW, NOTIFYICONDATAW_0, Shell_NotifyIconW,
};
use ::windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, HICON, HMENU, MF_STRING, PostMessageW, SM_CXSMICON,
    SM_CYSMICON, SetForegroundWindow, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu,
    WM_APP, WM_CONTEXTMENU, WM_NULL,
};
use ::windows::core::{Error, PCWSTR, Result};

use super::{Point, dpi, window};

pub(super) const TRAY_MESSAGE: u32 = WM_APP + 5;
const ICON_ID: u32 = 1;
const TOOLTIP: &str = "RustDock";
const TIP_CAPACITY: usize = 128;
const NIN_KEYSELECT: u32 = NIN_SELECT | NINF_KEY;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayCommand {
    Settings,
    Quit,
}

impl TrayCommand {
    pub fn label(self) -> &'static str {
        match self {
            TrayCommand::Settings => "Dock settings…",
            TrayCommand::Quit => "Quit RustDock",
        }
    }
}

const MENU: [TrayCommand; 2] = [TrayCommand::Settings, TrayCommand::Quit];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TrayInput {
    Select,
    ContextMenu(Point),
}

pub(super) fn decode(wparam: WPARAM, lparam: LPARAM) -> Option<TrayInput> {
    match (lparam.0 & 0xFFFF) as u32 {
        WM_CONTEXTMENU => Some(TrayInput::ContextMenu(Point {
            x: i32::from(wparam.0 as u16 as i16),
            y: i32::from((wparam.0 >> 16) as u16 as i16),
        })),
        NIN_SELECT | NIN_KEYSELECT => Some(TrayInput::Select),
        _ => None,
    }
}

pub struct TrayIcon {
    hwnd: HWND,
    added: Cell<bool>,
}

impl TrayIcon {
    pub(super) fn new(hwnd: HWND) -> Self {
        Self {
            hwnd,
            added: Cell::new(false),
        }
    }

    pub fn register(&self) -> Result<()> {
        self.remove();
        let icon = window::app_icon(SM_CXSMICON, SM_CYSMICON, dpi::system_dpi())?;
        let data = add_data(self.hwnd, icon);
        if !unsafe { Shell_NotifyIconW(NIM_ADD, &data) }.as_bool() {
            return Err(Error::from_hresult(E_FAIL));
        }
        self.added.set(true);
        let data = version_data(self.hwnd);
        if !unsafe { Shell_NotifyIconW(NIM_SETVERSION, &data) }.as_bool() {
            self.remove();
            return Err(Error::from_hresult(E_FAIL));
        }
        Ok(())
    }

    pub fn remove(&self) {
        if self.added.replace(false) {
            let data = identity(self.hwnd);
            let _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &data) };
        }
    }
}

struct PopupMenu(HMENU);

impl Drop for PopupMenu {
    fn drop(&mut self) {
        let _ = unsafe { DestroyMenu(self.0) };
    }
}

pub(super) fn choose_command(owner: HWND, at: Point) -> Option<TrayCommand> {
    let menu = PopupMenu(unsafe { CreatePopupMenu() }.ok()?);
    for (index, command) in MENU.iter().enumerate() {
        let label = wide(command.label());
        unsafe { AppendMenuW(menu.0, MF_STRING, menu_id(index), PCWSTR(label.as_ptr())) }.ok()?;
    }
    let _ = unsafe { SetForegroundWindow(owner) };
    let chosen = unsafe {
        TrackPopupMenu(
            menu.0,
            TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY,
            at.x,
            at.y,
            None,
            owner,
            None,
        )
    };
    let _ = unsafe { PostMessageW(Some(owner), WM_NULL, WPARAM(0), LPARAM(0)) };
    command_for_id(chosen.0)
}

fn menu_id(index: usize) -> usize {
    index + 1
}

fn command_for_id(id: i32) -> Option<TrayCommand> {
    let index = usize::try_from(id).ok()?.checked_sub(1)?;
    MENU.get(index).copied()
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(iter::once(0)).collect()
}

fn identity(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: ICON_ID,
        ..Default::default()
    }
}

fn add_data(hwnd: HWND, icon: HICON) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP,
        uCallbackMessage: TRAY_MESSAGE,
        hIcon: icon,
        szTip: tip_text(TOOLTIP),
        ..identity(hwnd)
    }
}

fn version_data(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        Anonymous: NOTIFYICONDATAW_0 {
            uVersion: NOTIFYICON_VERSION_4,
        },
        ..identity(hwnd)
    }
}

fn tip_text(text: &str) -> [u16; TIP_CAPACITY] {
    let mut tip = [0u16; TIP_CAPACITY];
    for (slot, unit) in tip[..TIP_CAPACITY - 1].iter_mut().zip(text.encode_utf16()) {
        *slot = unit;
    }
    tip
}

#[cfg(test)]
mod tests {
    use ::windows::Win32::UI::Shell::{NIN_BALLOONSHOW, NIN_POPUPCLOSE, NIN_POPUPOPEN};

    use super::*;

    const LEFT_CLICK: u32 = NIN_SELECT;
    const RIGHT_CLICK: u32 = WM_CONTEXTMENU;

    fn anchor(x: i16, y: i16) -> WPARAM {
        WPARAM(usize::from(x as u16) | (usize::from(y as u16) << 16))
    }

    fn event(code: u32) -> LPARAM {
        LPARAM(((ICON_ID as isize) << 16) | code as isize)
    }

    #[test]
    fn a_click_or_keyboard_selection_opens_settings() {
        for code in [LEFT_CLICK, NIN_KEYSELECT] {
            assert_eq!(
                decode(anchor(10, 20), event(code)),
                Some(TrayInput::Select),
                "{code:#x}"
            );
        }
    }

    #[test]
    fn the_context_menu_opens_at_the_anchor() {
        assert_eq!(
            decode(anchor(1850, 1060), event(RIGHT_CLICK)),
            Some(TrayInput::ContextMenu(Point { x: 1850, y: 1060 }))
        );
    }

    #[test]
    fn anchors_on_monitors_left_of_or_above_the_primary_are_negative() {
        assert_eq!(
            decode(anchor(-1900, -20), event(RIGHT_CLICK)),
            Some(TrayInput::ContextMenu(Point { x: -1900, y: -20 }))
        );
    }

    #[test]
    fn other_notifications_are_ignored() {
        for code in [
            0x200,
            0x201,
            0x202,
            0x205,
            NIN_POPUPOPEN,
            NIN_POPUPCLOSE,
            NIN_BALLOONSHOW,
        ] {
            assert_eq!(decode(anchor(5, 5), event(code)), None, "{code:#x}");
        }
    }

    #[test]
    fn the_icon_id_in_the_high_word_does_not_hide_the_event() {
        let lparam = LPARAM(((77isize) << 16) | RIGHT_CLICK as isize);
        assert!(matches!(
            decode(anchor(1, 2), lparam),
            Some(TrayInput::ContextMenu(_))
        ));
    }

    #[test]
    fn the_menu_offers_settings_then_quit() {
        let labels: Vec<&str> = MENU.iter().map(|command| command.label()).collect();
        assert_eq!(labels, vec!["Dock settings…", "Quit RustDock"]);
    }

    #[test]
    fn menu_ids_start_at_one_and_zero_means_nothing_was_chosen() {
        for (index, command) in MENU.iter().enumerate() {
            assert_eq!(command_for_id(menu_id(index) as i32), Some(*command));
        }
        assert_eq!(command_for_id(0), None);
        assert_eq!(command_for_id(-1), None);
        assert_eq!(command_for_id(MENU.len() as i32 + 1), None);
    }

    #[test]
    fn the_icon_is_added_with_a_callback_icon_and_a_tooltip() {
        let hwnd = HWND(0x1234 as *mut _);
        let data = add_data(hwnd, HICON(0x55 as *mut _));
        assert_eq!(data.cbSize as usize, size_of::<NOTIFYICONDATAW>());
        assert_eq!(data.hWnd, hwnd);
        assert_eq!(data.uID, ICON_ID);
        assert_eq!(data.uCallbackMessage, TRAY_MESSAGE);
        assert_eq!(data.hIcon, HICON(0x55 as *mut _));
        for flag in [NIF_MESSAGE, NIF_ICON, NIF_TIP, NIF_SHOWTIP] {
            assert_eq!(data.uFlags & flag, flag);
        }
    }

    #[test]
    fn the_tooltip_is_the_program_name_and_ends_with_a_terminator() {
        let tip = tip_text(TOOLTIP);
        let length = tip.iter().position(|unit| *unit == 0).unwrap();
        assert_eq!(String::from_utf16(&tip[..length]).unwrap(), "RustDock");
        assert!(tip[length..].iter().all(|unit| *unit == 0));
    }

    #[test]
    fn a_long_tooltip_is_cut_to_leave_room_for_the_terminator() {
        let tip = tip_text(&"x".repeat(300));
        assert!(
            tip[..TIP_CAPACITY - 1]
                .iter()
                .all(|unit| *unit == 'x' as u16)
        );
        assert_eq!(tip[TIP_CAPACITY - 1], 0);
    }

    #[test]
    fn the_version_request_selects_version_4_and_names_the_same_icon() {
        let hwnd = HWND(0x1234 as *mut _);
        let data = version_data(hwnd);
        assert_eq!(unsafe { data.Anonymous.uVersion }, NOTIFYICON_VERSION_4);
        assert_eq!((data.hWnd, data.uID), (hwnd, ICON_ID));
        assert_eq!(data.cbSize as usize, size_of::<NOTIFYICONDATAW>());
    }

    #[test]
    fn removal_names_only_the_window_and_the_icon_id() {
        let hwnd = HWND(0x1234 as *mut _);
        let data = identity(hwnd);
        assert_eq!((data.hWnd, data.uID), (hwnd, ICON_ID));
        assert_eq!(data.uFlags.0, 0);
    }

    #[test]
    fn removing_an_icon_that_was_never_added_does_nothing() {
        let tray = TrayIcon::new(HWND::default());
        tray.remove();
        assert!(!tray.added.get());
    }
}
