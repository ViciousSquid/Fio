//! Where a brush is and what it covers (`engine/brush_placement.py`'s pure
//! geometry): authored / placed / world boxes and bounds, the spin rotation
//! rules, ray-box tests, collision frames, and the map-version layout
//! conversions.
//!
//! **Runtime transforms.** Python looks a mover's runtime transform up in
//! process-wide registries (`register_runtime`, `PREVIEW`, parked movers).
//! Here the caller passes it: every function that depends on one takes
//! `runtime: Option<&Runtime>`, and [`RuntimeSource`] /
//! [`runtime_of`] are the hook a world uses to resolve it. Only a dynamic
//! brush ([`is_dynamic`]) is ever asked about, as in Python.

use fio_math::det;
use std::collections::HashMap;

use fio_json::{Map, Value};
use fio_math::DVec3;

use crate::brush::{self, local_convex, Solver};
use crate::convex::{CollisionShape, ConvexGeometry};
use crate::planes::{plane_to_json, translate_planes};
use crate::py::{num, py_str, truthy, vec3, vval};

pub const DEFAULT_POS: [f64; 3] = [0.0, 0.0, 0.0];
pub const DEFAULT_SIZE: [f64; 3] = [64.0, 64.0, 64.0];
pub const DEFAULT_AXIS: [f64; 3] = [0.0, 1.0, 0.0];
/// An axis shorter than this does not rotate.
pub const MIN_AXIS: f64 = 0.001;
/// Map version whose angled brushes store local-frame planes.
pub const MAP_VERSION: i64 = 5;
/// Keys play used to write into authored records.
pub const PLAY_STATE_KEYS: [&str; 3] = ["original_pos", "_rot_angle", "rotation_yaw"];
/// Runtime-only keys Python caches on a brush here.
pub const RUNTIME_CACHE_KEYS: [&str; 3] = ["_collision_entry", "_collision_box", "_travel_filed"];

/// `(cx, cy, cz, hx, hy, hz)`.
pub type CentreHalf = [f64; 6];
/// `(lo_x, lo_y, lo_z, hi_x, hi_y, hi_z)`.
pub type Bounds = [f64; 6];
/// A 3x3 rotation, rows.
pub type Rot3 = [[f64; 3]; 3];

/// A runtime transform: the shape's centre now and its spin
/// (`(cx, cy, cz, ax, ay, az, angle_degrees)`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Runtime {
    pub centre: [f64; 3],
    pub axis: [f64; 3],
    pub angle: f64,
}

impl Runtime {
    pub fn moved(centre: [f64; 3]) -> Self {
        Runtime {
            centre,
            axis: DEFAULT_AXIS,
            angle: 0.0,
        }
    }
    pub fn spun(centre: [f64; 3], axis: [f64; 3], angle: f64) -> Self {
        Runtime {
            centre,
            axis,
            angle,
        }
    }
}

/// Answers "where is this dynamic brush now?".
pub trait RuntimeSource {
    fn runtime_of(&self, brush: &Map) -> Option<Runtime>;
}

/// `runtime_of(brush)`: the first source that knows a dynamic brush answers.
pub fn runtime_of(brush: &Map, sources: &[&dyn RuntimeSource]) -> Option<Runtime> {
    if !is_dynamic(brush) {
        return None;
    }
    sources.iter().find_map(|s| s.runtime_of(brush))
}

/// `RuntimeOverrides`: explicit transforms by brush `id` (Python keys by
/// object identity; a record's id is the Rust equivalent).
#[derive(Clone, Debug, Default)]
pub struct RuntimeOverrides {
    pub entries: HashMap<String, Runtime>,
}

impl RuntimeOverrides {
    pub fn new() -> Self {
        Self::default()
    }
    /// `set(brush, offset, spin, centre)`: carry the brush to `centre` (or its
    /// authored centre plus `offset`) and turn it by `spin`.
    pub fn set(
        &mut self,
        brush: &Map,
        solver: &dyn Solver,
        offset: DVec3,
        spin: Option<(DVec3, f64)>,
        centre: Option<DVec3>,
    ) {
        let centre = centre.unwrap_or_else(|| {
            let home = authored_box(brush, solver);
            DVec3::new(home[0] + offset.x, home[1] + offset.y, home[2] + offset.z)
        });
        let (axis, angle) = spin.unwrap_or((DVec3::new(0.0, 1.0, 0.0), 0.0));
        self.entries.insert(
            brush_key(brush),
            Runtime {
                centre: centre.to_array(),
                axis: axis.to_array(),
                angle,
            },
        );
    }
    pub fn clear(&mut self, brush: Option<&Map>) {
        match brush {
            None => self.entries.clear(),
            Some(b) => {
                self.entries.remove(&brush_key(b));
            }
        }
    }
    pub fn len(&self) -> usize {
        self.entries.len()
    }
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

fn brush_key(brush: &Map) -> String {
    py_str(brush.get("id").unwrap_or(&Value::Null))
}

impl RuntimeSource for RuntimeOverrides {
    fn runtime_of(&self, brush: &Map) -> Option<Runtime> {
        self.entries.get(&brush_key(brush)).copied()
    }
}

// ---------------------------------------------------------------------------
// The shape and its placement
// ---------------------------------------------------------------------------

/// `is_dynamic(brush)`: a mover, door or prop_physics brush.
pub fn is_dynamic(brush: &Map) -> bool {
    truthy(brush, "is_mover") || truthy(brush, "is_door") || truthy(brush, "is_physics")
}

/// `shape_convex(brush)`: the valid local shape, or `None`.
pub fn shape_convex(brush: &Map, solver: &dyn Solver) -> Option<std::sync::Arc<ConvexGeometry>> {
    let c = local_convex(brush, solver)?;
    c.is_valid().then_some(c)
}

fn mesh_box(brush: &Map) -> Option<CentreHalf> {
    if brush.get("_collision_mode").and_then(Value::as_str) != Some("mesh") {
        return None;
    }
    let b = brush
        .get("_mesh_bounds")
        .filter(|v| v.truthy())?
        .as_array()?;
    if b.len() != 2 {
        return None;
    }
    let lo = vec3(&b[0])?;
    let hi = vec3(&b[1])?;
    Some([
        (lo.x + hi.x) * 0.5,
        (lo.y + hi.y) * 0.5,
        (lo.z + hi.z) * 0.5,
        (hi.x - lo.x) * 0.5,
        (hi.y - lo.y) * 0.5,
        (hi.z - lo.z) * 0.5,
    ])
}

fn pos_or_default(brush: &Map) -> DVec3 {
    brush
        .get("pos")
        .filter(|v| v.truthy())
        .and_then(vec3)
        .unwrap_or(DVec3::ZERO)
}

fn size_or_default(brush: &Map) -> DVec3 {
    brush
        .get("size")
        .filter(|v| v.truthy())
        .and_then(vec3)
        .unwrap_or(DVec3::splat(64.0))
}

fn dict_box(brush: &Map) -> CentreHalf {
    let p = pos_or_default(brush);
    let s = size_or_default(brush);
    [p.x, p.y, p.z, s.x * 0.5, s.y * 0.5, s.z * 0.5]
}

/// `authored_box(brush)`: the shape at its authored placement, unturned.
pub fn authored_box(brush: &Map, solver: &dyn Solver) -> CentreHalf {
    match shape_convex(brush, solver) {
        None => mesh_box(brush).unwrap_or_else(|| dict_box(brush)),
        Some(c) => {
            let sb = c.shape_box();
            let p = pos_or_default(brush);
            [p.x + sb[0], p.y + sb[1], p.z + sb[2], sb[3], sb[4], sb[5]]
        }
    }
}

/// `shape_origin(brush)`: the shape's centre in its planes' coordinates.
pub fn shape_origin(brush: &Map, solver: &dyn Solver) -> [f64; 3] {
    if let Some(c) = shape_convex(brush, solver) {
        let sb = c.shape_box();
        return [sb[0], sb[1], sb[2]];
    }
    let b = authored_box(brush, solver);
    [b[0], b[1], b[2]]
}

/// `placed_box(brush)`: the authored box carried to the runtime centre.
pub fn placed_box(brush: &Map, solver: &dyn Solver, runtime: Option<&Runtime>) -> CentreHalf {
    let b = authored_box(brush, solver);
    match runtime {
        None => b,
        Some(r) => [r.centre[0], r.centre[1], r.centre[2], b[3], b[4], b[5]],
    }
}

/// `runtime_spin`: `(axis, angle)` of a turned runtime transform.
pub fn runtime_spin(runtime: Option<&Runtime>) -> Option<([f64; 3], f64)> {
    let r = runtime?;
    (r.angle != 0.0).then_some((r.axis, r.angle))
}

// ---------------------------------------------------------------------------
// Rotation
// ---------------------------------------------------------------------------

/// `rotation_matrix(axis, angle_degrees)`: rows, or `None` when it does not
/// rotate (zero angle, axis no longer than [`MIN_AXIS`]).
pub fn rotation_matrix(axis: [f64; 3], angle_degrees: f64) -> Option<Rot3> {
    // Python `if not angle_degrees` (a NaN angle is truthy and proceeds).
    if angle_degrees == 0.0 {
        return None;
    }
    let [ax, ay, az] = axis;
    let length = (ax * ax + ay * ay + az * az).sqrt();
    if length <= MIN_AXIS {
        return None;
    }
    let (ax, ay, az) = (ax / length, ay / length, az / length);
    let theta = angle_degrees.to_radians();
    let c = det::cos(theta);
    let s = det::sin(theta);
    let t = 1.0 - c;
    Some([
        [c + ax * ax * t, ax * ay * t - az * s, ax * az * t + ay * s],
        [ay * ax * t + az * s, c + ay * ay * t, ay * az * t - ax * s],
        [az * ax * t - ay * s, az * ay * t + ax * s, c + az * az * t],
    ])
}

/// `turned_half(hx, hy, hz, axis, angle)`: half-extents of the AABB of a
/// turned box, `|R| . half`.
pub fn turned_half(hx: f64, hy: f64, hz: f64, axis: [f64; 3], angle_degrees: f64) -> [f64; 3] {
    if angle_degrees == 0.0 {
        return [hx, hy, hz];
    }
    let Some(r) = rotation_matrix(axis, angle_degrees) else {
        return [hx, hy, hz];
    };
    [
        r[0][0].abs() * hx + r[0][1].abs() * hy + r[0][2].abs() * hz,
        r[1][0].abs() * hx + r[1][1].abs() * hy + r[1][2].abs() * hz,
        r[2][0].abs() * hx + r[2][1].abs() * hy + r[2][2].abs() * hz,
    ]
}

/// `turned_half_now`: [`turned_half`] in scalars with the vertical-axis
/// shortcut, to the bit.
pub fn turned_half_now(
    hx: f64,
    hy: f64,
    hz: f64,
    ax: f64,
    ay: f64,
    az: f64,
    angle_degrees: f64,
) -> [f64; 3] {
    if angle_degrees == 0.0 {
        return [hx, hy, hz];
    }
    if ax == 0.0 && az == 0.0 && ay.abs() > MIN_AXIS {
        let theta = angle_degrees.to_radians();
        let c = det::cos(theta);
        let s = det::sin(theta).abs();
        let a = c.abs();
        return [a * hx + s * hz, (c + (1.0 - c)).abs() * hy, s * hx + a * hz];
    }
    let length = (ax * ax + ay * ay + az * az).sqrt();
    if length <= MIN_AXIS {
        return [hx, hy, hz];
    }
    let (ax, ay, az) = (ax / length, ay / length, az / length);
    let theta = angle_degrees.to_radians();
    let c = det::cos(theta);
    let s = det::sin(theta);
    let t = 1.0 - c;
    [
        (c + ax * ax * t).abs() * hx
            + (ax * ay * t - az * s).abs() * hy
            + (ax * az * t + ay * s).abs() * hz,
        (ay * ax * t + az * s).abs() * hx
            + (c + ay * ay * t).abs() * hy
            + (ay * az * t - ax * s).abs() * hz,
        (az * ax * t - ay * s).abs() * hx
            + (az * ay * t + ax * s).abs() * hy
            + (c + az * az * t).abs() * hz,
    ]
}

/// `rotation_matrices(rot)`: the rows of an `(n, 4)` axis+angle block that
/// rotate, and their matrices.
pub fn rotation_matrices(rot: &[[f64; 4]]) -> (Vec<usize>, Vec<Rot3>) {
    let mut rows = Vec::new();
    let mut mats = Vec::new();
    for (i, r) in rot.iter().enumerate() {
        if r[3] == 0.0 {
            continue;
        }
        let length = (r[0] * r[0] + r[1] * r[1] + r[2] * r[2]).sqrt();
        if !(length > MIN_AXIS) {
            continue;
        }
        let (ux, uy, uz) = (r[0] / length, r[1] / length, r[2] / length);
        let angle = r[3].to_radians();
        let c = det::cos(angle);
        let s = det::sin(angle);
        let oc = 1.0 - c;
        rows.push(i);
        mats.push([
            [
                c + ux * ux * oc,
                ux * uy * oc - uz * s,
                ux * uz * oc + uy * s,
            ],
            [
                uy * ux * oc + uz * s,
                c + uy * uy * oc,
                uy * uz * oc - ux * s,
            ],
            [
                uz * ux * oc - uy * s,
                uz * uy * oc + ux * s,
                c + uz * uz * oc,
            ],
        ]);
    }
    (rows, mats)
}

/// `turned_bounds(bounds, rot)`: centre|half rows with every turned row's
/// half replaced by its turned AABB's. Unturned input comes back as is.
pub fn turned_bounds<'a>(
    bounds: &'a [CentreHalf],
    rot: &[[f64; 4]],
) -> std::borrow::Cow<'a, [CentreHalf]> {
    if !rot.iter().any(|r| r[3] != 0.0) {
        return std::borrow::Cow::Borrowed(bounds);
    }
    let (rows, mats) = rotation_matrices(rot);
    if rows.is_empty() {
        return std::borrow::Cow::Borrowed(bounds);
    }
    let mut out = bounds.to_vec();
    for (row, r) in rows.iter().zip(&mats) {
        let h = [out[*row][3], out[*row][4], out[*row][5]];
        for i in 0..3 {
            out[*row][3 + i] = r[i][0].abs() * h[0] + r[i][1].abs() * h[1] + r[i][2].abs() * h[2];
        }
    }
    std::borrow::Cow::Owned(out)
}

// ---------------------------------------------------------------------------
// Derived bounds
// ---------------------------------------------------------------------------

/// `is_plain_box(brush)`: no plane set, no mesh, not dynamic.
pub fn is_plain_box(brush: &Map) -> bool {
    !brush.contains_key("geometry") && !brush.contains_key("_mesh_bounds") && !is_dynamic(brush)
}

/// `world_box_at(brush, runtime)`: the derived world AABB as centre/half.
pub fn world_box_at(brush: &Map, solver: &dyn Solver, runtime: Option<&Runtime>) -> CentreHalf {
    let (hx, hy, hz);
    if !brush.contains_key("geometry") && !brush.contains_key("_mesh_bounds") {
        let b = dict_box(brush);
        if runtime.is_none() {
            return b;
        }
        (hx, hy, hz) = (b[3], b[4], b[5]);
    } else {
        let b = authored_box(brush, solver);
        if runtime.is_none() {
            return b;
        }
        (hx, hy, hz) = (b[3], b[4], b[5]);
    }
    let r = runtime.unwrap();
    let [hx, hy, hz] = if r.angle != 0.0 {
        turned_half(hx, hy, hz, r.axis, r.angle)
    } else {
        [hx, hy, hz]
    };
    [r.centre[0], r.centre[1], r.centre[2], hx, hy, hz]
}

/// `world_box(brush)` given the brush's resolved runtime (ignored for a
/// brush that is not dynamic).
pub fn world_box(brush: &Map, solver: &dyn Solver, runtime: Option<&Runtime>) -> CentreHalf {
    if is_plain_box(brush) {
        return dict_box(brush);
    }
    let runtime = if is_dynamic(brush) { runtime } else { None };
    world_box_at(brush, solver, runtime)
}

/// `carried_box(box, runtime)`.
pub fn carried_box(b: CentreHalf, runtime: Option<&Runtime>) -> CentreHalf {
    let Some(r) = runtime else { return b };
    let [hx, hy, hz] = if r.angle != 0.0 {
        turned_half(b[3], b[4], b[5], r.axis, r.angle)
    } else {
        [b[3], b[4], b[5]]
    };
    [r.centre[0], r.centre[1], r.centre[2], hx, hy, hz]
}

fn to_bounds(b: CentreHalf) -> Bounds {
    [
        b[0] - b[3],
        b[1] - b[4],
        b[2] - b[5],
        b[0] + b[3],
        b[1] + b[4],
        b[2] + b[5],
    ]
}

/// `world_bounds(brush)`: the derived world AABB, spin included.
pub fn world_bounds(brush: &Map, solver: &dyn Solver, runtime: Option<&Runtime>) -> Bounds {
    if !is_dynamic(brush) && !brush.contains_key("geometry") && !brush.contains_key("_mesh_bounds")
    {
        // Python's inline box rule: pos -/+ size/2 with pos taken as is.
        let p = pos_or_default(brush);
        let s = size_or_default(brush);
        let (hx, hy, hz) = (s.x * 0.5, s.y * 0.5, s.z * 0.5);
        return [p.x - hx, p.y - hy, p.z - hz, p.x + hx, p.y + hy, p.z + hz];
    }
    to_bounds(world_box(brush, solver, runtime))
}

/// `authored_bounds(brush)`: bounds with no runtime transform.
pub fn authored_bounds(brush: &Map, solver: &dyn Solver) -> Bounds {
    if !brush.contains_key("geometry") && !brush.contains_key("_mesh_bounds") {
        let p = pos_or_default(brush);
        let s = size_or_default(brush);
        let (hx, hy, hz) = (s.x * 0.5, s.y * 0.5, s.z * 0.5);
        return [p.x - hx, p.y - hy, p.z - hz, p.x + hx, p.y + hy, p.z + hz];
    }
    to_bounds(authored_box(brush, solver))
}

// ---------------------------------------------------------------------------
// Picking
// ---------------------------------------------------------------------------

/// `ray_to_shape_parts(brush, ray_o, ray_d)`: the ray in the shape's own
/// frame, with the local shape (`None` for a box) and the authored box.
pub fn ray_to_shape_parts(
    brush: &Map,
    solver: &dyn Solver,
    runtime: Option<&Runtime>,
    ray_o: DVec3,
    ray_d: DVec3,
) -> (
    DVec3,
    DVec3,
    Option<std::sync::Arc<ConvexGeometry>>,
    CentreHalf,
) {
    let convex = shape_convex(brush, solver);
    let (b, a) = match &convex {
        Some(c) => {
            let sb = c.shape_box();
            let p = pos_or_default(brush);
            (
                [p.x + sb[0], p.y + sb[1], p.z + sb[2], sb[3], sb[4], sb[5]],
                [sb[0], sb[1], sb[2]],
            )
        }
        None => {
            let b = mesh_box(brush).unwrap_or_else(|| dict_box(brush));
            (b, [b[0], b[1], b[2]])
        }
    };
    let runtime = if is_dynamic(brush) { runtime } else { None };
    let (p, spin) = match runtime {
        None => ([b[0], b[1], b[2]], None),
        Some(r) => (r.centre, (r.angle != 0.0).then_some((r.axis, r.angle))),
    };
    let (mut ox, mut oy, mut oz) = (ray_o.x - p[0], ray_o.y - p[1], ray_o.z - p[2]);
    let (mut dx, mut dy, mut dz) = (ray_d.x, ray_d.y, ray_d.z);
    if let Some(r) = spin.and_then(|(axis, angle)| rotation_matrix(axis, angle)) {
        (ox, oy, oz) = (
            r[0][0] * ox + r[1][0] * oy + r[2][0] * oz,
            r[0][1] * ox + r[1][1] * oy + r[2][1] * oz,
            r[0][2] * ox + r[1][2] * oy + r[2][2] * oz,
        );
        (dx, dy, dz) = (
            r[0][0] * dx + r[1][0] * dy + r[2][0] * dz,
            r[0][1] * dx + r[1][1] * dy + r[2][1] * dz,
            r[0][2] * dx + r[1][2] * dy + r[2][2] * dz,
        );
    }
    (
        DVec3::new(a[0] + ox, a[1] + oy, a[2] + oz),
        DVec3::new(dx, dy, dz),
        convex,
        b,
    )
}

/// `ray_to_shape(brush, ray_o, ray_d)`.
pub fn ray_to_shape(
    brush: &Map,
    solver: &dyn Solver,
    runtime: Option<&Runtime>,
    ray_o: DVec3,
    ray_d: DVec3,
) -> (DVec3, DVec3) {
    let (o, d, _, _) = ray_to_shape_parts(brush, solver, runtime, ray_o, ray_d);
    (o, d)
}

/// `ray_box(box, ray_o, ray_d, eps)`: slab-test entry distance (0 when the
/// ray starts inside), or `None`.
pub fn ray_box(b: &CentreHalf, ray_o: DVec3, ray_d: DVec3, eps: f64) -> Option<f64> {
    let mut t_min = 0.0f64;
    let mut t_max = f64::INFINITY;
    for axis in 0..3 {
        let o = ray_o[axis];
        let d = ray_d[axis];
        let lo = b[axis] - b[axis + 3];
        let hi = b[axis] + b[axis + 3];
        if d.abs() < eps {
            if o < lo || o > hi {
                return None;
            }
            continue;
        }
        let mut t1 = (lo - o) / d;
        let mut t2 = (hi - o) / d;
        if t1 > t2 {
            std::mem::swap(&mut t1, &mut t2);
        }
        if t1 > t_min {
            t_min = t1;
        }
        if t2 < t_max {
            t_max = t2;
        }
        if t_min > t_max {
            return None;
        }
    }
    Some(t_min)
}

/// `ray_box_entry`: [`ray_box`], but `None` for a ray starting inside/on it.
pub fn ray_box_entry(b: &CentreHalf, ray_o: DVec3, ray_d: DVec3, eps: f64) -> Option<f64> {
    ray_box(b, ray_o, ray_d, eps).filter(|t| *t > eps)
}

// ---------------------------------------------------------------------------
// Collision in the shape's frame
// ---------------------------------------------------------------------------

/// `Frame`: world -> shape frame, `s = A + R^T (w - P)`; back for a
/// direction, `n_w = R n`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub a: [f64; 3],
    pub p: [f64; 3],
    /// The rotation's nine entries row by row, or `None` for a translation.
    pub r: Option<[f64; 9]>,
    /// `A - P`, the whole map for a translation.
    pub o: [f64; 3],
}

impl Frame {
    pub fn new(authored: [f64; 3], centre: [f64; 3], rotation: Option<Rot3>) -> Self {
        let r = rotation.map(|m| {
            [
                m[0][0], m[0][1], m[0][2], m[1][0], m[1][1], m[1][2], m[2][0], m[2][1], m[2][2],
            ]
        });
        Frame {
            a: authored,
            p: centre,
            r,
            o: [
                authored[0] - centre[0],
                authored[1] - centre[1],
                authored[2] - centre[2],
            ],
        }
    }
    pub fn to_shape(&self, x: f64, y: f64, z: f64) -> [f64; 3] {
        let (mut dx, mut dy, mut dz) = (x - self.p[0], y - self.p[1], z - self.p[2]);
        if let Some(r) = &self.r {
            (dx, dy, dz) = (
                r[0] * dx + r[3] * dy + r[6] * dz,
                r[1] * dx + r[4] * dy + r[7] * dz,
                r[2] * dx + r[5] * dy + r[8] * dz,
            );
        }
        [self.a[0] + dx, self.a[1] + dy, self.a[2] + dz]
    }
    pub fn dir_to_shape(&self, x: f64, y: f64, z: f64) -> [f64; 3] {
        match &self.r {
            None => [x, y, z],
            Some(r) => [
                r[0] * x + r[3] * y + r[6] * z,
                r[1] * x + r[4] * y + r[7] * z,
                r[2] * x + r[5] * y + r[8] * z,
            ],
        }
    }
    pub fn to_world_dir(&self, x: f64, y: f64, z: f64) -> [f64; 3] {
        match &self.r {
            None => [x, y, z],
            Some(r) => [
                r[0] * x + r[1] * y + r[2] * z,
                r[3] * x + r[4] * y + r[5] * z,
                r[6] * x + r[7] * y + r[8] * z,
            ],
        }
    }
}

/// What [`collision_shape_at`] answers.
#[derive(Clone, Debug)]
pub enum BrushCollision {
    /// A convex brush: its shape's collision data (local frame) and frame.
    Convex {
        shape: std::sync::Arc<ConvexGeometry>,
        frame: Frame,
    },
    /// A spinning box: its six planes and bounds in its authored frame.
    TurnedBox {
        planes: Vec<[f64; 4]>,
        bounds: (DVec3, DVec3),
        frame: Frame,
    },
}

impl BrushCollision {
    pub fn frame(&self) -> &Frame {
        match self {
            BrushCollision::Convex { frame, .. } | BrushCollision::TurnedBox { frame, .. } => frame,
        }
    }
    /// The convex variant's collision data.
    pub fn convex_shape(&self) -> Option<&CollisionShape> {
        match self {
            BrushCollision::Convex { shape, .. } => Some(shape.collision_shape()),
            _ => None,
        }
    }
}

/// `collision_shape_at(brush, runtime)` for a convex brush or a spinning
/// box; `None` for the AABB fast path. (Mesh proxies and physics balls are
/// entity runtime objects in Python and are not modelled here.)
pub fn collision_shape_at(
    brush: &Map,
    solver: &dyn Solver,
    runtime: Option<&Runtime>,
) -> Option<BrushCollision> {
    let runtime = if is_dynamic(brush) { runtime } else { None };
    if let Some(convex) = shape_convex(brush, solver) {
        let sb = convex.shape_box();
        let origin = [sb[0], sb[1], sb[2]];
        let frame = match runtime {
            None => {
                let b = authored_box(brush, solver);
                Frame::new(origin, [b[0], b[1], b[2]], None)
            }
            Some(r) => Frame::new(
                origin,
                r.centre,
                if r.angle != 0.0 {
                    rotation_matrix(r.axis, r.angle)
                } else {
                    None
                },
            ),
        };
        return Some(BrushCollision::Convex {
            shape: convex,
            frame,
        });
    }
    if brush.get("_collision_mode").and_then(Value::as_str) == Some("mesh")
        && !brush.contains_key("geometry")
    {
        return None;
    }
    let r = runtime?;
    if r.angle == 0.0 {
        return None;
    }
    let rotation = rotation_matrix(r.axis, r.angle)?;
    let [cx, cy, cz, hx, hy, hz] = authored_box(brush, solver);
    let planes = vec![
        [1.0, 0.0, 0.0, cx + hx],
        [-1.0, 0.0, 0.0, -(cx - hx)],
        [0.0, 1.0, 0.0, cy + hy],
        [0.0, -1.0, 0.0, -(cy - hy)],
        [0.0, 0.0, 1.0, cz + hz],
        [0.0, 0.0, -1.0, -(cz - hz)],
    ];
    let bounds = (
        DVec3::new(cx - hx, cy - hy, cz - hz),
        DVec3::new(cx + hx, cy + hy, cz + hz),
    );
    Some(BrushCollision::TurnedBox {
        planes,
        bounds,
        frame: Frame::new([cx, cy, cz], r.centre, Some(rotation)),
    })
}

/// `Placement`: authored centre, centre now, spin, half and world bounds.
#[derive(Clone, Debug, PartialEq)]
pub struct Placement {
    pub authored: [f64; 3],
    pub centre: [f64; 3],
    pub spin: Option<([f64; 3], f64)>,
    pub half: [f64; 3],
    pub bounds: Bounds,
}

/// `placement(brush)`.
pub fn placement(brush: &Map, solver: &dyn Solver, runtime: Option<&Runtime>) -> Placement {
    let runtime = if is_dynamic(brush) { runtime } else { None };
    let a = authored_box(brush, solver);
    let p = placed_box(brush, solver, runtime);
    Placement {
        authored: [a[0], a[1], a[2]],
        centre: [p[0], p[1], p[2]],
        spin: runtime_spin(runtime),
        half: [p[3], p[4], p[5]],
        bounds: world_bounds(brush, solver, runtime),
    }
}

// ---------------------------------------------------------------------------
// Loading
// ---------------------------------------------------------------------------

/// `drop_play_state(brush)`: remove play-time keys (a box saved mid-motion
/// goes back to `original_pos`). Returns the keys that were present.
pub fn drop_play_state(brush: &mut Map) -> Vec<&'static str> {
    let found: Vec<&'static str> = PLAY_STATE_KEYS
        .iter()
        .copied()
        .filter(|k| brush.contains_key(k))
        .collect();
    if found.is_empty() {
        return found;
    }
    if let Some(rest) = brush.get("original_pos").filter(|v| !v.is_null()) {
        if !brush.contains_key("geometry") {
            if let Some(a) = rest.as_array().filter(|a| a.len() >= 3) {
                if let (Some(x), Some(y), Some(z)) = (
                    crate::py::py_float(&a[0]),
                    crate::py::py_float(&a[1]),
                    crate::py::py_float(&a[2]),
                ) {
                    brush.insert("pos", vval(DVec3::new(x, y, z)));
                }
            }
        }
    }
    for k in &found {
        brush.remove(k);
    }
    found
}

/// `normalise_loaded(brush)`: a version-5 convex brush's `size` copy
/// re-derived from its local shape, where it is not already that shape's:
/// one that is off by no more than the solver's rounding stays as the file
/// has it (Rust only), so that a map opened and saved is the same map.
/// Returns 0.0.
pub fn normalise_loaded(brush: &mut Map) -> f64 {
    if let Some(c) = local_convex(brush, &brush::Solve) {
        if c.is_valid() {
            let sb = c.shape_box();
            let size = DVec3::new(sb[3] * 2.0, sb[4] * 2.0, sb[5] * 2.0);
            let stored = brush.get("size").and_then(vec3);
            let same = |s: DVec3| (s - size).to_array().iter().all(|d| d.abs() <= SAME_SIZE);
            if !stored.is_some_and(same) {
                brush.insert("size", vval(size));
            }
        }
    }
    0.0
}

/// How far a stored size may be from the solved one and still be it.
const SAME_SIZE: f64 = 1e-9;

/// `localise_legacy(brush)`: world-space planes (map version < 5)
/// re-expressed about their own bounds centre, which becomes `pos`.
/// Returns how far the stored `pos` moved.
pub fn localise_legacy(brush: &mut Map) -> f64 {
    if !brush::brush_has_geometry(brush) {
        return 0.0;
    }
    let planes = brush::planes_of(brush);
    let world = ConvexGeometry::from_planes(&planes);
    let old = pos_or_default(brush);
    let origin = if world.is_valid() {
        world.center()
    } else {
        old
    };
    let local = translate_planes(&planes, -origin);
    if let Some(Value::Object(g)) = brush.get_mut("geometry") {
        g.insert(
            "planes",
            Value::Array(
                local
                    .iter()
                    .map(|p| Value::Object(plane_to_json(p)))
                    .collect(),
            ),
        );
    }
    let dx = old.x - origin.x;
    let dy = old.y - origin.y;
    let dz = old.z - origin.z;
    let moved = (dx * dx + dy * dy + dz * dz).sqrt();
    brush.insert("pos", vval(origin));
    brush::invalidate_geometry_cache(brush);
    if world.is_valid() {
        brush::sync_brush_bounds(brush);
    }
    moved
}

/// `world_layout(record)`: a copy laid out as map version 4 stores it
/// (world-space planes, `pos`/`size` of their bounds), runtime keys left out.
pub fn world_layout(record: &Map) -> Map {
    let mut out = Map::new();
    for (k, v) in record.iter() {
        if !k.starts_with('_') || k == "_io_connections" {
            out.insert(k.clone(), v.clone());
        }
    }
    if !brush::brush_has_geometry(&out) {
        return out;
    }
    let pos = pos_or_default(&out);
    let world = translate_planes(&brush::planes_of(&out), pos);
    if let Some(Value::Object(g)) = out.get_mut("geometry") {
        g.insert(
            "planes",
            Value::Array(
                world
                    .iter()
                    .map(|p| Value::Object(plane_to_json(p)))
                    .collect(),
            ),
        );
    }
    let convex = ConvexGeometry::from_planes(&world);
    if convex.is_valid() {
        let [cx, cy, cz, hx, hy, hz] = convex.shape_box();
        out.insert("pos", vval(DVec3::new(cx, cy, cz)));
        out.insert("size", vval(DVec3::new(hx * 2.0, hy * 2.0, hz * 2.0)));
    }
    out
}

/// `export_world_level(level)`: a version-4 copy of a version-5 level.
pub fn export_world_level(level: &Map) -> Map {
    let mut out = Map::new();
    for (k, v) in level.iter() {
        if k != "brushes" {
            out.insert(k.clone(), v.clone());
        }
    }
    out.insert("version", Value::Int(MAP_VERSION - 1));
    let brushes = match level.get("brushes") {
        Some(Value::Array(a)) => a
            .iter()
            .map(|b| {
                b.as_object()
                    .map(|m| Value::Object(world_layout(m)))
                    .unwrap_or_else(|| b.clone())
            })
            .collect(),
        _ => Vec::new(),
    };
    out.insert("brushes", Value::Array(brushes));
    out
}

/// A plane offset read helper for callers holding raw plane values.
pub fn plane_offset(v: &Value) -> Option<f64> {
    v.get("d").and_then(num)
}
