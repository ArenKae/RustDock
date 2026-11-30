use std::fmt;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::model::config::{CONFIG_VERSION, Config, ConfigIssue};
use crate::model::dock_item::DockItem;

const SECTIONS: [&str; 6] = ["version", "log_level", "theme", "dock", "stack", "items"];

#[derive(Debug, PartialEq)]
pub enum LoadIssue {
    Missing,
    Unreadable {
        error: String,
    },
    Unparseable {
        error: String,
    },
    SectionReset {
        section: &'static str,
        error: String,
    },
    ItemSkipped {
        index: usize,
        error: String,
    },
    Adjusted(ConfigIssue),
    BackupFailed {
        error: String,
    },
}

#[derive(Debug)]
pub struct LoadOutcome {
    pub config: Config,
    pub issues: Vec<LoadIssue>,
    pub backup: Option<PathBuf>,
    pub should_save: bool,
}

impl LoadOutcome {
    pub fn saving_allowed(&self) -> bool {
        !self.issues.iter().any(|issue| {
            matches!(
                issue,
                LoadIssue::Unreadable { .. } | LoadIssue::BackupFailed { .. }
            )
        })
    }
}

#[derive(Debug)]
pub struct Imported {
    pub config: Config,
    pub adjusted: Vec<ConfigIssue>,
}

#[derive(Debug, PartialEq)]
pub enum ImportError {
    Unreadable { error: String },
    Unparseable { error: String },
    NotAConfig,
    NewerVersion { found: u32 },
    Invalid { problems: Vec<LoadIssue> },
}

impl fmt::Display for ImportError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreadable { error } => write!(formatter, "The file could not be read: {error}"),
            Self::Unparseable { error } => {
                write!(
                    formatter,
                    "The file is not a valid JSON configuration: {error}"
                )
            }
            Self::NotAConfig => formatter.write_str("The file holds no RustDock settings."),
            Self::NewerVersion { found } => write!(
                formatter,
                "The file was written by a newer version of RustDock (configuration version \
                 {found}; this version reads {CONFIG_VERSION})."
            ),
            Self::Invalid { problems } => {
                let mut described = problems.iter().map(describe);
                formatter.write_str(&described.next().unwrap_or_default())?;
                match described.count() {
                    0 => Ok(()),
                    1 => formatter.write_str(" (and 1 more problem)"),
                    more => write!(formatter, " (and {more} more problems)"),
                }
            }
        }
    }
}

fn describe(issue: &LoadIssue) -> String {
    match issue {
        LoadIssue::SectionReset { section, error } => {
            format!("The \"{section}\" section is not valid: {error}")
        }
        LoadIssue::ItemSkipped { index, error } => {
            format!("Item {} is not valid: {error}", index + 1)
        }
        other => format!("The file is not valid: {other:?}"),
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RawConfig {
    version: Option<Value>,
    log_level: Option<Value>,
    theme: Option<Value>,
    dock: Option<Value>,
    stack: Option<Value>,
    items: Option<Vec<Value>>,
}

enum Preserve {
    Move,
    Copy,
}

pub fn load(path: &Path) -> LoadOutcome {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return defaults(vec![LoadIssue::Missing], None, true);
        }
        Err(error) => {
            let issue = LoadIssue::Unreadable {
                error: error.to_string(),
            };
            return defaults(vec![issue], None, false);
        }
    };

    let mut issues = Vec::new();
    let mut config = match parse(&text, &mut issues) {
        Ok(config) => config,
        Err(error) => {
            let unparseable = LoadIssue::Unparseable {
                error: error.to_string(),
            };
            return match preserve(path, Preserve::Move) {
                Ok(backup) => defaults(vec![unparseable], Some(backup), true),
                Err(error) => {
                    let failed = LoadIssue::BackupFailed {
                        error: error.to_string(),
                    };
                    defaults(vec![unparseable, failed], None, false)
                }
            };
        }
    };
    issues.extend(config.sanitize().into_iter().map(LoadIssue::Adjusted));
    if issues.is_empty() {
        return LoadOutcome {
            config,
            issues,
            backup: None,
            should_save: false,
        };
    }
    match preserve(path, Preserve::Copy) {
        Ok(backup) => LoadOutcome {
            config,
            issues,
            backup: Some(backup),
            should_save: true,
        },
        Err(error) => {
            issues.push(LoadIssue::BackupFailed {
                error: error.to_string(),
            });
            LoadOutcome {
                config,
                issues,
                backup: None,
                should_save: false,
            }
        }
    }
}

pub fn save(path: &Path, config: &Config) -> io::Result<()> {
    if let Some(directory) = path.parent().filter(|dir| !dir.as_os_str().is_empty()) {
        fs::create_dir_all(directory)?;
    }
    let mut stored = config.clone();
    stored.remove_unfilled_items();
    let mut text = serde_json::to_string_pretty(&stored).map_err(io::Error::other)?;
    text.push('\n');
    let temporary = path.with_extension("json.tmp");
    let mut file = fs::File::create(&temporary)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    drop(file);
    fs::rename(&temporary, path)
}

pub fn import(path: &Path) -> Result<Imported, ImportError> {
    let text = fs::read_to_string(path).map_err(|error| ImportError::Unreadable {
        error: error.to_string(),
    })?;
    import_text(&text)
}

fn import_text(text: &str) -> Result<Imported, ImportError> {
    let unparseable = |error: serde_json::Error| ImportError::Unparseable {
        error: error.to_string(),
    };
    let value: Value = serde_json::from_str(text).map_err(unparseable)?;
    if let Some(object) = value.as_object()
        && !SECTIONS.iter().any(|name| object.contains_key(*name))
    {
        return Err(ImportError::NotAConfig);
    }
    let mut problems = Vec::new();
    let mut config = build(value, &mut problems).map_err(unparseable)?;
    if !problems.is_empty() {
        return Err(ImportError::Invalid { problems });
    }
    if config.version > CONFIG_VERSION {
        return Err(ImportError::NewerVersion {
            found: config.version,
        });
    }
    let adjusted = config.sanitize();
    Ok(Imported { config, adjusted })
}

pub fn before_import_path(path: &Path) -> PathBuf {
    sibling(path, "before-import.json")
}

pub fn backup_before_import(path: &Path, config: &Config) -> io::Result<PathBuf> {
    let backup = before_import_path(path);
    save(&backup, config)?;
    Ok(backup)
}

pub fn folder(path: &Path) -> PathBuf {
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    absolute
        .parent()
        .map_or_else(|| absolute.clone(), Path::to_path_buf)
}

fn defaults(issues: Vec<LoadIssue>, backup: Option<PathBuf>, should_save: bool) -> LoadOutcome {
    LoadOutcome {
        config: Config::default(),
        issues,
        backup,
        should_save,
    }
}

fn parse(text: &str, issues: &mut Vec<LoadIssue>) -> Result<Config, serde_json::Error> {
    build(serde_json::from_str(text)?, issues)
}

fn build(value: Value, issues: &mut Vec<LoadIssue>) -> Result<Config, serde_json::Error> {
    if !value.is_object() {
        return Err(serde::de::Error::custom("the config must be a JSON object"));
    }
    let raw: RawConfig = serde_json::from_value(value)?;
    let defaults = Config::default();
    Ok(Config {
        version: section(raw.version, "version", defaults.version, issues),
        log_level: section(raw.log_level, "log_level", defaults.log_level, issues),
        theme: section(raw.theme, "theme", defaults.theme, issues),
        dock: section(raw.dock, "dock", defaults.dock, issues),
        stack: section(raw.stack, "stack", defaults.stack, issues),
        items: match raw.items {
            Some(values) => items(values, issues),
            None => defaults.items,
        },
    })
}

fn section<T: DeserializeOwned>(
    value: Option<Value>,
    name: &'static str,
    default: T,
    issues: &mut Vec<LoadIssue>,
) -> T {
    match value.map(serde_json::from_value) {
        None => default,
        Some(Ok(parsed)) => parsed,
        Some(Err(error)) => {
            issues.push(LoadIssue::SectionReset {
                section: name,
                error: error.to_string(),
            });
            default
        }
    }
}

fn items(values: Vec<Value>, issues: &mut Vec<LoadIssue>) -> Vec<DockItem> {
    values
        .into_iter()
        .enumerate()
        .filter_map(|(index, value)| match serde_json::from_value(value) {
            Ok(item) => Some(item),
            Err(error) => {
                issues.push(LoadIssue::ItemSkipped {
                    index,
                    error: error.to_string(),
                });
                None
            }
        })
        .collect()
}

fn preserve(path: &Path, how: Preserve) -> io::Result<PathBuf> {
    let backup = backup_path(path, unix_seconds());
    match how {
        Preserve::Move => fs::rename(path, &backup)?,
        Preserve::Copy => {
            fs::copy(path, &backup)?;
        }
    }
    Ok(backup)
}

fn backup_path(path: &Path, stamp: u64) -> PathBuf {
    let mut candidate = sibling(path, &format!("invalid-{stamp}.json"));
    let mut attempt = 1;
    while candidate.exists() {
        candidate = sibling(path, &format!("invalid-{stamp}-{attempt}.json"));
        attempt += 1;
    }
    candidate
}

fn sibling(path: &Path, tail: &str) -> PathBuf {
    let directory = path.parent().unwrap_or(Path::new(""));
    let stem = path
        .file_stem()
        .map_or_else(|| "config".into(), |stem| stem.to_string_lossy());
    directory.join(format!("{stem}.{tail}"))
}

fn unix_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::config::{Edge, LogLevel, StackSettings, ThemeMode};
    use crate::model::dock_item::{FolderOpenMode, IconSource, ItemId, ItemTarget};

    #[test]
    fn the_config_folder_is_the_absolute_parent_of_the_file() {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("config.json");
        assert_eq!(folder(&file), directory.path());
        let relative = folder(Path::new("config.json"));
        assert!(relative.is_absolute());
        assert_eq!(relative, std::env::current_dir().unwrap());
    }

    #[test]
    fn saving_is_refused_only_after_an_unreadable_file_or_a_failed_backup() {
        let outcome = |issues| LoadOutcome {
            config: Config::default(),
            issues,
            backup: None,
            should_save: false,
        };
        let error = || "denied".to_owned();
        assert!(outcome(vec![LoadIssue::Missing]).saving_allowed());
        assert!(outcome(vec![LoadIssue::Unparseable { error: error() }]).saving_allowed());
        assert!(!outcome(vec![LoadIssue::Unreadable { error: error() }]).saving_allowed());
        assert!(!outcome(vec![LoadIssue::BackupFailed { error: error() }]).saving_allowed());
    }

    fn config_in(directory: &tempfile::TempDir) -> PathBuf {
        directory.path().join("config.json")
    }

    fn backups(directory: &tempfile::TempDir) -> Vec<PathBuf> {
        let mut found: Vec<PathBuf> = fs::read_dir(directory.path())
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.to_string_lossy().contains(".invalid-"))
            .collect();
        found.sort();
        found
    }

    #[test]
    fn a_missing_file_yields_defaults_and_asks_to_be_created() {
        let directory = tempfile::tempdir().unwrap();
        let outcome = load(&config_in(&directory));
        assert_eq!(outcome.config, Config::default());
        assert_eq!(outcome.issues, vec![LoadIssue::Missing]);
        assert!(outcome.should_save);
        assert_eq!(outcome.backup, None);
    }

    #[test]
    fn a_saved_config_loads_back_unchanged() {
        let directory = tempfile::tempdir().unwrap();
        let path = config_in(&directory);
        let mut config = Config {
            log_level: LogLevel::Debug,
            ..Config::default()
        };
        config.dock.edge = Edge::Left;
        config.items.truncate(2);
        save(&path, &config).unwrap();

        let outcome = load(&path);
        assert_eq!(outcome.config, config);
        assert!(outcome.issues.is_empty());
        assert!(!outcome.should_save);
        assert!(backups(&directory).is_empty());
    }

    #[test]
    fn a_config_written_before_name_lines_existed_loads_unchanged_with_one_line() {
        let directory = tempfile::tempdir().unwrap();
        let path = config_in(&directory);
        fs::write(
            &path,
            r#"{ "version": 1, "stack": { "max_items": 40, "show_hidden": true }, "items": [] }"#,
        )
        .unwrap();

        let outcome = load(&path);
        assert_eq!(
            outcome.config.stack,
            StackSettings {
                max_items: 40,
                show_hidden: true,
                name_lines: 1
            }
        );
        assert!(outcome.issues.is_empty());
        assert!(!outcome.should_save);
        assert!(backups(&directory).is_empty());
    }

    #[test]
    fn a_config_written_before_themes_existed_loads_unchanged_following_the_system() {
        let directory = tempfile::tempdir().unwrap();
        let path = config_in(&directory);
        fs::write(
            &path,
            r#"{ "version": 1, "log_level": "info", "dock": { "edge": "top" }, "items": [] }"#,
        )
        .unwrap();

        let outcome = load(&path);
        assert_eq!(outcome.config.theme, ThemeMode::System);
        assert_eq!(outcome.config.dock.edge, Edge::Top);
        assert!(outcome.issues.is_empty());
        assert!(!outcome.should_save);
        assert!(backups(&directory).is_empty());
    }

    #[test]
    fn a_saved_theme_is_written_and_loads_back() {
        let directory = tempfile::tempdir().unwrap();
        let path = config_in(&directory);
        let mut config = Config::default();
        config.items.truncate(1);
        config.theme = ThemeMode::Dark;
        save(&path, &config).unwrap();

        assert!(
            fs::read_to_string(&path)
                .unwrap()
                .contains("\"theme\": \"dark\"")
        );
        let outcome = load(&path);
        assert_eq!(outcome.config, config);
        assert!(outcome.issues.is_empty());
    }

    #[test]
    fn an_unknown_theme_is_reset_alone_and_the_original_is_kept() {
        let directory = tempfile::tempdir().unwrap();
        let path = config_in(&directory);
        let original = r#"{ "theme": "sepia", "dock": { "edge": "right" }, "items": [] }"#;
        fs::write(&path, original).unwrap();

        let outcome = load(&path);
        assert_eq!(outcome.config.theme, ThemeMode::System);
        assert_eq!(outcome.config.dock.edge, Edge::Right);
        assert!(matches!(
            outcome.issues.as_slice(),
            [LoadIssue::SectionReset {
                section: "theme",
                ..
            }]
        ));
        assert!(outcome.should_save);
        assert_eq!(
            fs::read_to_string(outcome.backup.unwrap()).unwrap(),
            original
        );
    }

    #[test]
    fn a_file_holding_only_a_theme_is_a_config_and_an_unknown_theme_is_rejected_on_import() {
        let imported = import_text(r#"{ "theme": "light" }"#).unwrap();
        assert_eq!(imported.config.theme, ThemeMode::Light);
        assert!(imported.adjusted.is_empty());

        let error = rejected(r#"{ "theme": "sepia", "items": [] }"#);
        assert!(matches!(
            &error,
            ImportError::Invalid { problems }
                if matches!(problems.as_slice(), [LoadIssue::SectionReset { section: "theme", .. }])
        ));
    }

    #[test]
    fn a_config_written_before_frames_existed_loads_unchanged_and_unframed() {
        let directory = tempfile::tempdir().unwrap();
        let path = config_in(&directory);
        fs::write(
            &path,
            r#"{ "version": 1, "dock": { "edge": "top", "icon_size": 40 }, "items": [] }"#,
        )
        .unwrap();

        let outcome = load(&path);
        assert!(!outcome.config.dock.framed);
        assert_eq!(outcome.config.dock.edge, Edge::Top);
        assert_eq!(outcome.config.dock.icon_size, 40);
        assert!(outcome.issues.is_empty());
        assert!(!outcome.should_save);
        assert!(backups(&directory).is_empty());
    }

    #[test]
    fn a_saved_frame_is_written_and_loads_back() {
        let directory = tempfile::tempdir().unwrap();
        let path = config_in(&directory);
        let mut config = Config::default();
        config.items.truncate(1);
        config.dock.framed = true;
        save(&path, &config).unwrap();

        assert!(
            fs::read_to_string(&path)
                .unwrap()
                .contains("\"framed\": true")
        );
        let outcome = load(&path);
        assert_eq!(outcome.config, config);
        assert!(outcome.issues.is_empty());
    }

    #[test]
    fn a_saved_name_line_count_is_written_and_loads_back() {
        let directory = tempfile::tempdir().unwrap();
        let path = config_in(&directory);
        let mut config = Config::default();
        config.items.truncate(1);
        config.stack.name_lines = 4;
        save(&path, &config).unwrap();

        assert!(
            fs::read_to_string(&path)
                .unwrap()
                .contains("\"name_lines\": 4")
        );
        assert_eq!(load(&path).config.stack.name_lines, 4);
    }

    #[test]
    fn items_still_waiting_for_a_target_are_not_saved_and_do_not_disturb_the_next_load() {
        let directory = tempfile::tempdir().unwrap();
        let path = config_in(&directory);
        let mut config = Config::default();
        config.items.truncate(2);
        let kept = config.clone();
        config.add_item(DockItem::new(
            ItemId(0),
            "New program",
            ItemTarget::executable(""),
        ));
        config.add_item(DockItem::new(
            ItemId(0),
            "New folder",
            ItemTarget::Folder {
                path: String::new(),
                open_as: FolderOpenMode::Stack,
            },
        ));
        save(&path, &config).unwrap();

        let outcome = load(&path);
        assert_eq!(outcome.config, kept);
        assert!(outcome.issues.is_empty());
        assert!(backups(&directory).is_empty());
        assert_eq!(config.items.len(), 4);
    }

    #[test]
    fn saving_creates_the_directory_and_leaves_no_temporary_file() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("nested").join("config.json");
        save(&path, &Config::default()).unwrap();
        save(&path, &Config::default()).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.ends_with('\n'));
        assert!(!path.with_extension("json.tmp").exists());
        assert_eq!(
            serde_json::from_str::<Config>(&text).unwrap(),
            Config::default()
        );
    }

    #[test]
    fn unparseable_json_is_moved_aside_and_defaults_are_used() {
        let directory = tempfile::tempdir().unwrap();
        let path = config_in(&directory);
        fs::write(&path, "{ this is not json").unwrap();

        let outcome = load(&path);
        assert_eq!(outcome.config, Config::default());
        assert!(matches!(
            outcome.issues.as_slice(),
            [LoadIssue::Unparseable { .. }]
        ));
        assert!(outcome.should_save);
        assert!(!path.exists());
        let backup = outcome.backup.unwrap();
        assert_eq!(fs::read_to_string(backup).unwrap(), "{ this is not json");
    }

    #[test]
    fn json_that_is_not_an_object_counts_as_unparseable() {
        let directory = tempfile::tempdir().unwrap();
        let path = config_in(&directory);
        fs::write(&path, "[1, 2, 3]").unwrap();
        let outcome = load(&path);
        assert!(matches!(
            outcome.issues.as_slice(),
            [LoadIssue::Unparseable { .. }]
        ));
        assert_eq!(backups(&directory).len(), 1);
    }

    #[test]
    fn bad_items_are_skipped_and_the_original_is_copied_aside() {
        let directory = tempfile::tempdir().unwrap();
        let path = config_in(&directory);
        let original = r#"{ "items": [
            { "id": 1, "label": "Notepad", "target": { "kind": "executable", "path": "notepad.exe" } },
            { "id": 2, "label": "Teleporter", "target": { "kind": "teleporter", "path": "x" } },
            { "id": 3, "label": "No path", "target": { "kind": "file" } }
        ] }"#;
        fs::write(&path, original).unwrap();

        let outcome = load(&path);
        assert_eq!(outcome.config.items.len(), 1);
        assert_eq!(outcome.config.items[0].id, ItemId(1));
        let skipped: Vec<usize> = outcome
            .issues
            .iter()
            .filter_map(|issue| match issue {
                LoadIssue::ItemSkipped { index, .. } => Some(*index),
                _ => None,
            })
            .collect();
        assert_eq!(skipped, vec![1, 2]);
        assert!(outcome.should_save);
        assert!(path.exists());
        assert_eq!(
            fs::read_to_string(outcome.backup.unwrap()).unwrap(),
            original
        );
    }

    #[test]
    fn a_bad_section_is_reset_while_the_rest_is_kept() {
        let directory = tempfile::tempdir().unwrap();
        let path = config_in(&directory);
        fs::write(
            &path,
            r#"{ "log_level": "debug", "dock": { "edge": "sideways" },
                 "items": [ { "id": 7, "target": { "kind": "executable", "path": "a.exe" } } ] }"#,
        )
        .unwrap();

        let outcome = load(&path);
        assert_eq!(outcome.config.log_level, LogLevel::Debug);
        assert_eq!(outcome.config.dock, Config::default().dock);
        assert_eq!(
            outcome.config.items[0].target,
            ItemTarget::executable("a.exe")
        );
        assert!(matches!(
            outcome.issues.as_slice(),
            [LoadIssue::SectionReset {
                section: "dock",
                ..
            }]
        ));
        assert!(outcome.backup.is_some());
    }

    #[test]
    fn out_of_range_values_are_reported_and_saved_normalized() {
        let directory = tempfile::tempdir().unwrap();
        let path = config_in(&directory);
        fs::write(&path, r#"{ "dock": { "icon_size": 2 }, "items": [] }"#).unwrap();

        let outcome = load(&path);
        assert_eq!(outcome.config.dock.icon_size, 16);
        assert!(matches!(
            outcome.issues.as_slice(),
            [LoadIssue::Adjusted(ConfigIssue::Clamped {
                field: "dock.icon_size",
                ..
            })]
        ));
        assert!(outcome.should_save);
        assert!(outcome.backup.is_some());
    }

    const QUOTED_PATHS: &str = r#"{ "items": [
        { "id": 1, "label": "App",
          "target": { "kind": "executable", "path": "\"C:\\Program Files\\App\\app.exe\"",
                      "args": "\"C:\\data file.txt\"", "working_dir": "\"C:\\Program Files\\App\"" },
          "icon": { "kind": "custom", "path": "\"C:\\my icons\\app.ico\"" } },
        { "id": 2, "label": "Photos",
          "target": { "kind": "folder", "path": " \"D:\\Photos 2026\" " } }
    ] }"#;

    fn assert_verbatim_paths(config: &Config) {
        assert_eq!(
            config.items[0].target,
            ItemTarget::Executable {
                path: "\"C:\\Program Files\\App\\app.exe\"".to_owned(),
                args: Some("\"C:\\data file.txt\"".to_owned()),
                working_dir: Some("\"C:\\Program Files\\App\"".to_owned()),
                run_as_admin: false,
            }
        );
        assert_eq!(
            config.items[0].icon,
            IconSource::Custom {
                path: "\"C:\\my icons\\app.ico\"".to_owned()
            }
        );
        assert_eq!(
            config.items[1].target,
            ItemTarget::Folder {
                path: " \"D:\\Photos 2026\" ".to_owned(),
                open_as: FolderOpenMode::Stack
            }
        );
    }

    #[test]
    fn a_config_with_quoted_paths_loads_and_saves_them_verbatim() {
        let directory = tempfile::tempdir().unwrap();
        let path = config_in(&directory);
        fs::write(&path, QUOTED_PATHS).unwrap();

        let outcome = load(&path);
        assert!(outcome.issues.is_empty());
        assert!(outcome.backup.is_none());
        assert!(!outcome.should_save);
        assert_verbatim_paths(&outcome.config);
        assert!(backups(&directory).is_empty());

        save(&path, &outcome.config).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        for stored in [
            r#""path": "\"C:\\Program Files\\App\\app.exe\"""#,
            r#""args": "\"C:\\data file.txt\"""#,
            r#""working_dir": "\"C:\\Program Files\\App\"""#,
            r#""path": "\"C:\\my icons\\app.ico\"""#,
            r#""path": " \"D:\\Photos 2026\" ""#,
        ] {
            assert!(text.contains(stored), "{stored} in {text}");
        }
        assert_verbatim_paths(&load(&path).config);
    }

    #[test]
    fn an_imported_config_with_quoted_paths_keeps_them_without_adjustments() {
        let imported = import_text(QUOTED_PATHS).unwrap();
        assert!(imported.adjusted.is_empty());
        assert_verbatim_paths(&imported.config);
    }

    #[test]
    fn quoted_paths_survive_an_export_and_an_import_verbatim() {
        let directory = tempfile::tempdir().unwrap();
        let exported = directory.path().join("exported.json");
        let config = import_text(QUOTED_PATHS).unwrap().config;
        save(&exported, &config).unwrap();

        let imported = import(&exported).unwrap();
        assert!(imported.adjusted.is_empty());
        assert_eq!(imported.config, config);
        assert_verbatim_paths(&imported.config);
    }

    #[test]
    fn a_target_of_only_quotes_is_left_out_of_the_saved_file_like_a_blank_one() {
        let directory = tempfile::tempdir().unwrap();
        let path = config_in(&directory);
        let mut config = Config::default();
        config.items.truncate(1);
        for typed in ["\"\"", " \"  \" ", "  "] {
            config.add_item(DockItem::new(
                ItemId(0),
                "Blank",
                ItemTarget::executable(typed),
            ));
        }
        save(&path, &config).unwrap();

        let text = fs::read_to_string(&path).unwrap();
        assert!(!text.contains("Blank"), "{text}");
        assert_eq!(load(&path).config.items.len(), 1);
    }

    #[test]
    fn an_unreadable_path_is_never_overwritten() {
        let directory = tempfile::tempdir().unwrap();
        let path = config_in(&directory);
        fs::create_dir(&path).unwrap();
        let outcome = load(&path);
        assert!(matches!(
            outcome.issues.as_slice(),
            [LoadIssue::Unreadable { .. }]
        ));
        assert!(!outcome.should_save);
        assert_eq!(outcome.config, Config::default());
    }

    #[test]
    fn backup_names_never_collide() {
        let directory = tempfile::tempdir().unwrap();
        let path = config_in(&directory);
        let first = backup_path(&path, 42);
        assert!(first.ends_with("config.invalid-42.json"));
        fs::write(&first, "x").unwrap();
        let second = backup_path(&path, 42);
        assert!(second.ends_with("config.invalid-42-1.json"));
    }

    fn rejected(text: &str) -> ImportError {
        import_text(text).expect_err(text)
    }

    #[test]
    fn a_complete_file_is_imported_unchanged() {
        let mut config = Config {
            log_level: LogLevel::Debug,
            ..Config::default()
        };
        config.dock.edge = Edge::Right;
        config.dock.icon_size = 64;
        config.stack.show_hidden = true;
        config.stack.name_lines = 3;
        let text = serde_json::to_string_pretty(&config).unwrap();
        let imported = import_text(&text).unwrap();
        assert_eq!(imported.config, config);
        assert!(imported.adjusted.is_empty());
    }

    #[test]
    fn a_file_exported_before_name_lines_existed_imports_with_one_line_and_no_adjustment() {
        let imported = import_text(
            r#"{ "version": 1, "log_level": "info",
                 "stack": { "max_items": 60, "show_hidden": false }, "items": [] }"#,
        )
        .unwrap();
        assert_eq!(imported.config.stack.name_lines, 1);
        assert!(imported.adjusted.is_empty());

        let without_stack = import_text(r#"{ "dock": { "edge": "top" }, "items": [] }"#).unwrap();
        assert_eq!(without_stack.config.stack, StackSettings::default());
        assert!(without_stack.adjusted.is_empty());
    }

    #[test]
    fn an_out_of_range_name_line_count_is_clamped_and_counted_on_import() {
        for (typed, used) in [(0, 1), (6, 5), (4_000_000, 5)] {
            let imported = import_text(&format!(
                r#"{{ "stack": {{ "name_lines": {typed} }}, "items": [] }}"#
            ))
            .unwrap();
            assert_eq!(imported.config.stack.name_lines, used, "typed {typed}");
            assert_eq!(
                imported.adjusted,
                vec![ConfigIssue::Clamped {
                    field: "stack.name_lines",
                    found: typed,
                    used: i64::from(used)
                }]
            );
        }
        for wrong in ["\"three\"", "-2", "2.5", "null"] {
            let rejected = import_text(&format!(
                r#"{{ "stack": {{ "name_lines": {wrong} }}, "items": [] }}"#
            ))
            .expect_err(wrong);
            assert!(
                matches!(&rejected, ImportError::Invalid { problems }
                    if matches!(problems.as_slice(), [LoadIssue::SectionReset { section: "stack", .. }])),
                "{wrong}"
            );
        }
    }

    #[test]
    fn exporting_then_importing_keeps_the_name_lines() {
        let directory = tempfile::tempdir().unwrap();
        let exported = directory.path().join("exported.json");
        let mut config = Config::default();
        config.stack.name_lines = 5;
        save(&exported, &config).unwrap();
        let imported = import(&exported).unwrap();
        assert_eq!(imported.config.stack.name_lines, 5);
        assert!(imported.adjusted.is_empty());
    }

    #[test]
    fn export_then_import_gives_back_the_same_config() {
        let directory = tempfile::tempdir().unwrap();
        let exported = directory.path().join("exported.json");
        let mut config = Config::default();
        config.dock.alignment = crate::model::config::Alignment::End;
        config.dock.offset = -40;
        config.add_item(DockItem::separator(ItemId(0)));
        config.add_item(DockItem::new(
            ItemId(0),
            "Notes",
            ItemTarget::File {
                path: "C:\\Notes\\todo.txt".to_owned(),
            },
        ));
        save(&exported, &config).unwrap();

        let imported = import(&exported).unwrap();
        assert_eq!(imported.config, config);
        assert!(imported.adjusted.is_empty());
    }

    #[test]
    fn an_export_is_byte_for_byte_what_the_normal_save_writes() {
        let directory = tempfile::tempdir().unwrap();
        let live = config_in(&directory);
        let exported = directory.path().join("somewhere").join("backup.json");
        let mut config = Config::default();
        config.items.truncate(2);
        config.add_item(DockItem::new(
            ItemId(0),
            "New program",
            ItemTarget::executable(""),
        ));
        save(&live, &config).unwrap();
        save(&exported, &config).unwrap();

        let text = fs::read_to_string(&exported).unwrap();
        assert_eq!(text, fs::read_to_string(&live).unwrap());
        assert!(text.ends_with('\n'));
        assert!(!text.contains("New program"));
        assert!(!exported.with_extension("json.tmp").exists());
    }

    #[test]
    fn the_backup_before_an_import_sits_next_to_the_config_and_is_replaced_each_time() {
        let directory = tempfile::tempdir().unwrap();
        let live = config_in(&directory);
        let mut config = Config::default();
        let first = backup_before_import(&live, &config).unwrap();
        assert_eq!(first, directory.path().join("config.before-import.json"));
        assert_eq!(first, before_import_path(&live));
        assert_eq!(import(&first).unwrap().config, config);

        config.dock.edge = Edge::Top;
        let second = backup_before_import(&live, &config).unwrap();
        assert_eq!(second, first);
        assert_eq!(import(&second).unwrap().config.dock.edge, Edge::Top);
        assert!(backups(&directory).is_empty());
    }

    #[test]
    fn malformed_json_is_rejected() {
        for text in [
            "{ this is not json",
            "",
            "{\"dock\": ",
            "[1, 2, 3]",
            "42",
            "null",
        ] {
            assert!(
                matches!(rejected(text), ImportError::Unparseable { .. }),
                "{text}"
            );
        }
    }

    #[test]
    fn a_file_missing_from_disk_is_reported_as_unreadable() {
        let directory = tempfile::tempdir().unwrap();
        let error = import(&directory.path().join("nothing.json")).unwrap_err();
        assert!(matches!(error, ImportError::Unreadable { .. }));
        let error = import(directory.path()).unwrap_err();
        assert!(matches!(error, ImportError::Unreadable { .. }));
    }

    #[test]
    fn an_object_without_any_known_section_is_not_a_config() {
        for text in ["{}", r#"{ "name": "package", "scripts": {} }"#] {
            assert_eq!(rejected(text), ImportError::NotAConfig, "{text}");
        }
    }

    #[test]
    fn values_of_the_wrong_type_reject_the_file_instead_of_resetting_them() {
        let dock = rejected(r#"{ "dock": { "edge": "sideways" }, "items": [] }"#);
        assert!(matches!(
            &dock,
            ImportError::Invalid { problems }
                if matches!(problems.as_slice(), [LoadIssue::SectionReset { section: "dock", .. }])
        ));
        assert!(
            dock.to_string()
                .starts_with("The \"dock\" section is not valid")
        );

        let version = rejected(r#"{ "version": "one" }"#);
        assert!(matches!(
            &version,
            ImportError::Invalid { problems }
                if matches!(problems.as_slice(), [LoadIssue::SectionReset { section: "version", .. }])
        ));

        let items = rejected(
            r#"{ "items": [
                { "id": 1, "target": { "kind": "executable", "path": "a.exe" } },
                { "id": 2, "target": { "kind": "teleporter", "path": "x" } },
                { "id": 3, "target": { "kind": "file" } }
            ] }"#,
        );
        assert!(matches!(
            &items,
            ImportError::Invalid { problems }
                if matches!(problems.as_slice(), [
                    LoadIssue::ItemSkipped { index: 1, .. },
                    LoadIssue::ItemSkipped { index: 2, .. }
                ])
        ));
        let message = items.to_string();
        assert!(message.starts_with("Item 2 is not valid"), "{message}");
        assert!(message.ends_with("(and 1 more problem)"), "{message}");

        assert!(matches!(
            rejected(r#"{ "items": 5 }"#),
            ImportError::Unparseable { .. }
        ));
    }

    #[test]
    fn a_newer_schema_version_is_rejected_and_an_older_one_is_normalized() {
        assert_eq!(
            rejected(r#"{ "version": 2, "items": [] }"#),
            ImportError::NewerVersion { found: 2 }
        );
        assert!(
            rejected(r#"{ "version": 2, "items": [] }"#)
                .to_string()
                .contains("newer version of RustDock")
        );

        let imported = import_text(r#"{ "version": 0, "items": [] }"#).unwrap();
        assert_eq!(imported.config.version, CONFIG_VERSION);
        assert_eq!(
            imported.adjusted,
            vec![ConfigIssue::UnsupportedVersion { found: 0 }]
        );

        let current = import_text(&format!(r#"{{ "version": {CONFIG_VERSION} }}"#)).unwrap();
        assert!(current.adjusted.is_empty());
    }

    #[test]
    fn items_without_a_target_are_dropped_and_counted() {
        let imported = import_text(
            r#"{ "items": [
                { "id": 1, "label": "Kept", "target": { "kind": "executable", "path": "a.exe" } },
                { "id": 2, "label": "Blank", "target": { "kind": "executable", "path": "  " } },
                { "id": 3, "label": "Empty folder", "target": { "kind": "folder", "path": "" } },
                { "id": 4, "label": "Bar", "target": { "kind": "separator" } }
            ] }"#,
        )
        .unwrap();
        let ids: Vec<ItemId> = imported.config.items.iter().map(|item| item.id).collect();
        assert_eq!(ids, vec![ItemId(1), ItemId(4)]);
        assert_eq!(
            imported.adjusted,
            vec![
                ConfigIssue::MissingTarget { id: ItemId(2) },
                ConfigIssue::MissingTarget { id: ItemId(3) },
            ]
        );
    }

    #[test]
    fn out_of_range_numbers_are_clamped_like_at_startup() {
        let imported = import_text(
            r#"{ "dock": { "icon_size": 2, "margin": 99999, "trigger_thickness": 0 },
                 "stack": { "max_items": 1000000 }, "items": [] }"#,
        )
        .unwrap();
        let dock = &imported.config.dock;
        assert_eq!(dock.icon_size, 16);
        assert_eq!(dock.margin, 4096);
        assert_eq!(dock.trigger_thickness, 1);
        assert_eq!(imported.config.stack.max_items, 5000);
        assert_eq!(imported.adjusted.len(), 4);
    }

    #[test]
    fn unknown_fields_are_ignored_and_missing_ones_take_their_defaults() {
        let imported = import_text(
            r#"{ "skin": "mauve", "dock": { "edge": "left", "glow": true },
                 "items": [ { "id": 9, "label": "A", "color": "red",
                              "target": { "kind": "file", "path": "C:\\a.txt", "extra": 1 } } ] }"#,
        )
        .unwrap();
        assert!(imported.adjusted.is_empty());
        let config = imported.config;
        assert_eq!(config.dock.edge, Edge::Left);
        assert_eq!(config.dock.icon_size, Config::default().dock.icon_size);
        assert_eq!(config.stack, Config::default().stack);
        assert_eq!(config.items.len(), 1);
        assert_eq!(config.items[0].id, ItemId(9));
    }

    #[test]
    fn the_documented_example_imports_without_adjustments() {
        let text = r#"{
          "version": 1, "log_level": "info",
          "dock": { "monitor": { "device_path": "\\\\?\\DISPLAY#BNQ78E5#1", "name": "BenQ" },
                    "edge": "bottom", "behavior": "auto_hide", "labels": "never" },
          "stack": { "max_items": 60, "show_hidden": false },
          "items": [ { "id": 1, "label": "Task Manager",
                       "target": { "kind": "executable", "path": "Taskmgr.exe" } } ]
        }"#;
        let imported = import_text(text).unwrap();
        assert!(imported.adjusted.is_empty());
        assert_eq!(
            imported.config.dock.monitor.unwrap().device_path,
            "\\\\?\\DISPLAY#BNQ78E5#1"
        );
    }

    #[test]
    fn an_importable_file_gives_the_config_the_startup_load_would_use() {
        let directory = tempfile::tempdir().unwrap();
        let path = config_in(&directory);
        fs::write(
            &path,
            r#"{ "version": 0, "extra": 1, "dock": { "icon_size": 9000, "edge": "top" },
                 "items": [
                   { "id": 5, "target": { "kind": "executable", "path": "a.exe" } },
                   { "id": 5, "target": { "kind": "file", "path": "b.txt" } },
                   { "id": 6, "target": { "kind": "file", "path": "" } },
                   { "id": 7, "icon": { "kind": "custom", "path": " " },
                     "target": { "kind": "folder", "path": "C:\\Data" } }
                 ] }"#,
        )
        .unwrap();
        let loaded = load(&path);
        let imported = import(&path).unwrap();
        assert_eq!(imported.config, loaded.config);
        let adjusted: Vec<LoadIssue> = imported
            .adjusted
            .into_iter()
            .map(LoadIssue::Adjusted)
            .collect();
        assert_eq!(adjusted, loaded.issues);
        assert_eq!(adjusted.len(), 5);
    }

    #[test]
    fn a_rejected_import_creates_no_files_and_leaves_the_source_alone() {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("chosen.json");
        fs::write(&source, "{ this is not json").unwrap();
        assert!(import(&source).is_err());
        assert_eq!(fs::read_to_string(&source).unwrap(), "{ this is not json");
        assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 1);
    }
}
