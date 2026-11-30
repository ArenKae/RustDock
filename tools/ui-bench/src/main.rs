#![windows_subsystem = "windows"]

use std::cell::{Cell, RefCell};
use std::error::Error;
use std::rc::Rc;
use std::time::Duration;

use slint::{
    ComponentHandle, Image, ModelRc, PhysicalPosition, PhysicalSize, Rgba8Pixel, SharedPixelBuffer,
    VecModel,
};

slint::include_modules!();

const _: () = assert!(
    cfg!(feature = "software") as u8
        + cfg!(feature = "skia") as u8
        + cfg!(feature = "skia-software") as u8
        + cfg!(feature = "femtovg-wgpu") as u8
        == 1,
    "enable exactly one renderer feature"
);

const DOCK_LABELS: [&str; 12] = [
    "Terminal",
    "Browser",
    "Mail",
    "Music",
    "Photos",
    "Notes",
    "Code",
    "Files",
    "Settings",
    "Calendar",
    "Games",
    "Recycle Bin",
];
const STACK_ENTRY_COUNT: usize = 40;
const LARGE_ICON_PX: u32 = 256;
const TOGGLE_INTERVAL: Duration = Duration::from_millis(100);
const BACKDROP_POSITION: (i32, i32) = (340, 500);
const BACKDROP_SIZE: (u32, u32) = (1600, 900);
const BACKDROP_SETTLE: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, PartialEq, Eq)]
enum StackMode {
    Reuse,
    Recreate,
}

struct Options {
    translucent: bool,
    open_stack: bool,
    backdrop: bool,
    hover_index: i32,
    stack_mode: StackMode,
    cycles: u32,
    batches: u32,
    cycle_delay: Duration,
    batch_pause: Duration,
    icon_px: u32,
    dock_position: PhysicalPosition,
    stack_position: PhysicalPosition,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            translucent: false,
            open_stack: false,
            backdrop: false,
            hover_index: -1,
            stack_mode: StackMode::Reuse,
            cycles: 0,
            batches: 1,
            cycle_delay: Duration::ZERO,
            batch_pause: Duration::from_secs(10),
            icon_px: 60,
            dock_position: PhysicalPosition::new(400, 1250),
            stack_position: PhysicalPosition::new(400, 560),
        }
    }
}

impl Options {
    fn parse(mut args: impl Iterator<Item = String>) -> Result<Self, String> {
        let mut options = Self::default();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--translucent" => options.translucent = true,
                "--open-stack" => options.open_stack = true,
                "--backdrop" => options.backdrop = true,
                "--hover-index" => options.hover_index = parse_value(&arg, args.next())?,
                "--stack-mode" => {
                    options.stack_mode = match args.next().as_deref() {
                        Some("reuse") => StackMode::Reuse,
                        Some("recreate") => StackMode::Recreate,
                        other => return Err(format!("invalid --stack-mode value: {other:?}")),
                    }
                }
                "--cycle-stack" => options.cycles = parse_value(&arg, args.next())?,
                "--cycle-batches" => options.batches = parse_value(&arg, args.next())?,
                "--cycle-delay-ms" => {
                    options.cycle_delay = Duration::from_millis(parse_value(&arg, args.next())?)
                }
                "--batch-pause-ms" => {
                    options.batch_pause = Duration::from_millis(parse_value(&arg, args.next())?)
                }
                "--icon-px" => options.icon_px = parse_value(&arg, args.next())?,
                "--dock-pos" => options.dock_position = parse_position(&arg, args.next())?,
                "--stack-pos" => options.stack_position = parse_position(&arg, args.next())?,
                _ => return Err(format!("unknown argument: {arg}")),
            }
        }
        Ok(options)
    }
}

fn parse_value<T: std::str::FromStr>(flag: &str, value: Option<String>) -> Result<T, String> {
    let value = value.ok_or_else(|| format!("{flag} requires a value"))?;
    value
        .parse()
        .map_err(|_| format!("invalid value for {flag}: {value}"))
}

fn parse_position(flag: &str, value: Option<String>) -> Result<PhysicalPosition, String> {
    let value = value.ok_or_else(|| format!("{flag} requires a value"))?;
    let (x, y) = value
        .split_once(',')
        .ok_or_else(|| format!("{flag} expects x,y"))?;
    Ok(PhysicalPosition::new(
        parse_value(flag, Some(x.to_owned()))?,
        parse_value(flag, Some(y.to_owned()))?,
    ))
}

struct Stack {
    mode: StackMode,
    translucent: bool,
    position: PhysicalPosition,
    entries: ModelRc<StackEntry>,
    window: RefCell<Option<StackWindow>>,
    open: Cell<bool>,
}

impl Stack {
    fn toggle(&self) -> Result<(), slint::PlatformError> {
        if self.open.get() {
            self.close()
        } else {
            self.show()
        }
    }

    fn show(&self) -> Result<(), slint::PlatformError> {
        let mut slot = self.window.borrow_mut();
        if slot.is_none() {
            *slot = Some(self.create()?);
        }
        if let Some(window) = slot.as_ref() {
            window.window().set_position(self.position);
            window.show()?;
        }
        self.open.set(true);
        Ok(())
    }

    fn close(&self) -> Result<(), slint::PlatformError> {
        let mut slot = self.window.borrow_mut();
        if let Some(window) = slot.as_ref() {
            window.hide()?;
        }
        if self.mode == StackMode::Recreate {
            *slot = None;
        }
        self.open.set(false);
        Ok(())
    }

    fn create(&self) -> Result<StackWindow, slint::PlatformError> {
        let window = StackWindow::new()?;
        window.set_entries(self.entries.clone());
        window.set_heading(format!("Downloads · {STACK_ENTRY_COUNT} items").into());
        window.set_translucent(self.translucent);
        Ok(window)
    }
}

#[derive(Clone, Copy)]
struct CyclePlan {
    toggles_per_batch: u32,
    batches: u32,
    pause: Duration,
}

fn run_cycle_step(stack: Rc<Stack>, plan: CyclePlan, batch: u32, toggles_done: u32) {
    if let Err(error) = stack.toggle() {
        eprintln!("stack toggle failed: {error}");
        return;
    }
    let toggles_done = toggles_done + 1;
    if toggles_done < plan.toggles_per_batch {
        slint::Timer::single_shot(TOGGLE_INTERVAL, move || {
            run_cycle_step(stack, plan, batch, toggles_done)
        });
        return;
    }
    println!("batch-done {batch}");
    if batch < plan.batches {
        slint::Timer::single_shot(plan.pause, move || {
            run_cycle_step(stack, plan, batch + 1, 0)
        });
    } else {
        println!("cycle-done");
    }
}

fn select_backend() -> Result<(), slint::PlatformError> {
    let selector = slint::BackendSelector::new().backend_name("winit".into());
    #[cfg(feature = "software")]
    let selector = selector.renderer_name("software".into());
    #[cfg(feature = "skia")]
    let selector = selector.renderer_name("skia".into()).require_d3d();
    #[cfg(feature = "skia-software")]
    let selector = selector.renderer_name("skia-software".into());
    #[cfg(feature = "femtovg-wgpu")]
    let selector = selector.renderer_name("femtovg-wgpu".into()).require_d3d();
    selector.select()
}

fn hsv_to_rgb(hue: f32, saturation: f32, value: f32) -> (f32, f32, f32) {
    let scaled = hue.fract() * 6.0;
    let sector = scaled.floor();
    let fraction = scaled - sector;
    let p = value * (1.0 - saturation);
    let q = value * (1.0 - saturation * fraction);
    let t = value * (1.0 - saturation * (1.0 - fraction));
    match sector as u32 {
        0 => (value, t, p),
        1 => (q, value, p),
        2 => (p, value, t),
        3 => (p, q, value),
        4 => (t, p, value),
        _ => (value, p, q),
    }
}

fn make_icon(px: u32, hue: f32) -> Image {
    let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(px, px);
    let size = px as f32;
    let half = size / 2.0;
    let radius = size * 0.22;
    let corner = half - size * 0.06 - radius;
    let glyph_radius = size * 0.18;
    let (red, green, blue) = hsv_to_rgb(hue, 0.6, 0.95);
    let width = px as usize;
    for (index, pixel) in buffer.make_mut_slice().iter_mut().enumerate() {
        let x = (index % width) as f32 + 0.5 - half;
        let y = (index / width) as f32 + 0.5 - half;
        let qx = (x.abs() - corner).max(0.0);
        let qy = (y.abs() - corner).max(0.0);
        let coverage = (0.5 - ((qx * qx + qy * qy).sqrt() - radius)).clamp(0.0, 1.0);
        let glyph = (glyph_radius - (x * x + y * y).sqrt() + 0.5).clamp(0.0, 1.0) * 0.6;
        let shade = 1.05 - 0.4 * ((y + half) / size);
        let channel =
            |c: f32| (((c * shade) * (1.0 - glyph) + glyph).clamp(0.0, 1.0) * 255.0) as u8;
        *pixel = Rgba8Pixel {
            r: channel(red),
            g: channel(green),
            b: channel(blue),
            a: (coverage * 255.0) as u8,
        };
    }
    Image::from_rgba8(buffer)
}

fn make_backdrop(width: u32, height: u32) -> Image {
    let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(width, height);
    let row_length = width as usize;
    for (index, pixel) in buffer.make_mut_slice().iter_mut().enumerate() {
        let x = index % row_length;
        let y = index / row_length;
        let stripe = ((x + y) / 48).is_multiple_of(4);
        let checker = (x / 32 + y / 32).is_multiple_of(2);
        *pixel = match (stripe, checker) {
            (true, _) => Rgba8Pixel::new(230, 80, 40, 255),
            (false, true) => Rgba8Pixel::new(235, 235, 235, 255),
            (false, false) => Rgba8Pixel::new(120, 160, 220, 255),
        };
    }
    Image::from_rgba8(buffer)
}

fn make_icons(icon_px: u32) -> Vec<Image> {
    let count = DOCK_LABELS.len();
    (0..count)
        .map(|index| {
            let px = if index + 1 == count {
                LARGE_ICON_PX
            } else {
                icon_px
            };
            make_icon(px, index as f32 / count as f32)
        })
        .collect()
}

fn dock_items(icons: &[Image]) -> ModelRc<BenchItem> {
    let items: Vec<BenchItem> = icons
        .iter()
        .zip(DOCK_LABELS)
        .map(|(icon, label)| BenchItem {
            icon: icon.clone(),
            label: label.into(),
        })
        .collect();
    ModelRc::new(VecModel::from(items))
}

fn stack_entries(icons: &[Image]) -> ModelRc<StackEntry> {
    let regular = &icons[..icons.len() - 1];
    let entries: Vec<StackEntry> = (0..STACK_ENTRY_COUNT)
        .map(|index| StackEntry {
            icon: regular[index % regular.len()].clone(),
            name: format!("Document {:02}.txt", index + 1).into(),
        })
        .collect();
    ModelRc::new(VecModel::from(entries))
}

fn show_backdrop() -> Result<BackdropWindow, slint::PlatformError> {
    let (x, y) = BACKDROP_POSITION;
    let (width, height) = BACKDROP_SIZE;
    let window = BackdropWindow::new()?;
    window.set_pattern(make_backdrop(width, height));
    window.window().set_position(PhysicalPosition::new(x, y));
    window.window().set_size(PhysicalSize::new(width, height));
    window.show()?;
    Ok(window)
}

fn main() -> Result<(), Box<dyn Error>> {
    let options = Options::parse(std::env::args().skip(1))?;
    select_backend()?;

    let icons = make_icons(options.icon_px);
    let _backdrop = if options.backdrop {
        Some(show_backdrop()?)
    } else {
        None
    };

    let stack = Rc::new(Stack {
        mode: options.stack_mode,
        translucent: options.translucent,
        position: options.stack_position,
        entries: stack_entries(&icons),
        window: RefCell::new(None),
        open: Cell::new(false),
    });

    let dock = DockWindow::new()?;
    dock.set_items(dock_items(&icons));
    dock.set_translucent(options.translucent);
    dock.set_forced_hover_index(options.hover_index);
    dock.window().set_position(options.dock_position);
    dock.on_item_clicked({
        let stack = Rc::clone(&stack);
        move |_| {
            if let Err(error) = stack.toggle() {
                eprintln!("stack toggle failed: {error}");
            }
        }
    });

    let reveal = {
        let dock = dock.clone_strong();
        let stack = Rc::clone(&stack);
        let open_stack = options.open_stack;
        move || -> Result<(), slint::PlatformError> {
            if open_stack {
                stack.show()?;
            }
            dock.show()?;
            println!("ready");
            Ok(())
        }
    };

    if options.backdrop {
        slint::Timer::single_shot(BACKDROP_SETTLE, move || {
            if let Err(error) = reveal() {
                eprintln!("failed to show bench windows: {error}");
            }
        });
    } else {
        reveal()?;
    }

    if options.cycles > 0 {
        let plan = CyclePlan {
            toggles_per_batch: options.cycles * 2,
            batches: options.batches.max(1),
            pause: options.batch_pause,
        };
        let stack = Rc::clone(&stack);
        slint::Timer::single_shot(options.cycle_delay, move || {
            run_cycle_step(stack, plan, 1, 0)
        });
    }

    slint::run_event_loop()?;
    Ok(())
}
