//! Curves: quadratic Bezier patches (`engine/patch_geometry.py`), the parts
//! loading and brush editing need: the authored block (validation and
//! normalisation), surface evaluation, the rough collision mesh, and the
//! derived plane set (`commit`) with the point edits built on it.
//!
//! The drawn surface is [`crate::patch_mesh`], where curves touch
//! [`crate::patch_seams`], and what makes and reshapes them
//! [`crate::patch_tools`].

use fio_json::{Map, Value};
use fio_math::DVec3;

use crate::brush::{self, commit_local_planes, get_convex, invalidate_geometry_cache, Solve};
use crate::kernel::cross;
use crate::planes::{box_planes, dominant_texture, rotate_point, MAX_BRUSH_EXTENT};
use crate::py::{num, py_float_str, py_int, py_str, vval};

pub const KEY: &str = "patch";
pub const DEFAULT_SUBDIVISIONS: i64 = 8;
pub const MIN_SUBDIVISIONS: i64 = 1;
pub const MAX_SUBDIVISIONS: i64 = 32;
pub const MIN_POINTS: i64 = 3;
pub const MAX_POINTS: i64 = 31;
pub const SEAM_KEY: &str = "_seam";
pub const DEFAULT_TEXTURE: &str = "default.png";
pub const FACE_KEY: &str = "curve";
pub const COLLISION_SUBDIVISIONS: usize = 4;
pub const WIRE_SUBDIVISIONS: usize = 4;
const FLAT_THICKNESS: f64 = 2.0;
const MALFORMED: &str = "malformed curve dropped (the brush is kept)";

/// A control grid: `height` rows of `width` points, row-major.
#[derive(Clone, Debug, PartialEq)]
pub struct Grid {
    pub width: usize,
    pub height: usize,
    pub points: Vec<DVec3>,
}

impl Grid {
    #[inline]
    pub fn at(&self, row: usize, col: usize) -> DVec3 {
        self.points[row * self.width + col]
    }

    /// Odd and 3..=31 points each way.
    pub fn is_patch(&self) -> bool {
        valid_size(self.width as i64) && valid_size(self.height as i64)
    }

    pub fn row(&self, r: usize) -> Vec<DVec3> {
        self.points[r * self.width..(r + 1) * self.width].to_vec()
    }

    pub fn col(&self, c: usize) -> Vec<DVec3> {
        (0..self.height).map(|r| self.at(r, c)).collect()
    }

    /// A grid of these rows (all of one length).
    pub fn from_rows(rows: &[Vec<DVec3>]) -> Grid {
        Grid { width: rows.first().map_or(0, Vec::len), height: rows.len(), points: rows.concat() }
    }

    /// Rows become columns.
    pub fn swapped(&self) -> Grid {
        Grid {
            width: self.height,
            height: self.width,
            points: (0..self.width).flat_map(|c| (0..self.height).map(move |r| self.at(r, c))).collect(),
        }
    }

    /// The control points' box, which holds the surface.
    pub fn bounds(&self) -> (DVec3, DVec3) {
        self.points.iter().fold(
            (DVec3::splat(f64::INFINITY), DVec3::splat(f64::NEG_INFINITY)),
            |(lo, hi), p| (lo.min(*p), hi.max(*p)),
        )
    }
}

/// `is_curve(brush)`.
pub fn is_curve(brush: &Map) -> bool {
    brush::is_curve(brush)
}

/// `collides(brush)`: a curve's Collision flag; `true` for anything else.
pub fn collides(brush: &Map) -> bool {
    match brush.get(KEY) {
        Some(Value::Object(p)) => p.get("solid").is_some_and(Value::truthy),
        _ => true,
    }
}

/// `is_nonsolid_curve(brush)`.
pub fn is_nonsolid_curve(brush: &Map) -> bool {
    is_curve(brush) && !collides(brush)
}

fn point_num(v: &Value) -> Option<f64> {
    match v {
        Value::Str(s) => py_float_str(s),
        other => num(other),
    }
}

/// `grid(patch)`: the control points, `None` if the block is malformed.
pub fn grid(patch: &Map) -> Option<Grid> {
    let w = py_int(patch.get("width")?)?;
    let h = py_int(patch.get("height")?)?;
    if w <= 0 || h <= 0 {
        return None;
    }
    let pts = patch.get("points")?.as_array()?;
    if w.checked_mul(h) != i64::try_from(pts.len()).ok() {
        return None;
    }
    let mut points = Vec::with_capacity(pts.len());
    for p in pts {
        let a = p.as_array()?;
        if a.len() != 3 {
            return None;
        }
        points.push(DVec3::new(point_num(&a[0])?, point_num(&a[1])?, point_num(&a[2])?));
    }
    Some(Grid { width: w as usize, height: h as usize, points })
}

fn clamp_sub(v: Option<&Value>) -> i64 {
    let n = v.and_then(py_int).unwrap_or(DEFAULT_SUBDIVISIONS);
    n.clamp(MIN_SUBDIVISIONS, MAX_SUBDIVISIONS)
}

/// `subdivisions(patch)`: `(horizontal, vertical)` per section.
pub fn subdivisions(patch: &Map) -> (usize, usize) {
    match patch.get("subdivisions").filter(|v| v.truthy()).and_then(Value::as_array) {
        Some(a) => (clamp_sub(a.first()) as usize, clamp_sub(a.get(1)) as usize),
        None => (DEFAULT_SUBDIVISIONS as usize, DEFAULT_SUBDIVISIONS as usize),
    }
}

fn valid_size(n: i64) -> bool {
    (MIN_POINTS..=MAX_POINTS).contains(&n) && n % 2 == 1
}

/// `make_patch(points, preset, solid, subdivisions, inverted, cap_texture)`.
/// `None` when the grid is not odd and 3..31 each way.
pub fn make_patch(g: &Grid, preset: &str, solid: bool, subdivisions: Option<&Value>, inverted: bool, cap_texture: bool) -> Option<Map> {
    if !(valid_size(g.width as i64) && valid_size(g.height as i64)) {
        return None;
    }
    let (s0, s1) = match subdivisions.filter(|v| v.truthy()).and_then(Value::as_array) {
        Some(a) => (clamp_sub(a.first()), clamp_sub(a.get(1))),
        None => (DEFAULT_SUBDIVISIONS, DEFAULT_SUBDIVISIONS),
    };
    let mut m = Map::new();
    m.insert("width", Value::Int(g.width as i64));
    m.insert("height", Value::Int(g.height as i64));
    m.insert("points", Value::Array(g.points.iter().map(|p| vval(*p)).collect()));
    m.insert("subdivisions", Value::Array(vec![Value::Int(s0), Value::Int(s1)]));
    m.insert("solid", Value::Bool(solid));
    m.insert("inverted", Value::Bool(inverted));
    m.insert("preset", Value::Str(preset.to_string()));
    m.insert("cap_texture", Value::Bool(cap_texture));
    Some(m)
}

/// `sanitise_patch(patch)`: a well-formed copy, or `None`.
pub fn sanitise_patch(patch: &Value) -> Option<Map> {
    let p = patch.as_object()?;
    let w = match p.get("width") {
        None => 0,
        Some(v) => py_int(v)?,
    };
    let h = match p.get("height") {
        None => 0,
        Some(v) => py_int(v)?,
    };
    if !(valid_size(w) && valid_size(h)) {
        return None;
    }
    let mut probe = p.clone();
    probe.insert("width", Value::Int(w));
    probe.insert("height", Value::Int(h));
    let g = grid(&probe)?;
    if !g.points.iter().all(|q| q.is_finite()) {
        return None;
    }
    let preset = match p.get("preset") {
        None => String::new(),
        Some(v) => py_str(v),
    };
    let flag = |k: &str| p.get(k).is_some_and(Value::truthy);
    make_patch(&g, &preset, flag("solid"), p.get("subdivisions"), flag("inverted"), flag("cap_texture"))
}

// --------------------------------------------------------------------------
// Evaluation
// --------------------------------------------------------------------------

fn basis(t: f64) -> ([f64; 3], [f64; 3]) {
    let s = 1.0 - t;
    ([s * s, 2.0 * s * t, t * t], [-2.0 * s, 2.0 * (s - t), 2.0 * t])
}

/// `evaluate(points3x3, u, v)`: one 3x3 section at `(u, v)`.
pub fn evaluate(points: &[[DVec3; 3]; 3], u: f64, v: f64) -> DVec3 {
    let (bu, _) = basis(u);
    let (bv, _) = basis(v);
    let mut out = DVec3::ZERO;
    for j in 0..3 {
        for i in 0..3 {
            out = out + points[j][i] * (bv[j] * bu[i]);
        }
    }
    out
}

fn section_params(sections: usize, sub: usize) -> Vec<(usize, f64)> {
    let mut out = Vec::with_capacity(sections * sub + 1);
    for s in 0..sections {
        for k in 0..sub {
            out.push((s, k as f64 / sub as f64));
        }
    }
    out.push((sections - 1, 1.0));
    out
}

/// `surface_points(patch, su, sv)`'s grid: positions `(rows, cols)` at the
/// given subdivisions per section (separable: along u, then v).
pub fn surface(g: &Grid, su: usize, sv: usize) -> (usize, usize, Vec<DVec3>) {
    let cu = section_params((g.width - 1) / 2, su.max(1));
    let cv = section_params((g.height - 1) / 2, sv.max(1));
    let cols = cu.len();
    let rows = cv.len();
    // Each control row evaluated along u.
    let mut along = vec![DVec3::ZERO; g.height * cols];
    for r in 0..g.height {
        for (c, &(sec, t)) in cu.iter().enumerate() {
            let (b, _) = basis(t);
            let base = 2 * sec;
            let mut acc = DVec3::ZERO;
            for k in 0..3 {
                acc = acc + g.at(r, base + k) * b[k];
            }
            along[r * cols + c] = acc;
        }
    }
    let mut pos = vec![DVec3::ZERO; rows * cols];
    for (r, &(sec, t)) in cv.iter().enumerate() {
        let (b, _) = basis(t);
        let base = 2 * sec;
        for c in 0..cols {
            let mut acc = DVec3::ZERO;
            for k in 0..3 {
                acc = acc + along[(base + k) * cols + c] * b[k];
            }
            pos[r * cols + c] = acc;
        }
    }
    (rows, cols, pos)
}

/// `surface_points(patch)` at the patch's own subdivisions.
pub fn surface_points(patch: &Map) -> Option<(usize, usize, Vec<DVec3>)> {
    let g = grid(patch).filter(Grid::is_patch)?;
    let (su, sv) = subdivisions(patch);
    Some(surface(&g, su, sv))
}

fn straight(g: &Grid, along_rows: bool, eps: f64) -> bool {
    let scale = g.points.iter().map(|p| p.x.abs().max(p.y.abs()).max(p.z.abs())).fold(0.0f64, f64::max).max(1.0);
    let tol = eps * scale;
    if along_rows {
        // axis 0: down the rows.
        let mut r = 1;
        while r + 1 < g.height {
            for c in 0..g.width {
                let half = (g.at(r - 1, c) + g.at(r + 1, c)) * 0.5;
                let d = (g.at(r, c) - half).abs();
                if d.x > tol || d.y > tol || d.z > tol {
                    return false;
                }
            }
            r += 2;
        }
    } else {
        let mut c = 1;
        while c + 1 < g.width {
            for r in 0..g.height {
                let half = (g.at(r, c - 1) + g.at(r, c + 1)) * 0.5;
                let d = (g.at(r, c) - half).abs();
                if d.x > tol || d.y > tol || d.z > tol {
                    return false;
                }
            }
            c += 2;
        }
    }
    true
}

fn grid_triangles(rows: usize, cols: usize) -> Vec<[usize; 3]> {
    let mut a_list = Vec::new();
    for r in 0..rows - 1 {
        for c in 0..cols - 1 {
            a_list.push(r * cols + c);
        }
    }
    let mut tris: Vec<[usize; 3]> = a_list.iter().map(|&a| [a, a + 1, a + cols]).collect();
    tris.extend(a_list.iter().map(|&a| [a + 1, a + cols + 1, a + cols]));
    tris
}

/// `collision_triangles(brush)`: a solid curve's rough world mesh (one panel
/// along a direction it runs straight), zero-area triangles left out.
pub fn collision_triangles(brush: &Map) -> Vec<([DVec3; 3], DVec3)> {
    let Some(patch) = brush.get(KEY).and_then(Value::as_object) else { return Vec::new() };
    let Some(g) = grid(patch).filter(Grid::is_patch) else { return Vec::new() };
    let (su, sv) = subdivisions(patch);
    let su = if straight(&g, false, 1e-6) { 1 } else { su.min(COLLISION_SUBDIVISIONS) };
    let sv = if straight(&g, true, 1e-6) { 1 } else { sv.min(COLLISION_SUBDIVISIONS) };
    let (rows, cols, mut pos) = surface(&g, su, sv);
    let origin = crate::py::pos_of(brush);
    for p in &mut pos {
        *p = *p + origin;
    }
    let mut out = Vec::new();
    for [a, b, c] in grid_triangles(rows, cols) {
        let v = [pos[a], pos[b], pos[c]];
        let n = cross(v[1] - v[0], v[2] - v[0]);
        let len = (n.x * n.x + n.y * n.y + n.z * n.z).sqrt();
        if len > 1e-9 {
            out.push((v, n / len));
        }
    }
    out
}

// --------------------------------------------------------------------------
// The derived brush
// --------------------------------------------------------------------------

/// `material_texture(brush)`: the texture the curve's planes carry.
pub fn material_texture(brush: &Map) -> Value {
    dominant_texture(&brush::planes_of(brush)).unwrap_or_else(|| Value::Str(DEFAULT_TEXTURE.into()))
}

fn material_fields(brush: &Map) -> Map {
    let planes = brush::planes_of(brush);
    let Some(first) = planes.iter().find(|p| p.get("texture").is_some_and(Value::truthy)) else {
        let mut m = Map::new();
        m.insert("texture", Value::Str(DEFAULT_TEXTURE.into()));
        m.insert("uv_natural", Value::Bool(true));
        return m;
    };
    let mut keep = Map::new();
    for k in ["texture", "uv_scale", "uv_shift", "uv_angle", "uv_natural"] {
        if let Some(v) = first.get(k) {
            keep.insert(k, v.clone());
        }
    }
    keep
}

/// `commit(brush, points, texture)`: re-derive the curve's planes from its
/// control points (re-centred; `pos` moves by as much). `false`, changing
/// nothing, when the grid describes no surface.
pub fn commit(brush: &mut Map, points: Option<&[DVec3]>, texture: Option<Value>) -> bool {
    let Some(Value::Object(old_patch)) = brush.get(KEY).cloned() else { return false };
    let mut patch = old_patch.clone();
    if let Some(pts) = points {
        patch.insert("points", Value::Array(pts.iter().map(|p| vval(*p)).collect()));
    }
    let Some(g) = grid(&patch) else { return false };
    if !g.points.iter().all(|p| p.is_finite()) {
        return false;
    }
    let mut lo = g.points[0];
    let mut hi = g.points[0];
    for p in &g.points {
        lo = lo.min(*p);
        hi = hi.max(*p);
    }
    let ext = hi - lo;
    let max_ext = ext.x.max(ext.y).max(ext.z);
    if max_ext <= 1e-6 || max_ext > MAX_BRUSH_EXTENT {
        return false;
    }
    let centre = (lo + hi) * 0.5;
    let size = DVec3::new(ext.x.max(FLAT_THICKNESS), ext.y.max(FLAT_THICKNESS), ext.z.max(FLAT_THICKNESS));
    let mut planes = box_planes(centre, size, None, None);
    let mut material = material_fields(brush);
    if let Some(t) = texture {
        material.insert("texture", t);
    }
    for plane in &mut planes {
        plane.remove("face");
        for (k, v) in material.iter() {
            plane.insert(k.clone(), v.clone());
        }
    }
    let before = crate::py::pos_of(brush);
    brush.insert(KEY, Value::Object(patch.clone()));
    if !commit_local_planes(brush, &planes, None) {
        brush.insert(KEY, Value::Object(old_patch));
        invalidate_geometry_cache(brush);
        return false;
    }
    let after = crate::py::pos_of(brush);
    let shift = after - before;
    patch.insert("points", Value::Array(g.points.iter().map(|p| vval(*p - shift)).collect()));
    brush.insert(KEY, Value::Object(patch));
    brush.remove("_patch_mesh");
    true
}

/// `world_points(brush)`: control points in world space.
pub fn world_points(brush: &Map) -> Option<Vec<DVec3>> {
    let g = grid(brush.get(KEY)?.as_object()?)?;
    let pos = crate::py::pos_of(brush);
    Some(g.points.iter().map(|p| *p + pos).collect())
}

/// A curve brush's control grid in world space.
pub fn world_grid(brush: &Map) -> Option<Grid> {
    let mut g = grid(brush.get(KEY)?.as_object()?)?;
    let pos = crate::py::pos_of(brush);
    g.points.iter_mut().for_each(|p| *p = *p + pos);
    Some(g)
}

/// Replace a curve's grid with `g`, of any size, given in world space.
/// `false`, changing nothing, when it describes no surface.
pub fn set_world_grid(brush: &mut Map, g: &Grid) -> bool {
    let pos = crate::py::pos_of(brush);
    let points = g.points.iter().map(|p| *p - pos).collect();
    set_grid(brush, &Grid { points, ..*g })
}

/// `set_grid`: [`set_world_grid`] with `g` in the curve's own frame.
pub fn set_grid(brush: &mut Map, g: &Grid) -> bool {
    let Some(Value::Object(old)) = brush.get(KEY).cloned() else { return false };
    if !g.is_patch() {
        return false;
    }
    let mut p = old.clone();
    p.insert("width", Value::Int(g.width as i64));
    p.insert("height", Value::Int(g.height as i64));
    p.insert("points", Value::Array(g.points.iter().map(|q| vval(*q)).collect()));
    brush.insert(KEY, Value::Object(p));
    if commit(brush, None, None) {
        return true;
    }
    brush.insert(KEY, Value::Object(old));
    false
}

/// `set_world_points(brush, points)`.
pub fn set_world_points(brush: &mut Map, points: &[DVec3]) -> bool {
    let pos = crate::py::pos_of(brush);
    let local: Vec<DVec3> = points.iter().map(|p| *p - pos).collect();
    commit(brush, Some(&local), None)
}

/// `set_point(brush, index, world_xyz)`.
pub fn set_point(brush: &mut Map, index: usize, world: DVec3) -> bool {
    let Some(mut pts) = world_points(brush) else { return false };
    if index >= pts.len() {
        return false;
    }
    pts[index] = world;
    set_world_points(brush, &pts)
}

/// `invert(brush)`: show the other side.
pub fn invert(brush: &mut Map) -> bool {
    let Some(Value::Object(p)) = brush.get_mut(KEY) else { return false };
    let inv = p.get("inverted").is_some_and(Value::truthy);
    p.insert("inverted", Value::Bool(!inv));
    invalidate_geometry_cache(brush);
    true
}

/// `set_subdivisions(brush, [h, v])`.
pub fn set_subdivisions(brush: &mut Map, values: &[Value]) -> bool {
    let Some(Value::Object(p)) = brush.get(KEY) else { return false };
    let sub: Vec<i64> = values.iter().map(|v| clamp_sub(Some(v))).collect();
    let cur = subdivisions(p);
    if sub == vec![cur.0 as i64, cur.1 as i64] {
        return false;
    }
    let mut p = p.clone();
    p.insert("subdivisions", Value::Array(sub.into_iter().map(Value::Int).collect()));
    brush.insert(KEY, Value::Object(p));
    invalidate_geometry_cache(brush);
    true
}

/// `set_solid(brush, solid)`.
pub fn set_solid(brush: &mut Map, solid: bool) -> bool {
    let Some(Value::Object(p)) = brush.get(KEY) else { return false };
    if p.get("solid").is_some_and(Value::truthy) == solid {
        return false;
    }
    let mut p = p.clone();
    p.insert("solid", Value::Bool(solid));
    brush.insert(KEY, Value::Object(p));
    invalidate_geometry_cache(brush);
    true
}

/// `rotate(brush, angle_deg, axis, pivot)`: the control points turn.
pub fn rotate(brush: &mut Map, angle_deg: f64, axis: DVec3, pivot: Option<DVec3>) -> bool {
    let pivot = pivot.unwrap_or_else(|| crate::py::pos_of(brush));
    let Some(pts) = world_points(brush) else { return false };
    let turned: Vec<DVec3> = pts.iter().map(|p| rotate_point(*p, angle_deg, axis, pivot)).collect();
    set_world_points(brush, &turned)
}

/// `fit_to_bounds(brush, lo, hi)`: stretch the control points so the
/// curve's bounds become the given box.
pub fn fit_to_bounds(brush: &mut Map, new_lo: DVec3, new_hi: DVec3) -> bool {
    let Some(convex) = get_convex(brush, &Solve) else { return false };
    if !convex.is_valid() {
        return false;
    }
    let (old_lo, old_hi) = convex.bounds();
    let ext = old_hi - old_lo;
    let mut scale = DVec3::ONE;
    for i in 0..3 {
        if ext[i].abs() > 1e-9 {
            let e = if ext[i] == 0.0 { 1.0 } else { ext[i] };
            scale[i] = (new_hi[i] - new_lo[i]) / e;
        }
    }
    let Some(pts) = world_points(brush) else { return false };
    let moved: Vec<DVec3> = pts.iter().map(|p| (*p - old_lo).mul_elem(scale) + new_lo).collect();
    set_world_points(brush, &moved)
}

// --------------------------------------------------------------------------
// What a curve may be
// --------------------------------------------------------------------------

/// Python `uuid.UUID(str(value))` succeeds.
pub fn is_uuid_text(s: &str) -> bool {
    let t = s.replace("urn:", "").replace("uuid:", "");
    let t = t.trim_matches(|c| c == '{' || c == '}').replace('-', "");
    if t.chars().count() != 32 {
        return false;
    }
    // int(hex, 16): whitespace, a sign, digits with single underscores.
    let body = t.trim();
    let (neg, body) = match body.as_bytes().first() {
        Some(b'+') => (false, &body[1..]),
        Some(b'-') => (true, &body[1..]),
        _ => (false, body),
    };
    if body.is_empty() {
        return false;
    }
    let bytes = body.as_bytes();
    let mut all_zero = true;
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'_' {
            if i == 0 || i + 1 == bytes.len() || !bytes[i - 1].is_ascii_hexdigit() || !bytes[i + 1].is_ascii_hexdigit() {
                return false;
            }
        } else if !b.is_ascii_hexdigit() {
            return false;
        } else if b != b'0' {
            all_zero = false;
        }
    }
    !neg || all_zero
}

/// `has_valid_id(brush)`.
pub fn has_valid_id(brush: &Map) -> bool {
    is_uuid_text(&py_str(brush.get("id").unwrap_or(&Value::Null)))
}

/// `sanitise(brush)`: mend a loaded curve (a malformed block is dropped; a
/// missing plane set derived; a non-UUID id replaced via `new_id`). Returns
/// what was dropped, as words for a warning.
pub fn sanitise(brush: &mut Map, new_id: &mut dyn FnMut() -> String) -> Vec<String> {
    if !brush.contains_key(KEY) {
        return Vec::new();
    }
    let Some(patch) = sanitise_patch(brush.get(KEY).unwrap()) else {
        brush.remove(KEY);
        return vec![MALFORMED.to_string()];
    };
    brush.insert(KEY, Value::Object(patch));
    if !brush::brush_has_geometry(brush) && !commit(brush, None, None) {
        brush.remove(KEY);
        return vec![MALFORMED.to_string()];
    }
    let mut problems = Vec::new();
    if !has_valid_id(brush) {
        if let Some(id) = brush.get("id") {
            problems.push(format!("curve id {} (not a UUID; a new one given)", crate::py::py_repr(id)));
        }
        brush.insert("id", Value::Str(new_id()));
    }
    problems
}
