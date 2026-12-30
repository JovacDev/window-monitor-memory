mod autostart;
mod log;
mod monitors;
mod tray;
mod window;

use std::cell::RefCell;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::time::Instant;

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::Accessibility::{SetWinEventHook, HWINEVENTHOOK};
use windows_sys::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use log::Log;
use window_monitor_memory::geometry::{monitor_of, Monitor};
use window_monitor_memory::memory::{Exclusions, Memory};
use window_monitor_memory::tracker::Tracker;

const WM_TRAY: u32 = WM_APP + 1;
const WM_DEFERRED_EVENT: u32 = WM_APP + 2;
const TIMER: usize = 1;
const IDLE_MS: u32 = 1000;
const SETTLING_MS: u32 = 250;

struct App {
    tracker: Tracker,
    monitors: Vec<Monitor>,
    log: Log,
    data_dir: PathBuf,
    main_window: HWND,
    taskbar_created: u32,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// Runs `f` unless the state is already in use further up the stack.
fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|cell| cell.try_borrow_mut().ok()?.as_mut().map(f))
}

pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

fn data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("WMM_DATA_DIR") {
        return dir.into();
    }
    let base = std::env::var_os("LOCALAPPDATA").map_or_else(std::env::temp_dir, PathBuf::from);
    base.join("WindowMonitorMemory")
}

pub fn run() {
    unsafe {
        let mutex_name = wide("Local\\WindowMonitorMemory");
        let mutex = CreateMutexW(null(), 0, mutex_name.as_ptr());
        if mutex.is_null() || GetLastError() == ERROR_ALREADY_EXISTS {
            return;
        }
        // Without this Windows reports scaled coordinates that do not match between monitors.
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);

        let data_dir = data_dir();
        let _ = std::fs::create_dir_all(&data_dir);

        let class = wide("WindowMonitorMemory");
        let instance = GetModuleHandleW(null());
        let mut definition: WNDCLASSW = std::mem::zeroed();
        definition.lpfnWndProc = Some(window_proc);
        definition.hInstance = instance;
        definition.lpszClassName = class.as_ptr();
        RegisterClassW(&definition);
        // A hidden top-level window: message-only ones do not receive WM_DISPLAYCHANGE.
        let main_window = CreateWindowExW(
            0,
            class.as_ptr(),
            class.as_ptr(),
            WS_POPUP,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        if main_window.is_null() {
            return;
        }

        let mut app = App {
            tracker: Tracker::new(
                Memory::load(data_dir.join("apps.tsv")),
                Exclusions::load(data_dir.join("excluded.txt")),
            ),
            monitors: monitors::connected(),
            log: Log::open(data_dir.join("log.txt")),
            data_dir,
            main_window,
            taskbar_created: RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()),
        };
        app.log.write(&format!(
            "started v{} with {} monitor(s)",
            env!("CARGO_PKG_VERSION"),
            app.monitors.len()
        ));
        for m in &app.monitors {
            app.log.write(&format!("monitor {} {:?}", m.id, m.bounds));
        }
        for hwnd in window::all_top_level() {
            app.window_existing(hwnd);
        }
        APP.with(|cell| *cell.borrow_mut() = Some(app));

        for (first, last) in [
            (EVENT_SYSTEM_MOVESIZESTART, EVENT_SYSTEM_MOVESIZEEND),
            (EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE),
        ] {
            let hook = SetWinEventHook(
                first,
                last,
                null_mut(),
                Some(on_event),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            );
            if hook.is_null() {
                with_app(|app| app.log.write("could not listen to window events"));
                return;
            }
        }
        autostart::refresh(autostart::ENTRY);
        tray::add(main_window);
        SetTimer(main_window, TIMER, IDLE_MS, None);

        let mut message: MSG = std::mem::zeroed();
        while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        tray::remove(main_window);
    }
}

unsafe extern "system" fn on_event(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    object: i32,
    child: i32,
    _thread: u32,
    _time: u32,
) {
    if object != OBJID_WINDOW || child != 0 || hwnd.is_null() {
        return;
    }
    if with_app(|app| app.handle_event(event, hwnd)).is_none() {
        let main_window = FindWindowW(wide("WindowMonitorMemory").as_ptr(), null());
        PostMessageW(
            main_window,
            WM_DEFERRED_EVENT,
            event as WPARAM,
            hwnd as LPARAM,
        );
    }
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_TIMER => {
            with_app(App::tick);
        }
        WM_DEFERRED_EVENT => {
            with_app(|app| app.handle_event(wparam as u32, lparam as HWND));
        }
        WM_DISPLAYCHANGE => {
            with_app(App::displays_changed);
        }
        WM_SETTINGCHANGE => {
            with_app(|app| app.monitors = monitors::connected());
        }
        WM_TRAY if matches!(lparam as u32, WM_RBUTTONUP | WM_LBUTTONUP) => show_menu(hwnd),
        WM_DESTROY => PostQuitMessage(0),
        _ => {
            if with_app(|app| app.taskbar_created == message) == Some(true) {
                tray::add(hwnd);
            }
            return DefWindowProcW(hwnd, message, wparam, lparam);
        }
    }
    0
}

/// The menu runs its own message loop, so the state must be free while it is open.
unsafe fn show_menu(hwnd: HWND) {
    let Some((paused, apps)) = with_app(|app| (app.tracker.paused(), app.tracker.apps())) else {
        return;
    };
    let starts_with_windows = autostart::is_enabled(autostart::ENTRY);
    match tray::menu(hwnd, paused, starts_with_windows, &apps) {
        Some(tray::Choice::Pause) => {
            with_app(|app| {
                app.tracker.set_paused(!paused);
                app.log.write(if paused { "resumed" } else { "paused" });
            });
        }
        Some(tray::Choice::Autostart) => {
            let saved = autostart::set_enabled(autostart::ENTRY, !starts_with_windows);
            with_app(|app| {
                app.log.write(&format!(
                    "start with Windows={} saved={saved}",
                    !starts_with_windows
                ))
            });
        }
        Some(tray::Choice::ToggleExcluded(name)) => {
            with_app(|app| {
                app.tracker.toggle_excluded(&name);
                app.log.write(&format!("exclusion changed for {name}"));
            });
        }
        Some(tray::Choice::OpenData) => {
            if let Some(dir) = with_app(|app| app.data_dir.clone()) {
                tray::open_folder(&dir);
            }
        }
        Some(tray::Choice::Exit) => {
            DestroyWindow(hwnd);
        }
        None => {}
    }
}

impl App {
    fn monitor_id(&self, hwnd: HWND) -> Option<String> {
        let rect = window::restored_or_current_rect(hwnd)?;
        monitor_of(&rect, &self.monitors).map(|m| m.id.clone())
    }

    fn window_existing(&mut self, hwnd: HWND) {
        if !window::is_app_window(hwnd) || window::is_cloaked(hwnd) {
            return;
        }
        if let (Some(app), Some(monitor)) = (window::app_name(hwnd), self.monitor_id(hwnd)) {
            self.tracker
                .existing(hwnd as isize, &app, &monitor, window::is_main(hwnd));
        }
    }

    fn handle_event(&mut self, event: u32, hwnd: HWND) {
        let id = hwnd as isize;
        match event {
            EVENT_OBJECT_SHOW => self.window_opened(hwnd),
            EVENT_OBJECT_HIDE => {
                let monitor = self.monitor_id(hwnd);
                self.tracker.closed(id, monitor.as_deref(), &self.monitors);
            }
            EVENT_OBJECT_DESTROY => self.tracker.closed(id, None, &self.monitors),
            EVENT_SYSTEM_MOVESIZESTART => {
                if let Some(monitor) = self.monitor_id(hwnd) {
                    self.tracker.drag_started(id, &monitor);
                }
            }
            EVENT_SYSTEM_MOVESIZEEND => {
                if let Some(monitor) = self.monitor_id(hwnd) {
                    self.tracker.drag_ended(id, &monitor, &self.monitors);
                }
            }
            _ => {}
        }
    }

    fn window_opened(&mut self, hwnd: HWND) {
        if !window::is_app_window(hwnd) {
            return;
        }
        let (Some(app), Some(monitor)) = (window::app_name(hwnd), self.monitor_id(hwnd)) else {
            return;
        };
        let main = window::is_main(hwnd);
        let target = self.tracker.opened(
            hwnd as isize,
            &app,
            &monitor,
            main,
            &self.monitors,
            Instant::now(),
        );
        self.log.write(&format!(
            "opened {app} main={main} on {monitor}, remembered {:?}",
            self.tracker.remembered(&app)
        ));
        if let Some(target) = target {
            self.move_to(hwnd, &target);
        }
        self.adjust_timer();
    }

    fn move_to(&mut self, hwnd: HWND, target: &str) {
        let from = window::restored_or_current_rect(hwnd)
            .and_then(|rect| monitor_of(&rect, &self.monitors));
        let to = self.monitors.iter().find(|m| m.id == target);
        if let (Some(from), Some(to)) = (from, to) {
            let sent = window::move_between(hwnd, from, to);
            self.log.write(&format!("moving to {target}: sent={sent}"));
        }
    }

    fn tick(&mut self) {
        let now = Instant::now();
        if self.tracker.quiet_ended(now) {
            self.monitors = monitors::connected();
            for id in self.tracker.window_ids() {
                let hwnd = id as HWND;
                let Some(monitor) = self.monitor_id(hwnd) else {
                    continue;
                };
                if let Some(target) = self.tracker.rebased(id, &monitor, &self.monitors, now) {
                    self.move_to(hwnd, &target);
                }
            }
        } else {
            // Keyboard moves (Win+Shift+arrow) raise no event, but only affect the active window.
            let mut ids = self.tracker.settling_ids();
            let active = unsafe { GetForegroundWindow() } as isize;
            if !ids.contains(&active) {
                ids.push(active);
            }
            for id in ids {
                let hwnd = id as HWND;
                let Some(monitor) = self.monitor_id(hwnd) else {
                    continue;
                };
                if let Some(target) = self.tracker.checked(id, &monitor, &self.monitors, now) {
                    self.move_to(hwnd, &target);
                }
            }
        }
        self.adjust_timer();
    }

    fn adjust_timer(&self) {
        let interval = if self.tracker.settling_ids().is_empty() {
            IDLE_MS
        } else {
            SETTLING_MS
        };
        unsafe { SetTimer(self.main_window, TIMER, interval, None) };
    }

    fn displays_changed(&mut self) {
        self.monitors = monitors::connected();
        self.tracker.displays_changed(Instant::now());
        self.log
            .write(&format!("{} monitor(s) now", self.monitors.len()));
    }
}
