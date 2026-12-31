//! Soma's controls: what the game does to a body from outside the step.
//!
//! Python reference: `engine/physics/soma.py::Soma` -- `_set_kinematic_index`
//! / `set_kinematic`, `hold`, `let_go`, `is_held`, `hold_gap`,
//! `_steer_held`, `_take_placement`, `_wake_index` / `wake`, `_pushable`,
//! `_apply`, `impulse`, `_wake_dependents`, `_tipped`, and the module's
//! `_capped`, `_upright`, `rigid._inv_inertia_apply`.
//!
//! Soma is a simplified Doom 3 rigid body (dhewm3
//! `neo/game/physics/Physics_RigidBody.cpp`); Python is the oracle these
//! are checked against. The counterparts: `impulse` / `apply_impulse` is
//! `idPhysics_RigidBody::ApplyImpulse` (momentum and the turn of the
//! impulse about the centre of mass, then `Activate`) on velocity and
//! spin instead of momenta; `pushable` is `IsPushable`; `wake` is
//! `Activate`; `set_kinematic` is a body under a master (`SetMaster`:
//! moved by the game, never by contacts). Holding has no Doom 3
//! counterpart in the rigid body (its grabber is a game-side force):
//! here the hands steer the body's velocity and spin.
//!
//! Every function works on one row at a time, in the order Python's
//! vectorised forms compute each element, so the results are the same
//! bits.
//!
//! A body's own gravity (a gravity volume's) is read through
//! [`Soma::own_up`]; whoever calls `hold`, `set_kinematic` or `tipped`
//! runs [`Soma::gravity_ready`] for the row first (`soma::gravity`).

use super::{any_set, Soma};
use crate::rigid::{self, Quat};
use fio_math::det;

/// `rigid.ZERO_G_PULL`.
pub const ZERO_G_PULL: f64 = 1.0;

fn norm(v: [f64; 3]) -> f64 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

/// `_capped(v, limit)` for one vector.
pub(crate) fn capped(v: [f64; 3], limit: f64) -> [f64; 3] {
    let scale = 1.0f64.min(limit / norm(v).max(1e-12));
    [v[0] * scale, v[1] * scale, v[2] * scale]
}

fn conj(q: Quat) -> Quat {
    [q[0], -q[1], -q[2], -q[3]]
}

/// `_upright(q, up)`: `q` with only its turn about the vertical kept (or,
/// given `up`, stood up along that).
pub(crate) fn upright(q: Quat, up: Option<[f64; 3]>) -> Quat {
    match up {
        Some(up) if up[1] <= 0.999 => {
            let to_up = if up[1] < -0.999 {
                [0.0, 1.0, 0.0, 0.0]
            } else {
                // np.cross([0, 1, 0], up), term by term.
                let axis = [
                    1.0 * up[2] - 0.0 * up[1],
                    0.0 * up[0] - 0.0 * up[2],
                    0.0 * up[1] - 1.0 * up[0],
                ];
                let half = 0.5 * det::acos(up[1].min(1.0).max(-1.0));
                let n = norm(axis).max(1e-12);
                let axis = [axis[0] / n, axis[1] / n, axis[2] / n];
                let s = det::sin(half);
                [det::cos(half), axis[0] * s, axis[1] * s, axis[2] * s]
            };
            let local = rigid::qmul(conj(to_up), q);
            rigid::qmul(to_up, upright(local, None))
        }
        _ => {
            let yaw = rigid::rotation_from_quat(q)[1].to_radians();
            [det::cos(yaw * 0.5), 0.0, det::sin(yaw * 0.5), 0.0]
        }
    }
}

/// `rigid._inv_inertia_apply` for one body: `R (inv_moments * (R^T v))`,
/// in NumPy's einsum order (`soma::api::inv_inertia_np`).
pub(crate) fn inv_inertia_apply(r: &rigid::Mat3, inv_moments: [f64; 3], v: [f64; 3]) -> [f64; 3] {
    super::api::inv_inertia_np(r, inv_moments, v)
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

impl Soma {
    /// `_ups([row])`: the body's own gravity's `(up, pull)`, or `None`: no
    /// volume is in play for bodies, or it falls the world's way. The
    /// reading half of `_ups`: what [`Soma::gravity_ready`] last asked
    /// (`soma::gravity`), which the caller runs first for this row.
    pub(crate) fn own_up(&self, row: usize) -> Option<([f64; 3], f64)> {
        let g = self.rows.gravity[row];
        if !self.gravity_on || g[0].is_nan() {
            return None;
        }
        Some(rigid::roll::up_of(g))
    }

    /// `_tipped([row])`: its own up more than 45 degrees from the world's
    /// (or from its gravity's; in zero-g nothing is lying).
    pub fn tipped(&self, row: usize) -> bool {
        if let Some((up, pull)) = self.own_up(row) {
            let r = rigid::qmat(self.rows.orientation[row]);
            let axis = [r[0][1], r[1][1], r[2][1]];
            let dot = rigid::bodies::dot_c(axis, up);
            return dot < 0.5f64.sqrt() && pull >= ZERO_G_PULL;
        }
        let q = self.rows.orientation[row];
        let up = 1.0 - 2.0 * (q[1] * q[1] + q[3] * q[3]);
        up < 0.5f64.sqrt()
    }

    /// `_wake_dependents(rows)`: wake whatever rests on `rows`, and whatever
    /// rests on that.
    pub fn wake_dependents(&mut self, rows: &[usize]) {
        if rows.is_empty() || !self.support.iter().any(|&s| s >= 0) {
            return;
        }
        let n = self.support.len();
        let mut frontier = vec![false; n];
        for &r in rows {
            frontier[r] = true;
        }
        loop {
            let above: Vec<bool> = (0..n)
                .map(|i| {
                    let s = self.support[i];
                    s >= 0 && frontier[s as usize] && !self.rows.awake[i] && !self.kinematic[i]
                })
                .collect();
            if !above.iter().any(|&a| a) {
                return;
            }
            for i in 0..n {
                if above[i] {
                    self.rows.awake[i] = true;
                    self.rows.still[i] = 0.0;
                    self.support[i] = -1;
                }
            }
            frontier = above;
        }
    }

    /// `_take_placement(row)`: read where the engine put the row's entity
    /// (`origin`, `properties['rotation']`, `None` when unreadable).
    pub fn take_placement(
        &mut self,
        row: usize,
        origin: Option<[f64; 3]>,
        rotation: Option<[f64; 3]>,
    ) {
        let q = rotation
            .map(rigid::quat_from_rotation)
            .filter(|q| q.iter().all(|v| v.is_finite()))
            .unwrap_or(rigid::UNTURNED);
        let origin = origin.unwrap_or([0.0; 3]);
        if !origin.iter().all(|v| v.is_finite()) {
            self.rows.position[row] = [f64::NAN; 3];
            self.cells.moved(row);
            self.rows.velocity[row] = [0.0; 3];
            self.rows.spin[row] = [0.0; 3];
            self.rows.awake[row] = false;
            self.forget_boxes();
            return;
        }
        self.rows.orientation[row] = q;
        self.set_origin(row, origin);
        let t = super::query::gemv3(&rigid::qmat(q), self.offset[row]);
        self.rows.position[row] = [origin[0] + t[0], origin[1] + t[1], origin[2] + t[2]];
    }

    /// `_set_kinematic_index(row, value)`. Carried (kinematic): where the
    /// engine puts it, an obstacle never moved by the other bodies; picked
    /// up, a toppling body stands up. `origin` / `rotation` are the
    /// entity's placement; returns the rotation to write back to the
    /// entity's properties when it was stood up (Python writes it, then
    /// reads the placement with it).
    pub fn set_kinematic(
        &mut self,
        row: usize,
        value: bool,
        origin: Option<[f64; 3]>,
        rotation: Option<[f64; 3]>,
    ) -> Option<[f64; 3]> {
        self.held[row] = false;
        let mut rotation = rotation;
        let mut written = None;
        if value {
            if !self.kinematic[row] {
                self.rows.velocity[row] = [0.0; 3];
                if self.topples[row] && self.tipped(row) {
                    let up = self.own_up(row).map(|(up, _)| up);
                    let q = upright(self.rows.orientation[row], up);
                    let r = rigid::rotation_from_quat(q);
                    written = Some(r);
                    rotation = Some(r);
                }
            }
            self.wake_dependents(&[row]);
            self.rows.spin[row] = [0.0; 3];
            self.rows.awake[row] = false;
            self.kinematic[row] = true;
        } else {
            if self.kinematic[row] {
                self.rows.spin[row] = self.drop_spin[row];
            }
            self.kinematic[row] = false;
            self.rows.awake[row] = true;
            self.rows.still[row] = 0.0;
        }
        self.take_placement(row, origin, rotation);
        self.forget_boxes();
        written
    }

    /// `hold(entity, origin, turn)`: steer the body each step toward having
    /// its origin at `origin`, turned `turn` degrees about the vertical
    /// from how it was when taken. `Some(true)` when this call took hold,
    /// `Some(false)` when it went on holding.
    pub fn hold(&mut self, row: usize, origin: [f64; 3], turn: f64) -> Option<bool> {
        if row >= self.len() {
            return None;
        }
        if !origin.iter().all(|v| v.is_finite()) {
            return Some(false);
        }
        // A turn of NaN or inf would steer the body to NaN and Python's
        // `_stop_lost` would freeze it asleep in the hands: no turn instead
        // (a Rust-only guard, PARITY.md, Soma).
        let turn = if turn.is_finite() { turn } else { 0.0 };
        let taken = !self.held[row];
        if taken {
            if self.kinematic[row] {
                self.kinematic[row] = false;
                self.forget_boxes();
            }
            let mut q = self.rows.orientation[row];
            self.hold_up[row] = None;
            if self.topples[row] {
                let own = self.own_up(row);
                if self.tipped(row) {
                    q = upright(q, own.map(|(up, _)| up));
                }
                if let Some((up, pull)) = own {
                    if pull >= ZERO_G_PULL {
                        self.hold_up[row] = Some(up);
                    }
                }
            }
            self.hold_turn[row] = q;
            self.hold_was[row] = [f64::NAN; 3];
            self.held[row] = true;
            self.blame[row] = true;
            self.blamer[row] = self.acting;
            self.support[row] = -1;
            self.wake_dependents(&[row]);
        }
        let spun = match self.hold_up[row] {
            None => rigid::quat_from_rotation([0.0, turn, 0.0]),
            Some(axis) => {
                let half = turn.to_radians() * 0.5;
                let s = det::sin(half);
                [det::cos(half), axis[0] * s, axis[1] * s, axis[2] * s]
            }
        };
        let q = rigid::qmul(spun, self.hold_turn[row]);
        self.hold_q[row] = q;
        let t = rigid::mat_vec(&rigid::qmat(q), self.offset[row]);
        self.hold_at[row] = [origin[0] + t[0], origin[1] + t[1], origin[2] + t[2]];
        if !self.rows.awake[row] {
            self.rows.awake[row] = true;
            self.rows.still[row] = 0.0;
        }
        Some(taken)
    }

    /// `let_go(entity, velocity)`: stop holding. Thrown (`Some`), it leaves
    /// at that; put down, it keeps how it moved, no faster than
    /// [`Soma::DROP_SPEED`], and turns as a dropped one does.
    pub fn let_go(&mut self, row: usize, velocity: Option<[f64; 3]>) {
        if row >= self.len() || !self.held[row] {
            return;
        }
        self.held[row] = false;
        self.blame[row] = true;
        self.blamer[row] = self.acting;
        match velocity {
            Some(v) => {
                if v.iter().all(|x| x.is_finite()) {
                    self.rows.velocity[row] = v;
                }
            }
            None => {
                let speed = norm(self.rows.velocity[row]);
                if speed > Self::DROP_SPEED {
                    let k = Self::DROP_SPEED / speed;
                    self.rows.velocity[row] = self.rows.velocity[row].map(|x| x * k);
                }
                self.rows.spin[row] = self.drop_spin[row];
            }
        }
        self.rows.awake[row] = true;
        self.rows.still[row] = 0.0;
    }

    /// `is_held(entity)`.
    pub fn is_held(&self, row: usize) -> bool {
        self.held.get(row).copied().unwrap_or(false)
    }

    /// `hold_gap(entity)`: how far a held body is from where the hands
    /// have it.
    pub fn hold_gap(&self, row: usize) -> Option<f64> {
        if !self.is_held(row) {
            return None;
        }
        let p = self.rows.position[row];
        let a = self.hold_at[row];
        Some(norm([p[0] - a[0], p[1] - a[1], p[2] - a[2]]))
    }

    /// `_steer_held()`: each held body's velocity and spin set to follow
    /// the hands. Called at the top of each fixed step.
    pub fn steer_held(&mut self) {
        let dt = Self::FIXED_DT * 0.0f64.max(self.time_scale);
        if !(dt > 0.0) || !any_set(&self.held) {
            return;
        }
        for i in 0..self.len() {
            if !(self.held[i] && self.physics_enabled[i] && !self.inactive[i] && !self.kinematic[i])
            {
                continue;
            }
            let weight = 1.0 / (self.mass[i] / crate::rules::STANDARD_MASS).max(1.0).sqrt();
            let at = self.hold_at[i];
            let was = self.hold_was[i];
            let follow: [f64; 3] = std::array::from_fn(|k| {
                if was[k].is_finite() {
                    (at[k] - was[k]) / dt
                } else {
                    0.0
                }
            });
            self.hold_was[i] = at;
            let p = self.rows.position[i];
            let want: [f64; 3] =
                std::array::from_fn(|k| follow[k] + (at[k] - p[k]) / Self::HOLD_TIME);
            let want = capped(want, Self::HOLD_SPEED * weight);
            let v = self.rows.velocity[i];
            let change = capped(
                [want[0] - v[0], want[1] - v[1], want[2] - v[2]],
                Self::HOLD_ACCEL * weight * dt,
            );
            self.rows.velocity[i] = [v[0] + change[0], v[1] + change[1], v[2] + change[2]];
            let q = self.rows.orientation[i];
            let mut error = rigid::qmul(
                self.hold_q[i],
                [q[0] * 1.0, q[1] * -1.0, q[2] * -1.0, q[3] * -1.0],
            );
            let sign = if error[0] < 0.0 { -1.0 } else { 1.0 };
            error = error.map(|x| x * sign);
            // np.clip keeps a NaN; np.arccos of an array is SVML's
            // (rigid::svml::acos); np.sin of one is libm's.
            let w = if error[0].is_nan() {
                error[0]
            } else {
                error[0].min(1.0).max(-1.0)
            };
            let half = rigid::svml::acos(w);
            let s = det::sin(half);
            let axis: [f64; 3] = if s > 1e-9 {
                let d = s.max(1e-9);
                [error[1] / d, error[2] / d, error[3] / d]
            } else {
                [0.0; 3]
            };
            let rate = 2.0 * half / Self::HOLD_TURN_TIME;
            self.rows.spin[i] = capped(
                [axis[0] * rate, axis[1] * rate, axis[2] * rate],
                Self::HOLD_SPIN * weight,
            );
            self.rows.awake[i] = true;
            self.rows.still[i] = 0.0;
        }
    }

    /// `_wake_index(row, velocity)` / `wake(entity, velocity)`.
    pub fn wake(&mut self, row: usize, velocity: Option<[f64; 3]>) {
        if row >= self.len() {
            return;
        }
        if let Some(v) = velocity {
            if v.iter().all(|x| x.is_finite()) {
                self.rows.velocity[row] = v;
            }
        }
        if self.kinematic[row] {
            self.forget_boxes();
        }
        self.kinematic[row] = false;
        self.quiet[row] = false;
        if !self.rows.awake[row] {
            self.rows.awake[row] = true;
            self.rows.still[row] = 0.0;
            self.wake_dependents(&[row]);
        }
    }

    /// `_pushable(row)`.
    pub fn pushable(&self, row: usize) -> bool {
        row < self.len() && self.physics_enabled[row] && !self.kinematic[row] && !self.inactive[row]
    }

    /// `_apply([row], impulse, point)`: the velocity changed by
    /// `impulse / mass` and, met at `point`, the spin by its turn.
    pub fn apply_impulse(&mut self, row: usize, impulse: [f64; 3], point: Option<[f64; 3]>) {
        let m = self.rows.inv_mass[row];
        let v = self.rows.velocity[row];
        self.rows.velocity[row] = [
            v[0] + impulse[0] * m,
            v[1] + impulse[1] * m,
            v[2] + impulse[2] * m,
        ];
        if let Some(at) = point {
            let p = self.rows.position[row];
            let arm = [at[0] - p[0], at[1] - p[1], at[2] - p[2]];
            let turn = cross(arm, impulse);
            let r = rigid::qmat(self.rows.orientation[row]);
            let d = inv_inertia_apply(&r, self.rows.inv_moments[row], turn);
            let w = self.rows.spin[row];
            self.rows.spin[row] = [w[0] + d[0], w[1] + d[1], w[2] + d[2]];
        }
        let asleep = !self.rows.awake[row];
        self.rows.awake[row] = true;
        self.rows.still[row] = 0.0;
        self.quiet[row] = false;
        if asleep {
            self.wake_dependents(&[row]);
        }
    }

    /// `impulse(entity, impulse, point)`: whether it had a body to push.
    pub fn impulse(&mut self, row: usize, impulse: [f64; 3], point: Option<[f64; 3]>) -> bool {
        if !self.pushable(row) || !impulse.iter().all(|v| v.is_finite()) {
            return false;
        }
        let point = point.filter(|p| p.iter().all(|v| v.is_finite()));
        self.apply_impulse(row, impulse, point);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(topples: bool, rotation: [f64; 3]) -> Soma {
        let mut soma = Soma::new();
        let mut d = crate::soma::tests::desc([0.0, 30.0, 0.0], [10.0, 20.0, 10.0]);
        d.topples = topples;
        d.rotation = Some(rotation);
        soma.register(&d);
        soma
    }

    /// A held body is steered toward the hands, no faster than HOLD_SPEED
    /// at the standard mass, and its gap is measured from where they are.
    #[test]
    fn a_held_body_is_steered_to_the_hands() {
        let mut soma = one(false, [0.0; 3]);
        assert_eq!(soma.hold(0, [100.0, 30.0, 0.0], 0.0), Some(true));
        assert_eq!(soma.hold(0, [100.0, 30.0, 0.0], 0.0), Some(false));
        assert!(soma.rows.awake[0] && soma.blame[0] && soma.is_held(0));
        assert_eq!(soma.hold_gap(0), Some(100.0));
        soma.steer_held();
        // Wants 1000 u/s; changes by at most HOLD_ACCEL * dt = 400.
        assert!(
            (soma.rows.velocity[0][0] - 400.0).abs() < 1e-9,
            "{:?}",
            soma.rows.velocity[0]
        );
        assert_eq!(soma.rows.velocity[0][1], 0.0);
        soma.let_go(0, None);
        assert!(!soma.is_held(0));
        assert!((norm(soma.rows.velocity[0]) - Soma::DROP_SPEED).abs() < 1e-9);
        soma.let_go(0, Some([1.0, 2.0, 3.0]));
        assert_eq!(
            soma.rows.velocity[0][0], 150.0,
            "not held: nothing to let go"
        );
    }

    /// A turn of NaN or inf is no turn: the body is steered as with 0 and
    /// nothing goes NaN (a Rust-only guard; Python freezes the body).
    #[test]
    fn a_non_finite_turn_is_no_turn() {
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let mut soma = one(false, [0.0; 3]);
            let mut good = one(false, [0.0; 3]);
            assert_eq!(soma.hold(0, [100.0, 30.0, 0.0], bad), Some(true));
            good.hold(0, [100.0, 30.0, 0.0], 0.0);
            soma.steer_held();
            good.steer_held();
            assert_eq!(
                (soma.hold_q[0], soma.rows.velocity[0], soma.rows.spin[0]),
                (good.hold_q[0], good.rows.velocity[0], good.rows.spin[0])
            );
            assert!(soma.rows.velocity[0]
                .iter()
                .chain(soma.rows.spin[0].iter())
                .all(|v| v.is_finite()));
        }
    }

    /// Taken, a toppled body that topples is stood up in the hands, turned
    /// by the hands' turn about the vertical.
    #[test]
    fn a_toppled_body_is_stood_up_and_turned_in_the_hands() {
        let mut soma = one(true, [90.0, 30.0, 0.0]);
        assert!(soma.tipped(0));
        soma.hold(0, [0.0, 60.0, 0.0], 45.0);
        let r = rigid::rotation_from_quat(soma.hold_q[0]);
        assert!(r[0].abs() < 1e-9 && r[2].abs() < 1e-9, "{r:?}");
        assert!((r[1] - 75.0).abs() < 1e-9, "{r:?}");
    }

    /// An impulse changes the velocity by impulse / mass, and met off the
    /// centre it turns the body; a kinematic body takes none.
    #[test]
    fn an_impulse_pushes_and_turns() {
        let mut soma = one(false, [0.0; 3]);
        assert!(soma.impulse(0, [200.0, 0.0, 0.0], Some([0.0, 40.0, 0.0])));
        assert!((soma.rows.velocity[0][0] - 10.0).abs() < 1e-12);
        assert!(
            soma.rows.spin[0][2] < 0.0,
            "pushed above the centre: tips over -z"
        );
        assert!(soma.rows.awake[0]);
        let written = soma.set_kinematic(0, true, Some([0.0, 30.0, 0.0]), Some([0.0; 3]));
        assert_eq!(written, None);
        assert!(soma.kinematic[0] && !soma.rows.awake[0]);
        assert!(!soma.impulse(0, [200.0, 0.0, 0.0], None));
    }

    /// Picked up kinematic, a toppled body is stood up and the turn handed
    /// back for its properties.
    #[test]
    fn carried_kinematic_a_toppled_body_stands_up() {
        let mut soma = one(true, [0.0, 20.0, 90.0]);
        let written = soma
            .set_kinematic(0, true, Some([5.0, 30.0, 0.0]), Some([0.0, 20.0, 90.0]))
            .unwrap();
        assert!(
            written[0].abs() < 1e-9 && written[2].abs() < 1e-9,
            "{written:?}"
        );
        assert!(!soma.tipped(0));
        assert_eq!(soma.origin[0], [5.0, 30.0, 0.0]);
        soma.set_kinematic(0, false, Some([5.0, 30.0, 0.0]), Some(written));
        assert!(!soma.kinematic[0] && soma.rows.awake[0]);
    }

    /// Waking a body wakes what rests on it, and what rests on that.
    #[test]
    fn waking_wakes_the_stack() {
        let mut soma = one(false, [0.0; 3]);
        let d = crate::soma::tests::desc([0.0, 70.0, 0.0], [10.0, 20.0, 10.0]);
        soma.register(&d);
        soma.register(&d);
        soma.support[1] = 0;
        soma.support[2] = 1;
        soma.wake(0, None);
        assert!(soma.rows.awake.iter().all(|&a| a));
        assert_eq!(soma.support, vec![-1, -1, -1]);
    }
}
