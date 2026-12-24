//! The bodies' rows and a step's contacts.
//!
//! Python reference: `engine/physics/soma.py::_Rows` (the arrays
//! `rigid.step` reads and writes) and `engine/physics/rigid.py::Contacts`.
//!
//! Also the few reductions NumPy performs in an order of its own, written
//! once here so every port uses the same one (measured on the reference
//! machine class, AVX-512, NumPy 2.5; see `diff/python/emit_rigid_solver_fixtures.py`):
//!
//! * `np.einsum('ij,ij->i', a, b)` and every einsum whose summed axis is
//!   the last, contiguous one of both operands (`'nij,nj->ni'`,
//!   `'pkj,pj->pk'`, ...): NumPy's SIMD sum of products loads the three
//!   products into one vector and reduces it by halves, so the sum is
//!   `(a0*b0 + a2*b2) + a1*b1` (and never `-0.0`) -- [`dot_c`];
//! * an einsum whose summed axis is strided in one operand
//!   (`'nji,nj->ni'`, `'pkj,pji->pki'`, `'nij,ni->nj'`): the scalar loop,
//!   `((0 + a0*b0) + a1*b1) + a2*b2` -- [`dot_s`];
//! * `np.linalg.norm(v, axis=1)` of 3- or 4-wide rows: `sqrt` of the
//!   squares summed left to right -- [`norm_rows`];
//! * Python's own scalar loops (`*_small`): left to right -- [`dot_p`];
//! * `(m, 3) @ (3, 3)` matmuls (OpenBLAS `dgemm`): fused, in the order
//!   [`gemm_row`] says.

use std::sync::Arc;

use super::{Mat3, Quat};
use crate::mesh_columns::MeshColumns;

/// `_Rows`: one entry per body, in Soma's row order.
#[derive(Debug, Default, Clone)]
pub struct Bodies {
    /// Centres.
    pub position: Vec<[f64; 3]>,
    /// Unit quaternions `(w, x, y, z)`.
    pub orientation: Vec<Quat>,
    pub velocity: Vec<[f64; 3]>,
    /// Angular velocity, radians a second, world axes.
    pub spin: Vec<[f64; 3]>,
    /// Seconds each has been slow enough to rest.
    pub still: Vec<f64>,
    pub awake: Vec<bool>,
    /// `BOX`, `CYLINDER`, `SPHERE`.
    pub kind: Vec<u8>,
    pub half: Vec<[f64; 3]>,
    pub inv_mass: Vec<f64>,
    pub inv_moments: Vec<[f64; 3]>,
    pub friction: Vec<f64>,
    pub restitution: Vec<f64>,
    /// Gravity on.
    pub falls: Vec<bool>,
    /// Velocity lost per second.
    pub damping: Vec<f64>,
    /// Spin lost per second.
    pub spin_damping: Vec<f64>,
    /// Simulated now.
    pub moves: Vec<bool>,
    /// Takes part in contacts.
    pub solid: Vec<bool>,
    /// Solid but never moved by a contact (carried, held).
    pub fixed: Vec<bool>,
    /// A blast's debris (`rigid._need_near`).
    pub coarse: Vec<bool>,
    /// Its own gravity (NaN: the world's).
    pub gravity: Vec<[f64; 3]>,
    /// `meshes`: the Mesh bodies' models and which of them stand as they
    /// were placed this step (`Soma._standing_meshes`); `None` while no
    /// body has one (`_any_mesh`). A standing one meets the others as its
    /// model (`rigid::pairs::mesh_meet`), any other as its box.
    pub meshes: Option<MeshBodies>,
}

/// A Mesh body's model (`PhysicsBody._mesh`, `_mesh_frame`): its triangles
/// as placed in the world when it was registered, prepared
/// (`mesh_columns.prepare(mesh_columns.proxy_triangles(brush))`), and the
/// centre and rotation it had then.
#[derive(Debug, Clone)]
pub struct MeshModel {
    pub mesh: Arc<MeshColumns>,
    pub centre: [f64; 3],
    /// `qmat(q)` of the orientation it was placed with.
    pub placed: Mat3,
}

/// `rows.meshes` as columns: per row its model, if it has one, and whether
/// it is met as its model this step.
#[derive(Debug, Clone, Default)]
pub struct MeshBodies {
    pub model: Vec<Option<Arc<MeshModel>>>,
    /// `row in meshes`: [`stand`](Self::stand)'s answer.
    pub standing: Vec<bool>,
}

/// `Soma.MESH_TILT`'s cosine, `np.cos(np.radians(10.0))`.
pub const MESH_TILT_COS: f64 = 0.984807753012208;

impl MeshBodies {
    /// Whether row `r` is met as its model (`is_mesh[r]`).
    #[inline]
    pub fn is_mesh(&self, r: usize) -> bool {
        self.standing.get(r).copied().unwrap_or(false)
    }

    /// `Soma._standing_meshes()`: the Mesh bodies -- not balls, which roll
    /// and are met as balls -- standing as they were placed: turned less
    /// than `MESH_TILT` from it (`(now @ placed.T)[1, 1] >= cos`). Fills
    /// [`standing`](Self::standing); whether any stands (Python's
    /// `meshes or None`). Allocates nothing once sized.
    pub fn stand(&mut self, kind: &[u8], orientation: &[Quat]) -> bool {
        self.standing.clear();
        self.standing.resize(self.model.len(), false);
        let mut any = false;
        for (i, m) in self.model.iter().enumerate() {
            let Some(m) = m else { continue };
            if kind.get(i).is_none_or(|&k| k == super::SPHERE) {
                continue;
            }
            let now = super::qmat(orientation[i]);
            // (3, 3) @ (3, 3).T: OpenBLAS's row order (`gemm_row`).
            let yy = gemm_row(now[1], m.placed[1], true, 3);
            if yy < MESH_TILT_COS {
                continue;
            }
            self.standing[i] = true;
            any = true;
        }
        any
    }
}

/// One entry of NumPy's `(m, 3) @ (3, 3)` matmul (OpenBLAS `dgemm` on the
/// reference machine): row `a` against column `b` (`b`'s column, or with
/// `transposed` the matrix's row, as `@ M.T` reads it). Measured for m =
/// 1..64: `fma(a2, b2, fma(a1, b1, a0 * b0))`, except one row against a
/// transposed matrix, `fma(a2, b2, fma(a0, b0, a1 * b1))`; the sum starts
/// from `+0.0` (the kernels' cleared accumulator), so it is never `-0.0`.
#[inline]
pub fn gemm_row(a: [f64; 3], b: [f64; 3], transposed: bool, m: usize) -> f64 {
    if transposed && m == 1 {
        a[2].mul_add(b[2], a[0].mul_add(b[0], a[1] * b[1] + 0.0))
    } else {
        a[2].mul_add(b[2], a[1].mul_add(b[1], a[0] * b[0] + 0.0))
    }
}

/// `row @ M` (`transposed` false) or `row @ M.T` for one of `m` rows
/// ([`gemm_row`]).
#[inline]
pub fn matmul_row(a: [f64; 3], m: &Mat3, transposed: bool, rows: usize) -> [f64; 3] {
    let col = |j: usize| {
        if transposed {
            m[j]
        } else {
            [m[0][j], m[1][j], m[2][j]]
        }
    };
    [
        gemm_row(a, col(0), transposed, rows),
        gemm_row(a, col(1), transposed, rows),
        gemm_row(a, col(2), transposed, rows),
    ]
}

impl Bodies {
    pub fn len(&self) -> usize {
        self.position.len()
    }

    pub fn is_empty(&self) -> bool {
        self.position.is_empty()
    }

    /// `awake & moves & ~fixed` for one row.
    #[inline]
    pub fn movable(&self, i: usize) -> bool {
        self.awake[i] && self.moves[i] && !self.fixed[i]
    }

    /// `qmat(orientation)` of `rows` alone, into `out` by row; what `out`
    /// holds for any other row is of no account (nothing, in a debug build).
    pub fn rotations_of(&self, rows: impl IntoIterator<Item = usize>, out: &mut Vec<Mat3>) {
        if cfg!(debug_assertions) {
            out.clear();
        }
        if out.len() < self.len() {
            out.resize(self.len(), [[f64::NAN; 3]; 3]);
        }
        for r in rows {
            out[r] = super::qmat(self.orientation[r]);
        }
    }

    /// `qmat(orientation)` of every body, into `out`.
    pub fn rotations(&self, out: &mut Vec<Mat3>) {
        out.clear();
        out.extend(self.orientation.iter().map(|&q| super::qmat(q)));
    }
}

/// `Contacts`: the contacts of one step. `other` is `-1` for the world.
#[derive(Debug, Default, Clone)]
pub struct Contacts {
    pub body: Vec<u32>,
    pub other: Vec<i32>,
    pub point: Vec<[f64; 3]>,
    /// Pointing into `body`, out of `other`.
    pub normal: Vec<[f64; 3]>,
    /// Closing speed before the impulses (`_solve`'s return).
    pub speed: Vec<f64>,
    /// Depth: as found, then what separation left.
    pub depth: Vec<f64>,
    /// The velocity of what the world has at the point ([`super::carry`]);
    /// shorter than the rest, or empty: it stands still.
    pub surface: Vec<[f64; 3]>,
}

impl Contacts {
    pub fn len(&self) -> usize {
        self.body.len()
    }

    pub fn is_empty(&self) -> bool {
        self.body.is_empty()
    }

    pub fn clear(&mut self) {
        self.body.clear();
        self.other.clear();
        self.point.clear();
        self.normal.clear();
        self.speed.clear();
        self.depth.clear();
        self.surface.clear();
    }

    /// The contacts `range` of `from`, appended in order.
    pub fn extend_from(&mut self, from: &Contacts, range: std::ops::Range<usize>) {
        self.body.extend_from_slice(&from.body[range.clone()]);
        self.other.extend_from_slice(&from.other[range.clone()]);
        self.point.extend_from_slice(&from.point[range.clone()]);
        self.normal.extend_from_slice(&from.normal[range.clone()]);
        self.speed.extend_from_slice(&from.speed[range.clone()]);
        self.depth.extend_from_slice(&from.depth[range]);
    }

    /// Those of `from` that closed (as solved), appended in order.
    pub fn extend_closing(&mut self, from: &Contacts) {
        for k in (0..from.len()).filter(|&k| from.speed[k] < 0.0) {
            self.extend_from(from, k..k + 1);
        }
    }

    /// One contact; its speed is filled in by the solve.
    pub fn push(&mut self, body: usize, other: i64, point: [f64; 3], normal: [f64; 3], depth: f64) {
        self.body.push(body as u32);
        self.other.push(other as i32);
        self.point.push(point);
        self.normal.push(normal);
        self.speed.push(0.0);
        self.depth.push(depth);
    }
}

/// `np.einsum` over a contiguous summed axis (see the module docs).
#[inline]
pub fn dot_c(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((a[0] * b[0] + a[2] * b[2]) + a[1] * b[1]) + 0.0
}

/// `np.einsum` over a strided summed axis (see the module docs).
#[inline]
pub fn dot_s(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((0.0 + a[0] * b[0]) + a[1] * b[1]) + a[2] * b[2]
}

/// A Python scalar `a0*b0 + a1*b1 + a2*b2`.
#[inline]
pub fn dot_p(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// `np.linalg.norm(v, axis=1)` of one 3-wide row.
#[inline]
pub fn norm_rows(v: [f64; 3]) -> f64 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

/// `_cross`.
#[inline]
pub fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

#[inline]
pub fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

#[inline]
pub fn add(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

#[inline]
pub fn scale(a: [f64; 3], s: f64) -> [f64; 3] {
    [a[0] * s, a[1] * s, a[2] * s]
}

/// `max(half)` (`half.max(axis=1)`).
#[inline]
pub fn radius(h: [f64; 3]) -> f64 {
    h[0].max(h[1]).max(h[2])
}

/// `rotation.T @ v` as `np.einsum('nji,nj->ni', rotation, v)`: `v` in the
/// body's frame (strided sum).
#[inline]
pub fn to_local(m: &Mat3, v: [f64; 3]) -> [f64; 3] {
    [
        dot_s([m[0][0], m[1][0], m[2][0]], v),
        dot_s([m[0][1], m[1][1], m[2][1]], v),
        dot_s([m[0][2], m[1][2], m[2][2]], v),
    ]
}

/// `rotation @ v` as `np.einsum('nij,nj->ni', rotation, v)`: back to the
/// world (contiguous sum).
#[inline]
pub fn to_world(m: &Mat3, v: [f64; 3]) -> [f64; 3] {
    [dot_c(m[0], v), dot_c(m[1], v), dot_c(m[2], v)]
}

/// NumPy's `%` on floats (`np.remainder`, Python's sign convention).
#[inline]
pub fn py_mod(a: f64, b: f64) -> f64 {
    let m = a % b;
    if m != 0.0 {
        if (b < 0.0) != (m < 0.0) {
            m + b
        } else {
            m
        }
    } else {
        0.0f64.copysign(b)
    }
}

/// `np.sign`.
#[inline]
pub fn np_sign(x: f64) -> f64 {
    if x > 0.0 {
        1.0
    } else if x < 0.0 {
        -1.0
    } else if x == 0.0 {
        0.0
    } else {
        x
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numpy_orders() {
        // (a0 b0 + a2 b2) + a1 b1 differs from left to right here.
        let a = [1e16, 1.0, -1e16];
        let b = [1.0, 1.0, 1.0];
        assert_eq!(dot_c(a, b), 1.0);
        assert_eq!(dot_p(a, b), 0.0);
        assert_eq!(dot_s(a, b), 0.0);
        assert!(dot_c([-0.0, 0.0, 0.0], [1.0, 1.0, 1.0]).is_sign_positive());
        assert_eq!(py_mod(-0.25, 1.0), 0.75);
        assert_eq!(np_sign(-3.0), -1.0);
    }

    #[test]
    fn contacts_push_and_clear() {
        let mut c = Contacts::default();
        c.push(3, -1, [0.0; 3], [0.0, 1.0, 0.0], 0.5);
        assert_eq!((c.len(), c.other[0], c.depth[0]), (1, -1, 0.5));
        c.clear();
        assert!(c.is_empty());
    }
}
