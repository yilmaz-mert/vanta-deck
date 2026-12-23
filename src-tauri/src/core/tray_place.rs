//! Where the tray widget opens: in the corner of the taskbar edge that holds
//! the tray icon. Pure, all in physical pixels.
//!
//! # Interface
//! - [`panel_position`] — the widget's top-left corner. The icon's own
//!   rectangle tells the edge: it lies in the strip the taskbar takes from the
//!   monitor. An auto-hidden taskbar takes nothing (work area = monitor); then
//!   it is the edge the icon is close to, and the widget leaves room for the
//!   bar. An icon that is at no edge sits in the overflow popup: the click
//!   decides between top and bottom, as it does when there is no rectangle.
//! - [`PxRect`], [`to_physical`].

/// The height of the Windows 11 taskbar, in DIP. Windows does not say how
/// thick an auto-hidden one is.
pub const TASKBAR: f64 = 48.0;

pub fn to_physical(logical: f64, scale: f64) -> i32 {
    (logical * scale).round() as i32
}

/// A rectangle in physical pixels (virtual-desktop coordinates; may be negative).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PxRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl PxRect {
    fn right(self) -> i32 {
        self.x + self.width
    }

    fn bottom(self) -> i32 {
        self.y + self.height
    }

    pub fn contains(self, x: f64, y: f64) -> bool {
        let within = |at: f64, from: i32, to: i32| at >= f64::from(from) && at < f64::from(to);
        within(x, self.x, self.right()) && within(y, self.y, self.bottom())
    }

    fn centre(self) -> (i32, i32) {
        (self.x + self.width / 2, self.y + self.height / 2)
    }
}

/// The monitor the widget opens on.
#[derive(Debug, Clone, Copy)]
pub struct Screen {
    pub bounds: PxRect,
    /// Without the taskbar.
    pub work: PxRect,
    /// [`TASKBAR`] on this monitor.
    pub taskbar: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Edge {
    Bottom,
    Top,
    Left,
    Right,
}

/// The far one of two corners a taskbar has: the right one of a horizontal
/// bar, the lower one of a vertical bar, `margin` away from both sides.
/// `click_y`: where the icon was clicked, for when its rectangle says nothing.
pub fn panel_position(screen: Screen, size: (i32, i32), margin: i32, icon: Option<PxRect>, click_y: Option<i32>) -> (i32, i32) {
    let found = icon.and_then(|icon| edge_of(screen, icon).map(|edge| (icon, edge)));
    let Some((icon, edge)) = found else { return flyout_position(screen.work, size, margin, click_y) };
    let area = clear_of_the_bar(screen, icon, edge);
    let x = if edge == Edge::Left { area.x + margin } else { area.right() - size.0 - margin };
    let y = if edge == Edge::Top { area.y + margin } else { area.bottom() - size.1 - margin };
    clamped(area, size, (x, y))
}

/// The edge whose taskbar holds `icon`; `None`: it is on another monitor, or
/// in the overflow popup.
fn edge_of(screen: Screen, icon: PxRect) -> Option<Edge> {
    let Screen { bounds, work, taskbar } = screen;
    let (cx, cy) = icon.centre();
    // A bar that is hidden right now lies just outside the monitor, its icons with it.
    let near = |at: i32, from: i32, to: i32| (from - taskbar..to + taskbar).contains(&at);
    if !near(cx, bounds.x, bounds.right()) || !near(cy, bounds.y, bounds.bottom()) {
        return None;
    }
    let beyond = [
        (Edge::Bottom, cy - work.bottom() + 1),
        (Edge::Top, work.y - cy),
        (Edge::Left, work.x - cx),
        (Edge::Right, cx - work.right() + 1),
    ];
    if let Some((edge, _)) = beyond.into_iter().filter(|(_, by)| *by > 0).max_by_key(|(_, by)| *by) {
        return Some(edge);
    }
    if work != bounds {
        // The taskbar is there to be seen, and the icon is not in it.
        return None;
    }
    gaps(bounds, icon).into_iter().min_by_key(|(_, gap)| *gap).filter(|(_, gap)| *gap <= taskbar / 2).map(|(edge, _)| edge)
}

/// How far `icon` is from each edge.
fn gaps(bounds: PxRect, icon: PxRect) -> [(Edge, i32); 4] {
    [
        (Edge::Bottom, bounds.bottom() - icon.bottom()),
        (Edge::Top, icon.y - bounds.y),
        (Edge::Left, icon.x - bounds.x),
        (Edge::Right, bounds.right() - icon.right()),
    ]
}

/// The work area, less the room an auto-hidden taskbar at `edge` takes when it
/// is out. The bar is as thick as its icon with the same gap on both sides,
/// and no thinner than Windows' own.
fn clear_of_the_bar(screen: Screen, icon: PxRect, edge: Edge) -> PxRect {
    let Screen { bounds, work, taskbar } = screen;
    let taken = match edge {
        Edge::Bottom => bounds.bottom() - work.bottom(),
        Edge::Top => work.y - bounds.y,
        Edge::Left => work.x - bounds.x,
        Edge::Right => bounds.right() - work.right(),
    };
    if taken > 0 {
        return work;
    }
    let gap = gaps(bounds, icon).into_iter().find(|(at, _)| *at == edge).map_or(0, |(_, gap)| gap);
    let across = if matches!(edge, Edge::Bottom | Edge::Top) { icon.height } else { icon.width };
    let bar = taskbar.max(2 * gap + across);
    match edge {
        Edge::Bottom => PxRect { height: work.height - bar, ..work },
        Edge::Top => PxRect { y: work.y + bar, height: work.height - bar, ..work },
        Edge::Left => PxRect { x: work.x + bar, width: work.width - bar, ..work },
        Edge::Right => PxRect { width: work.width - bar, ..work },
    }
}

/// Top-left corner for a `size` flyout inside `work_area`, `margin` away from
/// the right edge and from the taskbar edge.
///
/// The taskbar edge is inferred from `anchor_y` (the tray click): a click in the
/// upper half of the work area means a top taskbar, otherwise bottom. The result
/// stays inside the work area ([`clamped`]).
fn flyout_position(work_area: PxRect, size: (i32, i32), margin: i32, anchor_y: Option<i32>) -> (i32, i32) {
    let (right, bottom) = (work_area.right(), work_area.bottom());
    let top_taskbar = anchor_y.is_some_and(|y| y < work_area.y + work_area.height / 2);

    let x = right - size.0 - margin;
    let y = if top_taskbar { work_area.y + margin } else { bottom - size.1 - margin };
    clamped(work_area, size, (x, y))
}

/// `at`, moved so that `size` stays inside `area`; if it cannot fit, it is
/// pinned to the area's top-left corner.
fn clamped(area: PxRect, size: (i32, i32), (x, y): (i32, i32)) -> (i32, i32) {
    // `max` keeps min <= max so `clamp` cannot panic.
    (x.clamp(area.x, (area.right() - size.0).max(area.x)), y.clamp(area.y, (area.bottom() - size.1).max(area.y)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FHD: PxRect = PxRect { x: 0, y: 0, width: 1920, height: 1032 };

    #[test]
    fn bottom_right_above_taskbar_at_100_percent() {
        assert_eq!(flyout_position(FHD, (360, 440), 12, Some(1060)), (1548, 580));
    }

    #[test]
    fn scales_size_and_margin_at_150_percent() {
        let area = PxRect { x: 0, y: 0, width: 2560, height: 1392 };
        let size = (to_physical(360.0, 1.5), to_physical(440.0, 1.5));
        assert_eq!(size, (540, 660));
        assert_eq!(flyout_position(area, size, to_physical(12.0, 1.5), None), (2002, 714));
    }

    #[test]
    fn top_taskbar_places_flyout_under_it() {
        let area = PxRect { x: 0, y: 48, width: 1920, height: 1032 };
        assert_eq!(flyout_position(area, (360, 440), 12, Some(20)), (1548, 60));
    }

    #[test]
    fn secondary_monitor_left_of_primary() {
        let area = PxRect { x: -1920, y: 0, width: 1920, height: 1040 };
        assert_eq!(flyout_position(area, (360, 440), 12, Some(1060)), (-372, 588));
    }

    #[test]
    fn clamps_to_work_area_when_flyout_does_not_fit() {
        let tiny = PxRect { x: 100, y: 50, width: 300, height: 400 };
        assert_eq!(flyout_position(tiny, (360, 440), 12, None), (100, 50));
    }

    #[test]
    fn never_leaves_work_area_with_huge_margin() {
        let (x, y) = flyout_position(FHD, (360, 440), 5000, None);
        assert!((0..=1920 - 360).contains(&x));
        assert!((0..=1032 - 440).contains(&y));
    }

    const SIZE: (i32, i32) = (360, 440);
    const MONITOR: PxRect = PxRect { x: 0, y: 0, width: 1920, height: 1080 };

    fn screen(work: PxRect) -> Screen {
        Screen { bounds: MONITOR, work, taskbar: 48 }
    }

    fn icon(x: i32, y: i32) -> Option<PxRect> {
        Some(PxRect { x, y, width: 32, height: 32 })
    }

    #[test]
    fn the_widget_opens_at_the_edge_that_holds_the_icon() {
        let at = |work, icon| panel_position(screen(work), SIZE, 12, icon, None);
        assert_eq!(at(FHD, icon(1700, 1040)), (1548, 580), "bottom: where a click puts it");
        assert_eq!(at(PxRect { x: 0, y: 48, width: 1920, height: 1032 }, icon(1700, 8)), (1548, 60), "top, also from the menu: no click");
        assert_eq!(at(PxRect { x: 48, y: 0, width: 1872, height: 1080 }, icon(8, 980)), (60, 628), "left");
        assert_eq!(at(PxRect { x: 0, y: 0, width: 1872, height: 1080 }, icon(1880, 980)), (1500, 628), "right");
    }

    #[test]
    fn an_auto_hidden_taskbar_keeps_its_room() {
        let at = |icon| panel_position(screen(MONITOR), SIZE, 12, icon, None);
        assert_eq!(at(icon(1700, 1040)), (1548, 1080 - 48 - 440 - 12), "bottom");
        assert_eq!(at(icon(1700, 8)), (1548, 60), "top");
        assert_eq!(at(icon(8, 980)), (60, 628), "left");
        assert_eq!(at(icon(1880, 980)), (1500, 628), "right");
        assert_eq!(at(icon(1700, 1088)), (1548, 580), "gone back below the screen");
        let tall = Some(PxRect { x: 1700, y: 1012, width: 40, height: 60 });
        assert_eq!(at(tall), (1548, 1080 - 76 - 440 - 12), "a thicker bar than usual");
    }

    #[test]
    fn an_icon_at_no_edge_leaves_it_to_the_click() {
        let popup = icon(1600, 960);
        for (work, click) in [(FHD, Some(976)), (FHD, None), (MONITOR, Some(976))] {
            assert_eq!(panel_position(screen(work), SIZE, 12, popup, click), flyout_position(work, SIZE, 12, click), "the overflow popup");
        }
        assert_eq!(panel_position(screen(FHD), SIZE, 12, icon(2500, 1040), None), (1548, 580), "the icon is on another monitor");
        assert_eq!(panel_position(screen(FHD), SIZE, 12, None, None), (1548, 580), "Windows does not say where it is");
    }

    #[test]
    fn edges_are_found_on_a_monitor_with_negative_coordinates_and_a_scale() {
        let bounds = PxRect { x: -2560, y: -200, width: 2560, height: 1440 };
        let left = Screen { bounds, work: PxRect { x: -2488, width: 2488, ..bounds }, taskbar: to_physical(TASKBAR, 1.5) };
        let at = panel_position(left, (540, 660), 18, Some(PxRect { x: -2548, y: 1100, width: 48, height: 48 }), None);
        assert_eq!(at, (-2470, 1240 - 660 - 18));
    }

    #[test]
    fn the_mouse_is_on_the_icon_only_inside_its_rectangle() {
        let icon = PxRect { x: -40, y: 1040, width: 32, height: 32 };
        assert!(icon.contains(-40.0, 1040.0) && icon.contains(-9.0, 1071.0));
        assert!(!icon.contains(-8.0, 1050.0) && !icon.contains(-20.0, 1072.0) && !icon.contains(-41.0, 1050.0));
    }

    #[test]
    fn a_widget_that_does_not_fit_beside_the_bar_stays_in_the_corner_of_what_is_left() {
        let tiny = PxRect { x: 0, y: 0, width: 300, height: 400 };
        let hidden = Screen { bounds: tiny, work: tiny, taskbar: 48 };
        assert_eq!(panel_position(hidden, SIZE, 12, icon(200, 8), None), (0, 48));
    }
}
