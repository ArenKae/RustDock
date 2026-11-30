use std::path::PathBuf;
use std::time::{Duration, Instant};

use tracing::{debug, error, info, warn};

use super::App;
use crate::app::events::{LogicalPoint, LogicalRect, PopupEvent};
use crate::app::geometry::{self, POPUP_GAP, STACK_ICON, Size};
use crate::app::menu::{MenuAction, MenuSession};
use crate::app::popup::{Popup, PopupPlacement};
use crate::app::settings::SettingsTab;
use crate::app::stack::{StackSession, StackSpec};
use crate::app::visibility::VisibilityEvent;
use crate::model::dock_item::{DockItem, FolderOpenMode, ItemId, ItemTarget};
use crate::platform::windows::shell::{self, expand_environment};
use crate::platform::windows::window;
use crate::services::folder::{self, FolderError};
use crate::services::launcher;

const STACK_BUDGET: Duration = Duration::from_millis(2500);

impl App {
    pub(super) fn activate(&mut self, id: ItemId, anchor: LogicalRect) {
        let toggled = matches!(&self.popup, Some(Popup::Stack(stack)) if stack.item_id() == id);
        self.close_popup(if toggled { "toggled" } else { "item clicked" }, toggled);
        if toggled {
            return;
        }
        let Some(item) = self.config.item(id).cloned() else {
            warn!(?id, "activated item no longer exists");
            return;
        };
        if item.is_separator() {
            return;
        }
        if !item.has_target() {
            info!(?id, "item has no target yet, opening its settings");
            self.open_settings(SettingsTab::Items, Some(id));
            return;
        }
        match &item.target {
            ItemTarget::Folder {
                open_as: FolderOpenMode::Stack,
                ..
            } => self.open_stack(&item, &expand_environment(item.target.location()), anchor),
            _ => launcher::launch(&item, self.explorer_area()),
        }
    }

    pub(super) fn explorer_area(&self) -> Option<crate::platform::windows::Rect> {
        self.placement
            .as_ref()
            .map(|placement| super::to_platform(placement.work_area))
    }

    pub(super) fn open_menu(&mut self, actions: Vec<MenuAction>, at: LogicalPoint) {
        self.close_popup("menu requested", false);
        let anchor = LogicalRect {
            x: at.x,
            y: at.y,
            width: 1.0,
            height: 1.0,
        };
        let Some(placement) = self.popup_placement(anchor, geometry::menu_size(actions.len()))
        else {
            return;
        };
        let entries = actions.len();
        match MenuSession::open(placement, actions, &self.roles, &self.events) {
            Ok(menu) => {
                info!(entries, bounds = %placement.bounds, "menu opened");
                self.popup = Some(Popup::Menu(menu));
                self.drive(VisibilityEvent::PopupOpened);
            }
            Err(error) => error!(%error, "menu window could not be created"),
        }
    }

    fn open_stack(&mut self, item: &DockItem, folder_path: &str, anchor: LogicalRect) {
        let opened_at = Instant::now();
        let folder = PathBuf::from(folder_path);
        let show_hidden = self.config.stack.show_hidden;
        let gathered = self
            .reachability
            .bounded(folder_path, STACK_BUDGET, move || {
                folder::gather(&folder, show_hidden)
            });
        let content = match gathered {
            Some(Ok(entries)) => Ok(folder::arrange(
                entries,
                &self.config.stack,
                &shell::compare_logical,
                &|path| shell::display_name(&path.to_string_lossy()),
            )),
            Some(Err(error)) => Err(error),
            None => Err(FolderError::Unreachable),
        };
        let listed_ms = opened_at.elapsed().as_millis() as u64;
        let tiles = content.as_ref().map_or(0, |listing| {
            listing.entries.len() + usize::from(listing.overflow() > 0)
        });
        let grid = geometry::stack_grid(tiles, self.config.stack.name_lines);
        let Some(mut placement) = self.popup_placement(anchor, grid.logical_size()) else {
            return;
        };
        placement.opened_at = opened_at;
        match &content {
            Ok(listing) => info!(
                folder = %folder_path,
                entries = listing.entries.len(),
                total = listing.total,
                columns = grid.columns,
                rows = grid.rows,
                name_lines = grid.name_lines,
                listed_ms,
                bounds = %placement.bounds,
                "stack opened"
            ),
            Err(error) => {
                warn!(folder = %folder_path, %error, bounds = %placement.bounds, "stack opened with an error")
            }
        }
        let spec = StackSpec {
            placement,
            item_id: item.id,
            heading: item.label.clone(),
            folder: folder_path.to_owned(),
            content,
            grid,
            icon_px: geometry::to_physical(placement.dpi, STACK_ICON as f32) as u32,
        };
        match StackSession::open(spec, &self.roles, &self.events) {
            Ok(stack) => {
                self.popup = Some(Popup::Stack(stack));
                self.drive(VisibilityEvent::PopupOpened);
            }
            Err(error) => {
                error!(%error, folder = %folder_path, "stack window could not be created")
            }
        }
    }

    fn popup_placement(&mut self, anchor: LogicalRect, logical: Size) -> Option<PopupPlacement> {
        let Some((bounds, dpi)) = self.anchored_bounds(anchor, logical, POPUP_GAP as f32) else {
            warn!("popup requested before the dock was placed");
            return None;
        };
        self.popup_generation = self.popup_generation.wrapping_add(1);
        Some(PopupPlacement {
            generation: self.popup_generation,
            bounds,
            dpi,
            previous_foreground: window::foreground_window_id(),
            opened_at: Instant::now(),
        })
    }

    pub(super) fn close_popup(&mut self, reason: &'static str, restore_foreground: bool) {
        let Some(popup) = self.popup.take() else {
            return;
        };
        if restore_foreground && !window::restore_foreground(popup.previous_foreground()) {
            debug!("previous foreground window not restored");
        }
        popup.close(reason);
        let pointer_inside = self.pointer_inside();
        self.drive(VisibilityEvent::PopupClosed { pointer_inside });
    }

    pub(super) fn dismiss_unfocused_popup(&mut self) {
        let foreground = window::foreground_window_id();
        if self
            .popup
            .as_ref()
            .is_some_and(|popup| popup.frame().focus().closes_on_foreground(foreground))
        {
            self.close_popup("foreground changed", false);
        }
    }

    pub(super) fn popup_event(&mut self, generation: u32, event: PopupEvent) {
        let area = self.explorer_area();
        let Some(popup) = self
            .popup
            .as_mut()
            .filter(|popup| popup.generation() == generation)
        else {
            debug!(generation, ?event, "stale popup event ignored");
            return;
        };
        match event {
            PopupEvent::Ready { handle } => popup.ready(handle),
            PopupEvent::Dismissed => self.close_popup("dismissed", true),
            PopupEvent::Activated => popup.frame_mut().observe_foreground(),
            PopupEvent::Deactivated => {
                let foreground = window::foreground_window_id();
                if popup.frame().focus().closes_on_deactivation(foreground) {
                    self.close_popup("deactivated", false);
                } else {
                    debug!(
                        foreground = format_args!("{foreground:#x}"),
                        "popup kept open: it never had the foreground"
                    );
                }
            }
            PopupEvent::LoadIcons => {
                if let Popup::Stack(stack) = popup {
                    stack.load_icons();
                }
            }
            PopupEvent::OpenInExplorer => {
                if let Popup::Stack(stack) = popup {
                    launcher::open_path(stack.folder(), area);
                    self.close_popup("opened in explorer", false);
                }
            }
            PopupEvent::EntryActivated { index } => match popup {
                Popup::Stack(stack) => {
                    if let Some(path) = stack.entry_path(index) {
                        launcher::open_path(&path, area);
                    }
                    self.close_popup("entry opened", false);
                }
                Popup::Menu(menu) => {
                    let action = menu.action(index);
                    self.close_popup("entry chosen", false);
                    if let Some(action) = action {
                        self.menu_action(action);
                    }
                }
            },
        }
    }
}
