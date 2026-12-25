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

use crate::bounds::BoundsIndex;
use crate::gizmo::Camera;
use crate::grid::ViewKind;
use crate::marks::Shapes;
use fio_geometry::brush::{brush_has_geometry, get_convex, is_curve, Solve};
use fio_geometry::convex::ray_convex_face;
use fio_geometry::patch::FACE_KEY;
use fio_geometry::patch_mesh::{mesh_of, wire_grid, world_hit};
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
/// A curve is a surface, met where it is drawn and from either side: never
/// "inside", and a click through an arch's opening does not take the arch.
pub fn brush_ray_entry(rec: &fio_json::Map, o: DVec3, d: DVec3) -> Option<f64> {
    if is_curve(rec) {
        return world_hit(rec, o, d, false).map(|h| h.0);
    }
    if brush_has_geometry(rec) {
        let c = get_convex(rec, &Solve)?;
        if !c.is_valid() {
            return None;
        }
        return ray_convex_face(&c, o, d, 1e-6, true).map(|(t, _)| t);
    }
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

/// The nearest object along a world ray (`d` need not be unit length);
/// those `skip` names (the view filters) are passed over, as is what a
/// streamed map has switched off and the 3D view does not draw.
pub fn pick_ray(
    world: &World,
    o: DVec3,
    d: DVec3,
    skip: impl Fn(ObjectRef) -> bool,
) -> Option<(ObjectRef, f64)> {
    let mut best: Option<(ObjectRef, f64)> = None;
    let mut consider = |obj: ObjectRef, t: f64| {
        if best.is_none_or(|(_, bt)| t < bt) {
            best = Some((obj, t));
        }
    };
    for (r, rec) in world.brushes.records.iter().enumerate() {
        if hidden_brush(rec)
            || world.brushes.is_parked(r)
            || skip(ObjectRef::Brush(world.brushes.handle(r)))
        {
            continue;
        }
        if let Some(t) = brush_ray_entry(rec, o, d) {
            consider(ObjectRef::Brush(world.brushes.handle(r)), t);
        }
    }
    for r in 0..world.things.len() {
        if hidden_thing(world, r)
            || world.things.is_parked(r)
            || skip(ObjectRef::Thing(world.things.handle(r)))
        {
            continue;
        }
        if let Some(t) = crate::marks::hit_3d(world, r, o, d, None) {
            consider(ObjectRef::Thing(world.things.handle(r)), t);
        }
    }
    best
}

/// `_box_face`: the face of a plain box brush (`[cx, cy, cz, hx, hy, hz]`)
/// a ray enters at distance `t`.
pub fn box_face(o: DVec3, d: DVec3, t: f64, b: &[f64; 6]) -> &'static str {
    let p = [o.x + d.x * t, o.y + d.y * t, o.z + d.z * t];
    let local = [p[0] - b[0], p[1] - b[1], p[2] - b[2]];
    let rel: Vec<f64> = (0..3)
        .map(|i| {
            if b[i + 3] != 0.0 {
                local[i].abs() / (2.0 * b[i + 3])
            } else {
                0.0
            }
        })
        .collect();
    if rel[0] > rel[1] && rel[0] > rel[2] {
        return if local[0] > 0.0 { "east" } else { "west" };
    }
    if rel[1] > rel[0] && rel[1] > rel[2] {
        return if local[1] > 0.0 { "top" } else { "down" };
    }
    if local[2] > 0.0 {
        "north"
    } else {
        "south"
    }
}

/// `get_brush_face_at_coords`: `(brush, face key)` of the surface a ray
/// first enters (a brush the ray starts inside is looked through), the
/// nearest hit, a tie going to the earlier brush. A curve's one face is its
/// surface. Hidden brushes and those `skip` names (the view filters) are
/// passed over.
pub fn pick_face(
    world: &World,
    o: DVec3,
    d: DVec3,
    skip: impl Fn(ObjectRef) -> bool,
) -> Option<(fio_world::Handle, String)> {
    let mut best: Option<(f64, fio_world::Handle, String)> = None;
    for r in 0..world.brushes.len() {
        let h = world.brushes.handle(r);
        if world.brushes.hidden(r) || skip(ObjectRef::Brush(h)) {
            continue;
        }
        if let Some((t, key)) = face_hit(&world.brushes.records[r], o, d) {
            if best.as_ref().is_none_or(|(bt, _, _)| t < *bt) {
                best = Some((t, h, key));
            }
        }
    }
    best.map(|(_, h, k)| (h, k))
}

/// Where a ray enters one brush, and by which face.
fn face_hit(rec: &fio_json::Map, o: DVec3, d: DVec3) -> Option<(f64, String)> {
    if is_curve(rec) {
        return world_hit(rec, o, d, false).map(|h| (h.0, FACE_KEY.to_string()));
    }
    if brush_has_geometry(rec) {
        let c = get_convex(rec, &Solve).filter(|c| c.is_valid())?;
        return ray_convex_face(&c, o, d, 1e-6, true).map(|(t, f)| (t, c.face(f).key()));
    }
    let b = world_box(rec, &Solve, None);
    ray_box_entry(&b, o, d, 1e-6).map(|t| (t, box_face(o, d, t, &b).to_string()))
}

/// [`pick_face`] through the bounds index (the same answer): only along the
/// ray, and no further than what it has met.
pub fn pick_face_indexed(
    world: &World,
    idx: &mut BoundsIndex,
    o: DVec3,
    d: DVec3,
    skip: impl Fn(ObjectRef) -> bool,
) -> Option<(fio_world::Handle, String)> {
    let mut best: Option<(f64, usize, String)> = None;
    idx.along(o, d, |slot, (lo, hi)| {
        let row = world.brushes.slot_row(slot);
        let seen = row.filter(|&r| {
            ray_meets_box(o, d, lo, hi, 0.01)
                && !world.brushes.hidden(r)
                && !skip(ObjectRef::Brush(world.brushes.handle(r)))
        });
        let hit = seen.and_then(|r| Some((r, face_hit(&world.brushes.records[r], o, d)?)));
        if let Some((r, (t, key))) = hit {
            let nearer = |b: &(f64, usize, String)| t < b.0 || (t == b.0 && r < b.1);
            if best.as_ref().is_none_or(nearer) {
                best = Some((t, r, key));
            }
        }
        best.as_ref().map(|b| b.0)
    });
    best.map(|(_, r, k)| (world.brushes.handle(r), k))
}

/// The triangles' corners of a brush's face `key` in the world
/// (`face_highlight_triangles`): a curve's drawn surface, else a fan.
pub fn face_triangles(rec: &fio_json::Map, key: &str) -> Vec<DVec3> {
    if is_curve(rec) {
        let Some(m) = mesh_of(rec) else {
            return Vec::new();
        };
        let at = fio_geometry::py::pos_of(rec);
        return m
            .triangles()
            .flatten()
            .map(|i| m.positions[i as usize] + at)
            .collect();
    }
    let ring = face_outline(rec, key);
    (2..ring.len())
        .flat_map(|i| [ring[0], ring[i - 1], ring[i]])
        .collect()
}

/// The corners of a brush's face `key` in the world (Face Mode's outline):
/// a convex face's ring, a box side's four corners. Empty when it has none.
/// A curve's is the edge of its surface.
pub fn face_outline(rec: &fio_json::Map, key: &str) -> Vec<DVec3> {
    if is_curve(rec) {
        let Some((rows, cols, p)) = wire_grid(rec) else {
            return Vec::new();
        };
        let (last_row, last_col) = ((rows - 1) * cols, cols - 1);
        let edge = (0..last_col)
            .chain((0..rows - 1).map(|r| r * cols + last_col))
            .chain((1..cols).rev().map(|c| last_row + c))
            .chain((1..rows).rev().map(|r| r * cols));
        return edge.map(|i| p[i]).collect();
    }
    if brush_has_geometry(rec) {
        let Some(c) = get_convex(rec, &Solve) else {
            return Vec::new();
        };
        if !c.is_valid() {
            return Vec::new();
        }
        return c
            .faces()
            .find(|f| f.key() == key)
            .map(|f| {
                f.indices
                    .iter()
                    .map(|&i| c.mesh.verts[i as usize])
                    .collect()
            })
            .unwrap_or_default();
    }
    let b = world_box(rec, &Solve, None);
    let (lo, hi) = (
        [b[0] - b[3], b[1] - b[4], b[2] - b[5]],
        [b[0] + b[3], b[1] + b[4], b[2] + b[5]],
    );
    let p = |x: f64, y: f64, z: f64| DVec3::new(x, y, z);
    match key {
        "east" => vec![
            p(hi[0], lo[1], lo[2]),
            p(hi[0], hi[1], lo[2]),
            p(hi[0], hi[1], hi[2]),
            p(hi[0], lo[1], hi[2]),
        ],
        "west" => vec![
            p(lo[0], lo[1], lo[2]),
            p(lo[0], lo[1], hi[2]),
            p(lo[0], hi[1], hi[2]),
            p(lo[0], hi[1], lo[2]),
        ],
        "top" => vec![
            p(lo[0], hi[1], lo[2]),
            p(lo[0], hi[1], hi[2]),
            p(hi[0], hi[1], hi[2]),
            p(hi[0], hi[1], lo[2]),
        ],
        "down" => vec![
            p(lo[0], lo[1], lo[2]),
            p(hi[0], lo[1], lo[2]),
            p(hi[0], lo[1], hi[2]),
            p(lo[0], lo[1], hi[2]),
        ],
        "north" => vec![
            p(lo[0], lo[1], hi[2]),
            p(hi[0], lo[1], hi[2]),
            p(hi[0], hi[1], hi[2]),
            p(lo[0], hi[1], hi[2]),
        ],
        "south" => vec![
            p(lo[0], lo[1], lo[2]),
            p(lo[0], hi[1], lo[2]),
            p(hi[0], hi[1], lo[2]),
            p(hi[0], lo[1], lo[2]),
        ],
        _ => Vec::new(),
    }
}

/// A brush's derived world bounds `[lo, hi]`.
pub fn brush_bounds(rec: &fio_json::Map) -> ([f64; 3], [f64; 3]) {
    brush_bounds_at(rec, None)
}

/// [`brush_bounds`] of a brush a mover has moved.
pub fn brush_bounds_at(
    rec: &fio_json::Map,
    at: Option<&fio_geometry::placement::Runtime>,
) -> ([f64; 3], [f64; 3]) {
    let b = world_bounds(rec, &Solve, at);
    ([b[0], b[1], b[2]], [b[3], b[4], b[5]])
}

/// 2D candidates under `p` (view axes): entities within `tol` (world units:
/// the screen square's half size over the zoom), last first; then brushes
/// whose bounds contain `p`, last first.
pub fn candidates_2d(
    world: &World,
    shapes: &Shapes,
    view: ViewKind,
    p: [f64; 2],
    tol: f64,
) -> Vec<ObjectRef> {
    let (i1, i2) = view.axes();
    let mut out = Vec::new();
    for r in (0..world.things.len()).rev() {
        if world.things.props[r]
            .get("hidden")
            .is_some_and(Value::truthy)
        {
            continue;
        }
        if thing_hit_2d(world, shapes, r, view, p, tol) {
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

/// Does the forward ray `o + t d` (t >= 0) meet the box `[lo, hi]` grown by
/// `pad`? A conservative broad phase for [`pick_ray_indexed`].
pub fn ray_meets_box(o: DVec3, d: DVec3, lo: [f64; 3], hi: [f64; 3], pad: f64) -> bool {
    let (mut t0, mut t1) = (0.0f64, f64::INFINITY);
    for k in 0..3 {
        let (a, b) = (lo[k] - pad, hi[k] + pad);
        if d[k] == 0.0 {
            if o[k] < a || o[k] > b {
                return false;
            }
            continue;
        }
        let inv = 1.0 / d[k];
        let (mut ta, mut tb) = ((a - o[k]) * inv, (b - o[k]) * inv);
        if ta > tb {
            std::mem::swap(&mut ta, &mut tb);
        }
        t0 = t0.max(ta);
        t1 = t1.min(tb);
        if t0 > t1 {
            return false;
        }
    }
    true
}

/// The 2D view's light-volume pick sizes, in pixels (`View2D`
/// `LIGHT_SOURCE_MARKER_PIXELS`, `LIGHT_VOLUME_PICK_PIXELS`).
const LIGHT_SOURCE_MARKER_PX: f64 = 12.0;
const LIGHT_VOLUME_PICK_PX: f64 = 6.0;
/// The entity square's half side in pixels (`hit_half`); `tol` is this in
/// world units, so one pixel is `tol / THING_HALF_PX`.
const THING_HALF_PX: f64 = 12.0;

fn vec3_prop(props: &fio_json::Map, key: &str, default: [f64; 3]) -> [f64; 3] {
    // `LightVolume._vec3`: three finite numbers, else the default.
    match props.get(key) {
        Some(Value::Array(a)) if a.len() >= 3 => {
            let v: Option<Vec<f64>> = a[..3].iter().map(Value::as_f64).collect();
            match v {
                Some(v) if v.iter().all(|x| x.is_finite()) => [v[0], v[1], v[2]],
                _ => default,
            }
        }
        _ => default,
    }
}

/// `LightVolume.get_bounds()`: each extent at least MIN_SIZE (8).
pub fn light_volume_box(pos: [f64; 3], props: &fio_json::Map) -> ([f64; 3], [f64; 3]) {
    let size = vec3_prop(props, "volume_size", [256.0; 3]).map(|v| v.abs().max(8.0));
    (
        std::array::from_fn(|k| pos[k] - size[k] / 2.0),
        std::array::from_fn(|k| pos[k] + size[k] / 2.0),
    )
}

/// The cosine and sine a LightVolume's box is turned by about the vertical
/// (its `rotation`'s yaw; Rust only).
fn light_volume_turn(props: &fio_json::Map) -> [f64; 2] {
    match vec3_prop(props, "rotation", [0.0; 3])[1] % 360.0 {
        0.0 => [1.0, 0.0],
        yaw => {
            let (s, c) = fio_math::det::sin_cos(yaw.to_radians());
            [c, s]
        }
    }
}

/// A place about a LightVolume's middle, given along its box's own sides, in
/// the world.
pub fn light_volume_place(p: [f64; 3], props: &fio_json::Map) -> [f64; 3] {
    let [c, s] = light_volume_turn(props);
    [p[0] * c + p[2] * s, p[1], p[2] * c - p[0] * s]
}

/// The world box round a LightVolume: its own, unless that is turned.
pub fn light_volume_bounds(pos: [f64; 3], props: &fio_json::Map) -> ([f64; 3], [f64; 3]) {
    let [c, s] = light_volume_turn(props).map(f64::abs);
    let (lo, hi) = light_volume_box(pos, props);
    if s == 0.0 {
        return (lo, hi);
    }
    let h: [f64; 3] = std::array::from_fn(|k| (hi[k] - lo[k]) / 2.0);
    let h = [h[0] * c + h[2] * s, h[1], h[0] * s + h[2] * c];
    (
        std::array::from_fn(|k| pos[k] - h[k]),
        std::array::from_fn(|k| pos[k] + h[k]),
    )
}

/// A LightVolume's box as a 2D view has it: from above along its own sides,
/// from the front or the side the world box round it.
#[derive(Clone, Copy, Debug)]
pub struct VolumeRect {
    pub lo: [f64; 2],
    pub hi: [f64; 2],
    about: [f64; 2],
    turn: [f64; 2],
    /// Its left and right can be moved: they are its own sides.
    pub own: bool,
}

impl VolumeRect {
    pub fn new(pos: [f64; 3], props: &fio_json::Map, view: ViewKind) -> VolumeRect {
        let (i1, i2) = view.axes();
        let turn = light_volume_turn(props);
        let above = view == ViewKind::Top;
        let (lo, hi) = match above {
            true => light_volume_box(pos, props),
            false => light_volume_bounds(pos, props),
        };
        VolumeRect {
            lo: [lo[i1], lo[i2]],
            hi: [hi[i1], hi[i2]],
            about: [pos[i1], pos[i2]],
            turn: if above { turn } else { [1.0, 0.0] },
            own: above || turn[1] == 0.0,
        }
    }

    pub fn turned(&self) -> bool {
        self.turn[1] != 0.0
    }

    /// A point of the view, as the box has it, and one of the box, in the
    /// view: the same unless it is turned.
    pub fn within(&self, p: [f64; 2]) -> [f64; 2] {
        self.spun(p, -self.turn[1])
    }

    pub fn in_view(&self, p: [f64; 2]) -> [f64; 2] {
        self.spun(p, self.turn[1])
    }

    fn spun(&self, p: [f64; 2], s: f64) -> [f64; 2] {
        if s == 0.0 {
            return p;
        }
        let (c, a) = (self.turn[0], self.about);
        let (x, z) = (p[0] - a[0], p[1] - a[1]);
        [a[0] + x * c + z * s, a[1] + z * c - x * s]
    }
}

/// `LightVolume.get_source_position()`.
pub fn light_volume_source(pos: [f64; 3], props: &fio_json::Map) -> [f64; 3] {
    let off = vec3_prop(props, "source_offset", [0.0; 3]);
    std::array::from_fn(|k| pos[k] + off[k])
}

/// Whether a 2D click at `p` (view axes `ax`) hits entity row `r`.
/// A LightVolume is hit by its box outline or its light source, never its
/// inside (`View2D._light_volume_hit_test`), so a brush within the box
/// stays clickable; anything else by what it shows (`marks`).
fn thing_hit_2d(
    world: &World,
    shapes: &Shapes,
    r: usize,
    view: ViewKind,
    p: [f64; 2],
    tol: f64,
) -> bool {
    let (i1, i2) = view.axes();
    let q = world.things.pos[r];
    let px = tol / THING_HALF_PX;
    if &*world.things.kind[r] != "lightvolume" {
        return crate::marks::hit_2d(world, shapes, r, view, p, px);
    }
    let props = &world.things.props[r];
    let src = light_volume_source(q.into(), props);
    let src = [src[i1], src[i2]];
    let marker = LIGHT_SOURCE_MARKER_PX * 0.75 * px;
    if (src[0] - p[0]).abs() <= marker && (src[1] - p[1]).abs() <= marker {
        return true;
    }
    let rect = VolumeRect::new(q.into(), props, view);
    let ([u0, v0], [u1, v1], p) = (rect.lo, rect.hi, rect.within(p));
    let pad = LIGHT_VOLUME_PICK_PX * px;
    let within = |lo: f64, hi: f64, x: f64| lo <= x && x <= hi;
    let outer = within(u0 - pad, u1 + pad, p[0]) && within(v0 - pad, v1 + pad, p[1]);
    let inner_valid = u1 - u0 > 2.0 * pad && v1 - v0 > 2.0 * pad;
    let inner = inner_valid && within(u0 + pad, u1 - pad, p[0]) && within(v0 + pad, v1 - pad, p[1]);
    outer && !inner
}

/// [`pick_ray`] with a bounds broad phase: a brush whose cached bounds the
/// ray misses cannot be entered, so its shape is not solved. Same result, but
/// for a section, which gives way to anything else.
/// `skip` leaves objects out of the search itself (the view filters), so
/// an object behind a filtered one is still found.
pub fn pick_ray_indexed(
    world: &World,
    idx: &mut BoundsIndex,
    o: DVec3,
    d: DVec3,
    skip: impl Fn(ObjectRef) -> bool,
) -> Option<(ObjectRef, f64)> {
    let mut best: Option<(ObjectRef, f64)> = None;
    ray_hits(world, idx, o, d, None, skip, |obj, t| {
        if best.is_none_or(|b| goes_first(world, (obj, t), b)) {
            best = Some((obj, t));
        }
    });
    best
}

/// Whether `o` is a section's box: it lies round a part of the map, so a
/// click means what is in it, and the box only where there is nothing else.
fn is_section(world: &World, o: ObjectRef) -> bool {
    use fio_world::store::brush_flags::SECTION;
    let b = &world.brushes;
    match o {
        ObjectRef::Brush(h) if b.sections() > 0 => {
            b.row(h).is_some_and(|r| b.flags[r] & SECTION != 0)
        }
        _ => false,
    }
}

/// Whether a click takes the hit `a` rather than `b`: the nearer, a
/// section's box after all the rest.
pub fn goes_first(world: &World, a: (ObjectRef, f64), b: (ObjectRef, f64)) -> bool {
    match (is_section(world, a.0), is_section(world, b.0)) {
        (x, y) if x != y => y,
        _ => a.1 < b.1,
    }
}

/// Everything a click in the 3D view goes through, nearest first, then the
/// brushes the eye is inside: what Alt+click walks (`get_object_at_3d` with
/// `cycle`).
pub fn drill_ray(
    world: &World,
    idx: &mut BoundsIndex,
    o: DVec3,
    d: DVec3,
    eye: Option<(&Camera, [f64; 2])>,
    skip: impl Fn(ObjectRef) -> bool,
) -> Vec<ObjectRef> {
    let mut hits = Vec::new();
    let around = ray_hits(world, idx, o, d, eye, skip, |obj, t| hits.push((t, obj)));
    hits.sort_by(|a, b| a.0.total_cmp(&b.0));
    // (Stable: the nearest first still.)
    hits.sort_by_key(|h| is_section(world, h.1));
    hits.into_iter().map(|(_, o)| o).chain(around).collect()
}

/// Every hit of a ray, in row order, brushes first; the brushes it starts
/// inside are returned.
pub fn ray_hits(
    world: &World,
    idx: &mut BoundsIndex,
    o: DVec3,
    d: DVec3,
    eye: Option<(&Camera, [f64; 2])>,
    skip: impl Fn(ObjectRef) -> bool,
    mut hit: impl FnMut(ObjectRef, f64),
) -> Vec<ObjectRef> {
    let mut around = Vec::new();
    // Those whose bounds the ray meets, by row.
    let mut near: Vec<(usize, bool)> = Vec::new();
    idx.along(o, d, |slot, (lo, hi)| {
        if let Some(r) = world.brushes.slot_row(slot) {
            if ray_meets_box(o, d, lo, hi, 0.01) {
                near.push((r, (0..3).all(|k| lo[k] <= o[k] && o[k] <= hi[k])));
            }
        }
        None
    });
    near.sort_unstable();
    for (r, inside) in near {
        let h = world.brushes.handle(r);
        let gone = world.brushes.hidden_itself(r) || world.brushes.locked(r);
        if gone || world.brushes.is_parked(r) || skip(ObjectRef::Brush(h)) {
            continue;
        }
        let rec = &world.brushes.records[r];
        if let Some(t) = brush_ray_entry(rec, o, d) {
            hit(ObjectRef::Brush(h), t);
        } else if inside && !is_curve(rec) && holds(rec, o) {
            around.push(ObjectRef::Brush(h));
        }
    }
    for r in 0..world.things.len() {
        // (Its sphere first, for all but the two kinds with a shape.)
        let plain = !matches!(&*world.things.kind[r], "lightvolume" | "playerstart");
        if plain && ray_sphere(o, d, world.things.pos[r], THING_PICK_RADIUS).is_none() {
            continue;
        }
        let h = world.things.handle(r);
        let gone = world.things.hidden_itself(r) || world.things.locked(r);
        if gone || world.things.is_parked(r) || skip(ObjectRef::Thing(h)) {
            continue;
        }
        if let Some(t) = crate::marks::hit_3d(world, r, o, d, eye) {
            hit(ObjectRef::Thing(h), t);
        }
    }
    around
}

/// Whether a point within a brush's bounds is inside its shape.
fn holds(rec: &fio_json::Map, p: DVec3) -> bool {
    if !brush_has_geometry(rec) {
        return true;
    }
    get_convex(rec, &Solve).is_some_and(|c| {
        c.is_valid()
            && c.faces()
                .all(|f| (p - c.mesh.verts[f.indices[0] as usize]).dot(f.normal) <= 1e-6)
    })
}

/// [`candidates_2d`] through the bounds index (same candidates, same order,
/// but for the sections, which come last).
pub fn candidates_2d_indexed(
    world: &World,
    shapes: &Shapes,
    idx: &mut BoundsIndex,
    view: ViewKind,
    p: [f64; 2],
    tol: f64,
    skip: impl Fn(ObjectRef) -> bool,
) -> Vec<ObjectRef> {
    let (i1, i2) = view.axes();
    let mut out = Vec::new();
    let px = tol / THING_HALF_PX;
    for (r, q) in world.things.pos.iter().enumerate().rev() {
        let h = world.things.handle(r);
        if idx.may_hit(h.slot, [p[0] - q[i1], p[1] - q[i2]], px)
            && !world.things.hidden_itself(r)
            && !skip(ObjectRef::Thing(h))
            && thing_hit_2d(world, shapes, r, view, p, tol)
        {
            out.push(ObjectRef::Thing(h));
        }
    }
    for r in idx.query_rows(world, view, p, p).into_iter().rev() {
        let h = world.brushes.handle(r);
        if world.brushes.hidden_itself(r) || skip(ObjectRef::Brush(h)) {
            continue;
        }
        let bounds = idx.bounds(h);
        let (lo, hi) = bounds.unwrap_or_else(|| brush_bounds(&world.brushes.records[r]));
        if lo[i1] <= p[0] && p[0] <= hi[i1] && lo[i2] <= p[1] && p[1] <= hi[i2] {
            out.push(ObjectRef::Brush(h));
        }
    }
    out.sort_by_key(|&o| is_section(world, o));
    out
}

/// [`objects_in_rect`] through the bounds index (same objects, same order).
pub fn objects_in_rect_indexed(
    world: &World,
    idx: &mut BoundsIndex,
    view: ViewKind,
    a: [f64; 2],
    b: [f64; 2],
    enclosed: bool,
    skip: impl Fn(ObjectRef) -> bool,
) -> Vec<ObjectRef> {
    let (i1, i2) = view.axes();
    let (x0, x1) = (a[0].min(b[0]), a[0].max(b[0]));
    let (y0, y1) = (a[1].min(b[1]), a[1].max(b[1]));
    let mut out = Vec::new();
    for r in idx.query_rows(world, view, a, b) {
        let h = world.brushes.handle(r);
        if world.brushes.hidden_itself(r) || skip(ObjectRef::Brush(h)) {
            continue;
        }
        let bounds = idx.bounds(h);
        let (lo, hi) = bounds.unwrap_or_else(|| brush_bounds(&world.brushes.records[r]));
        let hit = if enclosed {
            lo[i1] >= x0 && hi[i1] <= x1 && lo[i2] >= y0 && hi[i2] <= y1
        } else {
            hi[i1] > x0 && lo[i1] < x1 && hi[i2] > y0 && lo[i2] < y1
        };
        if hit {
            out.push(ObjectRef::Brush(h));
        }
    }
    for (r, q) in world.things.pos.iter().enumerate() {
        if q[i1] >= x0
            && q[i1] <= x1
            && q[i2] >= y0
            && q[i2] <= y1
            && !world.things.hidden_itself(r)
        {
            let o = ObjectRef::Thing(world.things.handle(r));
            if !skip(o) {
                out.push(o);
            }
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
