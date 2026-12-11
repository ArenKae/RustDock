use std::cell::{Cell, RefCell};
use std::ffi::c_void;

use ::windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use ::windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use ::windows::Win32::Graphics::Gdi::ScreenToClient;
use ::windows::Win32::System::LibraryLoader::GetModuleHandleW;
use ::windows::Win32::UI::HiDpi::GetSystemMetricsForDpi;
use ::windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use ::windows::Win32::UI::WindowsAndMessaging::{
    GW_HWNDNEXT, GWL_EXSTYLE, GWL_STYLE, GetClassNameW, GetCursorPos, GetForegroundWindow,
    GetTopWindow, GetWindow, GetWindowLongPtrW, GetWindowRect, GetWindowThreadProcessId, HICON,
    HWND_NOTOPMOST, HWND_TOPMOST, ICON_BIG, ICON_SMALL, IMAGE_ICON, IsIconic, IsWindow,
    IsWindowVisible, LR_SHARED, LoadImageW, MA_ACTIVATE, MA_NOACTIVATE, SET_WINDOW_POS_FLAGS,
    SM_CXICON, SM_CXSMICON, SM_CYICON, SM_CYSMICON, STYLESTRUCT, SWP_FRAMECHANGED, SWP_HIDEWINDOW,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW,
    SYSTEM_METRICS_INDEX, SendMessageW, SetForegroundWindow, SetWindowLongPtrW, SetWindowPos,
    WM_LBUTTONDOWN, WM_MOUSEACTIVATE, WM_NCDESTROY, WM_SETICON, WM_STYLECHANGING, WS_CAPTION,
    WS_EX_APPWINDOW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_MAXIMIZE,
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
        || !unsafe { IsWindowVisible(foreground) }.as_bool()
        || unsafe { IsIconic(foreground) }.as_bool()
        || is_cloaked(foreground)
        || belongs_to_current_process(foreground)
        || is_shell_surface(foreground)
    {
        return false;
    }
    let mut frame = RECT::default();
    if unsafe { GetWindowRect(foreground, &mut frame) }.is_err() {
        return false;
    }
    let style = unsafe { GetWindowLongPtrW(foreground, GWL_STYLE) } as u32;
    is_fullscreen_frame(frame.into(), monitor, style)
}

// An ordinary maximized window (caption and maximized) fills the monitor too when the taskbar is
// hidden or absent, but it is not a fullscreen app and must not suppress the dock.
fn is_fullscreen_frame(frame: Rect, monitor: Rect, style: u32) -> bool {
    let covers = frame.left <= monitor.left
        && frame.top <= monitor.top
        && frame.right >= monitor.right
        && frame.bottom >= monitor.bottom;
    let ordinary_maximize = style & WS_CAPTION.0 == WS_CAPTION.0 && style & WS_MAXIMIZE.0 != 0;
    covers && !ordinary_maximize
}

// The dock goes directly behind the lowest window that overlaps it, so it is behind every window
// that could cover it and still above the desktop and anything elsewhere on screen.
fn lowering_anchor(own: HWND) -> Option<HWND> {
    let mut dock = RECT::default();
    unsafe { GetWindowRect(own, &mut dock) }.ok()?;
    let mut lowest = None;
    let mut candidate = unsafe { GetTopWindow(None) }.ok();
    while let Some(window) = candidate {
        if window != own && covers_dock(window, &dock) {
            lowest = Some(window);
        }
        candidate = unsafe { GetWindow(window, GW_HWNDNEXT) }.ok();
    }
    lowest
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
    let mut frame = RECT::default();
    unsafe { GetWindowRect(window, &mut frame) }.is_ok()
        && frame.left < dock.right
        && frame.right > dock.left
        && frame.top < dock.bottom
        && frame.bottom > dock.top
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
    let mut process_id = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut process_id)) };
    process_id == std::process::id()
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
