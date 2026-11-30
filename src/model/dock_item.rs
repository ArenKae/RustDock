use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ItemId(pub u32);

pub fn unquote_path(value: &str) -> &str {
    let trimmed = value.trim();
    match trimmed
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
    {
        Some(inner) if !inner.contains('"') => inner.trim(),
        _ => trimmed,
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DockItem {
    pub id: ItemId,
    #[serde(default)]
    pub label: String,
    pub target: ItemTarget,
    #[serde(default)]
    pub icon: IconSource,
    #[serde(default, skip_serializing_if = "IconSource::is_auto")]
    pub full_icon: IconSource,
}

impl DockItem {
    pub fn new(id: ItemId, label: &str, target: ItemTarget) -> Self {
        Self {
            id,
            label: label.to_owned(),
            target,
            icon: IconSource::Auto,
            full_icon: IconSource::Auto,
        }
    }

    pub fn separator(id: ItemId) -> Self {
        Self::new(id, "Separator", ItemTarget::Separator)
    }

    pub fn is_separator(&self) -> bool {
        self.target == ItemTarget::Separator
    }

    pub fn has_target(&self) -> bool {
        self.is_separator() || !self.target.location().trim().is_empty()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ItemTarget {
    Executable {
        path: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        args: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        working_dir: Option<String>,
        #[serde(default)]
        run_as_admin: bool,
    },
    File {
        path: String,
    },
    Folder {
        path: String,
        #[serde(default)]
        open_as: FolderOpenMode,
    },
    Shell {
        parsing_name: String,
    },
    Separator,
}

impl ItemTarget {
    pub fn executable(path: &str) -> Self {
        Self::Executable {
            path: path.to_owned(),
            args: None,
            working_dir: None,
            run_as_admin: false,
        }
    }

    pub fn typed_location(&self) -> &str {
        match self {
            Self::Executable { path, .. } | Self::File { path } | Self::Folder { path, .. } => path,
            Self::Shell { parsing_name } => parsing_name,
            Self::Separator => "",
        }
    }

    pub fn location(&self) -> &str {
        match self {
            Self::Executable { .. } | Self::File { .. } | Self::Folder { .. } => {
                unquote_path(self.typed_location())
            }
            Self::Shell { .. } | Self::Separator => self.typed_location(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FolderOpenMode {
    #[default]
    Stack,
    Explorer,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum IconSource {
    #[default]
    Auto,
    Custom {
        path: String,
    },
}

impl IconSource {
    pub fn is_auto(&self) -> bool {
        *self == IconSource::Auto
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn executable_target_parses_the_documented_shape() {
        let json = r#"{ "id": 1, "label": "Task Manager",
            "target": { "kind": "executable", "path": "%SystemRoot%\\System32\\Taskmgr.exe",
                        "args": null, "working_dir": null, "run_as_admin": false },
            "icon": { "kind": "auto" } }"#;
        let item: DockItem = serde_json::from_str(json).unwrap();
        assert_eq!(item.id, ItemId(1));
        assert_eq!(
            item.target,
            ItemTarget::executable("%SystemRoot%\\System32\\Taskmgr.exe")
        );
        assert_eq!(item.icon, IconSource::Auto);
    }

    #[test]
    fn optional_fields_take_their_defaults() {
        let json = r#"{ "id": 2, "target": { "kind": "folder", "path": "C:\\Data" } }"#;
        let item: DockItem = serde_json::from_str(json).unwrap();
        assert_eq!(item.label, "");
        assert_eq!(
            item.target,
            ItemTarget::Folder {
                path: "C:\\Data".to_owned(),
                open_as: FolderOpenMode::Stack
            }
        );
        assert_eq!(item.icon, IconSource::Auto);
    }

    #[test]
    fn shell_target_and_custom_icon_round_trip() {
        let item = DockItem {
            icon: IconSource::Custom {
                path: "C:\\icons\\bin.png".to_owned(),
            },
            ..DockItem::new(
                ItemId(3),
                "Recycle Bin",
                ItemTarget::Shell {
                    parsing_name: "::{645FF040-5081-101B-9F08-00AA002F954E}".to_owned(),
                },
            )
        };
        let json = serde_json::to_string(&item).unwrap();
        assert!(json.contains(r#""kind":"shell""#));
        assert!(json.contains(r#""kind":"custom""#));
        assert_eq!(serde_json::from_str::<DockItem>(&json).unwrap(), item);
    }

    #[test]
    fn the_full_icon_is_only_written_when_it_is_custom() {
        let mut item = DockItem::new(
            ItemId(3),
            "Recycle Bin",
            ItemTarget::Shell {
                parsing_name: "::{645FF040-5081-101B-9F08-00AA002F954E}".to_owned(),
            },
        );
        assert!(!serde_json::to_string(&item).unwrap().contains("full_icon"));
        item.full_icon = IconSource::Custom {
            path: "C:\\icons\\full.png".to_owned(),
        };
        let json = serde_json::to_string(&item).unwrap();
        assert!(json.contains("full_icon"));
        assert_eq!(serde_json::from_str::<DockItem>(&json).unwrap(), item);
    }

    #[test]
    fn separators_need_no_target_and_round_trip() {
        let separator = DockItem::separator(ItemId(8));
        assert!(separator.is_separator() && separator.has_target());
        let json = serde_json::to_string(&separator).unwrap();
        assert!(json.contains(r#""kind":"separator""#));
        assert_eq!(serde_json::from_str::<DockItem>(&json).unwrap(), separator);
        let from_file: DockItem =
            serde_json::from_str(r#"{ "id": 9, "target": { "kind": "separator" } }"#).unwrap();
        assert!(from_file.is_separator());
    }

    #[test]
    fn absent_executable_options_are_not_serialized() {
        let json = serde_json::to_string(&ItemTarget::executable("a.exe")).unwrap();
        assert!(!json.contains("args"));
        assert!(!json.contains("working_dir"));
    }

    #[test]
    fn a_path_wrapped_in_double_quotes_is_the_path_inside_them() {
        for (typed, clean) in [
            ("\"C:\\Tools\\app.exe\"", "C:\\Tools\\app.exe"),
            (
                "  \"C:\\Program Files\\My App\\app.exe\"\t ",
                "C:\\Program Files\\My App\\app.exe",
            ),
            ("\" C:\\Tools\\app.exe \"", "C:\\Tools\\app.exe"),
            ("\"%ProgramFiles%\\app.exe\"", "%ProgramFiles%\\app.exe"),
            ("\"\\\\nas\\media\\a.mkv\"", "\\\\nas\\media\\a.mkv"),
            ("\"notepad.exe\"", "notepad.exe"),
            ("  C:\\Tools\\app.exe  ", "C:\\Tools\\app.exe"),
            ("C:\\Tools\\app.exe", "C:\\Tools\\app.exe"),
            ("\"\"", ""),
            ("\"   \"", ""),
            ("", ""),
            ("   ", ""),
        ] {
            assert_eq!(unquote_path(typed), clean, "{typed}");
        }
    }

    #[test]
    fn quotes_that_do_not_wrap_the_whole_path_are_left_alone() {
        for kept in [
            "\"C:\\Tools\\app.exe",
            "C:\\Tools\\app.exe\"",
            "\"",
            "C:\\To\"ols\\app.exe",
            "\"C:\\Tools\" \"app.exe\"",
            "\"C:\\Tools\\app.exe\" --flag",
            "\"\"\"\"",
            "'C:\\Tools\\app.exe'",
            "C:\\Users\\O'Brien\\app.exe",
        ] {
            assert_eq!(unquote_path(kept), kept, "{kept}");
        }
        assert_eq!(unquote_path("  \"  "), "\"");
    }

    #[test]
    fn a_quoted_location_reads_as_the_path_inside_the_quotes_and_keeps_the_typed_text() {
        let quoted = " \"C:\\Program Files\\App\\app.exe\" ";
        for target in [
            ItemTarget::executable(quoted),
            ItemTarget::File {
                path: quoted.to_owned(),
            },
            ItemTarget::Folder {
                path: quoted.to_owned(),
                open_as: FolderOpenMode::Stack,
            },
        ] {
            assert_eq!(target.location(), "C:\\Program Files\\App\\app.exe");
            assert_eq!(target.typed_location(), quoted);
        }
        let unmatched = ItemTarget::executable("\"C:\\a.exe");
        assert_eq!(unmatched.location(), "\"C:\\a.exe");
        assert_eq!(unmatched.typed_location(), "\"C:\\a.exe");
        let shell = ItemTarget::Shell {
            parsing_name: "::{645FF040-5081-101B-9F08-00AA002F954E}".to_owned(),
        };
        assert_eq!(shell.location(), "::{645FF040-5081-101B-9F08-00AA002F954E}");
        assert_eq!(shell.typed_location(), shell.location());
        assert_eq!(ItemTarget::Separator.location(), "");
    }

    #[test]
    fn quoted_targets_and_start_folders_serialize_exactly_as_typed() {
        let item = DockItem::new(
            ItemId(1),
            "x",
            ItemTarget::Executable {
                path: " \"C:\\Program Files\\app.exe\" ".to_owned(),
                args: Some("\"C:\\data file.txt\" --x".to_owned()),
                working_dir: Some("\"C:\\Program Files\"".to_owned()),
                run_as_admin: false,
            },
        );
        let json = serde_json::to_string(&item).unwrap();
        assert_eq!(serde_json::from_str::<DockItem>(&json).unwrap(), item);
        assert!(json.contains(r#""path":" \"C:\\Program Files\\app.exe\" ""#));
        assert!(json.contains(r#""working_dir":"\"C:\\Program Files\"""#));
    }

    #[test]
    fn blank_locations_count_as_missing_targets() {
        let blank = |path: &str| {
            DockItem::new(
                ItemId(1),
                "x",
                ItemTarget::File {
                    path: path.to_owned(),
                },
            )
        };
        let shell = DockItem::new(
            ItemId(2),
            "y",
            ItemTarget::Shell {
                parsing_name: "shell:Downloads".to_owned(),
            },
        );
        for typed in ["", "  ", "\"\"", " \"  \" "] {
            assert!(!blank(typed).has_target(), "{typed:?}");
        }
        assert!(blank("\"").has_target());
        assert!(blank("\"C:\\a.exe").has_target());
        assert!(shell.has_target());
    }
}
