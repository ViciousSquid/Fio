//! Component editing: vertices, edges and faces of the selected brushes, and
//! the drags that reshape them (`editor/component_edit.py`).
//!
//! A drag keeps each brush's record as it was at the press and works the
//! brush out again from it for the whole distance moved, so moves do not
//! add up rounding and a cancel is exact. (Python's plane drag sets the new
//! offsets in the frame the *last* move re-centred, so a side dragged in
//! several moves runs ahead of the cursor; here it stays under it.)
//!
//! Curves are not taken here: their control points are the curve tools'.

use fio_geometry::brush::{
    self, brush_has_geometry, brush_points, drop_geometry, get_shape, is_axis_aligned_box, is_curve, offset_brush_planes,
    planes_of, plane_face_vertex_indices, rebuild_brush_from_points, sync_brush_bounds, GeoCache,
};
use fio_geometry::convex::{ray_convex_face, ConvexGeometry};
use fio_geometry::kernel::plane_nd;
use fio_json::{Map, Value};
use fio_math::{det, DVec3};
use fio_world::{Handle, ObjectRef};
use std::sync::{Arc, OnceLock};

use crate::gesture::Mods;
use crate::gizmo::Camera;
use crate::handles::{Held, COMPONENT_GRAB_PX};
use crate::Editor;

/// `is_axis_aligned_box`'s tolerance.
const BOX_EPS: f64 = 1e-3;

/// Shapes solved for picking and handles, kept between moves of the mouse.
pub(crate) fn solver() -> &'static GeoCache {
    static CACHE: OnceLock<GeoCache> = OnceLock::new();
    CACHE.get_or_init(|| GeoCache::with_capacity(1024))
}

/// What a click in a view grabs (`MODE_OBJECT` / `FACE` / `EDGE` / `VERTEX`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ComponentMode {
    #[default]
    Object,
    Vertex,
    Edge,
    Face,
}

impl ComponentMode {
    /// `MODE_LABELS`.
    pub fn label(self) -> &'static str {
        match self {
            ComponentMode::Object => "Object",
            ComponentMode::Vertex => "Vertex",
            ComponentMode::Edge => "Edge",
            ComponentMode::Face => "Face",
        }
    }
}

/// One face, edge or vertex of one brush.
#[derive(Clone, Debug)]
pub struct ComponentRef {
    pub brush: Handle,
    pub kind: ComponentMode,
    /// Into the brush's corners (`brush_points`).
    pub indices: Vec<u32>,
    /// A face's plane.
    pub plane: Option<usize>,
    pub position: DVec3,
}

/// A position to an eighth of a unit: a corner's or an edge's identity.
fn quantise(p: DVec3) -> [i64; 3] {
    [p.x, p.y, p.z].map(|v| (v * 8.0).round_ties_even() as i64)
}

impl PartialEq for ComponentRef {
    /// The same component: a face by its plane, the rest by position.
    fn eq(&self, o: &Self) -> bool {
        self.brush == o.brush
            && self.kind == o.kind
            && match self.kind {
                ComponentMode::Face => self.plane == o.plane,
                _ => quantise(self.position) == quantise(o.position),
            }
    }
}

fn mean(verts: &[DVec3], ring: &[u32]) -> DVec3 {
    let mut s = DVec3::ZERO;
    for &i in ring {
        s = s + verts[i as usize];
    }
    s * (1.0 / ring.len() as f64)
}

/// The brush's convex shape in the world; none for a curve.
pub fn shape_of(rec: &Map) -> Option<Arc<ConvexGeometry>> {
    if is_curve(rec) {
        return None;
    }
    get_shape(rec, solver()).filter(|c| c.is_valid())
}

fn vertex(brush: Handle, i: usize, p: DVec3) -> ComponentRef {
    ComponentRef { brush, kind: ComponentMode::Vertex, indices: vec![i as u32], plane: None, position: p }
}

fn edge(brush: Handle, e: (u32, u32), v: &[DVec3]) -> ComponentRef {
    let (a, b) = (v[e.0 as usize], v[e.1 as usize]);
    ComponentRef { brush, kind: ComponentMode::Edge, indices: vec![e.0, e.1], plane: None, position: (a + b) * 0.5 }
}

/// `components(brush, mode)`: every component of the brush in `mode`.
pub fn components(brush: Handle, rec: &Map, mode: ComponentMode) -> Vec<ComponentRef> {
    let Some(c) = shape_of(rec) else { return Vec::new() };
    let v = c.verts();
    match mode {
        ComponentMode::Object => Vec::new(),
        ComponentMode::Vertex => v.iter().enumerate().map(|(i, p)| vertex(brush, i, *p)).collect(),
        ComponentMode::Edge => c.edges().iter().map(|e| edge(brush, *e, v)).collect(),
        ComponentMode::Face => c
            .faces()
            .filter(|f| f.indices.len() >= 3)
            .map(|f| ComponentRef {
                brush,
                kind: ComponentMode::Face,
                indices: f.indices.to_vec(),
                plane: Some(f.plane),
                position: mean(v, f.indices),
            })
            .collect(),
    }
}

/// `resolve_ref(brush, ref, shift)`: the component in the brush as it is now
/// (`shift`: how far it is known to have moved), or none if it is gone.
pub fn resolve(rec: &Map, r: &ComponentRef, shift: Option<DVec3>) -> Option<ComponentRef> {
    let mut want = r.clone();
    if let (Some(s), true) = (shift, r.kind != ComponentMode::Face) {
        want.position = want.position + s;
    }
    let all = components(r.brush, rec, r.kind);
    if let Some(c) = all.iter().find(|c| **c == want) {
        return Some(c.clone());
    }
    if r.kind == ComponentMode::Face {
        return None;
    }
    let mut reach = 8.0f64;
    if let Some(c) = shape_of(rec) {
        let e = c.extents();
        reach = reach.max(e.x.max(e.y).max(e.z) * 0.25);
    }
    let mut best = None;
    for c in all {
        let d = (c.position - want.position).length();
        if d < reach {
            reach = d;
            best = Some(c);
        }
    }
    best
}

/// `_point_segment_distance_2d`.
pub fn point_segment_2d(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let denom = dx * dx + dy * dy;
    let t = if denom < 1e-12 { 0.0 } else { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / denom).clamp(0.0, 1.0) };
    det::hypot(p[0] - (a[0] + t * dx), p[1] - (a[1] + t * dy))
}

/// `pick_component_2d(brushes, mode, point, axis1, axis2, tolerance)`.
pub fn pick_2d(
    brushes: &[(Handle, &Map)],
    mode: ComponentMode,
    p: [f64; 2],
    (a1, a2): (usize, usize),
    tol: f64,
) -> Option<ComponentRef> {
    let mut best = None;
    let mut best_d = tol;
    for &(h, rec) in brushes {
        let Some(c) = shape_of(rec) else { continue };
        let v = c.verts();
        let at = |i: u32| [v[i as usize][a1], v[i as usize][a2]];
        match mode {
            ComponentMode::Object => return None,
            ComponentMode::Vertex => {
                for (i, q) in v.iter().enumerate() {
                    let d = det::hypot(q[a1] - p[0], q[a2] - p[1]);
                    if d < best_d {
                        best_d = d;
                        best = Some(vertex(h, i, *q));
                    }
                }
            }
            ComponentMode::Edge => {
                for e in c.edges() {
                    let d = point_segment_2d(p, at(e.0), at(e.1));
                    if d < best_d {
                        best_d = d;
                        best = Some(edge(h, *e, v));
                    }
                }
            }
            ComponentMode::Face => {
                let depth = 3 - a1 - a2;
                let mut o = DVec3::ZERO;
                (o[a1], o[a2], o[depth]) = (p[0], p[1], c.center()[depth]);
                let mut d = DVec3::ZERO;
                d[depth] = 1.0;
                let Some(&(plane, dist)) = side_select(&c, o, d, tol, f64::NEG_INFINITY).first() else { continue };
                if dist < best_d {
                    let ring = plane_face_vertex_indices(rec, plane, solver());
                    if ring.len() >= 3 {
                        best_d = dist;
                        let position = mean(v, &ring);
                        best = Some(ComponentRef { brush: h, kind: mode, indices: ring, plane: Some(plane), position });
                    }
                }
            }
        }
    }
    best
}

fn ray_point(o: DVec3, d: DVec3, p: DVec3) -> (f64, f64) {
    let t = (p - o).dot(d).max(0.0);
    ((p - (o + d * t)).length(), t)
}

/// `_ray_segment_distance`.
fn ray_segment(o: DVec3, d: DVec3, a: DVec3, b: DVec3) -> (f64, f64) {
    let u = b - a;
    let uu = u.dot(u);
    if uu < 1e-12 {
        return ray_point(o, d, a);
    }
    let w0 = o - a;
    let ud = u.dot(d);
    let denom = 1.0 - ud * ud / uu;
    if denom.abs() < 1e-9 {
        let (x, y) = (ray_point(o, d, a), ray_point(o, d, b));
        return if x.0 <= y.0 { x } else { y };
    }
    let t = ((-w0.dot(d) + ud * w0.dot(u) / uu) / denom).max(0.0);
    let s = ((o + d * t - a).dot(u) / uu).clamp(0.0, 1.0);
    let closest = a + u * s;
    let t = (closest - o).dot(d).max(0.0);
    ((closest - (o + d * t)).length(), t)
}

/// `pick_component_3d(brushes, mode, o, d, tolerance_at_unit)`.
pub fn pick_3d(brushes: &[(Handle, &Map)], mode: ComponentMode, o: DVec3, d: DVec3, tol_at_unit: f64) -> Option<ComponentRef> {
    let n = d.length();
    if n < 1e-9 || mode == ComponentMode::Object {
        return None;
    }
    let d = d * (1.0 / n);
    let mut best = None;
    let mut best_score = f64::INFINITY;
    for &(h, rec) in brushes {
        let Some(c) = shape_of(rec) else { continue };
        let v = c.verts();
        let mut offer = |(dist, t): (f64, f64), make: &dyn Fn() -> ComponentRef| {
            if dist <= tol_at_unit * t.max(1.0) && t + dist < best_score {
                best_score = t + dist;
                best = Some(make());
            }
        };
        match mode {
            ComponentMode::Vertex => {
                for (i, p) in v.iter().enumerate() {
                    offer(ray_point(o, d, *p), &|| vertex(h, i, *p));
                }
            }
            ComponentMode::Edge => {
                for e in c.edges() {
                    offer(ray_segment(o, d, v[e.0 as usize], v[e.1 as usize]), &|| edge(h, *e, v));
                }
            }
            _ => {
                if let Some((t, i)) = ray_convex_face(&c, o, d, 1e-6, false) {
                    if t < best_score {
                        best_score = t;
                        let f = c.face(i);
                        best = Some(ComponentRef {
                            brush: h,
                            kind: mode,
                            indices: f.indices.to_vec(),
                            plane: Some(f.plane),
                            position: mean(v, f.indices),
                        });
                    }
                }
            }
        }
    }
    best
}

/// `side_select(shape, o, d, tolerance, min_t)`: the sides the cursor asks
/// to stretch, `(plane, distance)` nearest first.
pub fn side_select(c: &ConvexGeometry, o: DVec3, d: DVec3, tol: f64, min_t: f64) -> Vec<(usize, f64)> {
    let planes: Vec<(f64, f64)> = c
        .planes
        .iter()
        .map(|p| {
            let (n, off) = plane_nd(p);
            (n.dot(o) - off, n.dot(d))
        })
        .collect();
    let mut hits = Vec::new();
    for (i, &(b_i, s_i)) in planes.iter().enumerate() {
        let (mut t0, mut t1) = (min_t, f64::INFINITY);
        let mut blocked = false;
        for (j, &(b, s)) in planes.iter().enumerate() {
            if j == i {
                continue;
            }
            if s.abs() < 1e-9 {
                blocked |= b > tol;
            } else if s > 0.0 {
                t1 = t1.min((tol - b) / s);
            } else {
                t0 = t0.max((tol - b) / s);
            }
            if blocked || t0 > t1 {
                blocked = true;
                break;
            }
        }
        if blocked {
            continue;
        }
        let end = |t: f64| {
            if t.is_infinite() {
                if s_i.abs() < 1e-9 {
                    b_i
                } else {
                    f64::INFINITY.copysign(s_i * t)
                }
            } else {
                b_i + s_i * t
            }
        };
        let nearest = end(t0).min(end(t1));
        if nearest >= -tol && nearest <= tol {
            hits.push((i, nearest.abs()));
        }
    }
    hits.sort_by(|a, b| a.1.total_cmp(&b.1));
    hits
}

/// `closest_on_edge(ref, near, axes)`: the point of the edge `a`-`b` nearest
/// `near`, as a 2D view shows it.
pub fn closest_on_edge_2d(a: DVec3, b: DVec3, near: [f64; 2], (u, v): (usize, usize)) -> DVec3 {
    let span = b - a;
    let along = [span[u], span[v]];
    let len = along[0] * along[0] + along[1] * along[1];
    let t = if len < 1e-12 {
        0.5
    } else {
        (((near[0] - a[u]) * along[0] + (near[1] - a[v]) * along[1]) / len).clamp(0.0, 1.0)
    };
    a + span * t
}

/// `closest_on_edge_to_ray(ref, o, d)`.
pub fn closest_on_edge_to_ray(a: DVec3, b: DVec3, o: DVec3, d: DVec3) -> DVec3 {
    let span = b - a;
    let w = a - o;
    let (aa, bb, cc) = (span.dot(span), span.dot(d), d.dot(d));
    let (dd, ee) = (span.dot(w), d.dot(w));
    let denom = aa * cc - bb * bb;
    let t = if aa < 1e-12 || denom.abs() < 1e-12 { 0.5 } else { ((bb * ee - cc * dd) / denom).clamp(0.0, 1.0) };
    a + span * t
}

fn snap(v: f64, grid: f64) -> f64 {
    (v / grid).round_ties_even() * grid
}

/// `snap_delta` (no `anchor`) or `snap_component_delta` (the component at
/// `anchor` lands on the grid), on `axes`. `grid` 0: unsnapped.
pub fn snap_drag(anchor: Option<DVec3>, delta: DVec3, grid: f64, axes: &[usize]) -> DVec3 {
    let mut out = delta;
    if grid > 0.0 {
        for &k in axes {
            out[k] = match anchor {
                Some(a) => snap(a[k] + delta[k], grid) - a[k],
                None => snap(delta[k], grid),
            };
        }
    }
    out
}

#[derive(Clone, Debug)]
enum Moved {
    /// Whole planes slide along their normals (a side, a face).
    Planes(Vec<usize>),
    /// Corners move, the brush the hull of them; `extra` is a new one.
    Points { points: Vec<DVec3>, indices: Vec<usize> },
}

#[derive(Clone, Debug)]
struct Entry {
    brush: Handle,
    /// The record at the press.
    before: Map,
    moved: Moved,
}

/// A component, side or new corner in hand (`PlaneDrag`, `PointDrag`,
/// `InsertPointDrag`).
#[derive(Clone, Debug)]
pub struct ComponentDrag {
    pub label: &'static str,
    entries: Vec<Entry>,
    /// How far it was asked to go last, and the last distance every brush
    /// took.
    pub delta: DVec3,
    /// The last move would have collapsed a brush.
    pub rejected: bool,
    /// Planes: the selection is found again by plane, not by distance.
    planes: bool,
}

impl ComponentDrag {
    fn new(label: &'static str, planes: bool) -> Self {
        ComponentDrag { label, entries: Vec::new(), delta: DVec3::ZERO, rejected: false, planes }
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

impl Editor {
    /// `component_drag_targets()`: the selected brushes, unlocked and shown.
    /// Curves are the curve tools'.
    pub fn component_targets(&self) -> Vec<(Handle, &Map)> {
        self.selection
            .iter()
            .filter_map(|o| {
                let ObjectRef::Brush(h) = *o else { return None };
                let rec = self.world.brushes.record(h)?;
                let on = |k: &str| rec.get(k).is_some_and(Value::truthy);
                (!on("lock") && !on("hidden") && !is_curve(rec)).then_some((h, rec))
            })
            .collect()
    }

    /// `begin_component_drag(refs, shear)`.
    pub(crate) fn component_drag(&self, refs: &[ComponentRef], shear: bool) -> Option<ComponentDrag> {
        let kind = refs.first()?.kind;
        let planes = kind == ComponentMode::Face && !shear;
        let mut d = ComponentDrag::new(
            match kind {
                ComponentMode::Vertex => "drag vertex",
                ComponentMode::Edge => "drag edge",
                _ if shear => "shear face",
                _ => "drag face",
            },
            planes,
        );
        let mut order: Vec<(Handle, Vec<usize>)> = Vec::new();
        for r in refs.iter().filter(|r| r.kind == kind) {
            let at = order.iter().position(|(h, _)| *h == r.brush).unwrap_or_else(|| {
                order.push((r.brush, Vec::new()));
                order.len() - 1
            });
            if planes {
                order[at].1.extend(r.plane);
            } else {
                order[at].1.extend(r.indices.iter().map(|&i| i as usize));
            }
        }
        for (h, mut ix) in order {
            ix.sort_unstable();
            ix.dedup();
            let Some(before) = self.world.brushes.record(h).cloned() else { continue };
            let moved = if planes {
                Moved::Planes(ix)
            } else {
                let points = brush_points(&before, solver());
                if ix.last().is_none_or(|&i| i >= points.len()) {
                    continue;
                }
                Moved::Points { points, indices: ix }
            };
            d.entries.push(Entry { brush: h, before, moved });
        }
        (!d.is_empty()).then_some(d)
    }

    /// `begin_side_stretch(brushes, o, d, tolerance, min_t=-inf)`: the sides
    /// of the selected brushes the cursor's line runs by.
    pub(crate) fn side_drag(&self, o: DVec3, d: DVec3, tol: f64) -> Option<ComponentDrag> {
        let mut out = ComponentDrag::new("side stretch", true);
        for (h, rec) in self.component_targets() {
            let Some(c) = shape_of(rec) else { continue };
            let mut ix: Vec<usize> = side_select(&c, o, d, tol, f64::NEG_INFINITY).iter().map(|h| h.0).collect();
            ix.sort_unstable();
            if !ix.is_empty() {
                out.entries.push(Entry { brush: h, before: rec.clone(), moved: Moved::Planes(ix) });
            }
        }
        (!out.is_empty()).then_some(out)
    }

    /// `InsertPointDrag(brush, point)`: one more corner, at `point`.
    pub(crate) fn insert_drag(&self, h: Handle, point: DVec3) -> Option<ComponentDrag> {
        let before = self.world.brushes.record(h)?.clone();
        let mut points = brush_points(&before, solver());
        if is_curve(&before) || points.is_empty() {
            return None;
        }
        points.push(point);
        let indices = vec![points.len() - 1];
        let mut d = ComponentDrag::new("add vertex", false);
        d.entries.push(Entry { brush: h, before, moved: Moved::Points { points, indices } });
        Some(d)
    }

    /// `controller.press(ref, additive)`: what a press on `r` selects; the
    /// components to drag, none when Shift took it out of the selection.
    pub(crate) fn press_component(&mut self, r: &ComponentRef, additive: bool) -> Vec<ComponentRef> {
        let sel = &mut self.manip.components;
        let at = sel.iter().position(|c| c == r);
        match (additive, at) {
            (true, Some(i)) => {
                sel.remove(i);
                return Vec::new();
            }
            (true, None) => sel.push(r.clone()),
            (false, None) => *sel = vec![r.clone()],
            (false, Some(_)) => {}
        }
        sel.clone()
    }

    /// Bring every brush of the drag to `delta` from the press. A brush the
    /// distance would collapse keeps its last valid shape.
    pub(crate) fn update_components(&mut self, d: &mut ComponentDrag, delta: DVec3) -> bool {
        if delta == d.delta {
            return false;
        }
        d.delta = delta;
        d.rejected = false;
        let mut changed = false;
        for e in &d.entries {
            let mut rec = e.before.clone();
            let ok = delta == DVec3::ZERO
                || match &e.moved {
                    Moved::Planes(ix) => {
                        brush::box_to_geometry(&mut rec);
                        let planes = planes_of(&rec);
                        let to: Vec<(usize, f64)> = ix
                            .iter()
                            .filter_map(|&i| {
                                let (n, d0) = plane_nd(planes.get(i)?);
                                Some((i, d0 + n.dot(delta)))
                            })
                            .collect();
                        // A plane slid along itself has not moved.
                        if to.iter().all(|&(i, v)| (plane_nd(&planes[i]).1 - v).abs() <= 1e-9) {
                            rec = e.before.clone();
                            true
                        } else {
                            offset_brush_planes(&mut rec, &to)
                        }
                    }
                    Moved::Points { points, indices } => {
                        let mut p = points.clone();
                        for &i in indices {
                            p[i] = p[i] + delta;
                        }
                        rebuild_brush_from_points(&mut rec, &p)
                    }
                };
            if ok {
                settle(&e.before, &mut rec);
                changed |= self.reshape_brush(e.brush, |r| *r = rec);
            } else {
                d.rejected = true;
            }
        }
        self.follow_drag(d);
        changed
    }

    /// The selected components found in the shapes the drag has made, whose
    /// corners are numbered anew: those a brush no longer has as they would
    /// be are shown where they are going.
    fn follow_drag(&mut self, d: &ComponentDrag) {
        self.manip.hover = None;
        let from = match self.manip.pressed.take() {
            Some(v) => v,
            None => self.manip.components.clone(),
        };
        if d.delta == DVec3::ZERO {
            self.manip.components = from;
            return;
        }
        if !d.planes {
            let world = &self.world;
            self.manip.components = from
                .iter()
                .map(|r| {
                    let to = r.position + d.delta;
                    let found = world.brushes.record(r.brush).and_then(|rec| resolve(rec, r, Some(d.delta)));
                    found.filter(|c| (c.position - to).length() < 0.01).unwrap_or_else(|| ComponentRef { indices: Vec::new(), position: to, ..r.clone() })
                })
                .collect();
        }
        self.manip.pressed = Some(from);
    }

    /// The brushes of a finished drag settled (`commit_drag`): the selected
    /// components are found again where the drag took them.
    pub(crate) fn finish_components(&mut self, d: &ComponentDrag) {
        for e in &d.entries {
            self.edit_brush(e.brush, sync_brush_bounds);
        }
        let shift = (!d.planes).then_some(d.delta);
        let now = std::mem::take(&mut self.manip.components);
        let refs = self.manip.pressed.take().unwrap_or(now);
        let world = &self.world;
        let refs = refs.iter().filter_map(|r| resolve(world.brushes.record(r.brush)?, r, shift)).collect();
        self.manip.components = refs;
        self.manip.hover = None;
    }

    /// `controller.prune()` after an undo or any other edit: components of
    /// brushes gone or no longer selected are dropped, the rest found again.
    pub fn prune_components(&mut self) {
        if let Some(v) = self.manip.pressed.take() {
            self.manip.components = v;
        }
        if self.manip.components.is_empty() && self.manip.hover.is_none() {
            return;
        }
        let world = &self.world;
        let refs = std::mem::take(&mut self.manip.components);
        let refs = refs.iter().filter_map(|r| resolve(world.brushes.record(r.brush)?, r, None)).collect();
        self.manip.components = refs;
        self.manip.hover = None;
    }

    /// `delete_selected_corners()`: the selected components' corners taken
    /// out of their brushes, each the hull of what is left, as one step.
    /// None when nothing is selected (Delete then deletes objects); else the
    /// toast, if there is one to show.
    pub fn delete_corners(&mut self) -> Option<Option<String>> {
        if self.manip.mode == ComponentMode::Object || self.manip.components.is_empty() {
            return None;
        }
        let mut order: Vec<(Handle, Vec<usize>)> = Vec::new();
        for r in &self.manip.components {
            let ix = r.indices.iter().map(|&i| i as usize);
            match order.iter_mut().find(|(h, _)| *h == r.brush) {
                Some((_, v)) => v.extend(ix),
                None => order.push((r.brush, ix.collect())),
            }
        }
        self.begin("Delete corners");
        let (mut changed, mut refused) = (0, 0);
        for (h, gone) in order {
            let Some(before) = self.world.brushes.record(h).cloned() else { continue };
            let keep: Vec<DVec3> =
                brush_points(&before, solver()).into_iter().enumerate().filter(|(i, _)| !gone.contains(i)).map(|(_, p)| p).collect();
            let mut rec = before.clone();
            if keep.len() >= 4 && rebuild_brush_from_points(&mut rec, &keep) {
                settle(&before, &mut rec);
                sync_brush_bounds(&mut rec);
                self.edit_brush(h, |r| *r = rec);
                changed += 1;
            } else {
                refused += 1;
            }
        }
        self.commit();
        if changed == 0 {
            return Some(Some("A brush needs at least four corners not in one plane".into()));
        }
        self.manip.components.clear();
        self.manip.hover = None;
        Some((refused > 0).then(|| format!("{refused} brush(es) kept: too few corners left")))
    }
}

/// The world axis `v` points most nearly along (`_axialize`): a drag in the
/// 3D view moves geometry along whole axes.
fn axial(v: DVec3) -> DVec3 {
    let mut k = 0;
    for i in 1..3 {
        if v[i].abs() > v[k].abs() {
            k = i;
        }
    }
    let mut out = DVec3::ZERO;
    out[k] = if v[k] >= 0.0 { 1.0 } else { -1.0 };
    out
}

/// A drag's screen-to-world mapping in the 3D view, fixed at the press.
#[derive(Clone, Copy, Debug)]
pub struct ViewDrag {
    start: [f64; 2],
    right: DVec3,
    up: DVec3,
    /// World units a pixel, at the component's distance.
    scale: f64,
    /// Where a corner or edge was: it lands on the grid.
    anchor: Option<DVec3>,
}

impl ViewDrag {
    fn new(cam: &Camera, start: [f64; 2], r: &ComponentRef) -> Self {
        ViewDrag {
            start,
            right: axial(cam.right),
            up: axial(cam.up),
            scale: cam.world_per_pixel((r.position - cam.pos).length()),
            anchor: matches!(r.kind, ComponentMode::Vertex | ComponentMode::Edge).then_some(r.position),
        }
    }

    pub(crate) fn delta(&self, at: [f64; 2], grid: f64) -> DVec3 {
        let d = self.right * ((at[0] - self.start[0]) * self.scale) - self.up * ((at[1] - self.start[1]) * self.scale);
        snap_drag(self.anchor, d, grid, &[0, 1, 2])
    }
}

impl Editor {
    /// The component under the cursor in the 3D view (`_pick_component_3d`).
    pub fn component_under_3d(&self, cam: &Camera, at: [f64; 2]) -> Option<ComponentRef> {
        let (o, d) = cam.ray(at);
        pick_3d(&self.component_targets(), self.manip.mode, o, d, cam.world_per_pixel(1.0) * COMPONENT_GRAB_PX)
    }

    /// The edge a Ctrl+press in Vertex mode would pull a new corner out of,
    /// and where on it.
    fn insert_under_3d(&self, cam: &Camera, at: [f64; 2]) -> Option<(ComponentRef, DVec3)> {
        if self.manip.mode != ComponentMode::Vertex || self.component_under_3d(cam, at).is_some() {
            return None;
        }
        let (o, d) = cam.ray(at);
        let e = pick_3d(&self.component_targets(), ComponentMode::Edge, o, d, cam.world_per_pixel(1.0) * COMPONENT_GRAB_PX)?;
        let (a, b) = self.edge_ends(&e)?;
        Some((e, closest_on_edge_to_ray(a, b, o, d)))
    }

    /// Whether a left press at `at` in the 3D view is the gizmo's or a
    /// component's ([`Editor::press_3d`] takes it).
    pub fn takes_press_3d(&self, cam: &Camera, at: [f64; 2], ctrl: bool) -> bool {
        let gizmo = self.gizmo_centre().and_then(|c| crate::gizmo::layout(self.gizmo_mode(), c, cam));
        gizmo.is_some_and(|l| crate::gizmo::hit_test(&l, at).is_some())
            || (self.manip.mode != ComponentMode::Object
                && (self.component_under_3d(cam, at).is_some() || (ctrl && self.insert_under_3d(cam, at).is_some())))
    }

    /// The left button went down at `at`: the gizmo first, then, in a
    /// component mode, what is under the cursor.
    pub fn press_3d(&mut self, cam: &Camera, at: [f64; 2], mods: Mods) -> bool {
        self.finish_held();
        if self.press_gizmo(cam, at) {
            return true;
        }
        if self.manip.mode == ComponentMode::Object {
            return false;
        }
        if mods.ctrl {
            if let Some((e, p)) = self.insert_under_3d(cam, at) {
                let corner = ComponentRef { position: p, kind: ComponentMode::Vertex, ..e.clone() };
                let map = ViewDrag::new(cam, at, &corner);
                return self.begin_insert(&e, p, |drag| Held::Component3d { drag, map });
            }
        }
        let Some(r) = self.component_under_3d(cam, at) else { return false };
        let map = ViewDrag::new(cam, at, &r);
        self.begin_components(&r, mods, |drag| Held::Component3d { drag, map })
    }

    /// A Face Mode press dragged (`_begin_face_mode_drag`): the face `key`
    /// of the brush in hand, sheared with Ctrl.
    pub fn press_face(&mut self, h: Handle, key: &str, cam: &Camera, at: [f64; 2], shear: bool) -> bool {
        self.finish_held();
        let Some(rec) = self.world.brushes.record(h) else { return false };
        if self.is_locked(ObjectRef::Brush(h)) || is_curve(rec) {
            return false;
        }
        let mut geo = rec.clone();
        brush::box_to_geometry(&mut geo);
        let Some(plane) = brush::face_plane_index(&geo, key, solver()) else { return false };
        let Some(r) = components(h, rec, ComponentMode::Face).into_iter().find(|c| c.plane == Some(plane)) else { return false };
        let map = ViewDrag::new(cam, at, &r);
        self.begin_components(&r, Mods { ctrl: shear, ..Mods::default() }, |drag| Held::Component3d { drag, map })
    }

    /// The cursor is at `at` with what [`Editor::press_3d`] took in hand.
    pub fn drag_3d(&mut self, cam: &Camera, at: [f64; 2], ctrl: bool) {
        match self.manip.held.take() {
            Some(Held::Component3d { mut drag, map }) => {
                let delta = map.delta(at, self.snap_step());
                self.update_components(&mut drag, delta);
                self.manip.held = Some(Held::Component3d { drag, map });
            }
            held => {
                self.manip.held = held;
                self.drag_gizmo(cam, at, ctrl);
            }
        }
    }
}

/// A brush that was a plain box and still is one goes back to `pos` and
/// `size` (`_DragBase.commit`).
pub(crate) fn settle(before: &Map, rec: &mut Map) {
    if !brush_has_geometry(before) && brush_has_geometry(rec) && is_axis_aligned_box(rec, BOX_EPS, solver()) {
        drop_geometry(rec);
    }
}
