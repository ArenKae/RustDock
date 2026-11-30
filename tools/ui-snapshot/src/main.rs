use std::cell::RefCell;
use std::error::Error;
use std::fs::{self, File};
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use slint::platform::software_renderer::{
    MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType, TargetPixel,
};
use slint::platform::{Platform, PointerEventButton, WindowAdapter, WindowEvent};
use slint::{
    Color, ComponentHandle, Image, LogicalPosition, Model, ModelRc, PhysicalSize, PlatformError,
    Rgb8Pixel, Rgba8Pixel, SharedPixelBuffer, SharedString, VecModel,
};

slint::include_modules!();

type Outcome = Result<(), Box<dyn Error>>;

const BLACK: Rgb8Pixel = Rgb8Pixel { r: 0, g: 0, b: 0 };

#[derive(Clone, Copy)]
struct Pointer {
    x: f32,
    y: f32,
    pressed: bool,
}

const TRIGGER_HELP: &str = "How far from the screen edge the pointer brings the dock up, in pixels. The space between the dock and the edge always counts; a larger value also reaches over the dock's own edge, up to half the screen.";

#[derive(Default)]
struct Headless {
    last: RefCell<Option<Rc<MinimalSoftwareWindow>>>,
}

struct Shared(Rc<Headless>);

impl Platform for Shared {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        *self.0.last.borrow_mut() = Some(Rc::clone(&window));
        Ok(window)
    }
}

struct Target<'a> {
    platform: &'a Headless,
    out: &'a Path,
    scale: f32,
    suffix: &'static str,
}

impl Target<'_> {
    fn take_window(&self) -> Result<Rc<MinimalSoftwareWindow>, Box<dyn Error>> {
        self.platform
            .last
            .borrow_mut()
            .take()
            .ok_or_else(|| "no window was created".into())
    }

    fn render(&self, window: &MinimalSoftwareWindow, name: &str, size: (u32, u32)) -> Outcome {
        self.render_on(window, name, size, BLACK, None)
    }

    fn render_on(
        &self,
        window: &MinimalSoftwareWindow,
        name: &str,
        size: (u32, u32),
        backdrop: Rgb8Pixel,
        pointer: Option<Pointer>,
    ) -> Outcome {
        let width = (size.0 as f32 * self.scale).round() as u32;
        let height = (size.1 as f32 * self.scale).round() as u32;
        window.dispatch_event(WindowEvent::ScaleFactorChanged {
            scale_factor: self.scale,
        });
        window.set_size(PhysicalSize::new(width, height));
        if let Some(pointer) = pointer {
            let position = LogicalPosition::new(pointer.x, pointer.y);
            window.dispatch_event(WindowEvent::PointerMoved { position });
            if pointer.pressed {
                window.dispatch_event(WindowEvent::PointerPressed {
                    position,
                    button: PointerEventButton::Left,
                });
            }
        }
        window.request_redraw();
        let mut pixels = vec![PremultipliedRgbaColor::background(); (width * height) as usize];
        window.draw_if_needed(|renderer| {
            renderer.render(&mut pixels, width as usize);
        });
        let path = self.out.join(format!("{name}{}.png", self.suffix));
        let mut encoder = png::Encoder::new(BufWriter::new(File::create(&path)?), width, height);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let over = |top: u8, below: u8, alpha: u8| {
            top.saturating_add((u16::from(below) * u16::from(255 - alpha) / 255) as u8)
        };
        let bytes: Vec<u8> = pixels
            .iter()
            .flat_map(|pixel| {
                [
                    over(pixel.red, backdrop.r, pixel.alpha),
                    over(pixel.green, backdrop.g, pixel.alpha),
                    over(pixel.blue, backdrop.b, pixel.alpha),
                ]
            })
            .collect();
        encoder.write_header()?.write_image_data(&bytes)?;
        Ok(())
    }
}

fn main() -> Outcome {
    let out = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("target/ui-snapshot"));
    fs::create_dir_all(&out)?;
    let platform = Rc::new(Headless::default());
    slint::platform::set_platform(Box::new(Shared(Rc::clone(&platform))))
        .map_err(|error| format!("{error:?}"))?;

    for (scale, suffix) in [(1.0_f32, ""), (1.25, "-125")] {
        let target = Target {
            platform: &platform,
            out: &out,
            scale,
            suffix,
        };
        settings_shots(&target, true)?;
        settings_shots(&target, false)?;
        menu_shot(&target)?;
        stack_shot(&target)?;
        dock_shots(&target)?;
    }
    println!("snapshots written to {}", out.display());
    Ok(())
}

fn settings_shots(target: &Target<'_>, dark: bool) -> Outcome {
    let theme = if dark { "dark" } else { "light" };
    let window = SettingsWindow::new()?;
    window.invoke_use_dark(dark);
    fill_settings(&window);
    window.show()?;
    let surface = target.take_window()?;

    window.set_current_tab(0);
    target.render(&surface, &format!("settings-dock-{theme}"), (1000, 1160))?;
    window.set_config_status(
        "Imported dock.json. The previous configuration is kept as config.before-import.json. 2 values in the file were adjusted (see the log). The monitor in the file is not connected, so the dock is on the primary monitor."
            .into(),
    );
    target.render(
        &surface,
        &format!("settings-dock-imported-{theme}"),
        (1000, 1160),
    )?;
    window.set_config_status(
        "Nothing was imported. The file is not a valid JSON configuration: expected value at line 1 column 3"
            .into(),
    );
    window.set_config_status_failed(true);
    target.render(
        &surface,
        &format!("settings-dock-import-failed-{theme}"),
        (1000, 1160),
    )?;
    for (name, message, failed) in status_cases() {
        window.set_config_status(message.into());
        window.set_config_status_failed(failed);
        target.render(
            &surface,
            &format!("settings-status-{name}-{theme}"),
            (1000, 600),
        )?;
    }
    window.set_config_status(SharedString::new());
    window.set_config_status_failed(false);
    window.set_edge_index(2);
    target.render(
        &surface,
        &format!("settings-dock-left-edge-{theme}"),
        (1000, 720),
    )?;
    window.set_edge_index(0);

    let tip = window.global::<HelpTip>();
    tip.set_text(TRIGGER_HELP.into());
    tip.set_x(520.0);
    tip.set_top(420.0);
    tip.set_bottom(452.0);
    target.render(&surface, &format!("settings-tooltip-{theme}"), (1000, 720))?;
    tip.set_text(SharedString::new());

    window.set_current_tab(1);
    target.render(&surface, &format!("settings-items-{theme}"), (1000, 720))?;
    target.render(
        &surface,
        &format!("settings-items-short-{theme}"),
        (1000, 600),
    )?;
    window.set_item_has_preview(false);
    window.set_item_target_missing(true);
    target.render(
        &surface,
        &format!("settings-items-placeholder-{theme}"),
        (1000, 720),
    )?;
    new_program_shot(&window, target, &surface, theme)?;
    window.set_item_has_preview(true);
    window.set_item_target_missing(false);
    window.set_item_label("Recycle Bin".into());
    window.set_item_kind("Windows location".into());
    window.set_item_is_program(false);
    window.set_item_is_shell(true);
    window.set_item_is_bin(true);
    window.set_item_target("::{645FF040-5081-101B-9F08-00AA002F954E}".into());
    window.set_item_preview_empty(sample_icon(128, 0x64b5f6));
    window.set_item_has_preview_empty(true);
    window.set_item_preview_full(sample_icon(128, 0xe57373));
    window.set_item_has_preview_full(true);
    window.set_item_icon_full("C:\\Icons\\bin-full.png".into());
    target.render(
        &surface,
        &format!("settings-items-bin-{theme}"),
        (1000, 720),
    )?;
    target.render(
        &surface,
        &format!("settings-items-bin-short-{theme}"),
        (1000, 600),
    )?;
    window.set_item_is_bin(false);
    window.set_item_is_shell(false);
    window.set_item_is_separator(true);
    window.set_item_label("Separator".into());
    window.set_item_kind("Separator".into());
    window.set_selected_item(3);
    target.render(
        &surface,
        &format!("settings-items-separator-{theme}"),
        (1000, 720),
    )?;
    window.set_selected_item(-1);
    target.render(
        &surface,
        &format!("settings-items-empty-{theme}"),
        (1000, 720),
    )?;
    window.hide()?;
    Ok(())
}

const SHORT_PATH: &str = r"C:\Users\Aren\Downloads\config.json";
const DEEP_PATH: &str =
    r"C:\Users\Aren\Documents\Backups\RustDock\ExportedConfigurations\2026-11-30-final\config.json";
const SPACED_PATH: &str = r"D:\Work Files\My Projects\RustDock Backups\Dock Configuration Exports 2026\Final Reviewed Copy\config.json";

fn status_cases() -> Vec<(&'static str, String, bool)> {
    let extreme_path = format!(
        r"C:\{}config.json",
        r"ExportedConfigurationFolder\".repeat(9)
    );
    vec![
        (
            "exported",
            format!("Exported the configuration to {SHORT_PATH}."),
            false,
        ),
        (
            "exported-long",
            format!("Exported the configuration to {DEEP_PATH}."),
            false,
        ),
        (
            "exported-spaces",
            format!("Exported the configuration to {SPACED_PATH}."),
            false,
        ),
        (
            "export-failed-long",
            format!(
                "The configuration could not be exported to {DEEP_PATH}: The system cannot find the path specified. (os error 3)"
            ),
            true,
        ),
        (
            "export-failed-extreme",
            format!(
                "The configuration could not be exported to {extreme_path}: Access is denied. (os error 5)"
            ),
            true,
        ),
        (
            "imported-all",
            "Imported office-dock-2026-11-30.json. The previous configuration is kept as config.before-import.json. 12 values in the file were adjusted (see the log). The monitor in the file is not connected, so the dock is on the primary monitor. It could not be written to the config file and is lost when RustDock quits."
                .into(),
            false,
        ),
        (
            "import-failed-long",
            r#"Nothing was imported. The "dock" section is not valid: unknown variant `bottom-left`, expected one of `bottom`, `top`, `left`, `right` at line 4 column 25 (and 3 more problems)"#
                .into(),
            true,
        ),
    ]
}

fn new_program_shot(
    window: &SettingsWindow,
    target: &Target<'_>,
    surface: &MinimalSoftwareWindow,
    theme: &str,
) -> Outcome {
    let items = window.get_items();
    let Some(list) = items.as_any().downcast_ref::<VecModel<DockItemView>>() else {
        return Err("the item list is not a VecModel".into());
    };
    let previous = (window.get_selected_item(), window.get_item_label());
    list.push(DockItemView {
        id: 200,
        label: "New program".into(),
        glyph: "NP".into(),
        tint: Color::from_rgb_u8(0x4d, 0xd0, 0xe1),
        icon: Image::default(),
        has_icon: false,
        target_missing: true,
        separator: false,
    });
    window.set_selected_item(list.row_count() as i32 - 1);
    window.set_item_label("New program".into());
    window.set_item_glyph("NP".into());
    window.set_item_target(SharedString::new());
    window.set_item_target_missing(true);
    window.set_item_has_preview(false);
    target.render(
        surface,
        &format!("settings-items-new-program-{theme}"),
        (1000, 720),
    )?;
    list.remove(list.row_count() - 1);
    window.set_selected_item(previous.0);
    window.set_item_label(previous.1);
    Ok(())
}

fn fill_settings(window: &SettingsWindow) {
    window.set_monitor_names(strings(&[
        "Primary monitor",
        "BenQ GL2580 (1920×1080)",
        "AORUS FO27Q2 (2560×1440, primary)",
    ]));
    window.set_monitor_index(2);
    window.set_edge_names(strings(&["Bottom", "Top", "Left", "Right"]));
    window.set_alignment_names(strings(&["Start", "Center", "End"]));
    window.set_behavior_names(strings(&["Raise on hover", "Auto-hide", "Always on top"]));
    window.set_label_mode_names(strings(&["On hover", "Never"]));
    window.set_theme_names(strings(&["System", "Light", "Dark"]));
    window.set_folder_mode_names(strings(&["Stack", "Explorer window"]));
    window.set_preset_names(strings(&["Task Manager", "Control Panel", "Recycle Bin"]));
    window.set_edge_index(0);
    window.set_alignment_index(1);
    window.set_behavior_index(0);
    window.set_label_mode_index(0);
    window.set_theme_index(0);
    window.set_edge_hint(
        "This edge borders another monitor, so the pointer won't stop at it and the dock is harder to bring up."
            .into(),
    );
    window.set_offset(0);
    window.set_margin(0);
    window.set_icon_size(48);
    window.set_spacing(8);
    window.set_separator_width(12);
    window.set_use_work_area(true);
    window.set_lower_delay(200);
    window.set_trigger_thickness(8);
    window.set_stack_max_items(60);
    window.set_stack_name_lines(1);
    window.set_offset_range(NumberRange {
        minimum: -16384,
        maximum: 16384,
    });
    window.set_margin_range(NumberRange {
        minimum: 0,
        maximum: 4096,
    });
    window.set_icon_size_range(NumberRange {
        minimum: 16,
        maximum: 512,
    });
    window.set_spacing_range(NumberRange {
        minimum: 0,
        maximum: 512,
    });
    window.set_separator_width_range(NumberRange {
        minimum: 2,
        maximum: 256,
    });
    window.set_lower_delay_range(NumberRange {
        minimum: 0,
        maximum: 60000,
    });
    window.set_trigger_thickness_range(NumberRange {
        minimum: 1,
        maximum: 4096,
    });
    window.set_stack_max_items_range(NumberRange {
        minimum: 8,
        maximum: 5000,
    });
    window.set_stack_name_lines_range(NumberRange {
        minimum: 1,
        maximum: 5,
    });
    let mut list = sample_items();
    list.insert(3, separator_view(100));
    window.set_items(ModelRc::new(VecModel::from(list)));
    window.set_selected_item(0);
    window.set_item_kind("Program".into());
    window.set_item_is_program(true);
    window.set_item_label("File Explorer".into());
    window.set_item_target("%SystemRoot%\\explorer.exe".into());
    window.set_item_preview(sample_icon(128, 0xf6c34a));
    window.set_item_has_preview(true);
    window.set_item_glyph("FE".into());
    window.set_item_tint(Color::from_rgb_u8(0xe5, 0x73, 0x73));
}

fn menu_shot(target: &Target<'_>) -> Outcome {
    let entry = |label: &str, icon, destructive, enabled| MenuEntryView {
        label: label.into(),
        icon,
        destructive,
        enabled,
    };
    let menus = [
        (
            "menu",
            vec![
                entry("Item settings…", MenuIcon::ItemSettings, false, true),
                entry("Change icon…", MenuIcon::ChangeIcon, false, true),
                entry("Dock settings…", MenuIcon::DockSettings, false, true),
                entry("Quit RustDock", MenuIcon::Quit, true, true),
            ],
        ),
        (
            "menu-bin-full",
            vec![
                entry("Empty Recycle Bin…", MenuIcon::EmptyBin, false, true),
                entry("Item settings…", MenuIcon::ItemSettings, false, true),
                entry("Change icon…", MenuIcon::ChangeIcon, false, true),
                entry("Dock settings…", MenuIcon::DockSettings, false, true),
                entry("Quit RustDock", MenuIcon::Quit, true, true),
            ],
        ),
        (
            "menu-bin-empty",
            vec![
                entry("Empty Recycle Bin…", MenuIcon::EmptyBin, false, false),
                entry("Item settings…", MenuIcon::ItemSettings, false, true),
                entry("Change icon…", MenuIcon::ChangeIcon, false, true),
                entry("Dock settings…", MenuIcon::DockSettings, false, true),
                entry("Quit RustDock", MenuIcon::Quit, true, true),
            ],
        ),
    ];
    for (name, entries) in menus {
        let rows = entries.len() as u32;
        let window = ContextMenuWindow::new()?;
        window.set_entries(ModelRc::new(VecModel::from(entries)));
        window.set_highlighted(1);
        window.show()?;
        let surface = target.take_window()?;
        target.render(&surface, name, (208, 12 + rows * 32))?;
        window.hide()?;
    }
    Ok(())
}

const SHORT_NAMES: [(&str, u32); 6] = [
    ("Projects", 0xf6c34a),
    ("Photos", 0xf6c34a),
    ("report.pdf", 0xe57373),
    ("notes.txt", 0x64b5f6),
    ("setup.exe", 0x81c784),
    ("music.mp3", 0x9575cd),
];

const LONG_NAMES: [(&str, u32); 6] = [
    ("Holiday photos from the summer trip to the coast", 0xf6c34a),
    ("Project Phoenix", 0xf6c34a),
    (
        "Quarterly financial report final version reviewed by finance.pdf",
        0xe57373,
    ),
    (
        "ThisIsAVeryLongFileNameWithoutAnySpacesAtAll_backup_2026.tar.gz",
        0x64b5f6,
    ),
    (
        "An extremely long document title that needs far more room than a narrow tile can ever give it.docx",
        0x81c784,
    ),
    ("notes.txt", 0x9575cd),
];

fn stack_shot(target: &Target<'_>) -> Outcome {
    stack_render(target, "stack", &SHORT_NAMES, 1)?;
    for lines in [1, 3, 5] {
        stack_render(target, &format!("stack-lines-{lines}"), &LONG_NAMES, lines)?;
    }
    Ok(())
}

fn stack_render(
    target: &Target<'_>,
    name: &str,
    entries: &[(&str, u32)],
    name_lines: i32,
) -> Outcome {
    let name_height = name_lines * 15 + 1;
    let cell_height = 68 + name_height;
    let window = FolderStackWindow::new()?;
    window.set_heading("Downloads".into());
    window.set_entries(ModelRc::new(VecModel::from(
        entries
            .iter()
            .enumerate()
            .map(|(index, (name, tint))| StackEntryView {
                name: (*name).into(),
                icon: sample_icon(48, *tint),
                has_icon: true,
                is_folder: index < 2,
            })
            .collect::<Vec<_>>(),
    )));
    window.set_columns(3);
    window.set_name_lines(name_lines);
    window.set_name_height(name_height as f32);
    window.set_cell_height(cell_height as f32);
    window.show()?;
    let surface = target.take_window()?;
    target.render(
        &surface,
        name,
        (2 * 12 + 3 * 96, (44 + 2 * cell_height + 12) as u32),
    )?;
    window.hide()?;
    Ok(())
}

fn sample_items() -> Vec<DockItemView> {
    let entries = [
        ("File Explorer", "FE", 0xe57373, true, false),
        ("Downloads", "D", 0xffb74d, true, false),
        ("Task Manager", "TM", 0xfbc02d, false, false),
        ("Control Panel", "CP", 0x81c784, true, false),
        ("Old Tool", "OT", 0x4dd0e1, false, true),
        ("Recycle Bin", "RB", 0x64b5f6, true, false),
    ];
    entries
        .iter()
        .enumerate()
        .map(
            |(index, (label, glyph, tint, has_icon, missing))| DockItemView {
                id: index as i32 + 1,
                label: (*label).into(),
                glyph: (*glyph).into(),
                tint: Color::from_argb_encoded(0xff00_0000 | tint),
                icon: if *has_icon {
                    sample_icon(32, *tint)
                } else {
                    Image::default()
                },
                has_icon: *has_icon,
                target_missing: *missing,
                separator: false,
            },
        )
        .collect()
}

fn separator_view(id: i32) -> DockItemView {
    DockItemView {
        id,
        label: "Separator".into(),
        glyph: SharedString::new(),
        tint: Color::from_rgb_u8(0, 0, 0),
        icon: Image::default(),
        has_icon: false,
        target_missing: false,
        separator: true,
    }
}

fn empty_view(id: i32) -> DockItemView {
    DockItemView {
        id,
        label: "New program".into(),
        glyph: "NP".into(),
        tint: Color::from_rgb_u8(0x4d, 0xd0, 0xe1),
        icon: Image::default(),
        has_icon: false,
        target_missing: true,
        separator: false,
    }
}

fn dock_items() -> Vec<DockItemView> {
    let mut items: Vec<DockItemView> = sample_items().into_iter().take(3).collect();
    items.push(separator_view(100));
    items.extend(sample_items().into_iter().skip(3));
    items.push(empty_view(101));
    items
}

struct DockMetrics {
    icon: f32,
    tile_padding: f32,
    spacing: f32,
    separator: f32,
    padding: f32,
}

impl DockMetrics {
    fn of(window: &DockWindow) -> Self {
        Self {
            icon: window.get_icon_size(),
            tile_padding: window.get_tile_padding(),
            spacing: window.get_tile_spacing(),
            separator: window.get_separator_width(),
            padding: window.get_dock_padding(),
        }
    }

    fn tile(&self) -> f32 {
        self.icon + 2.0 * self.tile_padding
    }

    fn extent(&self, item: &DockItemView) -> f32 {
        if item.separator {
            self.separator
        } else {
            self.tile()
        }
    }

    fn length(&self, items: &[DockItemView]) -> f32 {
        let tiles: f32 = items.iter().map(|item| self.extent(item)).sum();
        tiles + (items.len() as f32 - 1.0) * self.spacing + 2.0 * self.padding
    }

    fn thickness(&self) -> f32 {
        self.tile() + 2.0 * self.padding
    }

    fn center(&self, items: &[DockItemView], index: usize) -> f32 {
        let before: f32 = items[..index].iter().map(|item| self.extent(item)).sum();
        self.padding + before + index as f32 * self.spacing + self.extent(&items[index]) / 2.0
    }
}

fn dock_window(
    items: &[DockItemView],
    separator: f32,
    spacing: Option<f32>,
    vertical: bool,
) -> Result<DockWindow, Box<dyn Error>> {
    let window = DockWindow::new()?;
    window.set_items(ModelRc::new(VecModel::from(items.to_vec())));
    window.set_separator_width(separator);
    if let Some(spacing) = spacing {
        window.set_tile_spacing(spacing);
    }
    window.set_vertical(vertical);
    window.show()?;
    Ok(window)
}

fn dock_shots(target: &Target<'_>) -> Outcome {
    let items = dock_items();
    let backdrops = [
        ("dark", Rgb8Pixel::new(31, 31, 31)),
        ("light", Rgb8Pixel::new(214, 214, 214)),
    ];
    let default_spacing = DockWindow::new()?.get_tile_spacing();

    for (name, separator) in [("dock", 14.0), ("dock-wide-separator", 40.0)] {
        let window = dock_window(&items, separator, None, false)?;
        let surface = target.take_window()?;
        let metrics = DockMetrics::of(&window);
        let size = (
            metrics.length(&items).round() as u32,
            metrics.thickness().round() as u32,
        );
        target.render(&surface, name, size)?;
        window.hide()?;
    }

    for spacing in [0.0, default_spacing] {
        for (backdrop_name, backdrop) in backdrops {
            let window = dock_window(&items, 14.0, Some(spacing), false)?;
            let surface = target.take_window()?;
            let metrics = DockMetrics::of(&window);
            let size = (
                metrics.length(&items).round() as u32,
                metrics.thickness().round() as u32,
            );
            let pointer = Pointer {
                x: metrics.center(&items, 1),
                y: metrics.thickness() / 2.0,
                pressed: false,
            };
            target.render_on(
                &surface,
                &format!("dock-hover-{backdrop_name}-spacing{spacing}"),
                size,
                backdrop,
                Some(pointer),
            )?;
            window.hide()?;
        }
    }

    let window = dock_window(&items, 14.0, Some(0.0), false)?;
    let surface = target.take_window()?;
    let metrics = DockMetrics::of(&window);
    let size = (
        metrics.length(&items).round() as u32,
        metrics.thickness().round() as u32,
    );
    let pointer = Pointer {
        x: metrics.center(&items, 1),
        y: metrics.thickness() / 2.0,
        pressed: true,
    };
    target.render_on(
        &surface,
        "dock-pressed-spacing0",
        size,
        backdrops[0].1,
        Some(pointer),
    )?;
    window.hide()?;

    let vertical_items = vertical_dock_items();
    let window = dock_window(&vertical_items, 20.0, None, true)?;
    let surface = target.take_window()?;
    let metrics = DockMetrics::of(&window);
    target.render(
        &surface,
        "dock-vertical",
        (
            metrics.thickness().round() as u32,
            metrics.length(&vertical_items).round() as u32,
        ),
    )?;
    window.hide()?;
    framed_dock_shots(target, backdrops)
}

fn vertical_dock_items() -> Vec<DockItemView> {
    let mut list: Vec<DockItemView> = sample_items().into_iter().take(2).collect();
    list.push(separator_view(100));
    list.extend(sample_items().into_iter().skip(2).take(2));
    list
}

fn framed_dock_shots(target: &Target<'_>, backdrops: [(&str, Rgb8Pixel); 2]) -> Outcome {
    let horizontal_items = dock_items();
    let vertical_items = vertical_dock_items();
    for ((theme, backdrop), dark) in backdrops.into_iter().zip([true, false]) {
        for (name, items, vertical) in [
            ("dock-framed", &horizontal_items, false),
            ("dock-framed-vertical", &vertical_items, true),
        ] {
            let window = dock_window(items, 14.0, None, vertical)?;
            let surface = target.take_window()?;
            window.set_framed(true);
            window.set_dark(dark);
            let metrics = DockMetrics::of(&window);
            let length = metrics.length(items).round() as u32;
            let thickness = metrics.thickness().round() as u32;
            let along = metrics.center(items, 1);
            let across = metrics.thickness() / 2.0;
            let (size, x, y) = if vertical {
                ((thickness, length), across, along)
            } else {
                ((length, thickness), along, across)
            };
            let pointer = Pointer {
                x,
                y,
                pressed: false,
            };
            target.render_on(
                &surface,
                &format!("{name}-{theme}"),
                size,
                backdrop,
                Some(pointer),
            )?;
            window.hide()?;
        }
    }
    Ok(())
}

fn sample_icon(size: u32, rgb: u32) -> Image {
    let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(size, size);
    let [_, r, g, b] = rgb.to_be_bytes();
    let center = size as f32 / 2.0;
    for (index, pixel) in buffer.make_mut_slice().iter_mut().enumerate() {
        let x = (index as u32 % size) as f32 + 0.5 - center;
        let y = (index as u32 / size) as f32 + 0.5 - center;
        let shade = 1.0 - (y + center) / (2.0 * center) * 0.35;
        *pixel = if x.abs().max(y.abs()) < center * 0.82 {
            Rgba8Pixel {
                r: (f32::from(r) * shade) as u8,
                g: (f32::from(g) * shade) as u8,
                b: (f32::from(b) * shade) as u8,
                a: 255,
            }
        } else {
            Rgba8Pixel {
                r: 0,
                g: 0,
                b: 0,
                a: 0,
            }
        };
    }
    Image::from_rgba8(buffer)
}

fn strings(values: &[&str]) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(
        values
            .iter()
            .map(|value| SharedString::from(*value))
            .collect::<Vec<_>>(),
    ))
}
