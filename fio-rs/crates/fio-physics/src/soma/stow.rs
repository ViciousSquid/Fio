//! Simulation tiers and the rows themselves: hidden/disabled flags and
//! tiers taken in, parked bodies taken out of the arrays and put back, and
//! the one repack every removal goes through.
//!
//! Python reference: `engine/physics/soma.py::Soma` -- `_refresh_flags`,
//! `_stow`, `_unstow`, `_audit_flags`, `_parked`, and the row work of
//! `_pack` (the survivors kept in order, their supports renumbered).
//!
//! # Rows going away
//!
//! Python marks a removed or parked body and drops its row at the next
//! `_pack`, which every public call starts with; Rust drops it at once.
//! Survivors keep their order and move down over the gap, exactly as the
//! packed Python rows do. [`Soma::row_map`] says where each old row went
//! (`-1`: gone) and [`Soma::follow_rows`] applies the same repack to a
//! caller's own per-row column (`PropPhysics::things`, its `written`), so
//! the caller's rows stay the Soma's.
//!
//! The one difference: a body removed and registered again before Python's
//! next `_pack` keeps its old place there, while Rust appends it. No engine
//! path does that (`sync_things` removes and adds different entities).
//!
//! Parked rows are kept in a second, row-only `Soma` (`stash`), in the
//! order they were parked; the caller keeps the matching entities.

use super::Soma;

/// `engine.spatial` tiers (`TIER_NEAR` is in `soma`).
pub const TIER_ACTIVE: i8 = 1;
pub const TIER_DISTANT: i8 = 2;
pub const TIER_DORMANT: i8 = 3;
/// `AUDIT_FLAGS_EVERY`: steps between looks at the awake bodies for a
/// flag or tier change the journal never heard of (0 never looks).
pub const AUDIT_FLAGS_EVERY: u32 = 120;

/// `_parked(entity)`: hidden or disabled, and DORMANT (Big World parks a
/// cell so).
#[inline]
pub fn parked(inactive: bool, tier: i8) -> bool {
    inactive && tier >= TIER_DORMANT
}

/// `_audit_flags`' report for the entity `name`.
pub fn audit_message(name: &str) -> String {
    format!(
        "[Soma] '{name}': 'hidden', 'disabled' or its simulation tier was changed without the \
         change journal, so physics has not heard of it. Write them with \
         engine.spatial.set_live_flag (plugins: api.set_flag), or call \
         engine.change_journal.touch(entity) after writing."
    )
}

fn retain<T>(v: &mut Vec<T>, keep: &[bool]) {
    let mut k = keep.iter();
    v.retain(|_| *k.next().unwrap_or(&true));
}

impl Soma {
    /// The last repack: for each row before it, the row it is now, or -1
    /// when it was removed or parked.
    pub fn row_map(&self) -> &[i64] {
        &self.row_map
    }

    /// The last repack applied to a caller's per-row column: the rows that
    /// went are dropped, the rest keep their order.
    pub fn follow_rows<T>(&self, v: &mut Vec<T>) {
        let mut k = self.row_map.iter();
        v.retain(|_| k.next().is_none_or(|&r| r >= 0));
    }

    /// Drops the rows `self.keep` says to (`_pack`'s survivors, in order):
    /// every per-row column, the survivors' supports renumbered (one on a
    /// row that went rests on nothing). Every column is named here: the
    /// destructuring is exhaustive, so a new column must be added.
    pub(crate) fn retain_rows(&mut self) {
        let n = self.len();
        self.keep.resize(n, true);
        self.row_map.clear();
        let mut next = 0i64;
        for k in 0..n {
            if self.keep[k] {
                self.row_map.push(next);
                next += 1;
            } else {
                self.row_map.push(-1);
            }
        }
        for k in 0..n {
            let s = self.support[k];
            if self.keep[k] && s >= 0 {
                self.support[k] = self.row_map.get(s as usize).copied().unwrap_or(-1);
            }
        }
        let Soma {
            rows,
            drop_spin,
            offset,
            origin,
            mass,
            friction,
            damping,
            solid,
            physics_enabled,
            topples,
            kinematic,
            inactive,
            tier,
            support,
            quiet,
            meshed,
            held,
            hold_up,
            hold_turn,
            hold_q,
            hold_at,
            hold_was,
            blame,
            time_scale: _,
            synced_pos,
            synced_turn,
            gravity: _,
            accumulator: _,
            interpolation_alpha: _,
            physics_steps: _,
            wake_floating_pending: _,
            sx: _,
            sz: _,
            sy: _,
            found: _,
            points: _,
            owner: _,
            local: _,
            floor_held: _,
            contacts: _,
            grounded,
            pending_settle,
            was_tipped,
            audited,
            settle_due,
            controls: _,
            audit_after: _,
            boxes_lo: _,
            boxes_hi: _,
            boxes_fresh,
            stash: _,
            row_map: _,
            rot: _,
            picked: _,
            keep,
        } = self;
        let keep: &[bool] = keep;
        let crate::rigid::bodies::Bodies {
            position,
            orientation,
            velocity,
            spin,
            still,
            awake,
            kind,
            half,
            inv_mass,
            inv_moments,
            friction: rows_friction,
            restitution,
            falls,
            damping: rows_damping,
            spin_damping,
            moves,
            solid: rows_solid,
            fixed,
            coarse,
            gravity: rows_gravity,
            meshes: _,
        } = rows;
        retain(position, keep);
        retain(orientation, keep);
        retain(velocity, keep);
        retain(spin, keep);
        retain(still, keep);
        retain(awake, keep);
        retain(kind, keep);
        retain(half, keep);
        retain(inv_mass, keep);
        retain(inv_moments, keep);
        retain(rows_friction, keep);
        retain(restitution, keep);
        retain(falls, keep);
        retain(rows_damping, keep);
        retain(spin_damping, keep);
        retain(moves, keep);
        retain(rows_solid, keep);
        retain(fixed, keep);
        retain(coarse, keep);
        retain(rows_gravity, keep);
        retain(drop_spin, keep);
        retain(offset, keep);
        retain(origin, keep);
        retain(mass, keep);
        retain(friction, keep);
        retain(damping, keep);
        retain(solid, keep);
        retain(physics_enabled, keep);
        retain(topples, keep);
        retain(kinematic, keep);
        retain(inactive, keep);
        retain(tier, keep);
        retain(support, keep);
        retain(quiet, keep);
        retain(meshed, keep);
        retain(held, keep);
        retain(hold_up, keep);
        retain(hold_turn, keep);
        retain(hold_q, keep);
        retain(hold_at, keep);
        retain(hold_was, keep);
        retain(blame, keep);
        retain(synced_pos, keep);
        retain(synced_turn, keep);
        retain(grounded, keep);
        retain(pending_settle, keep);
        retain(was_tipped, keep);
        retain(audited, keep);
        // `_allocate`: the step's own columns are set afresh at each step.
        for v in [moves, rows_solid, fixed] {
            v.iter_mut().for_each(|x| *x = false);
        }
        for v in [rows_friction, rows_damping] {
            v.iter_mut().for_each(|x| *x = 0.0);
        }
        *boxes_fresh = false;
        *settle_due = pending_settle.iter().any(|&p| p);
        self.keep.clear();
    }

    /// Appends row `i` of `src` as a new last row (every column; the
    /// destructuring is exhaustive, so a new column must be added).
    pub(crate) fn push_row(&mut self, src: &Soma, i: usize) {
        let Soma {
            rows,
            drop_spin,
            offset,
            origin,
            mass,
            friction,
            damping,
            solid,
            physics_enabled,
            topples,
            kinematic,
            inactive,
            tier,
            support,
            quiet,
            meshed,
            held,
            hold_up,
            hold_turn,
            hold_q,
            hold_at,
            hold_was,
            blame,
            time_scale: _,
            synced_pos,
            synced_turn,
            gravity: _,
            accumulator: _,
            interpolation_alpha: _,
            physics_steps: _,
            wake_floating_pending: _,
            sx: _,
            sz: _,
            sy: _,
            found: _,
            points: _,
            owner: _,
            local: _,
            floor_held: _,
            contacts: _,
            grounded,
            pending_settle,
            was_tipped,
            audited,
            settle_due: _,
            controls: _,
            audit_after: _,
            boxes_lo: _,
            boxes_hi: _,
            boxes_fresh: _,
            stash: _,
            row_map: _,
            rot: _,
            picked: _,
            keep: _,
        } = self;
        let crate::rigid::bodies::Bodies {
            position,
            orientation,
            velocity,
            spin,
            still,
            awake,
            kind,
            half,
            inv_mass,
            inv_moments,
            friction: rows_friction,
            restitution,
            falls,
            damping: rows_damping,
            spin_damping,
            moves,
            solid: rows_solid,
            fixed,
            coarse,
            gravity: rows_gravity,
            meshes: _,
        } = rows;
        let b = &src.rows;
        position.push(b.position[i]);
        orientation.push(b.orientation[i]);
        velocity.push(b.velocity[i]);
        spin.push(b.spin[i]);
        still.push(b.still[i]);
        awake.push(b.awake[i]);
        kind.push(b.kind[i]);
        half.push(b.half[i]);
        inv_mass.push(b.inv_mass[i]);
        inv_moments.push(b.inv_moments[i]);
        rows_friction.push(b.friction[i]);
        restitution.push(b.restitution[i]);
        falls.push(b.falls[i]);
        rows_damping.push(b.damping[i]);
        spin_damping.push(b.spin_damping[i]);
        moves.push(b.moves[i]);
        rows_solid.push(b.solid[i]);
        fixed.push(b.fixed[i]);
        coarse.push(b.coarse[i]);
        rows_gravity.push(b.gravity[i]);
        drop_spin.push(src.drop_spin[i]);
        offset.push(src.offset[i]);
        origin.push(src.origin[i]);
        mass.push(src.mass[i]);
        friction.push(src.friction[i]);
        damping.push(src.damping[i]);
        solid.push(src.solid[i]);
        physics_enabled.push(src.physics_enabled[i]);
        topples.push(src.topples[i]);
        kinematic.push(src.kinematic[i]);
        inactive.push(src.inactive[i]);
        tier.push(src.tier[i]);
        support.push(src.support[i]);
        quiet.push(src.quiet[i]);
        meshed.push(src.meshed[i]);
        held.push(src.held[i]);
        hold_up.push(src.hold_up[i]);
        hold_turn.push(src.hold_turn[i]);
        hold_q.push(src.hold_q[i]);
        hold_at.push(src.hold_at[i]);
        hold_was.push(src.hold_was[i]);
        blame.push(src.blame[i]);
        synced_pos.push(src.synced_pos[i]);
        synced_turn.push(src.synced_turn[i]);
        grounded.push(src.grounded[i]);
        pending_settle.push(src.pending_settle[i]);
        was_tipped.push(src.was_tipped[i]);
        audited.push(src.audited[i]);
    }

    /// `_refresh_flags` for one row whose entity's `hidden` / `disabled`
    /// or `_sim_tier` may have changed: shown again it is settled at the
    /// next step, hidden what rests on it falls. Returns whether it is now
    /// parked (the caller stows the parked rows with [`Soma::stow`] after
    /// unstowing what came back, as Python does).
    pub fn refresh_flag(&mut self, row: usize, inactive: bool, tier: i8) -> bool {
        if self.inactive[row] && !inactive {
            self.pending_settle[row] = true;
            self.settle_due = true;
        } else if inactive && !self.inactive[row] {
            // Gone from under whatever rested on it.
            self.wake_dependents(&[row]);
        }
        self.inactive[row] = inactive;
        self.tier[row] = tier;
        parked(inactive, tier)
    }

    /// `_stow(rows)`: parked bodies out of the arrays, each row kept as it
    /// was (appended to the stash in the order given; a row given twice is
    /// stowed once). The live rows are repacked: see [`Soma::row_map`].
    pub fn stow(&mut self, rows: &[usize]) {
        if rows.is_empty() {
            return;
        }
        let mut stash = self.stash.take().unwrap_or_default();
        self.keep.clear();
        self.keep.resize(self.len(), true);
        for &i in rows {
            if i >= self.len() || !self.keep[i] {
                continue;
            }
            stash.push_row(self, i);
            self.keep[i] = false;
        }
        self.stash = Some(stash);
        self.retain_rows();
    }

    /// Parked bodies (`len(_stowed)`).
    pub fn stowed_len(&self) -> usize {
        self.stash.as_ref().map_or(0, |s| s.len())
    }

    /// `_unstow`: the parked body `k` (stash order) back as the last row,
    /// as it was parked but for its flags and tier (`inactive`, `tier`, read
    /// afresh), resting on nothing and to be settled at the next step.
    /// Returns its row. The stash closes over the gap.
    pub fn unstow(&mut self, k: usize, inactive: bool, tier: i8) -> Option<usize> {
        let mut stash = self.stash.take()?;
        if k >= stash.len() {
            self.stash = Some(stash);
            return None;
        }
        self.push_row(&stash, k);
        stash.keep.clear();
        stash.keep.resize(stash.len(), true);
        stash.keep[k] = false;
        stash.retain_rows();
        self.stash = Some(stash);
        let row = self.len() - 1;
        self.pending_settle[row] = true;
        self.support[row] = -1;
        self.inactive[row] = inactive;
        self.tier[row] = tier;
        self.was_tipped[row] = self.tipped(row);
        // `_pack`: the step's own columns afresh, the boxes and settle flag.
        let b = &mut self.rows;
        for v in [&mut b.moves, &mut b.solid, &mut b.fixed] {
            v.iter_mut().for_each(|x| *x = false);
        }
        for v in [&mut b.friction, &mut b.damping] {
            v.iter_mut().for_each(|x| *x = 0.0);
        }
        self.boxes_fresh = false;
        self.settle_due = true;
        Some(row)
    }

    /// `remove_body` of a parked body `k` (stash order). Returns whether it
    /// was the last body, live or parked, and the world was cleared.
    pub fn remove_stowed(&mut self, k: usize) -> bool {
        let Some(mut stash) = self.stash.take() else { return false };
        if k < stash.len() {
            stash.keep.clear();
            stash.keep.resize(stash.len(), true);
            stash.keep[k] = false;
            stash.retain_rows();
        }
        self.stash = Some(stash);
        if self.is_empty() && self.stowed_len() == 0 {
            self.clear();
            return true;
        }
        false
    }

    /// `_audit_flags(rows)`: of the awake `rows`, those whose flags or tier
    /// (`flags(row)`: the entity's `(inactive, tier)` now) are not what
    /// Soma has and were not reported before, into `out`. It reports; it
    /// does not repair ([`audit_message`]).
    pub fn audit_flags(&mut self, rows: &[usize], mut flags: impl FnMut(usize) -> (bool, i8), out: &mut Vec<usize>) {
        out.clear();
        for &i in rows {
            if self.audited[i] {
                continue;
            }
            let (inactive, tier) = flags(i);
            if inactive != self.inactive[i] || tier != self.tier[i] {
                self.audited[i] = true;
                out.push(i);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::soma::tests::desc;

    fn three() -> Soma {
        let mut s = Soma::new();
        for k in 0..3 {
            s.register(&desc([0.0, 20.0 + 40.0 * k as f64, 0.0], [10.0; 3]));
        }
        s.support[1] = 0;
        s.support[2] = 1;
        s
    }

    /// Parked, a row leaves the arrays (what rested on it rests on
    /// nothing; the others are renumbered) and comes back last, as it was,
    /// to be settled.
    #[test]
    fn a_parked_body_leaves_and_comes_back_last() {
        let mut s = three();
        s.rows.velocity[1] = [1.0, 2.0, 3.0];
        assert!(s.refresh_flag(1, true, TIER_DORMANT));
        assert!(s.rows.awake[2], "what rested on it falls");
        s.stow(&[1]);
        assert_eq!(s.len(), 2);
        assert_eq!(s.row_map(), [0, -1, 1]);
        assert_eq!(s.support, [-1, -1]);
        let mut things = vec!['a', 'b', 'c'];
        s.follow_rows(&mut things);
        assert_eq!(things, ['a', 'c']);
        assert_eq!(s.stowed_len(), 1);
        let row = s.unstow(0, false, 0).unwrap();
        assert_eq!(row, 2);
        assert_eq!(s.rows.velocity[2], [1.0, 2.0, 3.0]);
        assert!(s.pending_settle[2] && s.settle_due);
        assert_eq!(s.stowed_len(), 0);
    }

    /// The audit reports a row whose flags were changed behind its back,
    /// once.
    #[test]
    fn the_audit_reports_once() {
        let mut s = three();
        let mut out = Vec::new();
        s.audit_flags(&[0, 1], |r| (r == 1, 0), &mut out);
        assert_eq!(out, [1]);
        s.audit_flags(&[0, 1], |r| (r == 1, 0), &mut out);
        assert!(out.is_empty());
    }
}
