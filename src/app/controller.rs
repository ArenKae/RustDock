mod edits;
mod labels;
mod popups;
mod transfer;

use edits::PickPurpose;

use std::cell::Cell;
use std::fmt::Display;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use slint::{ComponentHandle, Image, PhysicalPosition, PhysicalSize, Timer, TimerMode};
use tracing::{debug, error, info, warn};

use super::backend::WindowRoles;
use super::dispatcher::Dispatcher;
use super::events::{AppEvent, LogicalRect};
use super::first_paint::FirstPaint;
use super::geometry::{
    self, DOCK_PADDING, DockContent, DockLayout, MonitorMatch, Point, Rect, Screen, Size,
    TILE_PADDING,
};
use super::label::HoverLabel;
use super::menu;
use super::popup::Popup;
use super::settings::SettingsSession;
use super::theme::{frame_look, system_dark};
use super::view::{self, ItemIcon};
use super::visibility::{self, DockVisibilityState, VisibilityEffect, VisibilityEvent};
use crate::DockWindow;
use crate::model::config::{Behavior, Config, MonitorPreference};
use crate::model::dock_item::ItemId;
use crate::model::presets;
use crate::platform::windows::Rect as PlatformRect;
use crate::platform::windows::event_sink::EventSink;
use crate::platform::windows::monitor::{self, MonitorInfo};
use crate::platform::windows::picker::Picker;
use crate::platform::windows::shell::{self, expand_environment};
use crate::platform::windows::trigger::Trigger;
use crate::platform::windows::window::{self, DockSurface};
use crate::services::autostart::{Autostart, AutostartState, RegistryStore};
use crate::services::icon_cache::{self, IconCache, IconKey, IconLoad};
use crate::services::reachability::Reachability;

const VERIFY_DELAY: Duration = Duration::from_millis(300);
const FULLSCREEN_SETTLE: Duration = Duration::from_millis(400);
const PAINT_FALLBACK: Duration = Duration::from_millis(1500);
const MAX_REAPPLY: u32 = 3;

pub struct Persistence {
    pub path: PathBuf,
    pub enabled: bool,
    pub stored_monitor: Option<MonitorPreference>,
}

pub struct PlatformHandles {
    pub trigger: Trigger,
    pub event_sink: Rc<EventSink>,
    pub picker: Picker,
    pub reachability: Reachability,
}

struct Placement {
    screen_id: String,
    screen_name: String,
    dpi: u32,
    matched: MonitorMatch,
    layout: DockLayout,
    bounds: Rect,
    area: Rect,
    work_area: Rect,
}

pub struct App {
    config: Config,
    persistence: Persistence,
    autostart: Autostart,
    dock: DockWindow,
    trigger: Trigger,
    events: Dispatcher<AppEvent>,
    roles: WindowRoles,
    event_sink: Rc<EventSink>,
    reachability: Reachability,
    closing: bool,
    fullscreen: bool,
    fullscreen_timer: Timer,
    picker: Picker,
    pending_pick: Option<(u32, PickPurpose)>,
    bin_full: Option<bool>,
    popup: Option<Popup>,
    popup_generation: u32,
    settings: Option<SettingsSession>,
    settings_generation: u32,
    commit_timer: Timer,
    commit_pending: bool,
    unfilled: Vec<ItemId>,
    label: Option<HoverLabel>,
    hovered: Option<(ItemId, LogicalRect)>,
    missing_targets: Vec<ItemId>,
    surface: Option<DockSurface>,
    placement: Option<Placement>,
    visibility: DockVisibilityState,
    reapplied: u32,
    verify_timer: Timer,
    lower_timer: Timer,
    icons: IconCache<Image>,
    icon_px: u32,
    dock_stale: Cell<bool>,
    startup_hidden: bool,
    first_paint: FirstPaint,
    paint_timer: Timer,
}

impl App {
    pub fn new(
        config: Config,
        persistence: Persistence,
        autostart: Autostart,
        dock: DockWindow,
        events: Dispatcher<AppEvent>,
        roles: WindowRoles,
        platform: PlatformHandles,
    ) -> Self {
        let visibility = DockVisibilityState::resting(config.dock.behavior);
        let startup_hidden = config.dock.behavior == Behavior::AutoHide;
        let app = Self {
            config,
            persistence,
            autostart,
            dock,
            trigger: platform.trigger,
            events,
            roles,
            event_sink: platform.event_sink,
            reachability: platform.reachability,
            closing: false,
            fullscreen: false,
            fullscreen_timer: Timer::default(),
            picker: platform.picker,
            pending_pick: None,
            bin_full: None,
            popup: None,
            popup_generation: 0,
            settings: None,
            settings_generation: 0,
            commit_timer: Timer::default(),
            commit_pending: false,
            unfilled: Vec::new(),
            label: None,
            hovered: None,
            missing_targets: Vec::new(),
            surface: None,
            placement: None,
            visibility,
            reapplied: 0,
            verify_timer: Timer::default(),
            lower_timer: Timer::default(),
            icons: IconCache::new(),
            icon_px: 0,
            dock_stale: Cell::new(false),
            startup_hidden,
            first_paint: FirstPaint::new(startup_hidden),
            paint_timer: Timer::default(),
        };
        app.present_layout();
        app.dock.set_items(view::dock_items(&app.config.items, &[]));
        app.sync_recycle_bin_watch();
        app.register_tray_icon();
        app
    }

    fn register_tray_icon(&self) {
        match self.event_sink.register_tray_icon() {
            Ok(()) => info!("tray icon registered"),
            Err(error) => warn!(%error, "the tray icon could not be added"),
        }
    }

    fn sync_recycle_bin_watch(&self) {
        let wanted = self
            .config
            .items
            .iter()
            .any(|item| presets::is_recycle_bin(&item.target));
        match (wanted, self.event_sink.is_watching_recycle_bin()) {
            (true, false) => match self.event_sink.watch_recycle_bin() {
                Ok(()) => info!("watching the recycle bin"),
                Err(error) => warn!(%error, "recycle bin changes will not refresh its icon"),
            },
            (false, true) => {
                self.event_sink.unwatch_recycle_bin();
                info!("recycle bin no longer watched");
            }
            _ => {}
        }
    }

    pub fn handle(&mut self, event: AppEvent) {
        if self.closing {
            debug!(?event, "ignored while shutting down");
            return;
        }
        debug!(?event, "event");
        match event {
            AppEvent::SurfaceReady { handle } => self.attach_surface(handle),
            AppEvent::DockPainted => self.dock_painted(),
            AppEvent::SessionEnding => self.shutdown("session ending", false),
            AppEvent::FullscreenChanged => {
                self.check_fullscreen();
                self.dismiss_unfocused_popup();
                self.schedule_fullscreen_check();
            }
            AppEvent::FullscreenRecheck => self.check_fullscreen(),
            AppEvent::ProbesFinished => {
                self.reload_icons();
                self.refresh_preview();
            }
            AppEvent::ShellRestarted => self.shell_restarted(),
            AppEvent::TrayAction(action) => self.menu_action(action),
            AppEvent::TriggerEntered | AppEvent::DockEntered => {
                self.drive(VisibilityEvent::PointerEntered)
            }
            AppEvent::TriggerLeft => self.drive(VisibilityEvent::PointerLeft),
            AppEvent::DockLeft => {
                self.hovered = None;
                self.drive(VisibilityEvent::PointerLeft);
                self.update_label();
            }
            AppEvent::ItemHovered { id, anchor } => {
                self.hovered = Some((id, anchor));
                self.update_label();
            }
            AppEvent::ItemUnhovered { id } => {
                if self.hovered.is_some_and(|(hovered, _)| hovered == id) {
                    self.hovered = None;
                    self.update_label();
                }
            }
            AppEvent::LabelReady { handle } => {
                if let Some(label) = &mut self.label {
                    label.attach(handle);
                }
                self.update_label();
            }
            AppEvent::LowerTimerElapsed => {
                let pointer_inside = self.pointer_inside();
                self.drive(VisibilityEvent::LowerTimerElapsed { pointer_inside });
            }
            AppEvent::DisplayChanged => {
                info!("display configuration changed");
                self.place();
            }
            AppEvent::WorkAreaChanged => {
                info!("work area changed");
                self.place();
            }
            AppEvent::ScaleChanged => self.schedule_verify(),
            AppEvent::SystemThemeChanged => self.present_theme(),
            AppEvent::RecycleBinChanged => self.recycle_bin_changed(),
            AppEvent::VerifyPlacement => self.verify_placement(),
            AppEvent::ItemActivated { id, anchor } => self.activate(id, anchor),
            AppEvent::ItemContextRequested { id, at } => {
                let kind = self.item_menu_kind(id);
                self.open_menu(menu::item_actions(id, kind), at)
            }
            AppEvent::BackgroundContextRequested { at } => {
                self.open_menu(menu::background_actions(), at)
            }
            AppEvent::Popup { generation, event } => self.popup_event(generation, event),
            AppEvent::Settings { generation, event } => self.settings_event(generation, event),
            AppEvent::CommitEdits => self.commit_edits(),
            AppEvent::PickFinished { request } => self.pick_finished(request),
        }
    }

    pub fn place(&mut self) {
        self.hovered = None;
        self.close_popup("layout changed", false);
        self.update_label();
        let screens: Vec<Screen> = monitor::enumerate().iter().map(screen_of).collect();
        let Some((screen, matched)) =
            geometry::resolve_screen(&screens, self.config.dock.monitor.as_ref())
        else {
            warn!("no screen available for the dock");
            return;
        };
        let separators = self
            .config
            .items
            .iter()
            .filter(|item| item.is_separator())
            .count();
        let content = DockContent {
            icons: self.config.items.len() - separators,
            separators,
        };
        let layout = geometry::dock_layout(screen, &self.config.dock, content);
        let icon_px = screen.to_physical(self.config.dock.icon_size as i32) as u32;
        info!(
            monitor = %screen.id,
            name = %screen.name,
            dpi = screen.dpi,
            ?matched,
            dock = %layout.dock,
            trigger = %layout.trigger,
            "placement applied"
        );
        self.placement = Some(Placement {
            screen_id: screen.id.clone(),
            screen_name: screen.name.clone(),
            dpi: screen.dpi,
            matched,
            layout,
            bounds: screen.bounds,
            area: if self.config.dock.use_work_area {
                screen.work_area
            } else {
                screen.bounds
            },
            work_area: screen.work_area,
        });
        self.reapplied = 0;
        self.apply_placement();
        self.schedule_verify();
        self.refresh_icons(icon_px);
        self.check_fullscreen();
    }

    fn schedule_fullscreen_check(&self) {
        let events = self.events.clone();
        self.fullscreen_timer
            .start(TimerMode::SingleShot, FULLSCREEN_SETTLE, move || {
                events.post(AppEvent::FullscreenRecheck)
            });
    }

    fn check_fullscreen(&mut self) {
        let Some(placement) = &self.placement else {
            return;
        };
        if self.surface.is_none() {
            return;
        }
        let covered = window::fullscreen_covers(to_platform(placement.bounds));
        if covered == self.fullscreen {
            return;
        }
        self.fullscreen = covered;
        info!(
            fullscreen = covered,
            monitor = %placement.screen_name,
            "fullscreen window on the dock's monitor"
        );
        self.drive(if covered {
            VisibilityEvent::FullscreenEntered
        } else {
            VisibilityEvent::FullscreenExited
        });
    }

    fn register_fullscreen_sources(&self) {
        let appbar = self.event_sink.register_appbar();
        let shell_hook = self.event_sink.register_shell_hook();
        info!(appbar, shell_hook, "fullscreen detection registered");
        if !appbar && !shell_hook {
            warn!("fullscreen apps will not be noticed");
        }
    }

    fn shell_restarted(&mut self) {
        info!("the Windows shell restarted");
        self.register_tray_icon();
        self.register_fullscreen_sources();
        self.event_sink.unwatch_recycle_bin();
        self.sync_recycle_bin_watch();
        self.bin_full = None;
        self.icons.clear();
        self.place();
        self.reload_icons();
    }

    pub(super) fn shutdown(&mut self, reason: &'static str, orderly: bool) {
        if self.closing {
            return;
        }
        self.closing = true;
        info!(reason, orderly, "shutting down");
        self.flush_typed_numbers();
        self.commit_edits();
        if orderly {
            self.close_popup("shutting down", false);
            if let Some(settings) = self.settings.take() {
                settings.close();
            }
            self.hovered = None;
            self.update_label();
            self.lower_timer.stop();
            self.verify_timer.stop();
            self.commit_timer.stop();
            self.fullscreen_timer.stop();
            if let Err(error) = self.trigger.hide() {
                warn!(%error, "trigger could not be disarmed");
            }
            self.event_sink.unwatch_recycle_bin();
            self.event_sink.remove_appbar();
            self.event_sink.remove_shell_hook();
            self.event_sink.remove_tray_icon();
        }
        if let Err(error) = slint::quit_event_loop() {
            error!(%error, "event loop could not be stopped");
        }
    }

    pub(super) fn show_autostart_state(&self) {
        let Some(settings) = &self.settings else {
            return;
        };
        let state = match self.autostart.state(&RegistryStore) {
            Ok(state) => state,
            Err(error) => {
                warn!(%error, "the startup entry could not be read");
                AutostartState::Off
            }
        };
        settings.show_autostart(&state);
    }

    fn refresh_icons(&mut self, px: u32) {
        if px == self.icon_px {
            return;
        }
        self.icons.clear();
        self.icon_px = px;
        self.reload_icons();
    }

    fn reload_icons(&mut self) {
        if !self.defer_while_hidden() {
            self.write_icons();
        }
    }

    fn write_icons(&mut self) {
        let loaded = self.item_icons();
        self.dock
            .set_items(view::dock_items(&self.config.items, &loaded));
        if let Some(settings) = &self.settings {
            settings.show_item_icons(view::item_views(&self.config.items, &loaded));
        }
    }

    fn bin_is_full(&mut self) -> bool {
        if let Some(full) = self.bin_full {
            return full;
        }
        let full = match shell::recycle_bin_items() {
            Ok(items) => items > 0,
            Err(error) => {
                warn!(%error, "recycle bin could not be counted");
                false
            }
        };
        self.bin_full = Some(full);
        full
    }

    fn has_recycle_bin(&self) -> bool {
        self.config
            .items
            .iter()
            .any(|item| presets::is_recycle_bin(&item.target))
    }

    fn item_icons(&mut self) -> Vec<ItemIcon> {
        let px = self.icon_px;
        let bin_full = self.has_recycle_bin() && self.bin_is_full();
        let reachability = &self.reachability;
        let presence = |path: &str| reachability.presence(path);
        let mut loaded = Vec::with_capacity(self.config.items.len());
        self.missing_targets.clear();
        for item in &self.config.items {
            let request = icon_cache::plan(
                &presets::shown_when(item, bin_full),
                &expand_environment,
                &presence,
            );
            if request.target_missing {
                self.missing_targets.push(item.id);
            }
            let image = if request.load == IconLoad::Placeholder || px == 0 {
                None
            } else {
                self.icons.get_or_load(&request.key, px, || {
                    debug!(key = ?request.key, px, "icon extracted");
                    view::load_icon(&request.load, px)
                })
            };
            loaded.push(ItemIcon {
                image,
                target_missing: request.target_missing,
            });
        }
        loaded
    }

    fn item_views(&mut self) -> Vec<crate::DockItemView> {
        let loaded = self.item_icons();
        view::item_views(&self.config.items, &loaded)
    }

    fn recycle_bin_changed(&mut self) {
        let previous = self.bin_full.take();
        let keys: Vec<IconKey> = self
            .config
            .items
            .iter()
            .filter(|item| presets::is_recycle_bin(&item.target))
            .map(|item| IconKey::Path(item.target.location().to_lowercase()))
            .collect();
        if keys.is_empty() {
            return;
        }
        let full = self.bin_is_full();
        info!(full, "recycle bin changed");
        for key in &keys {
            self.icons.invalidate(key);
        }
        self.reload_icons();
        if previous != Some(full) {
            self.refresh_preview();
        }
    }

    fn item_menu_kind(&mut self, id: ItemId) -> menu::ItemMenu {
        let Some(item) = self.config.item(id) else {
            return menu::ItemMenu::Plain;
        };
        if item.is_separator() {
            menu::ItemMenu::Separator
        } else if presets::is_recycle_bin(&item.target) {
            menu::ItemMenu::RecycleBin {
                has_items: self.recycle_bin_now_has_items(),
            }
        } else {
            menu::ItemMenu::Plain
        }
    }

    fn recycle_bin_now_has_items(&mut self) -> bool {
        let previous = self.bin_full.take();
        let full = self.bin_is_full();
        if previous.is_some_and(|previous| previous != full) {
            info!(full, "recycle bin state corrected");
            self.icons
                .invalidate(&IconKey::Path(presets::RECYCLE_BIN.to_lowercase()));
            self.reload_icons();
        }
        full
    }

    fn present_layout(&self) {
        if !self.defer_while_hidden() {
            self.write_layout();
        }
    }

    fn write_layout(&self) {
        let settings = &self.config.dock;
        self.dock.set_icon_size(settings.icon_size as f32);
        self.dock.set_tile_padding(TILE_PADDING as f32);
        self.dock.set_tile_spacing(settings.spacing as f32);
        self.dock
            .set_separator_width(settings.separator_width as f32);
        self.dock.set_dock_padding(DOCK_PADDING as f32);
        self.dock.set_vertical(!settings.edge.is_horizontal());
        self.write_theme();
    }

    fn present_theme(&self) {
        if !self.defer_while_hidden() {
            self.write_theme();
        }
    }

    fn write_theme(&self) {
        let system = system_dark(self.dock.window());
        let look = frame_look(self.config.theme, self.config.dock.framed, system);
        if let Some(dark) = look.dark {
            self.dock.set_dark(dark);
        }
        self.dock.set_framed(look.framed);
        debug!(theme = ?self.config.theme, ?system, ?look, "dock theme written");
    }

    // Slint keeps repainting a window it believes is visible until the paint arrives, and a window
    // hidden with SetWindowPos never gets one; changes wait until the dock is shown instead.
    fn defer_while_hidden(&self) -> bool {
        let hidden = self.startup_hidden
            || self
                .surface
                .as_ref()
                .is_some_and(|surface| !surface.is_visible());
        if hidden {
            self.dock_stale.set(true);
        }
        hidden
    }

    // Under auto-hide Slint still shows the window once at startup and the hide only follows when
    // its handle is known, so it starts as a transparent 1x1 window. It has to stay on screen until
    // it has painted: a window hidden before its first paint leaves Slint redrawing at the refresh
    // rate for good.
    pub fn park_for_startup(&self) {
        if self.startup_hidden {
            let dock = self.placement.as_ref().map_or((0, 0), |placement| {
                (placement.layout.dock.left, placement.layout.dock.top)
            });
            let window = self.dock.window();
            window.set_position(PhysicalPosition::new(dock.0, dock.1));
            window.set_size(PhysicalSize::new(1, 1));
        }
    }

    fn dock_painted(&mut self) {
        self.paint_timer.stop();
        if self.first_paint.painted() {
            self.change_surface("hidden", DockSurface::hide);
        }
    }

    fn apply_placement(&self) {
        self.apply_dock_bounds();
        self.sync_trigger();
    }

    fn apply_dock_bounds(&self) {
        if !self.defer_while_hidden() {
            self.write_bounds();
        }
    }

    fn write_bounds(&self) {
        let Some(placement) = &self.placement else {
            return;
        };
        let dock = placement.layout.dock;
        let window = self.dock.window();
        window.set_position(PhysicalPosition::new(dock.left, dock.top));
        window.set_size(PhysicalSize::new(dock.width() as u32, dock.height() as u32));
    }

    fn sync_trigger(&self) {
        let Some(placement) = &self.placement else {
            return;
        };
        let armed = self.surface.is_some()
            && visibility::trigger_armed(self.visibility, self.config.dock.behavior);
        let result = if armed {
            info!(region = %placement.layout.trigger, "trigger armed");
            self.trigger.show_at(to_platform(placement.layout.trigger))
        } else {
            info!("trigger disarmed");
            self.trigger.hide()
        };
        if let Err(error) = result {
            warn!(armed, %error, "trigger update failed");
        }
    }

    fn schedule_verify(&self) {
        let events = self.events.clone();
        self.verify_timer
            .start(TimerMode::SingleShot, VERIFY_DELAY, move || {
                events.post(AppEvent::VerifyPlacement)
            });
    }

    fn verify_placement(&mut self) {
        let (Some(surface), Some(placement)) = (&self.surface, &self.placement) else {
            return;
        };
        if self.dock_stale.get() {
            return;
        }
        let actual = match surface.bounds() {
            Ok(bounds) => to_geometry(bounds),
            Err(error) => {
                warn!(%error, "dock bounds unavailable");
                return;
            }
        };
        let window_dpi = surface.dpi();
        if actual == placement.layout.dock && window_dpi == placement.dpi {
            info!(
                monitor = %placement.screen_id,
                name = %placement.screen_name,
                dpi = window_dpi,
                matched = ?placement.matched,
                actual = %actual,
                style_corrections = surface.style_corrections(),
                "placement verified"
            );
            return;
        }
        if self.reapplied >= MAX_REAPPLY {
            error!(
                expected = %placement.layout.dock,
                actual = %actual,
                window_dpi,
                "placement did not converge"
            );
            return;
        }
        warn!(
            expected = %placement.layout.dock,
            actual = %actual,
            window_dpi,
            expected_dpi = placement.dpi,
            "placement mismatch, re-applying"
        );
        self.reapplied += 1;
        self.apply_placement();
        self.schedule_verify();
    }

    fn attach_surface(&mut self, handle: isize) {
        match DockSurface::attach(handle) {
            Ok(surface) => {
                info!(hwnd = format_args!("{handle:#x}"), "dock surface attached");
                self.surface = Some(surface);
                self.present_theme();
                self.apply_dock_bounds();
                self.change_surface("lowered", DockSurface::lower);
                self.start_visibility();
                if self.startup_hidden {
                    let events = self.events.clone();
                    self.paint_timer
                        .start(TimerMode::SingleShot, PAINT_FALLBACK, move || {
                            events.post(AppEvent::DockPainted)
                        });
                }
                self.schedule_verify();
                self.register_fullscreen_sources();
                self.check_fullscreen();
            }
            Err(error) => error!(%error, "dock surface attach failed"),
        }
    }

    fn start_visibility(&mut self) {
        let transition = visibility::startup(self.config.dock.behavior);
        info!(state = ?transition.state, behavior = ?transition.behavior, "visibility started");
        self.visibility = transition.state;
        for effect in transition.effects {
            self.execute(effect);
        }
    }

    fn drive(&mut self, event: VisibilityEvent) {
        if self.surface.is_none() {
            return;
        }
        let transition = visibility::transition(self.visibility, event, self.config.dock.behavior);
        if transition.state != self.visibility {
            debug!(from = ?self.visibility, to = ?transition.state, ?event, "visibility changed");
        }
        self.visibility = transition.state;
        self.config.dock.behavior = transition.behavior;
        for effect in transition.effects {
            self.execute(effect);
        }
        self.update_label();
    }

    fn anchored_bounds(&self, anchor: LogicalRect, logical: Size, gap: f32) -> Option<(Rect, u32)> {
        let placement = self.placement.as_ref()?;
        let dpi = placement.dpi;
        let size = Size {
            width: geometry::to_physical(dpi, logical.width as f32),
            height: geometry::to_physical(dpi, logical.height as f32),
        };
        let dock = placement.layout.dock;
        let tile = Rect::from_origin_size(
            dock.left + geometry::to_physical(dpi, anchor.x),
            dock.top + geometry::to_physical(dpi, anchor.y),
            geometry::to_physical(dpi, anchor.width).max(1),
            geometry::to_physical(dpi, anchor.height).max(1),
        );
        let edge = self.config.dock.edge;
        let gap = geometry::to_physical(dpi, gap);
        let area = geometry::beside_dock(placement.area, dock, edge, gap);
        Some((geometry::popup_rect(tile, size, edge, gap, area), dpi))
    }

    fn execute(&mut self, effect: VisibilityEffect) {
        match effect {
            VisibilityEffect::CancelLowerTimer => self.lower_timer.stop(),
            VisibilityEffect::StartLowerTimer => self.start_lower_timer(),
            VisibilityEffect::ClosePopups => {
                if let Some(popup) = self.popup.take() {
                    popup.close("dock suppressed");
                }
            }
            VisibilityEffect::Show => {
                self.startup_hidden = false;
                self.first_paint.shown();
                let stale = self.dock_stale.take();
                if stale {
                    self.write_layout();
                    self.write_bounds();
                    self.write_icons();
                }
                self.change_surface("shown", DockSurface::show);
                self.dock.window().request_redraw();
                if stale {
                    self.schedule_verify();
                }
            }
            VisibilityEffect::Hide => {
                if self.first_paint.hide_now() {
                    self.change_surface("hidden", DockSurface::hide);
                }
            }
            VisibilityEffect::RaiseTopmost => self.change_surface("raised", DockSurface::raise),
            VisibilityEffect::Lower => self.change_surface("lowered", DockSurface::lower),
            VisibilityEffect::ArmTrigger | VisibilityEffect::DisarmTrigger => self.sync_trigger(),
        }
    }

    fn start_lower_timer(&self) {
        let events = self.events.clone();
        let delay = Duration::from_millis(u64::from(self.config.dock.lower_delay_ms));
        self.lower_timer
            .start(TimerMode::SingleShot, delay, move || {
                events.post(AppEvent::LowerTimerElapsed)
            });
    }

    fn change_surface<E: Display>(
        &self,
        outcome: &'static str,
        operation: impl FnOnce(&DockSurface) -> Result<(), E>,
    ) {
        let Some(surface) = &self.surface else {
            return;
        };
        let foreground = window::foreground_window_id();
        match operation(surface) {
            Ok(()) => info!(topmost = surface.is_topmost(), "dock {outcome}"),
            Err(error) => warn!(outcome, %error, "dock visibility change failed"),
        }
        if cfg!(debug_assertions) {
            let after = window::foreground_window_id();
            if after != foreground {
                warn!(
                    outcome,
                    before = format_args!("{foreground:#x}"),
                    after = format_args!("{after:#x}"),
                    "foreground window changed"
                );
            }
        }
    }

    fn pointer_inside(&self) -> bool {
        let (Some(cursor), Some(placement)) = (window::cursor_position(), &self.placement) else {
            return false;
        };
        let point = Point {
            x: cursor.x,
            y: cursor.y,
        };
        placement.layout.dock.contains(point) || placement.layout.trigger.contains(point)
    }
}

fn screen_of(monitor: &MonitorInfo) -> Screen {
    Screen {
        id: monitor.id().to_owned(),
        name: monitor.friendly_name.clone(),
        bounds: to_geometry(monitor.bounds),
        work_area: to_geometry(monitor.work_area),
        dpi: monitor.dpi,
        primary: monitor.primary,
    }
}

pub(super) fn to_geometry(rect: PlatformRect) -> Rect {
    Rect::new(rect.left, rect.top, rect.right, rect.bottom)
}

fn to_platform(rect: Rect) -> PlatformRect {
    PlatformRect::new(rect.left, rect.top, rect.right, rect.bottom)
}
