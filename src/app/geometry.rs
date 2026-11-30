use std::fmt;

use crate::model::config::{Alignment, DockSettings, Edge, MonitorPreference};

pub const BASELINE_DPI: u32 = 96;
pub const TILE_PADDING: u32 = 2;
pub const DOCK_PADDING: u32 = 8;
pub const POPUP_GAP: i32 = 8;
pub const STACK_ICON: i32 = 48;
pub const STACK_CELL_WIDTH: i32 = 96;
pub const STACK_NAME_LINE: i32 = 15;
pub const STACK_HEADER: i32 = 44;
pub const STACK_PADDING: i32 = 12;
pub const MENU_WIDTH: i32 = 208;
pub const MENU_ROW: i32 = 32;
pub const MENU_PADDING: i32 = 6;
const STACK_CELL_FRAME: i32 = 20;
const STACK_MIN_COLUMNS: usize = 3;
const STACK_MAX_COLUMNS: usize = 8;

pub fn menu_size(rows: usize) -> Size {
    Size {
        width: MENU_WIDTH,
        height: 2 * MENU_PADDING + rows as i32 * MENU_ROW,
    }
}

pub fn edge_touches_other_screen(screen: &Screen, edge: Edge, screens: &[Screen]) -> bool {
    let own = screen.bounds;
    let overlaps = |a: (i32, i32), b: (i32, i32)| a.0 < b.1 && b.0 < a.1;
    screens
        .iter()
        .filter(|other| other.id != screen.id)
        .any(|other| {
            let other = other.bounds;
            match edge {
                Edge::Bottom => {
                    other.top == own.bottom
                        && overlaps((own.left, own.right), (other.left, other.right))
                }
                Edge::Top => {
                    other.bottom == own.top
                        && overlaps((own.left, own.right), (other.left, other.right))
                }
                Edge::Left => {
                    other.right == own.left
                        && overlaps((own.top, own.bottom), (other.top, other.bottom))
                }
                Edge::Right => {
                    other.left == own.right
                        && overlaps((own.top, own.bottom), (other.top, other.bottom))
                }
            }
        })
}

pub fn to_physical(dpi: u32, logical: f32) -> i32 {
    (logical * dpi as f32 / BASELINE_DPI as f32).round() as i32
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Size {
    pub width: i32,
    pub height: i32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    pub fn from_origin_size(x: i32, y: i32, width: i32, height: i32) -> Self {
        Self::new(x, y, x + width, y + height)
    }

    pub fn width(&self) -> i32 {
        self.right - self.left
    }

    pub fn height(&self) -> i32 {
        self.bottom - self.top
    }

    pub fn center(&self) -> Point {
        Point {
            x: self.left + self.width() / 2,
            y: self.top + self.height() / 2,
        }
    }

    pub fn contains(&self, point: Point) -> bool {
        point.x >= self.left && point.x < self.right && point.y >= self.top && point.y < self.bottom
    }

    pub fn contains_rect(&self, other: Rect) -> bool {
        other.left >= self.left
            && other.top >= self.top
            && other.right <= self.right
            && other.bottom <= self.bottom
    }
}

impl fmt::Display for Rect {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}x{}@{},{}",
            self.width(),
            self.height(),
            self.left,
            self.top
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Screen {
    pub id: String,
    pub name: String,
    pub bounds: Rect,
    pub work_area: Rect,
    pub dpi: u32,
    pub primary: bool,
}

impl Screen {
    pub fn scale(&self) -> f32 {
        self.dpi as f32 / BASELINE_DPI as f32
    }

    pub fn to_physical(&self, logical: i32) -> i32 {
        to_physical(self.dpi, logical as f32)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MonitorMatch {
    Preferred,
    SameModel,
    Primary,
}

pub fn resolve_screen<'a>(
    screens: &'a [Screen],
    preference: Option<&MonitorPreference>,
) -> Option<(&'a Screen, MonitorMatch)> {
    if let Some(preference) = preference {
        if let Some(found) = screens
            .iter()
            .find(|screen| screen.id == preference.device_path)
        {
            return Some((found, MonitorMatch::Preferred));
        }
        if !preference.name.is_empty() {
            let mut same_model = screens
                .iter()
                .filter(|screen| screen.name == preference.name);
            if let (Some(found), None) = (same_model.next(), same_model.next()) {
                return Some((found, MonitorMatch::SameModel));
            }
        }
    }
    screens
        .iter()
        .find(|screen| screen.primary)
        .or_else(|| screens.first())
        .map(|screen| (screen, MonitorMatch::Primary))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DockLayout {
    pub dock: Rect,
    pub trigger: Rect,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DockContent {
    pub icons: usize,
    pub separators: usize,
}

impl From<usize> for DockContent {
    fn from(icons: usize) -> Self {
        Self {
            icons,
            separators: 0,
        }
    }
}

pub fn dock_layout(
    screen: &Screen,
    settings: &DockSettings,
    content: impl Into<DockContent>,
) -> DockLayout {
    let area = if settings.use_work_area {
        screen.work_area
    } else {
        screen.bounds
    };
    let content = content.into();
    let icons = if content.icons + content.separators == 0 {
        1
    } else {
        content.icons as i32
    };
    let separators = content.separators as i32;
    let slots = icons + separators;
    let tile = (settings.icon_size + 2 * TILE_PADDING) as i32;
    let spacing = settings.spacing as i32;
    let separator = settings.separator_width as i32;
    let padding = DOCK_PADDING as i32;
    let horizontal = settings.edge.is_horizontal();
    let (span_start, span_end, depth) = if horizontal {
        (area.left, area.right, area.height())
    } else {
        (area.top, area.bottom, area.width())
    };

    let length = screen
        .to_physical(icons * tile + separators * separator + (slots - 1) * spacing + 2 * padding)
        .min(span_end - span_start);
    let thickness = screen.to_physical(tile + 2 * padding).min(depth);
    let margin = screen
        .to_physical(settings.margin as i32)
        .min(depth - thickness)
        .max(0);
    let offset = screen.to_physical(settings.offset);

    let along = match settings.alignment {
        Alignment::Start => span_start + offset,
        Alignment::Center => span_start + (span_end - span_start - length) / 2 + offset,
        Alignment::End => span_end - length - offset,
    }
    .clamp(span_start, span_end - length);

    let dock = match settings.edge {
        Edge::Bottom => {
            Rect::from_origin_size(along, area.bottom - margin - thickness, length, thickness)
        }
        Edge::Top => Rect::from_origin_size(along, area.top + margin, length, thickness),
        Edge::Left => Rect::from_origin_size(area.left + margin, along, thickness, length),
        Edge::Right => {
            Rect::from_origin_size(area.right - margin - thickness, along, thickness, length)
        }
    };
    let trigger = trigger_band(
        screen.bounds,
        dock,
        settings.edge,
        settings.trigger_thickness as i32,
    );
    DockLayout { dock, trigger }
}

pub fn trigger_band(bounds: Rect, dock: Rect, edge: Edge, reach: i32) -> Rect {
    let depth = |gap: i32, span: i32| gap.max(reach.min(span / 2)).max(1);
    match edge {
        Edge::Bottom => {
            let depth = depth(bounds.bottom - dock.bottom, bounds.height());
            Rect::new(dock.left, bounds.bottom - depth, dock.right, bounds.bottom)
        }
        Edge::Top => {
            let depth = depth(dock.top - bounds.top, bounds.height());
            Rect::new(dock.left, bounds.top, dock.right, bounds.top + depth)
        }
        Edge::Left => {
            let depth = depth(dock.left - bounds.left, bounds.width());
            Rect::new(bounds.left, dock.top, bounds.left + depth, dock.bottom)
        }
        Edge::Right => {
            let depth = depth(bounds.right - dock.right, bounds.width());
            Rect::new(bounds.right - depth, dock.top, bounds.right, dock.bottom)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StackGrid {
    pub columns: usize,
    pub rows: usize,
    pub name_lines: u32,
}

impl StackGrid {
    pub fn name_height(&self) -> i32 {
        self.name_lines as i32 * STACK_NAME_LINE + 1
    }

    pub fn cell_height(&self) -> i32 {
        STACK_ICON + STACK_CELL_FRAME + self.name_height()
    }

    pub fn logical_size(&self) -> Size {
        Size {
            width: 2 * STACK_PADDING + self.columns as i32 * STACK_CELL_WIDTH,
            height: STACK_HEADER + self.rows as i32 * self.cell_height() + STACK_PADDING,
        }
    }
}

pub fn stack_grid(tiles: usize, name_lines: u32) -> StackGrid {
    let mut side = tiles.isqrt();
    if side * side < tiles {
        side += 1;
    }
    let columns = (side + 1).clamp(STACK_MIN_COLUMNS, STACK_MAX_COLUMNS);
    StackGrid {
        columns,
        rows: tiles.div_ceil(columns).max(1),
        name_lines,
    }
}

pub fn beside_dock(area: Rect, dock: Rect, edge: Edge, gap: i32) -> Rect {
    match edge {
        Edge::Bottom => Rect::new(
            area.left,
            area.top,
            area.right,
            (dock.top - gap).max(area.top + 1),
        ),
        Edge::Top => Rect::new(
            area.left,
            (dock.bottom + gap).min(area.bottom - 1),
            area.right,
            area.bottom,
        ),
        Edge::Left => Rect::new(
            (dock.right + gap).min(area.right - 1),
            area.top,
            area.right,
            area.bottom,
        ),
        Edge::Right => Rect::new(
            area.left,
            area.top,
            (dock.left - gap).max(area.left + 1),
            area.bottom,
        ),
    }
}

pub fn popup_rect(anchor: Rect, size: Size, edge: Edge, gap: i32, area: Rect) -> Rect {
    let width = size.width.min(area.width());
    let height = size.height.min(area.height());
    let center = anchor.center();
    let (x, y) = match edge {
        Edge::Bottom => (center.x - width / 2, anchor.top - gap - height),
        Edge::Top => (center.x - width / 2, anchor.bottom + gap),
        Edge::Left => (anchor.right + gap, center.y - height / 2),
        Edge::Right => (anchor.left - gap - width, center.y - height / 2),
    };
    Rect::from_origin_size(
        x.clamp(area.left, area.right - width),
        y.clamp(area.top, area.bottom - height),
        width,
        height,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn primary() -> Screen {
        Screen {
            id: "\\\\?\\DISPLAY#GBT2729#1".to_owned(),
            name: "G27Q".to_owned(),
            bounds: Rect::new(0, 0, 2560, 1440),
            work_area: Rect::new(0, 0, 2560, 1390),
            dpi: 120,
            primary: true,
        }
    }

    fn benq() -> Screen {
        Screen {
            id: "\\\\?\\DISPLAY#BNQ78E5#1".to_owned(),
            name: "BenQ GW2780".to_owned(),
            bounds: Rect::new(-1920, 135, 0, 1215),
            work_area: Rect::new(-1920, 135, 0, 1175),
            dpi: 96,
            primary: false,
        }
    }

    fn portrait() -> Screen {
        Screen {
            id: "\\\\?\\DISPLAY#ACR0758#1".to_owned(),
            name: "Acer V277".to_owned(),
            bounds: Rect::new(2560, -483, 3640, 1437),
            work_area: Rect::new(2560, -483, 3640, 1397),
            dpi: 96,
            primary: false,
        }
    }

    fn uhd_150() -> Screen {
        Screen {
            id: "\\\\?\\DISPLAY#UHD0001#1".to_owned(),
            name: "UHD".to_owned(),
            bounds: Rect::new(0, 0, 3840, 2160),
            work_area: Rect::new(0, 0, 3840, 2100),
            dpi: 144,
            primary: false,
        }
    }

    fn settings(edge: Edge) -> DockSettings {
        DockSettings {
            edge,
            ..DockSettings::default()
        }
    }

    fn preference(device_path: &str, name: &str) -> MonitorPreference {
        MonitorPreference {
            device_path: device_path.to_owned(),
            name: name.to_owned(),
        }
    }

    #[test]
    fn bottom_center_scales_with_dpi() {
        let layout = dock_layout(&benq(), &settings(Edge::Bottom), 8);
        assert_eq!(layout.dock, Rect::new(-1204, 1107, -716, 1175));
        assert_eq!(layout.trigger, Rect::new(-1204, 1175, -716, 1215));

        let layout = dock_layout(&primary(), &settings(Edge::Bottom), 8);
        assert_eq!(layout.dock, Rect::new(975, 1305, 1585, 1390));
        assert_eq!(layout.trigger, Rect::new(975, 1390, 1585, 1440));

        let layout = dock_layout(&uhd_150(), &settings(Edge::Bottom), 8);
        assert_eq!(layout.dock, Rect::new(1554, 1998, 2286, 2100));
    }

    #[test]
    fn every_edge_is_flush_and_centered() {
        let screen = benq();
        let top = dock_layout(&screen, &settings(Edge::Top), 8);
        assert_eq!(top.dock, Rect::new(-1204, 135, -716, 203));
        assert_eq!(top.trigger, Rect::new(-1204, 135, -716, 137));

        let left = dock_layout(&screen, &settings(Edge::Left), 8);
        assert_eq!(left.dock, Rect::new(-1920, 411, -1852, 899));
        assert_eq!(left.trigger, Rect::new(-1920, 411, -1918, 899));

        let right = dock_layout(&screen, &settings(Edge::Right), 8);
        assert_eq!(right.dock, Rect::new(-68, 411, 0, 899));
        assert_eq!(right.trigger, Rect::new(-2, 411, 0, 899));
    }

    #[test]
    fn start_and_end_alignment_apply_the_scaled_offset() {
        let start = DockSettings {
            alignment: Alignment::Start,
            offset: 10,
            ..DockSettings::default()
        };
        assert_eq!(dock_layout(&primary(), &start, 8).dock.left, 13);

        let end = DockSettings {
            alignment: Alignment::End,
            offset: 10,
            ..DockSettings::default()
        };
        assert_eq!(dock_layout(&primary(), &end, 8).dock.right, 2560 - 13);
    }

    #[test]
    fn offsets_never_push_the_dock_off_the_screen() {
        let far = DockSettings {
            offset: 4096,
            ..DockSettings::default()
        };
        assert_eq!(dock_layout(&benq(), &far, 8).dock.right, 0);

        let negative = DockSettings {
            offset: -4096,
            ..DockSettings::default()
        };
        assert_eq!(dock_layout(&benq(), &negative, 8).dock.left, -1920);
    }

    #[test]
    fn the_trigger_fills_the_gap_between_the_dock_and_the_screen_edge() {
        let floating = DockSettings {
            margin: 10,
            ..DockSettings::default()
        };
        let layout = dock_layout(&primary(), &floating, 8);
        assert_eq!(layout.dock.bottom, 1390 - 13);
        assert_eq!(layout.trigger, Rect::new(975, 1377, 1585, 1440));
    }

    #[test]
    fn a_reach_deeper_than_the_gap_extends_past_the_dock_edge() {
        let deep = DockSettings {
            trigger_thickness: 80,
            ..DockSettings::default()
        };
        let layout = dock_layout(&primary(), &deep, 8);
        assert_eq!(layout.trigger, Rect::new(975, 1360, 1585, 1440));
    }

    #[test]
    fn the_reach_is_capped_at_half_the_screen_but_the_gap_never_is() {
        let huge = DockSettings {
            trigger_thickness: 4096,
            ..DockSettings::default()
        };
        assert_eq!(dock_layout(&primary(), &huge, 8).trigger.height(), 720);

        let high = DockSettings {
            margin: 700,
            ..DockSettings::default()
        };
        let layout = dock_layout(&benq(), &high, 8);
        assert_eq!(layout.dock.bottom, 1175 - 700);
        assert_eq!(layout.trigger, Rect::new(-1204, 475, -716, 1215));
    }

    #[test]
    fn margins_and_icon_sizes_never_push_the_dock_off_the_screen() {
        let far = DockSettings {
            margin: 4096,
            ..DockSettings::default()
        };
        let layout = dock_layout(&benq(), &far, 8);
        assert_eq!(layout.dock.top, 135);
        assert!(benq().work_area.contains_rect(layout.dock));

        let giant = DockSettings {
            icon_size: 512,
            margin: 4096,
            edge: Edge::Left,
            ..DockSettings::default()
        };
        let layout = dock_layout(&benq(), &giant, 3);
        assert!(benq().work_area.contains_rect(layout.dock));
    }

    #[test]
    fn full_bounds_are_used_when_work_area_is_disabled() {
        let over_taskbar = DockSettings {
            use_work_area: false,
            ..DockSettings::default()
        };
        let layout = dock_layout(&primary(), &over_taskbar, 8);
        assert_eq!(layout.dock.bottom, 1440);
        assert_eq!(layout.trigger.bottom, 1440);
    }

    #[test]
    fn long_docks_are_capped_to_the_screen_span() {
        let layout = dock_layout(&portrait(), &settings(Edge::Bottom), 20);
        assert_eq!(layout.dock.left, 2560);
        assert_eq!(layout.dock.width(), 1080);
        assert!(portrait().work_area.contains_rect(layout.dock));
    }

    #[test]
    fn vertical_docks_use_the_tall_span_of_a_portrait_screen() {
        let layout = dock_layout(&portrait(), &settings(Edge::Left), 20);
        assert_eq!(layout.dock.height(), 20 * 52 + 19 * 8 + 16);
        assert!(portrait().work_area.contains_rect(layout.dock));
    }

    #[test]
    fn trigger_thickness_is_physical_and_counts_from_the_screen_edge() {
        let flush = DockSettings {
            trigger_thickness: 4,
            use_work_area: false,
            ..DockSettings::default()
        };
        let layout = dock_layout(&primary(), &flush, 8);
        assert_eq!(layout.trigger, Rect::new(975, 1436, 1585, 1440));
    }

    #[test]
    fn an_empty_dock_still_has_one_tile() {
        let layout = dock_layout(&benq(), &settings(Edge::Bottom), 0);
        assert_eq!(layout.dock.width(), 52 + 16);
    }

    #[test]
    fn icon_size_and_spacing_drive_the_length() {
        let large = DockSettings {
            icon_size: 64,
            spacing: 0,
            ..DockSettings::default()
        };
        let layout = dock_layout(&benq(), &large, 3);
        assert_eq!(layout.dock.width(), 3 * 68 + 16);
        assert_eq!(layout.dock.height(), 68 + 16);
    }

    #[test]
    fn at_zero_spacing_icons_sit_four_pixels_apart() {
        let packed = DockSettings {
            spacing: 0,
            ..DockSettings::default()
        };
        assert_eq!(TILE_PADDING, 2);
        let widths: Vec<i32> = (1..=3)
            .map(|icons| dock_layout(&benq(), &packed, icons).dock.width())
            .collect();
        let tile = packed.icon_size as i32 + 2 * TILE_PADDING as i32;
        assert_eq!(widths[0], tile + 2 * DOCK_PADDING as i32);
        assert_eq!(widths[1] - widths[0], tile);
        assert_eq!(widths[2] - widths[1], tile);
        assert_eq!(tile - packed.icon_size as i32, 4);

        let layout = dock_layout(&benq(), &packed, 3);
        assert_eq!(layout.dock.height(), tile + 2 * DOCK_PADDING as i32);
    }

    #[test]
    fn the_default_spacing_adds_to_the_baseline_gap() {
        let default = DockSettings::default();
        let packed = DockSettings {
            spacing: 0,
            ..DockSettings::default()
        };
        let wide = dock_layout(&benq(), &default, 2).dock.width();
        let tight = dock_layout(&benq(), &packed, 2).dock.width();
        assert_eq!(wide - tight, default.spacing as i32);
    }

    #[test]
    fn separators_add_their_own_width_and_the_spacing_around_them() {
        let wide = DockSettings {
            icon_size: 64,
            spacing: 8,
            separator_width: 20,
            ..DockSettings::default()
        };
        let content = DockContent {
            icons: 3,
            separators: 1,
        };
        let layout = dock_layout(&benq(), &wide, content);
        assert_eq!(layout.dock.width(), 3 * 68 + 20 + 3 * 8 + 16);
        assert_eq!(layout.dock.height(), 68 + 16);

        let vertical = DockSettings {
            edge: Edge::Left,
            ..wide.clone()
        };
        let layout = dock_layout(&benq(), &vertical, content);
        assert_eq!(layout.dock.height(), 3 * 68 + 20 + 3 * 8 + 16);
        assert_eq!(layout.dock.width(), 68 + 16);
    }

    #[test]
    fn the_separator_width_scales_with_dpi() {
        let wide = DockSettings {
            separator_width: 20,
            ..DockSettings::default()
        };
        let plain = dock_layout(&primary(), &wide, 2);
        let split = dock_layout(
            &primary(),
            &wide,
            DockContent {
                icons: 2,
                separators: 1,
            },
        );
        assert_eq!(
            split.dock.width() - plain.dock.width(),
            to_physical(120, (20 + 8) as f32)
        );
    }

    #[test]
    fn popup_opens_on_the_inner_side_of_each_edge() {
        let area = benq().work_area;
        let anchor = Rect::from_origin_size(-1000, 600, 60, 60);
        let size = Size {
            width: 400,
            height: 300,
        };
        assert_eq!(
            popup_rect(anchor, size, Edge::Bottom, 8, area),
            Rect::from_origin_size(-1170, 292, 400, 300)
        );
        assert_eq!(
            popup_rect(anchor, size, Edge::Top, 8, area),
            Rect::from_origin_size(-1170, 668, 400, 300)
        );
        assert_eq!(
            popup_rect(anchor, size, Edge::Left, 8, area),
            Rect::from_origin_size(-932, 480, 400, 300)
        );
        assert_eq!(
            popup_rect(anchor, size, Edge::Right, 8, area),
            Rect::from_origin_size(-1408, 480, 400, 300)
        );
    }

    #[test]
    fn popup_is_clamped_into_screen_corners() {
        let area = benq().work_area;
        let size = Size {
            width: 600,
            height: 400,
        };
        let near_left = Rect::from_origin_size(-1912, 1107, 60, 60);
        assert_eq!(
            popup_rect(near_left, size, Edge::Bottom, 8, area).left,
            -1920
        );

        let near_right = Rect::from_origin_size(-68, 1107, 60, 60);
        assert_eq!(popup_rect(near_right, size, Edge::Bottom, 8, area).right, 0);

        let near_top = Rect::from_origin_size(-76, 140, 60, 60);
        let beside = popup_rect(near_top, size, Edge::Right, 8, area);
        assert_eq!(beside.top, 135);
        assert!(area.contains_rect(beside));
    }

    #[test]
    fn oversized_popups_shrink_to_the_screen() {
        let area = benq().work_area;
        let anchor = Rect::from_origin_size(-1000, 1107, 60, 60);
        let huge = Size {
            width: 5000,
            height: 5000,
        };
        assert_eq!(popup_rect(anchor, huge, Edge::Bottom, 8, area), area);
    }

    #[test]
    fn stack_grids_are_wider_than_tall_and_capped() {
        assert_eq!(
            stack_grid(0, 1),
            StackGrid {
                columns: 3,
                rows: 1,
                name_lines: 1
            }
        );
        assert_eq!(
            stack_grid(5, 1),
            StackGrid {
                columns: 4,
                rows: 2,
                name_lines: 1
            }
        );
        assert_eq!(
            stack_grid(20, 1),
            StackGrid {
                columns: 6,
                rows: 4,
                name_lines: 1
            }
        );
        assert_eq!(
            stack_grid(61, 1),
            StackGrid {
                columns: 8,
                rows: 8,
                name_lines: 1
            }
        );
        assert_eq!(stack_grid(501, 1).columns, 8);
    }

    #[test]
    fn the_name_lines_never_change_the_column_count() {
        for tiles in [0, 5, 20, 61, 501] {
            let one = stack_grid(tiles, 1);
            let five = stack_grid(tiles, 5);
            assert_eq!((one.columns, one.rows), (five.columns, five.rows));
            assert_eq!(five.name_lines, 5);
        }
    }

    #[test]
    fn stack_size_adds_the_header_and_padding() {
        let size = stack_grid(5, 1).logical_size();
        assert_eq!(size.width, 2 * 12 + 4 * 96);
        assert_eq!(size.height, 44 + 2 * 84 + 12);
    }

    #[test]
    fn a_single_name_line_keeps_the_original_tile() {
        let grid = stack_grid(5, 1);
        assert_eq!(grid.name_height(), 16);
        assert_eq!(grid.cell_height(), 84);
    }

    #[test]
    fn each_extra_name_line_adds_one_line_to_the_tile_and_the_popup() {
        let one = stack_grid(5, 1);
        for lines in 1..=5_u32 {
            let grid = stack_grid(5, lines);
            let extra = (lines as i32 - 1) * STACK_NAME_LINE;
            assert_eq!(grid.name_height(), 16 + extra);
            assert_eq!(grid.cell_height(), 84 + extra);
            assert_eq!(
                grid.logical_size().height,
                one.logical_size().height + grid.rows as i32 * extra
            );
            assert_eq!(grid.logical_size().width, one.logical_size().width);
        }
        let five = stack_grid(5, 5);
        assert_eq!(five.name_height(), 76);
        assert_eq!(five.cell_height(), 144);
        assert_eq!(five.logical_size().height, 44 + 2 * 144 + 12);
    }

    #[test]
    fn the_name_box_always_holds_its_lines_and_the_tile_holds_the_box() {
        for lines in 1..=5_u32 {
            let grid = stack_grid(1, lines);
            assert!(grid.name_height() >= lines as i32 * STACK_NAME_LINE);
            assert_eq!(
                grid.cell_height() - grid.name_height(),
                STACK_ICON + STACK_CELL_FRAME
            );
        }
    }

    #[test]
    fn the_taller_stack_scales_with_the_monitor_dpi() {
        let size = stack_grid(5, 5).logical_size();
        assert_eq!(to_physical(120, size.height as f32), 430);
        assert_eq!(to_physical(120, size.width as f32), 510);
        assert_eq!(to_physical(144, size.height as f32), 516);
    }

    #[test]
    fn a_tall_grid_of_long_names_is_capped_to_the_screen_and_scrolls() {
        let area = benq().work_area;
        let layout = dock_layout(&benq(), &settings(Edge::Bottom), 8);
        let tile = Rect::from_origin_size(layout.dock.left + 8, layout.dock.top + 8, 52, 52);
        let beside = beside_dock(area, layout.dock, Edge::Bottom, 8);
        let one = stack_grid(61, 1).logical_size();
        let five = stack_grid(61, 5).logical_size();
        assert!(five.height > beside.height());
        assert!(one.height < five.height);
        let placed = popup_rect(tile, five, Edge::Bottom, 8, beside);
        assert_eq!(placed.height(), beside.height());
        assert_eq!(placed.width(), five.width);
    }

    #[test]
    fn the_popup_area_stops_short_of_the_dock() {
        let area = benq().work_area;
        let layout = dock_layout(&benq(), &settings(Edge::Bottom), 8);
        let beside = beside_dock(area, layout.dock, Edge::Bottom, 8);
        assert_eq!(beside, Rect::new(-1920, 135, 0, 1107 - 8));

        let left = dock_layout(&benq(), &settings(Edge::Left), 8);
        assert_eq!(beside_dock(area, left.dock, Edge::Left, 8).left, -1852 + 8);
    }

    #[test]
    fn a_tall_stack_shrinks_instead_of_covering_the_dock() {
        let area = benq().work_area;
        let layout = dock_layout(&benq(), &settings(Edge::Bottom), 8);
        let tile = Rect::from_origin_size(layout.dock.left + 8, layout.dock.top + 8, 52, 52);
        let tall = Size {
            width: 792,
            height: 5000,
        };
        let placed = popup_rect(
            tile,
            tall,
            Edge::Bottom,
            8,
            beside_dock(area, layout.dock, Edge::Bottom, 8),
        );
        assert_eq!(placed.top, 135);
        assert_eq!(placed.bottom, layout.dock.top - 8);
        assert!(area.contains_rect(placed));
    }

    #[test]
    fn edges_shared_with_another_monitor_are_detected() {
        let screens = [primary(), benq(), portrait()];
        assert!(edge_touches_other_screen(&benq(), Edge::Right, &screens));
        assert!(!edge_touches_other_screen(&benq(), Edge::Left, &screens));
        assert!(!edge_touches_other_screen(&benq(), Edge::Bottom, &screens));
        assert!(edge_touches_other_screen(&primary(), Edge::Left, &screens));
        assert!(edge_touches_other_screen(&primary(), Edge::Right, &screens));
        assert!(!edge_touches_other_screen(
            &primary(),
            Edge::Bottom,
            &screens
        ));
        assert!(!edge_touches_other_screen(&primary(), Edge::Top, &screens));
        assert!(!edge_touches_other_screen(
            &primary(),
            Edge::Right,
            &[primary()]
        ));
    }

    #[test]
    fn stacked_monitors_share_top_and_bottom_edges() {
        let lower = Screen {
            id: "lower".to_owned(),
            bounds: Rect::new(0, 1440, 1920, 2520),
            work_area: Rect::new(0, 1440, 1920, 2480),
            primary: false,
            ..primary()
        };
        let screens = [primary(), lower.clone()];
        assert!(edge_touches_other_screen(
            &primary(),
            Edge::Bottom,
            &screens
        ));
        assert!(edge_touches_other_screen(&lower, Edge::Top, &screens));
        assert!(!edge_touches_other_screen(&lower, Edge::Bottom, &screens));
    }

    #[test]
    fn menus_grow_by_one_row_per_entry() {
        assert_eq!(
            menu_size(3),
            Size {
                width: 208,
                height: 12 + 3 * 32
            }
        );
    }

    #[test]
    fn logical_lengths_scale_to_the_monitor_dpi() {
        assert_eq!(to_physical(96, 48.0), 48);
        assert_eq!(to_physical(120, 48.0), 60);
        assert_eq!(to_physical(144, 12.5), 19);
    }

    #[test]
    fn preferred_monitor_wins_when_present() {
        let screens = [primary(), benq(), portrait()];
        let wanted = preference(&benq().id, "BenQ GW2780");
        let (screen, matched) = resolve_screen(&screens, Some(&wanted)).unwrap();
        assert_eq!(screen.id, benq().id);
        assert_eq!(matched, MonitorMatch::Preferred);
    }

    #[test]
    fn same_model_on_another_port_is_found_by_name() {
        let screens = [primary(), benq()];
        let wanted = preference("\\\\?\\DISPLAY#BNQ78E5#old-port", "BenQ GW2780");
        let (screen, matched) = resolve_screen(&screens, Some(&wanted)).unwrap();
        assert_eq!(screen.id, benq().id);
        assert_eq!(matched, MonitorMatch::SameModel);
    }

    #[test]
    fn ambiguous_names_fall_back_to_the_primary() {
        let twin = Screen {
            id: "\\\\?\\DISPLAY#BNQ78E5#2".to_owned(),
            ..benq()
        };
        let screens = [benq(), primary(), twin];
        let wanted = preference("\\\\?\\DISPLAY#BNQ78E5#gone", "BenQ GW2780");
        let (screen, matched) = resolve_screen(&screens, Some(&wanted)).unwrap();
        assert!(screen.primary);
        assert_eq!(matched, MonitorMatch::Primary);
    }

    #[test]
    fn missing_monitor_falls_back_to_the_primary() {
        let screens = [benq(), primary()];
        let wanted = preference("\\\\?\\DISPLAY#GONE#1", "");
        let (screen, matched) = resolve_screen(&screens, Some(&wanted)).unwrap();
        assert!(screen.primary);
        assert_eq!(matched, MonitorMatch::Primary);
    }

    #[test]
    fn no_preference_means_the_primary() {
        let screens = [benq(), primary()];
        let (screen, matched) = resolve_screen(&screens, None).unwrap();
        assert!(screen.primary);
        assert_eq!(matched, MonitorMatch::Primary);
    }

    #[test]
    fn without_a_primary_flag_the_first_screen_is_used() {
        let screens = [benq(), portrait()];
        let (screen, _) = resolve_screen(&screens, None).unwrap();
        assert_eq!(screen.id, benq().id);
        assert!(resolve_screen(&[], None).is_none());
    }

    #[test]
    fn rect_helpers_behave_as_half_open_intervals() {
        let rect = Rect::from_origin_size(10, 20, 30, 40);
        assert_eq!(rect, Rect::new(10, 20, 40, 60));
        assert_eq!(rect.center(), Point { x: 25, y: 40 });
        assert!(rect.contains(Point { x: 10, y: 20 }));
        assert!(!rect.contains(Point { x: 40, y: 20 }));
        assert!(!rect.contains(Point { x: 10, y: 60 }));
    }
}
