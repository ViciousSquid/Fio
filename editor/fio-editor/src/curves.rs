//! The curve commands (`editor/curve_commands.py`): making curves, the
//! Curve menu's edits, Cap and Thicken, and the control points moved in the
//! views. Bend mode is `curve_bend.rs`.
//!
//! Every command is one undo step; a refused one leaves none, and says why.
//! The grids themselves are worked out by `fio_geometry::patch_tools`.

use crate::editor::Editor;
use crate::grid::ViewKind;
use crate::Outcome;
use fio_geometry::brush::Solve;
use fio_geometry::patch::{self, Grid};
use fio_geometry::patch_tools::{self as tools, Along, CapKind};
use fio_geometry::placement::world_box;
use fio_json::{Map, Value};
use fio_math::DVec3;
use fio_world::{Handle, ObjectRef};

const GROUP_KEY: &str = "brush_group";
/// The box a shape fills with no brush selected (`DEFAULT_BOX`).
const DEFAULT_BOX: f64 = 128.0;
const NO_CURVE: &str = "That change would leave no curve";

/// What the Curve menu, the Curves panel and a curve's right-click ask for.
#[derive(Clone, Debug, PartialEq)]
pub enum CurveCommand {
    /// `create_curve(kind, width, height)`: a shape filling the one selected
    /// brush and replacing it, or in a box at `at` (ahead of the camera).
    Create { kind: String, grid: (usize, usize), at: [f64; 3] },
    /// `resize_selected_curves`: two rows or columns more (+1) or fewer
    /// (-1), at the first section (`Some(0)`) or the last.
    Resize { rows: i32, cols: i32, at: Option<i64> },
    Transpose,
    /// `redisperse_selected_curves` (`between`: the intermediate points).
    Redisperse { along: Along, between: bool },
    /// `space_selected_curves_evenly`.
    Space(Along),
    Invert,
    /// `toggle_cap_texture`.
    CapTexture,
    /// `cap_selected_curve`.
    Cap(Option<CapKind>),
    /// `thicken_selected_curve`.
    Thicken { amount: f64, seams: bool, group: bool },
    /// `set_curves_collision`.
    Collision { curves: Vec<Handle>, on: bool },
    /// The panel's X, Y, Z of one control point.
    SetPoint { curve: Handle, index: usize, at: [f64; 3] },
    /// The panel's subdivisions, across and down.
    Subdivisions { curve: Handle, sub: [i64; 2] },
    /// The panel's Cap Texture box.
    SetCapTexture { curve: Handle, on: bool },
    /// Control points taken in the views ([`Editor::points`]).
    Points(PointCommand),
    /// Bend mode (`curve_bend.rs`).
    Bend(crate::curve_bend::BendCommand),
}

/// The control points of the selected curves as the views edit them.
#[derive(Clone, Debug, PartialEq)]
pub enum PointCommand {
    /// Take the points in the views, or leave off.
    Edit(bool),
    /// Choose exactly these.
    Choose(Vec<PointRef>),
    /// A press on `point`: chosen (`add`: added, or let go of) and held.
    /// `axes`: the world axes a drag may move it along.
    Press { point: PointRef, add: bool, axes: Vec<usize> },
    /// The pointer `delta` from the press, before the grid.
    Drag([f64; 3]),
    Release,
    Cancel,
    /// A drag box of a 2D view (`add`: to those chosen); no box, a click
    /// beside them.
    Box { view: ViewKind, area: Option<([f64; 2], [f64; 2])>, add: bool },
}

/// One control point: the curve and its place in the grid, row by row.
pub type PointRef = (Handle, usize);

/// Which control points are chosen, and the drag that moves them.
#[derive(Clone, Debug, Default)]
pub struct CurvePoints {
    /// The views take a selected curve's points.
    pub on: bool,
    pub chosen: Vec<PointRef>,
    drag: Option<PointDrag>,
}

#[derive(Clone, Debug)]
struct PointDrag {
    /// Each curve as it was, and the points of it that move.
    held: Vec<(Handle, Map, Vec<usize>)>,
    /// Where the pressed point was: it lands on the grid.
    anchor: DVec3,
    axes: Vec<usize>,
}

impl CurvePoints {
    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }
}

/// Python's `f"{v:g}"` for the sizes and angles shown here.
pub(crate) fn g(v: f64) -> String {
    let v: f64 = format!("{v:.5e}").parse().unwrap_or(v);
    format!("{}", if v == 0.0 { 0.0 } else { v })
}

pub(crate) fn say(m: impl Into<String>) -> Outcome {
    Outcome::Toast(Ok(m.into()))
}

pub(crate) fn refuse(m: impl Into<String>) -> Outcome {
    Outcome::Toast(Err(m.into()))
}

fn along_word(a: Along) -> &'static str {
    match a {
        Along::Rows => "rows",
        Along::Columns => "columns",
    }
}

fn set_cap_texture(rec: &mut Map, on: bool) -> bool {
    let Some(Value::Object(p)) = rec.get_mut(patch::KEY) else { return false };
    p.insert("cap_texture", Value::Bool(on));
    true
}

/// The control grid with its rows and columns swapped keeps its smoothness:
/// the subdivisions across and down change places too.
fn swap_subdivisions(rec: &mut Map) {
    if let Some(Value::Object(p)) = rec.get_mut(patch::KEY) {
        let (h, v) = patch::subdivisions(p);
        p.insert("subdivisions", Value::Array(vec![Value::Int(v as i64), Value::Int(h as i64)]));
    }
}

impl Editor {
    fn curve_record(&self, h: Handle) -> Option<&Map> {
        self.world.brushes.record(h).filter(|r| patch::is_curve(r))
    }

    /// `selected_curves()`.
    pub fn selected_curves(&self) -> Vec<Handle> {
        self.selection
            .iter()
            .filter_map(|o| match o {
                ObjectRef::Brush(h) if self.curve_record(*h).is_some() => Some(*h),
                _ => None,
            })
            .collect()
    }

    /// `_only_curves_selected()`.
    pub fn only_curves_selected(&self) -> bool {
        !self.selection.is_empty() && self.selected_curves().len() == self.selection.len()
    }

    /// `_single_curve(what)`: the one curve selected, and nothing else.
    pub fn single_curve(&self, what: &str) -> Result<Handle, String> {
        match self.selected_curves()[..] {
            [h] if self.selection.len() == 1 => Ok(h),
            _ => Err(format!("{what}: select one curve")),
        }
    }

    pub(crate) fn curve_command(&mut self, c: &CurveCommand) -> Outcome {
        use CurveCommand as C;
        match c {
            C::Create { kind, grid, at } => self.create_curve(kind, *grid, *at),
            C::Resize { rows, cols, at } => self.edit_grids(
                "Curve Points",
                |g| Ok(tools::resize_grid(g, *rows, *cols, *at)),
                "A curve's grid is 3 to 31 points each way",
                false,
                None,
            ),
            C::Transpose => self.edit_grids(
                "Transpose Curve",
                |g| Ok(Some(tools::transpose(g))),
                "Nothing to transpose",
                true,
                Some("Transposed: rows are now columns".into()),
            ),
            C::Redisperse { along, between } => self.edit_grids(
                "Redisperse Curve",
                |g| Ok(Some(tools::redisperse(g, *along, *between))),
                "Nothing to redisperse",
                false,
                Some(format!("Redispersed {}{}", if *between { "intermediate " } else { "" }, along_word(*along))),
            ),
            C::Space(along) => {
                let which = along_word(*along);
                self.edit_grids(
                    "Space Curve Evenly",
                    |g| Ok(Some(tools::space_evenly(g, *along))),
                    &format!("The {which} are already evenly spaced"),
                    false,
                    Some(format!("Spaced the {which} evenly")),
                )
            }
            C::Invert => {
                let curves = self.selected_curves();
                let n = curves.len();
                if n == 0 {
                    return refuse("Select a curve to invert");
                }
                self.edit_curves("Invert Curve", &curves, patch::invert);
                say(if n == 1 { "Inverted".into() } else { format!("Inverted {n} curves") })
            }
            C::CapTexture => {
                let curves = self.selected_curves();
                if curves.is_empty() {
                    return refuse("Select a curve first");
                }
                let flat = |h: &Handle| {
                    self.curve_record(*h)
                        .and_then(|r| r.get(patch::KEY)?.as_object()?.get("cap_texture"))
                        .is_some_and(Value::truthy)
                };
                let on = !curves.iter().all(flat);
                self.edit_curves("Cap Texture", &curves, |r| set_cap_texture(r, on));
                say(if on { "Cap texture: flat" } else { "Cap texture: along the curve" })
            }
            C::Cap(kind) => self.cap_curve(*kind),
            C::Thicken { amount, seams, group } => self.thicken_curve(*amount, *seams, *group),
            C::Collision { curves, on } => {
                let curves: Vec<Handle> = curves
                    .iter()
                    .copied()
                    .filter(|h| self.curve_record(*h).is_some_and(|r| patch::collides(r) != *on))
                    .collect();
                if !self.edit_curves("Curve Collision", &curves, |r| patch::set_solid(r, *on)) {
                    return Outcome::Changed(None);
                }
                let what = if *on { "Collision on" } else { "Collision off" };
                say(match curves.len() {
                    1 => what.to_string(),
                    n => format!("{what} for {n} curves"),
                })
            }
            C::SetPoint { curve, index, at } => {
                self.edit_one(*curve, "Move Curve Point", |r| patch::set_point(r, *index, DVec3::from_array(*at)))
            }
            C::Subdivisions { curve, sub } => {
                self.edit_one(*curve, "Curve Subdivisions", |r| patch::set_subdivisions(r, &sub.map(Value::Int)))
            }
            C::SetCapTexture { curve, on } => self.edit_one(*curve, "Cap Texture", |r| set_cap_texture(r, *on)),
            C::Points(p) => self.point_command(p),
            C::Bend(b) => self.bend_command(b),
        }
    }

    /// `edit_curves(curves, change)`: whether any changed. One that refuses
    /// (`change` false) is left as it was; none changed, no step.
    fn edit_curves(&mut self, label: &str, curves: &[Handle], mut change: impl FnMut(&mut Map) -> bool) -> bool {
        self.begin(label);
        let mut any = false;
        for &h in curves.iter() {
            any |= self.edit_brush(h, |rec| {
                let mut new = rec.clone();
                if change(&mut new) {
                    *rec = new;
                }
            });
        }
        self.commit();
        any
    }

    fn edit_one(&mut self, h: Handle, label: &str, mut change: impl FnMut(&mut Map) -> bool) -> Outcome {
        let mut ok = false;
        let same = !self.edit_curves(label, &[h], |r| {
            ok = change(r);
            ok
        });
        match (ok, same) {
            (false, _) => refuse(NO_CURVE),
            (true, true) => Outcome::Changed(None),
            (true, false) => Outcome::Changed(Some(label.into())),
        }
    }

    /// `_edit_grids(transform, refused)`, on every selected curve.
    fn edit_grids(
        &mut self,
        label: &str,
        f: impl Fn(&Grid) -> Result<Option<Grid>, String>,
        refused: &str,
        swap: bool,
        done: Option<String>,
    ) -> Outcome {
        let curves = self.selected_curves();
        if curves.is_empty() {
            return refuse("Select a curve first");
        }
        let mut why = None;
        let any = self.edit_curves(label, &curves, |rec| {
            let new = patch::world_grid(rec).map(|g| f(&g));
            match new {
                Some(Ok(Some(new))) => {
                    if swap {
                        swap_subdivisions(rec);
                    }
                    patch::set_world_grid(rec, &new)
                }
                Some(Err(e)) => {
                    why = Some(e);
                    false
                }
                _ => false,
            }
        });
        match (any, done) {
            (false, _) => refuse(why.unwrap_or_else(|| refused.into())),
            (true, Some(m)) => say(m),
            (true, None) => Outcome::Changed(Some(label.into())),
        }
    }

    // -- making curves -----------------------------------------------------

    /// `_shape_box()`: the one selected plain brush a shape fills, if any.
    fn shape_source(&self) -> Option<Handle> {
        match self.selection[..] {
            [ObjectRef::Brush(h)] => {
                self.world.brushes.record(h).filter(|r| !patch::is_curve(r)).map(|_| h)
            }
            _ => None,
        }
    }

    fn create_curve(&mut self, kind: &str, grid: (usize, usize), at: [f64; 3]) -> Outcome {
        let Some(label) = tools::shape_label(kind) else {
            return refuse(format!("Can't make that curve: unknown shape {kind}"));
        };
        let source = self.shape_source();
        let rec = source.and_then(|h| self.world.brushes.record(h)).cloned();
        let (lo, hi, texture);
        if let Some(rec) = &rec {
            let b = world_box(rec, &Solve, None);
            lo = DVec3::new(b[0] - b[3], b[1] - b[4], b[2] - b[5]);
            hi = DVec3::new(b[0] + b[3], b[1] + b[4], b[2] + b[5]);
            texture = fio_geometry::faces::face_textures(rec).into_iter().next();
        } else {
            let half = DEFAULT_BOX * 0.5;
            // A flat mesh lies across its box's top: a little above the floor.
            let tall = if kind == "mesh" { 16.0 } else { DEFAULT_BOX };
            lo = DVec3::new(at[0] - half, at[1], at[2] - half);
            hi = DVec3::new(at[0] + half, at[1] + tall, at[2] + half);
            texture = None;
        }
        let texture = texture.filter(|t| !t.is_empty()).unwrap_or_else(|| patch::DEFAULT_TEXTURE.into());
        let mut curve = match tools::shape_curve(self.new_id(), kind, lo, hi, &texture, grid) {
            Ok(c) => c,
            Err(e) => return refuse(format!("Can't make that curve: {e}")),
        };
        for key in ["tint", "colour", "name"] {
            if let Some(v) = rec.as_ref().and_then(|r| r.get(key)) {
                curve.insert(key, v.clone());
            }
        }
        self.begin(&format!("Create {label}"));
        if let Some(h) = source {
            self.remove_obj(ObjectRef::Brush(h));
        }
        let row = self.world.brushes.len();
        let h = self.insert_brush(row, curve);
        self.set_selection([ObjectRef::Brush(h)]);
        self.commit();
        say(if source.is_some() { format!("{label} made from the brush") } else { format!("Added {label}") })
    }

    fn cap_curve(&mut self, kind: Option<CapKind>) -> Outcome {
        let h = match self.single_curve("Cap") {
            Ok(h) => h,
            Err(e) => return refuse(e),
        };
        let rec = self.world.brushes.record(h).unwrap().clone();
        match tools::cap(&rec, kind, &mut || self.new_id()) {
            Ok(caps) => {
                let n = caps.len();
                self.add_beside(h, caps, Some("Capped"), "Cap Curve");
                say(format!("Capped ({n} caps)"))
            }
            Err(e) => refuse(format!("Can't cap: {e}")),
        }
    }

    fn thicken_curve(&mut self, amount: f64, seams: bool, group: bool) -> Outcome {
        let h = match self.single_curve("Thicken") {
            Ok(h) => h,
            Err(e) => return refuse(e),
        };
        let rec = self.world.brushes.record(h).unwrap().clone();
        match tools::thicken(&rec, amount, seams, &mut || self.new_id()) {
            Ok(made) => {
                self.add_beside(h, made, group.then_some("Thick"), "Thicken Curve");
                say(format!("Thickened by {}", g(amount)))
            }
            Err(e) => refuse(format!("Can't thicken: {e}")),
        }
    }

    /// The new pieces of `curve` added and selected with it; with `base`,
    /// in its group, or in a new one named after `base` (`_group_with`).
    fn add_beside(&mut self, curve: Handle, made: Vec<Map>, base: Option<&str>, label: &str) {
        let name = base.map(|base| {
            let held = self.group_of(ObjectRef::Brush(curve));
            if held.is_empty() {
                self.unique_group(base)
            } else {
                held
            }
        });
        self.begin(label);
        if let Some(n) = &name {
            self.edit_brush(curve, |r| {
                r.insert(GROUP_KEY, Value::Str(n.clone()));
            });
        }
        let mut chosen = vec![ObjectRef::Brush(curve)];
        for mut rec in made {
            if let Some(n) = &name {
                rec.insert(GROUP_KEY, Value::Str(n.clone()));
            }
            let row = self.world.brushes.len();
            chosen.push(ObjectRef::Brush(self.insert_brush(row, rec)));
        }
        self.set_selection(chosen);
        self.commit();
    }

    /// `unique_name(scene, base)`: `"base 1"`, or the first number free.
    fn unique_group(&self, base: &str) -> String {
        let w = &self.world;
        let taken: std::collections::HashSet<String> = (0..w.brushes.len())
            .map(|r| ObjectRef::Brush(w.brushes.handle(r)))
            .chain((0..w.things.len()).map(|r| ObjectRef::Thing(w.things.handle(r))))
            .map(|o| self.group_of(o))
            .collect();
        (1..).map(|n| format!("{base} {n}")).find(|n| !taken.contains(n)).unwrap()
    }

    // -- control points in the views ---------------------------------------

    /// The views take the selected curves' points, or leave off.
    pub(crate) fn edit_points(&mut self, on: bool) {
        if self.points.on != on {
            self.cancel_point_drag();
            self.points = CurvePoints { on, ..Default::default() };
        }
    }

    /// The curves whose points the views offer: selected, and neither
    /// locked nor hidden (`component_drag_targets`).
    pub fn point_curves(&self) -> Vec<Handle> {
        if !self.points.on || self.bend.is_some() {
            return Vec::new();
        }
        self.selected_curves()
            .into_iter()
            .filter(|h| {
                let r = self.world.brushes.record(*h).unwrap();
                !["lock", "hidden"].iter().any(|k| r.get(k).is_some_and(Value::truthy))
            })
            .collect()
    }

    /// The chosen points that still are (one past a grid that shrank, or of
    /// a curve no longer selected, is not).
    pub fn chosen_points(&self) -> Vec<PointRef> {
        if self.points.chosen.is_empty() {
            return Vec::new();
        }
        let on = self.point_curves();
        let n = |h: Handle| self.curve_record(h).and_then(patch::world_grid).map_or(0, |g| g.points.len());
        self.points.chosen.iter().copied().filter(|&(h, i)| on.contains(&h) && i < n(h)).collect()
    }

    /// `pick_component_2d` for control points: the nearest within `reach`
    /// world units of `at` in `view`.
    pub fn point_at_2d(&self, view: ViewKind, at: [f64; 2], reach: f64) -> Option<PointRef> {
        let (a, b) = view.axes();
        self.nearest_point(reach, |p| {
            let (x, y) = (p[a] - at[0], p[b] - at[1]);
            Some((x * x + y * y).sqrt()).map(|d| (d, d))
        })
    }

    /// `pick_component_3d` for control points: the nearest to the eye whose
    /// distance off the ray is within `reach` times its distance away.
    pub fn point_at_3d(&self, origin: DVec3, dir: DVec3, reach: f64) -> Option<PointRef> {
        let d = dir / dir.length().max(1e-9);
        self.nearest_point(f64::INFINITY, |p| {
            let rel = p - origin;
            let t = (rel.x * d.x + rel.y * d.y + rel.z * d.z).max(0.0);
            let off = (rel - d * t).length();
            (off <= reach * t.max(1.0)).then_some((off, t + off))
        })
    }

    /// The point of least score among those `f` gives one: `(distance,
    /// score)`, the distance under `reach`.
    fn nearest_point(&self, reach: f64, f: impl Fn(DVec3) -> Option<(f64, f64)>) -> Option<PointRef> {
        let mut best: Option<(PointRef, f64)> = None;
        for h in self.point_curves() {
            let points = self.curve_record(h).and_then(patch::world_points).unwrap_or_default();
            for (i, p) in points.into_iter().enumerate() {
                if let Some((d, score)) = f(p) {
                    if d < reach && best.is_none_or(|b| score < b.1) {
                        best = Some(((h, i), score));
                    }
                }
            }
        }
        best.map(|b| b.0)
    }

    pub fn point_position(&self, (h, i): PointRef) -> Option<DVec3> {
        self.curve_record(h).and_then(patch::world_points)?.get(i).copied()
    }

    fn point_command(&mut self, c: &PointCommand) -> Outcome {
        use PointCommand as P;
        match c {
            P::Edit(on) => self.edit_points(*on),
            P::Choose(v) => self.points.chosen = v.clone(),
            P::Press { point, add, axes } => {
                self.cancel_point_drag();
                let mut chosen = self.chosen_points();
                match (chosen.iter().position(|c| c == point), add) {
                    (Some(i), true) => {
                        // Shift on a chosen one lets go of it: no drag.
                        chosen.remove(i);
                        self.points.chosen = chosen;
                        return Outcome::Done;
                    }
                    (None, true) => chosen.push(*point),
                    (None, false) => chosen = vec![*point],
                    (Some(_), false) => {}
                }
                let Some(anchor) = self.point_position(*point) else { return Outcome::Done };
                let mut held: Vec<(Handle, Map, Vec<usize>)> = Vec::new();
                for &(h, i) in &chosen {
                    match held.iter_mut().find(|e| e.0 == h) {
                        Some(e) => e.2.push(i),
                        None => held.push((h, self.world.brushes.record(h).unwrap().clone(), vec![i])),
                    }
                }
                self.points.chosen = chosen;
                self.points.drag = Some(PointDrag { held, anchor, axes: axes.clone() });
                self.begin("Move Curve Points");
            }
            P::Drag(delta) => self.drag_points(DVec3::from_array(*delta)),
            P::Release => {
                if self.points.drag.take().is_some() {
                    let before = self.history.undo_len();
                    self.commit();
                    let moved = self.history.undo_len() != before;
                    return Outcome::Changed(moved.then(|| "Move Curve Points".into()));
                }
            }
            P::Cancel => self.cancel_point_drag(),
            P::Box { view, area, add } => {
                let Some((a, b)) = area else {
                    if !add {
                        self.points.chosen.clear();
                    }
                    return Outcome::Done;
                };
                let (u, v) = view.axes();
                let mut chosen = if *add { self.chosen_points() } else { Vec::new() };
                let within = |p: DVec3| {
                    (a[0].min(b[0])..=a[0].max(b[0])).contains(&p[u]) && (a[1].min(b[1])..=a[1].max(b[1])).contains(&p[v])
                };
                for h in self.point_curves() {
                    let points = self.curve_record(h).and_then(patch::world_points).unwrap_or_default();
                    for (i, p) in points.into_iter().enumerate() {
                        if within(p) && !chosen.contains(&(h, i)) {
                            chosen.push((h, i));
                        }
                    }
                }
                let n = chosen.len();
                self.points.chosen = chosen;
                if n > 0 {
                    return say(format!(
                        "{n} point{} selected: drag one to move them all",
                        if n == 1 { "" } else { "s" }
                    ));
                }
            }
        }
        Outcome::Done
    }

    /// The held points `delta` from where they were, the pressed one landing
    /// on the grid (`snap_component_delta`). A move that leaves a curve no
    /// surface keeps its last good shape (`PointDrag.update`).
    fn drag_points(&mut self, delta: DVec3) {
        let Some(d) = self.points.drag.take() else { return };
        let mut by = delta;
        if self.grid.snap {
            let step = self.grid.size as f64;
            for &k in &d.axes {
                by[k] = ((d.anchor[k] + delta[k]) / step).round_ties_even() * step - d.anchor[k];
            }
        }
        for (h, was, points) in &d.held {
            let mut new = was.clone();
            let Some(mut at) = patch::world_points(was) else { continue };
            points.iter().for_each(|&i| at[i] += by);
            if patch::set_world_points(&mut new, &at) {
                self.edit_brush(*h, |r| *r = new);
            }
        }
        self.points.drag = Some(d);
    }

    fn cancel_point_drag(&mut self) {
        if self.points.drag.take().is_some() {
            self.abort();
        }
    }
}
