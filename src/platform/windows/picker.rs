use std::cell::Cell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::io;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

use ::windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use ::windows::Win32::System::Threading::GetCurrentThreadId;
use ::windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use ::windows::Win32::UI::WindowsAndMessaging::{
    CBT_CREATEWNDW, CallNextHookEx, GWL_EXSTYLE, GetWindowLongPtrW, GetWindowRect, HCBT_CREATEWND,
    HHOOK, PostMessageW, SET_WINDOW_POS_FLAGS, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SWP_NOZORDER, SWP_SHOWWINDOW, SetWindowLongPtrW, SetWindowPos, SetWindowsHookExW,
    UnhookWindowsHookEx, WH_CBT, WINDOWPOS, WM_APP, WM_NCDESTROY, WM_WINDOWPOSCHANGING, WS_CHILD,
    WS_EX_APPWINDOW, WS_EX_TOOLWINDOW, WS_POPUP,
};
use ::windows::core::w;
use tracing::warn;

use super::Rect;
use super::com::Apartment;
use super::raw_window::{RawWindow, WindowClass};
use super::shell::{self, PickKind};

pub(super) const PICK_FINISHED: u32 = WM_APP + 2;
const CENTER_SUBCLASS_ID: usize = 2;

type Results = Arc<Mutex<HashMap<u32, io::Result<Option<String>>>>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickOwner {
    Window(isize),
    CenteredIn(Rect),
}

pub struct Picker {
    notify: isize,
    results: Results,
    last_request: Cell<u32>,
}

impl Picker {
    pub fn new(notify: isize) -> Self {
        Self {
            notify,
            results: Arc::new(Mutex::new(HashMap::new())),
            last_request: Cell::new(0),
        }
    }

    pub fn open(
        &self,
        owner: Option<PickOwner>,
        title: &str,
        kind: PickKind<'static>,
    ) -> io::Result<u32> {
        let request = self.last_request.get().wrapping_add(1);
        self.last_request.set(request);
        let results = Arc::clone(&self.results);
        let notify = self.notify;
        let title = title.to_owned();
        thread::Builder::new()
            .name("rustdock-picker".to_owned())
            .spawn(move || {
                let _apartment = match Apartment::initialize_single_threaded() {
                    Ok(apartment) => Some(apartment),
                    Err(error) => {
                        warn!(%error, "picker thread runs without COM");
                        None
                    }
                };
                let result = match owner {
                    Some(PickOwner::Window(handle)) => shell::pick(Some(handle), &title, kind),
                    Some(PickOwner::CenteredIn(area)) => pick_centered(area, &title, kind),
                    None => shell::pick(None, &title, kind),
                };
                results
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .insert(request, result);
                let posted = unsafe {
                    PostMessageW(
                        Some(HWND(notify as *mut c_void)),
                        PICK_FINISHED,
                        WPARAM(request as usize),
                        LPARAM(0),
                    )
                };
                if let Err(error) = posted {
                    warn!(%error, "picker result could not be delivered");
                }
            })?;
        Ok(request)
    }

    pub fn take(&self, request: u32) -> Option<io::Result<Option<String>>> {
        self.results
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&request)
    }
}

fn pick_centered(area: Rect, title: &str, kind: PickKind<'_>) -> io::Result<Option<String>> {
    run_centered(area, |owner| {
        shell::pick(owner.map(|owner| owner.0 as isize), title, kind)
    })
}

// Runs `work` with an invisible owner window on the given monitor area. Any dialog the work
// creates for that owner is centered in the area and has a taskbar button, so it shows up where
// the dock is rather than on the primary monitor.
pub(super) fn run_centered<T>(area: Rect, work: impl FnOnce(Option<HWND>) -> T) -> T {
    let anchor = match anchor_at(area) {
        Ok(anchor) => anchor,
        Err(error) => {
            warn!(%error, "dialogs open without an anchor window");
            return work(None);
        }
    };
    let _placement = DialogPlacement::install(anchor.hwnd(), area);
    work(Some(anchor.hwnd()))
}

fn anchor_at(area: Rect) -> ::windows::core::Result<RawWindow> {
    let class = WindowClass {
        name: w!("RustDock.PickerAnchor"),
        ex_style: WS_EX_TOOLWINDOW,
        style: WS_POPUP,
    };
    let anchor = RawWindow::create(&class, Box::new(|_| None))?;
    unsafe {
        SetWindowPos(
            anchor.hwnd(),
            None,
            area.left,
            area.top,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        )?
    };
    Ok(anchor)
}

#[derive(Clone, Copy)]
struct Pending {
    anchor: HWND,
    area: Rect,
}

thread_local! {
    static PENDING: Cell<Option<Pending>> = const { Cell::new(None) };
}

struct DialogPlacement {
    hook: Option<HHOOK>,
}

impl DialogPlacement {
    fn install(anchor: HWND, area: Rect) -> Self {
        PENDING.set(Some(Pending { anchor, area }));
        let hook =
            unsafe { SetWindowsHookExW(WH_CBT, Some(adopt_dialog), None, GetCurrentThreadId()) };
        if let Err(error) = &hook {
            warn!(%error, "file picker keeps its default placement");
        }
        Self { hook: hook.ok() }
    }
}

impl Drop for DialogPlacement {
    fn drop(&mut self) {
        if let Some(hook) = self.hook {
            let _ = unsafe { UnhookWindowsHookEx(hook) };
        }
        PENDING.set(None);
    }
}

// An owned dialog gets no taskbar button, so WS_EX_APPWINDOW is added before it is ever shown.
unsafe extern "system" fn adopt_dialog(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code as u32 == HCBT_CREATEWND
        && let Some(pending) = PENDING.get()
    {
        let window = HWND(wparam.0 as *mut c_void);
        let create = unsafe { &*(*(lparam.0 as *const CBT_CREATEWNDW)).lpcs };
        if create.hwndParent == pending.anchor && create.style & WS_CHILD.0 as i32 == 0 {
            unsafe {
                let style = GetWindowLongPtrW(window, GWL_EXSTYLE);
                SetWindowLongPtrW(window, GWL_EXSTYLE, style | WS_EX_APPWINDOW.0 as isize);
                let _ = SetWindowSubclass(window, Some(center_on_show), CENTER_SUBCLASS_ID, 0);
            }
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

// The dialog applies its saved size while still hidden, so the change that first shows it carries
// the final size and is the one moved to the center of the area.
unsafe extern "system" fn center_on_show(
    window: HWND,
    id: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _subclass_id: usize,
    _data: usize,
) -> LRESULT {
    match id {
        WM_WINDOWPOSCHANGING => {
            let change = unsafe { &mut *(lparam.0 as *mut WINDOWPOS) };
            if change.flags.0 & SWP_SHOWWINDOW.0 != 0 {
                if let Some(pending) = PENDING.get() {
                    center(window, pending.area, change);
                }
                let _ = unsafe {
                    RemoveWindowSubclass(window, Some(center_on_show), CENTER_SUBCLASS_ID)
                };
            }
        }
        WM_NCDESTROY => {
            let _ =
                unsafe { RemoveWindowSubclass(window, Some(center_on_show), CENTER_SUBCLASS_ID) };
        }
        _ => {}
    }
    unsafe { DefSubclassProc(window, id, wparam, lparam) }
}

fn center(window: HWND, area: Rect, change: &mut WINDOWPOS) {
    let size = if change.flags.0 & SWP_NOSIZE.0 == 0 {
        (change.cx, change.cy)
    } else {
        let mut frame = RECT::default();
        if unsafe { GetWindowRect(window, &mut frame) }.is_err() {
            return;
        }
        let frame = Rect::from(frame);
        (frame.width(), frame.height())
    };
    change.x = area.left + (area.width() - size.0).max(0) / 2;
    change.y = area.top + (area.height() - size.1).max(0) / 2;
    change.flags = SET_WINDOW_POS_FLAGS(change.flags.0 & !SWP_NOMOVE.0);
}
