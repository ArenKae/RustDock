use std::collections::HashMap;
use std::hash::Hash;

use super::reachability::Presence;
use crate::model::dock_item::{DockItem, IconSource, ItemTarget, unquote_path};

const PER_FILE_ICON_EXTENSIONS: [&str; 9] = [
    "exe",
    "lnk",
    "ico",
    "url",
    "scr",
    "cur",
    "ani",
    "msi",
    "appref-ms",
];

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum IconKey {
    Path(String),
    Type(String),
    Custom(String),
    Missing,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IconLoad {
    ShellItem(String),
    IconFile(String),
    ImageFile(String),
    RecycleBinStock { full: bool },
    Placeholder,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IconRequest {
    pub key: IconKey,
    pub load: IconLoad,
    pub target_missing: bool,
}

fn placeholder(target_missing: bool) -> IconRequest {
    IconRequest {
        key: IconKey::Missing,
        load: IconLoad::Placeholder,
        target_missing,
    }
}

// `presence` answers without blocking: a location that is still being checked is Pending, and
// its item shows a plain placeholder, without the "target not found" warning, until it is known.
pub fn plan(
    item: &DockItem,
    expand: &dyn Fn(&str) -> String,
    presence: &dyn Fn(&str) -> Presence,
) -> IconRequest {
    if item.is_separator() {
        return placeholder(false);
    }
    let (location, shell_name) = match &item.target {
        ItemTarget::Shell { parsing_name } => (None, Some(parsing_name.clone())),
        target => (Some(expand(target.location())), None),
    };
    let target = location
        .as_deref()
        .filter(|path| has_directory(path))
        .map(presence);
    let target_missing = target == Some(Presence::Missing) || !item.has_target();

    if let IconSource::Custom { path } = &item.icon {
        let custom = expand(unquote_path(path));
        match presence(&custom) {
            Presence::Present => {
                let load = if extension(&custom).as_deref() == Some("ico") {
                    IconLoad::IconFile(custom.clone())
                } else {
                    IconLoad::ImageFile(custom.clone())
                };
                return IconRequest {
                    key: IconKey::Custom(custom.to_lowercase()),
                    load,
                    target_missing,
                };
            }
            Presence::Pending => return placeholder(target_missing),
            Presence::Missing => {}
        }
    }

    if let Some(parsing_name) = shell_name {
        return IconRequest {
            key: IconKey::Path(parsing_name.to_lowercase()),
            load: IconLoad::ShellItem(parsing_name),
            target_missing,
        };
    }
    let path = location.unwrap_or_default();
    if target_missing || target == Some(Presence::Pending) {
        return placeholder(target_missing);
    }
    IconRequest {
        key: path_key(&path, matches!(item.target, ItemTarget::File { .. })),
        load: IconLoad::ShellItem(path),
        target_missing,
    }
}

pub fn entry_icon(path: &str, is_folder: bool) -> (IconKey, IconLoad) {
    (
        path_key(path, !is_folder),
        IconLoad::ShellItem(path.to_owned()),
    )
}

fn path_key(path: &str, is_plain_file: bool) -> IconKey {
    match extension(path) {
        Some(ext) if is_plain_file && !PER_FILE_ICON_EXTENSIONS.contains(&ext.as_str()) => {
            IconKey::Type(ext)
        }
        _ => IconKey::Path(path.to_lowercase()),
    }
}

fn has_directory(path: &str) -> bool {
    path.contains(['\\', '/'])
}

fn extension(path: &str) -> Option<String> {
    let name = path.rsplit(['\\', '/']).next()?;
    let (stem, ext) = name.rsplit_once('.')?;
    (!stem.is_empty() && !ext.is_empty()).then(|| ext.to_lowercase())
}

pub struct IconCache<I> {
    entries: HashMap<(IconKey, u32), I>,
}

impl<I: Clone> IconCache<I> {
    pub fn new() -> Self {
        Self {
            entries: HashMap::new(),
        }
    }

    pub fn get_or_load(
        &mut self,
        key: &IconKey,
        px: u32,
        load: impl FnOnce() -> Option<I>,
    ) -> Option<I> {
        let slot = (key.clone(), px);
        if let Some(found) = self.entries.get(&slot) {
            return Some(found.clone());
        }
        let loaded = load()?;
        self.entries.insert(slot, loaded.clone());
        Some(loaded)
    }

    pub fn invalidate(&mut self, key: &IconKey) {
        self.entries.retain(|(stored, _), _| stored != key);
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.entries.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::dock_item::{FolderOpenMode, ItemId};

    fn item(target: ItemTarget) -> DockItem {
        DockItem::new(ItemId(1), "x", target)
    }

    fn file(path: &str) -> DockItem {
        item(ItemTarget::File {
            path: path.to_owned(),
        })
    }

    fn identity(value: &str) -> String {
        value.to_owned()
    }

    fn always(_: &str) -> Presence {
        Presence::Present
    }

    fn never(_: &str) -> Presence {
        Presence::Missing
    }

    fn waiting(_: &str) -> Presence {
        Presence::Pending
    }

    fn found(exists: bool) -> Presence {
        if exists {
            Presence::Present
        } else {
            Presence::Missing
        }
    }

    #[test]
    fn executables_and_folders_have_their_own_icons() {
        let exe = plan(
            &item(ItemTarget::executable("C:\\Apps\\Tool.exe")),
            &identity,
            &always,
        );
        assert_eq!(exe.key, IconKey::Path("c:\\apps\\tool.exe".to_owned()));
        assert_eq!(
            exe.load,
            IconLoad::ShellItem("C:\\Apps\\Tool.exe".to_owned())
        );
        let folder = item(ItemTarget::Folder {
            path: "C:\\Data".to_owned(),
            open_as: FolderOpenMode::Stack,
        });
        assert_eq!(
            plan(&folder, &identity, &always).key,
            IconKey::Path("c:\\data".to_owned())
        );
    }

    #[test]
    fn plain_files_share_an_icon_per_extension() {
        let first = plan(&file("C:\\a\\one.TXT"), &identity, &always);
        let second = plan(&file("C:\\b\\two.txt"), &identity, &always);
        assert_eq!(first.key, IconKey::Type("txt".to_owned()));
        assert_eq!(first.key, second.key);
        assert_ne!(first.load, second.load);
    }

    #[test]
    fn files_with_individual_icons_are_keyed_by_path() {
        for name in [
            "C:\\a\\x.lnk",
            "C:\\a\\x.ico",
            "C:\\a\\setup.msi",
            "C:\\a\\noext",
            "C:\\a\\.hidden",
        ] {
            assert!(
                matches!(plan(&file(name), &identity, &always).key, IconKey::Path(_)),
                "{name}"
            );
        }
    }

    #[test]
    fn shell_targets_use_their_parsing_name_and_are_never_missing() {
        let bin = item(ItemTarget::Shell {
            parsing_name: "::{645FF040-5081-101B-9F08-00AA002F954E}".to_owned(),
        });
        let request = plan(&bin, &identity, &never);
        assert_eq!(
            request.load,
            IconLoad::ShellItem("::{645FF040-5081-101B-9F08-00AA002F954E}".to_owned())
        );
        assert!(!request.target_missing);
    }

    #[test]
    fn separators_have_no_icon_and_are_never_flagged_missing() {
        let separator = DockItem::separator(ItemId(1));
        let request = plan(&separator, &identity, &never);
        assert_eq!(request.load, IconLoad::Placeholder);
        assert!(!request.target_missing);
    }

    #[test]
    fn a_missing_target_gets_the_placeholder_and_the_flag() {
        let request = plan(&file("C:\\gone\\file.txt"), &identity, &never);
        assert_eq!(request.key, IconKey::Missing);
        assert_eq!(request.load, IconLoad::Placeholder);
        assert!(request.target_missing);
    }

    #[test]
    fn a_blank_target_gets_the_placeholder_and_the_flag_without_any_lookup() {
        let lookups = std::cell::Cell::new(0);
        let counting = |_: &str| {
            lookups.set(lookups.get() + 1);
            Presence::Present
        };
        for target in [
            ItemTarget::executable(""),
            ItemTarget::File {
                path: "  ".to_owned(),
            },
            ItemTarget::Folder {
                path: String::new(),
                open_as: FolderOpenMode::Stack,
            },
        ] {
            let request = plan(&item(target), &identity, &counting);
            assert_eq!(request.key, IconKey::Missing);
            assert_eq!(request.load, IconLoad::Placeholder);
            assert!(request.target_missing);
        }
        assert_eq!(lookups.get(), 0);
    }

    #[test]
    fn a_blank_target_keeps_its_custom_icon_but_stays_flagged() {
        let mut item = item(ItemTarget::executable(""));
        item.icon = IconSource::Custom {
            path: "C:\\icons\\x.png".to_owned(),
        };
        let request = plan(&item, &identity, &always);
        assert!(request.target_missing);
        assert!(matches!(request.key, IconKey::Custom(_)));
    }

    #[test]
    fn a_bare_program_name_is_resolved_by_the_shell_not_flagged_missing() {
        let request = plan(
            &item(ItemTarget::executable("notepad.exe")),
            &identity,
            &never,
        );
        assert!(!request.target_missing);
        assert!(matches!(request.load, IconLoad::ShellItem(_)));
    }

    #[test]
    fn environment_variables_are_expanded_before_checking() {
        let expand = |value: &str| value.replace("%R%", "C:\\Windows");
        let request = plan(&file("%R%\\win.ini"), &expand, &|path| {
            found(path == "C:\\Windows\\win.ini")
        });
        assert!(!request.target_missing);
        assert_eq!(
            request.load,
            IconLoad::ShellItem("C:\\Windows\\win.ini".to_owned())
        );
    }

    fn exists_only(real: &'static str) -> impl Fn(&str) -> Presence {
        move |path| found(path == real)
    }

    #[test]
    fn a_quoted_program_path_is_checked_and_loaded_without_its_quotes() {
        let real = "C:\\Program Files\\App\\app.exe";
        let request = plan(
            &item(ItemTarget::executable(
                "  \"C:\\Program Files\\App\\app.exe\" ",
            )),
            &identity,
            &exists_only(real),
        );
        assert!(!request.target_missing);
        assert_eq!(request.key, IconKey::Path(real.to_lowercase()));
        assert_eq!(request.load, IconLoad::ShellItem(real.to_owned()));
    }

    #[test]
    fn quoted_files_and_folders_are_found_too() {
        let note = plan(
            &file("\"C:\\My Notes\\todo.txt\""),
            &identity,
            &exists_only("C:\\My Notes\\todo.txt"),
        );
        assert!(!note.target_missing);
        assert_eq!(note.key, IconKey::Type("txt".to_owned()));
        let folder = plan(
            &item(ItemTarget::Folder {
                path: "\"D:\\Photos 2026\"".to_owned(),
                open_as: FolderOpenMode::Stack,
            }),
            &identity,
            &exists_only("D:\\Photos 2026"),
        );
        assert!(!folder.target_missing);
        assert_eq!(
            folder.load,
            IconLoad::ShellItem("D:\\Photos 2026".to_owned())
        );
    }

    #[test]
    fn a_quoted_path_that_does_not_exist_is_still_missing() {
        let request = plan(
            &item(ItemTarget::executable("\"C:\\gone\\app.exe\"")),
            &identity,
            &never,
        );
        assert!(request.target_missing);
        assert_eq!(request.load, IconLoad::Placeholder);
    }

    #[test]
    fn environment_variables_inside_quotes_are_expanded() {
        let expand = |value: &str| value.replace("%R%", "C:\\Windows");
        let request = plan(
            &file("\"%R%\\win.ini\""),
            &expand,
            &exists_only("C:\\Windows\\win.ini"),
        );
        assert!(!request.target_missing);
    }

    #[test]
    fn only_the_clean_path_is_ever_looked_up() {
        let asked = std::cell::RefCell::new(Vec::new());
        let recording = |path: &str| {
            asked.borrow_mut().push(path.to_owned());
            Presence::Present
        };
        plan(
            &item(ItemTarget::executable("\"C:\\a b\\x.exe\"")),
            &identity,
            &recording,
        );
        plan(
            &item(ItemTarget::executable("\"C:\\a b\\y.exe")),
            &identity,
            &recording,
        );
        assert_eq!(*asked.borrow(), vec!["C:\\a b\\x.exe", "\"C:\\a b\\y.exe"]);
    }

    #[test]
    fn a_target_of_only_quotes_is_blank_and_never_looked_up() {
        let lookups = std::cell::Cell::new(0);
        let counting = |_: &str| {
            lookups.set(lookups.get() + 1);
            Presence::Present
        };
        let request = plan(&item(ItemTarget::executable("\"\"")), &identity, &counting);
        assert!(request.target_missing);
        assert_eq!(request.load, IconLoad::Placeholder);
        assert_eq!(lookups.get(), 0);
    }

    #[test]
    fn a_quoted_custom_icon_path_is_found() {
        let mut quoted = file("C:\\a\\x.txt");
        quoted.icon = IconSource::Custom {
            path: "\"C:\\my icons\\X.ICO\"".to_owned(),
        };
        let request = plan(&quoted, &identity, &exists_only("C:\\my icons\\X.ICO"));
        assert_eq!(
            request.key,
            IconKey::Custom("c:\\my icons\\x.ico".to_owned())
        );
        assert_eq!(
            request.load,
            IconLoad::IconFile("C:\\my icons\\X.ICO".to_owned())
        );
    }

    #[test]
    fn a_custom_icon_path_of_only_quotes_falls_back_to_the_automatic_icon() {
        let mut blank = file("C:\\a\\x.txt");
        blank.icon = IconSource::Custom {
            path: " \"\" ".to_owned(),
        };
        let request = plan(&blank, &identity, &exists_only("C:\\a\\x.txt"));
        assert!(!request.target_missing);
        assert_eq!(request.key, IconKey::Type("txt".to_owned()));
        assert_eq!(request.load, IconLoad::ShellItem("C:\\a\\x.txt".to_owned()));
    }

    #[test]
    fn custom_icons_win_over_automatic_ones() {
        let mut ico = file("C:\\a\\x.txt");
        ico.icon = IconSource::Custom {
            path: "C:\\icons\\X.ICO".to_owned(),
        };
        let request = plan(&ico, &identity, &always);
        assert_eq!(request.key, IconKey::Custom("c:\\icons\\x.ico".to_owned()));
        assert_eq!(
            request.load,
            IconLoad::IconFile("C:\\icons\\X.ICO".to_owned())
        );

        let mut png = file("C:\\a\\x.txt");
        png.icon = IconSource::Custom {
            path: "C:\\icons\\x.png".to_owned(),
        };
        assert_eq!(
            plan(&png, &identity, &always).load,
            IconLoad::ImageFile("C:\\icons\\x.png".to_owned())
        );
    }

    #[test]
    fn a_missing_custom_icon_falls_back_to_the_automatic_one() {
        let mut item = file("C:\\a\\x.txt");
        item.icon = IconSource::Custom {
            path: "C:\\icons\\gone.png".to_owned(),
        };
        let request = plan(&item, &identity, &|path| found(!path.contains("gone")));
        assert_eq!(request.key, IconKey::Type("txt".to_owned()));
    }

    #[test]
    fn a_missing_target_keeps_its_custom_icon_but_stays_flagged() {
        let mut item = file("C:\\gone\\x.txt");
        item.icon = IconSource::Custom {
            path: "C:\\icons\\x.png".to_owned(),
        };
        let request = plan(&item, &identity, &|path| found(path.contains("icons")));
        assert!(request.target_missing);
        assert!(matches!(request.key, IconKey::Custom(_)));
    }

    #[test]
    fn a_target_still_being_checked_waits_without_a_warning() {
        let request = plan(&file("\\\\nas\\media\\a.mkv"), &identity, &waiting);
        assert_eq!(request.key, IconKey::Missing);
        assert_eq!(request.load, IconLoad::Placeholder);
        assert!(!request.target_missing);
    }

    #[test]
    fn a_custom_icon_still_being_checked_waits_too() {
        let mut item = file("C:\\a\\x.txt");
        item.icon = IconSource::Custom {
            path: "\\\\nas\\icons\\x.png".to_owned(),
        };
        let request = plan(&item, &identity, &|path| {
            if path.starts_with("\\\\nas") {
                Presence::Pending
            } else {
                Presence::Present
            }
        });
        assert_eq!(request.load, IconLoad::Placeholder);
        assert!(!request.target_missing);
    }

    #[test]
    fn a_present_custom_icon_is_used_while_the_target_is_pending() {
        let mut item = file("\\\\nas\\media\\a.mkv");
        item.icon = IconSource::Custom {
            path: "C:\\icons\\x.png".to_owned(),
        };
        let request = plan(&item, &identity, &|path| {
            if path.starts_with("\\\\nas") {
                Presence::Pending
            } else {
                Presence::Present
            }
        });
        assert!(matches!(request.load, IconLoad::ImageFile(_)));
        assert!(!request.target_missing);
    }

    #[test]
    fn shell_items_never_wait_for_a_location_check() {
        let bin = item(ItemTarget::Shell {
            parsing_name: "::{645FF040-5081-101B-9F08-00AA002F954E}".to_owned(),
        });
        let request = plan(&bin, &identity, &waiting);
        assert!(matches!(request.load, IconLoad::ShellItem(_)));
    }

    #[test]
    fn stack_entries_share_type_icons_but_folders_and_programs_keep_their_own() {
        assert_eq!(
            entry_icon("C:\\d\\a.TXT", false),
            (
                IconKey::Type("txt".to_owned()),
                IconLoad::ShellItem("C:\\d\\a.TXT".to_owned())
            )
        );
        assert_eq!(
            entry_icon("C:\\d\\setup.exe", false).0,
            IconKey::Path("c:\\d\\setup.exe".to_owned())
        );
        assert_eq!(
            entry_icon("C:\\d\\v1.2", true).0,
            IconKey::Path("c:\\d\\v1.2".to_owned())
        );
    }

    #[test]
    fn the_cache_loads_once_per_key_and_size() {
        let mut cache = IconCache::new();
        let key = IconKey::Type("txt".to_owned());
        let mut loads = 0;
        for _ in 0..3 {
            let icon = cache.get_or_load(&key, 48, || {
                loads += 1;
                Some(7u32)
            });
            assert_eq!(icon, Some(7));
        }
        assert_eq!(loads, 1);
        cache.get_or_load(&key, 60, || {
            loads += 1;
            Some(8)
        });
        assert_eq!(loads, 2);
        assert_eq!(cache.len(), 2);
    }

    #[test]
    fn failed_loads_are_not_cached() {
        let mut cache: IconCache<u32> = IconCache::new();
        let key = IconKey::Missing;
        assert_eq!(cache.get_or_load(&key, 48, || None), None);
        assert_eq!(cache.len(), 0);
        assert_eq!(cache.get_or_load(&key, 48, || Some(1)), Some(1));
    }

    #[test]
    fn invalidating_a_key_drops_every_size_of_it() {
        let mut cache = IconCache::new();
        let bin = IconKey::Path("bin".to_owned());
        let other = IconKey::Path("other".to_owned());
        for px in [48, 60] {
            cache.get_or_load(&bin, px, || Some(1u32));
            cache.get_or_load(&other, px, || Some(2u32));
        }
        cache.invalidate(&bin);
        assert_eq!(cache.len(), 2);
        cache.clear();
        assert_eq!(cache.len(), 0);
    }
}
