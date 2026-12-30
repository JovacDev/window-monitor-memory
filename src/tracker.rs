//! Decides when a window is moved and when its monitor is remembered.

use std::collections::{BTreeMap, HashMap};
use std::time::{Duration, Instant};

use crate::geometry::{find_monitor, Monitor};
use crate::memory::{Exclusions, Memory};

/// Some apps restore their own position just after showing the window,
/// so a placed window is watched for a moment.
const SETTLE: Duration = Duration::from_secs(3);
/// Bounds the tug-of-war with an app that insists on its own position.
const MAX_MOVES: u32 = 4;
/// Windows shuffles windows around by itself when monitors come and go.
/// Those moves are not the user's and must never be remembered.
const QUIET: Duration = Duration::from_secs(10);

pub type WindowId = isize;

struct Settling {
    target: String,
    until: Instant,
    moves: u32,
}

struct Tracked {
    app: String,
    monitor: String,
    main: bool,
    settling: Option<Settling>,
    /// Opened while its remembered monitor was disconnected.
    awaiting: bool,
}

pub struct Tracker {
    windows: HashMap<WindowId, Tracked>,
    memory: Memory,
    excluded: Exclusions,
    drag: Option<(WindowId, String)>,
    quiet_until: Option<Instant>,
    paused: bool,
}

impl Tracker {
    pub fn new(memory: Memory, excluded: Exclusions) -> Self {
        Self {
            windows: HashMap::new(),
            memory,
            excluded,
            drag: None,
            quiet_until: None,
            paused: false,
        }
    }

    pub fn remembered(&self, app: &str) -> Option<&str> {
        self.memory.get(app)
    }

    pub fn paused(&self) -> bool {
        self.paused
    }

    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
        if paused {
            for window in self.windows.values_mut() {
                window.settling = None;
                window.awaiting = false;
            }
        }
    }

    /// Open and excluded apps, with whether each one is excluded.
    pub fn apps(&self) -> BTreeMap<String, bool> {
        let open = self.windows.values().map(|w| &w.app);
        open.chain(self.excluded.iter())
            .map(|app| (app.clone(), self.excluded.contains(app)))
            .collect()
    }

    pub fn toggle_excluded(&mut self, app: &str) {
        let _ = self.excluded.toggle(app);
        for window in self.windows.values_mut().filter(|w| w.app == app) {
            window.settling = None;
            window.awaiting = false;
        }
    }

    fn ignores(&self, app: &str) -> bool {
        self.paused || self.excluded.contains(app)
    }

    pub fn settling_ids(&self) -> Vec<WindowId> {
        self.windows
            .iter()
            .filter(|(_, w)| w.settling.is_some())
            .map(|(id, _)| *id)
            .collect()
    }

    pub fn window_ids(&self) -> Vec<WindowId> {
        self.windows.keys().copied().collect()
    }

    /// A window that was already open when the program started: learn, never move.
    pub fn existing(&mut self, id: WindowId, app: &str, monitor: &str, main: bool) {
        self.track(id, app, monitor, main);
        if main && self.memory.get(app).is_none() {
            self.remember(app, monitor);
        }
    }

    /// Returns the monitor the new window must be moved to, if any.
    pub fn opened(
        &mut self,
        id: WindowId,
        app: &str,
        monitor: &str,
        main: bool,
        monitors: &[Monitor],
        now: Instant,
    ) -> Option<String> {
        if self.windows.contains_key(&id) {
            return None;
        }
        // Second windows stay where they open: moving them would break
        // dragging a browser tab out into its own window.
        let has_sibling = self.windows.values().any(|w| w.main && w.app == app);
        self.track(id, app, monitor, main);
        if self.ignores(app) || has_sibling {
            return None;
        }
        let Some(saved) = self.memory.get(app) else {
            if main {
                self.remember(app, monitor);
            }
            return None;
        };
        let target = find_monitor(saved, monitors).map(|m| m.id.clone());
        let window = self.windows.get_mut(&id)?;
        let Some(target) = target else {
            window.awaiting = true;
            return None;
        };
        let needs_move = target != monitor;
        window.settling = Some(Settling {
            target: target.clone(),
            until: now + SETTLE,
            moves: u32::from(needs_move),
        });
        needs_move.then_some(target)
    }

    /// Periodic check of one window. Returns the monitor it must be moved to, if any.
    pub fn checked(
        &mut self,
        id: WindowId,
        monitor: &str,
        monitors: &[Monitor],
        now: Instant,
    ) -> Option<String> {
        let quiet = self.quiet_until.is_some();
        let dragging = self.drag.as_ref().is_some_and(|(d, _)| *d == id);
        let window = self.windows.get_mut(&id)?;
        if let Some(settling) = &mut window.settling {
            if now < settling.until {
                if monitor != settling.target && settling.moves < MAX_MOVES {
                    settling.moves += 1;
                    return Some(settling.target.clone());
                }
                return None;
            }
            window.settling = None;
            window.monitor = monitor.to_owned();
            return None;
        }
        if quiet || dragging || window.monitor == monitor {
            return None;
        }
        window.monitor = monitor.to_owned();
        let app = window.app.clone();
        self.remember_if_connected(&app, monitor, monitors);
        None
    }

    pub fn drag_started(&mut self, id: WindowId, monitor: &str) {
        self.drag = Some((id, monitor.to_owned()));
        if let Some(window) = self.windows.get_mut(&id) {
            window.settling = None;
        }
    }

    pub fn drag_ended(&mut self, id: WindowId, monitor: &str, monitors: &[Monitor]) {
        let start = self.drag.take().filter(|(d, _)| *d == id).map(|(_, m)| m);
        let Some(window) = self.windows.get_mut(&id) else {
            return;
        };
        window.monitor = monitor.to_owned();
        let app = window.app.clone();
        if start.is_some_and(|s| s != monitor) {
            // An explicit choice, valid even if the old monitor is unplugged.
            window.awaiting = false;
            self.remember(&app, monitor);
        } else if self.quiet_until.is_none() {
            self.remember_if_connected(&app, monitor, monitors);
        }
    }

    /// `monitor` is `None` when the window is already gone.
    pub fn closed(&mut self, id: WindowId, monitor: Option<&str>, monitors: &[Monitor]) {
        let Some(window) = self.windows.remove(&id) else {
            return;
        };
        let Some(monitor) = monitor else { return };
        if window.settling.is_none() && self.quiet_until.is_none() && window.monitor != monitor {
            self.remember_if_connected(&window.app, monitor, monitors);
        }
    }

    pub fn displays_changed(&mut self, now: Instant) {
        self.quiet_until = Some(now + QUIET);
    }

    /// True once, when monitors have been stable long enough. The caller then
    /// reports every window through [`Tracker::rebased`].
    pub fn quiet_ended(&mut self, now: Instant) -> bool {
        if self.quiet_until.is_some_and(|until| now >= until) {
            self.quiet_until = None;
            return true;
        }
        false
    }

    /// Accepts the current position without remembering it. Returns the monitor
    /// a window was waiting for, if it has just been connected.
    pub fn rebased(
        &mut self,
        id: WindowId,
        monitor: &str,
        monitors: &[Monitor],
        now: Instant,
    ) -> Option<String> {
        let window = self.windows.get_mut(&id)?;
        window.monitor = monitor.to_owned();
        if !window.awaiting {
            return None;
        }
        let target = find_monitor(self.memory.get(&window.app)?, monitors)?
            .id
            .clone();
        window.awaiting = false;
        if target == monitor {
            return None;
        }
        window.settling = Some(Settling {
            target: target.clone(),
            until: now + SETTLE,
            moves: 1,
        });
        Some(target)
    }

    fn track(&mut self, id: WindowId, app: &str, monitor: &str, main: bool) {
        self.windows.insert(
            id,
            Tracked {
                app: app.to_owned(),
                monitor: monitor.to_owned(),
                main,
                settling: None,
                awaiting: false,
            },
        );
    }

    fn remember_if_connected(&mut self, app: &str, monitor: &str, monitors: &[Monitor]) {
        let saved_is_missing = self
            .memory
            .get(app)
            .is_some_and(|saved| find_monitor(saved, monitors).is_none());
        if !saved_is_missing {
            self.remember(app, monitor);
        }
    }

    fn remember(&mut self, app: &str, monitor: &str) {
        if self.ignores(app) {
            return;
        }
        // A full disk must not stop the program: the choice still holds until exit.
        let _ = self.memory.set(app, monitor);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::Rect;

    const APP: &str = "discord.exe";

    fn monitors(ids: &[&str]) -> Vec<Monitor> {
        ids.iter()
            .enumerate()
            .map(|(i, id)| {
                let left = i as i32 * 1920;
                let bounds = Rect::new(left, 0, left + 1920, 1080);
                Monitor {
                    id: (*id).into(),
                    bounds,
                    work: bounds,
                }
            })
            .collect()
    }

    fn remembering(monitor: &str) -> Tracker {
        let mut memory = Memory::in_memory();
        memory.set(APP, monitor).unwrap();
        Tracker::new(memory, Exclusions::in_memory())
    }

    fn after(now: Instant, secs: u64) -> Instant {
        now + Duration::from_secs(secs)
    }

    #[test]
    fn reopens_where_it_was_left() {
        let (ms, now) = (monitors(&["1", "2"]), Instant::now());
        let mut t = Tracker::new(Memory::in_memory(), Exclusions::in_memory());
        assert_eq!(t.opened(1, APP, "1", true, &ms, now), None);
        t.drag_started(1, "1");
        t.drag_ended(1, "2", &ms);
        t.closed(1, Some("2"), &ms);
        assert_eq!(t.opened(2, APP, "1", true, &ms, now), Some("2".into()));
    }

    #[test]
    fn keyboard_moves_are_remembered() {
        let (ms, now) = (monitors(&["1", "2"]), Instant::now());
        let mut t = Tracker::new(Memory::in_memory(), Exclusions::in_memory());
        t.opened(1, APP, "1", true, &ms, now);
        t.checked(1, "2", &ms, now);
        assert_eq!(t.remembered(APP), Some("2"));
    }

    #[test]
    fn insists_when_the_app_moves_itself_back_but_not_forever() {
        let (ms, now) = (monitors(&["1", "2"]), Instant::now());
        let mut t = remembering("2");
        t.opened(1, APP, "1", true, &ms, now);
        let moves = (0..10)
            .filter(|_| t.checked(1, "1", &ms, now).is_some())
            .count();
        assert_eq!(moves as u32, MAX_MOVES - 1);
        t.checked(1, "1", &ms, after(now, 4));
        assert_eq!(t.remembered(APP), Some("2"));
    }

    #[test]
    fn dragging_wins_over_placing() {
        let (ms, now) = (monitors(&["1", "2"]), Instant::now());
        let mut t = remembering("2");
        t.opened(1, APP, "1", true, &ms, now);
        t.drag_started(1, "2");
        assert_eq!(t.checked(1, "1", &ms, now), None);
        t.drag_ended(1, "1", &ms);
        assert_eq!(t.remembered(APP), Some("1"));
    }

    #[test]
    fn small_startup_window_does_not_block_the_main_one() {
        let (ms, now) = (monitors(&["1", "2"]), Instant::now());
        let mut t = remembering("2");
        t.opened(1, APP, "1", false, &ms, now);
        assert_eq!(t.opened(2, APP, "1", true, &ms, now), Some("2".into()));
    }

    #[test]
    fn second_window_stays_where_it_opens() {
        let (ms, now) = (monitors(&["1", "2"]), Instant::now());
        let mut t = remembering("2");
        t.existing(1, APP, "2", true);
        assert_eq!(t.opened(2, APP, "1", true, &ms, now), None);
        assert_eq!(t.remembered(APP), Some("2"));
    }

    #[test]
    fn unplugging_a_monitor_keeps_the_memory() {
        let (both, one, now) = (monitors(&["1", "2"]), monitors(&["1"]), Instant::now());
        let mut t = remembering("2");
        t.existing(1, APP, "2", true);
        t.displays_changed(now);
        t.checked(1, "1", &one, now);
        assert!(t.quiet_ended(after(now, 11)));
        t.rebased(1, "1", &one, after(now, 11));
        t.checked(1, "1", &one, after(now, 12));
        t.closed(1, Some("1"), &one);
        assert_eq!(t.remembered(APP), Some("2"));
        assert_eq!(t.opened(2, APP, "1", true, &both, now), Some("2".into()));
    }

    #[test]
    fn window_opened_before_its_monitor_is_ready_moves_later() {
        let (both, one, now) = (monitors(&["1", "2"]), monitors(&["1"]), Instant::now());
        let mut t = remembering("2");
        assert_eq!(t.opened(1, APP, "1", true, &one, now), None);
        t.displays_changed(now);
        assert!(!t.quiet_ended(after(now, 1)));
        assert!(t.quiet_ended(after(now, 11)));
        assert_eq!(t.rebased(1, "1", &both, after(now, 11)), Some("2".into()));
    }

    #[test]
    fn excluded_app_is_left_alone_until_included_again() {
        let (ms, now) = (monitors(&["1", "2"]), Instant::now());
        let mut t = remembering("2");
        t.toggle_excluded(APP);
        assert_eq!(t.opened(1, APP, "1", true, &ms, now), None);
        t.drag_started(1, "2");
        t.drag_ended(1, "1", &ms);
        t.closed(1, Some("1"), &ms);
        assert_eq!(t.remembered(APP), Some("2"));
        assert_eq!(t.apps().get(APP), Some(&true));
        t.toggle_excluded(APP);
        assert_eq!(t.opened(2, APP, "1", true, &ms, now), Some("2".into()));
    }

    #[test]
    fn paused_neither_moves_nor_learns() {
        let (ms, now) = (monitors(&["1", "2"]), Instant::now());
        let mut t = remembering("2");
        t.set_paused(true);
        assert_eq!(t.opened(1, APP, "1", true, &ms, now), None);
        t.drag_started(1, "2");
        t.drag_ended(1, "1", &ms);
        assert_eq!(t.remembered(APP), Some("2"));
    }
}
