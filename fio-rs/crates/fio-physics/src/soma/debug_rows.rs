//! Soma's rows as Debug Tables columns (`SomaRows/*.npy`).
//!
//! Python reference: `tools/debug_tables.py::_copy_soma_rows`, which copies
//! every column of `engine/physics/soma.py::_COLUMNS` (`_rows.x` named `x`),
//! in that order, with that dtype. Rust keeps the same columns (a body's row
//! is its registration order in both); the copies here are made only when
//! the instrument asks, never on the step.

use super::Soma;
use fio_format::npy::Array;

/// Each column cut or padded to `n` rows.
fn col<T: Copy>(v: &[T], n: usize, fill: T) -> Vec<T> {
    let mut out: Vec<T> = v.iter().take(n).copied().collect();
    out.resize(n, fill);
    out
}

impl Soma {
    /// `(name, column)` for every Soma column, in `_COLUMNS` order, `len()`
    /// rows each.
    pub fn debug_columns(&self) -> Vec<(&'static str, Array)> {
        let n = self.len();
        let r = &self.rows;
        let nan3 = [f64::NAN; 3];
        let v3 = |v: &[[f64; 3]], fill: [f64; 3]| Array::from_rows(&col(v, n, fill), &[3]);
        let v4 = |v: &[[f64; 4]], fill: [f64; 4]| Array::from_rows(&col(v, n, fill), &[4]);
        let f = |v: &[f64], fill: f64| Array::from_slice(&col(v, n, fill));
        let b = |v: &[bool], fill: bool| Array::from_slice(&col(v, n, fill));
        let kind: Vec<i64> = col(&r.kind, n, 0).into_iter().map(i64::from).collect();
        let hold_up: Vec<[f64; 3]> = (0..n)
            .map(|i| self.hold_up.get(i).copied().flatten().unwrap_or(nan3))
            .collect();
        vec![
            ("position", v3(&r.position, [0.0; 3])),
            ("orientation", v4(&r.orientation, [1.0, 0.0, 0.0, 0.0])),
            ("velocity", v3(&r.velocity, [0.0; 3])),
            ("spin", v3(&r.spin, [0.0; 3])),
            ("still", f(&r.still, 0.0)),
            ("awake", b(&r.awake, false)),
            ("kind", Array::from_slice(&kind)),
            ("half", v3(&r.half, [1.0; 3])),
            ("inv_mass", f(&r.inv_mass, 0.0)),
            ("inv_moments", v3(&r.inv_moments, [1.0; 3])),
            ("restitution", f(&r.restitution, 0.0)),
            ("falls", b(&r.falls, true)),
            ("coarse", b(&r.coarse, false)),
            ("spin_damping", f(&r.spin_damping, 0.0)),
            ("gravity", v3(&r.gravity, nan3)),
            ("_gravity_known", b(&self.gravity_known, false)),
            ("_gravity_grace", f(&self.gravity_grace, 0.0)),
            ("_gravity_lo", v3(&self.gravity_lo, [0.0; 3])),
            ("_gravity_hi", v3(&self.gravity_hi, [0.0; 3])),
            ("_drop_spin", v3(&self.drop_spin, [0.0; 3])),
            ("_offset", v3(&self.offset, [0.0; 3])),
            ("_origin", v3(&self.origin, [0.0; 3])),
            ("_mass", f(&self.mass, 0.0)),
            ("_friction", f(&self.friction, 0.55)),
            ("_damping", f(&self.damping, 0.08)),
            ("_solid", b(&self.solid, true)),
            ("_physics_enabled", b(&self.physics_enabled, true)),
            ("_topples", b(&self.topples, false)),
            ("_kinematic", b(&self.kinematic, false)),
            ("_inactive", b(&self.inactive, false)),
            ("_tier", Array::from_slice(&col(&self.tier, n, super::TIER_NEAR))),
            ("_grounded", b(&self.grounded, false)),
            ("_support", Array::from_slice(&col(&self.support, n, -1))),
            ("_quiet", b(&self.quiet, false)),
            ("_pending_settle", b(&self.pending_settle, false)),
            ("_was_tipped", b(&self.was_tipped, false)),
            ("_held", b(&self.held, false)),
            ("_blame", b(&self.blame, false)),
            ("_hold_at", v3(&self.hold_at, [0.0; 3])),
            ("_hold_was", v3(&self.hold_was, nan3)),
            ("_hold_turn", v4(&self.hold_turn, [0.0; 4])),
            ("_hold_up", Array::from_rows(&hold_up, &[3])),
            ("_hold_q", v4(&self.hold_q, [0.0; 4])),
            ("_synced_pos", v3(&self.synced_pos, nan3)),
            ("_synced_turn", v3(&self.synced_turn, nan3)),
        ]
    }
}
