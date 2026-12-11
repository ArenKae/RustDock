use std::cmp::Ordering;
use std::ffi::c_void;
use std::io;
use std::path::{Path, PathBuf};
use std::thread;

use ::windows::Win32::Foundation::{ERROR_CANCELLED, HWND};
use ::windows::Win32::Storage::FileSystem::GetDriveTypeW;
use ::windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree, IBindCtx,
};
use ::windows::Win32::System::Environment::ExpandEnvironmentStringsW;
use ::windows::Win32::UI::Shell::Common::{COMDLG_FILTERSPEC, ITEMIDLIST};
use ::windows::Win32::UI::Shell::{
    FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_LocalAppData,
    FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR, FOS_OVERWRITEPROMPT,
    FOS_PATHMUSTEXIST, FOS_PICKFOLDERS, FileOpenDialog, FileSaveDialog, IFileDialog, ILFree,
    IShellItem, KF_FLAG_DEFAULT, SEE_MASK_IDLIST, SEE_MASK_NOASYNC, SHCreateItemFromParsingName,
    SHELLEXECUTEINFOW, SHEmptyRecycleBinW, SHGetKnownFolderPath, SHParseDisplayName, SHQUERYRBINFO,
    SHQueryRecycleBinW, SIGDN_FILESYSPATH, SIGDN_NORMALDISPLAY, ShellExecuteExW, StrCmpLogicalW,
};
use ::windows::Win32::UI::WindowsAndMessaging::{
    ASFW_ANY, AllowSetForegroundWindow, SW_SHOWNORMAL,
};
use ::windows::core::{HSTRING, PCWSTR, w};
use tracing::{info, warn};

use super::com::Apartment;
use super::{Rect, explorer_window, picker, window};

const DRIVE_REMOTE: u32 = 4;
const DRIVE_CDROM: u32 = 5;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaunchRequest {
    pub file: String,
    pub parameters: Option<String>,
    pub directory: Option<String>,
    pub elevated: bool,
    pub id_list: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KnownFolder {
    LocalAppData,
    Desktop,
    Documents,
    Downloads,
}

#[derive(Clone, Copy, Debug)]
pub enum PickKind<'a> {
    File {
        filters: &'a [(&'a str, &'a str)],
    },
    Save {
        file_name: &'a str,
        filters: &'a [(&'a str, &'a str)],
    },
    Folder,
}

pub fn known_folder(folder: KnownFolder) -> io::Result<PathBuf> {
    let id = match folder {
        KnownFolder::LocalAppData => &FOLDERID_LocalAppData,
        KnownFolder::Desktop => &FOLDERID_Desktop,
        KnownFolder::Documents => &FOLDERID_Documents,
        KnownFolder::Downloads => &FOLDERID_Downloads,
    };
    let path =
        unsafe { SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None) }.map_err(io::Error::other)?;
    let text = unsafe { path.to_string() };
    unsafe { CoTaskMemFree(Some(path.0.cast_const().cast())) };
    text.map(PathBuf::from).map_err(io::Error::other)
}

pub fn local_app_data() -> io::Result<PathBuf> {
    known_folder(KnownFolder::LocalAppData)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DriveKind {
    Remote,
    CdRom,
    Other,
}

// GetDriveTypeW answers from the local drive table and never touches the network, so it is safe
// to call from the UI thread even for a mapped drive whose server is gone.
pub fn drive_kind(letter: char) -> DriveKind {
    let root = HSTRING::from(format!("{}:\\", letter.to_ascii_uppercase()));
    match unsafe { GetDriveTypeW(&root) } {
        DRIVE_REMOTE => DriveKind::Remote,
        DRIVE_CDROM => DriveKind::CdRom,
        _ => DriveKind::Other,
    }
}

pub fn pick(owner: Option<isize>, title: &str, kind: PickKind<'_>) -> io::Result<Option<String>> {
    let class = match kind {
        PickKind::Save { .. } => &FileSaveDialog,
        PickKind::File { .. } | PickKind::Folder => &FileOpenDialog,
    };
    let dialog: IFileDialog =
        unsafe { CoCreateInstance(class, None, CLSCTX_INPROC_SERVER) }.map_err(io::Error::other)?;
    let extra = match kind {
        PickKind::File { .. } => FOS_FILEMUSTEXIST,
        PickKind::Save { .. } => FOS_OVERWRITEPROMPT,
        PickKind::Folder => FOS_PICKFOLDERS,
    };
    let filters: &[(&str, &str)] = match kind {
        PickKind::File { filters } | PickKind::Save { filters, .. } => filters,
        PickKind::Folder => &[],
    };
    let names: Vec<(HSTRING, HSTRING)> = filters
        .iter()
        .map(|(name, spec)| (HSTRING::from(*name), HSTRING::from(*spec)))
        .collect();
    let specs: Vec<COMDLG_FILTERSPEC> = names
        .iter()
        .map(|(name, spec)| COMDLG_FILTERSPEC {
            pszName: PCWSTR(name.as_ptr()),
            pszSpec: PCWSTR(spec.as_ptr()),
        })
        .collect();
    unsafe {
        let options = dialog.GetOptions().map_err(io::Error::other)?;
        dialog
            .SetOptions(options | extra | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST | FOS_NOCHANGEDIR)
            .map_err(io::Error::other)?;
        dialog
            .SetTitle(&HSTRING::from(title))
            .map_err(io::Error::other)?;
        if !specs.is_empty() {
            dialog.SetFileTypes(&specs).map_err(io::Error::other)?;
        }
        if let PickKind::Save { file_name, .. } = kind {
            dialog
                .SetFileName(&HSTRING::from(file_name))
                .map_err(io::Error::other)?;
            if let Some(extension) = Path::new(file_name).extension() {
                dialog
                    .SetDefaultExtension(&HSTRING::from(extension.to_string_lossy().as_ref()))
                    .map_err(io::Error::other)?;
            }
        }
    }
    let owner = owner.map(|handle| HWND(handle as *mut c_void));
    match unsafe { dialog.Show(owner) } {
        Ok(()) => {}
        Err(error) if error.code() == ERROR_CANCELLED.to_hresult() => return Ok(None),
        Err(error) => return Err(io::Error::other(error)),
    }
    let item = unsafe { dialog.GetResult() }.map_err(io::Error::other)?;
    let path = unsafe { item.GetDisplayName(SIGDN_FILESYSPATH) }.map_err(io::Error::other)?;
    let text = unsafe { path.to_string() };
    unsafe { CoTaskMemFree(Some(path.0.cast_const().cast())) };
    text.map(Some).map_err(io::Error::other)
}

pub fn expand_environment(value: &str) -> String {
    let source = HSTRING::from(value);
    let needed = unsafe { ExpandEnvironmentStringsW(&source, None) };
    if needed == 0 {
        return value.to_owned();
    }
    let mut buffer = vec![0u16; needed as usize];
    let written = unsafe { ExpandEnvironmentStringsW(&source, Some(&mut buffer)) };
    if written == 0 || written > needed {
        return value.to_owned();
    }
    String::from_utf16_lossy(&buffer[..written as usize - 1])
}

pub fn compare_logical(a: &str, b: &str) -> Ordering {
    let a = HSTRING::from(a);
    let b = HSTRING::from(b);
    unsafe { StrCmpLogicalW(&a, &b) }.cmp(&0)
}

pub fn display_name(path: &str) -> Option<String> {
    let item: IShellItem =
        unsafe { SHCreateItemFromParsingName(&HSTRING::from(path), None::<&IBindCtx>) }.ok()?;
    let name = unsafe { item.GetDisplayName(SIGDN_NORMALDISPLAY) }.ok()?;
    let text = unsafe { name.to_string() };
    unsafe { CoTaskMemFree(Some(name.0.cast_const().cast())) };
    text.ok()
}

pub fn recycle_bin_items() -> io::Result<u64> {
    let mut info = SHQUERYRBINFO {
        cbSize: size_of::<SHQUERYRBINFO>() as u32,
        ..Default::default()
    };
    unsafe { SHQueryRecycleBinW(PCWSTR::null(), &mut info) }.map_err(io::Error::other)?;
    Ok(u64::try_from(info.i64NumItems).unwrap_or(0))
}

fn grant_foreground_rights(recipient: &str) -> bool {
    match unsafe { AllowSetForegroundWindow(ASFW_ANY) } {
        Ok(()) => true,
        Err(error) => {
            let foreground = window::foreground_class();
            warn!(%error, %foreground, "foreground rights not transferred to {recipient}");
            false
        }
    }
}

pub fn empty_recycle_bin() -> io::Result<()> {
    grant_foreground_rights("the confirmation dialog");
    thread::Builder::new()
        .name("rustdock-empty-bin".to_owned())
        .spawn(|| {
            let _apartment = match Apartment::initialize_single_threaded() {
                Ok(apartment) => Some(apartment),
                Err(error) => {
                    warn!(%error, "recycle bin thread runs without COM");
                    None
                }
            };
            match unsafe { SHEmptyRecycleBinW(None, PCWSTR::null(), 0) } {
                Ok(()) => info!("recycle bin empty request finished"),
                Err(error) => warn!(%error, "recycle bin could not be emptied"),
            }
        })?;
    Ok(())
}

struct ClickGrant {
    foreground: String,
    granted: bool,
}

pub fn launch(request: LaunchRequest, area: Option<Rect>) -> io::Result<()> {
    let foreground = window::foreground_class();
    let click = ClickGrant {
        granted: grant_foreground_rights("the launched process"),
        foreground,
    };
    if let Some(area) = area.filter(|_| may_open_explorer(&request))
        && let Err(error) = explorer_window::arrange_next(area)
    {
        warn!(%error, "the Explorer window will keep its own placement");
    }
    thread::Builder::new()
        .name("rustdock-launch".to_owned())
        .spawn(move || execute(&request, area, &click))?;
    Ok(())
}

fn may_open_explorer(request: &LaunchRequest) -> bool {
    let file = request.file.to_lowercase();
    request.id_list || !file.ends_with(".exe") || file.ends_with("explorer.exe")
}

fn shell_execute(info: &mut SHELLEXECUTEINFOW) -> (::windows::core::Result<()>, bool) {
    let outcome = unsafe { ShellExecuteExW(info) };
    (outcome, grant_foreground_rights("the launched process"))
}

fn execute(request: &LaunchRequest, area: Option<Rect>, click: &ClickGrant) {
    let _apartment = match Apartment::initialize_single_threaded() {
        Ok(apartment) => Some(apartment),
        Err(error) => {
            warn!(%error, "launch thread runs without COM");
            None
        }
    };
    let file = HSTRING::from(request.file.as_str());
    let parameters = request.parameters.as_deref().map(HSTRING::from);
    let directory = request.directory.as_deref().map(HSTRING::from);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC,
        lpVerb: if request.elevated {
            w!("runas")
        } else {
            PCWSTR::null()
        },
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: wide_or_null(parameters.as_ref()),
        lpDirectory: wide_or_null(directory.as_ref()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    let mut id_list: *mut ITEMIDLIST = std::ptr::null_mut();
    if request.id_list {
        match unsafe { SHParseDisplayName(&file, None::<&IBindCtx>, &mut id_list, 0, None) } {
            Ok(()) => {
                info.fMask |= SEE_MASK_IDLIST;
                info.lpIDList = id_list.cast();
                info.lpFile = PCWSTR::null();
            }
            Err(error) => {
                warn!(file = %request.file, %error, "shell item not parsed, launching by name")
            }
        }
    }
    let (outcome, granted_after) = match area {
        Some(area) => picker::run_centered(area, |owner| {
            if let Some(owner) = owner {
                info.hwnd = owner;
            }
            shell_execute(&mut info)
        }),
        None => shell_execute(&mut info),
    };
    info!(
        file = %request.file,
        foreground_at_click = %click.foreground,
        granted_at_click = click.granted,
        granted_after_launch = granted_after,
        foreground_after_launch = %window::foreground_class(),
        "foreground rights"
    );
    match outcome {
        Ok(()) => info!(file = %request.file, "launched"),
        Err(error) => warn!(file = %request.file, %error, "launch failed"),
    }
    if !id_list.is_null() {
        unsafe { ILFree(Some(id_list.cast_const())) };
    }
}

fn wide_or_null(value: Option<&HSTRING>) -> PCWSTR {
    value.map_or(PCWSTR::null(), |text| PCWSTR(text.as_ptr()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logical_comparison_orders_numbers_by_value_and_ignores_case() {
        assert_eq!(compare_logical("file2", "file10"), Ordering::Less);
        assert_eq!(compare_logical("File1", "file1"), Ordering::Equal);
        assert_eq!(compare_logical("beta", "Alpha"), Ordering::Greater);
    }

    #[test]
    #[ignore = "needs a desktop session with the Windows shell"]
    fn known_folders_resolve_to_existing_directories() {
        let _apartment = super::super::com::Apartment::initialize_single_threaded().unwrap();
        for folder in [
            KnownFolder::Desktop,
            KnownFolder::Documents,
            KnownFolder::Downloads,
        ] {
            assert!(known_folder(folder).unwrap().is_dir(), "{folder:?}");
        }
    }

    #[test]
    fn the_system_drive_is_neither_remote_nor_optical() {
        assert_eq!(drive_kind('c'), DriveKind::Other);
        assert_eq!(drive_kind('C'), DriveKind::Other);
    }

    #[test]
    #[ignore = "needs a desktop session with the Windows shell"]
    fn the_recycle_bin_can_be_counted() {
        let _apartment = super::super::com::Apartment::initialize_single_threaded().unwrap();
        assert!(recycle_bin_items().is_ok());
    }

    #[test]
    #[ignore = "needs a desktop session with the Windows shell"]
    fn shell_display_names_exist_for_real_paths() {
        let _apartment = super::super::com::Apartment::initialize_single_threaded().unwrap();
        assert!(display_name("C:\\Windows").is_some_and(|name| !name.is_empty()));
        assert_eq!(display_name("C:\\RustDock-missing\\nothing.txt"), None);
    }
}
