//! Decals as the editor handles them (`editor/decal_tool.py`,
//! `editor/decal_handles.py`, `engine/decal_table.py::placed_row`): the box
//! one paints through, where a thrown one faces, which one a point is on,
//! a nudge along a wall, and the 2D views' resize handles.
//!
//! All of it is a function of the entity's `pos` and properties; the tool
//! (fio-app) makes the undo steps.

use crate::bounds::BoundsIndex;
use crate::grid::ViewKind;
use crate::pick::{box_face, ray_meets_box};
use fio_geometry::brush::{brush_has_geometry, get_convex, is_curve, Solve};
use fio_geometry::convex::ray_convex_face;
use fio_geometry::patch_mesh::world_hit;
use fio_geometry::placement::{ray_box_entry, world_box};
use fio_geometry::{faces, kinds, py};
use fio_json::{Map, Value};
use fio_math::{det, DVec3};
use fio_world::{Handle, ObjectRef, World};

/// The entity kind of a `Decal`.
pub const KIND: &str = "decal";

/// `_number(value, default)`: a finite `float(value)`, else the default.
pub fn number(props: &Map, key: &str, default: f64) -> f64 {
    props
        .get(key)
        .and_then(py::py_float)
        .filter(|v| v.is_finite())
        .unwrap_or(default)
}

/// A decal's box: its middle, its unit axes (across, up, into the surface)
/// and its size along them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub centre: DVec3,
    pub axes: [DVec3; 3],
    pub size: [f64; 3],
}

impl Frame {
    /// `placed_row`'s box for a decal at `pos` with `props`; None when it
    /// has no size.
    pub fn of(pos: DVec3, props: &Map) -> Option<Frame> {
        let width = number(props, "width", 128.0);
        let height = number(props, "height", width);
        let depth = number(props, "depth", 32.0);
        if width <= 0.0 || height <= 0.0 || depth <= 0.0 {
            return None;
        }
        let f = throw(props);
        // box_matrix: right = ref x f, with ref the world's side for a
        // near-vertical throw, else its up.
        let right = if f.y.abs() > 0.9 {
            DVec3::new(0.0, -f.z, f.y)
        } else {
            DVec3::new(f.z, 0.0, -f.x)
        };
        let mut right = right / right.length().max(1e-9);
        let mut up = f.cross(right);
        let roll = number(props, "roll", 0.0).to_radians();
        if roll != 0.0 {
            let (s, c) = det::sin_cos(roll);
            (right, up) = (right * c + up * s, up * c - right * s);
        }
        Some(Frame {
            centre: pos,
            axes: [right, up, f],
            size: [width, height, depth],
        })
    }

    /// A world point in the box's own space: -0.5 to 0.5 inside.
    pub fn local(&self, p: DVec3) -> [f64; 3] {
        let d = p - self.centre;
        [0, 1, 2].map(|k| d.dot(self.axes[k]) / self.size[k])
    }

    pub fn contains(&self, p: DVec3) -> bool {
        self.local(p).iter().all(|v| v.abs() <= 0.5)
    }

    /// The face's four corners in the world, in order around it (at
    /// `along` of the depth from the middle: 0 the surface).
    pub fn corners(&self, along: f64) -> [DVec3; 4] {
        let w = self.axes[0] * (self.size[0] * 0.5);
        let h = self.axes[1] * (self.size[1] * 0.5);
        let c = self.centre + self.axes[2] * (self.size[2] * along);
        [c - w - h, c + w - h, c + w + h, c - w + h]
    }
}

/// `Decal.throw_direction`: yaw 0 along +X, 90 along -Z; pitch -90 straight
/// down.
pub fn throw(props: &Map) -> DVec3 {
    let (sy, cy) = det::sin_cos(number(props, "yaw", 0.0).to_radians());
    let (sp, cp) = det::sin_cos(number(props, "pitch", -90.0).to_radians());
    let f = DVec3::new(cp * cy, sp, -cp * sy);
    f / f.length().max(1e-9)
}

/// `orientation_from_normal`: the `(yaw, pitch)` in degrees that throw a
/// decal into a surface facing `normal`.
pub fn orientation_from_normal(normal: DVec3) -> (f64, f64) {
    let f = -(normal / normal.length().max(1e-9));
    let pitch = det::asin(f.y.clamp(-1.0, 1.0)).to_degrees();
    if f.y.abs() > 0.999 {
        return (0.0, pitch);
    }
    (det::atan2(-f.z, f.x).to_degrees(), pitch)
}

/// `keep_aspect(props, key, value)`: the width and height with one of them
/// set to `value` and the other scaled to keep their ratio.
pub fn keep_aspect(props: &Map, height_set: bool, value: f64) -> (f64, f64) {
    let side = |k: &str, fallback: f64| {
        let v = props.get(k).map_or(Some(fallback), py::py_float);
        v.filter(|v| *v > 0.0).unwrap_or(fallback)
    };
    let width = side("width", 128.0);
    let height = side("height", width);
    if height_set {
        (value * width / height, value)
    } else {
        (value, value * height / width)
    }
}

/// `decal_at`: the last decal whose box holds `p` (hidden and filtered ones
/// passed over).
pub fn decal_at(world: &World, p: DVec3, skip: impl Fn(ObjectRef) -> bool) -> Option<Handle> {
    (0..world.things.len()).rev().find_map(|r| {
        let h = world.things.handle(r);
        let props = &world.things.props[r];
        let hit = &*world.things.kind[r] == KIND
            && !props.get("hidden").is_some_and(Value::truthy)
            && !skip(ObjectRef::Thing(h))
            && Frame::of(world.things.pos[r], props).is_some_and(|f| f.contains(p));
        hit.then_some(h)
    })
}

/// A key that nudges the decals.
pub use crate::editor::Arrow;

/// `DecalTool.nudge`: how far an arrow key moves the selection, whose first
/// decal is at `pos` with `props`: along X/Z on a floor or ceiling, along
/// the wall and up / down on a wall. With a `grid`, the first decal lands
/// on it along a world axis it moves on.
pub fn nudge(pos: DVec3, props: &Map, arrow: Arrow, step: f64, grid: Option<f64>) -> DVec3 {
    let f = throw(props);
    let dir = if f.y.abs() > 0.7 {
        match arrow {
            Arrow::Left => DVec3::new(-1.0, 0.0, 0.0),
            Arrow::Right => DVec3::new(1.0, 0.0, 0.0),
            Arrow::Up => DVec3::new(0.0, 0.0, -1.0),
            Arrow::Down => DVec3::new(0.0, 0.0, 1.0),
        }
    } else {
        let right = DVec3::new(0.0, 1.0, 0.0).cross(f);
        let right = right / right.length().max(1e-9);
        match arrow {
            Arrow::Left => -right,
            Arrow::Right => right,
            Arrow::Up => DVec3::new(0.0, 1.0, 0.0),
            Arrow::Down => DVec3::new(0.0, -1.0, 0.0),
        }
    };
    let from = [pos.x, pos.y, pos.z];
    let mut by = [dir.x, dir.y, dir.z].map(|v| v * step);
    if let Some(grid) = grid.filter(|g| *g > 0.0) {
        for k in 0..3 {
            if by[k].abs() > 1e-6 && (by[k].abs() - step).abs() < 1e-6 {
                by[k] = ((from[k] + by[k]) / grid).round_ties_even() * grid - from[k];
            }
        }
    }
    DVec3::new(by[0], by[1], by[2])
}

// -- the 2D views' handles ----------------------------------------------------

/// An axis seen more end-on than this has no handles in that view.
const MIN_ON_SCREEN: f64 = 0.2;
/// The smallest side a drag leaves without the grid.
const MIN_SIDE: f64 = 1.0;

/// One end of a decal's width (`axis` 0) or height (1): `sign` +1 or -1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HandleId {
    pub axis: usize,
    pub sign: f64,
}

fn flat(v: DVec3, view: ViewKind) -> [f64; 2] {
    let (a, b) = view.axes();
    let v = [v.x, v.y, v.z];
    [v[a], v[b]]
}

/// `outline`: the face's corners in the view's axes, in order around it.
pub fn outline(f: &Frame, view: ViewKind) -> [[f64; 2]; 4] {
    f.corners(0.0).map(|p| flat(p, view))
}

/// `handles`: a handle on each edge the view can drag, at its middle.
pub fn handles(f: &Frame, view: ViewKind) -> Vec<(HandleId, [f64; 2])> {
    let mut out = Vec::new();
    for axis in 0..2 {
        let [u, v] = flat(f.axes[axis], view);
        if det::hypot(u, v) < MIN_ON_SCREEN {
            continue;
        }
        for sign in [1.0, -1.0] {
            let p = f.centre + f.axes[axis] * (sign * f.size[axis] * 0.5);
            out.push((HandleId { axis, sign }, flat(p, view)));
        }
    }
    out
}

/// `handle_at`: the nearest handle within `radius` of `p`.
pub fn handle_at(f: &Frame, view: ViewKind, p: [f64; 2], radius: f64) -> Option<HandleId> {
    let mut best: Option<(f64, HandleId)> = None;
    for (id, at) in handles(f, view) {
        let d = det::hypot(at[0] - p[0], at[1] - p[1]);
        if d <= radius && best.is_none_or(|(b, _)| d < b) {
            best = Some((d, id));
        }
    }
    best.map(|(_, id)| id)
}

/// `resize`: the `(pos, width, height)` of a decal at `pos` with one edge
/// dragged to `cursor`, the opposite one staying put. `grid` snaps the moved
/// edge; `aspect` scales the other side with it.
pub fn resize(
    f: &Frame,
    id: HandleId,
    cursor: [f64; 2],
    view: ViewKind,
    grid: Option<f64>,
    aspect: bool,
) -> Option<(DVec3, f64, f64)> {
    let HandleId { axis: k, sign } = id;
    let axis = f.axes[k];
    let [fu, fv] = flat(axis, view);
    let flat_sq = fu * fu + fv * fv;
    if flat_sq < MIN_ON_SCREEN * MIN_ON_SCREEN {
        return None;
    }
    let fixed = f.centre - axis * (sign * f.size[k] * 0.5);
    let from = flat(fixed, view);
    let mut reach = ((cursor[0] - from[0]) * fu + (cursor[1] - from[1]) * fv) / flat_sq * sign;
    let mut minimum = MIN_SIDE;
    if let Some(grid) = grid.filter(|g| *g > 0.0) {
        minimum = grid;
        let snap = |v: f64| (v / grid).round_ties_even() * grid;
        let a = [axis.x, axis.y, axis.z];
        let from = [fixed.x, fixed.y, fixed.z];
        match (0..3).find(|&w| (a[w].abs() - 1.0).abs() <= 1e-4) {
            // The moved edge onto a grid line of the world axis it is on.
            Some(w) => {
                let along = a[w].signum() * sign;
                reach = (snap(from[w] + along * reach) - from[w]) * along;
            }
            None => reach = snap(reach),
        }
    }
    let side = reach.max(minimum);
    let other = f.size[1 - k];
    let other = if aspect {
        other * side / f.size[k]
    } else {
        other
    };
    let pos = fixed + axis * (sign * side * 0.5);
    Some(if k == 0 {
        (pos, side, other)
    } else {
        (pos, other, side)
    })
}

// -- where the cursor is ------------------------------------------------------

/// Whether the 3D view draws a solid surface for the brush in row `r`:
/// volumes, clip, glass and hidden brushes are looked through.
fn has_surface(world: &World, r: usize) -> bool {
    let rec = &world.brushes.records[r];
    !(world.brushes.is_parked(r)
        || py::truthy(rec, "hidden")
        || py::truthy(rec, "is_trigger")
        || kinds::is_water_or_fog(rec)
        || kinds::is_gravity_volume(rec)
        || faces::is_clip(rec)
        || rec.get("shader").and_then(Value::as_str) == Some("Glass"))
}

/// Where a world ray meets one brush: how far (in lengths of `d`), and the
/// way it faces there.
fn surface_hit(rec: &Map, o: DVec3, d: DVec3) -> Option<(f64, DVec3)> {
    if is_curve(rec) {
        return world_hit(rec, o, d, true);
    }
    if brush_has_geometry(rec) {
        let c = get_convex(rec, &Solve).filter(|c| c.is_valid())?;
        return ray_convex_face(&c, o, d, 1e-6, true).map(|(t, f)| (t, c.face(f).normal));
    }
    let b = world_box(rec, &Solve, None);
    ray_box_entry(&b, o, d, 1e-6).map(|t| {
        let n = match box_face(o, d, t, &b) {
            "east" => [1.0, 0.0, 0.0],
            "west" => [-1.0, 0.0, 0.0],
            "top" => [0.0, 1.0, 0.0],
            "down" => [0.0, -1.0, 0.0],
            "north" => [0.0, 0.0, 1.0],
            _ => [0.0, 0.0, -1.0],
        };
        (t, DVec3::new(n[0], n[1], n[2]))
    })
}

/// The brush surface a world ray meets first: how far (in lengths of `d`),
/// and the way it faces. What has none ([`has_surface`]) is looked through.
/// (Python reads its depth buffer; the app adds the terrain and the models.)
/// Solves every brush: the app asks [`brush_surface_indexed`].
pub fn brush_surface(
    world: &World,
    o: DVec3,
    d: DVec3,
    skip: impl Fn(ObjectRef) -> bool,
) -> Option<(f64, DVec3)> {
    let mut best: Option<(f64, DVec3)> = None;
    for (r, rec) in world.brushes.records.iter().enumerate() {
        if !has_surface(world, r) || skip(ObjectRef::Brush(world.brushes.handle(r))) {
            continue;
        }
        if let Some((t, n)) = surface_hit(rec, o, d) {
            if best.is_none_or(|(b, _)| t < b) {
                best = Some((t, n));
            }
        }
    }
    best
}

/// [`brush_surface`] through the bounds index (the same answer): the ray
/// goes from cell to cell and stops where it has met something, and only a
/// brush whose bounds it meets is solved.
pub fn brush_surface_indexed(
    world: &World,
    idx: &mut BoundsIndex,
    o: DVec3,
    d: DVec3,
    skip: impl Fn(ObjectRef) -> bool,
) -> Option<(f64, DVec3)> {
    // (Of two as near, the earlier brush's.)
    let mut best: Option<(f64, usize, DVec3)> = None;
    idx.along(o, d, |slot, (lo, hi)| {
        let Some(r) = world.brushes.slot_row(slot) else {
            return best.map(|b| b.0);
        };
        if ray_meets_box(o, d, lo, hi, 0.01)
            && has_surface(world, r)
            && !skip(ObjectRef::Brush(world.brushes.handle(r)))
        {
            if let Some((t, n)) = surface_hit(&world.brushes.records[r], o, d) {
                if best.is_none_or(|(b, row, _)| t < b || (t == b && r < row)) {
                    best = Some((t, r, n));
                }
            }
        }
        best.map(|b| b.0)
    });
    best.map(|(t, _, n)| (t, n))
}
