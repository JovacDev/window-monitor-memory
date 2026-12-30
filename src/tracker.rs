//! Decides when a window is moved and when its monitor is remembered.

use std::collections::{BTreeMap, HashMap};
use std::time::{Duration, Instant};

use crate::geometry::{find_monitor, Frame, Monitor, Place};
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
    target: Place,
    until: Instant,
    moves: u32,
}

struct Tracked {
    app: String,
    place: Place,
    main: bool,
    settling: Option<Settling>,
    /// Opened while its remembered monitor was disconnected.
    awaiting: bool,
}

pub struct Tracker {
    windows: HashMap<WindowId, Tracked>,
    memory: Memory,
    excluded: Exclusions,
    drag: Option<(WindowId, Place)>,
    quiet_until: Option<Instant>,
    paused: bool,
    restores_frame: bool,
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
            restores_frame: false,
        }
    }

    pub fn remembered(&self, app: &str) -> Option<&Place> {
        self.memory.get(app)
    }

    pub fn restores_frame(&self) -> bool {
        self.restores_frame
    }

    /// Frames are always learned; this only decides whether they are used.
    pub fn set_restores_frame(&mut self, restores_frame: bool) {
        self.restores_frame = restores_frame;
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
    pub fn existing(&mut self, id: WindowId, app: &str, place: &Place, main: bool) {
        self.track(id, app, place, main);
        if main && self.memory.get(app).is_none() {
            self.remember(app, place, main);
        }
    }

    /// Returns where the new window must be moved to, if anywhere.
    pub fn opened(
        &mut self,
        id: WindowId,
        app: &str,
        place: &Place,
        main: bool,
        monitors: &[Monitor],
        now: Instant,
    ) -> Option<Place> {
        if self.windows.contains_key(&id) {
            return None;
        }
        // Second windows stay where they open: moving them would break
        // dragging a browser tab out into its own window.
        let has_sibling = self.windows.values().any(|w| w.main && w.app == app);
        self.track(id, app, place, main);
        if self.ignores(app) || has_sibling {
            return None;
        }
        if self.memory.get(app).is_none() {
            if main {
                self.remember(app, place, main);
            }
            return None;
        }
        let Some(target) = self.target(app, main, monitors) else {
            self.windows.get_mut(&id)?.awaiting = true;
            return None;
        };
        self.settle(id, target, place, now)
    }

    /// Periodic check of one window. Returns where it must be moved to, if anywhere.
    pub fn checked(
        &mut self,
        id: WindowId,
        place: &Place,
        monitors: &[Monitor],
        now: Instant,
    ) -> Option<Place> {
        let quiet = self.quiet_until.is_some();
        let dragging = self.drag.as_ref().is_some_and(|(d, _)| *d == id);
        let window = self.windows.get_mut(&id)?;
        if let Some(settling) = &mut window.settling {
            if now < settling.until {
                if strayed(place, &settling.target) && settling.moves < MAX_MOVES {
                    settling.moves += 1;
                    return Some(settling.target.clone());
                }
                return None;
            }
            window.settling = None;
            window.place = place.clone();
            return None;
        }
        if quiet || dragging || window.place == *place {
            return None;
        }
        window.place = place.clone();
        let (app, main) = (window.app.clone(), window.main);
        self.remember_if_connected(&app, place, main, monitors);
        None
    }

    pub fn drag_started(&mut self, id: WindowId, place: &Place) {
        self.drag = Some((id, place.clone()));
        if let Some(window) = self.windows.get_mut(&id) {
            window.settling = None;
        }
    }

    pub fn drag_ended(&mut self, id: WindowId, place: &Place, monitors: &[Monitor]) {
        let start = self.drag.take().filter(|(d, _)| *d == id).map(|(_, p)| p);
        let Some(window) = self.windows.get_mut(&id) else {
            return;
        };
        window.place = place.clone();
        let (app, main) = (window.app.clone(), window.main);
        if start.is_some_and(|s| s.monitor != place.monitor) {
            // An explicit choice, valid even if the old monitor is unplugged.
            window.awaiting = false;
            self.remember(&app, place, main);
        } else if self.quiet_until.is_none() {
            self.remember_if_connected(&app, place, main, monitors);
        }
    }

    /// `place` is `None` when the window is already gone.
    pub fn closed(&mut self, id: WindowId, place: Option<&Place>, monitors: &[Monitor]) {
        let Some(window) = self.windows.remove(&id) else {
            return;
        };
        let Some(place) = place else { return };
        if window.settling.is_none() && self.quiet_until.is_none() && window.place != *place {
            self.remember_if_connected(&window.app, place, window.main, monitors);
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

    /// Accepts the current position without remembering it. Returns the place
    /// a window was waiting for, if its monitor has just been connected.
    pub fn rebased(
        &mut self,
        id: WindowId,
        place: &Place,
        monitors: &[Monitor],
        now: Instant,
    ) -> Option<Place> {
        let window = self.windows.get_mut(&id)?;
        window.place = place.clone();
        if !window.awaiting {
            return None;
        }
        let (app, main) = (window.app.clone(), window.main);
        let target = self.target(&app, main, monitors)?;
        self.windows.get_mut(&id)?.awaiting = false;
        self.settle(id, target, place, now)
    }

    /// The remembered place, adapted to the monitor as it is now.
    fn target(&self, app: &str, main: bool, monitors: &[Monitor]) -> Option<Place> {
        let saved = self.memory.get(app)?;
        let monitor = find_monitor(&saved.monitor, monitors)?;
        let frame = saved.frame.filter(|_| main && self.restores_frame);
        Some(Place {
            monitor: monitor.id.clone(),
            frame: frame.map(|f| Frame::of(&f.rect_on(&monitor.work), &monitor.work, f.maximized)),
        })
    }

    fn settle(
        &mut self,
        id: WindowId,
        target: Place,
        current: &Place,
        now: Instant,
    ) -> Option<Place> {
        let maximized = |p: &Place| p.frame.is_some_and(|f| f.maximized);
        let needs_move = strayed(current, &target)
            || (target.frame.is_some() && maximized(&target) != maximized(current));
        self.windows.get_mut(&id)?.settling = Some(Settling {
            target: target.clone(),
            until: now + SETTLE,
            moves: u32::from(needs_move),
        });
        needs_move.then_some(target)
    }

    fn track(&mut self, id: WindowId, app: &str, place: &Place, main: bool) {
        self.windows.insert(
            id,
            Tracked {
                app: app.to_owned(),
                place: place.clone(),
                main,
                settling: None,
                awaiting: false,
            },
        );
    }

    fn remember_if_connected(
        &mut self,
        app: &str,
        place: &Place,
        main: bool,
        monitors: &[Monitor],
    ) {
        let saved_is_missing = self
            .memory
            .get(app)
            .is_some_and(|saved| find_monitor(&saved.monitor, monitors).is_none());
        if !saved_is_missing {
            self.remember(app, place, main);
        }
    }

    fn remember(&mut self, app: &str, place: &Place, main: bool) {
        if self.ignores(app) {
            return;
        }
        let place = Place {
            monitor: place.monitor.clone(),
            // The size of a splash screen says nothing about the main window.
            frame: place.frame.filter(|_| main),
        };
        // A full disk must not stop the program: the choice still holds until exit.
        let _ = self.memory.set(app, &place);
    }
}

/// Whether a window being placed has ended up somewhere else.
///
/// A change of maximized state is not counted: right after opening it is most
/// likely the user pressing the button, and undoing it would be infuriating.
fn strayed(current: &Place, target: &Place) -> bool {
    if current.monitor != target.monitor {
        return true;
    }
    match (current.frame, target.frame) {
        (Some(now), Some(wanted)) => !now.maximized && !wanted.maximized && !now.is_near(&wanted),
        _ => false,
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
        memory.set(APP, &only(monitor)).unwrap();
        Tracker::new(memory, Exclusions::in_memory())
    }

    fn only(monitor: &str) -> Place {
        Place {
            monitor: monitor.into(),
            frame: None,
        }
    }

    fn framed(monitor: &str, left: i32, width: i32, maximized: bool) -> Place {
        Place {
            monitor: monitor.into(),
            frame: Some(Frame {
                left,
                top: 50,
                width,
                height: 600,
                maximized,
            }),
        }
    }

    fn at(monitor: &str) -> Place {
        framed(monitor, 50, 800, false)
    }

    fn monitor(tracker: &Tracker) -> Option<&str> {
        tracker.remembered(APP).map(|p| p.monitor.as_str())
    }

    fn after(now: Instant, secs: u64) -> Instant {
        now + Duration::from_secs(secs)
    }

    #[test]
    fn reopens_where_it_was_left() {
        let (ms, now) = (monitors(&["1", "2"]), Instant::now());
        let mut t = Tracker::new(Memory::in_memory(), Exclusions::in_memory());
        assert_eq!(t.opened(1, APP, &at("1"), true, &ms, now), None);
        t.drag_started(1, &at("1"));
        t.drag_ended(1, &at("2"), &ms);
        t.closed(1, Some(&at("2")), &ms);
        assert_eq!(t.opened(2, APP, &at("1"), true, &ms, now), Some(only("2")));
    }

    #[test]
    fn keyboard_moves_are_remembered() {
        let (ms, now) = (monitors(&["1", "2"]), Instant::now());
        let mut t = Tracker::new(Memory::in_memory(), Exclusions::in_memory());
        t.opened(1, APP, &at("1"), true, &ms, now);
        t.checked(1, &at("2"), &ms, now);
        assert_eq!(monitor(&t), Some("2"));
    }

    #[test]
    fn insists_when_the_app_moves_itself_back_but_not_forever() {
        let (ms, now) = (monitors(&["1", "2"]), Instant::now());
        let mut t = remembering("2");
        t.opened(1, APP, &at("1"), true, &ms, now);
        let moves = (0..10)
            .filter(|_| t.checked(1, &at("1"), &ms, now).is_some())
            .count();
        assert_eq!(moves as u32, MAX_MOVES - 1);
        t.checked(1, &at("1"), &ms, after(now, 4));
        assert_eq!(monitor(&t), Some("2"));
    }

    #[test]
    fn dragging_wins_over_placing() {
        let (ms, now) = (monitors(&["1", "2"]), Instant::now());
        let mut t = remembering("2");
        t.opened(1, APP, &at("1"), true, &ms, now);
        t.drag_started(1, &at("2"));
        assert_eq!(t.checked(1, &at("1"), &ms, now), None);
        t.drag_ended(1, &at("1"), &ms);
        assert_eq!(monitor(&t), Some("1"));
    }

    #[test]
    fn small_startup_window_does_not_block_the_main_one() {
        let (ms, now) = (monitors(&["1", "2"]), Instant::now());
        let mut t = remembering("2");
        t.opened(1, APP, &at("1"), false, &ms, now);
        assert_eq!(t.opened(2, APP, &at("1"), true, &ms, now), Some(only("2")));
    }

    #[test]
    fn second_window_stays_where_it_opens() {
        let (ms, now) = (monitors(&["1", "2"]), Instant::now());
        let mut t = remembering("2");
        t.existing(1, APP, &at("2"), true);
        assert_eq!(t.opened(2, APP, &at("1"), true, &ms, now), None);
        assert_eq!(monitor(&t), Some("2"));
    }

    #[test]
    fn unplugging_a_monitor_keeps_the_memory() {
        let (both, one, now) = (monitors(&["1", "2"]), monitors(&["1"]), Instant::now());
        let mut t = remembering("2");
        t.existing(1, APP, &at("2"), true);
        t.displays_changed(now);
        t.checked(1, &at("1"), &one, now);
        assert!(t.quiet_ended(after(now, 11)));
        t.rebased(1, &at("1"), &one, after(now, 11));
        t.checked(1, &at("1"), &one, after(now, 12));
        t.closed(1, Some(&at("1")), &one);
        assert_eq!(monitor(&t), Some("2"));
        assert_eq!(
            t.opened(2, APP, &at("1"), true, &both, now),
            Some(only("2"))
        );
    }

    #[test]
    fn window_opened_before_its_monitor_is_ready_moves_later() {
        let (both, one, now) = (monitors(&["1", "2"]), monitors(&["1"]), Instant::now());
        let mut t = remembering("2");
        assert_eq!(t.opened(1, APP, &at("1"), true, &one, now), None);
        t.displays_changed(now);
        assert!(!t.quiet_ended(after(now, 1)));
        assert!(t.quiet_ended(after(now, 11)));
        assert_eq!(
            t.rebased(1, &at("1"), &both, after(now, 11)),
            Some(only("2"))
        );
    }

    #[test]
    fn excluded_app_is_left_alone_until_included_again() {
        let (ms, now) = (monitors(&["1", "2"]), Instant::now());
        let mut t = remembering("2");
        t.toggle_excluded(APP);
        assert_eq!(t.opened(1, APP, &at("1"), true, &ms, now), None);
        t.drag_started(1, &at("2"));
        t.drag_ended(1, &at("1"), &ms);
        t.closed(1, Some(&at("1")), &ms);
        assert_eq!(monitor(&t), Some("2"));
        assert_eq!(t.apps().get(APP), Some(&true));
        t.toggle_excluded(APP);
        assert_eq!(t.opened(2, APP, &at("1"), true, &ms, now), Some(only("2")));
    }

    #[test]
    fn paused_neither_moves_nor_learns() {
        let (ms, now) = (monitors(&["1", "2"]), Instant::now());
        let mut t = remembering("2");
        t.set_paused(true);
        assert_eq!(t.opened(1, APP, &at("1"), true, &ms, now), None);
        t.drag_started(1, &at("2"));
        t.drag_ended(1, &at("1"), &ms);
        assert_eq!(monitor(&t), Some("2"));
    }

    #[test]
    fn size_and_position_return_only_when_enabled() {
        let (ms, now) = (monitors(&["1", "2"]), Instant::now());
        let left = framed("2", 300, 1000, false);
        for enabled in [false, true] {
            let mut t = Tracker::new(Memory::in_memory(), Exclusions::in_memory());
            t.set_restores_frame(enabled);
            t.opened(1, APP, &at("1"), true, &ms, now);
            t.checked(1, &left, &ms, now);
            t.closed(1, Some(&left), &ms);
            let expected = if enabled { left.clone() } else { only("2") };
            assert_eq!(t.opened(2, APP, &at("1"), true, &ms, now), Some(expected));
        }
    }

    #[test]
    fn maximizing_right_after_opening_is_respected() {
        let (ms, now) = (monitors(&["1", "2"]), Instant::now());
        let mut t = remembering("2");
        t.set_restores_frame(true);
        t.existing(1, APP, &at("2"), true);
        t.checked(1, &framed("2", 300, 1000, false), &ms, now);
        t.closed(1, None, &ms);
        assert!(t.opened(2, APP, &at("2"), true, &ms, now).is_some());
        let maximized = framed("2", 50, 800, true);
        assert_eq!(t.checked(2, &maximized, &ms, now), None);
    }

    #[test]
    fn maximized_window_returns_maximized() {
        let (ms, now) = (monitors(&["1", "2"]), Instant::now());
        let mut t = remembering("2");
        t.set_restores_frame(true);
        let maximized = framed("2", 50, 800, true);
        t.existing(1, APP, &at("2"), true);
        t.closed(1, Some(&maximized), &ms);
        assert_eq!(t.opened(2, APP, &at("2"), true, &ms, now), Some(maximized));
    }

    #[test]
    fn splash_screen_neither_teaches_nor_receives_a_size() {
        let (ms, now) = (monitors(&["1", "2"]), Instant::now());
        let mut t = remembering("2");
        t.set_restores_frame(true);
        t.existing(1, APP, &at("2"), true);
        t.checked(1, &framed("2", 300, 1000, false), &ms, now);
        t.closed(1, None, &ms);
        let splash = framed("1", 0, 300, false);
        assert_eq!(t.opened(2, APP, &splash, false, &ms, now), Some(only("2")));
        t.drag_started(2, &splash);
        t.drag_ended(2, &framed("2", 0, 300, false), &ms);
        let saved = t.remembered(APP).and_then(|p| p.frame).unwrap();
        assert_eq!(saved.width, 1000);
    }
}
