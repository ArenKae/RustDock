use std::error::Error;

use slint::ComponentHandle;
use tracing::{info, warn};

use super::backend::{WindowRole, WindowRoles};
use super::dispatcher::Dispatcher;
use super::events::AppEvent;
use super::geometry::{Rect, Size};
use super::popup::{apply_bounds, watch_handle};
use crate::LabelWindow;
use crate::platform::windows::window::DockSurface;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetState {
    Ready,
    Missing,
    Unset,
}

impl TargetState {
    pub fn warns(self) -> bool {
        self != TargetState::Ready
    }
}

pub fn label_text(label: &str, target: TargetState) -> Option<String> {
    let label = label.trim();
    if label.is_empty() {
        return None;
    }
    Some(match target {
        TargetState::Ready => label.to_owned(),
        TargetState::Missing => format!("{label} (target not found)"),
        TargetState::Unset => format!("{label} (no target yet)"),
    })
}

pub struct HoverLabel {
    window: LabelWindow,
    measurer: LabelWindow,
    surface: Option<DockSurface>,
    shown: bool,
}

impl HoverLabel {
    pub fn create(roles: &WindowRoles) -> Result<Self, Box<dyn Error>> {
        let measurer = LabelWindow::new()?;
        roles.expect_next(WindowRole::Label);
        Ok(Self {
            window: LabelWindow::new()?,
            measurer,
            surface: None,
            shown: false,
        })
    }

    pub fn measure(&self, text: &str, warning: bool) -> Size {
        self.window.set_text(text.into());
        self.window.set_warning(warning);
        self.measurer.set_text(text.into());
        Size {
            width: self.measurer.get_content_width().ceil() as i32,
            height: self.measurer.get_content_height().ceil() as i32,
        }
    }

    pub fn show_at(
        &mut self,
        bounds: Rect,
        dpi: u32,
        events: &Dispatcher<AppEvent>,
    ) -> Result<(), Box<dyn Error>> {
        apply_bounds(self.window.window(), bounds, dpi);
        if !self.shown {
            self.window.show()?;
            self.shown = true;
            if self.surface.is_none() {
                let events = events.clone();
                watch_handle(&self.window, move |handle| {
                    events.post(AppEvent::LabelReady { handle })
                })?;
            }
        }
        if let Some(surface) = &self.surface {
            surface.raise()?;
        }
        Ok(())
    }

    pub fn hide(&mut self) {
        if self.shown {
            match self.window.hide() {
                Ok(()) => self.shown = false,
                Err(error) => warn!(%error, "label could not be hidden"),
            }
        }
    }

    pub fn attach(&mut self, handle: isize) {
        match DockSurface::attach(handle) {
            Ok(surface) => {
                info!(hwnd = format_args!("{handle:#x}"), "label surface attached");
                self.surface = Some(surface);
            }
            Err(error) => warn!(%error, "label surface attach failed"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_are_trimmed_and_blank_ones_are_not_shown() {
        assert_eq!(
            label_text("  Notepad ", TargetState::Ready),
            Some("Notepad".to_owned())
        );
        assert_eq!(label_text("   ", TargetState::Ready), None);
        assert_eq!(label_text("", TargetState::Missing), None);
        assert_eq!(label_text("", TargetState::Unset), None);
    }

    #[test]
    fn missing_targets_say_so() {
        assert_eq!(
            label_text("Old Tool", TargetState::Missing),
            Some("Old Tool (target not found)".to_owned())
        );
    }

    #[test]
    fn items_without_a_target_yet_say_so() {
        assert_eq!(
            label_text("New program", TargetState::Unset),
            Some("New program (no target yet)".to_owned())
        );
        assert!(TargetState::Unset.warns() && TargetState::Missing.warns());
        assert!(!TargetState::Ready.warns());
    }
}
