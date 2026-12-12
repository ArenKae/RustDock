use std::time::Duration;

use slint::TimerMode;
use tracing::{debug, error, info, warn};

use super::{App, screen_of, to_platform};
use crate::app::events::{AppEvent, SettingsEvent};
use crate::app::geometry::{self, Rect, Screen};
use crate::app::menu::MenuAction;
use crate::app::settings::{SettingsContext, SettingsSession, SettingsTab};
use crate::app::settings_form::{self, DockForm, ItemForm, ItemKind};
use crate::app::view;
use crate::app::visibility::VisibilityEvent;
use crate::model::config::Config;
use crate::model::dock_item::{DockItem, IconSource, ItemId};
use crate::model::presets::{self, PresetFolder};
use crate::platform::windows::monitor;
use crate::platform::windows::picker::PickOwner;
use crate::platform::windows::shell::{self, KnownFolder, PickKind, expand_environment};
use crate::services::autostart::SchedulerStore;
use crate::services::icon_cache::IconLoad;
use crate::services::{config_store, icon_cache, launcher};

const COMMIT_DELAY: Duration = Duration::from_millis(400);
const SETTINGS_SIZE: (f32, f32) = (1000.0, 720.0);
const PREVIEW_PX: u32 = 128;
const ALL_FILES: PickKind<'static> = PickKind::File {
    filters: &[("All files", "*.*")],
};
const ICON_FILES: PickKind<'static> = PickKind::File {
    filters: &[("Icons and PNG images", "*.ico;*.png")],
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PickPurpose {
    Target(ItemId),
    WorkingDirectory(ItemId),
    Icon(ItemId, IconSlot),
    ExportConfig,
    ImportConfig,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum IconSlot {
    Main,
    Full,
}

impl App {
    pub(super) fn menu_action(&mut self, action: MenuAction) {
        info!(?action, "menu action");
        match action {
            MenuAction::EmptyRecycleBin { .. } => {
                if let Err(error) = shell::empty_recycle_bin() {
                    warn!(%error, "recycle bin thread could not start");
                }
            }
            MenuAction::ItemSettings(id) => self.open_settings(SettingsTab::Items, Some(id)),
            MenuAction::ChangeIcon(id) => {
                let slot = self.shown_icon_slot(id);
                self.start_pick(PickPurpose::Icon(id, slot), "Choose an icon", ICON_FILES)
            }
            MenuAction::DockSettings => self.open_settings(SettingsTab::Dock, None),
            MenuAction::Quit => self.shutdown("quit", true),
        }
    }

    pub(super) fn settings_event(&mut self, generation: u32, event: SettingsEvent) {
        if !self
            .settings
            .as_ref()
            .is_some_and(|settings| settings.generation() == generation)
        {
            debug!(generation, ?event, "stale settings event ignored");
            return;
        }
        match event {
            SettingsEvent::Ready { handle } => {
                if let Some(settings) = &mut self.settings {
                    settings.attach(handle);
                }
            }
            SettingsEvent::Closed => {
                self.flush_typed_numbers();
                self.commit_edits();
                if let Some(settings) = self.settings.take() {
                    settings.close();
                }
                self.discard_unfilled_items();
            }
            SettingsEvent::DockChanged => self.dock_settings_changed(),
            SettingsEvent::ItemSelected { index } => {
                if let Some(settings) = &self.settings {
                    settings.select(&self.config, index);
                }
                self.refresh_preview();
            }
            SettingsEvent::ItemChanged => self.item_edited(),
            SettingsEvent::AddProgram => self.add_unfilled_item(settings_form::empty_program()),
            SettingsEvent::AddFolder => self.add_unfilled_item(settings_form::empty_folder()),
            SettingsEvent::AddSeparator => self.add_item(DockItem::separator(ItemId(0))),
            SettingsEvent::AddPreset => self.add_preset(),
            SettingsEvent::RemoveItem => {
                if let Some(id) = self.selected_item() {
                    self.remove_item(id);
                }
            }
            SettingsEvent::MoveItem { earlier } => self.move_item(earlier),
            SettingsEvent::BrowseTarget => self.browse_target(),
            SettingsEvent::BrowseWorkingDirectory => {
                if let Some(id) = self.selected_item() {
                    self.start_pick(
                        PickPurpose::WorkingDirectory(id),
                        "Choose the start folder",
                        PickKind::Folder,
                    );
                }
            }
            SettingsEvent::BrowseIcon => self.browse_icon(IconSlot::Main),
            SettingsEvent::BrowseFullIcon => self.browse_icon(IconSlot::Full),
            SettingsEvent::ResetIcon => self.reset_icon(IconSlot::Main),
            SettingsEvent::ResetFullIcon => self.reset_icon(IconSlot::Full),
            SettingsEvent::OpenConfigFolder => self.open_config_folder(),
            SettingsEvent::ExportConfig => self.export_config(),
            SettingsEvent::ImportConfig => self.import_config(),
            SettingsEvent::AutostartChanged => self.autostart_changed(),
            SettingsEvent::SystemThemeChanged => {
                if let Some(settings) = &self.settings {
                    settings.sync_theme();
                }
            }
        }
    }

    fn autostart_changed(&mut self) {
        let Some(wanted) = self
            .settings
            .as_ref()
            .map(SettingsSession::autostart_wanted)
        else {
            return;
        };
        let result = if wanted {
            self.autostart.enable(&mut SchedulerStore)
        } else {
            self.autostart.disable(&mut SchedulerStore)
        };
        match result {
            Ok(()) => info!(
                wanted,
                task = self.autostart.task_name(),
                command = self.autostart.command(),
                "startup task changed"
            ),
            Err(error) => warn!(
                %error,
                wanted,
                task = self.autostart.task_name(),
                "the startup task could not be changed"
            ),
        }
        self.show_autostart_state();
    }

    pub(super) fn commit_edits(&mut self) {
        if !self.commit_pending {
            return;
        }
        self.commit_pending = false;
        self.commit_timer.stop();
        let settled = self.settle_new_items();
        if let Some(id) = self.selected_item().filter(|id| settled.contains(id)) {
            self.refill_editor(id);
        }
        self.reload_icons();
        self.refresh_preview();
        self.save();
    }

    pub(super) fn open_settings(&mut self, tab: SettingsTab, select: Option<ItemId>) {
        let items = self.item_views();
        if let Some(settings) = &mut self.settings {
            settings.show_tab(tab);
            if select.is_some() {
                settings.fill_items(&self.config, items, select);
            }
            settings.bring_to_front();
            self.refresh_preview();
            self.show_autostart_state();
            return;
        }
        let screens: Vec<Screen> = monitor::enumerate().iter().map(screen_of).collect();
        let bounds = self
            .placement
            .as_ref()
            .map(|placement| (centered(placement.area, placement.dpi), placement.dpi));
        self.settings_generation = self.settings_generation.wrapping_add(1);
        let context = SettingsContext {
            config: &self.config,
            items: items.clone(),
            screens,
            bounds,
        };
        match SettingsSession::open(self.settings_generation, context, &self.roles, &self.events) {
            Ok(mut settings) => {
                settings.show_tab(tab);
                if select.is_some() {
                    settings.fill_items(&self.config, items, select);
                }
                info!(?tab, "settings opened");
                self.settings = Some(settings);
                self.refresh_preview();
                self.show_autostart_state();
            }
            Err(error) => error!(%error, "settings window could not be created"),
        }
    }

    pub(super) fn refresh_preview(&mut self) {
        let Some(item) = self
            .settings
            .as_ref()
            .and_then(SettingsSession::selected)
            .and_then(|id| self.config.item(id))
            .cloned()
        else {
            if let Some(settings) = &self.settings {
                settings.set_previews(None, None, None);
            }
            return;
        };
        let is_bin = presets::is_recycle_bin(&item.target);
        let current_full = is_bin && self.bin_is_full();
        let reachability = &self.reachability;
        let preview = |bin_full: bool| {
            let presence = |path: &str| reachability.presence(path);
            let mut request = icon_cache::plan(
                &presets::shown_when(&item, bin_full),
                &expand_environment,
                &presence,
            );
            if is_bin && bin_full != current_full && matches!(request.load, IconLoad::ShellItem(_))
            {
                request.load = IconLoad::RecycleBinStock { full: bin_full };
            }
            view::load_icon(&request.load, PREVIEW_PX)
        };
        let (empty, full) = if is_bin {
            (preview(false), preview(true))
        } else {
            (None, None)
        };
        if let Some(settings) = &self.settings {
            settings.set_previews(preview(current_full), empty, full);
        }
    }

    pub(super) fn shown_icon_slot(&mut self, id: ItemId) -> IconSlot {
        let is_bin = self
            .config
            .item(id)
            .is_some_and(|item| presets::is_recycle_bin(&item.target));
        if is_bin && self.bin_is_full() {
            IconSlot::Full
        } else {
            IconSlot::Main
        }
    }

    fn open_config_folder(&self) {
        let folder = config_store::folder(&self.persistence.path);
        if let Err(error) = std::fs::create_dir_all(&folder) {
            warn!(folder = %folder.display(), %error, "config folder could not be created");
        }
        launcher::open_path(&folder.to_string_lossy(), self.explorer_area());
    }

    fn browse_icon(&mut self, slot: IconSlot) {
        if let Some(id) = self.selected_item() {
            self.start_pick(PickPurpose::Icon(id, slot), "Choose an icon", ICON_FILES);
        }
    }

    fn reset_icon(&mut self, slot: IconSlot) {
        if let Some(id) = self.selected_item() {
            self.set_item_icon(id, slot, IconSource::Auto);
        }
    }

    pub(super) fn flush_typed_numbers(&mut self) {
        let Some(settings) = &self.settings else {
            return;
        };
        settings.commit_numbers();
        if settings.read_dock() != DockForm::from_config(&self.config, settings.monitors()) {
            self.dock_settings_changed();
        }
    }

    fn selected_item(&self) -> Option<ItemId> {
        self.settings.as_ref()?.selected()
    }

    fn dock_settings_changed(&mut self) {
        let Some(settings) = &self.settings else {
            return;
        };
        let form = settings.read_dock();
        let previous_behavior = self.config.dock.behavior;
        let previous_monitor = self.config.dock.monitor.clone();
        let previous_theme = self.config.theme;
        form.apply(&mut self.config, settings.monitors());
        settings.refresh_hint();
        if self.config.theme != previous_theme
            && let Some(settings) = &mut self.settings
        {
            settings.apply_theme(self.config.theme);
        }
        let behavior = self.config.dock.behavior;
        self.config.dock.behavior = previous_behavior;
        if self.config.dock.monitor != previous_monitor {
            self.persistence.stored_monitor = self.config.dock.monitor.clone();
        }
        info!(?form, "dock settings changed");
        self.relayout();
        if behavior != previous_behavior {
            self.drive(VisibilityEvent::BehaviorChanged(behavior));
        }
        self.save();
    }

    fn item_edited(&mut self) {
        let Some(settings) = &self.settings else {
            return;
        };
        let Some(id) = settings.selected() else {
            return;
        };
        let form = settings.read_item();
        let Some(item) = self.config.item_mut(id) else {
            return;
        };
        form.apply(item);
        settings.rename(item);
        debug!(?id, "item edited");
        self.schedule_commit();
    }

    fn schedule_commit(&mut self) {
        self.commit_pending = true;
        let events = self.events.clone();
        self.commit_timer
            .start(TimerMode::SingleShot, COMMIT_DELAY, move || {
                events.post(AppEvent::CommitEdits)
            });
    }

    fn add_item(&mut self, item: DockItem) {
        let label = item.label.clone();
        let id = self.insert_after_selection(item);
        info!(?id, %label, "item added");
        self.items_changed(Some(id));
    }

    fn insert_after_selection(&mut self, item: DockItem) -> ItemId {
        let index = self.config.insertion_index(self.selected_item());
        self.config.insert_item(index, item)
    }

    fn add_unfilled_item(&mut self, item: DockItem) {
        let id = self.insert_after_selection(item);
        self.unfilled.push(id);
        info!(?id, "item added without a target");
        self.items_changed(Some(id));
        if let Some(settings) = &self.settings {
            settings.request_target_focus();
        }
    }

    fn settle_new_items(&mut self) -> Vec<ItemId> {
        let config = &mut self.config;
        let mut settled = Vec::new();
        self.unfilled.retain(|id| {
            let Some(item) = config.item_mut(*id) else {
                return false;
            };
            if !item.has_target() {
                return true;
            }
            if settings_form::settle(item) {
                info!(?id, label = %item.label, "item named from its target");
                settled.push(*id);
            }
            false
        });
        settled
    }

    fn discard_unfilled_items(&mut self) {
        self.unfilled.clear();
        if self.config.remove_unfilled_items() {
            info!("items still without a target discarded");
            self.items_changed(None);
        }
    }

    fn refill_editor(&mut self, id: ItemId) {
        if self.selected_item() != Some(id) {
            return;
        }
        let items = self.item_views();
        if let Some(settings) = &mut self.settings {
            settings.fill_items(&self.config, items, Some(id));
        }
    }

    fn add_preset(&mut self) {
        let Some(preset) = self.settings.as_ref().and_then(SettingsSession::preset) else {
            return;
        };
        let resolve = |folder: PresetFolder| {
            let known = match folder {
                PresetFolder::Desktop => KnownFolder::Desktop,
                PresetFolder::Documents => KnownFolder::Documents,
                PresetFolder::Downloads => KnownFolder::Downloads,
            };
            shell::known_folder(known)
                .ok()
                .map(|path| path.to_string_lossy().into_owned())
        };
        match preset.item(ItemId(0), &resolve) {
            Some(item) => self.add_item(item),
            None => warn!(?preset, "preset folder could not be resolved"),
        }
    }

    fn remove_item(&mut self, id: ItemId) {
        let Some(index) = self.config.position(id) else {
            return;
        };
        if let Some(removed) = self.config.remove_item(id) {
            info!(?id, label = %removed.label, "item removed");
        }
        let neighbor = self
            .config
            .items
            .get(index.min(self.config.items.len().saturating_sub(1)))
            .map(|item| item.id);
        self.items_changed(neighbor);
    }

    fn move_item(&mut self, earlier: bool) {
        let Some(id) = self.selected_item() else {
            return;
        };
        if self.config.move_item(id, earlier) {
            info!(?id, earlier, "item moved");
            self.items_changed(Some(id));
        }
    }

    fn items_changed(&mut self, select: Option<ItemId>) {
        self.commit_pending = false;
        self.commit_timer.stop();
        self.settle_new_items();
        self.sync_recycle_bin_watch();
        self.relayout();
        self.save();
        if self.settings.is_some() {
            let items = self.item_views();
            if let Some(settings) = &mut self.settings {
                settings.fill_items(&self.config, items, select);
            }
            self.refresh_preview();
        }
    }

    fn set_item_icon(&mut self, id: ItemId, slot: IconSlot, icon: IconSource) {
        let Some(item) = self.config.item_mut(id) else {
            return;
        };
        let target = match slot {
            IconSlot::Main => &mut item.icon,
            IconSlot::Full => &mut item.full_icon,
        };
        *target = icon;
        let path = match target {
            IconSource::Custom { path } => path.clone(),
            IconSource::Auto => String::new(),
        };
        info!(?id, ?slot, icon = %path, "item icon changed");
        if let Some(settings) = &self.settings
            && settings.selected() == Some(id)
        {
            match slot {
                IconSlot::Main => settings.set_icon(&path),
                IconSlot::Full => settings.set_full_icon(&path),
            }
        }
        self.commit_pending = true;
        self.commit_edits();
    }

    fn browse_target(&mut self) {
        let Some((id, kind)) = self
            .selected_item()
            .and_then(|id| self.config.item(id))
            .map(|item| (item.id, ItemKind::of(&item.target)))
        else {
            return;
        };
        match kind {
            ItemKind::Program | ItemKind::File => {
                self.start_pick(PickPurpose::Target(id), "Choose the target", ALL_FILES)
            }
            ItemKind::Folder => self.start_pick(
                PickPurpose::Target(id),
                "Choose the folder",
                PickKind::Folder,
            ),
            ItemKind::Shell | ItemKind::Separator => {}
        }
    }

    pub(super) fn start_pick(
        &mut self,
        purpose: PickPurpose,
        title: &str,
        kind: PickKind<'static>,
    ) {
        if let Some((_, pending)) = self.pending_pick {
            info!(?pending, "a file picker is already open");
            return;
        }
        let owner = match self.settings.as_ref().and_then(SettingsSession::handle) {
            Some(handle) => Some(PickOwner::Window(handle)),
            None => self
                .placement
                .as_ref()
                .map(|placement| PickOwner::CenteredIn(to_platform(placement.work_area))),
        };
        match self.picker.open(owner, title, kind) {
            Ok(request) => {
                info!(title, ?purpose, "file picker opened");
                self.pending_pick = Some((request, purpose));
            }
            Err(error) => warn!(%error, "file picker could not start"),
        }
    }

    pub(super) fn pick_finished(&mut self, request: u32) {
        let result = self.picker.take(request);
        let Some((_, purpose)) = self.pending_pick.filter(|(pending, _)| *pending == request)
        else {
            return;
        };
        self.pending_pick = None;
        let path = match result {
            Some(Ok(Some(path))) => {
                info!(%path, "file picker chose a path");
                path
            }
            Some(Ok(None)) => {
                info!("file picker cancelled");
                return;
            }
            Some(Err(error)) => {
                warn!(%error, "file picker failed");
                return;
            }
            None => return,
        };
        match purpose {
            PickPurpose::Target(id) => self.update_item(id, |form| form.target = path),
            PickPurpose::WorkingDirectory(id) => {
                self.update_item(id, |form| form.working_directory = path)
            }
            PickPurpose::Icon(id, slot) => {
                self.set_item_icon(id, slot, IconSource::Custom { path })
            }
            PickPurpose::ExportConfig => self.finish_export(&path),
            PickPurpose::ImportConfig => self.finish_import(&path),
        }
    }

    fn update_item(&mut self, id: ItemId, change: impl FnOnce(&mut ItemForm)) {
        let Some(item) = self.config.item_mut(id) else {
            return;
        };
        let mut form = ItemForm::from_item(item);
        change(&mut form);
        form.apply(item);
        info!(?id, "item updated from the file picker");
        self.refill_editor(id);
        self.commit_pending = true;
        self.commit_edits();
    }

    pub(super) fn relayout(&mut self) {
        self.present_layout();
        self.place();
        self.reload_icons();
    }

    pub(super) fn stored_config(&self) -> Config {
        let mut stored = self.config.clone();
        stored.dock.monitor = self.persistence.stored_monitor.clone();
        stored
    }

    pub(super) fn save(&self) -> bool {
        if !self.persistence.enabled {
            warn!("config not saved: saving is disabled for this session");
            return false;
        }
        let stored = self.stored_config();
        match config_store::save(&self.persistence.path, &stored) {
            Ok(()) => {
                info!(path = %self.persistence.path.display(), "config saved");
                true
            }
            Err(error) => {
                warn!(%error, path = %self.persistence.path.display(), "config could not be saved");
                false
            }
        }
    }
}

fn centered(area: Rect, dpi: u32) -> Rect {
    let width = geometry::to_physical(dpi, SETTINGS_SIZE.0).min(area.width());
    let height = geometry::to_physical(dpi, SETTINGS_SIZE.1).min(area.height());
    Rect::from_origin_size(
        area.left + (area.width() - width) / 2,
        area.top + (area.height() - height) / 2,
        width,
        height,
    )
}
