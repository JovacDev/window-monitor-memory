//! Runs the real program against real windows, with one screen split in two.
#![cfg(windows)]

use std::path::PathBuf;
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

fn rect_of(hwnd: HWND) -> [i32; 4] {
    unsafe {
        let mut r: RECT = std::mem::zeroed();
        GetWindowRect(hwnd, &mut r);
        [r.left, r.top, r.right - r.left, r.bottom - r.top]
    }
}

struct Session {
    dir: PathBuf,
    _program: Running,
}

impl Session {
    fn start(name: &str, settings: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("wmm-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("settings.txt"), settings).unwrap();
        Self::run(dir, &[])
    }

    fn run(dir: PathBuf, args: &[&str]) -> Self {
        let _ = std::fs::remove_file(dir.join("log.txt"));
        let program = Running(
            Command::new(env!("CARGO_BIN_EXE_window-monitor-memory"))
                .args(args)
                .env("WMM_DATA_DIR", &dir)
                .env("WMM_TEST_SPLIT", "1")
                .spawn()
                .unwrap(),
        );
        let session = Self {
            dir,
            _program: program,
        };
        wait_until("program start", || {
            session.read("log.txt").contains("started")
        });
        pump(Duration::from_millis(500));
        session
    }

    fn read(&self, file: &str) -> String {
        std::fs::read_to_string(self.dir.join(file)).unwrap_or_default()
    }

    fn saved(&self, text: &str) -> bool {
        self.read("apps.tsv")
            .lines()
            .any(|l| l.starts_with("real_windows") && l.contains(text))
    }

    fn close(&self, hwnd: HWND, expected: &str) {
        unsafe { ShowWindow(hwnd, SW_HIDE) };
        wait_until(expected, || self.saved(expected));
        unsafe { DestroyWindow(hwnd) };
        pump(Duration::from_millis(300));
    }
}

/// One test, because only one copy of the program can run at a time.
#[test]
fn windows_reopen_where_they_were_left() {
    let middle = unsafe { GetSystemMetrics(SM_CXSCREEN) } / 2;
    only_the_monitor(middle);
    already_open_at_startup(middle);
    size_position_and_maximized(middle);
}

fn only_the_monitor(middle: i32) {
    let session = Session::start("monitor", "");
    let first = open_window(20);
    wait_until("first window learned", || session.saved("\tleft\t"));
    move_to(first, middle + 20);
    session.close(first, "\tright\t");

    let second = open_window(20);
    wait_until("window placed", || left_of(second) >= middle);
    assert_eq!(rect_of(second), [middle + 20, 40, 420, 420]);

    // Some applications restore their own position right after opening.
    move_to(second, 20);
    wait_until("window placed again", || left_of(second) >= middle);

    pump(Duration::from_secs(4));
    assert!(session.saved("\tright\t"));
    println!("{}", session.read("log.txt"));
    unsafe { DestroyWindow(second) };
}

fn size_position_and_maximized(middle: i32) {
    let session = Session::start("size", "remember_size_and_position=true");
    let chosen = [middle + 30, 60, 450, 480];
    let first = open_window(20);
    wait_until("first window learned", || session.saved("\tleft\t"));
    let [x, y, width, height] = chosen;
    let flags = SWP_NOZORDER | SWP_NOACTIVATE;
    unsafe { SetWindowPos(first, null_mut(), x, y, width, height, flags) };
    session.close(first, "\tright\t30,60,450,480,normal");

    let second = open_window(20);
    wait_until("size and position restored", || rect_of(second) == chosen);
    pump(Duration::from_secs(4));
    unsafe { ShowWindow(second, SW_MAXIMIZE) };
    session.close(second, ",maximized");

    let third = open_window(20);
    wait_until("maximized again", || unsafe { IsZoomed(third) } != 0);
    pump(Duration::from_millis(500));
    unsafe { ShowWindow(third, SW_RESTORE) };
    assert_eq!(rect_of(third), chosen, "restores to the remembered size");
    println!("{}", session.read("log.txt"));
    unsafe { DestroyWindow(third) };
}

/// Windows may open an app before this program when the computer starts.
fn already_open_at_startup(middle: i32) {
    let session = Session::start("startup", "");
    let first = open_window(20);
    wait_until("first window learned", || session.saved("\tleft\t"));
    move_to(first, middle + 30);
    session.close(first, "\tright\t");
    let dir = session.dir.clone();
    drop(session);

    let early = open_window(20);
    let by_hand = Session::run(dir.clone(), &[]);
    pump(Duration::from_secs(2));
    assert!(left_of(early) < middle, "started by hand, it moves nothing");
    drop(by_hand);

    let session = Session::run(dir, &["--startup"]);
    wait_until("early window placed", || left_of(early) >= middle);
    println!("{}", session.read("log.txt"));
    unsafe { DestroyWindow(early) };
}
