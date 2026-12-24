//! Fast points through thin walls.
//!
//! Doom 3: `idPhysics_RigidBody::CheckForCollisions`, which traces the
//! body's whole move (`idClip::Motion`) and takes it back to the moment
//! of impact. Soma only sweeps the points of a move longer than `SWEEP`,
//! box by box (a slab test), and leaves shallow ones to the contacts.
//!
//! Python reference: `engine/physics/rigid.py` -- `sweep`,
//! `_crossing_small` (followed here, operation for operation) and
//! `_crossing` (its NumPy twin: the same slab arithmetic per pair, so the
//! same shares), and `_curve_crossings` (`curves.rs`).

use super::world::{dot_np, EDGE, SEAM, UNDER};
use crate::grid::{kind as row_kind, SpatialGrid};
use fio_geometry::kinds::PASS_PROPS;

/// `SWEEP`: a point that moved further than this in a substep is swept.
pub const SWEEP: f64 = 1.0;

/// `sweep`'s scratch space and result.
#[derive(Debug, Default)]
pub struct Sweep {
    /// Per point: the share of its move at which it is just inside the
    /// face it came in through; 1 for the rest.
    pub times: Vec<f64>,
    fast: Vec<usize>,
    lo: Vec<[f64; 3]>,
    hi: Vec<[f64; 3]>,
    fast_points: Vec<[f64; 3]>,
    fast_before: Vec<[f64; 3]>,
    least: Vec<f64>,
    /// `(fast point, row)` of the boxes a move's bounds meet.
    pairs: Vec<(u32, u32)>,
}

/// `sweep(grid, points, before, seam)`: into `out.times`. A move that
/// would end less than `seam` past the face is left to the contacts
/// (Python's default is `SEAM`; a lone probe passes 0).
pub fn sweep(
    grid: &SpatialGrid,
    points: &[[f64; 3]],
    before: &[[f64; 3]],
    seam: f64,
    out: &mut Sweep,
) {
    let m = points.len();
    out.times.clear();
    out.times.resize(m, 1.0);
    if m == 0 {
        return;
    }
    out.fast.clear();
    for q in 0..m {
        let (p, b) = (points[q], before[q]);
        let t = [p[0] - b[0], p[1] - b[1], p[2] - b[2]];
        if dot_np(t, t) > SWEEP * SWEEP {
            out.fast.push(q);
        }
    }
    if out.fast.is_empty() {
        return;
    }
    out.lo.clear();
    out.hi.clear();
    for &q in &out.fast {
        let (p, b) = (points[q], before[q]);
        out.lo
            .push([p[0].min(b[0]), p[1].min(b[1]), p[2].min(b[2])]);
        out.hi
            .push([p[0].max(b[0]), p[1].max(b[1]), p[2].max(b[2])]);
    }
    // Only a box its move's bounds meet (down to UNDER under it).
    out.pairs.clear();
    let mut any = false;
    let (from, to, near) = (&out.lo, &out.hi, &mut out.pairs);
    grid.visit_box_pairs(from, to, PASS_PROPS, |k, r| {
        any = true;
        if grid.row_kind(r) & row_kind::SHAPED != 0 {
            return;
        }
        let (lo, hi, b) = (&from[k as usize], &to[k as usize], grid.row_bounds(r));
        let band = [0.0, UNDER, 0.0];
        if (0..3).all(|i| lo[i] <= b[3 + i] && hi[i] >= b[i] - band[i]) {
            near.push((k, r));
        }
    });
    if !any {
        return;
    }
    if grid.any_curves() {
        out.fast_points.clear();
        out.fast_before.clear();
        out.fast_points.extend(out.fast.iter().map(|&q| points[q]));
        out.fast_before.extend(out.fast.iter().map(|&q| before[q]));
        super::curves::curve_crossings(
            &mut out.times,
            grid,
            &out.fast_points,
            &out.fast_before,
            &out.fast,
            seam,
        );
    }
    // `_crossing_small`: the least share per point over its pairs, written
    // where less than what the point holds.
    out.least.clear();
    out.least.resize(m, 1.0);
    for &(k, r) in &out.pairs {
        let b = grid.row_bounds(r);
        let (l, h) = ([b[0], b[1], b[2]], [b[3], b[4], b[5]]);
        let q = out.fast[k as usize];
        let s = before[q];
        let p = points[q];
        let mv = [p[0] - s[0], p[1] - s[1], p[2] - s[2]];
        crossing(&mut out.least[q], s, mv, l, h, seam);
    }
    for &q in &out.fast {
        if out.least[q] < out.times[q] {
            out.times[q] = out.least[q];
        }
    }
}

/// Both of `sweep`'s slab tests for one point-box pair (`_crossing_small`'s
/// body): through the box, and through a side within `UNDER` below it.
/// `least` is the point's least share so far.
pub fn crossing(least: &mut f64, s: [f64; 3], m: [f64; 3], l: [f64; 3], h: [f64; 3], seam: f64) {
    let inf = f64::INFINITY;
    for sides_only in [false, true] {
        let l = if sides_only {
            [l[0], l[1] - UNDER, l[2]]
        } else {
            l
        };
        let (mut near, mut far, mut outside) = ([0.0; 3], [0.0; 3], false);
        for i in 0..3 {
            if m[i] == 0.0 {
                near[i] = -inf;
                far[i] = inf;
                outside = outside || s[i] <= l[i] || s[i] >= h[i];
            } else {
                let inv = 1.0 / m[i];
                let (t0, t1) = ((l[i] - s[i]) * inv, (h[i] - s[i]) * inv);
                near[i] = py_min(t0, t1);
                far[i] = py_max(t0, t1);
            }
        }
        let enter = py_max(py_max(near[0], near[1]), near[2]);
        let leave = py_min(py_min(far[0], far[1]), far[2]);
        let mut crossed = !outside && 0.0 < enter && enter <= 1.0 && enter < leave;
        let axis = near.iter().position(|v| *v == enter).unwrap_or(0);
        if sides_only {
            crossed = crossed && axis != 1;
        } else {
            let gaps = [
                s[0] - l[0],
                s[1] - l[1],
                s[2] - l[2],
                h[0] - s[0],
                h[1] - s[1],
                h[2] - s[2],
            ];
            if gaps.iter().all(|g| *g > 0.0) && leave <= 1.0 {
                // Already in, and out through the side opposite the one it
                // was nearest (right through a thin wall): held where it was.
                let out_axis = far.iter().position(|v| *v == leave).unwrap_or(0);
                let out_face = out_axis + if m[out_axis] > 0.0 { 3 } else { 0 };
                let mut nearest = 0;
                for i in 1..6 {
                    if gaps[i] < gaps[nearest] {
                        nearest = i;
                    }
                }
                if out_face == (nearest + 3) % 6 {
                    *least = least.min(0.0);
                }
            }
        }
        if !crossed {
            continue;
        }
        let across = m[axis].abs();
        if !(across * (1.0 - enter.max(0.0).min(1.0)) > seam) {
            continue;
        }
        let t = (enter + 2.0 * EDGE / across.max(1e-9)).min(1.0);
        *least = least.min(t);
    }
}

/// Python's `min(a, b)`: `b` only if it is less.
#[inline]
fn py_min(a: f64, b: f64) -> f64 {
    if b < a {
        b
    } else {
        a
    }
}

/// Python's `max(a, b)`: `b` only if it is greater.
#[inline]
fn py_max(a: f64, b: f64) -> f64 {
    if b > a {
        b
    } else {
        a
    }
}

/// `SEAM`, `sweep`'s default.
pub const DEFAULT_SEAM: f64 = SEAM;

#[cfg(test)]
mod tests {
    use super::*;

    /// A corner moving 40 units right through a 2-unit wall at x 10..12 is
    /// taken back to just inside its near face.
    #[test]
    fn a_fast_point_through_a_thin_wall_is_taken_back() {
        let mut least = 1.0;
        crossing(
            &mut least,
            [0.0, 5.0, 0.0],
            [40.0, 0.0, 0.0],
            [10.0, 0.0, -50.0],
            [12.0, 100.0, 50.0],
            SEAM,
        );
        assert_eq!(least, 0.25 + 2.0 * EDGE / 40.0);
    }

    /// A point ending only a little inside is the contacts' to meet.
    #[test]
    fn a_shallow_move_is_left_to_the_contacts() {
        let mut least = 1.0;
        crossing(
            &mut least,
            [0.0, 5.0, 0.0],
            [11.0, 0.0, 0.0],
            [10.0, 0.0, -50.0],
            [40.0, 100.0, 50.0],
            SEAM,
        );
        assert_eq!(least, 1.0);
    }

    /// Already inside and out through the far side of a thin wall: held.
    #[test]
    fn right_through_from_inside_is_held() {
        let mut least = 1.0;
        crossing(
            &mut least,
            [10.5, 5.0, 0.0],
            [40.0, 0.0, 0.0],
            [10.0, 0.0, -50.0],
            [12.0, 100.0, 50.0],
            SEAM,
        );
        assert_eq!(least, 0.0);
    }
}
