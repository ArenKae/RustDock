use std::error::Error;
use std::ops::RangeInclusive;
use std::rc::Rc;

use slint::winit_030::winit::event::WindowEvent;
use slint::winit_030::winit::window::Theme;
use slint::winit_030::{EventResult, WinitWindowAccessor};
use slint::{CloseRequestResponse, ComponentHandle, Image, Model, ModelRc, SharedString, VecModel};
use tracing::{info, warn};

use super::backend::{WindowRole, WindowRoles};
use super::dispatcher::Dispatcher;
use super::events::{AppEvent, SettingsEvent};
use super::geometry::{Rect, Screen};
use super::popup::{apply_bounds, watch_handle};
use super::settings_form::{
    self, ALIGNMENTS, BEHAVIORS, DockForm, EDGES, FOLDER_MODES, ItemForm, ItemKind, LABEL_MODES,
    MonitorChoice, THEME_MODES,
};
use super::theme::effective_dark;
use crate::model::config::{
    Config, ICON_SIZE_RANGE, LOWER_DELAY_RANGE, MARGIN_RANGE, OFFSET_RANGE, SEPARATOR_WIDTH_RANGE,
    SPACING_RANGE, STACK_MAX_ITEMS_RANGE, STACK_NAME_LINES_RANGE, TRIGGER_THICKNESS_RANGE,
    ThemeMode,
};
use crate::model::dock_item::{DockItem, ItemId};
use crate::model::presets::{self, Preset};
use crate::platform::windows::window;
use crate::services::autostart::AutostartState;
use crate::{DockItemView, NumberRange, SettingsWindow};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsTab {
    Dock,
    Items,
}

type Post = Rc<dyn Fn(SettingsEvent)>;

pub struct SettingsSession {
    generation: u32,
    window: SettingsWindow,
    handle: Option<isize>,
    screens: Vec<Screen>,
    monitors: Vec<MonitorChoice>,
    theme: ThemeMode,
    item_ids: Vec<ItemId>,
    list: Rc<VecModel<DockItemView>>,
}

pub struct SettingsContext<'a> {
    pub config: &'a Config,
    pub items: Vec<DockItemView>,
    pub screens: Vec<Screen>,
    pub bounds: Option<(Rect, u32)>,
}

impl SettingsSession {
    pub fn open(
        generation: u32,
        context: SettingsContext<'_>,
        roles: &WindowRoles,
        events: &Dispatcher<AppEvent>,
    ) -> Result<Self, Box<dyn Error>> {
        let SettingsContext {
            config,
            items,
            screens,
            bounds,
        } = context;
        let post: Post = {
            let events = events.clone();
            Rc::new(move |event| events.post(AppEvent::Settings { generation, event }))
        };
        roles.expect_next(WindowRole::Regular);
        let window = SettingsWindow::new()?;
        window.set_edge_names(strings(&settings_form::names(&EDGES)));
        window.set_alignment_names(strings(&settings_form::names(&ALIGNMENTS)));
        window.set_behavior_names(strings(&settings_form::names(&BEHAVIORS)));
        window.set_label_mode_names(strings(&settings_form::names(&LABEL_MODES)));
        window.set_theme_names(strings(&settings_form::names(&THEME_MODES)));
        window.set_folder_mode_names(strings(&settings_form::names(&FOLDER_MODES)));
        window.set_offset_range(number_range(&OFFSET_RANGE));
        window.set_margin_range(number_range(&MARGIN_RANGE));
        window.set_icon_size_range(number_range(&ICON_SIZE_RANGE));
        window.set_spacing_range(number_range(&SPACING_RANGE));
        window.set_separator_width_range(number_range(&SEPARATOR_WIDTH_RANGE));
        window.set_lower_delay_range(number_range(&LOWER_DELAY_RANGE));
        window.set_trigger_thickness_range(number_range(&TRIGGER_THICKNESS_RANGE));
        window.set_stack_max_items_range(number_range(&STACK_MAX_ITEMS_RANGE));
        window.set_stack_name_lines_range(number_range(&STACK_NAME_LINES_RANGE));
        let presets: Vec<&str> = Preset::ALL.iter().map(|preset| preset.label()).collect();
        window.set_preset_names(strings(&presets));
        let list = Rc::new(VecModel::default());
        window.set_items(ModelRc::from(list.clone()));
        forward_callbacks(&window, &post);
        if let Some((rect, dpi)) = bounds {
            apply_bounds(window.window(), rect, dpi);
        }
        window.show()?;
        let send = Rc::clone(&post);
        watch_handle(&window, move |handle| send(SettingsEvent::Ready { handle }))?;

        let mut session = Self {
            generation,
            window,
            handle: None,
            screens,
            monitors: Vec::new(),
            theme: config.theme,
            item_ids: Vec::new(),
            list,
        };
        session.fill_dock(config);
        session.fill_items(config, items, None);
        Ok(session)
    }

    pub fn generation(&self) -> u32 {
        self.generation
    }

    pub fn handle(&self) -> Option<isize> {
        self.handle
    }

    pub fn attach(&mut self, handle: isize) {
        self.handle = Some(handle);
        if let Err(error) = window::set_app_icon(handle) {
            warn!(%error, "settings window icon could not be set");
        }
        self.sync_theme();
        let activated = window::activate(handle);
        info!(activated, "settings shown");
    }

    pub fn bring_to_front(&self) {
        if let Some(handle) = self.handle
            && !window::activate(handle)
        {
            warn!("settings window could not be brought to the front");
        }
    }

    pub fn show_tab(&self, tab: SettingsTab) {
        self.window.set_current_tab(match tab {
            SettingsTab::Dock => 0,
            SettingsTab::Items => 1,
        });
    }

    pub fn monitors(&self) -> &[MonitorChoice] {
        &self.monitors
    }

    pub fn commit_numbers(&self) {
        self.window.invoke_commit_numbers();
    }

    pub fn apply_theme(&mut self, theme: ThemeMode) {
        self.theme = theme;
        self.sync_theme();
    }

    pub fn sync_theme(&self) {
        let forced = self.theme.forced_dark();
        let system_dark = self
            .window
            .window()
            .with_winit_window(|native| {
                native.set_theme(forced.map(title_bar_theme));
                native.theme().map(|theme| theme == Theme::Dark)
            })
            .flatten();
        let dark = effective_dark(self.theme, system_dark);
        if let Some(dark) = dark {
            self.window.invoke_use_dark(dark);
        }
        info!(theme = ?self.theme, ?system_dark, ?dark, "settings theme applied");
    }

    pub fn show_autostart(&self, state: &AutostartState) {
        self.window.set_autostart(state.is_on());
        self.window.set_autostart_note(state.note().into());
    }

    pub fn autostart_wanted(&self) -> bool {
        self.window.get_autostart()
    }

    pub fn show_config_status(&self, message: &str, failed: bool) {
        self.window.set_config_status(message.into());
        self.window.set_config_status_failed(failed);
    }

    pub fn fill_dock(&mut self, config: &Config) {
        self.monitors = settings_form::monitor_choices(&self.screens, config.dock.monitor.as_ref());
        let labels: Vec<&str> = self
            .monitors
            .iter()
            .map(|choice| choice.label.as_str())
            .collect();
        let window = &self.window;
        window.set_monitor_names(strings(&labels));
        let form = DockForm::from_config(config, &self.monitors);
        window.set_monitor_index(form.monitor as i32);
        window.set_edge_index(form.edge as i32);
        window.set_alignment_index(form.alignment as i32);
        window.set_behavior_index(form.behavior as i32);
        window.set_label_mode_index(form.labels as i32);
        window.set_theme_index(form.theme as i32);
        window.set_framed(form.framed);
        window.set_offset(form.offset);
        window.set_margin(form.margin);
        window.set_icon_size(form.icon_size);
        window.set_spacing(form.spacing);
        window.set_separator_width(form.separator_width);
        window.set_use_work_area(form.use_work_area);
        window.set_lower_delay(form.lower_delay_ms);
        window.set_trigger_thickness(form.trigger_thickness);
        window.set_stack_max_items(form.stack_max_items);
        window.set_stack_show_hidden(form.stack_show_hidden);
        window.set_stack_name_lines(form.stack_name_lines);
        self.refresh_hint();
        self.apply_theme(config.theme);
    }

    pub fn read_dock(&self) -> DockForm {
        let window = &self.window;
        DockForm {
            monitor: index(window.get_monitor_index()),
            edge: index(window.get_edge_index()),
            alignment: index(window.get_alignment_index()),
            behavior: index(window.get_behavior_index()),
            labels: index(window.get_label_mode_index()),
            theme: index(window.get_theme_index()),
            framed: window.get_framed(),
            offset: window.get_offset(),
            margin: window.get_margin(),
            icon_size: window.get_icon_size(),
            spacing: window.get_spacing(),
            separator_width: window.get_separator_width(),
            use_work_area: window.get_use_work_area(),
            lower_delay_ms: window.get_lower_delay(),
            trigger_thickness: window.get_trigger_thickness(),
            stack_max_items: window.get_stack_max_items(),
            stack_show_hidden: window.get_stack_show_hidden(),
            stack_name_lines: window.get_stack_name_lines(),
        }
    }

    pub fn refresh_hint(&self) {
        let hint = settings_form::edge_hint(&self.read_dock(), &self.monitors, &self.screens);
        self.window.set_edge_hint(hint.into());
    }

    pub fn fill_items(
        &mut self,
        config: &Config,
        views: Vec<DockItemView>,
        select: Option<ItemId>,
    ) {
        self.item_ids = config.items.iter().map(|item| item.id).collect();
        self.list.set_vec(listed(views));
        let index = select.and_then(|id| self.item_ids.iter().position(|known| *known == id));
        self.window
            .set_selected_item(index.map_or(-1, |index| index as i32));
        self.fill_editor(config, index);
    }

    pub fn show_item_icons(&self, views: Vec<DockItemView>) {
        if views.len() != self.list.row_count() {
            return;
        }
        for (index, view) in listed(views).into_iter().enumerate() {
            self.list.set_row_data(index, view);
        }
        if let Some(view) = self.selected_view() {
            self.show_placeholder(&view);
        }
    }

    pub fn select(&self, config: &Config, index: usize) {
        self.fill_editor(config, Some(index));
    }

    pub fn set_previews(&self, current: Option<Image>, empty: Option<Image>, full: Option<Image>) {
        let window = &self.window;
        window.set_item_has_preview(current.is_some());
        window.set_item_preview(current.unwrap_or_default());
        window.set_item_has_preview_empty(empty.is_some());
        window.set_item_preview_empty(empty.unwrap_or_default());
        window.set_item_has_preview_full(full.is_some());
        window.set_item_preview_full(full.unwrap_or_default());
    }

    pub fn selected(&self) -> Option<ItemId> {
        usize::try_from(self.window.get_selected_item())
            .ok()
            .and_then(|index| self.item_ids.get(index).copied())
    }

    pub fn read_item(&self) -> ItemForm {
        let window = &self.window;
        ItemForm {
            label: window.get_item_label().into(),
            target: window.get_item_target().into(),
            arguments: window.get_item_arguments().into(),
            working_directory: window.get_item_working_directory().into(),
            run_as_admin: window.get_item_run_as_admin(),
            folder_mode: index(window.get_item_folder_mode()),
            icon: window.get_item_icon().into(),
            full_icon: window.get_item_icon_full().into(),
        }
    }

    pub fn request_target_focus(&self) {
        self.window.set_target_focus_requested(true);
    }

    pub fn set_icon(&self, path: &str) {
        self.window.set_item_icon(path.into());
    }

    pub fn set_full_icon(&self, path: &str) {
        self.window.set_item_icon_full(path.into());
    }

    pub fn rename(&self, item: &DockItem) {
        let Some(index) = self.item_ids.iter().position(|id| *id == item.id) else {
            return;
        };
        if let Some(mut view) = self.list.row_data(index) {
            view.label = list_label(&item.label).into();
            view.glyph = super::view::glyph(&item.label).into();
            self.list.set_row_data(index, view);
        }
        if let Some(view) = self.selected_view() {
            self.show_placeholder(&view);
        }
    }

    pub fn preset(&self) -> Option<Preset> {
        Preset::ALL
            .get(index(self.window.get_preset_index()))
            .copied()
    }

    pub fn close(self) {
        if let Err(error) = self.window.hide() {
            warn!(%error, "settings window could not be hidden");
        }
        info!("settings closed");
    }

    fn selected_view(&self) -> Option<DockItemView> {
        usize::try_from(self.window.get_selected_item())
            .ok()
            .and_then(|index| self.list.row_data(index))
    }

    fn show_placeholder(&self, view: &DockItemView) {
        self.window.set_item_glyph(view.glyph.clone());
        self.window.set_item_tint(view.tint);
        self.window.set_item_target_missing(view.target_missing);
    }

    fn fill_editor(&self, config: &Config, index: Option<usize>) {
        let Some(index) = index else {
            self.set_previews(None, None, None);
            return;
        };
        let Some(item) = config.items.get(index) else {
            return;
        };
        if let Some(view) = self.list.row_data(index) {
            self.show_placeholder(&view);
        }
        let form = ItemForm::from_item(item);
        let kind = ItemKind::of(&item.target);
        let window = &self.window;
        window.set_item_kind(kind.label().into());
        window.set_item_is_program(kind == ItemKind::Program);
        window.set_item_is_folder(kind == ItemKind::Folder);
        window.set_item_is_shell(kind == ItemKind::Shell);
        window.set_item_is_separator(kind == ItemKind::Separator);
        window.set_item_is_bin(presets::is_recycle_bin(&item.target));
        window.set_item_label(form.label.into());
        window.set_item_target(form.target.into());
        window.set_item_arguments(form.arguments.into());
        window.set_item_working_directory(form.working_directory.into());
        window.set_item_run_as_admin(form.run_as_admin);
        window.set_item_folder_mode(form.folder_mode as i32);
        window.set_item_icon(form.icon.into());
        window.set_item_icon_full(form.full_icon.into());
    }
}

fn list_label(label: &str) -> String {
    if label.trim().is_empty() {
        "(no label)".to_owned()
    } else {
        label.to_owned()
    }
}

fn listed(views: Vec<DockItemView>) -> Vec<DockItemView> {
    views
        .into_iter()
        .map(|mut view| {
            view.label = list_label(&view.label).into();
            view
        })
        .collect()
}

fn index(value: i32) -> usize {
    usize::try_from(value).unwrap_or(0)
}

fn title_bar_theme(dark: bool) -> Theme {
    if dark { Theme::Dark } else { Theme::Light }
}

fn number_range<T: Copy + Into<i64>>(range: &RangeInclusive<T>) -> NumberRange {
    let bound = |value: T| i32::try_from(value.into()).unwrap_or(i32::MAX);
    NumberRange {
        minimum: bound(*range.start()),
        maximum: bound(*range.end()),
    }
}

fn strings(values: &[&str]) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(
        values
            .iter()
            .map(|value| SharedString::from(*value))
            .collect::<Vec<_>>(),
    ))
}

fn forward_callbacks(window: &SettingsWindow, post: &Post) {
    let send = Rc::clone(post);
    window.on_dock_changed(move || send(SettingsEvent::DockChanged));
    let send = Rc::clone(post);
    window.on_item_selected(move |index| {
        if let Ok(index) = usize::try_from(index) {
            send(SettingsEvent::ItemSelected { index });
        }
    });
    let send = Rc::clone(post);
    window.on_item_changed(move || send(SettingsEvent::ItemChanged));
    let send = Rc::clone(post);
    window.on_add_program(move || send(SettingsEvent::AddProgram));
    let send = Rc::clone(post);
    window.on_add_folder(move || send(SettingsEvent::AddFolder));
    let send = Rc::clone(post);
    window.on_add_preset(move || send(SettingsEvent::AddPreset));
    let send = Rc::clone(post);
    window.on_add_separator(move || send(SettingsEvent::AddSeparator));
    let send = Rc::clone(post);
    window.on_remove_item(move || send(SettingsEvent::RemoveItem));
    let send = Rc::clone(post);
    window.on_move_item(move |earlier| send(SettingsEvent::MoveItem { earlier }));
    let send = Rc::clone(post);
    window.on_browse_target(move || send(SettingsEvent::BrowseTarget));
    let send = Rc::clone(post);
    window.on_browse_working_directory(move || send(SettingsEvent::BrowseWorkingDirectory));
    let send = Rc::clone(post);
    window.on_browse_icon(move || send(SettingsEvent::BrowseIcon));
    let send = Rc::clone(post);
    window.on_reset_icon(move || send(SettingsEvent::ResetIcon));
    let send = Rc::clone(post);
    window.on_browse_icon_full(move || send(SettingsEvent::BrowseFullIcon));
    let send = Rc::clone(post);
    window.on_reset_icon_full(move || send(SettingsEvent::ResetFullIcon));
    let send = Rc::clone(post);
    window.on_open_config_folder(move || send(SettingsEvent::OpenConfigFolder));
    let send = Rc::clone(post);
    window.on_export_config(move || send(SettingsEvent::ExportConfig));
    let send = Rc::clone(post);
    window.on_import_config(move || send(SettingsEvent::ImportConfig));
    let send = Rc::clone(post);
    window.on_autostart_changed(move || send(SettingsEvent::AutostartChanged));
    let send = Rc::clone(post);
    window.window().on_close_requested(move || {
        send(SettingsEvent::Closed);
        CloseRequestResponse::KeepWindowShown
    });
    let send = Rc::clone(post);
    window.window().on_winit_window_event(move |_, event| {
        if matches!(event, WindowEvent::ThemeChanged(_)) {
            send(SettingsEvent::SystemThemeChanged);
        }
        EventResult::Propagate
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_title_bar_is_forced_only_with_a_forced_theme() {
        let bar = |theme: ThemeMode| theme.forced_dark().map(title_bar_theme);
        assert_eq!(bar(ThemeMode::System), None);
        assert_eq!(bar(ThemeMode::Light), Some(Theme::Light));
        assert_eq!(bar(ThemeMode::Dark), Some(Theme::Dark));
    }
}
