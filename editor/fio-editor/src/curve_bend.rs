//! Bend mode, the pipe bender (`editor/curve_commands.py`, "Bend mode"): a
//! circle is put against the selected curve, seen down one 2D view's axis,
//! and the curve wraps round it (`patch_tools::wrap_bend`).
//!
//! The whole bend is one undo step, held open while it is changed; every
//! change works from the curve as it was, so the curve can gain rows round
//! the bend and lose them again. Any other edit keeps the bend first.

use crate::curves::{g, refuse, say};
use crate::editor::Editor;
use crate::grid::ViewKind;
use crate::Outcome;
use fio_geometry::patch::{self, Grid};
use fio_geometry::patch_tools::{bend_frame, wrap_bend, wrap_frame, BendFrame};
use fio_json::Map;
use fio_math::{det, DVec3};
use fio_world::{Handle, ObjectRef};

/// `BEND_ANGLE_STEP`: what Left / Right turn by and a drag snaps to.
pub const ANGLE_STEP: f64 = 5.0;
/// `BEND_MIN_STEPS`: the smallest circle, in grid steps.
const MIN_STEPS: f64 = 0.125;

#[derive(Clone, Debug, PartialEq)]
pub enum BendCommand {
    /// B: bend the one selected curve, first seen down `view`; while
    /// bending, keep the bend.
    Begin { view: ViewKind },
    Set(BendSettings),
    /// Tab: the circle on the curve's other side.
    OtherSide,
    /// Left / Right: this many degrees more.
    Turn(f64),
    /// Up / Down, or the wheel: this many sizes bigger.
    Resize(i32),
    /// A press on the circle as `view` shows it, at `at` in the view's
    /// axes; a view the bend is not seen in takes it over, from straight.
    Press { view: ViewKind, part: BendPart, at: [f64; 2] },
    /// The pointer moved (`free`: no 5 degree steps).
    Drag { at: [f64; 2], free: bool },
    Release,
    /// Enter keeps the bend, Esc puts the curve back.
    End { keep: bool },
}

/// What of the circle a press takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BendPart {
    /// The green handle: turns the bend.
    Handle,
    /// The circle: slides along the curve, and to its other side.
    Circle,
}

/// `set_bend(**settings)`: what to change.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BendSettings {
    pub axis: Option<usize>,
    pub pos: Option<f64>,
    pub other_side: Option<bool>,
    pub radius: Option<f64>,
    pub angle: Option<f64>,
}

/// The bend in progress.
#[derive(Clone, Debug)]
pub struct Bend {
    pub curve: Handle,
    was: Map,
    grid: Grid,
    /// The curve seen down X, Y and Z; none where it points into the view.
    frames: [Option<BendFrame>; 3],
    /// The world axis the circle is seen down.
    pub axis: usize,
    /// Where along the curve the circle touches it, from its start.
    pub pos: f64,
    /// +1 or -1: the side of the curve the circle is on.
    pub side: f64,
    /// The circle's radius in grid steps, and in units.
    pub steps: f64,
    pub radius: f64,
    /// Degrees wrapped: positive the part beyond the circle.
    pub angle: f64,
    drag: Option<(BendPart, DVec3, f64, f64)>,
}

/// `bend_gizmo(view_axis)`: the circle as a view draws it, in world space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BendGizmo {
    /// The bend is seen in this view (else it is drawn faintly).
    pub active: bool,
    pub centre: DVec3,
    pub radius: f64,
    /// Unit, from the centre to the handle, and how far out it is.
    pub handle: DVec3,
    pub reach: f64,
    pub angle: f64,
}

fn unit_axis(k: usize) -> DVec3 {
    let mut a = [0.0; 3];
    a[k] = 1.0;
    DVec3::from_array(a)
}

fn dot(a: DVec3, b: DVec3) -> f64 {
    a.x * b.x + a.y * b.y + a.z * b.z
}

/// `_next_bend_steps`: whole steps down to one, then halves.
pub fn next_steps(mut steps: f64, delta: i32) -> f64 {
    for _ in 0..delta.abs() {
        steps = match (delta > 0, steps) {
            (true, s) if s < 1.0 => s * 2.0,
            (true, s) => (s + 1e-9).floor() + 1.0,
            (false, s) if s > 1.0 => (s - 1e-9).ceil() - 1.0,
            (false, s) => s / 2.0,
        };
    }
    steps.max(MIN_STEPS)
}

impl Bend {
    pub fn frame(&self) -> &BendFrame {
        self.frames[self.axis].as_ref().expect("a bend is seen in a view it can be bent in")
    }

    /// `_bend_centre`: out from the curve by the circle's radius and its own.
    fn centre(&self, f: &BendFrame) -> DVec3 {
        let pos = self.pos.clamp(0.0, f.length);
        f.start + f.dir * pos - f.side * (self.side * (self.radius + f.radius))
    }

    pub fn gizmo(&self, view: ViewKind) -> Option<BendGizmo> {
        let axis = view.depth_axis();
        let f = self.frames[axis].as_ref()?;
        let active = axis == self.axis;
        let angle = if active { self.angle } else { 0.0 };
        let t = angle.to_radians();
        Some(BendGizmo {
            active,
            centre: self.centre(f),
            radius: self.radius,
            handle: f.side * (self.side * det::cos(t)) + f.dir * det::sin(t),
            reach: self.radius + 2.0 * f.radius,
            angle,
        })
    }

    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// `bend_tip()`'s first line.
    pub fn tip(&self) -> String {
        let s = if self.steps == 1.0 { "" } else { "s" };
        format!(
            "Bend: {}° round a {}-unit circle ({} grid step{s})",
            g(self.angle),
            g(self.radius),
            g(self.steps)
        )
    }

    /// `_bend_angle_limit`: once the end lies on the circle, turning
    /// further bends nothing.
    fn limited(&self, angle: f64) -> f64 {
        let f = self.frame();
        let Ok(w) = wrap_frame(&self.grid, unit_axis(self.axis), self.centre(f), Some(f.along)) else {
            return angle;
        };
        let s0 = dot(w.touch - w.frame.start, w.frame.dir);
        let free = if angle >= 0.0 { w.frame.length - s0 } else { s0 };
        let most = (free.max(0.0) / w.bend_radius.max(1e-6)).to_degrees().min(360.0);
        angle.clamp(-most, most)
    }
}

impl Editor {
    /// The bend in progress.
    pub fn bending(&self) -> Option<&Bend> {
        self.bend.as_ref()
    }

    pub(crate) fn bend_command(&mut self, c: &BendCommand) -> Outcome {
        use BendCommand as B;
        if let B::Begin { view } = c {
            return if self.bend.is_some() { self.end_bend(true) } else { self.begin_bend(*view) };
        }
        let Some(b) = self.bend.as_ref() else { return Outcome::Done };
        let set = BendSettings::default();
        let set = match c {
            B::Begin { .. } => unreachable!(),
            B::Set(s) => *s,
            B::OtherSide => BendSettings { other_side: Some(b.side > 0.0), ..set },
            B::Turn(by) => BendSettings { angle: Some(b.angle + by), ..set },
            B::Resize(n) => {
                BendSettings { radius: Some(next_steps(b.steps, *n) * self.grid.size as f64), ..set }
            }
            B::Press { view, part, at } => return self.bend_press(*view, *part, *at),
            B::Drag { at, free } => return self.bend_drag(*at, *free),
            B::Release => {
                self.bend.as_mut().unwrap().drag = None;
                return Outcome::Done;
            }
            B::End { keep } => return self.end_bend(*keep),
        };
        self.set_bend(set)
    }

    fn begin_bend(&mut self, view: ViewKind) -> Outcome {
        let curve = match self.single_curve("Bend") {
            Ok(h) => h,
            Err(e) => return refuse(e),
        };
        let was = self.world.brushes.record(curve).unwrap().clone();
        let grid = patch::world_grid(&was).unwrap();
        let mut frames: [Option<BendFrame>; 3] = std::array::from_fn(|k| bend_frame(&grid, unit_axis(k), None).ok());
        // The view being worked in, else the one the curve shows longest in
        // (ties: Z, X, Y).
        let long = |k: usize| frames[k].as_ref().map_or(f64::NEG_INFINITY, |f| (f.length * 1e3).round());
        let mut axis = view.depth_axis();
        if frames[axis].is_none() {
            axis = [0, 1].into_iter().fold(2, |best, k| if long(k) > long(best) { k } else { best });
        }
        let Some(f) = frames[axis] else {
            return refuse("That curve has no length to bend round a circle");
        };
        // Every view bends it along the same way.
        for (k, slot) in frames.iter_mut().enumerate() {
            if slot.is_some_and(|s| s.along != f.along) || slot.is_none() {
                *slot = bend_frame(&grid, unit_axis(k), Some(f.along)).ok();
            }
        }
        self.bend = Some(Bend {
            curve,
            was,
            grid,
            frames,
            axis,
            pos: f.length * 0.5,
            side: 1.0,
            steps: 1.0,
            radius: self.grid.size as f64,
            angle: 0.0,
            drag: None,
        });
        self.begin("Bend Curve");
        Outcome::Done
    }

    /// `set_bend(**settings)`: refused, the bend stays as it was.
    fn set_bend(&mut self, s: BendSettings) -> Outcome {
        let step = self.grid.size as f64;
        let Some(old) = self.bend.as_ref() else { return Outcome::Done };
        let mut b = old.clone();
        if let Some(a) = s.axis {
            if b.frames[a].is_none() {
                return refuse("The curve points into that view: bend it in another");
            }
            b.axis = a;
        }
        if let Some(o) = s.other_side {
            b.side = if o { -1.0 } else { 1.0 };
        }
        if let Some(r) = s.radius {
            b.radius = r.max(MIN_STEPS * step);
            b.steps = b.radius / step;
        }
        b.pos = s.pos.unwrap_or(b.pos).clamp(0.0, b.frame().length);
        b.angle = b.limited(s.angle.unwrap_or(b.angle).clamp(-360.0, 360.0));
        let f = b.frame();
        let new = match wrap_bend(&b.grid, unit_axis(b.axis), b.centre(f), b.angle, Some(f.along)) {
            Ok(g) => g,
            Err(e) => return refuse(e),
        };
        let mut rec = b.was.clone();
        if !patch::set_world_grid(&mut rec, &new) {
            return refuse("That bend leaves no surface");
        }
        if b.angle.abs() <= 1e-9 {
            rec = b.was.clone();
        }
        self.edit_brush(b.curve, |r| *r = rec);
        self.bend = Some(b);
        Outcome::Done
    }

    /// The grid size changed: the circle keeps its number of steps.
    pub(crate) fn bend_grid_changed(&mut self) {
        if let Some(b) = &self.bend {
            let radius = Some(b.steps * self.grid.size as f64);
            self.set_bend(BendSettings { radius, ..Default::default() });
        }
    }

    /// `end_bend(apply)`.
    pub fn end_bend(&mut self, keep: bool) -> Outcome {
        let Some(b) = self.bend.take() else { return Outcome::Done };
        if !keep || b.angle.abs() <= 1e-9 {
            self.abort();
            return Outcome::Done;
        }
        self.commit();
        say(format!("Bent by {}° round a {}-unit circle", g(b.angle), g(b.radius)))
    }

    /// `check_bend()`: keep the bend when its curve is no longer the one
    /// selected.
    pub(crate) fn check_bend(&mut self) {
        if self.bend.as_ref().is_some_and(|b| self.primary() != Some(ObjectRef::Brush(b.curve))) {
            self.end_bend(true);
        }
    }

    fn bend_point(&self, view: ViewKind, at: [f64; 2]) -> Option<DVec3> {
        let mut p = self.bend.as_ref()?.gizmo(view)?.centre;
        let (u, v) = view.axes();
        p[u] = at[0];
        p[v] = at[1];
        Some(p)
    }

    fn bend_press(&mut self, view: ViewKind, part: BendPart, at: [f64; 2]) -> Outcome {
        let axis = view.depth_axis();
        if self.bend.as_ref().unwrap().axis != axis {
            let out = self.set_bend(BendSettings { axis: Some(axis), angle: Some(0.0), ..Default::default() });
            if matches!(out, Outcome::Toast(Err(_))) {
                return out;
            }
        }
        if let Some(p) = self.bend_point(view, at) {
            let b = self.bend.as_mut().unwrap();
            b.drag = Some((part, p, b.pos, b.angle));
        }
        Outcome::Done
    }

    fn bend_drag(&mut self, at: [f64; 2], fine: bool) -> Outcome {
        let b = self.bend.as_ref().unwrap();
        let Some((part, start, pos, turned)) = b.drag else { return Outcome::Done };
        let view = ViewKind::ALL.into_iter().find(|v| v.depth_axis() == b.axis).unwrap();
        let Some(p) = self.bend_point(view, at) else { return Outcome::Done };
        let f = *b.frame();
        let mut s = BendSettings::default();
        if part == BendPart::Handle {
            let v = p - b.centre(&f);
            let raw = det::atan2(dot(v, f.dir), dot(v, f.side) * b.side).to_degrees();
            // Followed round, so it can pass 180 degrees.
            let free = (turned + ((raw - turned + 180.0).rem_euclid(360.0) - 180.0)).clamp(-360.0, 360.0);
            s.angle = Some(if fine { free } else { (free / ANGLE_STEP).round_ties_even() * ANGLE_STEP });
            self.bend.as_mut().unwrap().drag = Some((part, start, pos, free));
        } else {
            let across = dot(p - f.start, f.side);
            s.pos = Some(pos + dot(p - start, f.dir));
            s.other_side = (across.abs() >= 1e-6).then_some(across > 0.0);
        }
        self.set_bend(s)
    }
}
