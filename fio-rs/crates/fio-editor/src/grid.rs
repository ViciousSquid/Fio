//! The 2D views' axes and the editor grid (`editor/view_2d.py`).

use fio_json::Value;
use fio_math::det;

/// One of the three orthographic views (`View2D.view_type`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ViewKind {
    /// "Top (XZ)": screen x = world X, screen y = world Z (+Z is screen-down).
    Top,
    /// "Front (XY)": screen x = world X, screen y = world Y (up).
    Front,
    /// "Side (YZ)": screen x = world Z, screen y = world Y (up).
    Side,
}

impl ViewKind {
    pub const ALL: [ViewKind; 3] = [ViewKind::Top, ViewKind::Front, ViewKind::Side];

    /// `get_axes()` as world indices: (screen x, screen y).
    pub fn axes(self) -> (usize, usize) {
        match self {
            ViewKind::Top => (0, 2),
            ViewKind::Front => (0, 1),
            ViewKind::Side => (2, 1),
        }
    }

    /// The world axis the view does not show.
    pub fn depth_axis(self) -> usize {
        match self {
            ViewKind::Top => 1,
            ViewKind::Front => 2,
            ViewKind::Side => 0,
        }
    }

    /// World up is screen up (front and side); in the top view +Z is down.
    pub fn y_up(self) -> bool {
        !matches!(self, ViewKind::Top)
    }

    /// `clone_selected_object`'s `axis_map`: the axes a clone is offset
    /// along (`side` is listed as y, z there; the same two axes as
    /// [`ViewKind::axes`]).
    pub fn clone_axes(self) -> (usize, usize) {
        match self {
            ViewKind::Top => (0, 2),
            ViewKind::Side => (1, 2),
            ViewKind::Front => (0, 1),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            ViewKind::Top => "top",
            ViewKind::Front => "front",
            ViewKind::Side => "side",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ViewKind::Top => "Top (XZ)",
            ViewKind::Front => "Front (XY)",
            ViewKind::Side => "Side (YZ)",
        }
    }
}

/// The editor grid: `grid_size` (a power of two, 2..=128, default 16),
/// `snap_to_grid_enabled`, `grid_visible`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grid {
    pub size: i64,
    pub snap: bool,
    pub visible: bool,
}

impl Default for Grid {
    fn default() -> Self {
        Grid {
            size: 16,
            snap: true,
            visible: true,
        }
    }
}

impl Grid {
    pub const MIN: i64 = 2;
    pub const MAX: i64 = 128;

    /// `[`: `max(2, g // 2)`.
    pub fn halve(&mut self) {
        self.size = (self.size / 2).max(Self::MIN);
    }

    /// `]`: `min(128, g * 2)`.
    pub fn double(&mut self) {
        self.size = (self.size * 2).min(Self::MAX);
    }

    /// `set_grid_size`: snapped to a power of two (`2**round(log2 n)`) in range.
    pub fn set(&mut self, n: f64) {
        let p = det::log2(n.max(1.0)).round_ties_even() as i32;
        self.size = (1i64 << p.clamp(1, 7)).clamp(Self::MIN, Self::MAX);
    }

    pub fn value(&self) -> Value {
        Value::Int(self.size)
    }

    /// `snap_to_grid(point)`: `round(v / g) * g` per coordinate (a float,
    /// as the `QPointF` it is built into), or the point unchanged.
    pub fn snap2(&self, p: [f64; 2]) -> [f64; 2] {
        if !self.snap {
            return p;
        }
        let g = self.size as f64;
        [
            (p[0] / g).round_ties_even() * g,
            (p[1] / g).round_ties_even() * g,
        ]
    }

    /// The arrow-key nudge distance: the grid when visible, else 16.
    pub fn nudge_step(&self) -> i64 {
        if self.visible {
            self.size
        } else {
            16
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_steps_and_snap() {
        let mut g = Grid::default();
        g.halve();
        assert_eq!(g.size, 8);
        for _ in 0..10 {
            g.halve();
        }
        assert_eq!(g.size, 2);
        for _ in 0..10 {
            g.double();
        }
        assert_eq!(g.size, 128);
        g.set(20.0);
        assert_eq!(g.size, 16);
        g.set(24.0);
        assert_eq!(g.size, 32); // Python: 2**round(log2(24)) == 32
    }
}
