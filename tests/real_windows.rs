//! Runs the real program against real windows, with one screen split in two.
#![cfg(windows)]

use std::process::{Child, Command};
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

fn pump(duration: Duration) {
    let end = Instant::now() + duration;
    while Instant::now() < end {
        unsafe {
            let mut message: MSG = std::mem::zeroed();
            while PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn wait_until(what: &str, mut condition: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    while !condition() {
        assert!(Instant::now() < end, "timed out: {what}");
        pump(Duration::from_millis(50));
    }
}

fn open_window(x: i32) -> HWND {
    unsafe {
        let mut definition: WNDCLASSW = std::mem::zeroed();
        let class = wide("WmmTestWindow");
        definition.lpfnWndProc = Some(DefWindowProcW);
        definition.lpszClassName = class.as_ptr();
        RegisterClassW(&definition);
        let hwnd = CreateWindowExW(
            0,
            class.as_ptr(),
            class.as_ptr(),
            WS_OVERLAPPEDWINDOW,
            x,
            40,
            420,
            420,
            null_mut(),
            null_mut(),
            null_mut(),
            null(),
        );
        assert!(!hwnd.is_null());
        ShowWindow(hwnd, SW_SHOWNORMAL);
        hwnd
    }
}

fn left_of(hwnd: HWND) -> i32 {
    unsafe {
        let mut rect: RECT = std::mem::zeroed();
        GetWindowRect(hwnd, &mut rect);
        rect.left
    }
}

fn move_to(hwnd: HWND, x: i32) {
    unsafe {
        SetWindowPos(
            hwnd,
            null_mut(),
            x,
            40,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

#[test]
fn a_closed_window_reopens_on_its_last_monitor() {
    let dir = std::env::temp_dir().join(format!("wmm-e2e-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let state = dir.join("apps.tsv");
    let log = dir.join("log.txt");
    let _program = Running(
        Command::new(env!("CARGO_BIN_EXE_window-monitor-memory"))
            .env("WMM_DATA_DIR", &dir)
            .env("WMM_TEST_SPLIT", "1")
            .spawn()
            .unwrap(),
    );
    let read = |path: &std::path::Path| std::fs::read_to_string(path).unwrap_or_default();
    let saved = |monitor: &str| {
        read(&state)
            .lines()
            .any(|l| l.starts_with("real_windows") && l.ends_with(monitor))
    };
    let middle = unsafe { GetSystemMetrics(SM_CXSCREEN) } / 2;

    wait_until("program start", || read(&log).contains("started"));
    pump(Duration::from_millis(500));

    let first = open_window(20);
    wait_until("first window learned", || saved("\tleft"));

    move_to(first, middle + 20);
    unsafe { ShowWindow(first, SW_HIDE) };
    wait_until("move remembered", || saved("\tright"));
    unsafe { DestroyWindow(first) };
    pump(Duration::from_millis(300));

    let second = open_window(20);
    wait_until("window placed", || left_of(second) >= middle);
    assert_eq!(left_of(second), middle + 20, "offset is kept");

    // Some applications restore their own position right after opening.
    move_to(second, 20);
    wait_until("window placed again", || left_of(second) >= middle);

    pump(Duration::from_secs(4));
    assert!(saved("\tright"));
    println!("{}", read(&log));
    unsafe { DestroyWindow(second) };
}
