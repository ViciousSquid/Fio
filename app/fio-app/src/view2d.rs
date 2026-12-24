//! A 2D orthographic view's camera: world (view axes) <-> screen pixels.
//! Pure arithmetic, so the mapping the editor feeds into
//! `fio_editor::Editor::press_2d` is tested without a window.

use fio_editor::ViewKind;

pub const MIN_ZOOM: f64 = 0.02;
pub const MAX_ZOOM: f64 = 200.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View2D {
    pub kind: ViewKind,
    /// World point (view axes) at the centre of the viewport.
    pub center: [f64; 2],
    /// Screen pixels per world unit.
    pub zoom: f64,
}

impl View2D {
    pub fn new(kind: ViewKind) -> View2D {
        View2D { kind, center: [0.0, 0.0], zoom: 0.5 }
    }

    fn ysign(&self) -> f64 {
        if self.kind.y_up() {
            -1.0
        } else {
            1.0
        }
    }

    /// `screen_center` is the viewport's centre in screen pixels.
    pub fn to_screen(&self, screen_center: [f64; 2], w: [f64; 2]) -> [f64; 2] {
        [
            screen_center[0] + (w[0] - self.center[0]) * self.zoom,
            screen_center[1] + (w[1] - self.center[1]) * self.zoom * self.ysign(),
        ]
    }

    pub fn to_world(&self, screen_center: [f64; 2], s: [f64; 2]) -> [f64; 2] {
        [
            self.center[0] + (s[0] - screen_center[0]) / self.zoom,
            self.center[1] + (s[1] - screen_center[1]) / self.zoom * self.ysign(),
        ]
    }

    /// Zoom by `factor`, keeping the world point under `s` fixed.
    pub fn zoom_at(&mut self, screen_center: [f64; 2], s: [f64; 2], factor: f64) {
        let before = self.to_world(screen_center, s);
        self.zoom = (self.zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
        let after = self.to_world(screen_center, s);
        self.center[0] += before[0] - after[0];
        self.center[1] += before[1] - after[1];
    }

    /// Pan by a screen-pixel delta (the content follows the pointer).
    pub fn pan_pixels(&mut self, d: [f64; 2]) {
        self.center[0] -= d[0] / self.zoom;
        self.center[1] -= d[1] / self.zoom * self.ysign();
    }

    /// Frame world bounds `[lo, hi]` (view axes) in a viewport of `size` px.
    pub fn frame(&mut self, lo: [f64; 2], hi: [f64; 2], size: [f64; 2]) {
        self.center = [(lo[0] + hi[0]) * 0.5, (lo[1] + hi[1]) * 0.5];
        let ext = [(hi[0] - lo[0]).max(64.0), (hi[1] - lo[1]).max(64.0)];
        self.zoom = (size[0] / ext[0]).min(size[1] / ext[1]).clamp(MIN_ZOOM, MAX_ZOOM) * 0.9;
    }

    /// The drawn grid spacing: the editor grid, doubled until lines are at
    /// least `min_px` apart on screen.
    pub fn grid_step(&self, grid: i64, min_px: f64) -> f64 {
        let mut step = grid.max(1) as f64;
        while step * self.zoom < min_px {
            step *= 2.0;
        }
        step
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_y_axis() {
        let c = [400.0, 300.0];
        for kind in ViewKind::ALL {
            let mut v = View2D::new(kind);
            v.center = [10.0, -20.0];
            v.zoom = 1.5;
            let w = [123.0, 45.0];
            let s = v.to_screen(c, w);
            let back = v.to_world(c, s);
            assert!((back[0] - w[0]).abs() < 1e-9 && (back[1] - w[1]).abs() < 1e-9);
            // Larger world second axis is higher on screen exactly when y_up.
            let up = v.to_screen(c, [w[0], w[1] + 1.0]);
            assert_eq!(up[1] < s[1], kind.y_up());
        }
    }

    #[test]
    fn zoom_keeps_cursor_point() {
        let c = [400.0, 300.0];
        let mut v = View2D::new(ViewKind::Front);
        let s = [520.0, 180.0];
        let before = v.to_world(c, s);
        v.zoom_at(c, s, 1.25);
        let after = v.to_world(c, s);
        assert!((before[0] - after[0]).abs() < 1e-9 && (before[1] - after[1]).abs() < 1e-9);
        assert!(v.grid_step(16, 8.0) * v.zoom >= 8.0);
    }
}
