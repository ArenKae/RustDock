use tracing::{debug, warn};

use super::App;
use crate::app::events::LogicalRect;
use crate::app::label::{HoverLabel, TargetState, label_text};
use crate::app::visibility::DockVisibilityState;
use crate::model::config::LabelMode;

const LABEL_GAP: f32 = 6.0;

impl App {
    pub(super) fn update_label(&mut self) {
        let Some((text, warning, anchor)) = self.label_request() else {
            if let Some(label) = &mut self.label {
                label.hide();
            }
            return;
        };
        if self.label.is_none() {
            match HoverLabel::create(&self.roles) {
                Ok(label) => self.label = Some(label),
                Err(error) => {
                    warn!(%error, "label window could not be created");
                    return;
                }
            }
        }
        let Some(size) = self
            .label
            .as_ref()
            .map(|label| label.measure(&text, warning))
        else {
            return;
        };
        let Some((bounds, dpi)) = self.anchored_bounds(anchor, size, LABEL_GAP) else {
            return;
        };
        if let Some(label) = &mut self.label {
            match label.show_at(bounds, dpi, &self.events) {
                Ok(()) => debug!(%text, bounds = %bounds, measured = ?size, "label shown"),
                Err(error) => warn!(%error, "label could not be shown"),
            }
        }
    }

    fn label_request(&self) -> Option<(String, bool, LogicalRect)> {
        let showing = matches!(
            self.visibility,
            DockVisibilityState::Raised | DockVisibilityState::LowerPending
        );
        if self.config.dock.labels != LabelMode::Hover
            || self.popup.is_some()
            || self.surface.is_none()
            || !showing
        {
            return None;
        }
        let (id, anchor) = self.hovered?;
        let item = self.config.item(id)?;
        let target = if !item.has_target() {
            TargetState::Unset
        } else if self.missing_targets.contains(&id) {
            TargetState::Missing
        } else {
            TargetState::Ready
        };
        let text = label_text(&item.label, target)?;
        Some((text, target.warns(), anchor))
    }
}
