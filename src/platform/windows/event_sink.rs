use std::cell::Cell;
use std::ffi::c_void;

use ::windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, WPARAM};
use ::windows::Win32::UI::Shell::Common::ITEMIDLIST;
use ::windows::Win32::UI::Shell::{
    ABM_NEW, ABM_REMOVE, ABN_FULLSCREENAPP, APPBARDATA, FOLDERID_RecycleBinFolder, ILFree,
    SHAppBarMessage, SHCNE_UPDATEDIR, SHCNE_UPDATEIMAGE, SHCNE_UPDATEITEM, SHCNRF_NewDelivery,
    SHCNRF_SOURCE, SHCNRF_ShellLevel, SHChangeNotification_Lock, SHChangeNotification_Unlock,
    SHChangeNotifyDeregister, SHChangeNotifyEntry, SHChangeNotifyRegister, SHGetKnownFolderIDList,
};
use ::windows::Win32::UI::WindowsAndMessaging::{
    DeregisterShellHookWindow, HSHELL_HIGHBIT, HSHELL_MONITORCHANGED, HSHELL_WINDOWACTIVATED,
    PostMessageW, RegisterShellHookWindow, RegisterWindowMessageW, SPI_SETWORKAREA, WM_APP,
    WM_DISPLAYCHANGE, WM_ENDSESSION, WM_QUERYENDSESSION, WM_SETTINGCHANGE, WS_EX_TOOLWINDOW,
    WS_POPUP,
};
use ::windows::core::{Error, Result, w};
use tracing::{debug, trace};

use super::picker::PICK_FINISHED;
use super::raw_window::{Message, RawWindow, WindowClass};
use super::tray::{self, TRAY_MESSAGE, TrayCommand, TrayIcon, TrayInput};
use super::{EventCallback, PlatformEvent};

const RECYCLE_BIN_MESSAGE: u32 = WM_APP + 1;
const APPBAR_MESSAGE: u32 = WM_APP + 3;
const PROBES_FINISHED: u32 = WM_APP + 4;
// Undocumented: Windows sends these when a window starts or stops covering its monitor, even when
// the foreground window stays the same.
const HSHELL_FULLSCREEN_ENTERED: u32 = 0x35;
const HSHELL_FULLSCREEN_LEFT: u32 = 0x36;

// Called from probe threads: PostMessageW is the one Win32 call that is safe to make from any
// thread toward a window that belongs to another.
pub fn notify_probes_finished(sink: isize) {
    let _ = unsafe {
        PostMessageW(
            Some(HWND(sink as *mut c_void)),
            PROBES_FINISHED,
            WPARAM(0),
            LPARAM(0),
        )
    };
}

#[derive(Clone, Copy)]
struct RegisteredMessages {
    taskbar_created: u32,
    shell_hook: u32,
}

struct BinWatch {
    registration: u32,
    id_list: *mut ITEMIDLIST,
}

pub struct EventSink {
    window: RawWindow,
    tray: TrayIcon,
    bin_watch: Cell<Option<BinWatch>>,
    appbar: Cell<bool>,
    shell_hook: Cell<bool>,
}

impl EventSink {
    pub fn new(on_event: EventCallback) -> Result<Self> {
        let class = WindowClass {
            name: w!("RustDock.EventSink"),
            ex_style: WS_EX_TOOLWINDOW,
            style: WS_POPUP,
        };
        let ids = RegisteredMessages {
            taskbar_created: unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) },
            shell_hook: unsafe { RegisterWindowMessageW(w!("SHELLHOOK")) },
        };
        let handler = Box::new(move |message: &Message| {
            if message.id == WM_QUERYENDSESSION {
                return Some(LRESULT(1));
            }
            if message.id == TRAY_MESSAGE {
                if let Some(command) = tray_command(message) {
                    on_event(PlatformEvent::TrayCommand(command));
                }
                return Some(LRESULT(0));
            }
            if message.id == ids.shell_hook {
                trace!(
                    code = format_args!("{:#x}", message.wparam.0),
                    window = message.lparam.0,
                    "shell hook"
                );
            }
            if message.id == APPBAR_MESSAGE {
                debug!(
                    notification = message.wparam.0,
                    lparam = message.lparam.0,
                    "appbar notification"
                );
            }
            if let Some(event) = translate(message, ids) {
                on_event(event);
            }
            None
        });
        let window = RawWindow::create(&class, handler)?;
        let tray = TrayIcon::new(window.hwnd());
        Ok(Self {
            window,
            tray,
            bin_watch: Cell::new(None),
            appbar: Cell::new(false),
            shell_hook: Cell::new(false),
        })
    }

    pub fn owner_handle(&self) -> isize {
        self.window.hwnd().0 as isize
    }

    pub fn watch_recycle_bin(&self) -> Result<()> {
        if let Some(existing) = self.bin_watch.take() {
            release(existing);
        }
        let id_list = unsafe { SHGetKnownFolderIDList(&FOLDERID_RecycleBinFolder, 0, None)? };
        let entry = SHChangeNotifyEntry {
            pidl: id_list,
            fRecursive: false.into(),
        };
        let events = (SHCNE_UPDATEITEM.0 | SHCNE_UPDATEIMAGE.0 | SHCNE_UPDATEDIR.0) as i32;
        let sources = SHCNRF_SOURCE(SHCNRF_ShellLevel.0 | SHCNRF_NewDelivery.0);
        let registration = unsafe {
            SHChangeNotifyRegister(
                self.window.hwnd(),
                sources,
                events,
                RECYCLE_BIN_MESSAGE,
                1,
                &entry,
            )
        };
        if registration == 0 {
            unsafe { ILFree(Some(id_list.cast_const())) };
            return Err(Error::from_thread());
        }
        self.bin_watch.set(Some(BinWatch {
            registration,
            id_list,
        }));
        Ok(())
    }

    pub fn is_watching_recycle_bin(&self) -> bool {
        let watch = self.bin_watch.take();
        let watching = watch.is_some();
        self.bin_watch.set(watch);
        watching
    }

    pub fn unwatch_recycle_bin(&self) {
        if let Some(watch) = self.bin_watch.take() {
            release(watch);
        }
    }

    pub fn register_appbar(&self) -> bool {
        self.remove_appbar();
        let mut data = self.appbar_data();
        let registered = unsafe { SHAppBarMessage(ABM_NEW, &mut data) } != 0;
        self.appbar.set(registered);
        registered
    }

    pub fn register_shell_hook(&self) -> bool {
        self.remove_shell_hook();
        let registered = unsafe { RegisterShellHookWindow(self.window.hwnd()) }.as_bool();
        self.shell_hook.set(registered);
        registered
    }

    pub fn remove_shell_hook(&self) {
        if self.shell_hook.replace(false) {
            unsafe {
                let _ = DeregisterShellHookWindow(self.window.hwnd());
            }
        }
    }

    pub fn remove_appbar(&self) {
        if self.appbar.replace(false) {
            let mut data = self.appbar_data();
            unsafe { SHAppBarMessage(ABM_REMOVE, &mut data) };
        }
    }

    pub fn register_tray_icon(&self) -> Result<()> {
        self.tray.register()
    }

    pub fn remove_tray_icon(&self) {
        self.tray.remove();
    }

    fn appbar_data(&self) -> APPBARDATA {
        APPBARDATA {
            cbSize: size_of::<APPBARDATA>() as u32,
            hWnd: self.window.hwnd(),
            uCallbackMessage: APPBAR_MESSAGE,
            ..Default::default()
        }
    }
}

impl Drop for EventSink {
    fn drop(&mut self) {
        self.remove_tray_icon();
        self.remove_appbar();
        self.remove_shell_hook();
        if let Some(watch) = self.bin_watch.take() {
            release(watch);
        }
    }
}

fn release(watch: BinWatch) {
    unsafe {
        let _ = SHChangeNotifyDeregister(watch.registration);
        ILFree(Some(watch.id_list.cast_const()));
    }
}

fn tray_command(message: &Message) -> Option<TrayCommand> {
    match tray::decode(message.wparam, message.lparam)? {
        TrayInput::Select => Some(TrayCommand::Settings),
        TrayInput::ContextMenu(at) => tray::choose_command(message.hwnd, at),
    }
}

fn translate(message: &Message, ids: RegisteredMessages) -> Option<PlatformEvent> {
    match message.id {
        WM_DISPLAYCHANGE => Some(PlatformEvent::DisplayChanged),
        WM_SETTINGCHANGE if message.wparam.0 == SPI_SETWORKAREA.0 as usize => {
            Some(PlatformEvent::WorkAreaChanged)
        }
        RECYCLE_BIN_MESSAGE => {
            release_notification(message);
            Some(PlatformEvent::RecycleBinChanged)
        }
        PICK_FINISHED => Some(PlatformEvent::PickFinished {
            request: message.wparam.0 as u32,
        }),
        APPBAR_MESSAGE if message.wparam.0 as u32 == ABN_FULLSCREENAPP => {
            Some(PlatformEvent::FullscreenChanged)
        }
        PROBES_FINISHED => Some(PlatformEvent::ProbesFinished),
        WM_ENDSESSION if message.wparam.0 != 0 => Some(PlatformEvent::SessionEnding),
        id if ids.taskbar_created != 0 && id == ids.taskbar_created => {
            Some(PlatformEvent::ShellRestarted)
        }
        id if ids.shell_hook != 0 && id == ids.shell_hook => {
            match message.wparam.0 as u32 & !HSHELL_HIGHBIT {
                HSHELL_WINDOWACTIVATED | HSHELL_MONITORCHANGED => {
                    Some(PlatformEvent::ForegroundChanged)
                }
                HSHELL_FULLSCREEN_ENTERED | HSHELL_FULLSCREEN_LEFT => {
                    Some(PlatformEvent::FullscreenChanged)
                }
                _ => None,
            }
        }
        _ => None,
    }
}

fn release_notification(message: &Message) {
    let lock = unsafe {
        SHChangeNotification_Lock(
            HANDLE(message.wparam.0 as *mut c_void),
            message.lparam.0 as u32,
            None,
            None,
        )
    };
    if !lock.is_invalid() {
        unsafe {
            let _ = SHChangeNotification_Unlock(lock);
        }
    }
}

#[cfg(test)]
mod tests {
    use ::windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use ::windows::Win32::UI::Shell::{ABN_POSCHANGED, ABN_STATECHANGE};

    use super::*;

    const TASKBAR_CREATED: u32 = 0xC123;
    const SHELL_HOOK: u32 = 0xC124;
    const IDS: RegisteredMessages = RegisteredMessages {
        taskbar_created: TASKBAR_CREATED,
        shell_hook: SHELL_HOOK,
    };

    fn message(id: u32, wparam: usize) -> Message {
        Message {
            hwnd: HWND::default(),
            id,
            wparam: WPARAM(wparam),
            lparam: LPARAM(0),
        }
    }

    fn translated(id: u32, wparam: usize) -> Option<PlatformEvent> {
        translate(&message(id, wparam), IDS)
    }

    #[test]
    fn display_and_work_area_changes_are_forwarded() {
        assert_eq!(
            translated(WM_DISPLAYCHANGE, 0),
            Some(PlatformEvent::DisplayChanged)
        );
        assert_eq!(
            translated(WM_SETTINGCHANGE, SPI_SETWORKAREA.0 as usize),
            Some(PlatformEvent::WorkAreaChanged)
        );
        assert_eq!(translated(WM_SETTINGCHANGE, 0), None);
    }

    #[test]
    fn only_fullscreen_appbar_notifications_matter() {
        assert_eq!(
            translated(APPBAR_MESSAGE, ABN_FULLSCREENAPP as usize),
            Some(PlatformEvent::FullscreenChanged)
        );
        assert_eq!(translated(APPBAR_MESSAGE, ABN_POSCHANGED as usize), None);
        assert_eq!(translated(APPBAR_MESSAGE, ABN_STATECHANGE as usize), None);
    }

    #[test]
    fn the_session_is_ending_only_when_windows_says_so() {
        assert_eq!(
            translated(WM_ENDSESSION, 1),
            Some(PlatformEvent::SessionEnding)
        );
        assert_eq!(translated(WM_ENDSESSION, 0), None);
        assert_eq!(translated(WM_QUERYENDSESSION, 0), None);
    }

    #[test]
    fn a_new_taskbar_means_the_shell_restarted() {
        assert_eq!(
            translated(TASKBAR_CREATED, 0),
            Some(PlatformEvent::ShellRestarted)
        );
        assert_eq!(translated(TASKBAR_CREATED + 2, 0), None);
        let unregistered = RegisteredMessages {
            taskbar_created: 0,
            shell_hook: 0,
        };
        assert_eq!(translate(&message(0, 0), unregistered), None);
    }

    #[test]
    fn activations_and_monitor_moves_reach_the_app_but_other_shell_traffic_does_not() {
        for code in [4usize, 0x8004, 16] {
            assert_eq!(
                translated(SHELL_HOOK, code),
                Some(PlatformEvent::ForegroundChanged),
                "{code:#x}"
            );
        }
        for code in [1usize, 2, 6, 0x8006] {
            assert_eq!(translated(SHELL_HOOK, code), None, "{code:#x}");
        }
    }

    #[test]
    fn fullscreen_changes_without_an_activation_reach_the_app() {
        for code in [0x35usize, 0x36, 0x8035, 0x8036] {
            assert_eq!(
                translated(SHELL_HOOK, code),
                Some(PlatformEvent::FullscreenChanged),
                "{code:#x}"
            );
        }
    }

    #[test]
    fn finished_probes_wake_the_app() {
        assert_eq!(
            translated(PROBES_FINISHED, 0),
            Some(PlatformEvent::ProbesFinished)
        );
    }

    #[test]
    fn finished_pickers_carry_their_request() {
        assert_eq!(
            translated(PICK_FINISHED, 7),
            Some(PlatformEvent::PickFinished { request: 7 })
        );
    }
}
