//! The free-rotate tool (`View2D.begin_rotate` / `update_rotate` /
//! `commit_rotate` / `cancel_rotate`, `MainWindow.apply_rotation_to_selection`
//! and `selection_centre`): Shift+R switches it on; a left drag in a 2D view
//! spins the selection -- and the brushes and entities grouped with it --
//! about the centre of the lot, snapped to the grid's angle step while grid
//! snap is on, as one undo step.
//!
//! One deliberate difference: Esc during a drag (`cancel_rotate`) puts every
//! object back exactly as it was (the open step is aborted), where Python
//! turns them back by the applied angle and keeps the rounding of the two
//! turns.

use crate::editor::Editor;
use crate::grid::ViewKind;
use crate::pynum::float;
use fio_json::Value;
use fio_math::det;
use fio_math::DVec3;
use fio_world::ObjectRef;

/// `ROTATE_STEP_FOR_GRID`: the angle step for each grid size.
pub const ROTATE_STEP_FOR_GRID: [(i64, f64); 7] = [
    (2, 1.0),
    (4, 5.0),
    (8, 10.0),
    (16, 15.0),
    (32, 30.0),
    (64, 45.0),
    (128, 90.0),
];

/// `rotate_step_for_grid(grid)`: the step of the nearest listed size (the
/// first of two as near).
pub fn rotate_step_for_grid(grid: i64) -> f64 {
    let grid = if grid == 0 { 16 } else { grid };
    if let Some(&(_, s)) = ROTATE_STEP_FOR_GRID.iter().find(|(g, _)| *g == grid) {
        return s;
    }
    let mut best = ROTATE_STEP_FOR_GRID[0];
    for &e in &ROTATE_STEP_FOR_GRID[1..] {
        if (e.0 - grid).abs() < (best.0 - grid).abs() {
            best = e;
        }
    }
    best.1
}

/// A rotate drag, or the pivot the last one left (`rotate_pivot`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RotateDrag {
    pub view: ViewKind,
    /// The pivot in the view's axes, and in 3D.
    pub pivot: [f64; 2],
    pub pivot3: [f64; 3],
    start_ang: f64,
    /// Degrees applied so far (`rotate_applied`).
    pub applied: f64,
    /// `rotate_dragging`.
    pub dragging: bool,
    /// Where the cursor was last (`_rotate_last_world`).
    last: [f64; 2],
}

/// `numpy.minimum` / `maximum`: NaN wins.
fn np_min(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if b < a {
        b
    } else {
        a
    }
}
fn np_max(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if b > a {
        b
    } else {
        a
    }
}

impl Editor {
    /// `selection_centre()`: the centre of the combined bounds of the
    /// selection and its group mates, or `None` with nothing selected.
    pub fn selection_centre(&self) -> Option<[f64; 3]> {
        let chosen = self.with_mates(&self.selection.clone());
        if chosen.is_empty() {
            return None;
        }
        let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        for o in chosen {
            let Some((a, b)) = self.object_bounds(o) else {
                continue;
            };
            for i in 0..3 {
                lo[i] = np_min(lo[i], a[i]);
                hi[i] = np_max(hi[i], b[i]);
            }
        }
        Some(std::array::from_fn(|i| (lo[i] + hi[i]) * 0.5))
    }

    /// `apply_rotation_to_selection(angle, axis, undoable=False, pivot)`:
    /// turn the selection and its unlocked group mates about `pivot` (each
    /// brush about its own centre when there is none and nothing is
    /// grouped). The number of objects turned. The caller holds the step.
    pub fn apply_rotation_to_selection(
        &mut self,
        angle_deg: f64,
        axis: DVec3,
        pivot: Option<[f64; 3]>,
    ) -> usize {
        let chosen = self.selection.clone();
        let mut pivot = pivot;
        if pivot.is_none() && self.with_mates(&chosen).len() != chosen.len() {
            pivot = self.selection_centre();
        }
        let selected = self.movable(&chosen);
        let brushes: Vec<_> = selected
            .iter()
            .filter_map(|o| {
                if let ObjectRef::Brush(h) = o {
                    Some(*h)
                } else {
                    None
                }
            })
            .collect();
        let things: Vec<_> = selected
            .iter()
            .filter_map(|o| {
                if let ObjectRef::Thing(h) = o {
                    Some(*h)
                } else {
                    None
                }
            })
            .collect();
        if brushes.is_empty() && (things.is_empty() || pivot.is_none()) {
            return 0;
        }
        let pv = pivot.map(|p| DVec3::new(p[0], p[1], p[2]));
        let mut count = 0;
        for h in brushes {
            let mut turned = false;
            self.edit_brush(h, |rec| {
                turned = fio_geometry::brush::rotate_brush(rec, angle_deg, axis, pv)
            });
            if turned {
                count += 1;
            }
        }
        if let Some(pv) = pv {
            for h in things {
                let Some(p) = self.pos_value(ObjectRef::Thing(h)) else {
                    continue;
                };
                let p = DVec3::new(
                    p.first().and_then(float).unwrap_or(0.0),
                    p.get(1).and_then(float).unwrap_or(0.0),
                    p.get(2).and_then(float).unwrap_or(0.0),
                );
                let q = fio_geometry::rotate_point(p, angle_deg, axis, pv);
                self.edit_thing(h, |rec| {
                    rec.insert(
                        "pos",
                        Value::Array(vec![
                            Value::Float(q.x),
                            Value::Float(q.y),
                            Value::Float(q.z),
                        ]),
                    );
                });
                count += 1;
            }
        }
        count
    }

    /// `_rotate_axis_vec()`: `e_axis1 x e_axis2` of the view.
    pub fn rotate_axis(view: ViewKind) -> DVec3 {
        let (a1, a2) = view.axes();
        let mut e1 = [0.0; 3];
        e1[a1] = 1.0;
        let mut e2 = [0.0; 3];
        e2[a2] = 1.0;
        DVec3::new(
            e1[1] * e2[2] - e1[2] * e2[1],
            e1[2] * e2[0] - e1[0] * e2[2],
            e1[0] * e2[1] - e1[1] * e2[0],
        )
    }

    /// `rotate_snap_deg`: the grid's angle step.
    pub fn rotate_snap_deg(&self) -> f64 {
        rotate_step_for_grid(self.grid.size)
    }

    /// `begin_rotate(world_pos)`: start a drag about the centre of the
    /// selection (with its mates). False with nothing selected ("Rotate:
    /// select something first").
    pub fn begin_rotate(&mut self, view: ViewKind, world: [f64; 2]) -> bool {
        let Some(centre) = self.selection_centre() else {
            return false;
        };
        self.begin_rotate_about(view, world, centre);
        true
    }

    /// Start a drag about `centre`.
    pub(crate) fn begin_rotate_about(&mut self, view: ViewKind, world: [f64; 2], centre: [f64; 3]) {
        let (a1, a2) = view.axes();
        let pivot = [centre[a1], centre[a2]];
        self.rotate = Some(RotateDrag {
            view,
            pivot,
            pivot3: centre,
            start_ang: det::atan2(world[1] - pivot[1], world[0] - pivot[0]),
            applied: 0.0,
            dragging: true,
            last: world,
        });
        self.begin("Rotate");
    }

    /// `update_rotate(world_pos)`: turn by what reaches the cursor's angle
    /// (snapped to the step while grid snap is on). Whether it turned.
    pub fn update_rotate(&mut self, world: [f64; 2]) -> bool {
        let Some(d) = self.rotate.filter(|d| d.dragging) else {
            return false;
        };
        if let Some(r) = self.rotate.as_mut() {
            r.last = world;
        }
        let ang = det::atan2(world[1] - d.pivot[1], world[0] - d.pivot[0]);
        let mut total = (ang - d.start_ang).to_degrees();
        let step = self.rotate_snap_deg();
        if self.grid.snap && step > 0.0 {
            total = (total / step).round_ties_even() * step;
        }
        let delta = total - d.applied;
        if delta.abs() < 1e-6 {
            return false;
        }
        if self.apply_rotation_to_selection(delta, Self::rotate_axis(d.view), Some(d.pivot3)) > 0 {
            if let Some(r) = self.rotate.as_mut() {
                r.applied = total;
            }
            return true;
        }
        false
    }

    /// The grid changed: a drag snaps to its new step at once.
    pub(crate) fn rotate_grid_changed(&mut self) {
        if let Some(d) = self.rotate.filter(|d| d.dragging) {
            self.update_rotate(d.last);
        }
    }

    /// `commit_rotate()`: finish the drag; the degrees applied (`None`:
    /// no drag). A drag that came back to no turn leaves no step.
    pub fn commit_rotate(&mut self) -> Option<f64> {
        let d = self.rotate.filter(|d| d.dragging)?;
        if let Some(r) = self.rotate.as_mut() {
            r.dragging = false;
        }
        if d.applied.abs() < 1e-6 {
            self.abort();
        } else {
            self.commit();
        }
        Some(d.applied)
    }

    /// `cancel_rotate()`: abort a drag, every object back as it was; the
    /// pivot goes.
    pub fn cancel_rotate(&mut self) {
        if self.rotate.is_some_and(|d| d.dragging) {
            self.abort();
        }
        self.rotate = None;
    }

    /// The rotate drag in progress, or the pivot the last one left.
    pub fn rotating(&self) -> Option<&RotateDrag> {
        self.rotate.as_ref()
    }
}
