//! The derived surface of a convex brush (`ConvexGeometry` in
//! `engine/brush_geometry.py`), laid out flat for bulk use.

use std::sync::OnceLock;

use fio_json::{Map, Value};
use fio_math::DVec3;

use crate::kernel::{self, cross, dot, plane_nd, EPS};
use crate::planes::{plane_uv_axes_opt, render_uv_axes};
use crate::py::{key_bits, num, py_round};

/// Compact, upload-ready mesh of a convex solid: unique corners, and each
/// face's ring as a range of `indices` (CCW about its outward normal).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ConvexMesh {
    /// Welded corners, first-seen order (Python's `verts`).
    pub verts: Vec<DVec3>,
    /// Face `f`'s ring is `indices[face_start[f]..face_start[f + 1]]`.
    pub face_start: Vec<u32>,
    pub indices: Vec<u32>,
    /// Index of the plane that produced each face.
    pub face_plane: Vec<u32>,
    /// Each face's unit normal (its plane's normal, normalised).
    pub face_normal: Vec<DVec3>,
}

impl ConvexMesh {
    #[inline]
    pub fn face_count(&self) -> usize {
        self.face_plane.len()
    }
    #[inline]
    pub fn ring(&self, face: usize) -> &[u32] {
        &self.indices[self.face_start[face] as usize..self.face_start[face + 1] as usize]
    }
    /// The ring's corners.
    pub fn ring_points(&self, face: usize) -> Vec<DVec3> {
        self.ring(face).iter().map(|&i| self.verts[i as usize]).collect()
    }
}

/// One derived face, borrowed from its [`ConvexGeometry`] (the Python face
/// dict: `plane`, `indices`, `normal`, plus its plane's `texture`,
/// `uv_scale`, `face` and `uv_axes`).
#[derive(Clone, Copy, Debug)]
pub struct Face<'a> {
    pub index: usize,
    pub plane: usize,
    pub indices: &'a [u32],
    pub normal: DVec3,
    /// The face's own plane record (the geometry's copy).
    pub record: &'a Map,
    /// The texture basis the plane carries (`uv_u`/`uv_v`), if any.
    pub uv_axes: Option<(DVec3, DVec3)>,
}

impl<'a> Face<'a> {
    /// `face['texture']` (raw value; `None` if absent or null).
    pub fn texture(&self) -> Option<&'a Value> {
        crate::py::get_some(self.record, "texture")
    }
    pub fn texture_str(&self) -> Option<&'a str> {
        self.record.get("texture").and_then(Value::as_str)
    }
    pub fn uv_scale(&self) -> Option<&'a Value> {
        crate::py::get_some(self.record, "uv_scale")
    }
    /// `face['face']`, the box tag.
    pub fn tag(&self) -> Option<&'a Value> {
        crate::py::get_some(self.record, "face")
    }
    pub fn tag_str(&self) -> Option<&'a str> {
        self.record.get("face").and_then(Value::as_str)
    }
    /// `face_key(face)`: the tag when it has one, else `"#<plane>"`.
    pub fn key(&self) -> String {
        face_key(self.record, self.plane)
    }
}

/// `face_key`: a truthy tag (as text), else `"#<plane index>"`.
pub fn face_key(record: &Map, plane: usize) -> String {
    match record.get("face") {
        Some(v) if v.truthy() => crate::py::py_str(v),
        _ => format!("#{plane}"),
    }
}

/// What the player collides with: unit planes `(nx, ny, nz, d)`, fan
/// triangles with their face normal, and the bounds.
#[derive(Clone, Debug, PartialEq)]
pub struct CollisionShape {
    pub planes: Vec<[f64; 4]>,
    pub triangles: Vec<([DVec3; 3], DVec3)>,
    pub bounds: (DVec3, DVec3),
}

/// `triangulate()`'s float32 VBO streams.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Triangulation {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
}

/// A convex solid derived from its plane set. Immutable once built.
#[derive(Clone, Debug)]
pub struct ConvexGeometry {
    /// Owned copies of the plane records it was built from.
    pub planes: Vec<Map>,
    /// Raw (as stored) normals and offsets of `planes`: `plane_arrays()`.
    pub normals: Vec<DVec3>,
    pub offsets: Vec<f64>,
    pub mesh: ConvexMesh,
    face_uv: Vec<Option<(DVec3, DVec3)>>,
    lo: DVec3,
    hi: DVec3,
    edges: OnceLock<Vec<(u32, u32)>>,
    collision: OnceLock<CollisionShape>,
    coll_planes: OnceLock<(Vec<DVec3>, Vec<f64>)>,
}

impl PartialEq for ConvexGeometry {
    fn eq(&self, o: &Self) -> bool {
        self.planes == o.planes && self.mesh == o.mesh
    }
}

impl ConvexGeometry {
    /// `ConvexGeometry(planes)`.
    pub fn new(planes: Vec<Map>) -> Self {
        let (normals, offsets): (Vec<DVec3>, Vec<f64>) = planes.iter().map(plane_nd).unzip();
        let (verts, raw) = kernel::compute_windings_nd(&normals, &offsets, EPS);
        let mut mesh = ConvexMesh { verts, ..Default::default() };
        mesh.face_start.push(0);
        let mut face_uv = Vec::with_capacity(raw.len());
        for f in raw {
            mesh.indices.extend_from_slice(&f.indices);
            mesh.face_start.push(mesh.indices.len() as u32);
            mesh.face_plane.push(f.plane);
            mesh.face_normal.push(f.normal);
            face_uv.push(plane_uv_axes_opt(&planes[f.plane as usize]));
        }
        let (lo, hi) = bounds_of(&mesh.verts);
        ConvexGeometry {
            planes,
            normals,
            offsets,
            mesh,
            face_uv,
            lo,
            hi,
            edges: OnceLock::new(),
            collision: OnceLock::new(),
            coll_planes: OnceLock::new(),
        }
    }

    pub fn from_planes(planes: &[Map]) -> Self {
        Self::new(planes.to_vec())
    }

    #[inline]
    pub fn verts(&self) -> &[DVec3] {
        &self.mesh.verts
    }

    /// `is_valid`: at least four corners and four faces.
    #[inline]
    pub fn is_valid(&self) -> bool {
        self.mesh.verts.len() >= 4 && self.mesh.face_count() >= 4
    }

    #[inline]
    pub fn face_count(&self) -> usize {
        self.mesh.face_count()
    }

    pub fn face(&self, i: usize) -> Face<'_> {
        let plane = self.mesh.face_plane[i] as usize;
        Face {
            index: i,
            plane,
            indices: self.mesh.ring(i),
            normal: self.mesh.face_normal[i],
            record: &self.planes[plane],
            uv_axes: self.face_uv[i],
        }
    }

    pub fn faces(&self) -> impl ExactSizeIterator<Item = Face<'_>> + '_ {
        (0..self.face_count()).map(move |i| self.face(i))
    }

    /// Unique corner pairs `(i, j)`, `i < j`, sorted.
    pub fn edges(&self) -> &[(u32, u32)] {
        self.edges.get_or_init(|| {
            let mut seen = Vec::new();
            for f in 0..self.face_count() {
                let ring = self.mesh.ring(f);
                let count = ring.len();
                for k in 0..count {
                    let (a, b) = (ring[k], ring[(k + 1) % count]);
                    if a == b {
                        continue;
                    }
                    seen.push(if a < b { (a, b) } else { (b, a) });
                }
            }
            seen.sort_unstable();
            seen.dedup();
            seen
        })
    }

    /// `(lo, hi)` of the corners (zeros for an empty solid).
    #[inline]
    pub fn bounds(&self) -> (DVec3, DVec3) {
        (self.lo, self.hi)
    }

    #[inline]
    pub fn center(&self) -> DVec3 {
        (self.lo + self.hi) * 0.5
    }

    #[inline]
    pub fn extents(&self) -> DVec3 {
        self.hi - self.lo
    }

    /// `shape_box`: `(cx, cy, cz, hx, hy, hz)`, each extent floored at 1e-3.
    pub fn shape_box(&self) -> [f64; 6] {
        let c = (self.lo + self.hi) * 0.5;
        let e = self.hi - self.lo;
        let fl = |v: f64| if 1e-3 > v { 1e-3 } else { v };
        [c.x, c.y, c.z, fl(e.x) * 0.5, fl(e.y) * 0.5, fl(e.z) * 0.5]
    }

    /// `shape_bounds`: `(lo..., hi...)` of [`Self::shape_box`].
    pub fn shape_bounds(&self) -> [f64; 6] {
        let [cx, cy, cz, hx, hy, hz] = self.shape_box();
        [cx - hx, cy - hy, cz - hz, cx + hx, cy + hy, cz + hz]
    }

    /// `translated(offset)`: the same solid moved, nothing re-solved.
    pub fn translated(&self, t: DVec3) -> ConvexGeometry {
        let planes: Vec<Map> = self
            .planes
            .iter()
            .zip(&self.normals)
            .zip(&self.offsets)
            .map(|((p, n), d)| {
                let mut q = p.clone();
                q.insert("d", Value::Float(d + dot(*n, t)));
                q
            })
            .collect();
        let offsets = self.offsets.iter().zip(&self.normals).map(|(d, n)| d + dot(*n, t)).collect();
        let mut mesh = self.mesh.clone();
        for v in &mut mesh.verts {
            *v = *v + t;
        }
        let (lo, hi) = bounds_of(&mesh.verts);
        let edges = OnceLock::new();
        if let Some(e) = self.edges.get() {
            let _ = edges.set(e.clone());
        }
        ConvexGeometry {
            planes,
            normals: self.normals.clone(),
            offsets,
            mesh,
            face_uv: self.face_uv.clone(),
            lo,
            hi,
            edges,
            collision: OnceLock::new(),
            coll_planes: OnceLock::new(),
        }
    }

    /// `triangulate()`: fan triangles with planar UVs along each face's
    /// dominant axis (the private `_uv_axes` convention), scaled by its
    /// `uv_scale` (default 1/128), as float32 streams.
    pub fn triangulate(&self) -> Triangulation {
        let mut out = Triangulation::default();
        for face in self.faces() {
            let k = face.indices.len();
            if k < 3 {
                continue;
            }
            let n = face.normal;
            let (ua, va) = dominant_uv_axes(n);
            let (su, sv) = face
                .uv_scale()
                .filter(|v| v.truthy())
                .and_then(|v| {
                    let a = v.as_array()?;
                    Some((num(a.first()?)?, num(a.get(1)?)?))
                })
                .unwrap_or((1.0 / 128.0, 1.0 / 128.0));
            let ring: Vec<DVec3> = face.indices.iter().map(|&i| self.mesh.verts[i as usize]).collect();
            for t in 1..k - 1 {
                for p in [ring[0], ring[t], ring[t + 1]] {
                    out.positions.push([p.x as f32, p.y as f32, p.z as f32]);
                    out.normals.push([n.x as f32, n.y as f32, n.z as f32]);
                    out.uvs.push([(dot(p, ua) * su) as f32, (dot(p, va) * sv) as f32]);
                }
            }
        }
        out
    }

    /// `silhouette(axis1, axis2)`: CCW convex hull of the corners projected
    /// on two world axes (coordinates rounded to 4 decimals, as Python).
    pub fn silhouette(&self, axis1: usize, axis2: usize) -> Vec<(f64, f64)> {
        if self.mesh.verts.is_empty() {
            return Vec::new();
        }
        let pts: Vec<(f64, f64)> = self.mesh.verts.iter().map(|v| (v[axis1], v[axis2])).collect();
        convex_hull_2d(&pts)
    }

    /// `collision_triangles()`: one fan per face, with the face normal.
    pub fn collision_triangles(&self) -> Vec<([DVec3; 3], DVec3)> {
        let mut tris = Vec::new();
        for face in self.faces() {
            let ring = face.indices;
            let v0 = self.mesh.verts[ring[0] as usize];
            for k in 1..ring.len().saturating_sub(1) {
                tris.push(([v0, self.mesh.verts[ring[k] as usize], self.mesh.verts[ring[k + 1] as usize]], face.normal));
            }
        }
        tris
    }

    pub fn collision_bounds(&self) -> (DVec3, DVec3) {
        (self.lo, self.hi)
    }

    /// `collision_shape()`, built once and shared.
    pub fn collision_shape(&self) -> &CollisionShape {
        self.collision.get_or_init(|| {
            let planes = self
                .normals
                .iter()
                .zip(&self.offsets)
                .map(|(n, d)| {
                    let len = dot(*n, *n).sqrt();
                    if len >= 1e-12 {
                        [n.x / len, n.y / len, n.z / len, *d]
                    } else {
                        [0.0, 1.0, 0.0, *d]
                    }
                })
                .collect();
            CollisionShape { planes, triangles: self.collision_triangles(), bounds: (self.lo, self.hi) }
        })
    }

    /// `contains_point(p, eps)` against the raw plane arrays.
    pub fn contains_point(&self, p: DVec3, eps: f64) -> bool {
        self.normals.iter().zip(&self.offsets).all(|(n, d)| dot(*n, p) - d <= eps)
    }

    /// Face planes (normalised) plus six axis bevels from the corner bounds.
    pub fn collision_planes(&self) -> (&[DVec3], &[f64]) {
        let (n, d) = self.coll_planes.get_or_init(|| {
            let mut normals: Vec<DVec3> = self.normals.iter().map(|n| kernel::normalize(*n)).collect();
            let mut offsets = self.offsets.clone();
            if !self.mesh.verts.is_empty() {
                for axis in 0..3 {
                    let mut pos = DVec3::ZERO;
                    pos[axis] = 1.0;
                    normals.push(pos);
                    offsets.push(self.hi[axis]);
                    let mut neg = DVec3::ZERO;
                    neg[axis] = -1.0;
                    normals.push(neg);
                    offsets.push(-self.lo[axis]);
                }
            }
            (normals, offsets)
        });
        (n, d)
    }

    /// `aabb_penetration(centre, half)`: `None` when clear, else the
    /// minimum-translation `(normal, depth)`.
    pub fn aabb_penetration(&self, c: DVec3, half: DVec3) -> Option<(DVec3, f64)> {
        let h = half.abs();
        let (normals, offsets) = self.collision_planes();
        if offsets.is_empty() {
            return None;
        }
        let mut best: Option<(usize, f64)> = None;
        let mut dists = Vec::with_capacity(offsets.len());
        for (n, d) in normals.iter().zip(offsets) {
            let support = dot(n.abs(), h);
            let dist = dot(*n, c) - d - support;
            if dist > EPS {
                return None;
            }
            dists.push(dist);
        }
        for (k, dist) in dists.iter().enumerate() {
            let depth = -dist;
            if best.map_or(true, |(_, b)| depth < b) {
                best = Some((k, depth));
            }
        }
        best.map(|(k, depth)| (normals[k], depth))
    }
}

fn bounds_of(verts: &[DVec3]) -> (DVec3, DVec3) {
    if verts.is_empty() {
        return (DVec3::ZERO, DVec3::ZERO);
    }
    let mut lo = verts[0];
    let mut hi = verts[0];
    for v in &verts[1..] {
        for a in 0..3 {
            if v[a] < lo[a] {
                lo[a] = v[a];
            }
            if v[a] > hi[a] {
                hi[a] = v[a];
            }
        }
    }
    (lo, hi)
}

/// `_uv_axes`: the triangulation's planar UV axes by dominant normal axis.
pub fn dominant_uv_axes(n: DVec3) -> (DVec3, DVec3) {
    let (ax, ay, az) = (n.x.abs(), n.y.abs(), n.z.abs());
    if az >= ax && az >= ay {
        return (DVec3::new(1.0, 0.0, 0.0), DVec3::new(0.0, -1.0, 0.0));
    }
    if ay >= ax {
        return (DVec3::new(1.0, 0.0, 0.0), DVec3::new(0.0, 0.0, -1.0));
    }
    (DVec3::new(0.0, 0.0, 1.0), DVec3::new(0.0, -1.0, 0.0))
}

/// `_convex_hull_2d`: Andrew's monotone chain over points rounded to 4
/// decimals and deduplicated; CCW.
pub fn convex_hull_2d(points: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let mut pts: Vec<(f64, f64)> = Vec::with_capacity(points.len());
    let mut seen = std::collections::HashSet::new();
    for &(x, y) in points {
        let p = (py_round(x, 4), py_round(y, 4));
        if seen.insert((key_bits(p.0), key_bits(p.1))) {
            pts.push(p);
        }
    }
    pts.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    if pts.len() <= 2 {
        return pts;
    }
    let cr = |o: (f64, f64), a: (f64, f64), b: (f64, f64)| (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0);
    let mut lower: Vec<(f64, f64)> = Vec::new();
    for &p in &pts {
        while lower.len() >= 2 && cr(lower[lower.len() - 2], lower[lower.len() - 1], p) <= 0.0 {
            lower.pop();
        }
        lower.push(p);
    }
    let mut upper: Vec<(f64, f64)> = Vec::new();
    for &p in pts.iter().rev() {
        while upper.len() >= 2 && cr(upper[upper.len() - 2], upper[upper.len() - 1], p) <= 0.0 {
            upper.pop();
        }
        upper.push(p);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

/// `face_uv_projection` result: raw projections and the fit `(origin, span)`.
#[derive(Clone, Debug, PartialEq)]
pub struct UvProjection {
    pub us: Vec<f64>,
    pub vs: Vec<f64>,
    pub u0: f64,
    pub eu: f64,
    pub v0: f64,
    pub ev: f64,
}

/// `face_uv_projection(ring, face)`: planar UVs along the face's basis
/// (its `uv_axes`, else [`render_uv_axes`] of its normal).
pub fn face_uv_projection(ring: &[DVec3], uv_axes: Option<(DVec3, DVec3)>, normal: DVec3) -> UvProjection {
    let (ua, va) = uv_axes.unwrap_or_else(|| render_uv_axes(normal));
    let us: Vec<f64> = ring.iter().map(|p| dot(*p, ua)).collect();
    let vs: Vec<f64> = ring.iter().map(|p| dot(*p, va)).collect();
    let min = |s: &[f64]| s.iter().copied().fold(f64::INFINITY, f64::min);
    let max = |s: &[f64]| s.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let u0 = min(&us);
    let v0 = min(&vs);
    let eu = (max(&us) - u0).max(1e-6);
    let ev = (max(&vs) - v0).max(1e-6);
    UvProjection { us, vs, u0, eu, v0, ev }
}

/// [`face_uv_projection`] for one face of a geometry.
pub fn face_uv_projection_of(convex: &ConvexGeometry, face: usize) -> UvProjection {
    let f = convex.face(face);
    let ring = convex.mesh.ring_points(face);
    face_uv_projection(&ring, f.uv_axes, f.normal)
}

/// `natural_repeats`: one texel per world unit over a face's extent.
pub fn natural_repeats(extent_u: f64, extent_v: f64, texture_size: (f64, f64)) -> (f64, f64) {
    let w = texture_size.0.max(1.0);
    let h = texture_size.1.max(1.0);
    (extent_u / w, extent_v / h)
}

/// `_ray_triangle`: Moller-Trumbore, two-sided; the hit's `t`.
pub fn ray_triangle(o: DVec3, d: DVec3, a: DVec3, b: DVec3, c: DVec3, eps: f64) -> Option<f64> {
    let e1 = b - a;
    let e2 = c - a;
    let p = cross(d, e2);
    let det = dot(e1, p);
    if -eps < det && det < eps {
        return None;
    }
    let inv = 1.0 / det;
    let tvec = o - a;
    let u = dot(tvec, p) * inv;
    if u < -eps || u > 1.0 + eps {
        return None;
    }
    let q = cross(tvec, e1);
    let v = dot(d, q) * inv;
    if v < -eps || u + v > 1.0 + eps {
        return None;
    }
    Some(dot(e2, q) * inv)
}

/// `ray_convex_face`: the nearest face hit (`t > eps`) as `(t, face index)`;
/// with `entering`, only faces facing the ray count.
pub fn ray_convex_face(convex: &ConvexGeometry, o: DVec3, d: DVec3, eps: f64, entering: bool) -> Option<(f64, usize)> {
    let mut best_t = f64::INFINITY;
    let mut best = None;
    for face in convex.faces() {
        if entering && dot(face.normal, d) >= 0.0 {
            continue;
        }
        let ring = face.indices;
        let v0 = convex.mesh.verts[ring[0] as usize];
        for k in 1..ring.len().saturating_sub(1) {
            let a = convex.mesh.verts[ring[k] as usize];
            let b = convex.mesh.verts[ring[k + 1] as usize];
            if let Some(t) = ray_triangle(o, d, v0, a, b, eps) {
                if eps < t && t < best_t {
                    best_t = t;
                    best = Some(face.index);
                }
            }
        }
    }
    best.map(|f| (best_t, f))
}
