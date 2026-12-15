//! A round shape's points met where the surface touches it.
//!
//! Doom 3 meets a cylinder or sphere clip model with its true surface
//! (`idTraceModel` polygons, `idClip::Contacts`); Soma's round shapes are
//! polygons of points, moved here to where the circle touches.
//!
//! Python reference: `engine/physics/rigid.py::_tangent` (NumPy only; its
//! einsums are summed as NumPy sums them, see `world::dot_np`).

use super::world::{dot_np, mat_t_vec, mat_vec_np, norm_rows, EDGE};
use super::{Mat3, CYLINDER, SPHERE};

/// `_tangent`'s result and scratch.
#[derive(Debug, Default)]
pub struct Tangent {
    /// Per contact: where it is met, how deep, and whether it is kept
    /// (one a rim, or ball, and surface).
    pub point: Vec<[f64; 3]>,
    pub depth: Vec<f64>,
    pub keep: Vec<bool>,
    moved: Vec<Moved>,
}

/// A contact moved to its shape's furthest point: its key for the
/// one-per-rim-and-surface pass.
#[derive(Clone, Copy, Debug)]
struct Moved {
    i: usize,
    owner: usize,
    rim: f64,
    face: [f64; 3],
}

/// `np.sign`.
#[inline]
fn sign(v: f64) -> f64 {
    if v > 0.0 {
        1.0
    } else if v < 0.0 {
        -1.0
    } else {
        v
    }
}

/// `_tangent(kind, half, x, rotation, owner, local, point, normal, depth)`:
/// each contact of a round shape (a rim's points, a ball's) moved to the
/// shape's furthest point against the surface's normal, as deep as that
/// is, and one kept per rim (or ball) and surface. `kind`, `half`, `x`,
/// `rotation` per body; the rest per contact.
#[allow(clippy::too_many_arguments)]
pub fn tangent(
    kind: &[u8],
    half: &[[f64; 3]],
    x: &[[f64; 3]],
    rotation: &[Mat3],
    owner: &[usize],
    local: &[[f64; 3]],
    point: &[[f64; 3]],
    normal: &[[f64; 3]],
    depth: &[f64],
    out: &mut Tangent,
) {
    out.point.clear();
    out.point.extend_from_slice(point);
    out.depth.clear();
    out.depth.extend_from_slice(depth);
    out.keep.clear();
    out.keep.resize(owner.len(), true);
    out.moved.clear();
    for i in 0..owner.len() {
        let o = owner[i];
        let k = kind[o];
        if k != SPHERE && k != CYLINDER {
            continue;
        }
        let n = normal[i];
        let r = &rotation[o];
        let n_local = mat_t_vec(r, [-n[0], -n[1], -n[2]]); // into the surface
        let ball = k == SPHERE;
        let h = half[o];
        let radius = if ball { h[0].max(h[1]).max(h[2]) } else { h[0] };
        // A cylinder: on the rim the point is on, out across it.
        let across = [n_local[0], if ball { n_local[1] } else { 0.0 }, n_local[2]];
        let width = norm_rows(across);
        let side = width > 1e-3 && (ball || n_local[1].abs() < 0.999);
        if !side {
            continue;
        }
        let mut best = [
            across[0] / width * radius,
            across[1] / width * radius,
            across[2] / width * radius,
        ];
        best[1] += if ball { 0.0 } else { sign(local[i][1]) * h[1] };
        let to = {
            let t = mat_vec_np(r, best);
            [x[o][0] + t[0], x[o][1] + t[1], x[o][2] + t[2]]
        };
        let p = point[i];
        let gain = dot_np([p[0] - to[0], p[1] - to[1], p[2] - to[2]], n);
        if !(gain > -EDGE) {
            continue;
        }
        out.point[i] = to;
        out.depth[i] = depth[i] + gain.max(0.0);
        let rim = if ball { 0.0 } else { sign(local[i][1]) };
        let face = [
            (n[0] * 64.0).round_ties_even(),
            (n[1] * 64.0).round_ties_even(),
            (n[2] * 64.0).round_ties_even(),
        ];
        out.moved.push(Moved {
            i,
            owner: o,
            rim,
            face,
        });
    }
    if out.moved.is_empty() {
        return;
    }
    // One a rim (or ball) and surface: the deepest (np.lexsort, stable:
    // owner, rim, face, then deepest first).
    let d = &out.depth;
    out.moved.sort_by(|a, b| {
        let key = |m: &Moved| [m.owner as f64, m.rim, m.face[0], m.face[1], m.face[2], -d[m.i]];
        let (ka, kb) = (key(a), key(b));
        for j in 0..6 {
            match ka[j].partial_cmp(&kb[j]) {
                Some(std::cmp::Ordering::Equal) | None => continue,
                Some(o) => return o,
            }
        }
        std::cmp::Ordering::Equal
    });
    for j in 1..out.moved.len() {
        let (a, b) = (&out.moved[j - 1], &out.moved[j]);
        if a.owner == b.owner && a.rim == b.rim && a.face == b.face {
            out.keep[b.i] = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rigid::{qmat, BOX, UNTURNED};

    /// A ball's contact on a slope moves to the ball's point against the
    /// slope's normal; two on the same surface keep the deeper.
    #[test]
    fn a_ball_on_a_slope_is_met_at_its_tangent_point() {
        let s = 0.5f64.sqrt();
        let n = [s, s, 0.0];
        let mut out = Tangent::default();
        tangent(
            &[SPHERE],
            &[[10.0; 3]],
            &[[0.0; 3]],
            &[qmat(UNTURNED)],
            &[0, 0],
            &[[0.0, -10.0, 0.0], [-10.0, 0.0, 0.0]],
            &[[0.0, -10.0, 0.0], [-10.0, 0.0, 0.0]],
            &[n, n],
            &[1.0, 2.0],
            &mut out,
        );
        assert_eq!(out.keep, vec![false, true]);
        assert!((out.point[1][0] + 10.0 * s).abs() < 1e-12);
    }

    #[test]
    fn a_box_is_left_alone() {
        let mut out = Tangent::default();
        tangent(
            &[BOX],
            &[[1.0; 3]],
            &[[0.0; 3]],
            &[qmat(UNTURNED)],
            &[0],
            &[[1.0, -1.0, 1.0]],
            &[[1.0, -1.0, 1.0]],
            &[[0.0, 1.0, 0.0]],
            &[0.5],
            &mut out,
        );
        assert_eq!((out.keep[0], out.depth[0]), (true, 0.5));
    }
}
