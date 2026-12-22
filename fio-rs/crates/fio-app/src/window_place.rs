//! Where a tool's window opens: beside the 3D view, so that what is worked
//! on stays in sight (Rust-only: Python opens them over the middle of the
//! editor, or over the 3D view's edge). A window too big to clear the view
//! covers as little of it as it can.

use egui::{pos2, Pos2, Rect, Vec2};

/// Room left round a window.
const GAP: f32 = 8.0;
/// What a window's frame and title bar add to its contents.
pub const FRAME: Vec2 = Vec2::new(26.0, 62.0);

/// The corner for a window of `size` (frame and all) in `screen`, clear of
/// `view`: to the right of it, else below it, else left of it, else above.
pub fn beside(view: Rect, screen: Rect, size: Vec2) -> Pos2 {
    let area = screen.shrink(GAP);
    let last = (area.max - size).max(area.min);
    let at = |x: f32, y: f32| pos2(x.clamp(area.min.x, last.x), y.clamp(area.min.y, last.y));
    let covered = |p: &Pos2| {
        let r = Rect::from_min_size(*p, size).intersect(view);
        r.width().max(0.0) * r.height().max(0.0)
    };
    [
        at(view.max.x + GAP, view.min.y + GAP),
        at(view.min.x, view.max.y + GAP),
        at(view.min.x - GAP - size.x, view.min.y + GAP),
        at(view.min.x, view.min.y - GAP - size.y),
    ]
    .into_iter()
    .reduce(|best, p| if covered(&p) < covered(&best) { p } else { best })
    .unwrap_or(area.min)
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::vec2;

    #[test]
    fn a_window_opens_clear_of_the_3d_view() {
        let screen = Rect::from_min_max(pos2(0.0, 0.0), pos2(1280.0, 800.0));
        let clear = |view: Rect, size: Vec2| {
            let w = Rect::from_min_size(beside(view, screen, size), size);
            assert!(screen.contains_rect(w), "{w:?}");
            !w.intersects(view)
        };
        let (left, right) = (
            Rect::from_min_max(pos2(157.0, 42.0), pos2(693.0, 515.0)),
            Rect::from_min_max(pos2(700.0, 42.0), pos2(1230.0, 515.0)),
        );
        for size in [vec2(280.0, 300.0), vec2(430.0, 520.0), vec2(1000.0, 260.0)] {
            assert!(clear(left, size), "{size:?}");
        }
        assert!(clear(right, vec2(430.0, 520.0)));
        // Too big to clear it: on screen, over as little as can be.
        let size = vec2(940.0, 600.0);
        assert!(!clear(left, size));
        assert_eq!(beside(left, screen, size).x, 1280.0 - GAP - 940.0);
    }
}
