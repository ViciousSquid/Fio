//! The clip tool (X): two points in a 2D view set a cut through the selected
//! brushes; Enter keeps the half the cursor is on, Shift+Enter both
//! (`View2D.apply_clip`, `MainWindow.apply_clip_to_selection`).

use fio_geometry::brush::clip_brush;
use fio_json::Value;
use fio_math::{det, DVec3};
use fio_world::ObjectRef;

use crate::handles::ClipTool;
use crate::{Editor, ViewKind};

/// The cut: a unit normal and its offset.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cut {
    pub normal: DVec3,
    pub offset: f64,
    pub keep_positive: bool,
}

/// What a cut keeps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keep {
    /// The half on the cut's `+n` side (`true`), or the other.
    Side(bool),
    Both,
}

impl ClipTool {
    pub fn keeps(&self) -> Keep {
        if self.both {
            Keep::Both
        } else {
            Keep::Side(self.keep_positive)
        }
    }

    /// Which half the cursor asks to keep (`_update_clip_keep_side`).
    fn settle_side(&mut self) {
        if self.fixed {
            return;
        }
        if let (Some(a), Some(b), Some(h)) = (self.a, self.b, self.hover) {
            let (nx, ny) = (b[1] - a[1], -(b[0] - a[0]));
            self.keep_positive = nx * (h[0] - a[0]) + ny * (h[1] - a[1]) > 0.0;
        }
    }

    /// `_clip_plane()`: none until two points stand apart.
    pub fn cut(&self) -> Option<Cut> {
        let (a, b, view) = (self.a?, self.b?, self.view?);
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        if dx.abs() < 1e-6 && dy.abs() < 1e-6 {
            return None;
        }
        let len = det::hypot(dy, -dx);
        let (nx, ny) = (dy / len, -dx / len);
        let mut normal = DVec3::ZERO;
        let (a1, a2) = view.axes();
        (normal[a1], normal[a2]) = (nx, ny);
        Some(Cut {
            normal,
            offset: nx * a[0] + ny * a[1],
            keep_positive: self.keep_positive,
        })
    }
}

impl Editor {
    /// The clip tool on or off (`set_clip_mode`); rotate and the component
    /// modes go off with it on.
    pub fn set_clip_mode(&mut self, on: bool) -> String {
        self.cancel_held();
        if on {
            self.cancel_rotate();
            self.rotate_mode = false;
            self.manip.clip = Some(ClipTool::default());
            "Clip tool ON — click two points, Enter to cut, Shift+Enter to split in two  (X to exit)".into()
        } else {
            self.manip.clip = None;
            "Clip tool OFF".into()
        }
    }

    pub(crate) fn clip_press(&mut self, view: ViewKind, p: [f64; 2]) {
        let q = self.grid.snap2(p);
        let Some(t) = self.manip.clip.as_mut() else {
            return;
        };
        // A third click, or one in another view, starts afresh.
        if t.b.is_some() || t.view != Some(view) {
            (t.a, t.b) = (None, None);
            (t.fixed, t.both) = (false, false);
        }
        t.view = Some(view);
        if t.a.is_none() {
            t.a = Some(q);
        } else {
            t.b = Some(q);
        }
        (t.hover, t.raw) = (Some(q), Some(p));
        t.settle_side();
    }

    pub(crate) fn clip_hover(&mut self, view: ViewKind, p: [f64; 2]) {
        let q = self.grid.snap2(p);
        if let Some(t) = self
            .manip
            .clip
            .as_mut()
            .filter(|t| t.a.is_none() || t.view == Some(view))
        {
            (t.hover, t.raw, t.view) = (Some(q), Some(p), Some(view));
            t.settle_side();
        }
    }

    /// The strip's Keep: held to until the points are placed anew.
    pub(crate) fn keep_clip(&mut self, keep: Keep) {
        if let Some(t) = self.manip.clip.as_mut() {
            t.fixed = true;
            t.both = keep == Keep::Both;
            if let Keep::Side(positive) = keep {
                t.keep_positive = positive;
            }
        }
    }

    /// The grid changed: the preview snaps to it at once
    /// (`grid_size_changed`).
    pub(crate) fn clip_grid_changed(&mut self) {
        let grid = self.grid;
        if let Some(t) = self.manip.clip.as_mut() {
            if let Some(p) = t.raw {
                t.hover = Some(grid.snap2(p));
                t.settle_side();
            }
        }
    }

    /// Enter (`split`: Shift+Enter): cut, and take the points away.
    pub fn apply_clip(&mut self, split: bool) -> Result<String, String> {
        let Some(cut) = self.manip.clip.as_ref().and_then(ClipTool::cut) else {
            return Err("Clip: place two points first".into());
        };
        let split = split || self.manip.clip.as_ref().is_some_and(|t| t.both);
        let n = self.clip_selection(cut, split);
        self.manip.clip = Some(ClipTool::default());
        match n {
            0 => Err("Clip: select a brush to slice".into()),
            n if split => Ok(format!("Split {n} brush(es) — both halves kept")),
            n => Ok(format!("Clipped {n} brush(es)")),
        }
    }

    /// `apply_clip_to_selection`: every selected, unlocked brush cut as one
    /// step; `split` keeps the other half as a brush of its own next to it,
    /// both selected. How many it cut.
    pub fn clip_selection(&mut self, cut: Cut, split: bool) -> usize {
        let brushes: Vec<_> = self
            .selection
            .iter()
            .filter_map(|o| match *o {
                ObjectRef::Brush(h) if !self.is_locked(*o) => Some(h),
                _ => None,
            })
            .collect();
        if brushes.is_empty() {
            return 0;
        }
        self.begin(if split { "Split" } else { "Clip" });
        let mut taken = if split {
            self.all_names()
        } else {
            Default::default()
        };
        let mut pieces = Vec::new();
        let mut count = 0;
        for h in brushes {
            let Some(before) = self.world.brushes.record(h).cloned() else {
                continue;
            };
            let mut rec = before.clone();
            if !clip_brush(
                &mut rec,
                cut.normal,
                cut.offset,
                cut.keep_positive,
                None,
                None,
            ) {
                continue;
            }
            count += 1;
            self.edit_brush(h, |r| *r = rec);
            pieces.push(ObjectRef::Brush(h));
            if !split {
                continue;
            }
            let mut other = before;
            other.remove("_geo_epoch");
            if clip_brush(
                &mut other,
                cut.normal,
                cut.offset,
                !cut.keep_positive,
                None,
                None,
            ) {
                other.insert("id", Value::Str(self.new_id()));
                if let Some(n) = other
                    .get("name")
                    .and_then(Value::as_str)
                    .filter(|n| !n.is_empty())
                {
                    let n = Self::copy_name(n, &mut taken);
                    other.insert("name", Value::Str(n));
                }
                let row = self.world.brushes.row(h).unwrap() + 1;
                pieces.push(ObjectRef::Brush(self.insert_brush(row, other)));
            }
        }
        if count > 0 && split {
            self.set_selection(pieces);
        }
        self.commit();
        count
    }
}
