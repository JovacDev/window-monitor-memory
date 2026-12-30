use std::mem::{size_of, zeroed};
use std::path::Path;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{HWND, POINT};
use windows_sys::Win32::Globalization::GetUserDefaultUILanguage;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use super::{wide, WM_TRAY};

const LANG_SPANISH: u16 = 0x0A;

pub enum Choice {
    Pause,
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

pub fn add(hwnd: HWND) {
    unsafe {
        let mut data = icon_data(hwnd);
        data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        data.uCallbackMessage = WM_TRAY;
        data.hIcon = LoadIconW(null_mut(), IDI_APPLICATION);
        for (slot, unit) in data.szTip.iter_mut().zip(wide("Window Monitor Memory")) {
            *slot = unit;
        }
        Shell_NotifyIconW(NIM_ADD, &data);
    }
}

pub fn remove(hwnd: HWND) {
    unsafe { Shell_NotifyIconW(NIM_DELETE, &icon_data(hwnd)) };
}

pub fn menu(hwnd: HWND, paused: bool) -> Option<Choice> {
    unsafe {
        let spanish = GetUserDefaultUILanguage() & 0x3FF == LANG_SPANISH;
        let label = |es: &str, en: &str| wide(if spanish { es } else { en });
        let menu = CreatePopupMenu();
        let checked = if paused { MF_CHECKED } else { MF_UNCHECKED };
        AppendMenuW(
            menu,
            MF_STRING | checked,
            1,
            label("En pausa", "Paused").as_ptr(),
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
            _ => None,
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
