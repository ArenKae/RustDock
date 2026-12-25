use std::cell::{Cell, RefCell};
use std::ffi::c_void;

use ::windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use ::windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use ::windows::Win32::Graphics::Gdi::ScreenToClient;
use ::windows::Win32::System::LibraryLoader::GetModuleHandleW;
use ::windows::Win32::UI::HiDpi::GetSystemMetricsForDpi;
use ::windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use ::windows::Win32::UI::WindowsAndMessaging::{
    GW_HWNDNEXT, GW_OWNER, GWL_EXSTYLE, GWL_STYLE, GetClassNameW, GetCursorPos,
    GetForegroundWindow, GetTopWindow, GetWindow, GetWindowLongPtrW, GetWindowRect,
    GetWindowThreadProcessId, HICON, HWND_NOTOPMOST, HWND_TOPMOST, ICON_BIG, ICON_SMALL,
    IMAGE_ICON, IsIconic, IsWindow, IsWindowVisible, LR_SHARED, LoadImageW, MA_ACTIVATE,
    MA_NOACTIVATE, SET_WINDOW_POS_FLAGS, SM_CXICON, SM_CXSMICON, SM_CYICON, SM_CYSMICON,
    STYLESTRUCT, SWP_FRAMECHANGED, SWP_HIDEWINDOW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER,
    SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SYSTEM_METRICS_INDEX, SendMessageW,
    SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, WM_LBUTTONDOWN, WM_MOUSEACTIVATE,
    WM_NCDESTROY, WM_SETICON, WM_STYLECHANGING, WS_CAPTION, WS_EX_APPWINDOW, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_MAXIMIZE,
};
use ::windows::core::{Error, PCWSTR, Result};

use super::{Point, Rect, dpi};

const GUARD_SUBCLASS_ID: usize = 0x5744_4F43;
const APP_ICON_RESOURCE: usize = 1;
const SHELL_SURFACE_CLASSES: [&str; 4] = [
    "Progman",
    "WorkerW",
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
];
const SHELL_FLYOUT_CLASS: &str = "Windows.UI.Core.CoreWindow";
const OWNER_CHAIN_LIMIT: usize = 16;
const Z_ORDER_ONLY: SET_WINDOW_POS_FLAGS =
    SET_WINDOW_POS_FLAGS(SWP_NOACTIVATE.0 | SWP_NOMOVE.0 | SWP_NOSIZE.0 | SWP_NOOWNERZORDER.0);
const VISIBILITY_ONLY: SET_WINDOW_POS_FLAGS = SET_WINDOW_POS_FLAGS(
    SWP_NOACTIVATE.0 | SWP_NOMOVE.0 | SWP_NOSIZE.0 | SWP_NOZORDER.0 | SWP_NOOWNERZORDER.0,
);

struct StyleGuard {
    required: u32,
    forbidden: u32,
    corrections: Cell<u32>,
    launch_tiles: RefCell<Vec<Rect>>,
}

impl StyleGuard {
    fn click_activation(&self) -> bool {
        !self.launch_tiles.borrow().is_empty()
    }

    fn enforced(&self, style: u32) -> u32 {
        enforced_style(
            style,
            self.required,
            self.forbidden,
            self.click_activation(),
        )
    }

    fn pressed_on_launch_tile(&self, hwnd: HWND) -> bool {
        let tiles = self.launch_tiles.borrow();
        if tiles.is_empty() {
            return false;
        }
        let mut point = POINT::default();
        if unsafe { GetCursorPos(&mut point) }.is_err()
            || !unsafe { ScreenToClient(hwnd, &mut point) }.as_bool()
        {
            return false;
        }
        let point = Point {
            x: point.x,
            y: point.y,
        };
        tiles.iter().any(|tile| tile.contains(point))
    }
}

fn enforced_style(style: u32, required: u32, forbidden: u32, click_activation: bool) -> u32 {
    let wanted = (style | required) & !forbidden;
    if click_activation {
        wanted & !WS_EX_NOACTIVATE.0
    } else {
        wanted
    }
}

// Only a left press on a launch tile activates; other mouse activations stay MA_NOACTIVATE.
fn mouse_activation(on_launch_tile: bool, mouse_message: u32) -> u32 {
    if on_launch_tile && mouse_message == WM_LBUTTONDOWN {
        MA_ACTIVATE
    } else {
        MA_NOACTIVATE
    }
}

pub struct DockSurface {
    hwnd: HWND,
    guard: Box<StyleGuard>,
}

impl DockSurface {
    pub fn attach(handle: isize) -> Result<Self> {
        let hwnd = hwnd_of(handle);
        let guard = Box::new(StyleGuard {
            required: (WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW).0,
            forbidden: WS_EX_APPWINDOW.0,
            corrections: Cell::new(0),
            launch_tiles: RefCell::new(Vec::new()),
        });
        let guard_data = std::ptr::from_ref::<StyleGuard>(&guard) as usize;
        let installed =
            unsafe { SetWindowSubclass(hwnd, Some(guard_proc), GUARD_SUBCLASS_ID, guard_data) };
        if !installed.as_bool() {
            return Err(Error::from_thread());
        }
        let surface = Self { hwnd, guard };
        surface.enforce_styles()?;
        Ok(surface)
    }

    pub fn handle(&self) -> isize {
        self.hwnd.0 as isize
    }

    pub fn ex_style(&self) -> u32 {
        ex_style(self.hwnd)
    }

    pub fn set_launch_tiles(&self, tiles: Vec<Rect>) -> Result<()> {
        let enabled = !tiles.is_empty();
        let was_enabled = self.guard.click_activation();
        *self.guard.launch_tiles.borrow_mut() = tiles;
        if enabled == was_enabled {
            return Ok(());
        }
        let wanted = self.guard.enforced(self.ex_style());
        unsafe { SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, wanted as isize) };
        if self.ex_style() == wanted {
            Ok(())
        } else {
            Err(Error::from_thread())
        }
    }

    pub fn is_topmost(&self) -> bool {
        self.ex_style() & WS_EX_TOPMOST.0 != 0
    }

    pub fn is_visible(&self) -> bool {
        unsafe { IsWindowVisible(self.hwnd) }.as_bool()
    }

    pub fn style_corrections(&self) -> u32 {
        self.guard.corrections.get()
    }

    pub fn bounds(&self) -> Result<Rect> {
        let mut rect = RECT::default();
        unsafe { GetWindowRect(self.hwnd, &mut rect)? };
        Ok(rect.into())
    }

    pub fn dpi(&self) -> u32 {
        dpi::window_dpi(self.hwnd)
    }

    pub fn show(&self) -> Result<()> {
        unsafe {
            SetWindowPos(
                self.hwnd,
                None,
                0,
                0,
                0,
                0,
                VISIBILITY_ONLY | SWP_SHOWWINDOW,
            )
        }
    }

    pub fn hide(&self) -> Result<()> {
        unsafe {
            SetWindowPos(
                self.hwnd,
                None,
                0,
                0,
                0,
                0,
                VISIBILITY_ONLY | SWP_HIDEWINDOW,
            )
        }
    }

    pub fn raise(&self) -> Result<()> {
        unsafe { SetWindowPos(self.hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, Z_ORDER_ONLY) }
    }

    pub fn lower(&self) -> Result<()> {
        unsafe { SetWindowPos(self.hwnd, Some(HWND_NOTOPMOST), 0, 0, 0, 0, Z_ORDER_ONLY)? };
        match lowering_anchor(self.hwnd) {
            Some(anchor) => unsafe {
                SetWindowPos(self.hwnd, Some(anchor), 0, 0, 0, 0, Z_ORDER_ONLY)
            },
            None => Ok(()),
        }
    }

    fn enforce_styles(&self) -> Result<()> {
        let current = self.ex_style();
        let wanted = self.guard.enforced(current);
        if wanted == current {
            return Ok(());
        }
        unsafe {
            SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, wanted as isize);
            SetWindowPos(
                self.hwnd,
                None,
                0,
                0,
                0,
                0,
                SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            )
        }
    }
}

impl Drop for DockSurface {
    fn drop(&mut self) {
        unsafe {
            let _ = RemoveWindowSubclass(self.hwnd, Some(guard_proc), GUARD_SUBCLASS_ID);
        }
    }
}

pub fn foreground_window_id() -> isize {
    unsafe { GetForegroundWindow() }.0 as isize
}

pub fn activate(handle: isize) -> bool {
    unsafe { SetForegroundWindow(hwnd_of(handle)) }.as_bool()
}

pub fn restore_foreground(handle: isize) -> bool {
    let hwnd = hwnd_of(handle);
    handle != 0
        && unsafe { IsWindow(Some(hwnd)) }.as_bool()
        && unsafe { IsWindowVisible(hwnd) }.as_bool()
        && unsafe { SetForegroundWindow(hwnd) }.as_bool()
}

pub fn is_app_window(handle: isize) -> bool {
    let hwnd = hwnd_of(handle);
    handle != 0
        && unsafe { IsWindow(Some(hwnd)) }.as_bool()
        && unsafe { IsWindowVisible(hwnd) }.as_bool()
        && !unsafe { IsIconic(hwnd) }.as_bool()
        && !is_cloaked(hwnd)
        && !belongs_to_current_process(hwnd)
        && !is_shell_surface(hwnd)
        && class_name(hwnd) != SHELL_FLYOUT_CLASS
}

pub fn mark_tool_window(handle: isize) -> Result<()> {
    let hwnd = hwnd_of(handle);
    let current = ex_style(hwnd);
    let wanted = (current | WS_EX_TOOLWINDOW.0) & !WS_EX_APPWINDOW.0;
    if wanted == current {
        return Ok(());
    }
    unsafe {
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, wanted as isize);
        SetWindowPos(
            hwnd,
            None,
            0,
            0,
            0,
            0,
            SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        )
    }
}

pub fn set_app_icon(handle: isize) -> Result<()> {
    let hwnd = hwnd_of(handle);
    let dpi = dpi::window_dpi(hwnd);
    for (kind, width, height) in [
        (ICON_SMALL, SM_CXSMICON, SM_CYSMICON),
        (ICON_BIG, SM_CXICON, SM_CYICON),
    ] {
        let icon = app_icon(width, height, dpi)?;
        unsafe {
            SendMessageW(
                hwnd,
                WM_SETICON,
                Some(WPARAM(kind as usize)),
                Some(LPARAM(icon.0 as isize)),
            )
        };
    }
    Ok(())
}

pub(super) fn app_icon(
    width: SYSTEM_METRICS_INDEX,
    height: SYSTEM_METRICS_INDEX,
    dpi: u32,
) -> Result<HICON> {
    let module = unsafe { GetModuleHandleW(None)? };
    let icon = unsafe {
        LoadImageW(
            Some(module.into()),
            PCWSTR(APP_ICON_RESOURCE as *const u16),
            IMAGE_ICON,
            GetSystemMetricsForDpi(width, dpi),
            GetSystemMetricsForDpi(height, dpi),
            LR_SHARED,
        )?
    };
    Ok(HICON(icon.0))
}

pub fn window_bounds(handle: isize) -> Result<Rect> {
    let mut rect = RECT::default();
    unsafe { GetWindowRect(hwnd_of(handle), &mut rect)? };
    Ok(rect.into())
}

fn hwnd_of(handle: isize) -> HWND {
    HWND(handle as *mut c_void)
}

pub fn cursor_position() -> Option<Point> {
    let mut point = POINT::default();
    unsafe { GetCursorPos(&mut point) }.ok()?;
    Some(Point {
        x: point.x,
        y: point.y,
    })
}

fn ex_style(hwnd: HWND) -> u32 {
    unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 }
}

pub fn fullscreen_covers(monitor: Rect) -> bool {
    let foreground = unsafe { GetForegroundWindow() };
    if foreground.is_invalid()
        || belongs_to_current_process(foreground)
        || is_shell_surface(foreground)
    {
        return false;
    }
    is_covered(
        foreground,
        owner_of,
        |window| is_fullscreen_window(window, monitor),
        |window| covered_by_same_app(window, monitor),
    )
}

// A window that belongs to a fullscreen one (a player's controller, a dialog) stands for it, on any
// monitor. It needs no visibility of its own: it can keep the foreground after hiding.
fn is_covered<W: Copy>(
    foreground: W,
    owner_of: impl Fn(W) -> Option<W>,
    is_fullscreen: impl Fn(W) -> bool,
    covered_by_same_app: impl Fn(W) -> bool,
) -> bool {
    is_fullscreen(foreground)
        || std::iter::successors(owner_of(foreground), |&window| owner_of(window))
            .take(OWNER_CHAIN_LIMIT)
            .any(is_fullscreen)
        || covered_by_same_app(foreground)
}

// Many dialogs have no owner, so the process links them to the fullscreen window.
fn covered_by_same_app(foreground: HWND, monitor: Rect) -> bool {
    let process = process_of(foreground);
    let hides_the_monitor = frame_of(foreground)
        .is_some_and(|frame| hides_fullscreen(frame, monitor, style_of(foreground)));
    !hides_the_monitor
        && top_level_windows().any(|window| {
            process_of(window) == process
                && can_be_an_app(ex_style(window))
                && is_fullscreen_window(window, monitor)
        })
}

// Leaves out the invisible, click-through overlays some programs stretch over the whole monitor.
fn can_be_an_app(ex_style: u32) -> bool {
    ex_style & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0 | WS_EX_TRANSPARENT.0) == 0
}

fn is_fullscreen_window(window: HWND, monitor: Rect) -> bool {
    if !unsafe { IsWindowVisible(window) }.as_bool()
        || unsafe { IsIconic(window) }.as_bool()
        || is_cloaked(window)
        || belongs_to_current_process(window)
        || is_shell_surface(window)
    {
        return false;
    }
    frame_of(window).is_some_and(|frame| is_fullscreen_frame(frame, monitor, style_of(window)))
}

fn style_of(window: HWND) -> u32 {
    unsafe { GetWindowLongPtrW(window, GWL_STYLE) as u32 }
}

fn owner_of(window: HWND) -> Option<HWND> {
    unsafe { GetWindow(window, GW_OWNER) }.ok()
}

fn frame_of(window: HWND) -> Option<Rect> {
    let mut frame = RECT::default();
    unsafe { GetWindowRect(window, &mut frame) }.ok()?;
    Some(frame.into())
}

fn overlaps(a: Rect, b: Rect) -> bool {
    a.left < b.right && a.right > b.left && a.top < b.bottom && a.bottom > b.top
}

// An ordinary maximized window (caption and maximized) fills the monitor too when the taskbar is
// hidden or absent, but it is not a fullscreen app and must not suppress the dock.
fn is_fullscreen_frame(frame: Rect, monitor: Rect, style: u32) -> bool {
    let covers = frame.left <= monitor.left
        && frame.top <= monitor.top
        && frame.right >= monitor.right
        && frame.bottom >= monitor.bottom;
    covers && !is_ordinary_maximized(style)
}

// A maximized window's frame reaches a few pixels into the neighboring monitors, so its center says
// which monitor it is on.
fn hides_fullscreen(frame: Rect, monitor: Rect, style: u32) -> bool {
    let center = Point {
        x: frame.left + frame.width() / 2,
        y: frame.top + frame.height() / 2,
    };
    is_ordinary_maximized(style) && monitor.contains(center)
}

fn is_ordinary_maximized(style: u32) -> bool {
    style & WS_CAPTION.0 == WS_CAPTION.0 && style & WS_MAXIMIZE.0 != 0
}

fn top_level_windows() -> impl Iterator<Item = HWND> {
    std::iter::successors(unsafe { GetTopWindow(None) }.ok(), |&window| {
        unsafe { GetWindow(window, GW_HWNDNEXT) }.ok()
    })
}

// The dock goes directly behind the lowest window that overlaps it, so it is behind every window
// that could cover it and still above the desktop and anything elsewhere on screen.
fn lowering_anchor(own: HWND) -> Option<HWND> {
    let mut dock = RECT::default();
    unsafe { GetWindowRect(own, &mut dock) }.ok()?;
    top_level_windows()
        .filter(|&window| window != own && covers_dock(window, &dock))
        .last()
}

fn covers_dock(window: HWND, dock: &RECT) -> bool {
    if ex_style(window) & WS_EX_TOPMOST.0 != 0
        || !unsafe { IsWindowVisible(window) }.as_bool()
        || unsafe { IsIconic(window) }.as_bool()
        || is_cloaked(window)
        || belongs_to_current_process(window)
        || is_shell_surface(window)
    {
        return false;
    }
    frame_of(window).is_some_and(|frame| overlaps(frame, Rect::from(*dock)))
}

fn is_cloaked(window: HWND) -> bool {
    let mut cloaked = 0u32;
    unsafe {
        DwmGetWindowAttribute(
            window,
            DWMWA_CLOAKED,
            std::ptr::from_mut(&mut cloaked).cast(),
            size_of::<u32>() as u32,
        )
    }
    .is_ok()
        && cloaked != 0
}

fn belongs_to_current_process(hwnd: HWND) -> bool {
    process_of(hwnd) == std::process::id()
}

fn process_of(hwnd: HWND) -> u32 {
    let mut process_id = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut process_id)) };
    process_id
}

fn is_shell_surface(hwnd: HWND) -> bool {
    SHELL_SURFACE_CLASSES.contains(&class_name(hwnd).as_str())
}

fn class_name(hwnd: HWND) -> String {
    let mut buffer = [0u16; 256];
    let length = unsafe { GetClassNameW(hwnd, &mut buffer) }.max(0) as usize;
    String::from_utf16_lossy(&buffer[..length])
}

pub fn foreground_class() -> String {
    class_of(foreground_window_id())
}

pub fn class_of(handle: isize) -> String {
    if handle == 0 {
        return "none".to_owned();
    }
    class_name(hwnd_of(handle))
}

// The guard lives in a Box owned by DockSurface, which removes this subclass before dropping it;
// WM_NCDESTROY removes it earlier when the window dies first.
unsafe extern "system" fn guard_proc(
    hwnd: HWND,
    id: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _subclass_id: usize,
    guard_data: usize,
) -> LRESULT {
    unsafe {
        match id {
            WM_MOUSEACTIVATE => {
                let guard = &*(guard_data as *const StyleGuard);
                let mouse_message = (lparam.0 as u32) >> 16;
                let on_launch_tile =
                    mouse_message == WM_LBUTTONDOWN && guard.pressed_on_launch_tile(hwnd);
                return LRESULT(mouse_activation(on_launch_tile, mouse_message) as isize);
            }
            WM_STYLECHANGING if wparam.0 as i32 == GWL_EXSTYLE.0 => {
                let guard = &*(guard_data as *const StyleGuard);
                let change = &mut *(lparam.0 as *mut STYLESTRUCT);
                let wanted = guard.enforced(change.styleNew);
                if wanted != change.styleNew {
                    tracing::debug!(
                        requested = format_args!("{:#x}", change.styleNew),
                        enforced = format_args!("{wanted:#x}"),
                        "dock extended style corrected"
                    );
                    change.styleNew = wanted;
                    guard.corrections.set(guard.corrections.get() + 1);
                }
            }
            WM_NCDESTROY => {
                let _ = RemoveWindowSubclass(hwnd, Some(guard_proc), GUARD_SUBCLASS_ID);
            }
            _ => {}
        }
        DefSubclassProc(hwnd, id, wparam, lparam)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MONITOR: Rect = Rect {
        left: -1920,
        top: 135,
        right: 0,
        bottom: 1215,
    };
    const POPUP: u32 = 0x8000_0000;
    const OVERLAPPED_WINDOW: u32 = 0x00CF_0000;

    #[test]
    fn a_popup_window_covering_the_monitor_is_fullscreen() {
        assert!(is_fullscreen_frame(MONITOR, MONITOR, POPUP));
    }

    #[test]
    fn a_frame_larger_than_the_monitor_still_covers_it() {
        let frame = Rect::new(-1928, 127, 8, 1223);
        assert!(is_fullscreen_frame(frame, MONITOR, OVERLAPPED_WINDOW));
    }

    #[test]
    fn a_maximized_window_with_a_caption_is_not_fullscreen() {
        let frame = Rect::new(-1928, 127, 8, 1223);
        let style = OVERLAPPED_WINDOW | WS_MAXIMIZE.0;
        assert!(!is_fullscreen_frame(frame, MONITOR, style));
    }

    #[test]
    fn a_window_that_leaves_part_of_the_monitor_uncovered_is_not_fullscreen() {
        for frame in [
            Rect::new(-1920, 135, 0, 1175),
            Rect::new(-1900, 135, 0, 1215),
            Rect::new(-1920, 160, 0, 1215),
            Rect::new(-1920, 135, -20, 1215),
        ] {
            assert!(!is_fullscreen_frame(frame, MONITOR, POPUP), "{frame}");
        }
    }

    #[test]
    fn a_captionless_maximized_window_is_fullscreen() {
        assert!(is_fullscreen_frame(MONITOR, MONITOR, POPUP | WS_MAXIMIZE.0));
    }

    const PLAYER: u32 = 1;
    const CONTROLLER: u32 = 2;
    const DIALOG: u32 = 3;
    const DIALOG_CHILD: u32 = 4;
    const NOTEPAD: u32 = 5;
    const EDITOR_DIALOG: u32 = 6;
    const EDITOR: u32 = 7;
    const PLAYER_MESSAGES: u32 = 8;

    fn owner(window: u32) -> Option<u32> {
        match window {
            CONTROLLER | DIALOG => Some(PLAYER),
            DIALOG_CHILD => Some(DIALOG),
            EDITOR_DIALOG => Some(EDITOR),
            _ => None,
        }
    }

    fn covered_with_the_player_fullscreen(foreground: u32) -> bool {
        is_covered(
            foreground,
            owner,
            |window| window == PLAYER,
            |window| window == PLAYER_MESSAGES,
        )
    }

    #[test]
    fn a_fullscreen_window_in_the_foreground_covers_the_monitor() {
        assert!(covered_with_the_player_fullscreen(PLAYER));
    }

    #[test]
    fn a_window_owned_by_a_fullscreen_one_keeps_the_monitor_covered() {
        for window in [CONTROLLER, DIALOG, DIALOG_CHILD] {
            assert!(covered_with_the_player_fullscreen(window), "{window}");
        }
    }

    #[test]
    fn a_window_of_another_app_releases_the_monitor() {
        for window in [NOTEPAD, EDITOR, EDITOR_DIALOG] {
            assert!(!covered_with_the_player_fullscreen(window), "{window}");
        }
    }

    #[test]
    fn an_unowned_window_of_the_fullscreen_app_keeps_the_monitor_covered() {
        assert!(covered_with_the_player_fullscreen(PLAYER_MESSAGES));
    }

    #[test]
    fn only_a_maximized_window_on_the_same_monitor_hides_a_fullscreen_one() {
        let maximized = OVERLAPPED_WINDOW | WS_MAXIMIZE.0;
        let here = Rect::new(-1928, 127, 8, 1183);
        let next_door = Rect::new(-9, -9, 2569, 1399);
        assert!(hides_fullscreen(here, MONITOR, maximized));
        assert!(!hides_fullscreen(here, MONITOR, OVERLAPPED_WINDOW));
        assert!(!hides_fullscreen(next_door, MONITOR, maximized));
    }

    #[test]
    fn an_owner_cycle_ends() {
        assert!(!is_covered(
            CONTROLLER,
            |window| Some(if window == CONTROLLER {
                DIALOG
            } else {
                CONTROLLER
            }),
            |window| window == PLAYER,
            |_| false,
        ));
    }

    #[test]
    fn overlays_and_helper_windows_are_not_the_fullscreen_window_of_an_app() {
        assert!(can_be_an_app(0));
        assert!(can_be_an_app(WS_EX_TOPMOST.0 | WS_EX_APPWINDOW.0));
        for style in [
            WS_EX_TOOLWINDOW.0,
            WS_EX_NOACTIVATE.0,
            WS_EX_TRANSPARENT.0 | WS_EX_TOPMOST.0,
        ] {
            assert!(!can_be_an_app(style), "{style:#x}");
        }
    }

    #[test]
    fn frames_overlap_only_when_they_share_some_area() {
        assert!(overlaps(Rect::new(-1360, 1150, -560, 1215), MONITOR));
        assert!(overlaps(Rect::new(-200, 500, 300, 700), MONITOR));
        for frame in [
            Rect::new(0, 135, 800, 600),
            Rect::new(-1920, 1215, -1120, 1280),
            Rect::new(-32000, -32000, -31840, -31972),
        ] {
            assert!(!overlaps(frame, MONITOR), "{frame}");
        }
    }

    const REQUIRED: u32 = WS_EX_NOACTIVATE.0 | WS_EX_TOOLWINDOW.0;
    const LAYERED: u32 = 0x0008_0000;

    #[test]
    fn the_guard_keeps_the_dock_unactivatable_by_default() {
        let style = enforced_style(
            LAYERED | WS_EX_APPWINDOW.0,
            REQUIRED,
            WS_EX_APPWINDOW.0,
            false,
        );
        assert_eq!(style, LAYERED | REQUIRED);
    }

    #[test]
    fn click_activation_drops_only_the_no_activate_bit() {
        let style = enforced_style(
            LAYERED | WS_EX_NOACTIVATE.0 | WS_EX_APPWINDOW.0,
            REQUIRED,
            WS_EX_APPWINDOW.0,
            true,
        );
        assert_eq!(style, LAYERED | WS_EX_TOOLWINDOW.0);
    }

    #[test]
    fn only_a_left_press_activates_and_only_when_allowed() {
        const WM_MOUSEMOVE: u32 = 0x0200;
        const WM_RBUTTONDOWN: u32 = 0x0204;
        const WM_MBUTTONDOWN: u32 = 0x0207;
        assert_eq!(mouse_activation(true, WM_LBUTTONDOWN), MA_ACTIVATE);
        for message in [WM_MOUSEMOVE, WM_RBUTTONDOWN, WM_MBUTTONDOWN] {
            assert_eq!(
                mouse_activation(true, message),
                MA_NOACTIVATE,
                "{message:#x}"
            );
        }
        for message in [WM_LBUTTONDOWN, WM_MOUSEMOVE, WM_RBUTTONDOWN] {
            assert_eq!(
                mouse_activation(false, message),
                MA_NOACTIVATE,
                "{message:#x}"
            );
        }
    }
}
