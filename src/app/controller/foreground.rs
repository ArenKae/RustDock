use std::time::Duration;

use slint::TimerMode;
use tracing::{info, warn};

use super::{App, to_platform};
use crate::app::events::AppEvent;
use crate::app::focus;
use crate::platform::windows::window;

const FOCUS_RETURN_DELAY: Duration = Duration::from_secs(3);

impl App {
    pub(super) fn sync_click_activation(&mut self, pointer_over_dock: bool) {
        if pointer_over_dock {
            self.observe_foreground();
        }
        let tiles: Vec<_> = match &self.placement {
            Some(placement) if pointer_over_dock => {
                focus::launch_tiles(&self.config.items, &self.config.dock, placement.dpi)
                    .into_iter()
                    .map(to_platform)
                    .collect()
            }
            _ => Vec::new(),
        };
        let enabled = !tiles.is_empty();
        if let Some(surface) = &self.surface
            && let Err(error) = surface.set_launch_tiles(tiles)
        {
            warn!(%error, enabled, "dock click activation not applied");
        }
    }

    pub(super) fn observe_foreground(&mut self) {
        let foreground = window::foreground_window_id();
        self.focus_return
            .observe(foreground, window::is_app_window(foreground));
    }

    pub(super) fn dock_focused(&mut self) {
        let Some(surface) = &self.surface else {
            return;
        };
        if window::foreground_window_id() != surface.handle() {
            return;
        }
        info!("dock took the foreground");
        let events = self.events.clone();
        self.focus_timer
            .start(TimerMode::SingleShot, FOCUS_RETURN_DELAY, move || {
                events.post(AppEvent::FocusReturnElapsed)
            });
    }

    pub(super) fn return_focus(&mut self) {
        let Some(surface) = &self.surface else {
            return;
        };
        let foreground = window::foreground_window_id();
        let dock = surface.handle();
        match self.focus_return.target(foreground, dock) {
            Some(target) if window::is_app_window(target) => {
                let returned = window::restore_foreground(target);
                info!(
                    returned,
                    to = %window::class_of(target),
                    "foreground returned from the dock"
                );
            }
            Some(_) | None if foreground == dock => {
                info!("foreground kept by the dock: no window to return it to")
            }
            _ => info!(
                foreground = %window::foreground_class(),
                "foreground moved on from the dock"
            ),
        }
    }
}
