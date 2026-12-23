//! The toolbar's Rotate 90°, Drop to Floor and Merge. All Rust-only: Python
//! turns with its rotate tool, and has neither of the others.

use std::collections::HashSet;

use fio_geometry::brush::{self, box_face_planes, brush_has_geometry, clip_brush, is_curve, planes_mut, planes_of};
use fio_geometry::convex::ConvexGeometry;
use fio_geometry::planes::{plane_nd, plane_uv_axes, translate_planes};
use fio_geometry::{kinds, patch_mesh};
use fio_json::{Map, Value};
use fio_math::DVec3;
use fio_world::{Handle, ObjectRef};

use crate::component::settle;
use crate::handles::brush_shape;
use crate::marks::{drawn_model, model_rect};
use crate::pick::brush_bounds;
use crate::placement::thing_half_extents;
use crate::pynum::float;
use crate::{Editor, ViewKind};

/// Nearer than this is touching.
const TOUCH: f64 = 1e-3;
/// The most brushes merged at once: each is cut out of what is left.
const MOST_MERGED: usize = 64;

/// A solid by its corners, edges and faces' planes.
struct Hull {
    verts: Vec<DVec3>,
    edges: Vec<(u32, u32)>,
    planes: Vec<(DVec3, f64)>,
}

impl Hull {
    fn of(shape: &ConvexGeometry) -> Hull {
        let verts = shape.verts().to_vec();
        let planes = shape.faces().map(|f| (f.normal, f.normal.dot(verts[f.indices[0] as usize]))).collect();
        Hull { edges: shape.edges().to_vec(), verts, planes }
    }

    fn cuboid(lo: [f64; 3], hi: [f64; 3]) -> Hull {
        let corner = |i: usize| DVec3::from_array(std::array::from_fn(|k| if i >> k & 1 == 0 { lo[k] } else { hi[k] }));
        let mut edges = Vec::new();
        for i in 0..8usize {
            edges.extend((0..3).filter(|k| i >> k & 1 == 0).map(|k| (i as u32, (i | 1 << k) as u32)));
        }
        let mut planes = Vec::new();
        for k in 0..3 {
            let mut n = DVec3::ZERO;
            n[k] = 1.0;
            planes.extend([(n, hi[k]), (n * -1.0, -lo[k])]);
        }
        Hull { verts: (0..8).map(corner).collect(), edges, planes }
    }

    fn y_range(&self) -> (f64, f64) {
        self.verts.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| (a.min(v.y), b.max(v.y)))
    }

    /// Where the upright line at `x`, `z` goes in and out.
    fn along_y(&self, x: f64, z: f64) -> Option<(f64, f64)> {
        let (mut lo, mut hi) = (f64::NEG_INFINITY, f64::INFINITY);
        for (n, d) in &self.planes {
            let rest = d - n.x * x - n.z * z;
            if n.y.abs() < 1e-9 {
                if rest < -TOUCH {
                    return None;
                }
            } else if n.y > 0.0 {
                hi = hi.min(rest / n.y);
            } else {
                lo = lo.max(rest / n.y);
            }
        }
        (lo <= hi + TOUCH).then_some((lo, hi))
    }

    /// Whether the two overlap seen from above by more than a touch.
    fn over(&self, o: &Hull) -> bool {
        [0, 2].into_iter().all(|k| {
            let span = |h: &Hull| h.verts.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| (a.min(v[k]), b.max(v[k])));
            let ((a, b), (c, d)) = (span(self), span(o));
            b.min(d) - a.max(c) > TOUCH
        })
    }

    /// The places, from above, where the gap down to `o` can be least: each
    /// one's corners and where their edges cross.
    fn places(&self, o: &Hull) -> Vec<(f64, f64)> {
        let mut out: Vec<(f64, f64)> = self.verts.iter().chain(&o.verts).map(|v| (v.x, v.z)).collect();
        for &(a, b) in &self.edges {
            let (p, q) = (self.verts[a as usize], self.verts[b as usize]);
            let (rx, rz) = (q.x - p.x, q.z - p.z);
            for &(c, d) in &o.edges {
                let (s, t) = (o.verts[c as usize], o.verts[d as usize]);
                let (ux, uz) = (t.x - s.x, t.z - s.z);
                let cross = rx * uz - rz * ux;
                if cross.abs() < 1e-9 {
                    continue;
                }
                let (wx, wz) = (s.x - p.x, s.z - p.z);
                let (i, j) = ((wx * uz - wz * ux) / cross, (wx * rz - wz * rx) / cross);
                if (0.0..=1.0).contains(&i) && (0.0..=1.0).contains(&j) {
                    out.push((p.x + rx * i, p.z + rz * i));
                }
            }
        }
        out
    }

    /// Its corners and a spread of places across it, from above.
    fn spread(&self) -> Vec<(f64, f64)> {
        const N: usize = 8;
        let mut out: Vec<(f64, f64)> = self.verts.iter().map(|v| (v.x, v.z)).collect();
        let at = |k: usize| self.verts.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| (a.min(v[k]), b.max(v[k])));
        let ((x0, x1), (z0, z1)) = (at(0), at(2));
        for i in 0..=N {
            for j in 0..=N {
                let t = |i: usize, a: f64, b: f64| a + (b - a) * i as f64 / N as f64;
                out.push((t(i, x0, x1), t(j, z0, z1)));
            }
        }
        out
    }
}

fn volume(shape: &ConvexGeometry) -> f64 {
    let v = shape.verts();
    let o = v[0];
    shape
        .faces()
        .map(|f| {
            let at = |k: usize| v[f.indices[k] as usize] - o;
            (1..f.indices.len() - 1).map(|k| at(0).dot(at(k).cross(at(k + 1)))).sum::<f64>()
        })
        .sum::<f64>()
        .abs()
        / 6.0
}

/// A brush's planes in the world, each with its face's material.
fn world_planes(rec: &Map) -> Vec<Map> {
    if brush_has_geometry(rec) {
        translate_planes(&planes_of(rec), DVec3::from_array(pos_of(rec)))
    } else {
        box_face_planes(rec)
    }
}

fn pos_of(rec: &Map) -> [f64; 3] {
    let p = rec.get("pos").and_then(Value::as_array);
    std::array::from_fn(|k| p.and_then(|p| p.get(k)).and_then(float).unwrap_or(0.0))
}

/// A box turned by a quarter about `axis` is a box again: its planes take the tag of the
/// side each now faces, and its textures the quarter turns that keep them
/// lying as they did.
fn box_again(rec: &mut Map, axis: DVec3) {
    let pos = pos_of(rec);
    let mut plain = Map::new();
    plain.insert("pos", Value::vec3(pos));
    plain.insert("size", rec.get("size").cloned().unwrap_or(Value::Null));
    let sides = box_face_planes(&plain);
    let Some(planes) = planes_mut(rec) else { return };
    for p in planes.iter_mut().filter_map(Value::as_object_mut) {
        let n = plane_nd(p).0;
        let Some(side) = sides.iter().find(|s| plane_nd(s).0.dot(n) > 0.99) else { continue };
        let tag = side.get("face").cloned().unwrap_or(Value::Null);
        let ((u, v), (a, b)) = (plane_uv_axes(p), plane_uv_axes(side));
        let turns: [(f64, DVec3, DVec3); 4] = [(0.0, a, b), (90.0, b * -1.0, a), (180.0, a * -1.0, b * -1.0), (270.0, b, a * -1.0)];
        // (Sides differ in which way round they are: where no turn has both
        // axes right, the one along the turn's axis, which stays put, is.)
        let still = |a: DVec3| if a.dot(axis).abs() > 0.9 { 2.0 } else { 1.0 };
        let fit = |t: &(f64, DVec3, DVec3)| still(u) * t.1.dot(u) + still(v) * t.2.dot(v);
        let best = turns.iter().fold(&turns[0], |m, t| if fit(t) > fit(m) + 1e-6 { t } else { m }).0;
        if best != 0.0 {
            let was = p.get("uv_angle").and_then(float).unwrap_or(0.0);
            match (was + best).rem_euclid(360.0) {
                0.0 => p.remove("uv_angle"),
                a => p.insert("uv_angle", Value::Float(a)),
            };
        }
        p.insert("face", tag);
    }
    brush::drop_geometry(rec);
    let whole = |v: &Value| Value::Array(v.as_array().into_iter().flatten().map(|x| Value::Float(tidy(float(x).unwrap_or(0.0)))).collect());
    for key in ["pos", "size"] {
        if let Some(v) = rec.get(key).map(whole) {
            rec.insert(key, v);
        }
    }
}

/// `v`, or the sixty-fourth it is a rounding error from.
fn tidy(v: f64) -> f64 {
    let r = (v * 64.0).round() / 64.0;
    if (r - v).abs() < 1e-6 { r } else { v }
}

/// Whether `v` has the string `id` anywhere in it.
fn says(v: &Value, id: &str) -> bool {
    match v {
        Value::Str(s) => s == id,
        Value::Array(a) => a.iter().any(|v| says(v, id)),
        Value::Object(m) => m.iter().any(|(_, v)| says(v, id)),
        _ => false,
    }
}

impl Editor {
    /// Rotate 90°: the selection and its group mates a quarter turn about
    /// their middle, clockwise as `view` shows it (`back`: the other way).
    /// How many turned.
    pub fn quarter_turn(&mut self, view: ViewKind, back: bool) -> usize {
        let group = self.movable(&self.selection.clone());
        let Some(centre) = self.selection_centre().filter(|_| !group.is_empty()) else { return 0 };
        let (centre, axis) = (DVec3::from_array(centre), Self::rotate_axis(view));
        // (A view with y up turns the axes' way anticlockwise.)
        let angle = if view.y_up() != back { -90.0 } else { 90.0 };
        self.begin("Rotate 90°");
        let mut n = 0;
        for o in group {
            n += usize::from(match o {
                ObjectRef::Brush(h) => self.edit_brush(h, |r| {
                    let was_box = !brush_has_geometry(r) && !is_curve(r);
                    crate::gizmo::turned(r, angle, axis, centre, true);
                    if was_box && brush_has_geometry(r) {
                        box_again(r, axis);
                    }
                }),
                ObjectRef::Thing(h) => self.edit_thing(h, |r| {
                    crate::gizmo::turned(r, angle, axis, centre, false);
                    let p = pos_of(r).map(tidy);
                    r.insert("pos", Value::vec3(p));
                }),
            });
        }
        self.commit();
        n
    }

    /// What Drop to Floor lowers `o` as.
    fn drop_hull(&self, o: ObjectRef) -> Option<Hull> {
        match o {
            ObjectRef::Brush(h) => {
                let rec = self.world.brushes.record(h)?;
                if !is_curve(rec) {
                    if let Some(s) = brush_shape(rec) {
                        return Some(Hull::of(&s));
                    }
                }
                let (lo, hi) = brush_bounds(rec);
                Some(Hull::cuboid(lo, hi))
            }
            ObjectRef::Thing(h) => {
                let r = self.world.things.row(h)?;
                let (kind, props) = (&*self.world.things.kind[r], &self.world.things.props[r]);
                let p = self.world.things.pos[r];
                let mut half = thing_half_extents(props);
                let (mut down, mut up) = (half[1], half[1]);
                if kind == "monster" && !props.contains_key("sprite_height") {
                    half = [half[0], 64.0, half[2]];
                    (down, up) = (64.0, 64.0);
                } else if let Some((path, scale, turn)) = drawn_model(kind, props) {
                    if let Some(shape) = self.shapes.models.get(path).and_then(|m| m.as_ref()) {
                        if let (Some((a, b)), Some((c, d))) = (model_rect(shape, scale, turn, (0, 1)), model_rect(shape, scale, turn, (2, 1))) {
                            let (lo, hi) = ([p.x + a[0], p.y + a[1], p.z + c[0]], [p.x + b[0], p.y + b[1], p.z + d[0]]);
                            return Some(Hull::cuboid(lo, hi));
                        }
                    }
                    if kind == "playerstart" {
                        (down, up) = (64.0, 64.0);
                    }
                } else if props.get("sprite_size").is_none() && kind == "pickup" {
                    (down, up) = (16.0, 16.0);
                }
                Some(Hull::cuboid([p.x - half[0], p.y - down, p.z - half[2]], [p.x + half[0], p.y + up, p.z + half[2]]))
            }
        }
    }

    /// Drop to Floor: how far each selected object comes down (a negative
    /// one is raised out of the floor it is sunk in). Brushes, and what is
    /// selected or grouped with them, come down as one; entities alone each
    /// on their own. `ground` is the terrain's height at `x`, `z`.
    pub fn drops(&self, ground: &dyn Fn(f64, f64) -> Option<f64>) -> Result<Vec<(ObjectRef, f64)>, String> {
        let all = self.movable(&self.selection);
        if all.is_empty() {
            return Err("Drop to Floor: select something first".into());
        }
        let mut groups: Vec<Vec<ObjectRef>> = Vec::new();
        if all.iter().any(|o| matches!(o, ObjectRef::Brush(_))) {
            groups.push(all.clone());
        } else {
            for &o in &all {
                if !groups.iter().any(|g| g.contains(&o)) {
                    groups.push(self.movable(&[o]));
                }
            }
        }
        let floors: Vec<(Option<Hull>, &Map)> = (self.world.brushes.records.iter().enumerate())
            .filter(|(r, rec)| {
                let solid = fio_physics::classify::is_solid_world_brush(rec) || (is_curve(rec) && !rec.get("hidden").is_some_and(Value::truthy));
                solid && !all.contains(&ObjectRef::Brush(self.world.brushes.handle(*r)))
            })
            .map(|(_, rec)| (if is_curve(rec) { None } else { brush_shape(rec).map(|s| Hull::of(&s)) }, rec))
            .collect();
        let mut out = Vec::new();
        for g in groups {
            let hulls: Vec<Hull> = g.iter().filter_map(|o| self.drop_hull(*o)).collect();
            let (lo, hi) = hulls.iter().map(Hull::y_range).fold((f64::INFINITY, f64::NEG_INFINITY), |a, b| (a.0.min(b.0), a.1.max(b.1)));
            // What reaches higher than its middle is a wall beside it, not a
            // floor under it.
            let middle = (lo + hi) * 0.5;
            let mut gap = f64::INFINITY;
            for h in &hulls {
                let mut meet = |x: f64, z: f64, top: f64| {
                    if top <= middle.max(lo + TOUCH) {
                        if let Some((bottom, _)) = h.along_y(x, z) {
                            gap = gap.min(bottom - top);
                        }
                    }
                };
                for (floor, rec) in &floors {
                    match floor {
                        Some(f) if h.over(f) => {
                            for (x, z) in h.places(f) {
                                if let Some((_, top)) = f.along_y(x, z) {
                                    meet(x, z, top);
                                }
                            }
                        }
                        Some(_) => {}
                        None => {
                            for (x, z) in h.spread() {
                                let from = DVec3::new(x, middle, z);
                                if let Some((t, _)) = patch_mesh::world_hit(rec, from, DVec3::new(0.0, -1.0, 0.0), false) {
                                    meet(x, z, middle - t);
                                }
                            }
                        }
                    }
                }
                for (x, z) in h.spread() {
                    if let Some(top) = ground(x, z) {
                        meet(x, z, top);
                    }
                }
            }
            if gap.is_finite() && gap.abs() > TOUCH {
                out.extend(g.iter().map(|o| (*o, tidy(gap))));
            } else if !gap.is_finite() && hulls.len() == g.len() && all.len() == g.len() {
                return Err("Drop to Floor: there is nothing below to land on".into());
            }
        }
        Ok(out)
    }

    /// Move each object down by its own distance, as one step.
    pub fn lower(&mut self, by: &[(ObjectRef, f64)]) -> usize {
        self.begin("Drop to Floor");
        for (o, down) in by {
            self.translate_world(*o, &[Value::Float(0.0), Value::Float(-down), Value::Float(0.0)]);
        }
        self.commit();
        by.len()
    }

    /// How far each selected object is from the grid, those that are off it:
    /// along each axis, whichever of a brush's or curve's two sides is nearer
    /// goes to the nearest line, so that nothing changes size; an entity goes
    /// by its position. What is grouped goes as one, by its brushes if it has
    /// any.
    pub fn off_grid(&self) -> Vec<(ObjectRef, DVec3)> {
        let g = self.grid.size as f64;
        let mut done: HashSet<ObjectRef> = HashSet::new();
        let mut out = Vec::new();
        for o in self.selection.iter().filter(|o| !self.is_locked(**o)) {
            if done.contains(o) {
                continue;
            }
            let group = self.movable(&[*o]);
            done.extend(&group);
            let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
            for m in &group {
                let ObjectRef::Brush(h) = m else { continue };
                let Some(rec) = self.world.brushes.record(*h) else { continue };
                let (a, b) = brush_bounds(rec);
                for k in 0..3 {
                    (lo[k], hi[k]) = (lo[k].min(a[k]), hi[k].max(b[k]));
                }
            }
            if lo[0] > hi[0] {
                let ObjectRef::Thing(h) = o else { continue };
                let Some(row) = self.world.things.row(*h) else { continue };
                lo = self.world.things.pos[row].to_array();
                hi = lo;
            }
            let to = |v: f64| (v / g).round() * g - v;
            let by = DVec3::from_array(std::array::from_fn(|k| {
                let (a, b) = (to(lo[k]), to(hi[k]));
                let by = tidy(if b.abs() < a.abs() { b } else { a });
                if by.abs() < 1e-6 || !by.is_finite() { 0.0 } else { by }
            }));
            if by != DVec3::ZERO {
                out.extend(group.into_iter().map(|o| (o, by)));
            }
        }
        out
    }

    /// Move what is off the grid onto it ([`Editor::off_grid`]), as one
    /// step, with snapping on. How many moved.
    pub fn snap_selection(&mut self) -> usize {
        let by = self.off_grid();
        self.begin("Snap to Grid");
        for (o, d) in &by {
            // (Whole numbers stay whole in the map.)
            let v = d.to_array().map(|v| if v.fract() == 0.0 { Value::Int(v as i64) } else { Value::Float(v) });
            self.translate_world(*o, &v);
        }
        self.commit();
        self.grid.snap = true;
        by.len()
    }

    /// Whether anything in the map refers to `h` by its UUID, or it has
    /// wires of its own.
    fn referred(&self, h: Handle) -> bool {
        let Some(id) = self.world.brushes.record(h).and_then(|r| r.get("id")).and_then(Value::as_str) else { return false };
        !crate::link::wires_of(&self.world, ObjectRef::Brush(h)).is_empty()
            || self.world.brushes.records.iter().any(|r| r.iter().any(|(k, v)| !(k == "id" && v.as_str() == Some(id)) && says(v, id)))
            || self.world.things.props.iter().any(|p| p.iter().any(|(_, v)| says(v, id)))
    }

    /// Merge: the selected brushes become the first of them, if together
    /// they are one convex solid with no gap or dent. The brush with wires
    /// is the one kept, so that what is aimed at it still reaches it. How
    /// many there were, or why nothing was done.
    pub fn merge(&mut self) -> Result<usize, String> {
        let picked: Vec<Handle> = (self.selection.iter())
            .filter_map(|o| if let ObjectRef::Brush(h) = o { Some(*h) } else { None })
            .collect();
        let n = picked.len();
        if n < 2 {
            return Err("Merge: select two or more brushes that touch".into());
        }
        if n > MOST_MERGED {
            return Err(format!("Merge: at most {MOST_MERGED} brushes at once"));
        }
        let recs: Vec<Map> = picked.iter().filter_map(|h| self.world.brushes.record(*h).cloned()).collect();
        if recs.len() != n {
            return Err("Merge: a selected brush is gone".into());
        }
        if picked.iter().any(|h| self.is_locked(ObjectRef::Brush(*h))) {
            return Err("Merge: a selected brush is locked".into());
        }
        if recs.iter().any(is_curve) {
            return Err("Merge: curves cannot be merged".into());
        }
        let cuts = |r: &Map| r.get("operation").and_then(Value::as_str) == Some("subtract");
        if recs.iter().any(|r| cuts(r) != cuts(&recs[0])) {
            return Err("Merge: a cutting brush and a solid one cannot be merged".into());
        }
        let wired: Vec<usize> = (0..n).filter(|&i| self.referred(picked[i])).collect();
        if wired.len() > 1 {
            return Err(format!("Merge: {} of these brushes have connections of their own, and one brush can keep only one set", wired.len()));
        }
        if recs.iter().any(|r| kinds::has_behaviour(r) || kinds::has_shader(r)) {
            return Err("Merge: only plain brushes can be merged, not triggers, movers, water or the like".into());
        }
        let keep = wired.first().copied().unwrap_or(0);
        let shapes: Option<Vec<_>> = recs.iter().map(brush_shape).collect();
        let Some(shapes) = shapes else { return Err("Merge: a selected brush has no solid shape".into()) };
        let points: Vec<DVec3> = shapes.iter().flat_map(|s| s.verts().iter().copied()).collect();
        let before = recs[keep].clone();
        let mut rec = before.clone();
        let whole = brush::rebuild_brush_from_points(&mut rec, &points).then(|| brush_shape(&rec)).flatten();
        let Some(whole) = whole else { return Err("Merge: the brushes do not make one solid".into()) };
        // What the brushes leave of it is a gap or a dent.
        let size = volume(&whole);
        let mut left = vec![rec.clone()];
        for s in &shapes {
            let mut outside = Vec::new();
            for mut piece in left {
                for f in s.faces() {
                    let d = f.normal.dot(s.verts()[f.indices[0] as usize]);
                    let mut out = piece.clone();
                    if clip_brush(&mut out, f.normal, d, true, None, None) {
                        outside.push(out);
                        clip_brush(&mut piece, f.normal, d, false, None, None);
                    } else if brush_shape(&piece).is_none_or(|p| p.verts().iter().all(|v| f.normal.dot(*v) >= d - TOUCH)) {
                        // All of it is beyond this side.
                        outside.push(piece);
                        break;
                    }
                }
            }
            left = outside;
            if left.len() > 4096 {
                return Err("Merge: these brushes are too intricate to merge at once".into());
            }
        }
        let gap: f64 = left.iter().filter_map(brush_shape).map(|s| volume(&s)).sum();
        if gap > size * 1e-6 {
            return Err("Merge: together these brushes leave a gap or a dent, and one brush cannot have either".into());
        }
        // Each side has the look of the brush it came from.
        let sources: Vec<Map> = std::iter::once(&recs[keep]).chain(&recs).flat_map(world_planes).collect();
        let pos = DVec3::from_array(pos_of(&rec));
        for p in planes_mut(&mut rec).into_iter().flatten().filter_map(Value::as_object_mut) {
            let (nrm, d) = plane_nd(p);
            let d = d + nrm.dot(pos);
            let same = |s: &&Map| {
                let (m, e) = plane_nd(s);
                m.dot(nrm) > 1.0 - 1e-6 && (e - d).abs() < 0.01
            };
            let Some(s) = sources.iter().find(same) else { continue };
            for key in ["texture", "uv_scale", "uv_shift", "uv_angle", "uv_natural", "uv_u", "uv_v"] {
                match s.get(key) {
                    Some(v) => p.insert(key, v.clone()),
                    None => p.remove(key),
                };
            }
        }
        settle(&before, &mut rec);
        self.begin("Merge");
        self.edit_brush(picked[keep], |r| *r = rec);
        for (i, h) in picked.iter().enumerate() {
            if i != keep {
                self.remove_obj(ObjectRef::Brush(*h));
            }
        }
        self.set_selection([ObjectRef::Brush(picked[keep])]);
        self.commit();
        Ok(n)
    }
}
