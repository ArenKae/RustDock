use tracing::{info, warn};

use crate::model::dock_item::{DockItem, ItemTarget, unquote_path};
use crate::platform::windows::Rect;
use crate::platform::windows::shell::{self, LaunchRequest};

pub fn launch(item: &DockItem, area: Option<Rect>) {
    if item.is_separator() {
        return;
    }
    let request = launch_request(&item.target, shell::expand_environment);
    info!(item = %item.label, file = %request.file, elevated = request.elevated, "launching");
    if let Err(error) = shell::launch(request, area) {
        warn!(item = %item.label, %error, "launch thread could not start");
    }
}

pub fn open_path(path: &str, area: Option<Rect>) {
    info!(file = %path, "opening");
    if let Err(error) = shell::launch(plain(path.to_owned()), area) {
        warn!(file = %path, %error, "launch thread could not start");
    }
}

pub fn launch_request(target: &ItemTarget, expand: impl Fn(&str) -> String) -> LaunchRequest {
    let present = |value: Option<&str>| {
        value
            .map(&expand)
            .filter(|expanded| !expanded.trim().is_empty())
    };
    match target {
        ItemTarget::Executable {
            args,
            working_dir,
            run_as_admin,
            ..
        } => LaunchRequest {
            file: expand(target.location()),
            parameters: present(args.as_deref()),
            directory: present(working_dir.as_deref().map(unquote_path)),
            elevated: *run_as_admin,
            id_list: false,
        },
        ItemTarget::File { .. } | ItemTarget::Folder { .. } => plain(expand(target.location())),
        ItemTarget::Shell { parsing_name } => LaunchRequest {
            id_list: true,
            ..plain(parsing_name.clone())
        },
        ItemTarget::Separator => plain(String::new()),
    }
}

fn plain(file: String) -> LaunchRequest {
    LaunchRequest {
        file,
        parameters: None,
        directory: None,
        elevated: false,
        id_list: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::dock_item::FolderOpenMode;

    fn fake_expand(value: &str) -> String {
        value.replace("%SystemRoot%", "C:\\Windows")
    }

    #[test]
    fn executables_carry_arguments_directory_and_elevation() {
        let target = ItemTarget::Executable {
            path: "%SystemRoot%\\System32\\cmd.exe".to_owned(),
            args: Some("/k echo hi".to_owned()),
            working_dir: Some("%SystemRoot%".to_owned()),
            run_as_admin: true,
        };
        assert_eq!(
            launch_request(&target, fake_expand),
            LaunchRequest {
                file: "C:\\Windows\\System32\\cmd.exe".to_owned(),
                parameters: Some("/k echo hi".to_owned()),
                directory: Some("C:\\Windows".to_owned()),
                elevated: true,
                id_list: false,
            }
        );
    }

    #[test]
    fn a_quoted_program_path_launches_the_path_inside_the_quotes() {
        let target = ItemTarget::Executable {
            path: " \"%SystemRoot%\\System32\\My App\\app.exe\" ".to_owned(),
            args: Some("\"C:\\data file.txt\" --open".to_owned()),
            working_dir: Some("\"%SystemRoot%\\My Folder\"".to_owned()),
            run_as_admin: false,
        };
        assert_eq!(
            launch_request(&target, fake_expand),
            LaunchRequest {
                file: "C:\\Windows\\System32\\My App\\app.exe".to_owned(),
                parameters: Some("\"C:\\data file.txt\" --open".to_owned()),
                directory: Some("C:\\Windows\\My Folder".to_owned()),
                elevated: false,
                id_list: false,
            }
        );
    }

    #[test]
    fn quoted_files_and_folders_open_without_their_quotes() {
        let file = ItemTarget::File {
            path: "\"%SystemRoot%\\My Notes\\win.ini\"".to_owned(),
        };
        assert_eq!(
            launch_request(&file, fake_expand),
            plain("C:\\Windows\\My Notes\\win.ini".to_owned())
        );
        let folder = ItemTarget::Folder {
            path: "\"%SystemRoot%\\My Folder\"".to_owned(),
            open_as: FolderOpenMode::Explorer,
        };
        assert_eq!(
            launch_request(&folder, fake_expand),
            plain("C:\\Windows\\My Folder".to_owned())
        );
    }

    #[test]
    fn a_start_folder_of_only_quotes_is_omitted_and_an_unmatched_quote_is_kept() {
        let target = ItemTarget::Executable {
            path: "\"C:\\a.exe".to_owned(),
            args: None,
            working_dir: Some("\"\"".to_owned()),
            run_as_admin: false,
        };
        let request = launch_request(&target, fake_expand);
        assert_eq!(request.directory, None);
        assert_eq!(request.file, "\"C:\\a.exe");
    }

    #[test]
    fn blank_arguments_and_directories_are_omitted() {
        let target = ItemTarget::Executable {
            path: "a.exe".to_owned(),
            args: Some("  ".to_owned()),
            working_dir: Some(String::new()),
            run_as_admin: false,
        };
        let request = launch_request(&target, fake_expand);
        assert_eq!(request.parameters, None);
        assert_eq!(request.directory, None);
    }

    #[test]
    fn files_and_folders_open_with_the_default_verb() {
        let file = ItemTarget::File {
            path: "%SystemRoot%\\win.ini".to_owned(),
        };
        assert_eq!(
            launch_request(&file, fake_expand),
            plain("C:\\Windows\\win.ini".to_owned())
        );
        let folder = ItemTarget::Folder {
            path: "%SystemRoot%".to_owned(),
            open_as: FolderOpenMode::Stack,
        };
        assert_eq!(
            launch_request(&folder, fake_expand),
            plain("C:\\Windows".to_owned())
        );
    }

    #[test]
    fn shell_targets_are_launched_through_their_item_id_list() {
        let recycle_bin = ItemTarget::Shell {
            parsing_name: "::{645FF040-5081-101B-9F08-00AA002F954E}".to_owned(),
        };
        let request = launch_request(&recycle_bin, fake_expand);
        assert_eq!(request.file, "::{645FF040-5081-101B-9F08-00AA002F954E}");
        assert!(request.id_list);
        let folder = ItemTarget::Folder {
            path: "C:\\Windows".to_owned(),
            open_as: FolderOpenMode::Stack,
        };
        assert!(!launch_request(&folder, fake_expand).id_list);
    }
}
