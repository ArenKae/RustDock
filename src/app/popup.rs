use std::error::Error;
use std::rc::Rc;
use std::time::Instant;

use slint::winit_030::winit::event::WindowEvent;
use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::winit_030::{EventResult, WinitWindowAccessor};
use slint::{CloseRequestResponse, ComponentHandle, LogicalSize, PhysicalPosition};
use tracing::{info, warn};

use super::controller::to_geometry;
use super::dispatcher::Dispatcher;
use super::events::{AppEvent, PopupEvent};
use super::geometry::{BASELINE_DPI, Rect};
use super::menu::MenuSession;
use super::stack::StackSession;
use crate::platform::windows::window;

pub type Post = Rc<dyn Fn(PopupEvent)>;

#[derive(Clone, Copy, Debug)]
pub struct PopupPlacement {
    pub generation: u32,
    pub bounds: Rect,
    pub dpi: u32,
    pub previous_foreground: isize,
    pub opened_at: Instant,
}

// Windows refuses the foreground to a popup opened while the Start menu has it, and flashes the
// popup instead: its WM_NCACTIVATE toggles reach winit as Focused(true) and Focused(false), about
// half a second apart. Only a popup that really had the foreground is dismissed by losing focus;
// the others close when the foreground moves away from the window that had it when they opened.
// Windows may activate a popup while it is shown, before its handle is known, so nothing closes it
// until the handle is attached.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PopupFocus {
    previous: isize,
    handle: Option<isize>,
    held: bool,
}

impl PopupFocus {
    pub fn new(previous: isize) -> Self {
        Self {
            previous,
            handle: None,
            held: false,
        }
    }

    pub fn attach(&mut self, handle: isize) {
        self.handle = Some(handle);
    }

    pub fn observe(&mut self, foreground: isize) {
        if self.handle == Some(foreground) {
            self.held = true;
        }
    }

    pub fn held(&self) -> bool {
        self.held
    }

    pub fn closes_on_deactivation(&self, foreground: isize) -> bool {
        self.held || self.closes_on_foreground(foreground)
    }

    pub fn closes_on_foreground(&self, foreground: isize) -> bool {
        self.handle.is_some_and(|handle| {
            !self.held && foreground != 0 && foreground != self.previous && foreground != handle
        })
    }
}

pub struct PopupFrame {
    placement: PopupPlacement,
    post: Post,
    focus: PopupFocus,
}

impl PopupFrame {
    pub fn new(placement: PopupPlacement, events: &Dispatcher<AppEvent>) -> Self {
        let generation = placement.generation;
        let events = events.clone();
        Self {
            placement,
            post: Rc::new(move |event| events.post(AppEvent::Popup { generation, event })),
            focus: PopupFocus::new(placement.previous_foreground),
        }
    }

    pub fn focus(&self) -> &PopupFocus {
        &self.focus
    }

    pub fn observe_foreground(&mut self) {
        self.focus.observe(window::foreground_window_id());
    }

    pub fn placement(&self) -> &PopupPlacement {
        &self.placement
    }

    pub fn post(&self) -> &Post {
        &self.post
    }

    pub fn elapsed_ms(&self) -> u64 {
        self.placement.opened_at.elapsed().as_millis() as u64
    }

    pub fn show<C: ComponentHandle + 'static>(&self, component: &C) -> Result<(), Box<dyn Error>> {
        forward_window_events(component.window(), &self.post);
        apply_bounds(
            component.window(),
            self.placement.bounds,
            self.placement.dpi,
        );
        component.show()?;
        let post = Rc::clone(&self.post);
        watch_handle(component, move |handle| post(PopupEvent::Ready { handle }))?;
        Ok(())
    }

    pub fn ready(&mut self, window: &slint::Window, handle: isize, what: &'static str) {
        if let Err(error) = window::mark_tool_window(handle) {
            warn!(%error, popup = what, "tool window style not applied");
        }
        self.focus.attach(handle);
        let activated = window::activate(handle);
        self.observe_foreground();
        let expected = self.placement.bounds;
        match window::window_bounds(handle).map(to_geometry) {
            Ok(actual) if actual != expected => {
                warn!(popup = what, expected = %expected, actual = %actual, "popup bounds mismatch, re-applying");
                apply_bounds(window, expected, self.placement.dpi);
            }
            Ok(_) => {}
            Err(error) => warn!(%error, popup = what, "popup bounds unavailable"),
        }
        info!(
            elapsed_ms = self.elapsed_ms(),
            activated,
            foreground = self.focus.held(),
            bounds = %expected,
            "{what} shown"
        );
    }
}

pub enum Popup {
    Stack(StackSession),
    Menu(MenuSession),
}

impl Popup {
    pub fn frame(&self) -> &PopupFrame {
        match self {
            Popup::Stack(stack) => stack.frame(),
            Popup::Menu(menu) => menu.frame(),
        }
    }

    pub fn frame_mut(&mut self) -> &mut PopupFrame {
        match self {
            Popup::Stack(stack) => stack.frame_mut(),
            Popup::Menu(menu) => menu.frame_mut(),
        }
    }

    pub fn generation(&self) -> u32 {
        self.frame().placement().generation
    }

    pub fn previous_foreground(&self) -> isize {
        self.frame().placement().previous_foreground
    }

    pub fn ready(&mut self, handle: isize) {
        match self {
            Popup::Stack(stack) => stack.ready(handle),
            Popup::Menu(menu) => menu.ready(handle),
        }
    }

    pub fn close(self, reason: &'static str) {
        match self {
            Popup::Stack(stack) => stack.close(reason),
            Popup::Menu(menu) => menu.close(reason),
        }
    }
}

pub fn apply_bounds(window: &slint::Window, bounds: Rect, dpi: u32) {
    let scale = dpi as f32 / BASELINE_DPI as f32;
    window.set_position(PhysicalPosition::new(bounds.left, bounds.top));
    window.set_size(LogicalSize::new(
        bounds.width() as f32 / scale,
        bounds.height() as f32 / scale,
    ));
}

pub fn watch_handle<C: ComponentHandle + 'static>(
    component: &C,
    on_ready: impl FnOnce(isize) + 'static,
) -> Result<(), slint::EventLoopError> {
    let component = component.as_weak();
    slint::spawn_local(async move {
        let Some(component) = component.upgrade() else {
            return;
        };
        match component.window().winit_window().await {
            Ok(winit_window) => match winit_window.window_handle().map(|handle| handle.as_raw()) {
                Ok(RawWindowHandle::Win32(handle)) => on_ready(handle.hwnd.get()),
                Ok(_) => warn!("window is not a Win32 window"),
                Err(error) => warn!(%error, "window handle unavailable"),
            },
            Err(error) => warn!(%error, "window never appeared"),
        }
    })?;
    Ok(())
}

fn forward_window_events(window: &slint::Window, post: &Post) {
    let send = Rc::clone(post);
    window.on_close_requested(move || {
        send(PopupEvent::Dismissed);
        CloseRequestResponse::KeepWindowShown
    });
    let send = Rc::clone(post);
    window.on_winit_window_event(move |_, event| {
        match event {
            WindowEvent::Focused(true) => send(PopupEvent::Activated),
            WindowEvent::Focused(false) => send(PopupEvent::Deactivated),
            _ => {}
        }
        EventResult::Propagate
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const START_MENU: isize = 0x1022e;
    const POPUP: isize = 0x9034a;
    const FULLSCREEN_APP: isize = 0x7031c;

    fn opened_over(previous: isize) -> PopupFocus {
        let mut focus = PopupFocus::new(previous);
        focus.attach(POPUP);
        focus
    }

    #[test]
    fn a_popup_that_took_the_foreground_closes_when_it_loses_focus() {
        let mut focus = opened_over(FULLSCREEN_APP);
        focus.observe(POPUP);
        assert!(focus.held());
        assert!(focus.closes_on_deactivation(FULLSCREEN_APP));
        assert!(focus.closes_on_deactivation(POPUP));
        assert!(!focus.closes_on_foreground(START_MENU));
    }

    #[test]
    fn a_flashing_popup_refused_the_foreground_stays_open() {
        let mut focus = opened_over(START_MENU);
        for _ in 0..7 {
            focus.observe(START_MENU);
            assert!(!focus.closes_on_deactivation(START_MENU));
        }
        assert!(!focus.held());
        assert!(!focus.closes_on_foreground(START_MENU));
    }

    #[test]
    fn a_popup_refused_the_foreground_closes_when_the_foreground_moves_on() {
        let focus = opened_over(START_MENU);
        assert!(focus.closes_on_foreground(FULLSCREEN_APP));
        assert!(focus.closes_on_deactivation(FULLSCREEN_APP));
    }

    #[test]
    fn no_foreground_or_the_popup_itself_is_not_a_move_away() {
        let focus = opened_over(START_MENU);
        assert!(!focus.closes_on_foreground(0));
        assert!(!focus.closes_on_foreground(POPUP));
    }

    #[test]
    fn clicking_a_refused_popup_gives_it_the_foreground_and_normal_dismissal() {
        let mut focus = opened_over(START_MENU);
        focus.observe(POPUP);
        assert!(focus.held());
        assert!(!focus.closes_on_foreground(FULLSCREEN_APP));
        assert!(focus.closes_on_deactivation(START_MENU));
    }

    #[test]
    fn a_popup_activated_before_its_handle_arrives_stays_open() {
        let mut focus = PopupFocus::new(FULLSCREEN_APP);
        assert!(!focus.closes_on_foreground(POPUP));
        assert!(!focus.closes_on_deactivation(POPUP));
        assert!(!focus.closes_on_foreground(START_MENU));
        focus.attach(POPUP);
        focus.observe(POPUP);
        assert!(focus.held());
        assert!(!focus.closes_on_foreground(POPUP));
        assert!(focus.closes_on_deactivation(FULLSCREEN_APP));
    }

    #[test]
    fn the_foreground_seen_before_the_handle_arrives_never_counts_as_held() {
        let mut focus = PopupFocus::new(START_MENU);
        focus.observe(POPUP);
        assert!(!focus.held());
    }
}
