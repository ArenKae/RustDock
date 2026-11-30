use std::collections::HashMap;

use ::windows::Win32::Devices::Display::{
    DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
    DISPLAYCONFIG_DEVICE_INFO_HEADER, DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO,
    DISPLAYCONFIG_SOURCE_DEVICE_NAME, DISPLAYCONFIG_TARGET_DEVICE_NAME, DisplayConfigGetDeviceInfo,
    GetDisplayConfigBufferSizes, QDC_ONLY_ACTIVE_PATHS, QueryDisplayConfig,
};
use ::windows::Win32::Foundation::{ERROR_SUCCESS, LPARAM, RECT};
use ::windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW,
};
use ::windows::Win32::UI::WindowsAndMessaging::MONITORINFOF_PRIMARY;
use ::windows::core::BOOL;

use super::{Rect, dpi};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MonitorInfo {
    pub device_name: String,
    pub device_path: String,
    pub friendly_name: String,
    pub bounds: Rect,
    pub work_area: Rect,
    pub dpi: u32,
    pub primary: bool,
}

impl MonitorInfo {
    pub fn id(&self) -> &str {
        if self.device_path.is_empty() {
            &self.device_name
        } else {
            &self.device_path
        }
    }
}

struct TargetIdentity {
    device_path: String,
    friendly_name: String,
}

pub fn enumerate() -> Vec<MonitorInfo> {
    let targets = active_targets();
    let mut handles: Vec<HMONITOR> = Vec::new();
    let collector = LPARAM(&mut handles as *mut Vec<HMONITOR> as isize);
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(collect_handle), collector) };
    let mut monitors: Vec<MonitorInfo> = handles
        .into_iter()
        .filter_map(|handle| describe(handle, &targets))
        .collect();
    monitors.sort_by_key(|monitor| (monitor.bounds.left, monitor.bounds.top));
    monitors
}

unsafe extern "system" fn collect_handle(
    monitor: HMONITOR,
    _context: HDC,
    _bounds: *mut RECT,
    collector: LPARAM,
) -> BOOL {
    let handles = unsafe { &mut *(collector.0 as *mut Vec<HMONITOR>) };
    handles.push(monitor);
    true.into()
}

fn describe(monitor: HMONITOR, targets: &HashMap<String, TargetIdentity>) -> Option<MonitorInfo> {
    let mut info = MONITORINFOEXW {
        monitorInfo: MONITORINFO {
            cbSize: size_of::<MONITORINFOEXW>() as u32,
            ..Default::default()
        },
        ..Default::default()
    };
    let found = unsafe {
        GetMonitorInfoW(
            monitor,
            &mut info as *mut MONITORINFOEXW as *mut MONITORINFO,
        )
    };
    if !found.as_bool() {
        return None;
    }
    let device_name = wide_to_string(&info.szDevice);
    let target = targets.get(&device_name);
    Some(MonitorInfo {
        device_path: target
            .map(|found| found.device_path.clone())
            .unwrap_or_default(),
        friendly_name: target
            .map(|found| found.friendly_name.clone())
            .unwrap_or_default(),
        device_name,
        bounds: info.monitorInfo.rcMonitor.into(),
        work_area: info.monitorInfo.rcWork.into(),
        dpi: dpi::monitor_dpi(monitor),
        primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
    })
}

fn active_targets() -> HashMap<String, TargetIdentity> {
    let mut path_count = 0;
    let mut mode_count = 0;
    let sized = unsafe {
        GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut path_count, &mut mode_count)
    };
    if sized != ERROR_SUCCESS {
        return HashMap::new();
    }
    let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); path_count as usize];
    let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mode_count as usize];
    let queried = unsafe {
        QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &mut path_count,
            paths.as_mut_ptr(),
            &mut mode_count,
            modes.as_mut_ptr(),
            None,
        )
    };
    if queried != ERROR_SUCCESS {
        return HashMap::new();
    }
    paths.truncate(path_count as usize);
    paths
        .iter()
        .filter_map(|path| Some((source_name(path)?, target_identity(path)?)))
        .collect()
}

fn source_name(path: &DISPLAYCONFIG_PATH_INFO) -> Option<String> {
    let mut request = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
            size: size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
            adapterId: path.sourceInfo.adapterId,
            id: path.sourceInfo.id,
        },
        ..Default::default()
    };
    query_device_info(std::ptr::from_mut(&mut request).cast())
        .then(|| wide_to_string(&request.viewGdiDeviceName))
}

fn target_identity(path: &DISPLAYCONFIG_PATH_INFO) -> Option<TargetIdentity> {
    let mut request = DISPLAYCONFIG_TARGET_DEVICE_NAME {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
            size: size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32,
            adapterId: path.targetInfo.adapterId,
            id: path.targetInfo.id,
        },
        ..Default::default()
    };
    query_device_info(std::ptr::from_mut(&mut request).cast()).then(|| TargetIdentity {
        device_path: wide_to_string(&request.monitorDevicePath),
        friendly_name: wide_to_string(&request.monitorFriendlyDeviceName),
    })
}

fn query_device_info(packet: *mut DISPLAYCONFIG_DEVICE_INFO_HEADER) -> bool {
    let status = unsafe { DisplayConfigGetDeviceInfo(packet) };
    status == ERROR_SUCCESS.0 as i32
}

fn wide_to_string(buffer: &[u16]) -> String {
    let length = buffer
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..length])
}
