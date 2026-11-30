use std::cell::Cell;
use std::io;
use std::sync::mpsc;
use std::thread;

use ::windows::Win32::Foundation::{HWND, RECT};
use ::windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use ::windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, EVENT_OBJECT_CREATE, EVENT_OBJECT_LOCATIONCHANGE, GA_ROOT, GetAncestor,
    GetClassNameW, GetMessageW, GetWindowRect, IsWindowVisible, IsZoomed, MSG, OBJID_WINDOW,
    PostQuitMessage, SWP_NOACTIVATE, SWP_NOZORDER, SetTimer, SetWindowPos, WINEVENT_OUTOFCONTEXT,
    WM_TIMER,
};

use super::Rect;

const WATCH_MS: u32 = 4000;
const WIDTH_PERCENT: i32 = 70;
const HEIGHT_PERCENT: i32 = 75;
const MIN_SIZE: (i32, i32) = (640, 420);

thread_local! {
    static AREA: Cell<Option<Rect>> = const { Cell::new(None) };
}

// Explorer restores the size and position it saved for the last window, in the pixels of whatever
// monitor that window was on. The hook is installed before the launch and the first visible
// Explorer window afterwards is moved; Explorer positions its window after creating it, so hidden
// windows are skipped. The watch ends after that window or after WATCH_MS.
pub(super) fn arrange_next(area: Rect) -> io::Result<()> {
    let (ready, installed) = mpsc::channel();
    thread::Builder::new()
        .name("rustdock-explorer".to_owned())
        .spawn(move || watch(area, &ready))?;
    installed.recv().map_err(io::Error::other)?
}

fn watch(area: Rect, ready: &mpsc::Sender<io::Result<()>>) {
    AREA.set(Some(area));
    let hook = unsafe {
        SetWinEventHook(
            EVENT_OBJECT_CREATE,
            EVENT_OBJECT_LOCATIONCHANGE,
            None,
            Some(on_show),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        )
    };
    if hook.0.is_null() {
        let _ = ready.send(Err(io::Error::other("the window event hook was refused")));
        return;
    }
    let _ = ready.send(Ok(()));
    unsafe { SetTimer(None, 0, WATCH_MS, None) };
    let mut message = MSG::default();
    while unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {
        if message.message == WM_TIMER {
            break;
        }
        unsafe { DispatchMessageW(&message) };
    }
    let _ = unsafe { UnhookWinEvent(hook) };
}

unsafe extern "system" fn on_show(
    _hook: HWINEVENTHOOK,
    _event: u32,
    window: HWND,
    object: i32,
    _child: i32,
    _thread: u32,
    _time: u32,
) {
    if object != OBJID_WINDOW.0 || !is_explorer_window(window) {
        return;
    }
    if !unsafe { IsWindowVisible(window) }.as_bool() {
        return;
    }
    if let Some(area) = AREA.take() {
        if !unsafe { IsZoomed(window) }.as_bool() {
            place(window, area);
        }
        unsafe { PostQuitMessage(0) };
    }
}

fn is_explorer_window(window: HWND) -> bool {
    if unsafe { GetAncestor(window, GA_ROOT) } != window {
        return false;
    }
    let mut buffer = [0u16; 32];
    let length = unsafe { GetClassNameW(window, &mut buffer) }.max(0) as usize;
    String::from_utf16_lossy(&buffer[..length]) == "CabinetWClass"
}

// Moving a window to a monitor with another scale makes Windows resize it as it crosses, so the
// target is applied a second time if the first call did not land exactly.
fn place(window: HWND, area: Rect) {
    let width = (area.width() * WIDTH_PERCENT / 100)
        .max(MIN_SIZE.0)
        .min(area.width());
    let height = (area.height() * HEIGHT_PERCENT / 100)
        .max(MIN_SIZE.1)
        .min(area.height());
    let x = area.left + (area.width() - width) / 2;
    let y = area.top + (area.height() - height) / 2;
    for _ in 0..2 {
        let _ = unsafe {
            SetWindowPos(
                window,
                None,
                x,
                y,
                width,
                height,
                SWP_NOZORDER | SWP_NOACTIVATE,
            )
        };
        let mut frame = RECT::default();
        if unsafe { GetWindowRect(window, &mut frame) }.is_ok()
            && Rect::from(frame) == Rect::new(x, y, x + width, y + height)
        {
            break;
        }
    }
}
