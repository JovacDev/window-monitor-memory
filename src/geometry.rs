#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    pub fn width(&self) -> i32 {
        self.right - self.left
    }

    pub fn height(&self) -> i32 {
        self.bottom - self.top
    }

    fn overlap(&self, other: &Rect) -> i64 {
        let w = self.right.min(other.right) - self.left.max(other.left);
        let h = self.bottom.min(other.bottom) - self.top.max(other.top);
        i64::from(w.max(0)) * i64::from(h.max(0))
    }

    fn distance_sq(&self, other: &Rect) -> i64 {
        let dx = (other.left - self.right)
            .max(self.left - other.right)
            .max(0);
        let dy = (other.top - self.bottom)
            .max(self.top - other.bottom)
            .max(0);
        i64::from(dx).pow(2) + i64::from(dy).pow(2)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Monitor {
    pub id: String,
    pub bounds: Rect,
    /// Bounds without the taskbar.
    pub work: Rect,
}

/// Invisible borders make snapped windows stick out of the screen by this much at most.
const OVERHANG: i32 = 16;
/// Differences below this come from rounding, not from someone resizing the window.
const TOLERANCE: i32 = 2;

/// Position inside a monitor's work area, so it stays valid if monitors are rearranged.
/// For a maximized window, it is the position it returns to when restored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame {
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
    pub maximized: bool,
}

impl Frame {
    pub fn of(window: &Rect, work: &Rect, maximized: bool) -> Self {
        Self {
            left: window.left - work.left,
            top: window.top - work.top,
            width: window.width(),
            height: window.height(),
            maximized,
        }
    }

    pub fn rect_on(&self, work: &Rect) -> Rect {
        let left = work.left + self.left;
        let top = work.top + self.top;
        let rect = Rect::new(left, top, left + self.width, top + self.height);
        let allowed = Rect::new(
            work.left - OVERHANG,
            work.top - OVERHANG,
            work.right + OVERHANG,
            work.bottom + OVERHANG,
        );
        if fit(&rect, &allowed) == rect {
            rect
        } else {
            fit(&rect, work)
        }
    }

    pub fn is_near(&self, other: &Frame) -> bool {
        let near = |a: i32, b: i32| (a - b).abs() <= TOLERANCE;
        near(self.left, other.left)
            && near(self.top, other.top)
            && near(self.width, other.width)
            && near(self.height, other.height)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub monitor: String,
    /// Missing in entries saved by versions that only knew the monitor.
    pub frame: Option<Frame>,
}

/// The monitor holding most of the window, or the nearest one if it is off-screen.
pub fn monitor_of<'a>(window: &Rect, monitors: &'a [Monitor]) -> Option<&'a Monitor> {
    monitors
        .iter()
        .max_by_key(|m| (window.overlap(&m.bounds), -window.distance_sq(&m.bounds)))
}

/// Finds a remembered monitor among the connected ones.
///
/// The id includes the port, so plugging the same monitor elsewhere changes it.
/// The model is accepted instead only when it identifies a single monitor:
/// with two identical ones, guessing could send windows to the wrong screen.
pub fn find_monitor<'a>(id: &str, monitors: &'a [Monitor]) -> Option<&'a Monitor> {
    if let Some(exact) = monitors.iter().find(|m| m.id == id) {
        return Some(exact);
    }
    let model = model_of(id)?;
    let mut same_model = monitors.iter().filter(|m| model_of(&m.id) == Some(model));
    match (same_model.next(), same_model.next()) {
        (Some(only), None) => Some(only),
        _ => None,
    }
}

/// Extracts `DEL40F4` from `\\?\DISPLAY#DEL40F4#5&1a2b&0&UID4353#{...}`.
fn model_of(id: &str) -> Option<&str> {
    let mut parts = id.split('#');
    parts.next().filter(|p| p.ends_with("DISPLAY"))?;
    parts.next().filter(|p| !p.is_empty())
}

/// Same size and same offset inside the new monitor, shrunk or shifted only to fit.
pub fn relocate(window: &Rect, from: &Rect, to: &Rect) -> Rect {
    let moved = Rect {
        left: to.left + (window.left - from.left),
        top: to.top + (window.top - from.top),
        right: to.left + (window.right - from.left),
        bottom: to.top + (window.bottom - from.top),
    };
    fit(&moved, to)
}

pub fn fit(window: &Rect, area: &Rect) -> Rect {
    let width = window.width().min(area.width());
    let height = window.height().min(area.height());
    let left = window.left.clamp(area.left, area.right - width);
    let top = window.top.clamp(area.top, area.bottom - height);
    Rect::new(left, top, left + width, top + height)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn monitor(id: &str, left: i32, right: i32) -> Monitor {
        Monitor {
            id: id.into(),
            bounds: Rect::new(left, 0, right, 1080),
            work: Rect::new(left, 0, right, 1040),
        }
    }

    #[test]
    fn picks_the_monitor_with_most_of_the_window() {
        let ms = [monitor("a", 0, 1920), monitor("b", 1920, 3840)];
        let window = Rect::new(1800, 100, 2600, 700);
        assert_eq!(monitor_of(&window, &ms).unwrap().id, "b");
    }

    #[test]
    fn off_screen_window_belongs_to_the_nearest_monitor() {
        let ms = [monitor("a", 0, 1920), monitor("b", 1920, 3840)];
        let window = Rect::new(5000, 100, 5600, 700);
        assert_eq!(monitor_of(&window, &ms).unwrap().id, "b");
    }

    #[test]
    fn relocation_keeps_size_and_offset() {
        let moved = relocate(
            &Rect::new(100, 50, 900, 650),
            &Rect::new(0, 0, 1920, 1040),
            &Rect::new(-1920, 0, 0, 1040),
        );
        assert_eq!(moved, Rect::new(-1820, 50, -1020, 650));
    }

    #[test]
    fn relocation_fits_a_smaller_monitor() {
        let to = Rect::new(1920, 0, 3200, 720);
        let moved = relocate(
            &Rect::new(1000, 300, 2600, 1300),
            &Rect::new(0, 0, 2560, 1400),
            &to,
        );
        assert_eq!(moved, to);
    }

    #[test]
    fn frame_returns_to_the_same_spot_and_fits_smaller_monitors() {
        let work = Rect::new(1920, 0, 3840, 1040);
        let snapped = Rect::new(1913, 0, 2887, 1047);
        let frame = Frame::of(&snapped, &work, false);
        assert_eq!(frame.rect_on(&work), snapped);
        let small = Rect::new(0, 0, 800, 600);
        assert_eq!(frame.rect_on(&small), small);
    }

    #[test]
    fn same_model_on_another_port_is_found_only_if_unique() {
        let saved = r"\\?\DISPLAY#DEL40F4#5&1&0&UID1#{g}";
        let moved = monitor(r"\\?\DISPLAY#DEL40F4#5&1&0&UID2#{g}", 0, 1920);
        let twin = monitor(r"\\?\DISPLAY#DEL40F4#5&1&0&UID3#{g}", 1920, 3840);
        assert!(find_monitor(saved, std::slice::from_ref(&moved)).is_some());
        assert!(find_monitor(saved, &[moved, twin]).is_none());
    }
}
