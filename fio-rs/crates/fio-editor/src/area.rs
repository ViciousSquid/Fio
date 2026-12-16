//! Radiant's area selections (Select > Select Touching / Inside / Partial
//! Tall / Complete Tall; `MainWindow.select_touching` and friends over
//! `component_edit.select_*`): the one selected brush is a region, and
//! the objects its bounds touch or hold become the selection. Inside and
//! the Tall pair treat the region brush as a throwaway lasso and delete it
//! (one undo step); Touching keeps it selected with what it caught.
//!
//! Bounds are `component_edit.object_bounds`: a brush's record `pos` ±
//! `size` / 2, an entity's `pos`. Hidden objects are never caught; locked
//! ones only when `skip_locked` is off (Python's
//! `[Display] locked_not_selectable_2d`, default off).

use crate::editor::Editor;
use crate::grid::ViewKind;
use fio_json::Value;
use fio_world::ObjectRef;

/// Which area selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AreaSelect {
    /// Bounds overlap the region (with Python's 1-unit tolerance).
    Touching,
    /// Bounds wholly inside the region.
    Inside,
    /// Overlap in the view plane, at any depth.
    PartialTall,
    /// Wholly inside the region's column in the view plane.
    CompleteTall,
}

impl AreaSelect {
    /// The toast's label (`_apply_area_selection`).
    pub fn label(self) -> &'static str {
        match self {
            AreaSelect::Touching => "Select Touching",
            AreaSelect::Inside => "Select Inside",
            AreaSelect::PartialTall => "Select Partial Tall",
            AreaSelect::CompleteTall => "Select Complete Tall",
        }
    }
}

/// `_marker_brush`'s refusal.
pub const NEED_ONE_BRUSH: &str = "Select exactly one brush to use as the region";

type Box3 = ([f64; 3], [f64; 3]);

impl Editor {
    pub(crate) fn object_bounds(&self, o: ObjectRef) -> Option<Box3> {
        match o {
            ObjectRef::Brush(h) => {
                let r = self.world.brushes.row(h)?;
                let rec = &self.world.brushes.records[r];
                let v3 = |key: &str| -> [f64; 3] {
                    let mut out = [0.0; 3];
                    if let Some(Value::Array(a)) = rec.get(key) {
                        for (o, v) in out.iter_mut().zip(a) {
                            *o = v.as_f64().unwrap_or(0.0);
                        }
                    }
                    out
                };
                let (p, s) = (v3("pos"), v3("size"));
                Some((
                    std::array::from_fn(|i| p[i] - s[i] * 0.5),
                    std::array::from_fn(|i| p[i] + s[i] * 0.5),
                ))
            }
            ObjectRef::Thing(h) => {
                let p = self.world.things.pos[self.world.things.row(h)?];
                let p = [p.x, p.y, p.z];
                Some((p, p))
            }
        }
    }

    /// Run an area selection from the one selected brush, in `view` (the
    /// Tall pair's plane). Locked objects are left out when `skip_locked`
    /// (the app passes `locked_not_selectable_2d`). Returns the size of the new selection (Touching's
    /// includes the region brush; 0 = nothing found), or why it could not run.
    pub fn area_select(
        &mut self,
        op: AreaSelect,
        view: ViewKind,
        skip_locked: bool,
    ) -> Result<usize, &'static str> {
        let brushes: Vec<ObjectRef> = self
            .selection
            .iter()
            .copied()
            .filter(|o| matches!(o, ObjectRef::Brush(_)))
            .collect();
        let [marker] = brushes[..] else {
            return Err(NEED_ONE_BRUSH);
        };
        let (lo, hi) = self.object_bounds(marker).ok_or(NEED_ONE_BRUSH)?;
        let (a1, a2) = view.axes();
        let truthy = |m: &fio_json::Map, k: &str| m.get(k).is_some_and(Value::truthy);
        let mut hits = Vec::new();
        let brushes =
            (0..self.world.brushes.len()).map(|r| ObjectRef::Brush(self.world.brushes.handle(r)));
        let things =
            (0..self.world.things.len()).map(|r| ObjectRef::Thing(self.world.things.handle(r)));
        for o in brushes.chain(things) {
            if o == marker {
                continue;
            }
            // `is_selectable`: hidden never; locked by the setting.
            let (hidden, locked) = match o {
                ObjectRef::Brush(h) => {
                    let rec = &self.world.brushes.records[self.world.brushes.row(h).unwrap()];
                    (truthy(rec, "hidden"), truthy(rec, "lock"))
                }
                ObjectRef::Thing(h) => {
                    let p = &self.world.things.props[self.world.things.row(h).unwrap()];
                    (truthy(p, "hidden"), truthy(p, "lock"))
                }
            };
            if hidden || (skip_locked && locked) {
                continue;
            }
            let Some((bl, bh)) = self.object_bounds(o) else {
                continue;
            };
            let hit = match op {
                AreaSelect::Touching => {
                    (0..3).all(|i| bl[i] <= hi[i] + 1.0 && bh[i] >= lo[i] - 1.0)
                }
                AreaSelect::Inside => (0..3).all(|i| bl[i] >= lo[i] && bh[i] <= hi[i]),
                AreaSelect::PartialTall => {
                    [a1, a2].iter().all(|&i| !(bl[i] > hi[i] || bh[i] < lo[i]))
                }
                AreaSelect::CompleteTall => {
                    [a1, a2].iter().all(|&i| !(bh[i] > hi[i] || bl[i] < lo[i]))
                }
            };
            if hit {
                hits.push(o);
            }
        }
        if op == AreaSelect::Touching {
            hits.insert(0, marker);
            self.set_selection(hits);
        } else {
            // The region brush is consumed: one undo step.
            self.begin(op.label());
            self.remove_obj(marker);
            self.commit();
            self.set_selection(hits);
        }
        Ok(self.selection.len())
    }
}
