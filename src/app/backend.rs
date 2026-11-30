use std::cell::Cell;
use std::rc::Rc;

use slint::winit_030::winit::platform::windows::WindowAttributesExtWindows;
use slint::winit_030::winit::window::WindowLevel;
use tracing::debug;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WindowRole {
    #[default]
    Regular,
    DockSurface,
    Label,
    Popup,
}

pub struct WindowRoles {
    next: Rc<Cell<WindowRole>>,
}

impl WindowRoles {
    pub fn expect_next(&self, role: WindowRole) {
        self.next.set(role);
    }
}

pub fn select(owner: isize) -> Result<WindowRoles, slint::PlatformError> {
    let next = Rc::new(Cell::new(WindowRole::Regular));
    let hook_role = Rc::clone(&next);
    slint::BackendSelector::new()
        .backend_name("winit".into())
        .renderer_name("skia-software".into())
        .with_winit_window_attributes_hook(move |attributes| match hook_role.take() {
            WindowRole::Regular => attributes,
            role @ (WindowRole::DockSurface | WindowRole::Label) => {
                debug!(?role, "configuring no-activate window attributes");
                attributes
                    .with_active(false)
                    .with_skip_taskbar(true)
                    .with_drag_and_drop(false)
                    .with_owner_window(owner)
            }
            WindowRole::Popup => {
                debug!("configuring popup window attributes");
                attributes
                    .with_skip_taskbar(true)
                    .with_drag_and_drop(false)
                    .with_owner_window(owner)
                    .with_window_level(WindowLevel::AlwaysOnTop)
            }
        })
        .select()?;
    Ok(WindowRoles { next })
}
