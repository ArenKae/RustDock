use std::path::Path;

use super::geometry::{self, Screen};
use crate::model::config::{
    Alignment, Behavior, Config, Edge, LabelMode, MonitorPreference, ThemeMode,
};
use crate::model::dock_item::{DockItem, FolderOpenMode, IconSource, ItemId, ItemTarget};

pub const EDGES: [(Edge, &str); 4] = [
    (Edge::Bottom, "Bottom"),
    (Edge::Top, "Top"),
    (Edge::Left, "Left"),
    (Edge::Right, "Right"),
];
pub const ALIGNMENTS: [(Alignment, &str); 3] = [
    (Alignment::Start, "Start"),
    (Alignment::Center, "Center"),
    (Alignment::End, "End"),
];
pub const BEHAVIORS: [(Behavior, &str); 3] = [
    (Behavior::RaiseOnHover, "Raise on hover"),
    (Behavior::AutoHide, "Auto-hide"),
    (Behavior::AlwaysOnTop, "Always on top"),
];
pub const LABEL_MODES: [(LabelMode, &str); 2] =
    [(LabelMode::Hover, "On hover"), (LabelMode::Never, "Never")];
pub const THEME_MODES: [(ThemeMode, &str); 3] = [
    (ThemeMode::System, "System"),
    (ThemeMode::Light, "Light"),
    (ThemeMode::Dark, "Dark"),
];
pub const FOLDER_MODES: [(FolderOpenMode, &str); 2] = [
    (FolderOpenMode::Stack, "Stack"),
    (FolderOpenMode::Explorer, "Explorer window"),
];
pub const EDGE_HINT: &str = "This edge borders another monitor, so the pointer won't stop at it and the dock is harder to bring up.";
pub const NEW_PROGRAM_LABEL: &str = "New program";
pub const NEW_FOLDER_LABEL: &str = "New folder";
const PROGRAM_EXTENSIONS: [&str; 4] = ["exe", "com", "bat", "cmd"];

pub fn names<T>(options: &[(T, &'static str)]) -> Vec<&'static str> {
    options.iter().map(|(_, name)| *name).collect()
}

fn index_of<T: PartialEq + Copy>(options: &[(T, &str)], value: T) -> usize {
    options
        .iter()
        .position(|(option, _)| *option == value)
        .unwrap_or(0)
}

fn value_at<T: Copy>(options: &[(T, &str)], index: usize) -> T {
    options.get(index).unwrap_or(&options[0]).0
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MonitorChoice {
    pub label: String,
    pub preference: Option<MonitorPreference>,
}

pub fn monitor_choices(
    screens: &[Screen],
    current: Option<&MonitorPreference>,
) -> Vec<MonitorChoice> {
    let mut choices = vec![MonitorChoice {
        label: "Primary monitor".to_owned(),
        preference: None,
    }];
    choices.extend(screens.iter().map(|screen| {
        let name = if screen.name.is_empty() {
            "Unnamed monitor"
        } else {
            &screen.name
        };
        let primary = if screen.primary { ", primary" } else { "" };
        MonitorChoice {
            label: format!(
                "{name} ({}×{}{primary})",
                screen.bounds.width(),
                screen.bounds.height()
            ),
            preference: Some(MonitorPreference {
                device_path: screen.id.clone(),
                name: screen.name.clone(),
            }),
        }
    }));
    if let Some(current) = current
        && !screens
            .iter()
            .any(|screen| screen.id == current.device_path)
    {
        choices.push(MonitorChoice {
            label: format!("{} (not connected)", current.name),
            preference: Some(current.clone()),
        });
    }
    choices
}

fn monitor_index(choices: &[MonitorChoice], current: Option<&MonitorPreference>) -> usize {
    let Some(current) = current else {
        return 0;
    };
    choices
        .iter()
        .position(|choice| {
            choice
                .preference
                .as_ref()
                .is_some_and(|preference| preference.device_path == current.device_path)
        })
        .unwrap_or(0)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DockForm {
    pub monitor: usize,
    pub edge: usize,
    pub alignment: usize,
    pub behavior: usize,
    pub labels: usize,
    pub theme: usize,
    pub framed: bool,
    pub offset: i32,
    pub margin: i32,
    pub icon_size: i32,
    pub spacing: i32,
    pub separator_width: i32,
    pub use_work_area: bool,
    pub lower_delay_ms: i32,
    pub trigger_thickness: i32,
    pub stack_max_items: i32,
    pub stack_show_hidden: bool,
    pub stack_name_lines: i32,
}

impl DockForm {
    pub fn from_config(config: &Config, choices: &[MonitorChoice]) -> Self {
        let dock = &config.dock;
        Self {
            monitor: monitor_index(choices, dock.monitor.as_ref()),
            edge: index_of(&EDGES, dock.edge),
            alignment: index_of(&ALIGNMENTS, dock.alignment),
            behavior: index_of(&BEHAVIORS, dock.behavior),
            labels: index_of(&LABEL_MODES, dock.labels),
            theme: index_of(&THEME_MODES, config.theme),
            framed: dock.framed,
            offset: dock.offset,
            margin: dock.margin as i32,
            icon_size: dock.icon_size as i32,
            spacing: dock.spacing as i32,
            separator_width: dock.separator_width as i32,
            use_work_area: dock.use_work_area,
            lower_delay_ms: dock.lower_delay_ms as i32,
            trigger_thickness: dock.trigger_thickness as i32,
            stack_max_items: config.stack.max_items as i32,
            stack_show_hidden: config.stack.show_hidden,
            stack_name_lines: config.stack.name_lines as i32,
        }
    }

    pub fn apply(&self, config: &mut Config, choices: &[MonitorChoice]) {
        let dock = &mut config.dock;
        dock.monitor = choices
            .get(self.monitor)
            .and_then(|choice| choice.preference.clone());
        dock.edge = value_at(&EDGES, self.edge);
        dock.alignment = value_at(&ALIGNMENTS, self.alignment);
        dock.behavior = value_at(&BEHAVIORS, self.behavior);
        dock.labels = value_at(&LABEL_MODES, self.labels);
        dock.framed = self.framed;
        dock.offset = self.offset;
        dock.margin = self.margin.max(0) as u32;
        dock.icon_size = self.icon_size.max(0) as u32;
        dock.spacing = self.spacing.max(0) as u32;
        dock.separator_width = self.separator_width.max(0) as u32;
        dock.use_work_area = self.use_work_area;
        dock.lower_delay_ms = self.lower_delay_ms.max(0) as u32;
        dock.trigger_thickness = self.trigger_thickness.max(0) as u32;
        config.stack.max_items = self.stack_max_items.max(0) as u32;
        config.stack.show_hidden = self.stack_show_hidden;
        config.stack.name_lines = self.stack_name_lines.max(0) as u32;
        config.theme = value_at(&THEME_MODES, self.theme);
        config.clamp_ranges();
    }
}

pub fn edge_hint(form: &DockForm, choices: &[MonitorChoice], screens: &[Screen]) -> &'static str {
    let preference = choices
        .get(form.monitor)
        .and_then(|choice| choice.preference.as_ref());
    match geometry::resolve_screen(screens, preference) {
        Some((screen, _))
            if geometry::edge_touches_other_screen(
                screen,
                value_at(&EDGES, form.edge),
                screens,
            ) =>
        {
            EDGE_HINT
        }
        _ => "",
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemKind {
    Program,
    File,
    Folder,
    Shell,
    Separator,
}

impl ItemKind {
    pub fn of(target: &ItemTarget) -> Self {
        match target {
            ItemTarget::Executable { .. } => ItemKind::Program,
            ItemTarget::File { .. } => ItemKind::File,
            ItemTarget::Folder { .. } => ItemKind::Folder,
            ItemTarget::Shell { .. } => ItemKind::Shell,
            ItemTarget::Separator => ItemKind::Separator,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ItemKind::Program => "Program",
            ItemKind::File => "File",
            ItemKind::Folder => "Folder",
            ItemKind::Shell => "Windows location",
            ItemKind::Separator => "Separator",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ItemForm {
    pub label: String,
    pub target: String,
    pub arguments: String,
    pub working_directory: String,
    pub run_as_admin: bool,
    pub folder_mode: usize,
    pub icon: String,
    pub full_icon: String,
}

fn icon_path(source: &IconSource) -> String {
    match source {
        IconSource::Auto => String::new(),
        IconSource::Custom { path } => path.clone(),
    }
}

fn optional(value: &str) -> Option<String> {
    (!value.trim().is_empty()).then(|| value.to_owned())
}

fn icon_source(path: &str) -> IconSource {
    match optional(path) {
        Some(path) => IconSource::Custom { path },
        None => IconSource::Auto,
    }
}

impl ItemForm {
    pub fn from_item(item: &DockItem) -> Self {
        let mut form = Self {
            label: item.label.clone(),
            target: item.target.typed_location().to_owned(),
            icon: icon_path(&item.icon),
            full_icon: icon_path(&item.full_icon),
            ..Self::default()
        };
        match &item.target {
            ItemTarget::Executable {
                args,
                working_dir,
                run_as_admin,
                ..
            } => {
                form.arguments = args.clone().unwrap_or_default();
                form.working_directory = working_dir.clone().unwrap_or_default();
                form.run_as_admin = *run_as_admin;
            }
            ItemTarget::Folder { open_as, .. } => {
                form.folder_mode = index_of(&FOLDER_MODES, *open_as)
            }
            ItemTarget::File { .. } | ItemTarget::Shell { .. } | ItemTarget::Separator => {}
        }
        form
    }

    pub fn apply(&self, item: &mut DockItem) {
        item.label = self.label.clone();
        item.target = match ItemKind::of(&item.target) {
            ItemKind::Program => ItemTarget::Executable {
                path: self.target.clone(),
                args: optional(&self.arguments),
                working_dir: optional(&self.working_directory),
                run_as_admin: self.run_as_admin,
            },
            ItemKind::File => ItemTarget::File {
                path: self.target.clone(),
            },
            ItemKind::Folder => ItemTarget::Folder {
                path: self.target.clone(),
                open_as: value_at(&FOLDER_MODES, self.folder_mode),
            },
            ItemKind::Shell => ItemTarget::Shell {
                parsing_name: self.target.clone(),
            },
            ItemKind::Separator => ItemTarget::Separator,
        };
        item.icon = icon_source(&self.icon);
        item.full_icon = icon_source(&self.full_icon);
    }
}

pub fn empty_program() -> DockItem {
    DockItem::new(ItemId(0), NEW_PROGRAM_LABEL, ItemTarget::executable(""))
}

pub fn empty_folder() -> DockItem {
    DockItem::new(
        ItemId(0),
        NEW_FOLDER_LABEL,
        ItemTarget::Folder {
            path: String::new(),
            open_as: FolderOpenMode::Stack,
        },
    )
}

fn label_for_path(path: &str, is_folder: bool) -> String {
    let location = Path::new(path);
    let name = if is_folder {
        location.file_name()
    } else {
        location.file_stem()
    };
    name.map_or_else(
        || path.to_owned(),
        |name| name.to_string_lossy().into_owned(),
    )
}

fn names_a_document(path: &str) -> bool {
    Path::new(path).extension().is_some_and(|extension| {
        !PROGRAM_EXTENSIONS.contains(&extension.to_string_lossy().to_lowercase().as_str())
    })
}

pub fn settle(item: &mut DockItem) -> bool {
    if !item.has_target() {
        return false;
    }
    let before = item.clone();
    let (placeholder, is_folder) = match ItemKind::of(&item.target) {
        ItemKind::Folder => (NEW_FOLDER_LABEL, true),
        ItemKind::Program | ItemKind::File => (NEW_PROGRAM_LABEL, false),
        ItemKind::Shell | ItemKind::Separator => return false,
    };
    if item.label == placeholder {
        item.label = label_for_path(item.target.location(), is_folder);
    }
    if let ItemTarget::Executable {
        args: None,
        working_dir: None,
        run_as_admin: false,
        ..
    } = &item.target
        && names_a_document(item.target.location())
    {
        item.target = ItemTarget::File {
            path: item.target.typed_location().to_owned(),
        };
    }
    *item != before
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::geometry::Rect;

    fn screen(id: &str, name: &str, bounds: Rect, primary: bool) -> Screen {
        Screen {
            id: id.to_owned(),
            name: name.to_owned(),
            bounds,
            work_area: bounds,
            dpi: 96,
            primary,
        }
    }

    fn screens() -> Vec<Screen> {
        vec![
            screen("main", "G27Q", Rect::new(0, 0, 2560, 1440), true),
            screen("side", "BenQ GL2580", Rect::new(-1920, 135, 0, 1215), false),
        ]
    }

    fn preference(id: &str, name: &str) -> MonitorPreference {
        MonitorPreference {
            device_path: id.to_owned(),
            name: name.to_owned(),
        }
    }

    #[test]
    fn the_settings_list_the_horizontal_edges_first() {
        let horizontal: Vec<bool> = EDGES.iter().map(|(edge, _)| edge.is_horizontal()).collect();
        assert_eq!(horizontal, vec![true, true, false, false]);
    }

    #[test]
    fn monitor_choices_start_with_the_primary_and_keep_a_missing_preference() {
        let choices = monitor_choices(&screens(), None);
        let labels: Vec<&str> = choices.iter().map(|choice| choice.label.as_str()).collect();
        assert_eq!(
            labels,
            vec![
                "Primary monitor",
                "G27Q (2560×1440, primary)",
                "BenQ GL2580 (1920×1080)"
            ]
        );
        let gone = preference("old", "DELL U2719D");
        let choices = monitor_choices(&screens(), Some(&gone));
        assert_eq!(choices[3].label, "DELL U2719D (not connected)");
        assert_eq!(monitor_index(&choices, Some(&gone)), 3);
    }

    #[test]
    fn the_default_config_round_trips_through_the_dock_form() {
        let config = Config::default();
        let choices = monitor_choices(&screens(), None);
        let form = DockForm::from_config(&config, &choices);
        let mut applied = config.clone();
        form.apply(&mut applied, &choices);
        assert_eq!(applied, config);
    }

    #[test]
    fn dock_form_choices_map_to_settings() {
        let choices = monitor_choices(&screens(), None);
        let mut config = Config::default();
        let form = DockForm {
            monitor: 2,
            edge: 2,
            alignment: 2,
            behavior: 1,
            labels: 1,
            theme: 2,
            framed: true,
            offset: -40,
            margin: 6,
            icon_size: 64,
            spacing: 4,
            separator_width: 30,
            use_work_area: false,
            lower_delay_ms: 500,
            trigger_thickness: 3,
            stack_max_items: 120,
            stack_show_hidden: true,
            stack_name_lines: 3,
        };
        form.apply(&mut config, &choices);
        assert_eq!(config.dock.monitor, Some(preference("side", "BenQ GL2580")));
        assert_eq!(config.dock.edge, Edge::Left);
        assert_eq!(config.dock.alignment, Alignment::End);
        assert_eq!(config.dock.behavior, Behavior::AutoHide);
        assert_eq!(config.dock.labels, LabelMode::Never);
        assert_eq!(config.theme, ThemeMode::Dark);
        assert!(config.dock.framed);
        assert_eq!(
            (
                config.dock.offset,
                config.dock.margin,
                config.dock.icon_size
            ),
            (-40, 6, 64)
        );
        assert_eq!((config.dock.spacing, config.dock.lower_delay_ms), (4, 500));
        assert_eq!(config.dock.separator_width, 30);
        assert!(!config.dock.use_work_area);
        assert_eq!(config.dock.trigger_thickness, 3);
        assert_eq!(config.stack.max_items, 120);
        assert!(config.stack.show_hidden);
        assert_eq!(config.stack.name_lines, 3);
        assert_eq!(DockForm::from_config(&config, &choices), form);
    }

    #[test]
    fn the_theme_choices_start_with_the_system_and_map_both_ways() {
        assert_eq!(names(&THEME_MODES), vec!["System", "Light", "Dark"]);
        let choices = monitor_choices(&screens(), None);
        let mut config = Config::default();
        let form = DockForm::from_config(&config, &choices);
        assert_eq!(form.theme, 0);
        for (index, (mode, _)) in THEME_MODES.iter().enumerate() {
            DockForm {
                theme: index,
                ..form.clone()
            }
            .apply(&mut config, &choices);
            assert_eq!(config.theme, *mode);
            assert_eq!(DockForm::from_config(&config, &choices).theme, index);
        }
        DockForm { theme: 99, ..form }.apply(&mut config, &choices);
        assert_eq!(config.theme, ThemeMode::System);
    }

    #[test]
    fn changing_the_theme_touches_nothing_else() {
        let choices = monitor_choices(&screens(), None);
        let mut config = Config::default();
        let before = config.clone();
        DockForm {
            theme: 1,
            ..DockForm::from_config(&config, &choices)
        }
        .apply(&mut config, &choices);
        assert_eq!(config.theme, ThemeMode::Light);
        assert_eq!(
            Config {
                theme: ThemeMode::System,
                ..config
            },
            before
        );
    }

    #[test]
    fn the_frame_switch_starts_off_and_maps_both_ways() {
        let choices = monitor_choices(&screens(), None);
        let mut config = Config::default();
        let form = DockForm::from_config(&config, &choices);
        assert!(!form.framed);
        DockForm {
            framed: true,
            ..form.clone()
        }
        .apply(&mut config, &choices);
        assert!(config.dock.framed);
        assert!(DockForm::from_config(&config, &choices).framed);
        form.apply(&mut config, &choices);
        assert!(!config.dock.framed);
    }

    #[test]
    fn switching_the_frame_on_touches_nothing_else() {
        let choices = monitor_choices(&screens(), None);
        let mut config = Config::default();
        let before = config.clone();
        DockForm {
            framed: true,
            ..DockForm::from_config(&config, &choices)
        }
        .apply(&mut config, &choices);
        assert!(config.dock.framed);
        config.dock.framed = false;
        assert_eq!(config, before);
    }

    #[test]
    fn the_form_starts_on_one_name_line_and_applies_changes_to_the_stack_only() {
        let choices = monitor_choices(&screens(), None);
        let mut config = Config::default();
        let form = DockForm::from_config(&config, &choices);
        assert_eq!(form.stack_name_lines, 1);
        let before = config.clone();
        DockForm {
            stack_name_lines: 4,
            ..form
        }
        .apply(&mut config, &choices);
        assert_eq!(config.stack.name_lines, 4);
        assert_eq!(config.dock, before.dock);
        assert_eq!(config.stack.max_items, before.stack.max_items);
        assert_eq!(config.items, before.items);
    }

    #[test]
    fn out_of_range_form_values_are_clamped() {
        let choices = monitor_choices(&screens(), None);
        let mut config = Config::default();
        let form = DockForm {
            icon_size: 4,
            margin: -3,
            separator_width: 0,
            stack_max_items: 0,
            stack_name_lines: 0,
            ..DockForm::from_config(&config, &choices)
        };
        form.apply(&mut config, &choices);
        assert_eq!(config.dock.icon_size, 16);
        assert_eq!(config.dock.margin, 0);
        assert_eq!(config.dock.separator_width, 2);
        assert_eq!(config.stack.max_items, 8);
        assert_eq!(config.stack.name_lines, 1);
    }

    #[test]
    fn name_lines_past_the_range_or_below_zero_are_clamped() {
        let choices = monitor_choices(&screens(), None);
        let mut config = Config::default();
        for (typed, used) in [(-7, 1), (0, 1), (5, 5), (6, 5), (900, 5)] {
            DockForm {
                stack_name_lines: typed,
                ..DockForm::from_config(&config, &choices)
            }
            .apply(&mut config, &choices);
            assert_eq!(config.stack.name_lines, used, "typed {typed}");
        }
    }

    #[test]
    fn the_hint_appears_only_for_edges_shared_with_another_monitor() {
        let choices = monitor_choices(&screens(), None);
        let config = Config::default();
        let mut form = DockForm::from_config(&config, &choices);
        form.monitor = 2;
        form.edge = index_of(&EDGES, Edge::Right);
        assert_eq!(edge_hint(&form, &choices, &screens()), EDGE_HINT);
        form.edge = index_of(&EDGES, Edge::Bottom);
        assert_eq!(edge_hint(&form, &choices, &screens()), "");
        form.monitor = 0;
        form.edge = index_of(&EDGES, Edge::Left);
        assert_eq!(edge_hint(&form, &choices, &screens()), EDGE_HINT);
    }

    #[test]
    fn program_items_round_trip_and_blank_options_become_none() {
        let mut item = DockItem::new(
            ItemId(3),
            "Shell",
            ItemTarget::Executable {
                path: "cmd.exe".to_owned(),
                args: Some("/k".to_owned()),
                working_dir: Some("C:\\".to_owned()),
                run_as_admin: true,
            },
        );
        let form = ItemForm::from_item(&item);
        let mut copy = item.clone();
        form.apply(&mut copy);
        assert_eq!(copy, item);

        let edited = ItemForm {
            label: "Terminal".to_owned(),
            arguments: "  ".to_owned(),
            working_directory: String::new(),
            run_as_admin: false,
            icon: "C:\\icons\\t.ico".to_owned(),
            ..form
        };
        edited.apply(&mut item);
        assert_eq!(item.label, "Terminal");
        assert_eq!(item.target, ItemTarget::executable("cmd.exe"));
        assert_eq!(
            item.icon,
            IconSource::Custom {
                path: "C:\\icons\\t.ico".to_owned()
            }
        );
        assert_eq!(item.id, ItemId(3));
    }

    #[test]
    fn the_empty_and_full_icons_are_edited_independently() {
        let mut bin = DockItem::new(
            ItemId(5),
            "Recycle Bin",
            ItemTarget::Shell {
                parsing_name: "::{645FF040-5081-101B-9F08-00AA002F954E}".to_owned(),
            },
        );
        let form = ItemForm {
            full_icon: "C:\\icons\\full.png".to_owned(),
            ..ItemForm::from_item(&bin)
        };
        form.apply(&mut bin);
        assert_eq!(bin.icon, IconSource::Auto);
        assert_eq!(
            bin.full_icon,
            IconSource::Custom {
                path: "C:\\icons\\full.png".to_owned()
            }
        );
        let cleared = ItemForm {
            full_icon: "  ".to_owned(),
            ..ItemForm::from_item(&bin)
        };
        cleared.apply(&mut bin);
        assert_eq!(bin.full_icon, IconSource::Auto);
    }

    #[test]
    fn folder_items_switch_between_stack_and_explorer() {
        let mut item = DockItem::new(
            ItemId(2),
            "Work",
            ItemTarget::Folder {
                path: "D:\\Work".to_owned(),
                open_as: FolderOpenMode::Stack,
            },
        );
        assert_eq!(ItemKind::of(&item.target), ItemKind::Folder);
        let form = ItemForm {
            folder_mode: index_of(&FOLDER_MODES, FolderOpenMode::Explorer),
            ..ItemForm::from_item(&item)
        };
        form.apply(&mut item);
        assert_eq!(
            item.target,
            ItemTarget::Folder {
                path: "D:\\Work".to_owned(),
                open_as: FolderOpenMode::Explorer
            }
        );
        assert_eq!(ItemForm::from_item(&item).folder_mode, 1);
    }

    #[test]
    fn shell_and_file_items_keep_their_kind() {
        let mut bin = DockItem::new(
            ItemId(1),
            "Bin",
            ItemTarget::Shell {
                parsing_name: "::{645FF040-5081-101B-9F08-00AA002F954E}".to_owned(),
            },
        );
        let form = ItemForm {
            label: "Trash".to_owned(),
            ..ItemForm::from_item(&bin)
        };
        form.apply(&mut bin);
        assert_eq!(ItemKind::of(&bin.target), ItemKind::Shell);
        assert_eq!(bin.label, "Trash");
        assert_eq!(ItemKind::Shell.label(), "Windows location");
    }

    fn filled(mut item: DockItem, path: &str) -> DockItem {
        let form = ItemForm {
            target: path.to_owned(),
            ..ItemForm::from_item(&item)
        };
        form.apply(&mut item);
        settle(&mut item);
        item
    }

    #[test]
    fn new_items_start_empty_with_the_kind_of_the_button() {
        let program = empty_program();
        assert_eq!(ItemKind::of(&program.target), ItemKind::Program);
        assert_eq!(program.label, NEW_PROGRAM_LABEL);
        assert!(!program.has_target());
        assert_eq!(program.icon, IconSource::Auto);
        let folder = empty_folder();
        assert_eq!(ItemKind::of(&folder.target), ItemKind::Folder);
        assert_eq!(folder.label, NEW_FOLDER_LABEL);
        assert!(!folder.has_target());
        assert_eq!(ItemForm::from_item(&folder).folder_mode, 0);
    }

    #[test]
    fn an_empty_item_survives_the_editor_unchanged() {
        for mut item in [empty_program(), empty_folder()] {
            let form = ItemForm::from_item(&item);
            assert_eq!(form.target, "");
            let before = item.clone();
            form.apply(&mut item);
            assert_eq!(item, before);
            assert!(!settle(&mut item));
            assert_eq!(item, before);
        }
    }

    #[test]
    fn a_target_gives_an_empty_program_the_name_and_kind_of_the_picked_file() {
        let program = filled(empty_program(), "C:\\Tools\\Paint.NET.exe");
        assert_eq!(program.label, "Paint.NET");
        assert_eq!(
            program.target,
            ItemTarget::executable("C:\\Tools\\Paint.NET.exe")
        );
        let script = filled(empty_program(), "C:\\Tools\\build.CMD");
        assert_eq!(ItemKind::of(&script.target), ItemKind::Program);
        let note = filled(empty_program(), "C:\\Notes\\todo.txt");
        assert_eq!(note.label, "todo");
        assert_eq!(
            note.target,
            ItemTarget::File {
                path: "C:\\Notes\\todo.txt".to_owned()
            }
        );
        let bare = filled(empty_program(), "notepad");
        assert_eq!(bare.label, "notepad");
        assert_eq!(ItemKind::of(&bare.target), ItemKind::Program);
    }

    #[test]
    fn a_target_gives_an_empty_folder_the_name_of_the_folder() {
        let folder = filled(empty_folder(), "D:\\Photos 2026");
        assert_eq!(folder.label, "Photos 2026");
        assert_eq!(ItemKind::of(&folder.target), ItemKind::Folder);
        assert_eq!(filled(empty_folder(), "E:\\").label, "E:\\");
        assert_eq!(
            filled(empty_folder(), "%USERPROFILE%\\Downloads").label,
            "Downloads"
        );
    }

    #[test]
    fn a_label_the_user_chose_is_never_replaced() {
        let mut item = empty_program();
        item.label = "My editor".to_owned();
        let item = filled(item, "C:\\Tools\\code.exe");
        assert_eq!(item.label, "My editor");
        let mut named = empty_folder();
        named.label = String::new();
        assert_eq!(filled(named, "D:\\Work").label, "");
    }

    #[test]
    fn options_typed_before_the_target_keep_the_item_a_program() {
        let mut item = empty_program();
        let form = ItemForm {
            arguments: "--flag".to_owned(),
            target: "C:\\Notes\\todo.txt".to_owned(),
            ..ItemForm::from_item(&item)
        };
        form.apply(&mut item);
        assert!(settle(&mut item));
        assert_eq!(ItemKind::of(&item.target), ItemKind::Program);
        assert_eq!(item.label, "todo");
    }

    fn program_with(form: ItemForm) -> DockItem {
        let mut item = empty_program();
        form.apply(&mut item);
        item
    }

    #[test]
    fn a_quoted_target_is_stored_exactly_as_typed() {
        let base = ItemForm::from_item(&empty_program());
        let typed = "  \"C:\\Program Files\\My App\\app.exe\" ";
        let program = program_with(ItemForm {
            target: typed.to_owned(),
            ..base.clone()
        });
        assert_eq!(program.target, ItemTarget::executable(typed));
        assert!(program.has_target());

        let mut folder = empty_folder();
        ItemForm {
            target: "\"D:\\Photos 2026\"".to_owned(),
            ..ItemForm::from_item(&folder)
        }
        .apply(&mut folder);
        assert_eq!(
            folder.target,
            ItemTarget::Folder {
                path: "\"D:\\Photos 2026\"".to_owned(),
                open_as: FolderOpenMode::Stack
            }
        );

        let mut document = DockItem::new(
            ItemId(4),
            "Doc",
            ItemTarget::File {
                path: String::new(),
            },
        );
        ItemForm {
            target: "\"C:\\Notes\\to do.txt\"".to_owned(),
            ..ItemForm::from_item(&document)
        }
        .apply(&mut document);
        assert_eq!(
            document.target,
            ItemTarget::File {
                path: "\"C:\\Notes\\to do.txt\"".to_owned()
            }
        );
    }

    #[test]
    fn the_start_folder_the_arguments_and_the_icons_are_stored_exactly_as_typed() {
        let mut item = program_with(ItemForm {
            target: "C:\\Tools\\app.exe".to_owned(),
            arguments: "\"C:\\my file.txt\" --x".to_owned(),
            working_directory: " \"C:\\Tools\\data folder\" ".to_owned(),
            icon: "\"C:\\my icons\\a.ico\"".to_owned(),
            full_icon: "  \"C:\\my icons\\b.ico\" ".to_owned(),
            ..ItemForm::from_item(&empty_program())
        });
        assert_eq!(
            item.target,
            ItemTarget::Executable {
                path: "C:\\Tools\\app.exe".to_owned(),
                args: Some("\"C:\\my file.txt\" --x".to_owned()),
                working_dir: Some(" \"C:\\Tools\\data folder\" ".to_owned()),
                run_as_admin: false,
            }
        );
        assert_eq!(
            item.icon,
            IconSource::Custom {
                path: "\"C:\\my icons\\a.ico\"".to_owned()
            }
        );
        assert_eq!(
            item.full_icon,
            IconSource::Custom {
                path: "  \"C:\\my icons\\b.ico\" ".to_owned()
            }
        );
        let before = item.clone();
        ItemForm::from_item(&item).apply(&mut item);
        assert_eq!(item, before);
    }

    #[test]
    fn the_editor_shows_the_stored_text_untouched() {
        for typed in [
            "\"C:\\Program Files\\app.exe\"",
            "  \"C:\\Program Files\\app.exe\" ",
            "\"C:\\Program Files\\app.exe",
            "C:\\Program ",
            "\"\"",
            "\"C:\\a.exe\" --flag",
        ] {
            let item = DockItem::new(ItemId(1), "x", ItemTarget::executable(typed));
            assert_eq!(ItemForm::from_item(&item).target, typed);
        }
        let folder = DockItem::new(
            ItemId(2),
            "x",
            ItemTarget::Folder {
                path: " \"D:\\My Photos\" ".to_owned(),
                open_as: FolderOpenMode::Explorer,
            },
        );
        assert_eq!(ItemForm::from_item(&folder).target, " \"D:\\My Photos\" ");
    }

    #[test]
    fn every_stage_of_typing_a_quoted_path_reads_back_unchanged() {
        let full = " \"C:\\Program Files\\My App\\app.exe\" ";
        for end in (0..=full.len()).filter(|end| full.is_char_boundary(*end)) {
            let typed = &full[..end];
            let mut item = empty_program();
            ItemForm {
                target: typed.to_owned(),
                working_directory: typed.to_owned(),
                ..ItemForm::from_item(&item)
            }
            .apply(&mut item);
            let shown = ItemForm::from_item(&item);
            assert_eq!(shown.target, typed);
            if !typed.trim().is_empty() {
                assert_eq!(shown.working_directory, typed);
            }
        }
    }

    #[test]
    fn quotes_that_do_not_wrap_the_whole_target_are_stored_as_typed_too() {
        for kept in [
            "\"C:\\Tools\\app.exe",
            "C:\\Tools\\app.exe\"",
            "\"C:\\Tools\\app.exe\" --flag",
            "C:\\To\"ols\\app.exe",
            "'C:\\Tools\\app.exe'",
            "\"",
        ] {
            let item = program_with(ItemForm {
                target: kept.to_owned(),
                ..ItemForm::from_item(&empty_program())
            });
            assert_eq!(item.target, ItemTarget::executable(kept), "{kept}");
            assert_eq!(item.target.location(), kept.trim(), "{kept}");
        }
    }

    #[test]
    fn a_target_of_only_quotes_or_spaces_leaves_the_item_without_a_target() {
        for typed in ["\"\"", "\"  \"", " \"\" ", "  ", ""] {
            let mut item = program_with(ItemForm {
                target: typed.to_owned(),
                ..ItemForm::from_item(&empty_program())
            });
            assert_eq!(item.target, ItemTarget::executable(typed));
            assert!(!item.has_target(), "{typed}");
            assert!(!settle(&mut item));
            assert_eq!(item.label, NEW_PROGRAM_LABEL);
        }
    }

    #[test]
    fn a_pasted_quoted_program_is_named_and_classified_from_the_path_inside() {
        let quoted = "\"C:\\Program Files\\Paint.NET\\Paint.NET.exe\"";
        let program = filled(empty_program(), quoted);
        assert_eq!(program.label, "Paint.NET");
        assert_eq!(program.target, ItemTarget::executable(quoted));
        let note = filled(empty_program(), "\"C:\\My Notes\\todo.txt\"");
        assert_eq!(note.label, "todo");
        assert_eq!(
            note.target,
            ItemTarget::File {
                path: "\"C:\\My Notes\\todo.txt\"".to_owned()
            }
        );
        let folder = filled(empty_folder(), "\"D:\\Photos 2026\"");
        assert_eq!(folder.label, "Photos 2026");
        assert_eq!(ItemForm::from_item(&folder).target, "\"D:\\Photos 2026\"");
    }

    #[test]
    fn settling_a_quoted_item_names_and_classifies_it_without_touching_its_text() {
        let quoted_note = " \"C:\\My Notes\\todo.txt\" ";
        let mut item = DockItem::new(
            ItemId(1),
            NEW_PROGRAM_LABEL,
            ItemTarget::executable(quoted_note),
        );
        assert!(settle(&mut item));
        assert_eq!(item.label, "todo");
        assert_eq!(
            item.target,
            ItemTarget::File {
                path: quoted_note.to_owned()
            }
        );
        let mut program = DockItem::new(
            ItemId(2),
            NEW_PROGRAM_LABEL,
            ItemTarget::executable("\"C:\\Tools\\app.exe\""),
        );
        settle(&mut program);
        assert_eq!(program.label, "app");
        assert_eq!(
            program.target,
            ItemTarget::executable("\"C:\\Tools\\app.exe\"")
        );
        assert_eq!(ItemKind::of(&program.target), ItemKind::Program);
    }

    #[test]
    fn settling_reports_whether_anything_changed() {
        let mut item = filled(empty_program(), "C:\\Tools\\Paint.NET.exe");
        assert!(!settle(&mut item));
        let mut bin = DockItem::new(
            ItemId(1),
            NEW_PROGRAM_LABEL,
            ItemTarget::Shell {
                parsing_name: "::{645FF040-5081-101B-9F08-00AA002F954E}".to_owned(),
            },
        );
        assert!(!settle(&mut bin));
        assert_eq!(bin.label, NEW_PROGRAM_LABEL);
        assert!(!settle(&mut DockItem::separator(ItemId(2))));
    }
}
