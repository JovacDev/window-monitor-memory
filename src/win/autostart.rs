//! Per-user start with Windows. Needs no administrator rights.

use std::mem::size_of_val;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::System::Registry::*;

use super::monitors::text;
use super::wide;

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
pub const ENTRY: &str = "WindowMonitorMemory";
/// Tells a start by Windows from one by hand.
pub const STARTUP_FLAG: &str = "--startup";

/// Quoted, because Windows would otherwise split a path containing spaces.
fn command() -> Option<String> {
    let path = std::env::current_exe().ok()?;
    Some(format!("\"{}\" {STARTUP_FLAG}", path.display()))
}

fn registered(entry: &str) -> Option<String> {
    let mut buffer = [0u16; 2048];
    let mut size = size_of_val(&buffer) as u32;
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            wide(RUN_KEY).as_ptr(),
            wide(entry).as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            buffer.as_mut_ptr().cast(),
            &mut size,
        )
    };
    (result == ERROR_SUCCESS).then(|| text(&buffer))
}

pub fn is_enabled(entry: &str) -> bool {
    registered(entry).is_some()
}

pub fn set_enabled(entry: &str, enabled: bool) -> bool {
    let key = wide(RUN_KEY);
    let name = wide(entry);
    let result = unsafe {
        if enabled {
            let Some(command) = command() else {
                return false;
            };
            let value = wide(&command);
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                REG_SZ,
                value.as_ptr().cast(),
                size_of_val(value.as_slice()) as u32,
            )
        } else {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr())
        }
    };
    result == ERROR_SUCCESS
}

/// Keeps the entry valid after the .exe is moved, replaced by one elsewhere or updated.
pub fn refresh(entry: &str) {
    if registered(entry).is_some_and(|saved| Some(saved) != command()) {
        set_enabled(entry, true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn can_be_turned_on_and_off() {
        let entry = "WindowMonitorMemoryTest";
        assert!(set_enabled(entry, true));
        assert_eq!(registered(entry), command());
        assert!(set_enabled(entry, false));
        assert!(!is_enabled(entry));
    }
}
