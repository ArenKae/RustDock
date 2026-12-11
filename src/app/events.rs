use super::menu::MenuAction;
use crate::model::dock_item::ItemId;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LogicalPoint {
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LogicalRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PopupEvent {
    Ready { handle: isize },
    LoadIcons,
    EntryActivated { index: usize },
    OpenInExplorer,
    Dismissed,
    Activated,
    Deactivated,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsEvent {
    Ready { handle: isize },
    Closed,
    DockChanged,
    ItemSelected { index: usize },
    ItemChanged,
    AddProgram,
    AddFolder,
    AddSeparator,
    AddPreset,
    RemoveItem,
    MoveItem { earlier: bool },
    BrowseTarget,
    BrowseWorkingDirectory,
    BrowseIcon,
    ResetIcon,
    BrowseFullIcon,
    ResetFullIcon,
    OpenConfigFolder,
    ExportConfig,
    ImportConfig,
    AutostartChanged,
    SystemThemeChanged,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AppEvent {
    Popup {
        generation: u32,
        event: PopupEvent,
    },
    Settings {
        generation: u32,
        event: SettingsEvent,
    },
    CommitEdits,
    PickFinished {
        request: u32,
    },
    SurfaceReady {
        handle: isize,
    },
    FullscreenChanged,
    FullscreenRecheck,
    ProbesFinished,
    ShellRestarted,
    SessionEnding,
    TrayAction(MenuAction),
    TriggerEntered,
    TriggerLeft,
    DockEntered,
    DockLeft,
    DockFocused,
    FocusReturnElapsed,
    LowerTimerElapsed,
    DisplayChanged,
    WorkAreaChanged,
    ScaleChanged,
    SystemThemeChanged,
    RecycleBinChanged,
    VerifyPlacement,
    ItemActivated {
        id: ItemId,
        anchor: LogicalRect,
    },
    ItemContextRequested {
        id: ItemId,
        at: LogicalPoint,
    },
    ItemHovered {
        id: ItemId,
        anchor: LogicalRect,
    },
    ItemUnhovered {
        id: ItemId,
    },
    LabelReady {
        handle: isize,
    },
    BackgroundContextRequested {
        at: LogicalPoint,
    },
}
