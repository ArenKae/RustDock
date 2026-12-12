pub mod com;
pub mod console;
pub mod dpi;
pub mod event_sink;
mod explorer_window;
pub mod icons;
pub mod monitor;
pub mod picker;
mod raw_window;
pub mod scheduler;
pub mod shell;
pub mod single_instance;
pub mod tray;
pub mod trigger;
pub mod window;

use std::fmt;
use std::rc::Rc;

use ::windows::Win32::Foundation::RECT;

use self::tray::TrayCommand;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlatformEvent {
    TriggerEntered,
    TriggerLeft,
    DisplayChanged,
    WorkAreaChanged,
    RecycleBinChanged,
    PickFinished { request: u32 },
    FullscreenChanged,
    ForegroundChanged,
    ProbesFinished,
    ShellRestarted,
    SessionEnding,
    TrayCommand(TrayCommand),
}

pub type EventCallback = Rc<dyn Fn(PlatformEvent)>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    pub fn width(&self) -> i32 {
        self.right - self.left
    }

    pub fn height(&self) -> i32 {
        self.bottom - self.top
    }

    pub fn contains(&self, point: Point) -> bool {
        point.x >= self.left && point.x < self.right && point.y >= self.top && point.y < self.bottom
    }
}

impl From<RECT> for Rect {
    fn from(rect: RECT) -> Self {
        Self::new(rect.left, rect.top, rect.right, rect.bottom)
    }
}

impl fmt::Display for Rect {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}x{}@{},{}",
            self.width(),
            self.height(),
            self.left,
            self.top
        )
    }
}
