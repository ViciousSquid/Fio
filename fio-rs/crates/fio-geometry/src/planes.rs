//! Plane records and operations on plane sets: construction, the box's six
//! planes, clipping, rotation/translation/scale, hull rebuilds and metadata
//! carry-over, and plane JSON (`_plane_to_json`).
//!
//! A plane is a `fio_json::Map` (`{'n': [..], 'd': .., 'texture': ..,
//! 'uv_scale': .., 'face': .., 'uv_u': .., 'uv_v': .., 'uv_shift': ..,
//! 'uv_angle': .., 'uv_natural': ..}`), so unknown keys ride along exactly
//! as they do on the Python dicts.

use std::collections::HashSet;

use fio_json::{Map, Value};
use fio_math::DVec3;

pub use crate::kernel::plane_nd;
use crate::kernel::{cross, dot, normalize, rotation_matrix_rows, weld, EPS};
use crate::py::{get_some, key_bits, list_copy, num, pair, pval, py_float, py_round, vec3, vval};

/// Box face tags with their outward normals, in `box_planes` order.
pub const BOX_FACES: [(&str, [f64; 3]); 6] = [
    ("east", [1.0, 0.0, 0.0]),
    ("west", [-1.0, 0.0, 0.0]),
    ("top", [0.0, 1.0, 0.0]),
    ("down", [0.0, -1.0, 0.0]),
    ("north", [0.0, 0.0, 1.0]),
    ("south", [0.0, 0.0, -1.0]),
];

/// `brush_geometry.FACE_TAGS` (the box-plane order).
pub const FACE_TAGS: [&str; 6] = ["east", "west", "top", "down", "north", "south"];

/// Largest corner count a hull rebuild accepts.
pub const MAX_HULL_POINTS: usize = 40;
/// Largest extent a component edit may leave a brush with.
pub const MAX_BRUSH_EXTENT: f64 = 32768.0;
/// Normals this close count as the same box side for metadata carry-over.
pub const FACE_MATCH_DOT: f64 = 0.99;
/// Normals this close count as the same plane.
pub const PLANE_SAME_DOT: f64 = 1.0 - 1e-9;

/// `make_plane(normal, point, texture, uv_scale, face)`.
pub fn make_plane(
    normal: DVec3,
    point: DVec3,
    texture: Option<Value>,
    uv_scale: Option<(f64, f64)>,
    face: Option<Value>,
) -> Map {
    let n = normalize(normal);
    let d = dot(n, point);
    let mut plane = Map::with_capacity(5);
    plane.insert("n", vval(n));
    plane.insert("d", Value::Float(d));
    if let Some(t) = texture {
        plane.insert("texture", t);
    }
    if let Some((u, v)) = uv_scale {
        plane.insert("uv_scale", pval(u, v));
    }
    if let Some(f) = face {
        plane.insert("face", f);
    }
    plane
}

/// `plane_from_points(p1, p2, p3)`: outward normal follows CCW p1->p2->p3.
pub fn plane_from_points(p1: DVec3, p2: DVec3, p3: DVec3) -> Map {
    let n = cross(p2 - p1, p3 - p1);
    make_plane(n, p1, None, None, None)
}

/// `box_planes(pos, size, textures, uv_scale)`: six tagged planes, each
/// face's texture / scale taken from the per-tag dicts when given.
pub fn box_planes(
    pos: DVec3,
    size: DVec3,
    textures: Option<&Map>,
    uv_scale: Option<&Map>,
) -> Vec<Map> {
    let h = size * 0.5;
    BOX_FACES
        .iter()
        .map(|(tag, nrm)| {
            let nrm = DVec3::from_array(*nrm);
            let point = pos + nrm.mul_elem(h);
            let tex = textures.and_then(|t| get_some(t, tag)).cloned();
            let uv = uv_scale.and_then(|t| get_some(t, tag)).and_then(pair);
            make_plane(nrm, point, tex, uv, Some(Value::Str((*tag).to_string())))
        })
        .collect()
}

/// `render_uv_axes(normal)`: the renderer's projection axes by dominant normal.
pub fn render_uv_axes(n: DVec3) -> (DVec3, DVec3) {
    let (ax, ay, az) = (n.x.abs(), n.y.abs(), n.z.abs());
    if ay >= ax && ay >= az {
        return (DVec3::new(1.0, 0.0, 0.0), DVec3::new(0.0, 0.0, -1.0));
    }
    if ax >= az {
        return (DVec3::new(0.0, 0.0, 1.0), DVec3::new(0.0, 1.0, 0.0));
    }
    (DVec3::new(1.0, 0.0, 0.0), DVec3::new(0.0, 1.0, 0.0))
}

/// The plane's own texture basis (`uv_u` and `uv_v`), when it carries one.
pub fn plane_uv_axes_opt(plane: &Map) -> Option<(DVec3, DVec3)> {
    let u = get_some(plane, "uv_u")?;
    let v = get_some(plane, "uv_v")?;
    Some((vec3_loose(u)?, vec3_loose(v)?))
}

fn vec3_loose(v: &Value) -> Option<DVec3> {
    let a = v.as_array()?;
    if a.len() < 3 {
        return None;
    }
    Some(DVec3::new(
        py_float(&a[0])?,
        py_float(&a[1])?,
        py_float(&a[2])?,
    ))
}

/// `plane_uv_axes(plane)`: its basis, else [`render_uv_axes`] of its normal.
pub fn plane_uv_axes(plane: &Map) -> (DVec3, DVec3) {
    plane_uv_axes_opt(plane).unwrap_or_else(|| render_uv_axes(plane_nd(plane).0))
}

/// `_plane_to_json(p)`: the canonical saved form (floats, fixed key order,
/// unknown keys dropped).
pub fn plane_to_json(p: &Map) -> Map {
    let (n, d) = plane_nd(p);
    let mut out = Map::with_capacity(6);
    out.insert("n", vval(n));
    out.insert("d", Value::Float(d));
    if let Some(t) = get_some(p, "texture") {
        out.insert("texture", t.clone());
    }
    if let Some((a, b)) = get_some(p, "uv_scale").and_then(pair) {
        out.insert("uv_scale", pval(a, b));
    }
    if let Some(f) = get_some(p, "face") {
        out.insert("face", f.clone());
    }
    for key in ["uv_u", "uv_v"] {
        if let Some(v) = get_some(p, key).and_then(vec3_loose) {
            out.insert(key, vval(v));
        }
    }
    if let Some((a, b)) = get_some(p, "uv_shift").and_then(pair) {
        out.insert("uv_shift", pval(a, b));
    }
    if let Some(a) = get_some(p, "uv_angle").and_then(py_float) {
        out.insert("uv_angle", Value::Float(a));
    }
    if p.get("uv_natural").is_some_and(Value::truthy) {
        out.insert("uv_natural", Value::Bool(true));
    }
    out
}

/// `translate_planes(planes, delta)`: only each offset changes.
pub fn translate_planes(planes: &[Map], delta: DVec3) -> Vec<Map> {
    planes
        .iter()
        .map(|p| {
            let (n, d) = plane_nd(p);
            let mut q = p.clone();
            // `float(_v(p['n']) @ t)`: a 1-D NumPy dot (OpenBLAS ddot).
            q.insert("d", Value::Float(d + crate::kernel::dot_ddot(n, delta)));
            q
        })
        .collect()
}

/// `rotate_planes(planes, angle_deg, axis, pivot)`: planes and their texture
/// basis turn together (a plane with no basis gets its current one first).
pub fn rotate_planes(planes: &[Map], angle_deg: f64, axis: DVec3, pivot: DVec3) -> Vec<Map> {
    let r = rotation_matrix_rows(normalize(axis), angle_deg.to_radians());
    planes
        .iter()
        .map(|p| {
            let (n, d) = plane_nd(p);
            let point = n * d;
            let n2 = crate::kernel::mat_vec_gemv(&r, n);
            let point2 = crate::kernel::mat_vec_gemv(&r, point - pivot) + pivot;
            let mut q = p.clone();
            q.insert("n", vval(n2));
            // `n2 @ point2`: a 1-D NumPy dot (OpenBLAS ddot).
            q.insert("d", Value::Float(crate::kernel::dot_ddot(n2, point2)));
            let (u, v) = plane_uv_axes(p);
            q.insert("uv_u", vval(crate::kernel::mat_vec_gemv(&r, u)));
            q.insert("uv_v", vval(crate::kernel::mat_vec_gemv(&r, v)));
            q
        })
        .collect()
}

/// `rotate_point(point, angle_deg, axis, pivot)`: the same turn as
/// [`rotate_planes`].
pub fn rotate_point(point: DVec3, angle_deg: f64, axis: DVec3, pivot: DVec3) -> DVec3 {
    let r = rotation_matrix_rows(normalize(axis), angle_deg.to_radians());
    crate::kernel::mat_vec_gemv(&r, point - pivot) + pivot
}

/// `scale_planes(planes, scale, translate)`: the affine map
/// `p' = scale * p + translate` applied to a plane set (renormalised).
pub fn scale_planes(planes: &[Map], scale: DVec3, translate: DVec3) -> Vec<Map> {
    planes
        .iter()
        .map(|p| {
            let (n, d) = plane_nd(p);
            let m = DVec3::new(n.x / scale.x, n.y / scale.y, n.z / scale.z);
            let length = dot(m, m).sqrt();
            if length < 1e-12 {
                return p.clone();
            }
            let mut q = p.clone();
            let d_new = d + dot(m, translate);
            q.insert(
                "n",
                vval(DVec3::new(m.x / length, m.y / length, m.z / length)),
            );
            q.insert("d", Value::Float(d_new / length));
            q
        })
        .collect()
}

/// `_dominant_texture`: the first truthy plane texture.
pub fn dominant_texture(planes: &[Map]) -> Option<Value> {
    planes
        .iter()
        .find_map(|p| p.get("texture").filter(|t| t.truthy()).cloned())
}

/// `_dominant_uv_scale`: the first truthy plane `uv_scale` (a list copy).
pub fn dominant_uv_scale(planes: &[Map]) -> Option<Value> {
    planes
        .iter()
        .find_map(|p| p.get("uv_scale").filter(|t| t.truthy()).map(list_copy))
}

/// `_plane_in_set`: whether `(n, d)` is already one of `planes`.
pub fn plane_in_set(planes: &[Map], n: DVec3, d: f64, eps: f64) -> bool {
    planes.iter().any(|p| {
        let (pn, pd) = plane_nd(p);
        let mut len = dot(pn, pn).sqrt();
        if len < 1e-12 {
            len = 1.0;
        }
        dot(pn, n) / len >= PLANE_SAME_DOT && (pd / len - d).abs() <= eps
    })
}

/// `clip_planes(planes, clip_normal, clip_d, keep_positive, texture,
/// uv_scale, face)`: the plane set of the kept half (input unchanged when
/// the cut plane is already in the set).
pub fn clip_planes(
    planes: &[Map],
    clip_normal: DVec3,
    clip_d: f64,
    keep_positive: bool,
    texture: Option<Value>,
    uv_scale: Option<Value>,
    face: Option<Value>,
) -> Vec<Map> {
    let mut n = normalize(clip_normal);
    let mut d = clip_d;
    if keep_positive {
        n = -n;
        d = -d;
    }
    let mut kept = planes.to_vec();
    if plane_in_set(&kept, n, d, EPS) {
        return kept;
    }
    let texture = texture.or_else(|| dominant_texture(planes));
    let uv_scale = uv_scale
        .or_else(|| dominant_uv_scale(planes))
        .and_then(|v| pair(&v));
    kept.push(make_plane(n, n * d, texture, uv_scale, face));
    kept
}

/// `clip_by_points`: clip by the plane through three points.
pub fn clip_by_points(
    planes: &[Map],
    p1: DVec3,
    p2: DVec3,
    p3: DVec3,
    keep_positive: bool,
) -> Vec<Map> {
    let cut = plane_from_points(p1, p2, p3);
    let (n, d) = plane_nd(&cut);
    clip_planes(planes, n, d, keep_positive, None, None, None)
}

/// `convex_hull_planes(points, eps)`: the supporting planes of the hull of a
/// point cloud (`{'n', 'd'}` records), or empty when degenerate / too many.
pub fn convex_hull_planes(points: &[DVec3], eps: f64) -> Vec<Map> {
    let (pts, _) = weld(points, eps);
    let count = pts.len();
    if !(4..=MAX_HULL_POINTS).contains(&count) {
        return Vec::new();
    }
    let mut normals: Vec<DVec3> = Vec::new();
    let mut offsets: Vec<f64> = Vec::new();
    for a in 0..count - 2 {
        for j in a + 1..count {
            for k in j + 1..count {
                let (pa, pb, pc) = (pts[a], pts[j], pts[k]);
                let n = cross(pb - pa, pc - pa);
                let length = dot(n, n).sqrt();
                if length > 1e-9 {
                    let n = DVec3::new(n.x / length, n.y / length, n.z / length);
                    normals.push(n);
                    offsets.push(dot(n, pa));
                }
            }
        }
    }
    if normals.is_empty() {
        return Vec::new();
    }
    // The centroid: np.mean over axis 0 (a sequential sum, then divide).
    let mut sum = DVec3::ZERO;
    for p in &pts {
        sum = sum + *p;
    }
    let centroid = sum / count as f64;
    for (n, d) in normals.iter_mut().zip(offsets.iter_mut()) {
        if dot(*n, centroid) - *d > 0.0 {
            *n = -*n;
            *d = -*d;
        }
    }
    let mut kept: Vec<(DVec3, f64)> = Vec::new();
    for (n, d) in normals.iter().zip(&offsets) {
        let mut worst = f64::NEG_INFINITY;
        for p in &pts {
            let o = dot(*p, *n) - d;
            if o > worst || o.is_nan() {
                worst = o;
            }
        }
        if worst <= eps {
            kept.push((*n, *d));
        }
    }
    if kept.is_empty() {
        return Vec::new();
    }
    for (n, d) in kept.iter_mut() {
        let axis_like = (0..3).any(|a| (n[a].abs() - 1.0).abs() < 1e-9);
        if axis_like {
            let mut axis = 0;
            for a in 1..3 {
                if n[a].abs() > n[axis].abs() {
                    axis = a;
                }
            }
            let sign = 1.0f64.copysign(n[axis]);
            *n = DVec3::ZERO;
            n[axis] = sign;
            *d = py_round(*d, 6);
        }
    }
    let mut planes = Vec::new();
    let mut seen = HashSet::new();
    for (n, d) in kept {
        let key = (
            key_bits(py_round(n.x, 5)),
            key_bits(py_round(n.y, 5)),
            key_bits(py_round(n.z, 5)),
            key_bits(py_round(d, 4)),
        );
        if !seen.insert(key) {
            continue;
        }
        let mut p = Map::with_capacity(2);
        p.insert("n", vval(n));
        p.insert("d", Value::Float(d));
        planes.push(p);
    }
    if planes.len() < 4 {
        return Vec::new();
    }
    planes
}

/// `carry_plane_metadata(new_planes, old_planes)`: each new plane adopts the
/// material (and texture basis) of the old plane facing most nearly its
/// way; box tags are handed out once; unmatched planes get the dominant
/// texture / scale.
pub fn carry_plane_metadata(new_planes: &mut [Map], old_planes: &[Map]) {
    if old_planes.is_empty() {
        return;
    }
    let old_n: Vec<DVec3> = old_planes
        .iter()
        .map(|p| {
            let n = plane_nd(p).0;
            let mut len = dot(n, n).sqrt();
            if len < 1e-12 {
                len = 1.0;
            }
            n / len
        })
        .collect();
    let fallback_tex = dominant_texture(old_planes);
    let fallback_uv = dominant_uv_scale(old_planes);
    let mut used_tags: Vec<Value> = Vec::new();
    for plane in new_planes.iter_mut() {
        let n = plane.get("n").and_then(vec3).unwrap_or(DVec3::ZERO);
        let mut best = 0;
        let mut best_dot = f64::NEG_INFINITY;
        for (i, on) in old_n.iter().enumerate() {
            let dd = dot(*on, n);
            if dd > best_dot || (i == 0 && dd.is_nan()) {
                best_dot = dd;
                best = i;
            }
        }
        if best_dot >= FACE_MATCH_DOT {
            let src = &old_planes[best];
            for key in ["texture", "uv_natural"] {
                if let Some(v) = get_some(src, key) {
                    plane.insert(key, v.clone());
                }
            }
            if let Some(a) = get_some(src, "uv_angle").and_then(py_float) {
                plane.insert("uv_angle", Value::Float(a));
            }
            for key in ["uv_scale", "uv_shift", "uv_u", "uv_v"] {
                if let Some(v) = get_some(src, key) {
                    plane.insert(key, list_copy(v));
                }
            }
            if let Some(tag) = src.get("face").filter(|t| t.truthy()) {
                if !used_tags.contains(tag) {
                    plane.insert("face", tag.clone());
                    used_tags.push(tag.clone());
                }
            }
        } else {
            if let Some(t) = &fallback_tex {
                plane.insert("texture", t.clone());
            }
            if let Some(u) = &fallback_uv {
                plane.insert("uv_scale", list_copy(u));
            }
        }
    }
}

/// The plane set's normals/offsets as stored (raw).
pub fn plane_arrays(planes: &[Map]) -> (Vec<DVec3>, Vec<f64>) {
    planes.iter().map(plane_nd).unzip()
}

/// `n . p <= d` for every plane (raw arrays), within `eps`.
pub fn inside_all(planes: &[Map], p: DVec3, eps: f64) -> bool {
    planes.iter().all(|pl| {
        let (n, d) = plane_nd(pl);
        dot(n, p) - d <= eps
    })
}

/// Read a plane's offset (`float(p['d'])`).
pub fn plane_d(p: &Map) -> f64 {
    p.get("d").and_then(num).unwrap_or(0.0)
}
