//! The CSG core: plane set -> welded corners and outward face rings
//! (`compute_windings` and its helpers in `engine/brush_geometry.py`).
//!
//! Arithmetic follows the Python operation by operation (sequential 3-term
//! dot products, `(a - b) - c` corner sums, Sutherland-Hodgman parameter
//! `da / (da - db)`, round-half-even welding keys) so results match NumPy's
//! float64 to the last bit wherever NumPy's own reductions are sequential.

use fio_math::det;
use std::collections::HashMap;

use fio_json::Map;
use fio_math::DVec3;

use crate::py::num;

/// Half-size of the seed polygon a plane's winding starts from.
pub const BOGUS: f64 = 262144.0;
/// Geometric epsilon (world units): weld distance and "on the plane" band.
pub const EPS: f64 = 1e-4;

/// `_v(n)` then `_normalize`: unit vector, or `(0, 1, 0)` for a (near-)zero one.
#[inline]
pub fn normalize(n: DVec3) -> DVec3 {
    let length = (n.x * n.x + n.y * n.y + n.z * n.z).sqrt();
    if length < 1e-12 {
        return DVec3::new(0.0, 1.0, 0.0);
    }
    DVec3::new(n.x / length, n.y / length, n.z / length)
}

/// `_cross` (the explicit form NumPy's `np.cross` also computes).
#[inline]
pub fn cross(a: DVec3, b: DVec3) -> DVec3 {
    DVec3::new(
        a.y * b.z - a.z * b.y,
        a.z * b.x - a.x * b.z,
        a.x * b.y - a.y * b.x,
    )
}

/// Sequential dot product `a0*b0 + a1*b1 + a2*b2`.
#[inline]
pub fn dot(a: DVec3, b: DVec3) -> f64 {
    a.x * b.x + a.y * b.y + a.z * b.z
}

/// `a @ b` for two 1-D float64 arrays of length 3, as NumPy computes it
/// through OpenBLAS `ddot` on an FMA machine: the scalar tail loop
/// `dot += x[i] * y[i]`, contracted to one fused multiply-add per term.
/// Measured against the oracle's NumPy (scipy-openblas 0.3.34, x86-64 with
/// FMA; `diff/python/blas_dot_model.py`): exact on every sample.
#[inline]
pub fn dot_ddot(a: DVec3, b: DVec3) -> f64 {
    a.z.mul_add(b.z, a.y.mul_add(b.y, a.x * b.x))
}

/// One row of `rows @ n` for an `(m, 3)` float64 matrix and a 3-vector, as
/// NumPy computes it through OpenBLAS `dgemv` (transposed kernel, three-row
/// tail): `a0*x0 + a1*x1 + a2*x2` contracted as
/// `fma(a2, x2, fma(a0, x0, a1*x1))` when `m >= 2`; a one-row matrix goes
/// through the `ddot` form. Measured as [`dot_ddot`].
#[inline]
pub fn dot_gemv_row(row: DVec3, n: DVec3, m: usize) -> f64 {
    if m < 2 {
        return dot_ddot(row, n);
    }
    row.z.mul_add(n.z, row.x.mul_add(n.x, row.y * n.y))
}

/// Newell's polygon normal (unit), `(0, 1, 0)` for a degenerate loop.
pub fn poly_normal(verts: &[DVec3]) -> DVec3 {
    let mut n = [0.0f64; 3];
    let m = verts.len();
    for i in 0..m {
        let a = verts[i];
        let b = verts[(i + 1) % m];
        n[0] += (a.y - b.y) * (a.z + b.z);
        n[1] += (a.z - b.z) * (a.x + b.x);
        n[2] += (a.x - b.x) * (a.y + b.y);
    }
    let n = DVec3::from_array(n);
    let length = dot_ddot(n, n).sqrt();
    if length < 1e-12 {
        return DVec3::new(0.0, 1.0, 0.0);
    }
    n / length
}

/// A plane record's raw `n` (as stored, not normalised) and `d`. A
/// malformed record reads as `n = 0, d = 0` (Python would raise).
#[inline]
pub fn plane_nd(p: &Map) -> (DVec3, f64) {
    let n = p.get("n").and_then(crate::py::vec3).unwrap_or(DVec3::ZERO);
    let d = p.get("d").and_then(num).unwrap_or(0.0);
    (n, d)
}

/// `_base_winding`: a large CCW quad on plane `(n, d)` facing `+n`.
pub fn base_winding(n: DVec3, d: f64) -> Vec<DVec3> {
    let n = normalize(n);
    let org = n * d;
    let a = [n.x.abs(), n.y.abs(), n.z.abs()];
    // np.argmin: the first minimum.
    let mut axis = 0;
    for i in 1..3 {
        if a[i] < a[axis] {
            axis = i;
        }
    }
    let mut up = DVec3::ZERO;
    up[axis] = 1.0;
    let k = dot_ddot(up, n);
    up = up - n * k;
    let len = dot_ddot(up, up).sqrt();
    up = up / len;
    let mut right = cross(n, up);
    up *= BOGUS;
    right *= BOGUS;
    vec![
        org - right - up,
        org + right - up,
        org + right + up,
        org - right + up,
    ]
}

/// `_clip_winding`: Sutherland-Hodgman, keeping `dot(n, p) <= d`.
pub fn clip_winding(verts: &[DVec3], n: DVec3, d: f64, eps: f64, out: &mut Vec<DVec3>) {
    out.clear();
    let m = verts.len();
    if m == 0 {
        return;
    }
    // Distances once per vertex, as the batched `verts @ n - d`.
    let mut dists = [0.0f64; 64];
    let mut heap;
    let dists: &mut [f64] = if m <= 64 {
        &mut dists[..m]
    } else {
        heap = vec![0.0; m];
        &mut heap[..]
    };
    for (i, v) in verts.iter().enumerate() {
        dists[i] = dot_gemv_row(*v, n, m) - d;
    }
    for i in 0..m {
        let da = dists[i];
        if da <= eps {
            out.push(verts[i]);
        }
        let nxt = if i + 1 == m { 0 } else { i + 1 };
        let db = dists[nxt];
        if (da < -eps && db > eps) || (da > eps && db < -eps) {
            let a = verts[i];
            let b = verts[nxt];
            let t = da / (da - db);
            out.push(a + (b - a) * t);
        }
    }
}

/// `_weld`: deduplicate points by their round-half-even quantisation at
/// `1 / eps`; returns the unique points (first-seen order) and the remap.
pub fn weld(points: &[DVec3], eps: f64) -> (Vec<DVec3>, Vec<u32>) {
    let scale = 1.0 / eps.max(1e-9);
    let mut unique: Vec<DVec3> = Vec::new();
    let mut index = Vec::with_capacity(points.len());
    let mut lookup: HashMap<(i64, i64, i64), u32> = HashMap::with_capacity(points.len());
    for p in points {
        let key = (
            (p.x * scale).round_ties_even() as i64,
            (p.y * scale).round_ties_even() as i64,
            (p.z * scale).round_ties_even() as i64,
        );
        let idx = *lookup.entry(key).or_insert_with(|| {
            unique.push(*p);
            (unique.len() - 1) as u32
        });
        index.push(idx);
    }
    (unique, index)
}

/// One face of [`compute_windings`]' output.
#[derive(Clone, Debug, PartialEq)]
pub struct RawFace {
    pub plane: u32,
    pub normal: DVec3,
    pub indices: Vec<u32>,
}

/// `compute_windings(planes, eps)`: unique corners and the outward rings of
/// every plane that contributes a surface (others are omitted).
pub fn compute_windings_nd(
    normals: &[DVec3],
    offsets: &[f64],
    eps: f64,
) -> (Vec<DVec3>, Vec<RawFace>) {
    let count = normals.len();
    if count == 0 {
        return (Vec::new(), Vec::new());
    }
    let mut raw: Vec<(u32, DVec3, usize)> = Vec::new();
    let mut all_points: Vec<DVec3> = Vec::new();
    let mut w: Vec<DVec3> = Vec::with_capacity(16);
    let mut scratch: Vec<DVec3> = Vec::with_capacity(16);
    for i in 0..count {
        let n_i = normalize(normals[i]);
        w.clear();
        w.extend(base_winding(n_i, offsets[i]));
        for j in 0..count {
            if i == j {
                continue;
            }
            clip_winding(&w, normals[j], offsets[j], eps, &mut scratch);
            std::mem::swap(&mut w, &mut scratch);
            if w.len() < 3 {
                break;
            }
        }
        if w.len() < 3 {
            continue;
        }
        if dot_ddot(poly_normal(&w), n_i) < 0.0 {
            w.reverse();
        }
        raw.push((i as u32, n_i, w.len()));
        all_points.extend_from_slice(&w);
    }
    if all_points.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let (verts, remap) = weld(&all_points, eps);
    let mut faces = Vec::with_capacity(raw.len());
    let mut cursor = 0;
    for (plane, n, len) in raw {
        let indices = &remap[cursor..cursor + len];
        cursor += len;
        let mut dedup: Vec<u32> = Vec::with_capacity(len);
        for &idx in indices {
            if dedup.last() != Some(&idx) {
                dedup.push(idx);
            }
        }
        if dedup.len() >= 2 && dedup[0] == dedup[dedup.len() - 1] {
            dedup.pop();
        }
        if dedup.len() < 3 {
            continue;
        }
        faces.push(RawFace {
            plane,
            normal: n,
            indices: dedup,
        });
    }
    (verts, faces)
}

/// [`compute_windings_nd`] over plane records.
pub fn compute_windings(planes: &[Map], eps: f64) -> (Vec<DVec3>, Vec<RawFace>) {
    let (n, d): (Vec<DVec3>, Vec<f64>) = planes.iter().map(plane_nd).unzip();
    compute_windings_nd(&n, &d, eps)
}

/// `_rotation_matrix(axis, theta)` (rows), `axis` already normalised.
pub fn rotation_matrix_rows(axis: DVec3, theta: f64) -> [[f64; 3]; 3] {
    let (x, y, z) = (axis.x, axis.y, axis.z);
    let c = det::cos(theta);
    let s = det::sin(theta);
    let cc = 1.0 - c;
    [
        [c + x * x * cc, x * y * cc - z * s, x * z * cc + y * s],
        [y * x * cc + z * s, c + y * y * cc, y * z * cc - x * s],
        [z * x * cc - y * s, z * y * cc + x * s, c + z * z * cc],
    ]
}

/// `R @ v` with sequential row dot products.
#[inline]
pub fn mat_vec(r: &[[f64; 3]; 3], v: DVec3) -> DVec3 {
    DVec3::new(
        r[0][0] * v.x + r[0][1] * v.y + r[0][2] * v.z,
        r[1][0] * v.x + r[1][1] * v.y + r[1][2] * v.z,
        r[2][0] * v.x + r[2][1] * v.y + r[2][2] * v.z,
    )
}

/// `R @ v` for a 3x3 float64 matrix, as NumPy computes it through OpenBLAS
/// `dgemv` (each row [`dot_gemv_row`] with three rows).
#[inline]
pub fn mat_vec_gemv(r: &[[f64; 3]; 3], v: DVec3) -> DVec3 {
    let row = |i: usize| DVec3::new(r[i][0], r[i][1], r[i][2]);
    DVec3::new(
        dot_gemv_row(row(0), v, 3),
        dot_gemv_row(row(1), v, 3),
        dot_gemv_row(row(2), v, 3),
    )
}

#[cfg(test)]
mod blas_dot_tests {
    use super::*;

    /// Values NumPy gives on the oracle machine (`diff/python/blas_dot_model.py`):
    /// `V @ n` for a two-row `V`, and `V[0] @ n`, which differ in the last bit.
    #[test]
    fn dot_forms_match_numpy() {
        let rows = [
            DVec3::new(0.1, 0.7, -0.3),
            DVec3::new(123.456, -7.25, 0.001),
        ];
        let n = DVec3::new(0.3, 0.9, 0.11);
        assert_eq!(
            dot_gemv_row(rows[0], n, 2),
            f64::from_bits(0x3FE4_1062_4DD2_F1AA)
        );
        assert_eq!(
            dot_gemv_row(rows[1], n, 2),
            f64::from_bits(0x403E_830C_88A4_7ED0)
        );
        assert_eq!(dot_ddot(rows[0], n), f64::from_bits(0x3FE4_1062_4DD2_F1A9));
        assert_eq!(dot_gemv_row(rows[0], n, 1), dot_ddot(rows[0], n));
    }
}
