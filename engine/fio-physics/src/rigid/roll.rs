//! Rolling, and each body's own up.
//!
//! Python reference: `engine/physics/rigid.py` -- `_ups`, `_across`,
//! `_rolls_on`, `_roll_resist`, `_roll_resist_up`. NumPy's sums as
//! [`super::bodies`] describes; `np.hypot` is libm's `hypot`, as Rust's.

use super::bodies::{add, cross, dot_c, norm_rows, scale, sub, Bodies, Contacts};
use super::{qmat, CYLINDER, SPHERE};
use crate::rules::STANDARD_MASS;
use fio_math::det;

/// `ROLLING_RESISTANCE`.
pub const ROLLING_RESISTANCE: f64 = 0.08;
/// `ROLLING_LIGHTEST`.
pub const ROLLING_LIGHTEST: f64 = 5.0;
/// `ROLL_ACROSS`.
pub const ROLL_ACROSS: f64 = 0.2;
/// `ZERO_G_PULL`.
pub const ZERO_G_PULL: f64 = 1.0;

const UP: [f64; 3] = [0.0, 1.0, 0.0];

/// `_ups(gravity_vec)` for one body: `(up, pull)`, the unit vector against
/// its gravity (zero in zero-g) and how strong it is.
#[inline]
pub fn up_of(g: [f64; 3]) -> ([f64; 3], f64) {
    let pull = norm_rows(g);
    if pull >= ZERO_G_PULL {
        ([-g[0] / pull, -g[1] / pull, -g[2] / pull], pull)
    } else {
        ([0.0; 3], pull)
    }
}

/// `_ups(gravity_vec)` of every body, into `up` and `pull`.
pub fn ups(gravity: &[[f64; 3]], up: &mut Vec<[f64; 3]>, pull: &mut Vec<f64>) {
    up.clear();
    pull.clear();
    for &g in gravity {
        let (u, p) = up_of(g);
        up.push(u);
        pull.push(p);
    }
}

/// `_across(up)` for one unit `up`: two unit vectors square to it and to
/// each other.
#[inline]
pub fn across(up: [f64; 3]) -> ([f64; 3], [f64; 3]) {
    let helper = if up[0].abs() < 0.9 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let t1 = cross(up, helper);
    let l = norm_rows(t1).max(1e-12);
    let t1 = [t1[0] / l, t1[1] / l, t1[2] / l];
    (t1, cross(up, t1))
}

/// `_rolls_on` for one body with its `up`: a ball, or a cylinder lying on
/// its side.
#[inline]
pub fn rolls_on(b: &Bodies, body: usize, up: [f64; 3]) -> bool {
    match b.kind[body] {
        SPHERE => true,
        CYLINDER => {
            let m = qmat(b.orientation[body]);
            dot_c([m[0][1], m[1][1], m[2][1]], up).abs() < ROLL_ACROSS
        }
        _ => false,
    }
}

/// Reusable buffers of the rolling resistance.
#[derive(Debug, Default)]
pub struct RollScratch {
    marked: Vec<bool>,
    rows: Vec<usize>,
}

impl RollScratch {
    /// The marked rows, ascending (`np.unique`), unmarked again.
    fn take_rows(&mut self) {
        self.rows.clear();
        for (r, m) in self.marked.iter_mut().enumerate() {
            if *m {
                self.rows.push(r);
                *m = false;
            }
        }
    }
}

/// `_roll_resist(bodies, contacts, slowing)`: each round body rolling on
/// something under it slowed by `slowing` (units a second, for a body of
/// `STANDARD_MASS`), speed and spin together.
pub fn roll_resist(b: &mut Bodies, c: &Contacts, slowing: f64, s: &mut RollScratch) {
    if c.is_empty() || !(slowing > 0.0) {
        return;
    }
    s.marked.clear();
    s.marked.resize(b.len(), false);
    let mut any = false;
    for k in 0..c.len() {
        let body = c.body[k] as usize;
        if !(c.normal[k][1] > 0.7 && rolls_on(b, body, UP)) {
            continue;
        }
        let v = b.velocity[body];
        let at = add(v, cross(b.spin[body], sub(c.point[k], b.position[body])));
        let flat = det::hypot(v[0], v[2]);
        if det::hypot(at[0], at[2]) < 0.3 * flat.max(1e-9) && flat > 0.0 {
            s.marked[body] = true;
            any = true;
        }
    }
    if !any {
        return;
    }
    s.take_rows();
    for &r in &s.rows {
        let v = &mut b.velocity[r];
        let speed = det::hypot(v[0], v[2]);
        let slow = slowing * (STANDARD_MASS * b.inv_mass[r].min(1.0 / ROLLING_LIGHTEST)).sqrt();
        let keep = (speed - slow).max(0.0) / speed.max(1e-12);
        v[0] *= keep;
        v[2] *= keep;
        b.spin[r] = scale(b.spin[r], keep);
    }
}

/// `_roll_resist_up(bodies, contacts, slowing, up)`: [`roll_resist`] with
/// each body's own `up` and `slowing` (one a body).
pub fn roll_resist_up(
    b: &mut Bodies,
    c: &Contacts,
    slowing: &[f64],
    up: &[[f64; 3]],
    s: &mut RollScratch,
) {
    if c.is_empty() {
        return;
    }
    s.marked.clear();
    s.marked.resize(b.len(), false);
    let mut any = false;
    for k in 0..c.len() {
        let body = c.body[k] as usize;
        let u = up[body];
        if !(dot_c(c.normal[k], u) > 0.7 && rolls_on(b, body, u) && slowing[body] > 0.0) {
            continue;
        }
        let v = b.velocity[body];
        let at = add(v, cross(b.spin[body], sub(c.point[k], b.position[body])));
        let across = sub(v, scale(u, dot_c(v, u)));
        let at_across = sub(at, scale(u, dot_c(at, u)));
        let flat = norm_rows(across);
        if norm_rows(at_across) < 0.3 * flat.max(1e-9) && flat > 0.0 {
            s.marked[body] = true;
            any = true;
        }
    }
    if !any {
        return;
    }
    s.take_rows();
    for &r in &s.rows {
        let u = up[r];
        let v = b.velocity[r];
        let along = scale(u, dot_c(v, u));
        let across = sub(v, along);
        let speed = norm_rows(across);
        let slow = slowing[r] * (STANDARD_MASS * b.inv_mass[r].min(1.0 / ROLLING_LIGHTEST)).sqrt();
        let keep = (speed - slow).max(0.0) / speed.max(1e-12);
        b.velocity[r] = add(along, scale(across, keep));
        b.spin[r] = scale(b.spin[r], keep);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn up_against_gravity_and_zero_g() {
        assert_eq!(up_of([0.0, -800.0, 0.0]), ([0.0, 1.0, 0.0], 800.0));
        assert_eq!(up_of([0.5, 0.0, 0.0]).0, [0.0; 3]);
        let (t1, t2) = across([0.0, 1.0, 0.0]);
        assert_eq!(t1, [0.0, 0.0, -1.0]);
        assert_eq!(t2, [-1.0, 0.0, 0.0]);
    }
}
