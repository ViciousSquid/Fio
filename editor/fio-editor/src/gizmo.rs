//! The 3D view's transform gizmo: where its handles are on screen, which one
//! is under the cursor, and what a drag of it does to the selection
//! (`editor/transform_gizmo.py`, the edits of `engine/view_gizmo.py`).
//!
//! The view draws [`Layout`]; the editor holds the drag, one undo step.
//! Every drag is worked out from the records as they were at the press
//! (Python steps Move and Rotate by the change since the last mouse event),
//! but for the trackball, whose turns follow one another.

use fio_entities::prop::{is_physics_prop, scaled_mass, STANDARD_MASS};
use fio_geometry::brush::{brush_has_geometry, fit_brush_to_bounds, rotate_brush, translate_brush};
use fio_geometry::kernel::rotation_matrix_rows;
use fio_json::{Map, Value};
use fio_math::{det, DVec3};
use fio_world::{Handle, ObjectRef};

use crate::cable::Slack;
use crate::component::{self, ComponentDrag, ComponentMode};
use crate::handles::Held;
use crate::pick::{light_volume_bounds, light_volume_box};
use crate::pynum::{self, float};
use crate::rotate::rotate_step_for_grid;
use crate::Editor;

/// The gizmo's radius on screen, and how near the cursor has to be.
pub const RADIUS_PX: f64 = 75.0;
pub const PICK_PX: f64 = 9.0;
/// Fractions of the radius: the view ring, the move gizmo's centre circle,
/// where the shafts start, the two-axis squares' corners.
pub const VIEW_RING: f64 = 1.2;
pub const CENTRE_RING: f64 = 0.17;
const SHAFT_START: f64 = 0.22;
const PLANE_NEAR: f64 = 0.30;
const PLANE_FAR: f64 = 0.48;
/// An axis pointing at the camera fades out between these.
const FADE_START: f64 = 0.12;
const FADE_FULL: f64 = 0.32;

pub const AXES: [DVec3; 3] = [
    DVec3::from_array([1.0, 0.0, 0.0]),
    DVec3::from_array([0.0, 1.0, 0.0]),
    DVec3::from_array([0.0, 0.0, 1.0]),
];
const AXIS_NAMES: [&str; 3] = ["X", "Y", "Z"];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GizmoMode {
    #[default]
    Move,
    Rotate,
    Scale,
}

impl GizmoMode {
    pub const ALL: [GizmoMode; 3] = [GizmoMode::Move, GizmoMode::Rotate, GizmoMode::Scale];

    pub fn name(self) -> &'static str {
        match self {
            GizmoMode::Move => "Move",
            GizmoMode::Rotate => "Rotate",
            GizmoMode::Scale => "Scale",
        }
    }

    pub fn next(self) -> Self {
        Self::ALL[(self as usize + 1) % 3]
    }
}

/// A handle: an axis, or a plane named by its normal, or the view's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GizmoHandle {
    MoveAxis(usize),
    MovePlane(usize),
    MoveView,
    RotateAxis(usize),
    RotateView,
    Trackball,
    ScaleAxis(usize),
    ScalePlane(usize),
    ScaleUniform,
}

/// `plane_axes(normal)`.
pub fn plane_axes(normal: usize) -> [usize; 2] {
    match normal {
        0 => [1, 2],
        1 => [0, 2],
        _ => [0, 1],
    }
}

/// The 3D view as the gizmo needs it: pixels are the view's own, from its
/// top left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub pos: DVec3,
    pub right: DVec3,
    pub up: DVec3,
    pub forward: DVec3,
    /// `tan(fov / 2)`, vertical.
    pub tan: f64,
    pub size: [f64; 2],
}

impl Camera {
    /// Where a world point is on screen; none behind the camera.
    pub fn project(&self, p: DVec3) -> Option<[f64; 2]> {
        let r = p - self.pos;
        let w = r.dot(self.forward);
        if w <= 1e-6 {
            return None;
        }
        let [width, height] = self.size;
        let y = r.dot(self.up) / (w * self.tan);
        let x = r.dot(self.right) / (w * self.tan * width / height);
        Some([(x * 0.5 + 0.5) * width, (1.0 - (y * 0.5 + 0.5)) * height])
    }

    /// The ray through a pixel (`get_ray_from_mouse`).
    pub fn ray(&self, at: [f64; 2]) -> (DVec3, DVec3) {
        let [w, h] = self.size;
        let (x, y) = (2.0 * at[0] / w - 1.0, 1.0 - 2.0 * at[1] / h);
        let d = self.forward + self.right * (x * self.tan * w / h) + self.up * (y * self.tan);
        (self.pos, d.normalize_or_zero())
    }

    /// `world_per_pixel(distance)`.
    pub fn world_per_pixel(&self, distance: f64) -> f64 {
        2.0 * distance.max(1.0) * self.tan / self.size[1].max(1.0)
    }
}

/// An axis on screen: its shaft's two ends and how far it is faded in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AxisPx {
    pub start: [f64; 2],
    pub tip: [f64; 2],
    pub alpha: f64,
}

/// Where every handle of one mode is on screen.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub mode: GizmoMode,
    pub centre: DVec3,
    pub centre_px: [f64; 2],
    /// The radius in world units at this distance.
    pub radius: f64,
    pub to_camera: DVec3,
    pub axes: [Option<AxisPx>; 3],
    pub planes: [Option<[[f64; 2]; 4]>; 3],
    /// Each ring's points, and whether they face the viewer.
    pub rings: [Vec<([f64; 2], bool)>; 3],
}

fn dist(a: [f64; 2], b: [f64; 2]) -> f64 {
    det::hypot(a[0] - b[0], a[1] - b[1])
}

/// `layout(...)`: none with the centre behind the camera.
pub fn layout(mode: GizmoMode, centre: DVec3, cam: &Camera) -> Option<Layout> {
    let centre_px = cam.project(centre)?;
    let ppu = dist(cam.project(centre + cam.right)?, centre_px);
    let to = cam.pos - centre;
    let far = to.length();
    if ppu <= 1e-9 || far < 1e-6 {
        return None;
    }
    let to_camera = to * (1.0 / far);
    let radius = RADIUS_PX / ppu;
    let mut out = Layout {
        mode,
        centre,
        centre_px,
        radius,
        to_camera,
        axes: [None; 3],
        planes: [None; 3],
        rings: Default::default(),
    };
    for (i, axis) in AXES.into_iter().enumerate() {
        let (Some(tip), Some(start)) = (
            cam.project(centre + axis * radius),
            cam.project(centre + axis * radius * SHAFT_START),
        ) else {
            continue;
        };
        let alpha = ((dist(tip, centre_px) / RADIUS_PX - FADE_START) / (FADE_FULL - FADE_START))
            .clamp(0.0, 1.0);
        out.axes[i] = Some(AxisPx { start, tip, alpha });
    }
    for normal in 0..3 {
        let [a, b] = plane_axes(normal);
        if mode == GizmoMode::Rotate {
            out.rings[normal] = (0..97)
                .filter_map(|k| {
                    let (s, c) = det::sin_cos(std::f64::consts::TAU * k as f64 / 96.0);
                    let rel = (AXES[a] * c + AXES[b] * s) * radius;
                    Some((cam.project(centre + rel)?, rel.dot(to_camera) >= -1e-6))
                })
                .collect();
            continue;
        }
        let at = |s: f64, t: f64| cam.project(centre + (AXES[a] * s + AXES[b] * t) * radius);
        let (Some(p), Some(q), Some(r), Some(s)) = (
            at(PLANE_NEAR, PLANE_NEAR),
            at(PLANE_FAR, PLANE_NEAR),
            at(PLANE_FAR, PLANE_FAR),
            at(PLANE_NEAR, PLANE_FAR),
        ) else {
            continue;
        };
        let corners = [p, q, r, s];
        let area = (0..4)
            .map(|i| {
                corners[i][0] * corners[(i + 1) % 4][1] - corners[(i + 1) % 4][0] * corners[i][1]
            })
            .sum::<f64>()
            .abs()
            * 0.5;
        // Seen edge-on a square is a sliver: not drawn, not grabbed.
        let side = (PLANE_FAR - PLANE_NEAR) * RADIUS_PX;
        if area > 0.2 * side * side {
            out.planes[normal] = Some(corners);
        }
    }
    Some(out)
}

fn inside(p: [f64; 2], poly: &[[f64; 2]]) -> bool {
    let mut on = false;
    for i in 0..poly.len() {
        let ([x0, y0], [x1, y1]) = (poly[i], poly[(i + 1) % poly.len()]);
        if (y0 > p[1]) != (y1 > p[1]) && x0 + (p[1] - y0) * (x1 - x0) / (y1 - y0) > p[0] {
            on = !on;
        }
    }
    on
}

/// `hit_test(layout, point)`: the nearest handle under the cursor.
pub fn hit_test(lay: &Layout, p: [f64; 2]) -> Option<GizmoHandle> {
    use GizmoHandle as H;
    let r = dist(p, lay.centre_px);
    let mut best: Option<(f64, H)> = None;
    let mut offer = |h: H, d: f64| {
        if d <= PICK_PX && best.is_none_or(|b| d < b.0) {
            best = Some((d, h));
        }
    };
    let seg = component::point_segment_2d;
    let shown = |i: usize| lay.axes[i].filter(|a| a.alpha > 0.5);
    match lay.mode {
        GizmoMode::Move => {
            offer(H::MoveView, (r - CENTRE_RING * RADIUS_PX).max(0.0));
            for i in 0..3 {
                if let Some(a) = shown(i) {
                    offer(H::MoveAxis(i), seg(p, a.start, a.tip));
                }
            }
            for n in 0..3 {
                if lay.planes[n].is_some_and(|c| inside(p, &c)) {
                    offer(H::MovePlane(n), 0.0);
                }
            }
        }
        GizmoMode::Scale => {
            offer(H::ScaleUniform, (r - VIEW_RING * RADIUS_PX).abs());
            for i in 0..3 {
                if let Some(a) = shown(i) {
                    offer(
                        H::ScaleAxis(i),
                        seg(p, a.start, a.tip).min((dist(p, a.tip) - 6.0).max(0.0)),
                    );
                }
            }
            for n in 0..3 {
                if lay.planes[n].is_some_and(|c| inside(p, &c)) {
                    offer(H::ScalePlane(n), 0.0);
                }
            }
        }
        GizmoMode::Rotate => {
            offer(H::RotateView, (r - VIEW_RING * RADIUS_PX).abs());
            for (i, ring) in lay.rings.iter().enumerate() {
                let d = ring
                    .windows(2)
                    .filter(|w| w[0].1 && w[1].1)
                    .map(|w| seg(p, w[0].0, w[1].0))
                    .fold(f64::INFINITY, f64::min);
                offer(H::RotateAxis(i), d);
            }
            if best.is_none() && r < RADIUS_PX {
                return Some(H::Trackball);
            }
        }
    }
    best.map(|b| b.1)
}

/// `ray_axis_param`: how far along `axis` from `origin` the ray passes
/// nearest; none when it runs along the axis.
pub fn ray_axis_param(o: DVec3, d: DVec3, origin: DVec3, axis: DVec3) -> Option<f64> {
    let w = origin - o;
    let (aa, ad, dd) = (axis.dot(axis), axis.dot(d), d.dot(d));
    let denom = aa * dd - ad * ad;
    (denom.abs() >= 1e-9 * aa * dd).then(|| (ad * w.dot(d) - dd * w.dot(axis)) / denom)
}

/// `ray_plane`: none parallel to it, or with it behind.
pub fn ray_plane(o: DVec3, d: DVec3, point: DVec3, normal: DVec3) -> Option<DVec3> {
    let denom = d.dot(normal);
    if denom.abs() < 1e-9 {
        return None;
    }
    let t = (point - o).dot(normal) / denom;
    (t > 0.0).then(|| o + d * t)
}

/// `signed_angle(v0, v1, axis)`, degrees.
pub fn signed_angle(v0: DVec3, v1: DVec3, axis: DVec3) -> f64 {
    det::atan2(v0.cross(v1).dot(axis), v0.dot(v1)).to_degrees()
}

/// `wrap_degrees(angle)`: into (-180, 180].
pub fn wrap_degrees(a: f64) -> f64 {
    let a = a % 360.0;
    if a <= -180.0 {
        a + 360.0
    } else if a > 180.0 {
        a - 360.0
    } else {
        a
    }
}

/// `snap(value, step)`; no step leaves it.
pub fn snap(v: f64, step: f64) -> f64 {
    if step == 0.0 {
        v
    } else {
        (v / step).round_ties_even() * step
    }
}

type M3 = [[f64; 3]; 3];

fn mul(a: &M3, b: &M3) -> M3 {
    std::array::from_fn(|i| std::array::from_fn(|j| (0..3).map(|k| a[i][k] * b[k][j]).sum()))
}

/// `model_matrix([pitch, yaw, roll])`: `Ry Rx Rz`.
pub fn model_matrix(r: [f64; 3]) -> M3 {
    let [(sp, cp), (sy, cy), (sr, cr)] = r.map(|v| det::sin_cos(v.to_radians()));
    let ry = [[cy, 0.0, sy], [0.0, 1.0, 0.0], [-sy, 0.0, cy]];
    let rx = [[1.0, 0.0, 0.0], [0.0, cp, -sp], [0.0, sp, cp]];
    let rz = [[cr, -sr, 0.0], [sr, cr, 0.0], [0.0, 0.0, 1.0]];
    mul(&mul(&ry, &rx), &rz)
}

/// Python's `round(v, 6)`, without -0.
fn tidy(v: f64) -> f64 {
    let r = fio_geometry::py::py_round(v, 6);
    if r == 0.0 {
        0.0
    } else {
        r
    }
}

/// `turn_model(rotation, axis, angle)`: a model's angles after a turn about
/// a world axis.
pub fn turn_model(rotation: [f64; 3], axis: DVec3, angle: f64) -> [f64; 3] {
    let m = mul(
        &rotation_matrix_rows(axis.normalize_or_zero(), angle.to_radians()),
        &model_matrix(rotation),
    );
    let sp = (-m[1][2]).clamp(-1.0, 1.0);
    let (yaw, roll) = if sp.abs() < 1.0 - 1e-9 {
        (det::atan2(m[0][2], m[2][2]), det::atan2(m[1][0], m[1][1]))
    } else {
        // Pitch +-90: yaw and roll turn about one axis.
        (det::atan2(-m[2][0], m[0][0]), 0.0)
    };
    [det::asin(sp), yaw, roll].map(|v| tidy(v.to_degrees()))
}

/// `local_scale_factors`: each local axis takes the factor of the world
/// axis it lies closest to.
pub fn local_scale_factors(rotation: [f64; 3], f: [f64; 3]) -> [f64; 3] {
    let m = model_matrix(rotation);
    std::array::from_fn(|j| {
        let mut k = 0;
        for i in 1..3 {
            if m[i][j].abs() > m[k][j].abs() {
                k = i;
            }
        }
        f[k]
    })
}

#[derive(Clone, Debug)]
enum Way {
    Axis {
        t0: f64,
    },
    Plane {
        p0: DVec3,
        normal: DVec3,
    },
    /// Rotate about `axis`; `raw` degrees unsnapped.
    Turn {
        axis: DVec3,
        raw: f64,
        by: TurnBy,
    },
    Ball {
        total: f64,
    },
    Scale {
        d0: f64,
        along: Option<[f64; 2]>,
        extent: [f64; 3],
        on_grid: bool,
    },
}

#[derive(Clone, Debug)]
enum TurnBy {
    /// The cursor's angle in the ring's plane.
    Plane { prev: DVec3 },
    /// Seen edge-on: along the ring's tangent on screen.
    Tangent { px: [f64; 2] },
    /// The view ring: the cursor's angle on screen.
    Screen { prev: f64 },
}

/// A drag of the gizmo.
#[derive(Clone, Debug)]
pub struct GizmoDrag {
    pub handle: GizmoHandle,
    pub mouse0: [f64; 2],
    last: [f64; 2],
    /// The centre at the press, and on screen.
    pub centre: DVec3,
    centre_px: [f64; 2],
    /// What it moves, as it was at the press; empty for components.
    pub group: Vec<(ObjectRef, Map)>,
    component: Option<ComponentDrag>,
    /// The cables that go along by one end.
    pub(crate) cables: Vec<Slack>,
    way: Way,
    /// A move so far; degrees so far; factors so far.
    pub moved: DVec3,
    pub turned: f64,
    pub factors: [f64; 3],
    /// A rotate's axis and where on the ring it took hold.
    pub axis: DVec3,
    pub start_vec: DVec3,
    /// What the view says about it ("Move   X 16").
    pub readout: String,
}

impl GizmoDrag {
    /// Where the gizmo is drawn now: a rotate and a scale turn about the
    /// place they started, a move goes along.
    pub fn centre_now(&self) -> DVec3 {
        self.centre + self.moved
    }
}

fn arr3(v: Option<&Value>) -> Option<[f64; 3]> {
    let a = v?.as_array().filter(|a| a.len() >= 3)?;
    Some([float(&a[0])?, float(&a[1])?, float(&a[2])?])
}

/// `%g` of a value already rounded.
fn g(v: f64) -> String {
    fio_geometry::py::py_str(&Value::Float(v))
        .trim_end_matches(".0")
        .to_string()
}

fn props(rec: &Map) -> Option<&Map> {
    rec.get("properties").and_then(Value::as_object)
}

fn props_mut(rec: &mut Map) -> Option<&mut Map> {
    rec.get_mut("properties").and_then(Value::as_object_mut)
}

fn text<'a>(p: &'a Map, k: &str) -> Option<&'a str> {
    p.get(k).and_then(Value::as_str).filter(|s| !s.is_empty())
}

/// `_translate_object` on a record.
fn moved(rec: &mut Map, d: DVec3, brush: bool) {
    if brush && brush_has_geometry(rec) {
        translate_brush(rec, d);
        return;
    }
    if let Some(Value::Array(p)) = rec.get_mut("pos") {
        for k in 0..3.min(p.len()) {
            p[k] = pynum::add(
                &Value::Float(float(&p[k]).unwrap_or(0.0)),
                &Value::Float(d[k]),
            );
        }
    }
}

/// `_rotate` on a record: the object turned about the pivot, with a model's
/// rotation and an entity's heading.
pub(crate) fn turned(rec: &mut Map, angle: f64, axis: DVec3, pivot: DVec3, brush: bool) {
    if brush {
        rotate_brush(rec, angle, axis, Some(pivot));
        return;
    }
    if let Some(p) = arr3(rec.get("pos")) {
        let q = fio_geometry::rotate_point(DVec3::from_array(p), angle, axis, pivot);
        rec.insert("pos", Value::vec3(q.to_array()));
    }
    let volume = is_volume(rec);
    let Some(p) = props_mut(rec) else { return };
    if volume {
        // Its box, by the yaw alone, and where its light comes from.
        if axis.y.abs() > 0.999 {
            let r = arr3(p.get("rotation")).unwrap_or([0.0; 3]);
            let yaw = r[1] + if axis.y > 0.0 { angle } else { -angle };
            p.insert(
                "rotation",
                Value::vec3([
                    r[0],
                    fio_geometry::py::py_round(yaw.rem_euclid(360.0), 6),
                    r[2],
                ]),
            );
            if let Some(from) = arr3(p.get("source_offset")).filter(|v| *v != [0.0; 3]) {
                let to =
                    fio_geometry::rotate_point(DVec3::from_array(from), angle, axis, DVec3::ZERO);
                p.insert("source_offset", Value::vec3(to.to_array()));
            }
        }
    } else if text(p, "model_path").is_some() && p.contains_key("rotation") {
        let r = turn_model(arr3(p.get("rotation")).unwrap_or([0.0; 3]), axis, angle);
        p.insert("rotation", Value::vec3(r));
    } else if text(p, "type") != Some("portal") && p.contains_key("angle") && axis.y.abs() > 0.999 {
        let h = p.get("angle").and_then(float).unwrap_or(0.0);
        let a = if axis.y > 0.0 { angle } else { -angle };
        p.insert(
            "angle",
            Value::Float(fio_geometry::py::py_round((h + a).rem_euclid(360.0), 6)),
        );
    }
}

fn is_volume(rec: &Map) -> bool {
    rec.get("type").and_then(Value::as_str) == Some("light_volume")
        || props(rec)
            .and_then(|p| text(p, "type"))
            .is_some_and(|t| t.replace('_', "").eq_ignore_ascii_case("lightvolume"))
}

/// `_apply_scale` on a record.
fn scaled(rec: &mut Map, before: &Map, f: [f64; 3], pivot: DVec3, brush: bool) {
    let Some(pos) = arr3(before.get("pos")) else {
        return;
    };
    let about = |v: [f64; 3]| {
        DVec3::from_array(std::array::from_fn(|k| pivot[k] + (v[k] - pivot[k]) * f[k]))
    };
    if brush {
        let size = arr3(before.get("size")).unwrap_or([64.0; 3]);
        let lo = std::array::from_fn(|k| pos[k] - size[k] / 2.0);
        let hi = std::array::from_fn(|k| pos[k] + size[k] / 2.0);
        let (lo, hi) = (about(lo), about(hi));
        if brush_has_geometry(before) {
            fit_brush_to_bounds(rec, lo, hi);
        } else {
            // A box stays one, on the numbers themselves.
            rec.insert("pos", Value::vec3(((lo + hi) * 0.5).to_array()));
            rec.insert("size", Value::vec3((hi - lo).to_array()));
        }
        return;
    }
    rec.insert("pos", Value::vec3(about(pos).to_array()));
    let volume = is_volume(before);
    let Some(p) = props_mut(rec) else { return };
    if volume {
        let (lo, hi) = light_volume_box(pos, p);
        let f = local_scale_factors([0.0, arr3(p.get("rotation")).map_or(0.0, |r| r[1]), 0.0], f);
        p.insert(
            "volume_size",
            Value::vec3(std::array::from_fn(|k| {
                (hi[k] - lo[k]).mul_add(f[k], 0.0).max(8.0)
            })),
        );
        return;
    }
    let Some(was) = p.get("scale").cloned().filter(|v| !v.is_null()) else {
        return;
    };
    if text(p, "model_path").is_none() {
        return;
    }
    let local = local_scale_factors(arr3(p.get("rotation")).unwrap_or([0.0; 3]), f);
    let to = match &was {
        Value::Array(_) => {
            let base = arr3(Some(&was)).unwrap_or([1.0; 3]);
            Value::vec3(std::array::from_fn(|j| base[j] * local[j]))
        }
        n => {
            let s = float(n).unwrap_or(1.0);
            if local[0] == local[1] && local[1] == local[2] {
                Value::Float(s * local[0])
            } else {
                Value::vec3(local.map(|l| s * l))
            }
        }
    };
    if is_physics_prop(p) {
        let mass = p
            .get("mass")
            .cloned()
            .unwrap_or(Value::Float(STANDARD_MASS));
        p.insert("mass", scaled_mass(&mass, Some(&was), Some(&to)));
    }
    p.insert("scale", to);
}

impl Editor {
    /// The gizmo's mode now: Move alone in a component mode.
    pub fn gizmo_mode(&self) -> GizmoMode {
        if self.manip.mode == ComponentMode::Object {
            self.manip.gizmo
        } else {
            GizmoMode::Move
        }
    }

    pub fn gizmo_drag(&self) -> Option<&GizmoDrag> {
        match &self.manip.held {
            Some(Held::Gizmo(d)) => Some(d),
            _ => None,
        }
    }

    /// Where the gizmo sits, if it shows (`active()` and `centre()`; the
    /// view knows of Face Mode, sculpting and the Decal tool itself).
    pub fn gizmo_centre(&self) -> Option<DVec3> {
        if let Some(d) = self.gizmo_drag() {
            return Some(d.centre_now());
        }
        if self.manip.held.is_some() || self.selection.is_empty() {
            return None;
        }
        if self.manip.mode != ComponentMode::Object {
            let c = &self.manip.components;
            let sum = c.iter().fold(DVec3::ZERO, |s, r| s + r.position);
            return (!c.is_empty()).then(|| sum * (1.0 / c.len() as f64));
        }
        if self.manip.clip.is_some() {
            return None;
        }
        self.selection_centre().map(DVec3::from_array)
    }

    /// The left button went down at `at`: whether the gizmo took it.
    pub fn press_gizmo(&mut self, cam: &Camera, at: [f64; 2]) -> bool {
        let Some(centre) = self.gizmo_centre() else {
            return false;
        };
        let Some(lay) = layout(self.gizmo_mode(), centre, cam) else {
            return false;
        };
        let Some(handle) = hit_test(&lay, at) else {
            return false;
        };
        let Some(drag) = self.start_gizmo(handle, &lay, cam, at) else {
            return false;
        };
        self.begin(match handle {
            GizmoHandle::MoveAxis(_) | GizmoHandle::MovePlane(_) | GizmoHandle::MoveView => "Move",
            GizmoHandle::RotateAxis(_) | GizmoHandle::RotateView | GizmoHandle::Trackball => {
                "Rotate"
            }
            _ => "Scale",
        });
        self.manip.held = Some(Held::Gizmo(Box::new(drag)));
        true
    }

    /// The left button went down on the end of a cable: its node is
    /// selected and in hand, freely in the plane of the view.
    pub fn press_cable_end(&mut self, node: Handle, cam: &Camera, at: [f64; 2]) -> bool {
        self.finish_held();
        let o = ObjectRef::Thing(node);
        if self.manip.mode != ComponentMode::Object || self.manip.clip.is_some() {
            return false;
        }
        self.set_selection([o]);
        let centre = self.gizmo_centre();
        let lay = centre.and_then(|c| layout(GizmoMode::Move, c, cam));
        let drag = lay.and_then(|l| self.start_gizmo(GizmoHandle::MoveView, &l, cam, at));
        let Some(drag) = drag else { return false };
        self.begin("Move cable");
        self.manip.held = Some(Held::Gizmo(Box::new(drag)));
        true
    }

    fn start_gizmo(
        &self,
        handle: GizmoHandle,
        lay: &Layout,
        cam: &Camera,
        at: [f64; 2],
    ) -> Option<GizmoDrag> {
        use GizmoHandle as H;
        let (o, d) = cam.ray(at);
        let centre = lay.centre;
        let (component, group) = if self.manip.mode != ComponentMode::Object {
            (
                Some(self.component_drag(&self.manip.components, false)?),
                Vec::new(),
            )
        } else {
            let chosen: Vec<ObjectRef> = self
                .selection
                .iter()
                .copied()
                .filter(|o| !self.is_locked(*o))
                .collect();
            let group: Vec<_> = self
                .movable(&chosen)
                .into_iter()
                .filter_map(|o| Some((o, self.record_of(o)?)))
                .collect();
            if group.is_empty() {
                return None;
            }
            (None, group)
        };
        let from = |p: [f64; 2]| [p[0] - lay.centre_px[0], p[1] - lay.centre_px[1]];
        let mut axis = DVec3::ZERO;
        let mut start_vec = DVec3::ZERO;
        let way = match handle {
            H::MoveAxis(i) => Way::Axis {
                t0: ray_axis_param(o, d, centre, AXES[i])?,
            },
            H::MovePlane(i) => Way::Plane {
                p0: ray_plane(o, d, centre, AXES[i])?,
                normal: AXES[i],
            },
            H::MoveView => Way::Plane {
                p0: ray_plane(o, d, centre, lay.to_camera)?,
                normal: lay.to_camera,
            },
            H::RotateAxis(i) => {
                axis = AXES[i];
                let by = if lay.to_camera.dot(axis).abs() > 0.3 {
                    start_vec = ray_plane(o, d, centre, axis)? - centre;
                    TurnBy::Plane { prev: start_vec }
                } else {
                    // Seen edge-on the ring's plane is a line: drag along
                    // its tangent at the point taken hold of.
                    let [a, b] = plane_axes(i);
                    let ring = |k: i32| {
                        let (s, c) = det::sin_cos(std::f64::consts::TAU * k as f64 / 96.0);
                        (AXES[a] * c + AXES[b] * s) * lay.radius
                    };
                    let mut near = f64::INFINITY;
                    for r in (0..96).map(ring) {
                        let Some(px) = cam.project(centre + r) else {
                            continue;
                        };
                        if dist(px, at) < near {
                            near = dist(px, at);
                            start_vec = r;
                        }
                    }
                    let along = axis.cross(start_vec).normalize_or_zero() * lay.radius * 0.1;
                    let (p, q) = (
                        cam.project(centre + start_vec)?,
                        cam.project(centre + start_vec + along)?,
                    );
                    let n = dist(p, q);
                    if n < 1e-6 {
                        return None;
                    }
                    TurnBy::Tangent {
                        px: [(q[0] - p[0]) / n, (q[1] - p[1]) / n],
                    }
                };
                Way::Turn { axis, raw: 0.0, by }
            }
            H::RotateView => {
                axis = lay.to_camera;
                let [x, y] = from(at);
                Way::Turn {
                    axis,
                    raw: 0.0,
                    by: TurnBy::Screen {
                        prev: det::atan2(-y, x),
                    },
                }
            }
            H::Trackball => Way::Ball { total: 0.0 },
            H::ScaleAxis(_) | H::ScalePlane(_) | H::ScaleUniform => {
                let p = from(at);
                let along = match handle {
                    H::ScaleAxis(i) => {
                        let t = from(lay.axes[i]?.tip);
                        let n = det::hypot(t[0], t[1]).max(1e-9);
                        Some([t[0] / n, t[1] / n])
                    }
                    _ => None,
                };
                let d0 =
                    along.map_or_else(|| det::hypot(p[0], p[1]), |a| p[0] * a[0] + p[1] * a[1]);
                if d0.abs() < 4.0 {
                    return None;
                }
                let (extent, on_grid) = extent_of(&group);
                Way::Scale {
                    d0,
                    along,
                    extent,
                    on_grid,
                }
            }
        };
        let going: Vec<ObjectRef> = group.iter().map(|(o, _)| *o).collect();
        Some(GizmoDrag {
            handle,
            cables: self.cables_of(&going),
            mouse0: at,
            last: at,
            centre,
            centre_px: lay.centre_px,
            group,
            component,
            way,
            moved: DVec3::ZERO,
            turned: 0.0,
            factors: [1.0; 3],
            axis,
            start_vec,
            readout: String::new(),
        })
    }

    /// The cursor is at `at`; `ctrl` turns grid snap the other way.
    pub fn drag_gizmo(&mut self, cam: &Camera, at: [f64; 2], ctrl: bool) {
        let Some(Held::Gizmo(mut held)) = self.manip.held.take() else {
            return;
        };
        self.gizmo_to(&mut held, cam, at, self.grid.snap != ctrl);
        held.last = at;
        self.manip.held = Some(Held::Gizmo(held));
    }

    /// Every object of the drag as `f` makes it from what it was.
    fn regroup(&mut self, g: &GizmoDrag, f: impl Fn(&mut Map, &Map, bool)) {
        // (Turned, a brush takes its textures along, locked or not.)
        let turning = matches!(g.way, Way::Turn { .. } | Way::Ball { .. });
        for (o, before) in &g.group {
            let mut rec = before.clone();
            f(&mut rec, before, matches!(o, ObjectRef::Brush(_)));
            match *o {
                ObjectRef::Brush(h) if turning => self.edit_brush(h, |r| *r = rec),
                ObjectRef::Brush(h) => self.reshape_brush(h, |r| *r = rec),
                ObjectRef::Thing(h) => self.edit_thing(h, |r| *r = rec),
            };
        }
        self.keep_cables(&g.cables);
    }

    fn gizmo_to(&mut self, g: &mut GizmoDrag, cam: &Camera, at: [f64; 2], snap_on: bool) {
        use GizmoHandle as H;
        let (o, d) = cam.ray(at);
        let grid = self.grid.size as f64;
        let step = if snap_on { grid } else { 0.0 };
        let centre = g.centre;
        match &mut g.way {
            Way::Axis { .. } | Way::Plane { .. } => {
                let delta = match (&g.way, g.handle) {
                    (Way::Axis { t0 }, H::MoveAxis(i)) => {
                        let Some(t) = ray_axis_param(o, d, centre, AXES[i]) else {
                            return;
                        };
                        AXES[i] * snap(t - t0, step)
                    }
                    (Way::Plane { p0, normal }, h) => {
                        let Some(p) = ray_plane(o, d, centre, *normal) else {
                            return;
                        };
                        let mut v = (p - *p0).to_array();
                        if let H::MovePlane(i) = h {
                            v[i] = 0.0;
                        }
                        DVec3::from_array(v.map(|v| snap(v, step)))
                    }
                    _ => return,
                };
                if (delta - g.moved).to_array().iter().any(|v| v.abs() > 1e-9) {
                    g.moved = delta;
                    if let Some(mut c) = g.component.take() {
                        self.update_components(&mut c, delta);
                        g.component = Some(c);
                    } else if delta == DVec3::ZERO {
                        self.regroup(g, |_, _, _| {});
                    } else {
                        self.regroup(g, |r, _, b| moved(r, delta, b));
                    }
                }
                let parts: Vec<String> = (0..3)
                    .filter(|&k| g.moved[k].abs() > 1e-9)
                    .map(|k| {
                        format!(
                            "{} {}",
                            AXIS_NAMES[k],
                            crate::gizmo::g(fio_geometry::py::py_round(g.moved[k], 3))
                        )
                    })
                    .collect();
                g.readout = format!(
                    "Move   {}",
                    if parts.is_empty() {
                        "0".into()
                    } else {
                        parts.join("   ")
                    }
                );
            }
            Way::Ball { total } => {
                let (dx, dy) = (at[0] - g.last[0], at[1] - g.last[1]);
                let len = det::hypot(dx, dy);
                if len < 1e-6 {
                    return;
                }
                let axis = (cam.up * dx + cam.right * dy).normalize_or_zero();
                let angle = (len / RADIUS_PX).to_degrees();
                *total += angle;
                g.readout = format!("Rotate   trackball  {total:.0}°");
                for (o, _) in &g.group {
                    match *o {
                        ObjectRef::Brush(h) => {
                            self.edit_brush(h, |r| turned(r, angle, axis, centre, true))
                        }
                        ObjectRef::Thing(h) => {
                            self.edit_thing(h, |r| turned(r, angle, axis, centre, false))
                        }
                    };
                }
            }
            Way::Turn { axis, raw, by } => {
                let axis = *axis;
                match by {
                    TurnBy::Plane { prev } => {
                        if let Some(p) = ray_plane(o, d, centre, axis) {
                            let v = p - centre;
                            if v.length() > 1e-6 {
                                *raw += signed_angle(*prev, v, axis);
                                *prev = v;
                            }
                        }
                    }
                    TurnBy::Tangent { px } => {
                        let along = (at[0] - g.mouse0[0]) * px[0] + (at[1] - g.mouse0[1]) * px[1];
                        *raw = (along / RADIUS_PX).to_degrees();
                    }
                    TurnBy::Screen { prev } => {
                        let a = det::atan2(-(at[1] - g.centre_px[1]), at[0] - g.centre_px[0]);
                        *raw += wrap_degrees((a - *prev).to_degrees());
                        *prev = a;
                    }
                }
                let total = snap(
                    *raw,
                    if snap_on {
                        rotate_step_for_grid(self.grid.size)
                    } else {
                        0.0
                    },
                );
                if (total - g.turned).abs() > 1e-9 {
                    g.turned = total;
                    if total == 0.0 {
                        self.regroup(g, |_, _, _| {});
                    } else {
                        self.regroup(g, |r, _, b| turned(r, total, axis, centre, b));
                    }
                }
                let about = if let H::RotateAxis(i) = g.handle {
                    AXIS_NAMES[i]
                } else {
                    "view"
                };
                g.readout = format!(
                    "Rotate   {}°   about {about}",
                    crate::gizmo::g(fio_geometry::py::py_round(g.turned, 2))
                );
            }
            Way::Scale {
                d0,
                along,
                extent,
                on_grid,
            } => {
                let p = [at[0] - g.centre_px[0], at[1] - g.centre_px[1]];
                let to =
                    along.map_or_else(|| det::hypot(p[0], p[1]), |a| p[0] * a[0] + p[1] * a[1]);
                let f = (to / *d0).max(0.01);
                let axes: Vec<usize> = match g.handle {
                    H::ScaleAxis(i) => vec![i],
                    H::ScalePlane(i) => plane_axes(i).to_vec(),
                    _ => vec![0, 1, 2],
                };
                let mut factors = [1.0; 3];
                for &k in &axes {
                    factors[k] = if snap_on && *on_grid && extent[k] > 1e-6 {
                        // The selection's size a whole number of squares.
                        grid.max(snap(extent[k] * f, grid)) / extent[k]
                    } else if snap_on {
                        snap(f, 0.1).max(0.1)
                    } else {
                        f
                    };
                }
                if factors != g.factors {
                    g.factors = factors;
                    if factors == [1.0; 3] {
                        self.regroup(g, |_, _, _| {});
                    } else {
                        self.regroup(g, |r, was, b| scaled(r, was, factors, centre, b));
                    }
                }
                let same = (0..3).all(|k| (factors[k] - factors[0]).abs() < 5e-5);
                g.readout = if g.handle == H::ScaleUniform && same {
                    format!("Scale   ×{:.2}", factors[0])
                } else {
                    let parts: Vec<String> = axes
                        .iter()
                        .map(|&k| format!("{} ×{:.2}", AXIS_NAMES[k], factors[k]))
                        .collect();
                    format!("Scale   {}", parts.join("   "))
                };
            }
        }
    }

    /// What a finished component move leaves to settle.
    pub(crate) fn end_gizmo(&mut self, g: &GizmoDrag) {
        if let Some(c) = g.component.as_ref().filter(|c| c.delta != DVec3::ZERO) {
            self.finish_components(c);
        }
    }
}

/// The size of the box around the group (a light volume's box, any other
/// entity's place), and whether it holds brushes or light volumes.
fn extent_of(group: &[(ObjectRef, Map)]) -> ([f64; 3], bool) {
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    let mut on_grid = false;
    for (o, rec) in group {
        let Some(pos) = arr3(rec.get("pos")) else {
            continue;
        };
        let volume = props(rec).filter(|p| {
            text(p, "type").is_some_and(|t| t.replace('_', "").eq_ignore_ascii_case("lightvolume"))
        });
        let (a, b) = if let ObjectRef::Brush(_) = o {
            let s = arr3(rec.get("size")).unwrap_or([64.0; 3]);
            on_grid = true;
            (
                std::array::from_fn(|k| pos[k] - s[k] / 2.0),
                std::array::from_fn(|k| pos[k] + s[k] / 2.0),
            )
        } else if let Some(p) = volume {
            on_grid = true;
            light_volume_bounds(pos, p)
        } else {
            (pos, pos)
        };
        for k in 0..3 {
            lo[k] = lo[k].min(a[k]);
            hi[k] = hi[k].max(b[k]);
        }
    }
    (std::array::from_fn(|k| hi[k] - lo[k]), on_grid)
}
