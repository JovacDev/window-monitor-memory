use std::collections::BTreeMap;
use std::mem::{size_of, zeroed};
use std::path::Path;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{HWND, POINT};
use windows_sys::Win32::Globalization::GetUserDefaultUILanguage;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use super::{wide, WM_TRAY};

const LANG_SPANISH: u16 = 0x0A;
const FIRST_APP: usize = 100;
/// Same number as in `build.rs`.
const ICON_RESOURCE: usize = 1;

pub struct State {
    pub paused: bool,
    pub restores_frame: bool,
    pub starts_with_windows: bool,
    /// App name and whether it is excluded.
    pub apps: BTreeMap<String, bool>,
}

pub enum Choice {
    RestoreFrame,
    Pause,
    Autostart,
    ToggleExcluded(String),
    OpenData,
    Exit,
}

fn icon_data(hwnd: HWND) -> NOTIFYICONDATAW {
    unsafe {
        let mut data: NOTIFYICONDATAW = zeroed();
        data.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        data.hWnd = hwnd;
        data.uID = 1;
        data
    }
}

/// The program's own icon, in the size drawn for the notification area.
fn icon() -> HICON {
    unsafe {
        let icon = LoadImageW(
            GetModuleHandleW(null()),
            ICON_RESOURCE as *const u16,
            IMAGE_ICON,
            GetSystemMetrics(SM_CXSMICON),
            GetSystemMetrics(SM_CYSMICON),
            LR_SHARED,
        );
        if icon.is_null() {
            LoadIconW(null_mut(), IDI_APPLICATION)
        } else {
            icon
        }
    }
}

pub fn add(hwnd: HWND) {
    unsafe {
        let mut data = icon_data(hwnd);
        data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        data.uCallbackMessage = WM_TRAY;
        data.hIcon = icon();
        for (slot, unit) in data.szTip.iter_mut().zip(wide("Window Monitor Memory")) {
            *slot = unit;
        }
        Shell_NotifyIconW(NIM_ADD, &data);
    }
}

pub fn remove(hwnd: HWND) {
    unsafe { Shell_NotifyIconW(NIM_DELETE, &icon_data(hwnd)) };
}

pub fn menu(hwnd: HWND, state: &State) -> Option<Choice> {
    unsafe {
        let spanish = GetUserDefaultUILanguage() & 0x3FF == LANG_SPANISH;
        let label = |es: &str, en: &str| wide(if spanish { es } else { en });
        let menu = CreatePopupMenu();
        let check = |on: bool| if on { MF_CHECKED } else { MF_UNCHECKED };
        AppendMenuW(
            menu,
            MF_STRING | check(state.paused),
            1,
            label("En pausa", "Paused").as_ptr(),
        );
        AppendMenuW(
            menu,
            MF_STRING | check(state.starts_with_windows),
            4,
            label("Iniciar con Windows", "Start with Windows").as_ptr(),
        );
        AppendMenuW(
            menu,
            MF_STRING | check(state.restores_frame),
            5,
            label(
                "Recordar también tamaño y posición",
                "Remember size and position too",
            )
            .as_ptr(),
        );
        let excluded = CreatePopupMenu();
        for (index, (app, is_excluded)) in state.apps.iter().enumerate() {
            // A single "&" would be shown as an underline.
            let name = wide(&app.replace('&', "&&"));
            AppendMenuW(
                excluded,
                MF_STRING | check(*is_excluded),
                FIRST_APP + index,
                name.as_ptr(),
            );
        }
        let availability = if state.apps.is_empty() {
            MF_GRAYED
        } else {
            MF_ENABLED
        };
        AppendMenuW(
            menu,
            MF_POPUP | availability,
            excluded as usize,
            label("Excluir apps", "Exclude apps").as_ptr(),
        );
        AppendMenuW(
            menu,
            MF_STRING,
            2,
            label("Abrir carpeta de datos", "Open data folder").as_ptr(),
        );
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        AppendMenuW(menu, MF_STRING, 3, label("Salir", "Exit").as_ptr());

        let mut cursor = POINT { x: 0, y: 0 };
        GetCursorPos(&mut cursor);
        // Otherwise the menu stays open when clicking elsewhere.
        SetForegroundWindow(hwnd);
        let chosen = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
            cursor.x,
            cursor.y,
            0,
            hwnd,
            null(),
        );
        DestroyMenu(menu);
        match chosen {
            1 => Some(Choice::Pause),
            2 => Some(Choice::OpenData),
            3 => Some(Choice::Exit),
            4 => Some(Choice::Autostart),
            5 => Some(Choice::RestoreFrame),
            id => (id as usize)
                .checked_sub(FIRST_APP)
                .and_then(|index| state.apps.keys().nth(index))
                .map(|app| Choice::ToggleExcluded(app.clone())),
        }
    }
}

pub fn open_folder(path: &Path) {
    let path = wide(&path.to_string_lossy());
    unsafe {
        ShellExecuteW(
            null_mut(),
            wide("open").as_ptr(),
            path.as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        )
    };
}
