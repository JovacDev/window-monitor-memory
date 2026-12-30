use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};

use windows_sys::core::BOOL;
use windows_sys::Win32::Foundation::{LPARAM, RECT};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::WindowsAndMessaging::EDD_GET_DEVICE_INTERFACE_NAME;

use window_monitor_memory::geometry::{Monitor, Rect};

pub fn rect(r: &RECT) -> Rect {
    Rect::new(r.left, r.top, r.right, r.bottom)
}

pub fn text(buffer: &[u16]) -> String {
    let end = buffer.iter().position(|c| *c == 0).unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..end])
}

pub fn connected() -> Vec<Monitor> {
    let mut found: Vec<Monitor> = Vec::new();
    unsafe {
        EnumDisplayMonitors(
            null_mut(),
            null(),
            Some(collect),
            &mut found as *mut _ as LPARAM,
        );
    }
    if cfg!(debug_assertions) && std::env::var_os("WMM_TEST_SPLIT").is_some() {
        return split(&found);
    }
    found
}

/// Pretends one screen is two, so moves can be tested on single-monitor machines.
fn split(monitors: &[Monitor]) -> Vec<Monitor> {
    let Some(whole) = monitors.first() else {
        return Vec::new();
    };
    let middle = whole.bounds.left + whole.bounds.width() / 2;
    let half = |id: &str, left: i32, right: i32| Monitor {
        id: id.into(),
        bounds: Rect {
            left,
            right,
            ..whole.bounds
        },
        work: Rect {
            left,
            right,
            ..whole.work
        },
    };
    vec![
        half("left", whole.bounds.left, middle),
        half("right", middle, whole.bounds.right),
    ]
}

unsafe extern "system" fn collect(
    handle: HMONITOR,
    _dc: HDC,
    _rect: *mut RECT,
    found: LPARAM,
) -> BOOL {
    let found = &mut *(found as *mut Vec<Monitor>);
    let mut info: MONITORINFOEXW = zeroed();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    if GetMonitorInfoW(handle, &mut info as *mut _ as *mut MONITORINFO) != 0 {
        found.push(Monitor {
            id: stable_id(&info.szDevice),
            bounds: rect(&info.monitorInfo.rcMonitor),
            work: rect(&info.monitorInfo.rcWork),
        });
    }
    1
}

/// `\\.\DISPLAY2` can change between restarts; the device interface name does not.
unsafe fn stable_id(device: &[u16]) -> String {
    let mut display: DISPLAY_DEVICEW = zeroed();
    display.cb = size_of::<DISPLAY_DEVICEW>() as u32;
    if EnumDisplayDevicesW(
        device.as_ptr(),
        0,
        &mut display,
        EDD_GET_DEVICE_INTERFACE_NAME,
    ) != 0
    {
        let id = text(&display.DeviceID);
        if !id.is_empty() {
            return id;
        }
    }
    text(device)
}
