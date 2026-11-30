use std::cell::{Cell, RefCell};
use std::env;
use std::error::Error;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use slint::ComponentHandle;
use slint::winit_030::winit::event::WindowEvent;
use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::winit_030::{EventResult, WinitWindowAccessor};
use tracing::level_filters::LevelFilter;
use tracing::{error, info, warn};

use super::backend::{self, WindowRole};
use super::controller::{App, Persistence, PlatformHandles};
use super::dispatcher::Dispatcher;
use super::events::{AppEvent, LogicalPoint, LogicalRect};
use super::menu::MenuAction;
use crate::DockWindow;
use crate::logging;
use crate::model::config::{Config, LogLevel, MonitorPreference};
use crate::model::dock_item::ItemId;
use crate::platform::windows::com::Apartment;
use crate::platform::windows::console;
use crate::platform::windows::event_sink::{self, EventSink};
use crate::platform::windows::monitor::{self, MonitorInfo};
use crate::platform::windows::picker::Picker;
use crate::platform::windows::shell;
use crate::platform::windows::single_instance::{self, Acquisition};
use crate::platform::windows::tray::TrayCommand;
use crate::platform::windows::trigger::Trigger;
use crate::platform::windows::{EventCallback, PlatformEvent};
use crate::services::autostart::Autostart;
use crate::services::config_store::{self, LoadIssue, LoadOutcome};
use crate::services::reachability::Reachability;

#[derive(Debug, Default)]
pub struct Options {
    config: Option<PathBuf>,
    monitor: Option<usize>,
    list_monitors: bool,
}

impl Options {
    pub fn parse(mut args: impl Iterator<Item = String>) -> Result<Self, String> {
        let mut options = Self::default();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--config" => {
                    let path = args.next().ok_or("--config requires a path")?;
                    options.config = Some(PathBuf::from(path));
                }
                "--monitor" => {
                    let raw = args.next().ok_or("--monitor requires an index")?;
                    let index = raw
                        .parse()
                        .map_err(|_| format!("invalid monitor index: {raw}"))?;
                    options.monitor = Some(index);
                }
                "--list-monitors" => options.list_monitors = true,
                _ => return Err(format!("unknown argument: {arg}")),
            }
        }
        Ok(options)
    }
}

pub fn run(options: Options) -> Result<(), Box<dyn Error>> {
    let _apartment = Apartment::initialize_single_threaded()?;
    let monitors = monitor::enumerate();
    if options.list_monitors {
        print_monitors(&monitors);
        return Ok(());
    }
    let default_config = shell::local_app_data()
        .ok()
        .map(|folder| folder.join("RustDock").join("config.json"));
    let config_path = match (&options.config, &default_config) {
        (Some(path), _) | (None, Some(path)) => path.clone(),
        (None, None) => return Err("the local application data folder was not found".into()),
    };
    let custom_config = options.config.as_deref().filter(|path| {
        !default_config
            .as_deref()
            .is_some_and(|default| same_file(path, default))
    });
    let autostart = Autostart::new(&env::current_exe()?, custom_config);
    let _instance = match single_instance::acquire(&instance_name(&config_path))? {
        Acquisition::Acquired(lock) => lock,
        Acquisition::AlreadyRunning => {
            let _ = writeln!(
                console::stderr(),
                "RustDock is already running with {}",
                config_path.display()
            );
            return Ok(());
        }
    };
    let (config, persistence) = start_logging_and_load(&config_path, &options, &monitors)?;

    let dispatcher = Dispatcher::on_event_loop();
    let event_sink = Rc::new(EventSink::new(forward_platform_events(&dispatcher))?);
    let roles = backend::select(event_sink.owner_handle())?;
    let trigger = Trigger::new(forward_platform_events(&dispatcher))?;
    roles.expect_next(WindowRole::DockSurface);
    let dock = DockWindow::new()?;
    forward_dock_callbacks(&dock, &dispatcher);
    forward_dock_window_events(&dock, &dispatcher);

    let sink = event_sink.owner_handle();
    let platform = PlatformHandles {
        trigger,
        event_sink: Rc::clone(&event_sink),
        picker: Picker::new(sink),
        reachability: Reachability::new(Arc::new(move || event_sink::notify_probes_finished(sink))),
    };
    let app = Rc::new(RefCell::new(App::new(
        config,
        persistence,
        autostart,
        dock.clone_strong(),
        dispatcher.clone(),
        roles,
        platform,
    )));
    let target = Rc::downgrade(&app);
    dispatcher.set_handler(move |event| {
        if let Some(app) = target.upgrade() {
            app.borrow_mut().handle(event);
        }
    });
    app.borrow_mut().place();
    app.borrow().park_for_startup();
    dock.show()?;
    watch_surface(&dock, &dispatcher)?;

    slint::run_event_loop_until_quit()?;
    Ok(())
}

fn start_logging_and_load(
    config_path: &Path,
    options: &Options,
    monitors: &[MonitorInfo],
) -> Result<(Config, Persistence), Box<dyn Error>> {
    let log_directory = config_path
        .parent()
        .map_or_else(|| PathBuf::from("logs"), |directory| directory.join("logs"));
    let log_file = logging::open_log_file(&log_directory);
    let loaded = config_store::load(config_path);
    let (file, log_error) = match log_file {
        Ok(file) => (Some(file), None),
        Err(error) => (None, Some(error)),
    };
    logging::init(log_level(&loaded.config), file);
    logging::install_panic_hook();
    info!(
        version = env!("CARGO_PKG_VERSION"),
        config = %config_path.display(),
        "rustdock starting"
    );
    if let Some(error) = log_error {
        warn!(%error, directory = %log_directory.display(), "file logging unavailable");
    }
    report_load(config_path, &loaded);
    if loaded.should_save {
        match config_store::save(config_path, &loaded.config) {
            Ok(()) => info!(path = %config_path.display(), "config saved"),
            Err(error) => warn!(%error, path = %config_path.display(), "config could not be saved"),
        }
    }

    let saving_allowed = loaded.saving_allowed();
    if !saving_allowed {
        warn!(path = %config_path.display(), "changes will not be saved in this session");
    }
    let mut config = loaded.config;
    let persistence = Persistence {
        path: config_path.to_path_buf(),
        enabled: saving_allowed,
        stored_monitor: config.dock.monitor.clone(),
    };
    if let Some(index) = options.monitor {
        let chosen = monitors
            .get(index)
            .ok_or_else(|| format!("no monitor at index {index}"))?;
        config.dock.monitor = Some(MonitorPreference {
            device_path: chosen.id().to_owned(),
            name: chosen.friendly_name.clone(),
        });
    }
    Ok((config, persistence))
}

fn report_load(config_path: &Path, loaded: &LoadOutcome) {
    if let Some(backup) = &loaded.backup {
        warn!(backup = %backup.display(), "original config preserved");
    }
    for issue in &loaded.issues {
        match issue {
            LoadIssue::Missing => {
                info!(path = %config_path.display(), "no config file yet, using defaults")
            }
            other => warn!(issue = ?other, "config issue"),
        }
    }
}

fn log_level(config: &Config) -> LevelFilter {
    let configured = match config.log_level {
        LogLevel::Error => LevelFilter::ERROR,
        LogLevel::Warn => LevelFilter::WARN,
        LogLevel::Info => LevelFilter::INFO,
        LogLevel::Debug => LevelFilter::DEBUG,
        LogLevel::Trace => LevelFilter::TRACE,
    };
    env::var("RUSTDOCK_LOG")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(configured)
}

fn instance_name(config_path: &Path) -> String {
    let absolute = std::path::absolute(config_path).unwrap_or_else(|_| config_path.to_path_buf());
    let mut hasher = DefaultHasher::new();
    absolute.to_string_lossy().to_lowercase().hash(&mut hasher);
    format!("Local\\RustDock.SingleInstance.{:016x}", hasher.finish())
}

fn same_file(first: &Path, second: &Path) -> bool {
    let normal = |path: &Path| {
        std::path::absolute(path)
            .unwrap_or_else(|_| path.to_path_buf())
            .to_string_lossy()
            .to_lowercase()
    };
    normal(first) == normal(second)
}

fn forward_platform_events(dispatcher: &Dispatcher<AppEvent>) -> EventCallback {
    let events = dispatcher.clone();
    Rc::new(move |event| {
        let (app_event, urgent) = app_event(event);
        events.post(app_event);
        if urgent {
            events.flush();
        }
    })
}

fn app_event(event: PlatformEvent) -> (AppEvent, bool) {
    match event {
        PlatformEvent::TriggerEntered => (AppEvent::TriggerEntered, false),
        PlatformEvent::TriggerLeft => (AppEvent::TriggerLeft, false),
        PlatformEvent::DisplayChanged => (AppEvent::DisplayChanged, false),
        PlatformEvent::WorkAreaChanged => (AppEvent::WorkAreaChanged, false),
        PlatformEvent::RecycleBinChanged => (AppEvent::RecycleBinChanged, false),
        PlatformEvent::PickFinished { request } => (AppEvent::PickFinished { request }, false),
        PlatformEvent::FullscreenChanged | PlatformEvent::ForegroundChanged => {
            (AppEvent::FullscreenChanged, false)
        }
        PlatformEvent::ProbesFinished => (AppEvent::ProbesFinished, false),
        PlatformEvent::ShellRestarted => (AppEvent::ShellRestarted, false),
        PlatformEvent::SessionEnding => (AppEvent::SessionEnding, true),
        PlatformEvent::TrayCommand(command) => (AppEvent::TrayAction(tray_action(command)), false),
    }
}

fn tray_action(command: TrayCommand) -> MenuAction {
    match command {
        TrayCommand::Settings => MenuAction::DockSettings,
        TrayCommand::Quit => MenuAction::Quit,
    }
}

fn forward_dock_callbacks(dock: &DockWindow, dispatcher: &Dispatcher<AppEvent>) {
    let events = dispatcher.clone();
    dock.on_item_activated(move |id, anchor| {
        events.post(AppEvent::ItemActivated {
            id: item_id(id),
            anchor: LogicalRect {
                x: anchor.x,
                y: anchor.y,
                width: anchor.width,
                height: anchor.height,
            },
        })
    });
    let events = dispatcher.clone();
    dock.on_item_context(move |id, x, y| {
        events.post(AppEvent::ItemContextRequested {
            id: item_id(id),
            at: LogicalPoint { x, y },
        })
    });
    let events = dispatcher.clone();
    dock.on_item_hovered(move |id, anchor| {
        events.post(AppEvent::ItemHovered {
            id: item_id(id),
            anchor: LogicalRect {
                x: anchor.x,
                y: anchor.y,
                width: anchor.width,
                height: anchor.height,
            },
        })
    });
    let events = dispatcher.clone();
    dock.on_item_unhovered(move |id| events.post(AppEvent::ItemUnhovered { id: item_id(id) }));
    let events = dispatcher.clone();
    dock.on_background_context(move |x, y| {
        events.post(AppEvent::BackgroundContextRequested {
            at: LogicalPoint { x, y },
        })
    });
}

fn forward_dock_window_events(dock: &DockWindow, dispatcher: &Dispatcher<AppEvent>) {
    let events = dispatcher.clone();
    let painted = Cell::new(false);
    dock.window().on_winit_window_event(move |_, event| {
        match event {
            WindowEvent::CursorEntered { .. } => events.post(AppEvent::DockEntered),
            WindowEvent::CursorLeft { .. } => events.post(AppEvent::DockLeft),
            WindowEvent::ScaleFactorChanged { .. } => events.post(AppEvent::ScaleChanged),
            WindowEvent::ThemeChanged(_) => events.post(AppEvent::SystemThemeChanged),
            WindowEvent::RedrawRequested if !painted.replace(true) => {
                events.post(AppEvent::DockPainted)
            }
            _ => {}
        }
        EventResult::Propagate
    });
}

fn item_id(raw: i32) -> ItemId {
    ItemId(raw as u32)
}

fn watch_surface(
    dock: &DockWindow,
    dispatcher: &Dispatcher<AppEvent>,
) -> Result<(), slint::EventLoopError> {
    let dock = dock.as_weak();
    let events = dispatcher.clone();
    slint::spawn_local(async move {
        let Some(dock) = dock.upgrade() else {
            return;
        };
        let winit_window = match dock.window().winit_window().await {
            Ok(winit_window) => winit_window,
            Err(error) => {
                error!(%error, "dock window never appeared");
                return;
            }
        };
        match winit_window.window_handle().map(|handle| handle.as_raw()) {
            Ok(RawWindowHandle::Win32(handle)) => events.post(AppEvent::SurfaceReady {
                handle: handle.hwnd.get(),
            }),
            Ok(_) => error!("dock window is not a Win32 window"),
            Err(error) => error!(%error, "dock window handle unavailable"),
        }
    })?;
    Ok(())
}

fn print_monitors(monitors: &[MonitorInfo]) {
    let mut out = console::stdout();
    for (index, found) in monitors.iter().enumerate() {
        let _ = writeln!(
            out,
            "{index}: {} name=\"{}\" primary={} dpi={} bounds={} work={} id={}",
            found.device_name,
            found.friendly_name,
            found.primary,
            found.dpi,
            found.bounds,
            found.work_area,
            found.id()
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_commands_run_the_dock_menu_actions() {
        assert_eq!(
            app_event(PlatformEvent::TrayCommand(TrayCommand::Settings)),
            (AppEvent::TrayAction(MenuAction::DockSettings), false)
        );
        assert_eq!(
            app_event(PlatformEvent::TrayCommand(TrayCommand::Quit)),
            (AppEvent::TrayAction(MenuAction::Quit), false)
        );
    }

    #[test]
    fn the_tray_menu_is_worded_like_the_dock_menu() {
        for command in [TrayCommand::Settings, TrayCommand::Quit] {
            assert_eq!(command.label(), tray_action(command).label());
        }
    }

    #[test]
    fn only_the_end_of_the_session_is_flushed_at_once() {
        assert_eq!(
            app_event(PlatformEvent::SessionEnding),
            (AppEvent::SessionEnding, true)
        );
        assert_eq!(
            app_event(PlatformEvent::ShellRestarted),
            (AppEvent::ShellRestarted, false)
        );
    }
}
