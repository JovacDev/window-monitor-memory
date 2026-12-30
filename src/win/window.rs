use std::mem::{size_of, zeroed};
use std::ptr::null_mut;

use windows_sys::core::BOOL;
use windows_sys::Win32::Foundation::{CloseHandle, HWND, LPARAM, RECT};
use windows_sys::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows_sys::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use super::monitors::{rect, text};
use window_monitor_memory::geometry::{relocate, Monitor, Rect};

/// Below this size (at 100% scale) a window is taken for a splash screen.
const MIN_MAIN_SIZE: i32 = 400;

pub fn all_top_level() -> Vec<HWND> {
    unsafe extern "system" fn collect(hwnd: HWND, found: LPARAM) -> BOOL {
        (*(found as *mut Vec<HWND>)).push(hwnd);
        1
    }
    let mut found: Vec<HWND> = Vec::new();
    unsafe { EnumWindows(Some(collect), &mut found as *mut _ as LPARAM) };
    found
}

fn style(hwnd: HWND) -> u32 {
    unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) as u32 }
}

fn class_name(hwnd: HWND) -> String {
    let mut buffer = [0u16; 256];
    unsafe { GetClassNameW(hwnd, buffer.as_mut_ptr(), buffer.len() as i32) };
    text(&buffer)
}

/// A real application window, not a dialog, menu, tooltip or part of the shell.
pub fn is_app_window(hwnd: HWND) -> bool {
    unsafe {
        let style = style(hwnd);
        let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let has_frame = style & WS_CAPTION == WS_CAPTION || style & WS_THICKFRAME != 0;
        IsWindowVisible(hwnd) != 0
            && style & WS_CHILD == 0
            && has_frame
            && ex_style & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE) == 0
            && GetWindow(hwnd, GW_OWNER).is_null()
            && class_name(hwnd) != "Windows.UI.Core.CoreWindow"
    }
}

/// Windows on other virtual desktops and suspended Store apps are visible but cloaked.
pub fn is_cloaked(hwnd: HWND) -> bool {
    let mut cloaked = 0u32;
    unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED as u32,
            &mut cloaked as *mut _ as *mut _,
            size_of::<u32>() as u32,
        )
    };
    cloaked != 0
}

/// Distinguishes the window worth remembering from a splash screen.
pub fn is_main(hwnd: HWND) -> bool {
    let min = MIN_MAIN_SIZE * unsafe { GetDpiForWindow(hwnd) }.max(96) as i32 / 96;
    style(hwnd) & WS_THICKFRAME != 0
        && restored_or_current_rect(hwnd).is_some_and(|r| r.width() >= min && r.height() >= min)
}

/// File name only: the folder of apps such as Discord changes on every update.
pub fn app_name(hwnd: HWND) -> Option<String> {
    let path = unsafe {
        let mut process_id = 0;
        GetWindowThreadProcessId(hwnd, &mut process_id);
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, process_id);
        if process.is_null() {
            return None;
        }
        let mut buffer = [0u16; 1024];
        let mut length = buffer.len() as u32;
        let ok = QueryFullProcessImageNameW(process, 0, buffer.as_mut_ptr(), &mut length);
        CloseHandle(process);
        if ok == 0 {
            return None;
        }
        String::from_utf16_lossy(&buffer[..length as usize])
    };
    let name = path.rsplit('\\').next()?.to_lowercase();
    match name.as_str() {
        // Every Store app shares this process, so they cannot be told apart by it.
        "applicationframehost.exe" => None,
        // The desktop, taskbar and task view also belong to Explorer.
        "explorer.exe" if class_name(hwnd) != "CabinetWClass" => None,
        _ => Some(name),
    }
}

fn placement(hwnd: HWND) -> Option<WINDOWPLACEMENT> {
    unsafe {
        let mut placement: WINDOWPLACEMENT = zeroed();
        placement.length = size_of::<WINDOWPLACEMENT>() as u32;
        (GetWindowPlacement(hwnd, &mut placement) != 0).then_some(placement)
    }
}

/// Minimized windows report a fake off-screen position, so their restored one is used.
pub fn restored_or_current_rect(hwnd: HWND) -> Option<Rect> {
    unsafe {
        if IsIconic(hwnd) != 0 {
            return placement(hwnd).map(|p| rect(&p.rcNormalPosition));
        }
        let mut current: RECT = zeroed();
        (GetWindowRect(hwnd, &mut current) != 0).then(|| rect(&current))
    }
}

/// Asynchronous on purpose: a hung application must not freeze this program.
pub fn move_between(hwnd: HWND, from: &Monitor, to: &Monitor) -> bool {
    unsafe {
        if IsIconic(hwnd) != 0 {
            return false;
        }
        let maximized = IsZoomed(hwnd) != 0;
        let current = if maximized {
            placement(hwnd).map(|p| rect(&p.rcNormalPosition))
        } else {
            restored_or_current_rect(hwnd)
        };
        let Some(current) = current else {
            return false;
        };
        let target = relocate(&current, &from.work, &to.work);
        if maximized {
            // Windows only maximizes on another monitor after restoring there first.
            ShowWindowAsync(hwnd, SW_SHOWNOACTIVATE);
        }
        let mut flags = SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS;
        if target.width() == current.width() && target.height() == current.height() {
            // Lets the application rescale itself when the monitors differ in scale.
            flags |= SWP_NOSIZE;
        }
        let moved = SetWindowPos(
            hwnd,
            null_mut(),
            target.left,
            target.top,
            target.width(),
            target.height(),
            flags,
        ) != 0;
        if maximized {
            ShowWindowAsync(hwnd, SW_MAXIMIZE);
        }
        moved
    }
}
