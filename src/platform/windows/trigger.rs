use std::cell::Cell;
use std::ffi::c_void;
use std::io;
use std::rc::Rc;
use std::sync::mpsc;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use ::windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use ::windows::Win32::System::Threading::Sleep;
use ::windows::Win32::UI::Input::{
    GetRawInputBuffer, RAWINPUTDEVICE, RAWINPUTHEADER, RIDEV_INPUTSINK, RIDEV_REMOVE,
    RegisterRawInputDevices,
};
use ::windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetCursorPos, GetMessageW, MSG, PM_REMOVE, PeekMessageW, PostMessageW,
    PostQuitMessage, WM_APP, WM_CLOSE, WM_INPUT, WS_EX_TOOLWINDOW, WS_POPUP,
};
use ::windows::core::{Result, w};
use tracing::{debug, warn};

use super::raw_window::{Message, RawWindow, WindowClass};
use super::{EventCallback, PlatformEvent, Point, Rect};

const INPUT_BATCH: Duration = Duration::from_millis(15);
const REGION_CHANGED: u32 = WM_APP + 10;
const POINTER_CROSSED: u32 = WM_APP + 11;
const GENERIC_DESKTOP_PAGE: u16 = 0x01;
const MOUSE_USAGE: u16 = 0x02;

type Region = Arc<Mutex<Option<Rect>>>;

pub struct Trigger {
    region: Region,
    watcher: isize,
    thread: Option<JoinHandle<()>>,
    _receiver: RawWindow,
}

impl Trigger {
    pub fn new(on_event: EventCallback) -> io::Result<Self> {
        let class = WindowClass {
            name: w!("RustDock.TriggerEvents"),
            ex_style: WS_EX_TOOLWINDOW,
            style: WS_POPUP,
        };
        let receiver = RawWindow::create(
            &class,
            Box::new(move |message: &Message| {
                (message.id == POINTER_CROSSED).then(|| {
                    on_event(if message.wparam.0 != 0 {
                        PlatformEvent::TriggerEntered
                    } else {
                        PlatformEvent::TriggerLeft
                    });
                    LRESULT(0)
                })
            }),
        )
        .map_err(io::Error::other)?;
        let notify = receiver.hwnd().0 as isize;
        let region: Region = Arc::new(Mutex::new(None));
        let (ready, started) = mpsc::channel();
        let shared = Arc::clone(&region);
        let thread = thread::Builder::new()
            .name("rustdock-trigger".to_owned())
            .spawn(move || watch(&shared, notify, &ready))?;
        let watcher = started
            .recv()
            .map_err(io::Error::other)?
            .map_err(io::Error::other)?;
        Ok(Self {
            region,
            watcher,
            thread: Some(thread),
            _receiver: receiver,
        })
    }

    pub fn show_at(&self, area: Rect) -> Result<()> {
        self.set_region(Some(area))
    }

    pub fn hide(&self) -> Result<()> {
        self.set_region(None)
    }

    fn set_region(&self, region: Option<Rect>) -> Result<()> {
        *self.region.lock().unwrap_or_else(PoisonError::into_inner) = region;
        unsafe {
            PostMessageW(
                Some(hwnd(self.watcher)),
                REGION_CHANGED,
                WPARAM(0),
                LPARAM(0),
            )
        }
    }
}

impl Drop for Trigger {
    fn drop(&mut self) {
        let closed =
            unsafe { PostMessageW(Some(hwnd(self.watcher)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        if let (Ok(()), Some(thread)) = (closed, self.thread.take())
            && thread.join().is_err()
        {
            warn!("trigger thread panicked");
        }
    }
}

fn hwnd(handle: isize) -> HWND {
    HWND(handle as *mut c_void)
}

fn watch(region: &Region, notify: isize, ready: &mpsc::Sender<Result<isize>>) {
    let inside = Rc::new(Cell::new(false));
    let listening = Cell::new(false);
    let shared = Arc::clone(region);
    let handler_inside = Rc::clone(&inside);
    let class = WindowClass {
        name: w!("RustDock.TriggerWatcher"),
        ex_style: WS_EX_TOOLWINDOW,
        style: WS_POPUP,
    };
    let handler = Box::new(move |message: &Message| match message.id {
        WM_INPUT => {
            report_crossing(&shared, &handler_inside, notify);
            None
        }
        REGION_CHANGED => {
            let armed = shared
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .is_some();
            if armed != listening.get() {
                match listen(armed.then_some(message.hwnd)) {
                    Ok(()) => {
                        listening.set(armed);
                        debug!(armed, "trigger input listening changed");
                    }
                    Err(error) => warn!(armed, %error, "trigger input registration failed"),
                }
            }
            report_crossing(&shared, &handler_inside, notify);
            Some(LRESULT(0))
        }
        WM_CLOSE => {
            if listening.get()
                && let Err(error) = listen(None)
            {
                warn!(%error, "trigger input could not be unregistered");
            }
            unsafe { PostQuitMessage(0) };
            Some(LRESULT(0))
        }
        _ => None,
    });
    let window = match RawWindow::create(&class, handler) {
        Ok(window) => window,
        Err(error) => {
            let _ = ready.send(Err(error));
            return;
        }
    };
    if ready.send(Ok(window.hwnd().0 as isize)).is_err() {
        return;
    }
    let mut message = MSG::default();
    while unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {
        let input = message.message == WM_INPUT;
        unsafe { DispatchMessageW(&message) };
        if input {
            // A mouse reports up to 1000 times per second. Waking once per batch, then reading
            // every queued report in one call, keeps a moving pointer cheap; the position is
            // checked again after the batch.
            unsafe { Sleep(INPUT_BATCH.as_millis() as u32) };
            drain_raw_input();
            while unsafe { PeekMessageW(&mut message, None, WM_INPUT, WM_INPUT, PM_REMOVE) }
                .as_bool()
            {
                unsafe { DispatchMessageW(&message) };
            }
            report_crossing(region, &inside, notify);
        }
    }
}

fn drain_raw_input() {
    let mut buffer = [0u64; 1024];
    loop {
        let mut size = size_of_val(&buffer) as u32;
        let count = unsafe {
            GetRawInputBuffer(
                Some(buffer.as_mut_ptr().cast()),
                &mut size,
                size_of::<RAWINPUTHEADER>() as u32,
            )
        };
        if count == 0 || count == u32::MAX {
            break;
        }
    }
}

fn report_crossing(region: &Region, inside: &Cell<bool>, notify: isize) {
    let area = *region.lock().unwrap_or_else(PoisonError::into_inner);
    let now = area.is_some_and(|area| cursor().is_some_and(|point| area.contains(point)));
    if now != inside.replace(now) {
        let posted = unsafe {
            PostMessageW(
                Some(hwnd(notify)),
                POINTER_CROSSED,
                WPARAM(usize::from(now)),
                LPARAM(0),
            )
        };
        if let Err(error) = posted {
            warn!(%error, "trigger crossing could not be reported");
        }
    }
}

fn cursor() -> Option<Point> {
    let mut point = POINT::default();
    unsafe { GetCursorPos(&mut point) }.ok()?;
    Some(Point {
        x: point.x,
        y: point.y,
    })
}

fn listen(target: Option<HWND>) -> Result<()> {
    let device = RAWINPUTDEVICE {
        usUsagePage: GENERIC_DESKTOP_PAGE,
        usUsage: MOUSE_USAGE,
        dwFlags: if target.is_some() {
            RIDEV_INPUTSINK
        } else {
            RIDEV_REMOVE
        },
        hwndTarget: target.unwrap_or_default(),
    };
    unsafe { RegisterRawInputDevices(&[device], size_of::<RAWINPUTDEVICE>() as u32) }
}
