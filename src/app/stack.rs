use std::error::Error;
use std::rc::Rc;
use std::time::Duration;

use slint::{ComponentHandle, Image, Model, ModelRc, Timer, TimerMode, VecModel};
use tracing::{debug, info, warn};

use super::backend::{WindowRole, WindowRoles};
use super::dispatcher::Dispatcher;
use super::events::{AppEvent, PopupEvent};
use super::geometry::{self, StackGrid};
use super::popup::{PopupFrame, PopupPlacement};
use super::view;
use crate::model::dock_item::ItemId;
use crate::services::folder::{FolderEntry, FolderError, FolderListing};
use crate::services::icon_cache::{self, IconCache};
use crate::{FolderStackWindow, StackEntryView};

const ICON_BATCH: usize = 6;
const EMPTY_NOTICE: &str = "This folder is empty.";

pub struct StackSpec {
    pub placement: PopupPlacement,
    pub item_id: ItemId,
    pub heading: String,
    pub folder: String,
    pub content: Result<FolderListing, FolderError>,
    pub grid: StackGrid,
    pub icon_px: u32,
}

pub struct StackSession {
    frame: PopupFrame,
    item_id: ItemId,
    folder: String,
    window: FolderStackWindow,
    rows: Rc<VecModel<StackEntryView>>,
    entries: Vec<FolderEntry>,
    icons: IconCache<Image>,
    icon_px: u32,
    next_icon: usize,
    icon_timer: Timer,
}

impl StackSession {
    pub fn open(
        spec: StackSpec,
        roles: &WindowRoles,
        events: &Dispatcher<AppEvent>,
    ) -> Result<Self, Box<dyn Error>> {
        let frame = PopupFrame::new(spec.placement, events);
        let (entries, overflow, notice) = match spec.content {
            Ok(listing) if listing.total == 0 => (Vec::new(), 0, EMPTY_NOTICE.to_owned()),
            Ok(listing) => {
                let overflow = listing.overflow();
                (listing.entries, overflow, String::new())
            }
            Err(error) => (Vec::new(), 0, error.to_string()),
        };
        let rows = Rc::new(VecModel::from(
            entries.iter().map(entry_view).collect::<Vec<_>>(),
        ));

        roles.expect_next(WindowRole::Popup);
        let window = FolderStackWindow::new()?;
        window.set_heading(spec.heading.as_str().into());
        window.set_entries(ModelRc::from(rows.clone()));
        window.set_overflow(i32::try_from(overflow).unwrap_or(i32::MAX));
        window.set_notice(notice.into());
        window.set_columns(spec.grid.columns as i32);
        window.set_icon_size(geometry::STACK_ICON as f32);
        window.set_cell_width(geometry::STACK_CELL_WIDTH as f32);
        window.set_cell_height(spec.grid.cell_height() as f32);
        window.set_name_lines(spec.grid.name_lines as i32);
        window.set_name_height(spec.grid.name_height() as f32);
        window.set_header_height(geometry::STACK_HEADER as f32);
        window.set_panel_padding(geometry::STACK_PADDING as f32);
        forward_callbacks(&window, &frame);
        frame.show(&window)?;

        Ok(Self {
            frame,
            item_id: spec.item_id,
            folder: spec.folder,
            window,
            rows,
            entries,
            icons: IconCache::new(),
            icon_px: spec.icon_px,
            next_icon: 0,
            icon_timer: Timer::default(),
        })
    }

    pub fn frame(&self) -> &PopupFrame {
        &self.frame
    }

    pub fn frame_mut(&mut self) -> &mut PopupFrame {
        &mut self.frame
    }

    pub fn item_id(&self) -> ItemId {
        self.item_id
    }

    pub fn folder(&self) -> &str {
        &self.folder
    }

    pub fn entry_path(&self, index: usize) -> Option<String> {
        self.entries
            .get(index)
            .map(|entry| entry.path.to_string_lossy().into_owned())
    }

    pub fn ready(&mut self, handle: isize) {
        self.frame.ready(self.window.window(), handle, "stack");
        self.schedule_icons();
    }

    pub fn load_icons(&mut self) {
        let px = self.icon_px;
        let end = (self.next_icon + ICON_BATCH).min(self.entries.len());
        for index in self.next_icon..end {
            let entry = &self.entries[index];
            let (key, load) =
                icon_cache::entry_icon(&entry.path.to_string_lossy(), entry.is_folder);
            let image = self
                .icons
                .get_or_load(&key, px, || view::load_icon(&load, px));
            if let (Some(image), Some(mut row)) = (image, self.rows.row_data(index)) {
                row.icon = image;
                row.has_icon = true;
                self.rows.set_row_data(index, row);
            }
        }
        self.next_icon = end;
        if end < self.entries.len() {
            self.schedule_icons();
        } else {
            debug!(
                entries = self.entries.len(),
                elapsed_ms = self.frame.elapsed_ms(),
                "stack icons loaded"
            );
        }
    }

    pub fn close(self, reason: &'static str) {
        self.icon_timer.stop();
        if let Err(error) = self.window.hide() {
            warn!(%error, "stack window could not be hidden");
        }
        info!(reason, folder = %self.folder, "stack closed");
    }

    fn schedule_icons(&self) {
        if self.next_icon >= self.entries.len() {
            return;
        }
        let post = Rc::clone(self.frame.post());
        self.icon_timer
            .start(TimerMode::SingleShot, Duration::ZERO, move || {
                post(PopupEvent::LoadIcons)
            });
    }
}

fn entry_view(entry: &FolderEntry) -> StackEntryView {
    StackEntryView {
        name: entry.name.as_str().into(),
        icon: Image::default(),
        has_icon: false,
        is_folder: entry.is_folder,
    }
}

fn forward_callbacks(window: &FolderStackWindow, frame: &PopupFrame) {
    let send = Rc::clone(frame.post());
    window.on_entry_activated(move |index| {
        if let Ok(index) = usize::try_from(index) {
            send(PopupEvent::EntryActivated { index });
        }
    });
    let send = Rc::clone(frame.post());
    window.on_open_in_explorer(move || send(PopupEvent::OpenInExplorer));
    let send = Rc::clone(frame.post());
    window.on_dismissed(move || send(PopupEvent::Dismissed));
}
