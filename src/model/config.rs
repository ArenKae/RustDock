use std::collections::HashSet;
use std::ops::RangeInclusive;

use serde::{Deserialize, Serialize};

use super::dock_item::{DockItem, FolderOpenMode, IconSource, ItemId, ItemTarget};

pub const CONFIG_VERSION: u32 = 1;
pub const ICON_SIZE_RANGE: RangeInclusive<u32> = 16..=512;
pub const SPACING_RANGE: RangeInclusive<u32> = 0..=512;
pub const SEPARATOR_WIDTH_RANGE: RangeInclusive<u32> = 2..=256;
pub const MARGIN_RANGE: RangeInclusive<u32> = 0..=4096;
pub const OFFSET_RANGE: RangeInclusive<i32> = -16384..=16384;
pub const LOWER_DELAY_RANGE: RangeInclusive<u32> = 0..=60_000;
pub const TRIGGER_THICKNESS_RANGE: RangeInclusive<u32> = 1..=4096;
pub const STACK_MAX_ITEMS_RANGE: RangeInclusive<u32> = 8..=5000;
pub const STACK_NAME_LINES_RANGE: RangeInclusive<u32> = 1..=5;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub version: u32,
    pub log_level: LogLevel,
    pub theme: ThemeMode,
    pub dock: DockSettings,
    pub stack: StackSettings,
    pub items: Vec<DockItem>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            version: CONFIG_VERSION,
            log_level: LogLevel::default(),
            theme: ThemeMode::default(),
            dock: DockSettings::default(),
            stack: StackSettings::default(),
            items: default_items(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LogLevel {
    Error,
    Warn,
    #[default]
    Info,
    Debug,
    Trace,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode {
    #[default]
    System,
    Light,
    Dark,
}

impl ThemeMode {
    pub fn forced_dark(self) -> Option<bool> {
        match self {
            Self::System => None,
            Self::Light => Some(false),
            Self::Dark => Some(true),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DockSettings {
    pub monitor: Option<MonitorPreference>,
    pub edge: Edge,
    pub alignment: Alignment,
    pub offset: i32,
    pub margin: u32,
    pub icon_size: u32,
    pub spacing: u32,
    pub separator_width: u32,
    pub use_work_area: bool,
    pub behavior: Behavior,
    pub lower_delay_ms: u32,
    pub trigger_thickness: u32,
    pub labels: LabelMode,
    pub framed: bool,
}

impl Default for DockSettings {
    fn default() -> Self {
        Self {
            monitor: None,
            edge: Edge::Bottom,
            alignment: Alignment::Center,
            offset: 0,
            margin: 0,
            icon_size: 48,
            spacing: 8,
            separator_width: 12,
            use_work_area: true,
            behavior: Behavior::RaiseOnHover,
            lower_delay_ms: 200,
            trigger_thickness: 2,
            labels: LabelMode::Hover,
            framed: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MonitorPreference {
    pub device_path: String,
    #[serde(default)]
    pub name: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Edge {
    #[default]
    Bottom,
    Top,
    Left,
    Right,
}

impl Edge {
    pub fn is_horizontal(self) -> bool {
        matches!(self, Self::Bottom | Self::Top)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Alignment {
    Start,
    #[default]
    Center,
    End,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Behavior {
    #[default]
    RaiseOnHover,
    AutoHide,
    AlwaysOnTop,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LabelMode {
    Never,
    #[default]
    Hover,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StackSettings {
    pub max_items: u32,
    pub show_hidden: bool,
    pub name_lines: u32,
}

impl Default for StackSettings {
    fn default() -> Self {
        Self {
            max_items: 60,
            show_hidden: false,
            name_lines: 1,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConfigIssue {
    UnsupportedVersion {
        found: u32,
    },
    Clamped {
        field: &'static str,
        found: i64,
        used: i64,
    },
    MissingTarget {
        id: ItemId,
    },
    EmptyCustomIcon {
        id: ItemId,
    },
    DuplicateItemId {
        id: ItemId,
        reassigned: ItemId,
    },
}

impl Config {
    pub fn sanitize(&mut self) -> Vec<ConfigIssue> {
        let mut issues = Vec::new();
        if self.version != CONFIG_VERSION {
            issues.push(ConfigIssue::UnsupportedVersion {
                found: self.version,
            });
            self.version = CONFIG_VERSION;
        }
        self.clamp_fields(&mut issues);
        self.sanitize_items(&mut issues);
        issues
    }

    pub fn clamp_ranges(&mut self) {
        self.clamp_fields(&mut Vec::new());
    }

    fn clamp_fields(&mut self, issues: &mut Vec<ConfigIssue>) {
        let dock = &mut self.dock;
        clamp(
            "dock.icon_size",
            &mut dock.icon_size,
            ICON_SIZE_RANGE,
            issues,
        );
        clamp("dock.spacing", &mut dock.spacing, SPACING_RANGE, issues);
        clamp(
            "dock.separator_width",
            &mut dock.separator_width,
            SEPARATOR_WIDTH_RANGE,
            issues,
        );
        clamp("dock.margin", &mut dock.margin, MARGIN_RANGE, issues);
        clamp("dock.offset", &mut dock.offset, OFFSET_RANGE, issues);
        clamp(
            "dock.lower_delay_ms",
            &mut dock.lower_delay_ms,
            LOWER_DELAY_RANGE,
            issues,
        );
        clamp(
            "dock.trigger_thickness",
            &mut dock.trigger_thickness,
            TRIGGER_THICKNESS_RANGE,
            issues,
        );
        clamp(
            "stack.max_items",
            &mut self.stack.max_items,
            STACK_MAX_ITEMS_RANGE,
            issues,
        );
        clamp(
            "stack.name_lines",
            &mut self.stack.name_lines,
            STACK_NAME_LINES_RANGE,
            issues,
        );
    }

    pub fn next_item_id(&self) -> ItemId {
        let highest = self.items.iter().map(|item| item.id.0).max();
        ItemId(highest.map_or(1, |id| id.saturating_add(1)))
    }

    pub fn item(&self, id: ItemId) -> Option<&DockItem> {
        self.items.iter().find(|item| item.id == id)
    }

    pub fn item_mut(&mut self, id: ItemId) -> Option<&mut DockItem> {
        self.items.iter_mut().find(|item| item.id == id)
    }

    pub fn position(&self, id: ItemId) -> Option<usize> {
        self.items.iter().position(|item| item.id == id)
    }

    pub fn insertion_index(&self, after: Option<ItemId>) -> usize {
        after
            .and_then(|id| self.position(id))
            .map_or(self.items.len(), |index| index + 1)
    }

    #[cfg(test)]
    pub fn add_item(&mut self, item: DockItem) -> ItemId {
        self.insert_item(self.items.len(), item)
    }

    pub fn insert_item(&mut self, index: usize, mut item: DockItem) -> ItemId {
        item.id = self.next_item_id();
        let id = item.id;
        self.items.insert(index.min(self.items.len()), item);
        id
    }

    pub fn remove_item(&mut self, id: ItemId) -> Option<DockItem> {
        let index = self.position(id)?;
        Some(self.items.remove(index))
    }

    pub fn remove_unfilled_items(&mut self) -> bool {
        let before = self.items.len();
        self.items.retain(DockItem::has_target);
        self.items.len() != before
    }

    pub fn move_item(&mut self, id: ItemId, earlier: bool) -> bool {
        let Some(index) = self.position(id) else {
            return false;
        };
        let other = if earlier {
            index.checked_sub(1)
        } else {
            Some(index + 1).filter(|next| *next < self.items.len())
        };
        match other {
            Some(other) => {
                self.items.swap(index, other);
                true
            }
            None => false,
        }
    }

    fn sanitize_items(&mut self, issues: &mut Vec<ConfigIssue>) {
        self.items.retain(|item| {
            if !item.has_target() {
                issues.push(ConfigIssue::MissingTarget { id: item.id });
            }
            item.has_target()
        });
        let mut next_id = self.next_item_id().0;
        let mut seen = HashSet::new();
        for item in &mut self.items {
            if let IconSource::Custom { path } = &item.icon
                && path.trim().is_empty()
            {
                issues.push(ConfigIssue::EmptyCustomIcon { id: item.id });
                item.icon = IconSource::Auto;
            }
            if let IconSource::Custom { path } = &item.full_icon
                && path.trim().is_empty()
            {
                issues.push(ConfigIssue::EmptyCustomIcon { id: item.id });
                item.full_icon = IconSource::Auto;
            }
            if !seen.insert(item.id) {
                let reassigned = ItemId(next_id);
                next_id = next_id.saturating_add(1);
                issues.push(ConfigIssue::DuplicateItemId {
                    id: item.id,
                    reassigned,
                });
                item.id = reassigned;
                seen.insert(reassigned);
            }
        }
    }
}

fn clamp<T>(
    field: &'static str,
    value: &mut T,
    range: RangeInclusive<T>,
    issues: &mut Vec<ConfigIssue>,
) where
    T: Copy + PartialOrd + Into<i64>,
{
    let used = if *value < *range.start() {
        *range.start()
    } else if *value > *range.end() {
        *range.end()
    } else {
        return;
    };
    issues.push(ConfigIssue::Clamped {
        field,
        found: (*value).into(),
        used: used.into(),
    });
    *value = used;
}

fn default_items() -> Vec<DockItem> {
    vec![
        DockItem::new(
            ItemId(1),
            "File Explorer",
            ItemTarget::executable("%SystemRoot%\\explorer.exe"),
        ),
        DockItem::new(
            ItemId(2),
            "Downloads",
            ItemTarget::Folder {
                path: "%USERPROFILE%\\Downloads".to_owned(),
                open_as: FolderOpenMode::Stack,
            },
        ),
        DockItem::new(
            ItemId(3),
            "Task Manager",
            ItemTarget::executable("%SystemRoot%\\System32\\Taskmgr.exe"),
        ),
        DockItem::new(
            ItemId(4),
            "Control Panel",
            ItemTarget::Shell {
                parsing_name: "::{26EE0668-A00A-44D7-9371-BEB064C98683}".to_owned(),
            },
        ),
        DockItem::new(
            ItemId(5),
            "Recycle Bin",
            ItemTarget::Shell {
                parsing_name: "::{645FF040-5081-101B-9F08-00AA002F954E}".to_owned(),
            },
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOCUMENTED_CONFIG: &str = r#"{
      "version": 1,
      "log_level": "info",
      "dock": {
        "monitor": { "device_path": "\\\\?\\DISPLAY#BNQ78E5#1", "name": "BenQ GW2780" },
        "edge": "bottom", "alignment": "center", "offset": 0, "margin": 0,
        "icon_size": 48, "spacing": 8, "use_work_area": true,
        "behavior": "raise_on_hover", "lower_delay_ms": 200, "trigger_thickness": 2,
        "labels": "hover"
      },
      "stack": { "max_items": 60, "show_hidden": false, "name_lines": 1 },
      "items": [
        { "id": 1, "label": "Task Manager",
          "target": { "kind": "executable", "path": "%SystemRoot%\\System32\\Taskmgr.exe",
                      "args": null, "working_dir": null, "run_as_admin": false },
          "icon": { "kind": "auto" } },
        { "id": 2, "label": "Downloads",
          "target": { "kind": "folder", "path": "C:\\Users\\me\\Downloads", "open_as": "stack" },
          "icon": { "kind": "auto" } },
        { "id": 3, "label": "Recycle Bin",
          "target": { "kind": "shell", "parsing_name": "::{645FF040-5081-101B-9F08-00AA002F954E}" },
          "icon": { "kind": "custom", "path": "C:\\icons\\bin.png" } }
      ]
    }"#;

    fn issue_fields(issues: &[ConfigIssue]) -> Vec<&'static str> {
        issues
            .iter()
            .filter_map(|issue| match issue {
                ConfigIssue::Clamped { field, .. } => Some(*field),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn defaults_match_the_documented_schema() {
        let config = Config::default();
        assert_eq!(config.version, CONFIG_VERSION);
        assert_eq!(config.log_level, LogLevel::Info);
        assert_eq!(config.theme, ThemeMode::System);
        assert_eq!(config.dock.monitor, None);
        assert_eq!(config.dock.edge, Edge::Bottom);
        assert_eq!(config.dock.alignment, Alignment::Center);
        assert_eq!(config.dock.icon_size, 48);
        assert_eq!(config.dock.spacing, 8);
        assert!(config.dock.use_work_area);
        assert_eq!(config.dock.behavior, Behavior::RaiseOnHover);
        assert_eq!(config.dock.lower_delay_ms, 200);
        assert_eq!(config.dock.trigger_thickness, 2);
        assert_eq!(config.dock.labels, LabelMode::Hover);
        assert!(!config.dock.framed);
        assert_eq!(
            config.stack,
            StackSettings {
                max_items: 60,
                show_hidden: false,
                name_lines: 1
            }
        );
    }

    #[test]
    fn a_stack_section_from_an_older_file_keeps_the_default_name_lines() {
        let config: Config =
            serde_json::from_str(r#"{ "stack": { "max_items": 12, "show_hidden": true } }"#)
                .unwrap();
        assert_eq!(config.stack.max_items, 12);
        assert!(config.stack.show_hidden);
        assert_eq!(config.stack.name_lines, 1);
        let config: Config = serde_json::from_str(r#"{ "stack": { "name_lines": 4 } }"#).unwrap();
        assert_eq!(config.stack.name_lines, 4);
        assert_eq!(config.stack.max_items, 60);
    }

    #[test]
    fn name_lines_survive_a_round_trip() {
        let mut config = Config::default();
        config.stack.name_lines = 3;
        let json = serde_json::to_string_pretty(&config).unwrap();
        assert!(json.contains("\"name_lines\": 3"));
        assert_eq!(serde_json::from_str::<Config>(&json).unwrap(), config);
    }

    #[test]
    fn a_file_without_a_theme_follows_the_system() {
        let config: Config = serde_json::from_str(r#"{ "dock": { "edge": "left" } }"#).unwrap();
        assert_eq!(config.theme, ThemeMode::System);
        let config: Config = serde_json::from_str(DOCUMENTED_CONFIG).unwrap();
        assert_eq!(config.theme, ThemeMode::System);
    }

    #[test]
    fn the_theme_is_stored_by_name_and_survives_a_round_trip() {
        for (mode, name) in [
            (ThemeMode::System, "system"),
            (ThemeMode::Light, "light"),
            (ThemeMode::Dark, "dark"),
        ] {
            let config = Config {
                theme: mode,
                ..Config::default()
            };
            let json = serde_json::to_string_pretty(&config).unwrap();
            assert!(json.contains(&format!("\"theme\": \"{name}\"")), "{name}");
            assert_eq!(serde_json::from_str::<Config>(&json).unwrap().theme, mode);
        }
        assert!(serde_json::from_str::<Config>(r#"{ "theme": "sepia" }"#).is_err());
    }

    #[test]
    fn only_light_and_dark_force_the_scheme() {
        assert_eq!(ThemeMode::System.forced_dark(), None);
        assert_eq!(ThemeMode::Light.forced_dark(), Some(false));
        assert_eq!(ThemeMode::Dark.forced_dark(), Some(true));
    }

    #[test]
    fn a_dock_section_without_a_frame_loads_unframed() {
        let config: Config = serde_json::from_str(r#"{ "dock": { "edge": "left" } }"#).unwrap();
        assert!(!config.dock.framed);
        assert_eq!(config.dock.edge, Edge::Left);
        let config: Config = serde_json::from_str(DOCUMENTED_CONFIG).unwrap();
        assert!(!config.dock.framed);
        let config: Config = serde_json::from_str("{}").unwrap();
        assert!(!config.dock.framed);
    }

    #[test]
    fn the_frame_is_stored_as_a_dock_flag_and_survives_a_round_trip() {
        for framed in [false, true] {
            let mut config = Config::default();
            config.dock.framed = framed;
            let json = serde_json::to_string_pretty(&config).unwrap();
            assert!(json.contains(&format!("\"framed\": {framed}")), "{framed}");
            assert_eq!(
                serde_json::from_str::<Config>(&json).unwrap().dock.framed,
                framed
            );
        }
        assert!(serde_json::from_str::<Config>(r#"{ "dock": { "framed": "yes" } }"#).is_err());
    }

    #[test]
    fn default_items_are_valid_and_uniquely_numbered() {
        let mut config = Config::default();
        assert!(!config.items.is_empty());
        assert_eq!(config.sanitize(), Vec::new());
        assert_eq!(config.next_item_id(), ItemId(config.items.len() as u32 + 1));
    }

    #[test]
    fn documented_config_parses() {
        let config: Config = serde_json::from_str(DOCUMENTED_CONFIG).unwrap();
        let monitor = config.dock.monitor.as_ref().unwrap();
        assert_eq!(monitor.device_path, "\\\\?\\DISPLAY#BNQ78E5#1");
        assert_eq!(monitor.name, "BenQ GW2780");
        assert_eq!(config.items.len(), 3);
        assert_eq!(
            config.items[2].icon,
            IconSource::Custom {
                path: "C:\\icons\\bin.png".to_owned()
            }
        );
    }

    #[test]
    fn missing_sections_and_fields_take_defaults() {
        let config: Config = serde_json::from_str(r#"{ "dock": { "edge": "left" } }"#).unwrap();
        assert_eq!(config.dock.edge, Edge::Left);
        assert_eq!(config.dock.icon_size, 48);
        assert_eq!(config.stack, StackSettings::default());
        assert_eq!(config.items, Config::default().items);
    }

    #[test]
    fn explicit_empty_items_stay_empty() {
        let config: Config = serde_json::from_str(r#"{ "items": [] }"#).unwrap();
        assert!(config.items.is_empty());
        assert_eq!(config.next_item_id(), ItemId(1));
    }

    #[test]
    fn null_monitor_means_primary() {
        let config: Config = serde_json::from_str(r#"{ "dock": { "monitor": null } }"#).unwrap();
        assert_eq!(config.dock.monitor, None);
    }

    #[test]
    fn round_trip_preserves_everything() {
        let config: Config = serde_json::from_str(DOCUMENTED_CONFIG).unwrap();
        let json = serde_json::to_string_pretty(&config).unwrap();
        assert_eq!(serde_json::from_str::<Config>(&json).unwrap(), config);
    }

    #[test]
    fn out_of_range_values_are_clamped_and_reported() {
        let mut config = Config::default();
        config.dock.icon_size = 4;
        config.dock.spacing = 900;
        config.dock.margin = 9000;
        config.dock.offset = -20_000;
        config.dock.lower_delay_ms = 90_000;
        config.dock.trigger_thickness = 0;
        config.stack.max_items = 100_000;
        config.stack.name_lines = 0;
        let issues = config.sanitize();
        assert_eq!(
            issue_fields(&issues),
            vec![
                "dock.icon_size",
                "dock.spacing",
                "dock.margin",
                "dock.offset",
                "dock.lower_delay_ms",
                "dock.trigger_thickness",
                "stack.max_items",
                "stack.name_lines",
            ]
        );
        assert_eq!(config.dock.icon_size, 16);
        assert_eq!(config.dock.spacing, 512);
        assert_eq!(config.dock.margin, 4096);
        assert_eq!(config.dock.offset, -16384);
        assert_eq!(config.dock.lower_delay_ms, 60_000);
        assert_eq!(config.dock.trigger_thickness, 1);
        assert_eq!(config.stack.max_items, 5000);
        assert_eq!(config.stack.name_lines, 1);
        assert!(issues.contains(&ConfigIssue::Clamped {
            field: "dock.icon_size",
            found: 4,
            used: 16
        }));
        assert!(issues.contains(&ConfigIssue::Clamped {
            field: "stack.name_lines",
            found: 0,
            used: 1
        }));
    }

    #[test]
    fn upper_bounds_are_clamped_too() {
        let mut config = Config::default();
        config.dock.icon_size = 1024;
        config.dock.trigger_thickness = 99_999;
        config.stack.max_items = 1;
        config.stack.name_lines = 99;
        config.sanitize();
        assert_eq!(config.dock.icon_size, 512);
        assert_eq!(config.dock.trigger_thickness, 4096);
        assert_eq!(config.stack.max_items, 8);
        assert_eq!(config.stack.name_lines, 5);
    }

    #[test]
    fn unsupported_version_is_reported_and_normalized() {
        let mut config = Config {
            version: 7,
            ..Config::default()
        };
        assert_eq!(
            config.sanitize(),
            vec![ConfigIssue::UnsupportedVersion { found: 7 }]
        );
        assert_eq!(config.version, CONFIG_VERSION);
    }

    #[test]
    fn items_without_targets_are_dropped() {
        let mut config = Config {
            items: vec![
                DockItem::new(ItemId(1), "ok", ItemTarget::executable("a.exe")),
                DockItem::new(ItemId(2), "empty", ItemTarget::executable("   ")),
            ],
            ..Config::default()
        };
        assert_eq!(
            config.sanitize(),
            vec![ConfigIssue::MissingTarget { id: ItemId(2) }]
        );
        assert_eq!(config.items.len(), 1);
        assert_eq!(config.items[0].id, ItemId(1));
    }

    #[test]
    fn empty_custom_icons_fall_back_to_auto() {
        let mut item = DockItem::new(ItemId(1), "x", ItemTarget::executable("a.exe"));
        item.icon = IconSource::Custom {
            path: String::new(),
        };
        let mut config = Config {
            items: vec![item],
            ..Config::default()
        };
        assert_eq!(
            config.sanitize(),
            vec![ConfigIssue::EmptyCustomIcon { id: ItemId(1) }]
        );
        assert_eq!(config.items[0].icon, IconSource::Auto);
    }

    #[test]
    fn sanitize_keeps_quoted_paths_exactly_as_typed() {
        let mut quoted_icon = DockItem::new(
            ItemId(3),
            "c",
            ItemTarget::Folder {
                path: " \"D:\\My Photos\" ".to_owned(),
                open_as: FolderOpenMode::Explorer,
            },
        );
        quoted_icon.icon = IconSource::Custom {
            path: "\"C:\\my icons\\c.png\"".to_owned(),
        };
        let mut config = Config {
            items: vec![
                DockItem::new(
                    ItemId(1),
                    "a",
                    ItemTarget::Executable {
                        path: "\"C:\\Program Files\\a.exe\"".to_owned(),
                        args: Some("\"x y\"".to_owned()),
                        working_dir: Some("\"C:\\Program Files\"".to_owned()),
                        run_as_admin: false,
                    },
                ),
                DockItem::new(
                    ItemId(2),
                    "b",
                    ItemTarget::File {
                        path: "\"C:\\Notes\\b.txt\"".to_owned(),
                    },
                ),
                quoted_icon,
            ],
            ..Config::default()
        };
        let typed = config.clone();
        assert_eq!(config.sanitize(), Vec::new());
        assert_eq!(config, typed);
    }

    #[test]
    fn a_target_of_only_quotes_is_dropped_like_a_blank_one_and_a_quoted_icon_is_kept() {
        let mut icon_only = DockItem::new(ItemId(4), "b", ItemTarget::executable("b.exe"));
        icon_only.icon = IconSource::Custom {
            path: "\"\"".to_owned(),
        };
        let mut config = Config {
            items: vec![
                DockItem::new(ItemId(1), "a", ItemTarget::executable("\"\"")),
                DockItem::new(ItemId(2), "c", ItemTarget::executable(" \"  \" ")),
                DockItem::new(ItemId(3), "d", ItemTarget::executable("  ")),
                icon_only.clone(),
            ],
            ..Config::default()
        };
        assert_eq!(
            config.sanitize(),
            vec![
                ConfigIssue::MissingTarget { id: ItemId(1) },
                ConfigIssue::MissingTarget { id: ItemId(2) },
                ConfigIssue::MissingTarget { id: ItemId(3) },
            ]
        );
        assert_eq!(config.items, vec![icon_only]);
    }

    #[test]
    fn duplicate_ids_are_reassigned_after_the_highest_id() {
        let mut config = Config {
            items: vec![
                DockItem::new(ItemId(4), "a", ItemTarget::executable("a.exe")),
                DockItem::new(ItemId(4), "b", ItemTarget::executable("b.exe")),
                DockItem::new(ItemId(9), "c", ItemTarget::executable("c.exe")),
                DockItem::new(ItemId(9), "d", ItemTarget::executable("d.exe")),
            ],
            ..Config::default()
        };
        assert_eq!(
            config.sanitize(),
            vec![
                ConfigIssue::DuplicateItemId {
                    id: ItemId(4),
                    reassigned: ItemId(10)
                },
                ConfigIssue::DuplicateItemId {
                    id: ItemId(9),
                    reassigned: ItemId(11)
                },
            ]
        );
        let ids: Vec<u32> = config.items.iter().map(|item| item.id.0).collect();
        assert_eq!(ids, vec![4, 10, 9, 11]);
        assert_eq!(config.next_item_id(), ItemId(12));
    }

    fn three_items() -> Config {
        Config {
            items: vec![
                DockItem::new(ItemId(1), "a", ItemTarget::executable("a.exe")),
                DockItem::new(ItemId(5), "b", ItemTarget::executable("b.exe")),
                DockItem::new(ItemId(3), "c", ItemTarget::executable("c.exe")),
            ],
            ..Config::default()
        }
    }

    fn ids(config: &Config) -> Vec<u32> {
        config.items.iter().map(|item| item.id.0).collect()
    }

    #[test]
    fn added_items_get_the_next_free_id_and_go_last() {
        let mut config = three_items();
        let id = config.add_item(DockItem::new(
            ItemId(1),
            "d",
            ItemTarget::executable("d.exe"),
        ));
        assert_eq!(id, ItemId(6));
        assert_eq!(ids(&config), vec![1, 5, 3, 6]);
        assert_eq!(config.item(id).unwrap().label, "d");
    }

    #[test]
    fn new_items_go_after_the_selected_item() {
        let config = three_items();
        assert_eq!(config.insertion_index(Some(ItemId(5))), 2);
        assert_eq!(config.insertion_index(Some(ItemId(3))), 3);
        assert_eq!(config.insertion_index(Some(ItemId(1))), 1);
    }

    #[test]
    fn new_items_go_last_when_nothing_is_selected_or_the_id_is_unknown() {
        let config = three_items();
        assert_eq!(config.insertion_index(None), 3);
        assert_eq!(config.insertion_index(Some(ItemId(42))), 3);
    }

    #[test]
    fn an_item_inserted_in_the_middle_keeps_its_id_and_the_order() {
        let mut config = three_items();
        let index = config.insertion_index(Some(ItemId(1)));
        let id = config.insert_item(index, DockItem::separator(ItemId(0)));
        assert_eq!(id, ItemId(6));
        assert_eq!(ids(&config), vec![1, 6, 5, 3]);
        assert!(config.item(id).unwrap().is_separator());
    }

    #[test]
    fn an_insert_index_past_the_end_appends() {
        let mut config = three_items();
        let id = config.insert_item(99, DockItem::separator(ItemId(0)));
        assert_eq!(ids(&config), vec![1, 5, 3, 6]);
        assert_eq!(config.items.last().map(|item| item.id), Some(id));
    }

    #[test]
    fn unfilled_items_inserted_in_the_middle_are_removed_and_the_rest_keep_their_places() {
        let mut config = three_items();
        config.insert_item(
            1,
            DockItem::new(ItemId(0), "New", ItemTarget::executable("")),
        );
        config.insert_item(2, DockItem::separator(ItemId(0)));
        assert_eq!(ids(&config), vec![1, 6, 7, 5, 3]);
        assert!(config.remove_unfilled_items());
        assert_eq!(ids(&config), vec![1, 7, 5, 3]);
        assert!(config.items[1].is_separator());
        assert_eq!(config.item(ItemId(5)).unwrap().label, "b");
    }

    #[test]
    fn removing_an_item_keeps_the_order_of_the_rest() {
        let mut config = three_items();
        assert_eq!(config.remove_item(ItemId(5)).unwrap().label, "b");
        assert_eq!(ids(&config), vec![1, 3]);
        assert_eq!(config.remove_item(ItemId(5)), None);
    }

    #[test]
    fn items_move_one_step_and_stop_at_the_ends() {
        let mut config = three_items();
        assert!(config.move_item(ItemId(3), true));
        assert_eq!(ids(&config), vec![1, 3, 5]);
        assert!(config.move_item(ItemId(1), false));
        assert_eq!(ids(&config), vec![3, 1, 5]);
        assert!(!config.move_item(ItemId(3), true));
        assert!(!config.move_item(ItemId(5), false));
        assert!(!config.move_item(ItemId(42), true));
        assert_eq!(ids(&config), vec![3, 1, 5]);
    }

    #[test]
    fn clamping_ranges_leaves_items_alone() {
        let mut config = three_items();
        config.items[0].target = ItemTarget::executable("");
        config.dock.icon_size = 2;
        config.stack.max_items = 99_999;
        config.stack.name_lines = 0;
        config.clamp_ranges();
        assert_eq!(config.dock.icon_size, 16);
        assert_eq!(config.stack.max_items, 5000);
        assert_eq!(config.stack.name_lines, 1);
        assert_eq!(config.items.len(), 3);
    }

    #[test]
    fn unfilled_items_are_removed_and_everything_else_stays() {
        let mut config = three_items();
        config.add_item(DockItem::new(ItemId(0), "New", ItemTarget::executable("")));
        config.add_item(DockItem::separator(ItemId(0)));
        config.add_item(DockItem::new(
            ItemId(0),
            "New folder",
            ItemTarget::Folder {
                path: "  ".to_owned(),
                open_as: FolderOpenMode::Stack,
            },
        ));
        config.add_item(DockItem::new(
            ItemId(0),
            "Quoted",
            ItemTarget::executable(" \"\" "),
        ));
        assert!(config.remove_unfilled_items());
        assert_eq!(ids(&config), vec![1, 5, 3, 7]);
        assert!(config.items[3].is_separator());
        assert!(!config.remove_unfilled_items());
    }

    #[test]
    fn an_unfilled_item_is_dropped_by_sanitize_like_any_blank_path() {
        let mut config = three_items();
        let id = config.add_item(DockItem::new(ItemId(0), "New", ItemTarget::executable("")));
        assert_eq!(config.sanitize(), vec![ConfigIssue::MissingTarget { id }]);
        assert_eq!(ids(&config), vec![1, 5, 3]);
    }

    #[test]
    fn edges_know_their_orientation() {
        assert!(Edge::Bottom.is_horizontal());
        assert!(Edge::Top.is_horizontal());
        assert!(!Edge::Left.is_horizontal());
        assert!(!Edge::Right.is_horizontal());
    }
}
