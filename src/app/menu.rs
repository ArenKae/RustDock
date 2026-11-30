use std::error::Error;
use std::rc::Rc;

use slint::{ComponentHandle, ModelRc, VecModel};
use tracing::{info, warn};

use super::backend::{WindowRole, WindowRoles};
use super::dispatcher::Dispatcher;
use super::events::{AppEvent, PopupEvent};
use super::geometry;
use super::popup::{PopupFrame, PopupPlacement};
use crate::model::dock_item::ItemId;
use crate::{ContextMenuWindow, MenuEntryView, MenuIcon};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuAction {
    EmptyRecycleBin { has_items: bool },
    ItemSettings(ItemId),
    ChangeIcon(ItemId),
    DockSettings,
    Quit,
}

impl MenuAction {
    pub fn label(self) -> &'static str {
        match self {
            MenuAction::EmptyRecycleBin { .. } => "Empty Recycle Bin…",
            MenuAction::ItemSettings(_) => "Item settings…",
            MenuAction::ChangeIcon(_) => "Change icon…",
            MenuAction::DockSettings => "Dock settings…",
            MenuAction::Quit => "Quit RustDock",
        }
    }

    fn icon(self) -> MenuIcon {
        match self {
            MenuAction::EmptyRecycleBin { .. } => MenuIcon::EmptyBin,
            MenuAction::ItemSettings(_) => MenuIcon::ItemSettings,
            MenuAction::ChangeIcon(_) => MenuIcon::ChangeIcon,
            MenuAction::DockSettings => MenuIcon::DockSettings,
            MenuAction::Quit => MenuIcon::Quit,
        }
    }

    pub fn enabled(self) -> bool {
        !matches!(self, MenuAction::EmptyRecycleBin { has_items: false })
    }

    fn destructive(self) -> bool {
        self == MenuAction::Quit
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemMenu {
    Plain,
    Separator,
    RecycleBin { has_items: bool },
}

pub fn item_actions(id: ItemId, kind: ItemMenu) -> Vec<MenuAction> {
    let mut actions = Vec::with_capacity(5);
    match kind {
        ItemMenu::RecycleBin { has_items } => {
            actions.push(MenuAction::EmptyRecycleBin { has_items });
        }
        ItemMenu::Plain | ItemMenu::Separator => {}
    }
    actions.push(MenuAction::ItemSettings(id));
    if kind != ItemMenu::Separator {
        actions.push(MenuAction::ChangeIcon(id));
    }
    actions.push(MenuAction::DockSettings);
    actions.push(MenuAction::Quit);
    actions
}

pub fn background_actions() -> Vec<MenuAction> {
    vec![MenuAction::DockSettings, MenuAction::Quit]
}

pub struct MenuSession {
    frame: PopupFrame,
    window: ContextMenuWindow,
    actions: Vec<MenuAction>,
}

impl MenuSession {
    pub fn open(
        placement: PopupPlacement,
        actions: Vec<MenuAction>,
        roles: &WindowRoles,
        events: &Dispatcher<AppEvent>,
    ) -> Result<Self, Box<dyn Error>> {
        let frame = PopupFrame::new(placement, events);
        let entries: Vec<MenuEntryView> = actions
            .iter()
            .map(|action| MenuEntryView {
                label: action.label().into(),
                destructive: action.destructive(),
                enabled: action.enabled(),
                icon: action.icon(),
            })
            .collect();

        roles.expect_next(WindowRole::Popup);
        let window = ContextMenuWindow::new()?;
        window.set_entries(ModelRc::new(VecModel::from(entries)));
        window.set_row_height(geometry::MENU_ROW as f32);
        window.set_menu_padding(geometry::MENU_PADDING as f32);
        let send = Rc::clone(frame.post());
        window.on_chosen(move |index| {
            if let Ok(index) = usize::try_from(index) {
                send(PopupEvent::EntryActivated { index });
            }
        });
        let send = Rc::clone(frame.post());
        window.on_dismissed(move || send(PopupEvent::Dismissed));
        frame.show(&window)?;
        Ok(Self {
            frame,
            window,
            actions,
        })
    }

    pub fn frame(&self) -> &PopupFrame {
        &self.frame
    }

    pub fn frame_mut(&mut self) -> &mut PopupFrame {
        &mut self.frame
    }

    pub fn action(&self, index: usize) -> Option<MenuAction> {
        self.actions.get(index).copied()
    }

    pub fn ready(&mut self, handle: isize) {
        self.frame.ready(self.window.window(), handle, "menu");
    }

    pub fn close(self, reason: &'static str) {
        if let Err(error) = self.window.hide() {
            warn!(%error, "menu window could not be hidden");
        }
        info!(reason, "menu closed");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_recycle_bin_menu_leads_with_emptying_and_disables_it_when_empty() {
        let full = item_actions(ItemId(4), ItemMenu::RecycleBin { has_items: true });
        assert_eq!(full[0], MenuAction::EmptyRecycleBin { has_items: true });
        assert_eq!(full.len(), 5);
        assert!(full[0].enabled());
        let empty = item_actions(ItemId(4), ItemMenu::RecycleBin { has_items: false });
        assert!(!empty[0].enabled());
        assert!(empty[1..].iter().all(|action| action.enabled()));
        assert_eq!(item_actions(ItemId(4), ItemMenu::Plain).len(), 4);
    }

    #[test]
    fn separators_offer_no_icon_change() {
        let actions = item_actions(ItemId(6), ItemMenu::Separator);
        assert_eq!(
            actions,
            vec![
                MenuAction::ItemSettings(ItemId(6)),
                MenuAction::DockSettings,
                MenuAction::Quit,
            ]
        );
    }

    #[test]
    fn item_menus_target_their_item_and_end_with_quit() {
        let actions = item_actions(ItemId(4), ItemMenu::Plain);
        assert_eq!(
            actions,
            vec![
                MenuAction::ItemSettings(ItemId(4)),
                MenuAction::ChangeIcon(ItemId(4)),
                MenuAction::DockSettings,
                MenuAction::Quit,
            ]
        );
        let labels: Vec<&str> = actions.iter().map(|action| action.label()).collect();
        assert_eq!(
            labels,
            vec![
                "Item settings…",
                "Change icon…",
                "Dock settings…",
                "Quit RustDock"
            ]
        );
        assert!(!actions[..3].iter().any(|action| action.destructive()));
        assert!(actions[3].destructive());
    }

    #[test]
    fn every_menu_ends_with_quit() {
        let kinds = [
            ItemMenu::Plain,
            ItemMenu::Separator,
            ItemMenu::RecycleBin { has_items: true },
            ItemMenu::RecycleBin { has_items: false },
        ];
        for kind in kinds {
            let actions = item_actions(ItemId(1), kind);
            assert_eq!(actions.last(), Some(&MenuAction::Quit), "{kind:?}");
            assert!(actions.last().is_some_and(|action| action.enabled()));
        }
        assert_eq!(background_actions().last(), Some(&MenuAction::Quit));
    }

    #[test]
    fn only_quitting_is_marked_destructive() {
        assert!(MenuAction::Quit.destructive());
        assert_eq!(MenuAction::Quit.icon(), MenuIcon::Quit);
        assert_eq!(MenuAction::DockSettings.icon(), MenuIcon::DockSettings);
    }

    #[test]
    fn the_background_menu_offers_settings_and_quit() {
        let labels: Vec<&str> = background_actions()
            .into_iter()
            .map(MenuAction::label)
            .collect();
        assert_eq!(labels, vec!["Dock settings…", "Quit RustDock"]);
    }
}
