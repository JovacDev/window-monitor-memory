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
use window_monitor_memory::geometry::{monitor_of, Frame, Monitor, Place};
use window_monitor_memory::memory::{replace_file, Exclusions, Memory};
use window_monitor_memory::tracker::Tracker;

const WM_TRAY: u32 = WM_APP + 1;
const WM_DEFERRED_EVENT: u32 = WM_APP + 2;
const TIMER: usize = 1;
const SETTINGS_FILE: &str = "settings.txt";
const RESTORE_FRAME: &str = "remember_size_and_position=true";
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
        let settings = std::fs::read_to_string(app.data_dir.join(SETTINGS_FILE));
        let restores_frame = settings.is_ok_and(|s| s.lines().any(|l| l.trim() == RESTORE_FRAME));
        app.tracker.set_restores_frame(restores_frame);
        app.log.write(&format!(
            "started v{} with {} monitor(s)",
            env!("CARGO_PKG_VERSION"),
            app.monitors.len()
        ));
        for m in &app.monitors {
            app.log.write(&format!("monitor {} {:?}", m.id, m.bounds));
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
        // After the hooks, so that no window opened meanwhile is missed.
        let at_startup = std::env::args().any(|arg| arg == autostart::STARTUP_FLAG);
        with_app(|app| {
            for hwnd in window::all_top_level() {
                app.window_existing(hwnd, at_startup);
            }
            app.adjust_timer();
        });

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
    let state = with_app(|app| tray::State {
        paused: app.tracker.paused(),
        restores_frame: app.tracker.restores_frame(),
        starts_with_windows: autostart::is_enabled(autostart::ENTRY),
        apps: app.tracker.apps(),
    });
    let Some(state) = state else {
        return;
    };
    let (paused, starts_with_windows) = (state.paused, state.starts_with_windows);
    match tray::menu(hwnd, &state) {
        Some(tray::Choice::RestoreFrame) => {
            with_app(|app| app.set_restores_frame(!state.restores_frame));
        }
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
    fn place(&self, hwnd: HWND) -> Option<Place> {
        let state = window::state(hwnd)?;
        let monitor = monitor_of(&state.current, &self.monitors)?;
        let restored_on = monitor_of(&state.restored, &self.monitors)?;
        Some(Place {
            monitor: monitor.id.clone(),
            frame: Some(Frame::of(
                &state.restored,
                &restored_on.work,
                state.maximized,
            )),
        })
    }

    fn set_restores_frame(&mut self, enabled: bool) {
        self.tracker.set_restores_frame(enabled);
        let text = if enabled { RESTORE_FRAME } else { "" };
        let saved = replace_file(&self.data_dir.join(SETTINGS_FILE), text).is_ok();
        self.log
            .write(&format!("remember size={enabled} saved={saved}"));
    }

    /// While Windows starts, apps may open before this program does. Those are
    /// placed like new ones; otherwise the user has already arranged them.
    fn window_existing(&mut self, hwnd: HWND, at_startup: bool) {
        if !window::is_app_window(hwnd) || window::is_cloaked(hwnd) {
            return;
        }
        if at_startup {
            self.window_opened(hwnd);
            return;
        }
        if let (Some(app), Some(place)) = (window::app_name(hwnd), self.place(hwnd)) {
            self.tracker
                .existing(hwnd as isize, &app, &place, window::is_main(hwnd));
        }
    }

    fn handle_event(&mut self, event: u32, hwnd: HWND) {
        let id = hwnd as isize;
        match event {
            EVENT_OBJECT_SHOW => self.window_opened(hwnd),
            EVENT_OBJECT_HIDE => {
                let place = self.place(hwnd);
                self.tracker.closed(id, place.as_ref(), &self.monitors);
            }
            EVENT_OBJECT_DESTROY => self.tracker.closed(id, None, &self.monitors),
            EVENT_SYSTEM_MOVESIZESTART => {
                if let Some(place) = self.place(hwnd) {
                    self.tracker.drag_started(id, &place);
                }
            }
            EVENT_SYSTEM_MOVESIZEEND => {
                if let Some(place) = self.place(hwnd) {
                    self.tracker.drag_ended(id, &place, &self.monitors);
                }
            }
            _ => {}
        }
    }

    fn window_opened(&mut self, hwnd: HWND) {
        if !window::is_app_window(hwnd) {
            return;
        }
        let (Some(app), Some(place)) = (window::app_name(hwnd), self.place(hwnd)) else {
            return;
        };
        let main = window::is_main(hwnd);
        let target = self.tracker.opened(
            hwnd as isize,
            &app,
            &place,
            main,
            &self.monitors,
            Instant::now(),
        );
        self.log.write(&format!(
            "opened {app} main={main} at {place:?}, remembered {:?}",
            self.tracker.remembered(&app)
        ));
        if let Some(target) = target {
            self.move_to(hwnd, &target);
        }
        self.adjust_timer();
    }

    fn move_to(&mut self, hwnd: HWND, target: &Place) {
        let Some(to) = self.monitors.iter().find(|m| m.id == target.monitor) else {
            return;
        };
        let sent = match &target.frame {
            Some(frame) => window::apply(hwnd, &frame.rect_on(&to.work), frame.maximized),
            None => window::state(hwnd)
                .and_then(|state| {
                    let from = monitor_of(&state.current, &self.monitors)?;
                    Some(window::move_between(hwnd, &state, from, to))
                })
                .unwrap_or(false),
        };
        self.log
            .write(&format!("moving to {target:?}: sent={sent}"));
    }

    fn tick(&mut self) {
        let now = Instant::now();
        if self.tracker.quiet_ended(now) {
            self.monitors = monitors::connected();
            for id in self.tracker.window_ids() {
                let hwnd = id as HWND;
                let Some(place) = self.place(hwnd) else {
                    continue;
                };
                if let Some(target) = self.tracker.rebased(id, &place, &self.monitors, now) {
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
                let Some(place) = self.place(hwnd) else {
                    continue;
                };
                if let Some(target) = self.tracker.checked(id, &place, &self.monitors, now) {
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
