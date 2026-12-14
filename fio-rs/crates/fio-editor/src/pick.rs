//! Picking: which object is under the cursor.
//!
//! 3D (`engine/view_picking.py::get_object_at_3d`): a ray from the editor
//! camera; a brush answers with the distance at which the ray *enters* it
//! (a brush the ray starts inside is passed through), an entity with a
//! sphere of radius 32 about its `pos`; the nearest wins. Hidden and locked
//! objects are skipped.
//!
//! 2D (`View2D.get_object_at`): candidates are the entities (last first)
//! within a small screen square, then the brushes (last first) whose bounds
//! contain the point; a plain click takes the first.

use crate::grid::ViewKind;
use fio_geometry::brush::{brush_has_geometry, get_convex, is_curve, Solve};
use fio_geometry::convex::ray_convex_face;
use fio_geometry::placement::{ray_box_entry, world_bounds, world_box};
use fio_json::Value;
use fio_math::DVec3;
use fio_world::{ObjectRef, World};

/// Python's entity pick sphere.
pub const THING_PICK_RADIUS: f64 = 32.0;

fn hidden_brush(rec: &fio_json::Map) -> bool {
    rec.get("hidden").is_some_and(Value::truthy) || rec.get("lock").is_some_and(Value::truthy)
}

fn hidden_thing(world: &World, r: usize) -> bool {
    let p = &world.things.props[r];
    p.get("hidden").is_some_and(Value::truthy) || p.get("lock").is_some_and(Value::truthy)
}

/// `_brush_ray_entry`: entry distance, or `None` (missed, or started inside).
pub fn brush_ray_entry(rec: &fio_json::Map, o: DVec3, d: DVec3) -> Option<f64> {
    if brush_has_geometry(rec) && !is_curve(rec) {
        let c = get_convex(rec, &Solve)?;
        if !c.is_valid() {
            return None;
        }
        return ray_convex_face(&c, o, d, 1e-6, true).map(|(t, _)| t);
    }
    // A box (or a curve, by its bounds).
    ray_box_entry(&world_box(rec, &Solve, None), o, d, 1e-6)
}

/// Ray against a sphere: the front root, `t > 0`.
pub fn ray_sphere(o: DVec3, d: DVec3, c: DVec3, r: f64) -> Option<f64> {
    let oc = o - c;
    let a = d.dot(d);
    let b = 2.0 * oc.dot(d);
    let cc = oc.dot(oc) - r * r;
    let disc = b * b - 4.0 * a * cc;
    if disc < 0.0 || a == 0.0 {
        return None;
    }
    let t = (-b - disc.sqrt()) / (2.0 * a);
    (t > 0.0).then_some(t)
}

/// The nearest object along a world ray (`d` need not be unit length).
pub fn pick_ray(world: &World, o: DVec3, d: DVec3) -> Option<(ObjectRef, f64)> {
    let mut best: Option<(ObjectRef, f64)> = None;
    let mut consider = |obj: ObjectRef, t: f64| {
        if best.is_none_or(|(_, bt)| t < bt) {
            best = Some((obj, t));
        }
    };
    for (r, rec) in world.brushes.records.iter().enumerate() {
        if hidden_brush(rec) {
            continue;
        }
        if let Some(t) = brush_ray_entry(rec, o, d) {
            consider(ObjectRef::Brush(world.brushes.handle(r)), t);
        }
    }
    for r in 0..world.things.len() {
        if hidden_thing(world, r) {
            continue;
        }
        if let Some(t) = ray_sphere(o, d, world.things.pos[r], THING_PICK_RADIUS) {
            consider(ObjectRef::Thing(world.things.handle(r)), t);
        }
    }
    best
}

/// A brush's derived world bounds `[lo, hi]`.
pub fn brush_bounds(rec: &fio_json::Map) -> ([f64; 3], [f64; 3]) {
    let b = world_bounds(rec, &Solve, None);
    ([b[0], b[1], b[2]], [b[3], b[4], b[5]])
}

/// 2D candidates under `p` (view axes): entities within `tol` (world units:
/// the screen square's half size over the zoom), last first; then brushes
/// whose bounds contain `p`, last first.
pub fn candidates_2d(world: &World, view: ViewKind, p: [f64; 2], tol: f64) -> Vec<ObjectRef> {
    let (i1, i2) = view.axes();
    let mut out = Vec::new();
    for r in (0..world.things.len()).rev() {
        if world.things.props[r]
            .get("hidden")
            .is_some_and(Value::truthy)
        {
            continue;
        }
        let q = world.things.pos[r];
        if (q[i1] - p[0]).abs() <= tol && (q[i2] - p[1]).abs() <= tol {
            out.push(ObjectRef::Thing(world.things.handle(r)));
        }
    }
    for r in (0..world.brushes.len()).rev() {
        let rec = &world.brushes.records[r];
        if rec.get("hidden").is_some_and(Value::truthy) {
            continue;
        }
        let (lo, hi) = brush_bounds(rec);
        if lo[i1] <= p[0] && p[0] <= hi[i1] && lo[i2] <= p[1] && p[1] <= hi[i2] {
            out.push(ObjectRef::Brush(world.brushes.handle(r)));
        }
    }
    out
}

/// `component_edit.cycle_pick`: the candidate after the current primary
/// (wrapping), or the first when the primary is not a candidate.
pub fn cycle_pick(candidates: &[ObjectRef], primary: Option<ObjectRef>) -> Option<ObjectRef> {
    let first = *candidates.first()?;
    let Some(p) = primary else { return Some(first) };
    match candidates.iter().position(|c| *c == p) {
        Some(i) => Some(candidates[(i + 1) % candidates.len()]),
        None => Some(first),
    }
}

/// `_objects_in_rect`: brushes whose bounds meet the box (`enclosed`: lie
/// inside it), then entities whose point lies inside, in row order.
pub fn objects_in_rect(
    world: &World,
    view: ViewKind,
    a: [f64; 2],
    b: [f64; 2],
    enclosed: bool,
) -> Vec<ObjectRef> {
    let (i1, i2) = view.axes();
    let (x0, x1) = (a[0].min(b[0]), a[0].max(b[0]));
    let (y0, y1) = (a[1].min(b[1]), a[1].max(b[1]));
    let mut out = Vec::new();
    for r in 0..world.brushes.len() {
        let rec = &world.brushes.records[r];
        if rec.get("hidden").is_some_and(Value::truthy) {
            continue;
        }
        let (lo, hi) = brush_bounds(rec);
        let hit = if enclosed {
            lo[i1] >= x0 && hi[i1] <= x1 && lo[i2] >= y0 && hi[i2] <= y1
        } else {
            // QRectF.intersects: a shared edge is not an intersection.
            hi[i1] > x0 && lo[i1] < x1 && hi[i2] > y0 && lo[i2] < y1
        };
        if hit {
            out.push(ObjectRef::Brush(world.brushes.handle(r)));
        }
    }
    for r in 0..world.things.len() {
        if world.things.props[r]
            .get("hidden")
            .is_some_and(Value::truthy)
        {
            continue;
        }
        let q = world.things.pos[r];
        if q[i1] >= x0 && q[i1] <= x1 && q[i2] >= y0 && q[i2] <= y1 {
            out.push(ObjectRef::Thing(world.things.handle(r)));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sphere_front_root() {
        let t = ray_sphere(
            DVec3::new(0.0, 0.0, -100.0),
            DVec3::new(0.0, 0.0, 1.0),
            DVec3::ZERO,
            32.0,
        )
        .unwrap();
        assert!((t - 68.0).abs() < 1e-9);
        assert!(ray_sphere(
            DVec3::new(0.0, 100.0, -100.0),
            DVec3::new(0.0, 0.0, 1.0),
            DVec3::ZERO,
            32.0
        )
        .is_none());
    }

    #[test]
    fn cycle_wraps() {
        use fio_world::Handle;
        let a = ObjectRef::Brush(Handle { slot: 0, gen: 0 });
        let b = ObjectRef::Brush(Handle { slot: 1, gen: 0 });
        assert_eq!(cycle_pick(&[a, b], Some(a)), Some(b));
        assert_eq!(cycle_pick(&[a, b], Some(b)), Some(a));
        assert_eq!(cycle_pick(&[a, b], None), Some(a));
    }
}
