use std::cmp::Ordering;
use std::fmt;
use std::fs;
use std::io;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};

use crate::model::config::StackSettings;

const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
const FILE_ATTRIBUTE_SYSTEM: u32 = 0x4;
const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderEntry {
    pub name: String,
    pub path: PathBuf,
    pub is_folder: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderListing {
    pub entries: Vec<FolderEntry>,
    pub total: usize,
}

impl FolderListing {
    pub fn overflow(&self) -> usize {
        self.total - self.entries.len()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FolderError {
    NotFound,
    AccessDenied,
    NotAFolder,
    Unreachable,
    Unreadable(String),
}

impl fmt::Display for FolderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound => f.write_str("This folder no longer exists."),
            Self::AccessDenied => f.write_str("Access to this folder is denied."),
            Self::NotAFolder => f.write_str("This location is not a folder."),
            Self::Unreachable => f.write_str("This location is not responding."),
            Self::Unreadable(reason) => write!(f, "This folder cannot be read: {reason}"),
        }
    }
}

#[cfg(test)]
pub fn list(
    folder: &Path,
    settings: &StackSettings,
    compare: &dyn Fn(&str, &str) -> Ordering,
    display_name: &dyn Fn(&Path) -> Option<String>,
) -> Result<FolderListing, FolderError> {
    let entries = gather(folder, settings.show_hidden)?;
    Ok(arrange(entries, settings, compare, display_name))
}

// The part that touches the file system, kept free of borrowed callbacks so it can run on a
// worker thread when the folder lives on a network share.
pub fn gather(folder: &Path, show_hidden: bool) -> Result<Vec<FolderEntry>, FolderError> {
    let reader = fs::read_dir(folder).map_err(|error| classify(folder, &error))?;
    let mut entries = Vec::new();
    for entry in reader.flatten() {
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        let attributes = metadata.file_attributes();
        if !show_hidden && attributes & (FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM) != 0 {
            continue;
        }
        entries.push(FolderEntry {
            name: entry.file_name().to_string_lossy().into_owned(),
            path: entry.path(),
            is_folder: attributes & FILE_ATTRIBUTE_DIRECTORY != 0,
        });
    }
    Ok(entries)
}

pub fn arrange(
    mut entries: Vec<FolderEntry>,
    settings: &StackSettings,
    compare: &dyn Fn(&str, &str) -> Ordering,
    display_name: &dyn Fn(&Path) -> Option<String>,
) -> FolderListing {
    let order = |a: &FolderEntry, b: &FolderEntry| {
        b.is_folder
            .cmp(&a.is_folder)
            .then_with(|| compare(&a.name, &b.name))
    };
    let total = entries.len();
    let shown = settings.max_items as usize;
    if total > shown {
        entries.select_nth_unstable_by(shown, order);
        entries.truncate(shown);
    }
    entries.sort_by(order);
    for entry in &mut entries {
        if let Some(name) = display_name(&entry.path).filter(|name| !name.is_empty()) {
            entry.name = name;
        }
    }
    FolderListing { entries, total }
}

fn classify(folder: &Path, error: &io::Error) -> FolderError {
    match error.kind() {
        io::ErrorKind::NotFound => FolderError::NotFound,
        io::ErrorKind::PermissionDenied => FolderError::AccessDenied,
        io::ErrorKind::NotADirectory => FolderError::NotAFolder,
        _ if folder.is_file() => FolderError::NotAFolder,
        _ => FolderError::Unreadable(error.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use std::fs::OpenOptions;
    use std::os::windows::fs::OpenOptionsExt;

    use super::*;
    use crate::platform::windows::shell::compare_logical;

    fn no_display_name(_: &Path) -> Option<String> {
        None
    }

    fn settings(max_items: u32, show_hidden: bool) -> StackSettings {
        StackSettings {
            max_items,
            show_hidden,
            ..StackSettings::default()
        }
    }

    fn names(listing: &FolderListing) -> Vec<&str> {
        listing
            .entries
            .iter()
            .map(|entry| entry.name.as_str())
            .collect()
    }

    fn touch(folder: &Path, name: &str) {
        fs::write(folder.join(name), "x").unwrap();
    }

    fn touch_with_attributes(folder: &Path, name: &str, attributes: u32) {
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .attributes(attributes)
            .open(folder.join(name))
            .unwrap();
    }

    #[test]
    fn folders_come_first_then_natural_order() {
        let folder = tempfile::tempdir().unwrap();
        for name in ["file10.txt", "file2.txt", "File1.txt"] {
            touch(folder.path(), name);
        }
        for name in ["zeta", "Alpha"] {
            fs::create_dir(folder.path().join(name)).unwrap();
        }
        let listing = list(
            folder.path(),
            &settings(60, false),
            &compare_logical,
            &no_display_name,
        )
        .unwrap();
        assert_eq!(
            names(&listing),
            vec!["Alpha", "zeta", "File1.txt", "file2.txt", "file10.txt"]
        );
        assert!(listing.entries[0].is_folder && !listing.entries[2].is_folder);
        assert_eq!(listing.entries[2].path, folder.path().join("File1.txt"));
        assert_eq!(listing.overflow(), 0);
    }

    #[test]
    fn hidden_and_system_entries_are_skipped_unless_requested() {
        let folder = tempfile::tempdir().unwrap();
        touch(folder.path(), "visible.txt");
        touch_with_attributes(folder.path(), "hidden.txt", FILE_ATTRIBUTE_HIDDEN);
        touch_with_attributes(folder.path(), "system.dat", FILE_ATTRIBUTE_SYSTEM);
        let hidden = list(
            folder.path(),
            &settings(60, false),
            &compare_logical,
            &no_display_name,
        )
        .unwrap();
        assert_eq!(names(&hidden), vec!["visible.txt"]);
        assert_eq!(hidden.total, 1);
        let shown = list(
            folder.path(),
            &settings(60, true),
            &compare_logical,
            &no_display_name,
        )
        .unwrap();
        assert_eq!(
            names(&shown),
            vec!["hidden.txt", "system.dat", "visible.txt"]
        );
    }

    #[test]
    fn the_list_is_capped_and_counts_the_overflow() {
        let folder = tempfile::tempdir().unwrap();
        for index in 1..=12 {
            touch(folder.path(), &format!("item{index}.txt"));
        }
        fs::create_dir(folder.path().join("sub")).unwrap();
        let listing = list(
            folder.path(),
            &settings(8, false),
            &compare_logical,
            &no_display_name,
        )
        .unwrap();
        assert_eq!(
            names(&listing),
            vec![
                "sub",
                "item1.txt",
                "item2.txt",
                "item3.txt",
                "item4.txt",
                "item5.txt",
                "item6.txt",
                "item7.txt"
            ]
        );
        assert_eq!(listing.total, 13);
        assert_eq!(listing.overflow(), 5);
    }

    #[test]
    fn display_names_replace_file_names_only_when_present() {
        let folder = tempfile::tempdir().unwrap();
        touch(folder.path(), "report.txt");
        touch(folder.path(), "notes.txt");
        let display = |path: &Path| {
            (path.file_name()? == "report.txt").then(|| "Quarterly report".to_owned())
        };
        let listing = list(
            folder.path(),
            &settings(60, false),
            &compare_logical,
            &display,
        )
        .unwrap();
        assert_eq!(names(&listing), vec!["notes.txt", "Quarterly report"]);
    }

    #[test]
    fn gathering_and_arranging_give_the_same_result_as_listing() {
        let folder = tempfile::tempdir().unwrap();
        for name in ["b.txt", "a.txt", "c.txt"] {
            touch(folder.path(), name);
        }
        fs::create_dir(folder.path().join("sub")).unwrap();
        let gathered = gather(folder.path(), false).unwrap();
        assert_eq!(gathered.len(), 4);
        let arranged = arrange(
            gathered,
            &settings(60, false),
            &compare_logical,
            &no_display_name,
        );
        let listed = list(
            folder.path(),
            &settings(60, false),
            &compare_logical,
            &no_display_name,
        )
        .unwrap();
        assert_eq!(arranged, listed);
        assert_eq!(names(&listed), vec!["sub", "a.txt", "b.txt", "c.txt"]);
    }

    #[test]
    fn an_unreachable_location_has_its_own_message() {
        assert_eq!(
            FolderError::Unreachable.to_string(),
            "This location is not responding."
        );
    }

    #[test]
    fn an_empty_folder_lists_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let listing = list(
            folder.path(),
            &settings(60, false),
            &compare_logical,
            &no_display_name,
        )
        .unwrap();
        assert!(listing.entries.is_empty());
        assert_eq!(listing.total, 0);
    }

    #[test]
    fn missing_folders_and_files_are_reported() {
        let folder = tempfile::tempdir().unwrap();
        touch(folder.path(), "plain.txt");
        let missing = list(
            &folder.path().join("gone"),
            &settings(60, false),
            &compare_logical,
            &no_display_name,
        );
        assert_eq!(missing, Err(FolderError::NotFound));
        let file = list(
            &folder.path().join("plain.txt"),
            &settings(60, false),
            &compare_logical,
            &no_display_name,
        );
        assert_eq!(file, Err(FolderError::NotAFolder));
        assert_eq!(
            FolderError::AccessDenied.to_string(),
            "Access to this folder is denied."
        );
    }

    #[test]
    #[ignore = "needs a Windows system drive"]
    fn system_volume_information_is_access_denied() {
        let result = list(
            Path::new("C:\\System Volume Information"),
            &settings(60, false),
            &compare_logical,
            &no_display_name,
        );
        assert_eq!(result, Err(FolderError::AccessDenied));
    }
}
