use ::windows::Win32::Foundation::HWND;
use ::windows::Win32::Graphics::Gdi::HMONITOR;
use ::windows::Win32::UI::HiDpi::{
    GetDpiForMonitor, GetDpiForSystem, GetDpiForWindow, MDT_EFFECTIVE_DPI,
};

const BASELINE_DPI: u32 = 96;

pub(super) fn monitor_dpi(monitor: HMONITOR) -> u32 {
    let mut horizontal = BASELINE_DPI;
    let mut vertical = BASELINE_DPI;
    match unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut horizontal, &mut vertical) } {
        Ok(()) => horizontal,
        Err(_) => BASELINE_DPI,
    }
}

pub(super) fn system_dpi() -> u32 {
    match unsafe { GetDpiForSystem() } {
        0 => BASELINE_DPI,
        dpi => dpi,
    }
}

pub(super) fn window_dpi(hwnd: HWND) -> u32 {
    match unsafe { GetDpiForWindow(hwnd) } {
        0 => BASELINE_DPI,
        dpi => dpi,
    }
}
