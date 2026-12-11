use super::geometry::{DOCK_PADDING, Rect, TILE_PADDING, to_physical};
use crate::model::config::DockSettings;
use crate::model::dock_item::{DockItem, FolderOpenMode, ItemTarget};

// Layout inputs are logical pixels; the returned rectangles are physical, relative to the dock window.
pub fn launch_tiles(items: &[DockItem], settings: &DockSettings, dpi: u32) -> Vec<Rect> {
    let tile = (settings.icon_size + 2 * TILE_PADDING) as f32;
    let padding = DOCK_PADDING as f32;
    let near = to_physical(dpi, padding);
    let far = to_physical(dpi, padding + tile);
    let mut along = padding;
    let mut tiles = Vec::new();
    for item in items {
        let length = if item.is_separator() {
            settings.separator_width as f32
        } else {
            tile
        };
        if activates_on_click(Some(item)) {
            let start = to_physical(dpi, along);
            let end = to_physical(dpi, along + length);
            tiles.push(if settings.edge.is_horizontal() {
                Rect::new(start, near, end, far)
            } else {
                Rect::new(near, start, far, end)
            });
        }
        along += length + settings.spacing as f32;
    }
    tiles
}

pub fn activates_on_click(item: Option<&DockItem>) -> bool {
    item.is_some_and(|item| {
        !matches!(
            item.target,
            ItemTarget::Separator
                | ItemTarget::Folder {
                    open_as: FolderOpenMode::Stack,
                    ..
                }
        )
    })
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FocusReturn {
    app_window: Option<isize>,
}

impl FocusReturn {
    pub fn observe(&mut self, foreground: isize, is_app_window: bool) {
        if is_app_window {
            self.app_window = Some(foreground);
        }
    }

    pub fn target(&self, foreground: isize, dock: isize) -> Option<isize> {
        self.app_window
            .filter(|_| foreground != 0 && foreground == dock)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::config::Edge;
    use crate::model::dock_item::ItemId;

    const DOCK: isize = 0x100b5e;
    const NOTEPAD: isize = 0x2a0c4;
    const GAME: isize = 0x5017e;
    const START_MENU: isize = 0x1022e;

    fn item(target: ItemTarget) -> DockItem {
        DockItem::new(ItemId(1), "Item", target)
    }

    #[test]
    fn launch_items_activate_the_dock_on_a_click() {
        for target in [
            ItemTarget::executable("C:\\Program Files\\App\\app.exe"),
            ItemTarget::File {
                path: "C:\\notes.txt".to_owned(),
            },
            ItemTarget::Folder {
                path: "C:\\Users".to_owned(),
                open_as: FolderOpenMode::Explorer,
            },
            ItemTarget::Shell {
                parsing_name: "::{645FF040-5081-101B-9F08-00AA002F954E}".to_owned(),
            },
            ItemTarget::executable(""),
        ] {
            assert!(
                activates_on_click(Some(&item(target.clone()))),
                "{target:?}"
            );
        }
    }

    #[test]
    fn stacks_separators_and_empty_space_never_activate_the_dock() {
        let stack = ItemTarget::Folder {
            path: "C:\\Users".to_owned(),
            open_as: FolderOpenMode::Stack,
        };
        assert!(!activates_on_click(Some(&item(stack))));
        assert!(!activates_on_click(Some(&DockItem::separator(ItemId(2)))));
        assert!(!activates_on_click(None));
    }

    fn mixed_items() -> Vec<DockItem> {
        vec![
            item(ItemTarget::executable("C:\\app.exe")),
            DockItem::separator(ItemId(2)),
            item(ItemTarget::Folder {
                path: "C:\\Users".to_owned(),
                open_as: FolderOpenMode::Stack,
            }),
            item(ItemTarget::File {
                path: "C:\\notes.txt".to_owned(),
            }),
        ]
    }

    #[test]
    fn only_launch_tiles_are_click_targets_along_a_horizontal_dock() {
        let tiles = launch_tiles(&mixed_items(), &DockSettings::default(), 96);
        assert_eq!(
            tiles,
            vec![Rect::new(8, 8, 60, 60), Rect::new(148, 8, 200, 60)]
        );
    }

    #[test]
    fn launch_tiles_follow_a_vertical_dock_and_the_display_scale() {
        let settings = DockSettings {
            edge: Edge::Left,
            ..DockSettings::default()
        };
        let tiles = launch_tiles(&mixed_items(), &settings, 120);
        assert_eq!(
            tiles,
            vec![Rect::new(10, 10, 75, 75), Rect::new(10, 185, 75, 250)]
        );
    }

    #[test]
    fn a_dock_without_launch_items_has_no_click_targets() {
        let items = vec![DockItem::separator(ItemId(1))];
        assert!(launch_tiles(&items, &DockSettings::default(), 96).is_empty());
        assert!(launch_tiles(&[], &DockSettings::default(), 96).is_empty());
    }

    #[test]
    fn the_foreground_goes_back_to_the_last_app_window_while_the_dock_holds_it() {
        let mut focus = FocusReturn::default();
        focus.observe(GAME, true);
        focus.observe(START_MENU, false);
        focus.observe(DOCK, false);
        assert_eq!(focus.target(DOCK, DOCK), Some(GAME));
    }

    #[test]
    fn nothing_is_returned_once_another_window_took_the_foreground() {
        let mut focus = FocusReturn::default();
        focus.observe(NOTEPAD, true);
        assert_eq!(focus.target(GAME, DOCK), None);
        assert_eq!(focus.target(START_MENU, DOCK), None);
        assert_eq!(focus.target(0, DOCK), None);
    }

    #[test]
    fn the_latest_app_window_wins() {
        let mut focus = FocusReturn::default();
        focus.observe(NOTEPAD, true);
        focus.observe(GAME, true);
        assert_eq!(focus.target(DOCK, DOCK), Some(GAME));
    }

    #[test]
    fn without_an_app_window_the_dock_has_nowhere_to_return_the_foreground() {
        let mut focus = FocusReturn::default();
        focus.observe(START_MENU, false);
        assert_eq!(focus.target(DOCK, DOCK), None);
    }
}
