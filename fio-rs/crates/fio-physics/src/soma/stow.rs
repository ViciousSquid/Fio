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
            brush,
            held,
            hold_up,
            hold_turn,
            hold_q,
            hold_at,
            hold_was,
            blame,
            blamer,
            acting: _,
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
            moved: _,
            moved_all,
            stash: _,
            unmade: _,
            row_map: _,
            rot: _,
            picked: _,
            beneath: _,
            // -- the player (soma::player) --
            proxy,
            faces,
            player_axes: _,
            player_crushed: _,
            player_crusher: _,
            crush_check: _,
            proxy_epoch: _,
            brush_poses: _,
            player_scratch: _,
            proxy_cache: _,
            // -- after the step and gravity (soma::after, soma::gravity) --
            gravity_known,
            gravity_grace,
            gravity_lo,
            gravity_hi,
            recover,
            recover_all: _,
            rest_callback,
            rest_listeners,
            impact_listeners,
            events_wanted: _,
            events: _,
            notices: _,
            knocks: _,
            prev_position,
            prev_orientation,
            prev_valid: _,
            stepped,
            recovered,
            gravity_on: _,
            gravity_token: _,
            volume_downs: _,
            own_g,
            own_g_on: _,
            after_scratch: _,
            gravity_scratch: _,
            last_contact_pairs: _,
            fixed_scratch: _,
            cells,
            went_with,
            aboard_scratch: _,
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
        retain(brush, keep);
        retain(held, keep);
        retain(hold_up, keep);
        retain(hold_turn, keep);
        retain(hold_q, keep);
        retain(hold_at, keep);
        retain(hold_was, keep);
        retain(blame, keep);
        retain(blamer, keep);
        retain(synced_pos, keep);
        retain(synced_turn, keep);
        retain(grounded, keep);
        retain(pending_settle, keep);
        retain(was_tipped, keep);
        retain(audited, keep);
        retain(proxy, keep);
        retain(faces, keep);
        retain(gravity_known, keep);
        retain(gravity_grace, keep);
        retain(gravity_lo, keep);
        retain(gravity_hi, keep);
        retain(recover, keep);
        retain(rest_callback, keep);
        // Kept only while they cover every row (else they are set afresh
        // at the next step).
        if prev_position.len() == keep.len() && prev_orientation.len() == keep.len() {
            retain(prev_position, keep);
            retain(prev_orientation, keep);
        }
        if own_g.len() == keep.len() {
            retain(own_g, keep);
        }
        // A body's listeners and the rows the last step named follow it,
        // or go with it.
        let map: &[i64] = &self.row_map;
        let to = |r: usize| map.get(r).copied().filter(|&m| m >= 0).map(|m| m as usize);
        for list in [rest_listeners, impact_listeners] {
            list.retain_mut(|(r, _)| match to(*r as usize) {
                Some(m) => {
                    *r = m as u32;
                    true
                }
                None => false,
            });
        }
        for list in [stepped, recovered] {
            list.retain_mut(|r| match to(*r) {
                Some(m) => {
                    *r = m;
                    true
                }
                None => false,
            });
        }
        // `_allocate`: the step's own columns are set afresh at each step.
        for v in [moves, rows_solid, fixed] {
            v.iter_mut().for_each(|x| *x = false);
        }
        for v in [rows_friction, rows_damping] {
            v.iter_mut().for_each(|x| *x = 0.0);
        }
        *boxes_fresh = false;
        *moved_all = true;
        cells.renumbered();
        went_with.retain_mut(|(r, _)| match to(*r as usize) {
            Some(m) => {
                *r = m as u32;
                true
            }
            None => false,
        });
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
            brush,
            held,
            hold_up,
            hold_turn,
            hold_q,
            hold_at,
            hold_was,
            blame,
            blamer,
            acting: _,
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
            moved: _,
            moved_all,
            stash: _,
            unmade: _,
            row_map: _,
            rot: _,
            picked: _,
            beneath: _,
            // -- the player (soma::player) --
            proxy,
            faces,
            player_axes: _,
            player_crushed: _,
            player_crusher: _,
            crush_check: _,
            proxy_epoch: _,
            brush_poses: _,
            player_scratch: _,
            proxy_cache: _,
            // -- after the step and gravity (soma::after, soma::gravity) --
            gravity_known,
            gravity_grace,
            gravity_lo,
            gravity_hi,
            recover,
            recover_all: _,
            rest_callback,
            rest_listeners,
            impact_listeners,
            events_wanted: _,
            events: _,
            notices: _,
            knocks: _,
            prev_position,
            prev_orientation,
            prev_valid: _,
            stepped,
            recovered,
            gravity_on: _,
            gravity_token: _,
            volume_downs: _,
            own_g,
            own_g_on: _,
            after_scratch: _,
            gravity_scratch: _,
            last_contact_pairs: _,
            fixed_scratch: _,
            // (It sees that there are more rows by itself.)
            cells: _,
            went_with: _,
            aboard_scratch: _,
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
        meshed.push(src.meshed[i].clone());
        brush.push(src.brush[i]);
        held.push(src.held[i]);
        hold_up.push(src.hold_up[i]);
        hold_turn.push(src.hold_turn[i]);
        hold_q.push(src.hold_q[i]);
        hold_at.push(src.hold_at[i]);
        hold_was.push(src.hold_was[i]);
        blame.push(src.blame[i]);
        blamer.push(src.blamer[i]);
        synced_pos.push(src.synced_pos[i]);
        synced_turn.push(src.synced_turn[i]);
        grounded.push(src.grounded[i]);
        pending_settle.push(src.pending_settle[i]);
        was_tipped.push(src.was_tipped[i]);
        audited.push(src.audited[i]);
        let row = position.len() - 1;
        proxy.push(src.proxy[i].clone());
        faces.push(src.faces[i].clone());
        gravity_known.push(src.gravity_known[i]);
        gravity_grace.push(src.gravity_grace[i]);
        gravity_lo.push(src.gravity_lo[i]);
        gravity_hi.push(src.gravity_hi[i]);
        recover.push(src.recover[i]);
        rest_callback.push(src.rest_callback[i]);
        if prev_position.len() == row && prev_orientation.len() == row {
            prev_position.push(src.prev_position.get(i).copied().unwrap_or(b.position[i]));
            prev_orientation.push(
                src.prev_orientation
                    .get(i)
                    .copied()
                    .unwrap_or(b.orientation[i]),
            );
        }
        if own_g.len() == row {
            own_g.push(src.own_g.get(i).copied().unwrap_or([0.0; 3]));
        }
        for (list, from) in [
            (rest_listeners, &src.rest_listeners),
            (impact_listeners, &src.impact_listeners),
        ] {
            list.extend(
                from.iter()
                    .filter(|(r, _)| *r as usize == i)
                    .map(|&(_, l)| (row as u32, l)),
            );
        }
        *moved_all = true;
        let _ = (stepped, recovered);
    }

    /// `_refresh_flags` for the rows whose entity's `hidden` / `disabled` or
    /// `_sim_tier` may have changed (`(row, inactive, tier)` as they are
    /// now): one shown again is settled at the next step, one hidden lets
    /// what rests on it fall. Those now parked, in the order given, into
    /// `parked_rows` (the caller stows them with [`Soma::stow`] after
    /// unstowing what came back, as Python does).
    ///
    /// Python wakes what rests on each hidden one by itself, looking through
    /// every body each time. All at once is the same: a body falls when what
    /// it rests on goes or falls, whichever is asked first.
    pub fn refresh_flags(&mut self, changes: &[(usize, bool, i8)], parked_rows: &mut Vec<usize>) {
        parked_rows.clear();
        let mut hidden = std::mem::take(&mut self.picked);
        hidden.clear();
        for &(row, inactive, tier) in changes {
            if self.inactive[row] && !inactive {
                self.pending_settle[row] = true;
                self.settle_due = true;
            } else if inactive && !self.inactive[row] {
                // Gone from under whatever rested on it.
                hidden.push(row);
            }
            self.inactive[row] = inactive;
            self.tier[row] = tier;
            if parked(inactive, tier) {
                parked_rows.push(row);
            }
        }
        self.wake_dependents(&hidden);
        self.picked = hidden;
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

    /// The bodies of `fresh` straight among the parked ones, last, as if
    /// they had been registered here and parked since.
    pub fn stow_fresh(&mut self, fresh: &Soma) {
        let mut stash = self.stash.take().unwrap_or_default();
        for i in 0..fresh.len() {
            stash.push_row(fresh, i);
        }
        self.stash = Some(stash);
    }

    /// Parked bodies (`len(_stowed)`), those yet to be made among them.
    pub fn stowed_len(&self) -> usize {
        self.stash.as_ref().map_or(0, |s| s.len()) + self.unmade
    }

    /// `_unstow`: the parked bodies `back` (`(k, inactive, tier)`: a place in
    /// the stash as it is now, each once, and the flags and tier read
    /// afresh) back as the last rows, in the order given: as they were
    /// parked but for those flags, resting on nothing and to be settled at
    /// the next step. The stash closes over the gaps, once for them all: a
    /// cell of a big map brings back hundreds from among thousands.
    pub fn unstow(&mut self, back: &[(usize, bool, i8)]) {
        if back.is_empty() {
            return;
        }
        let Some(mut stash) = self.stash.take() else {
            return;
        };
        stash.keep.clear();
        stash.keep.resize(stash.len(), true);
        for &(k, inactive, tier) in back {
            debug_assert!(stash.keep[k], "a parked body comes back once");
            self.push_row(&stash, k);
            stash.keep[k] = false;
            let row = self.len() - 1;
            self.pending_settle[row] = true;
            self.support[row] = -1;
            self.inactive[row] = inactive;
            self.tier[row] = tier;
            self.was_tipped[row] = self.tipped(row);
        }
        stash.retain_rows();
        self.stash = Some(stash);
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
    }

    /// `remove_body` of a parked body `k` (stash order). Returns whether it
    /// was the last body, live or parked, and the world was cleared.
    pub fn remove_stowed(&mut self, k: usize) -> bool {
        let Some(mut stash) = self.stash.take() else {
            return false;
        };
        if k < stash.len() {
            stash.keep.clear();
            stash.keep.resize(stash.len(), true);
            stash.keep[k] = false;
            stash.retain_rows();
        }
        self.stash = Some(stash);
        self.clear_if_empty()
    }

    /// One of the [`unmade`](Self::unmade) bodies will never be; as
    /// [`remove_stowed`](Self::remove_stowed).
    pub fn remove_unmade(&mut self) -> bool {
        self.unmade = self.unmade.saturating_sub(1);
        self.clear_if_empty()
    }

    fn clear_if_empty(&mut self) -> bool {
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
    pub fn audit_flags(
        &mut self,
        rows: &[usize],
        mut flags: impl FnMut(usize) -> (bool, i8),
        out: &mut Vec<usize>,
    ) {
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
        let mut parked = Vec::new();
        s.refresh_flags(&[(1, true, TIER_DORMANT)], &mut parked);
        assert_eq!(parked, [1]);
        assert!(s.rows.awake[2], "what rested on it falls");
        s.stow(&[1]);
        assert_eq!(s.len(), 2);
        assert_eq!(s.row_map(), [0, -1, 1]);
        assert_eq!(s.support, [-1, -1]);
        let mut things = vec!['a', 'b', 'c'];
        s.follow_rows(&mut things);
        assert_eq!(things, ['a', 'c']);
        assert_eq!(s.stowed_len(), 1);
        s.unstow(&[(0, false, 0)]);
        assert_eq!(s.len(), 3);
        assert_eq!(s.rows.velocity[2], [1.0, 2.0, 3.0]);
        assert!(s.pending_settle[2] && s.settle_due);
        assert_eq!(s.stowed_len(), 0);
    }

    /// Many brought back at once are what they are brought back one by one:
    /// the same rows in the same order, the same left in the stash.
    #[test]
    fn many_come_back_as_one_by_one() {
        let made = || {
            let mut s = Soma::new();
            for k in 0..12 {
                s.register(&desc([40.0 * k as f64, 20.0, 0.0], [10.0 + k as f64; 3]));
                s.rows.velocity[k] = [k as f64, 0.5, -1.0];
                s.support[k] = k as i64 - 1;
            }
            s.stow(&[9, 2, 3, 11, 5, 0, 7]);
            s
        };
        // Places in the stash as it was before any came back.
        let back = [(4, false, 0), (0, true, 1), (6, false, 2), (3, false, 0)];
        let (mut at_once, mut in_turn) = (made(), made());
        at_once.unstow(&back);
        let mut gone: Vec<usize> = Vec::new();
        for (k, inactive, tier) in back {
            let now = k - gone.iter().filter(|&&g| g < k).count();
            in_turn.unstow(&[(now, inactive, tier)]);
            gone.push(k);
        }
        let state = |s: &Soma| {
            let of = |s: &Soma| {
                format!(
                    "{:?} {:?} {:?} {:?} {:?} {:?}",
                    s.rows, s.support, s.inactive, s.tier, s.pending_settle, s.origin
                )
            };
            (of(s), of(s.stash.as_ref().unwrap()))
        };
        assert_eq!(at_once.stowed_len(), 3);
        assert_eq!(state(&at_once), state(&in_turn));
        let sizes: Vec<f64> = at_once.rows.half[5..].iter().map(|h| h[0]).collect();
        assert_eq!(sizes, [15.0, 19.0, 17.0, 21.0], "in the order asked");
    }

    /// Hidden together, bodies let fall what they let fall one by one, in
    /// whatever order: random stacks, some awake, some carried.
    #[test]
    fn hidden_together_is_hidden_one_by_one() {
        let mut seed = 0x2545_F491_4F6C_DD1Du64;
        let mut roll = move |below: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 20) as usize % below
        };
        let mut fell = 0;
        for _ in 0..300 {
            let n = 2 + roll(40);
            let mut made = Soma::new();
            for k in 0..n {
                made.register(&desc([40.0 * k as f64, 20.0, 0.0], [10.0; 3]));
                made.rows.awake[k] = roll(6) == 0;
                made.rows.still[k] = 0.25;
                made.kinematic[k] = roll(9) == 0;
                // (On any other: chains, forks and rings.)
                made.support[k] = if roll(4) == 0 { -1 } else { roll(n) as i64 };
            }
            let hide: Vec<_> = (0..1 + roll(n)).map(|_| (roll(n), true, 0)).collect();
            let run = |parts: usize| {
                let mut s = Soma::new();
                for k in 0..n {
                    s.push_row(&made, k);
                }
                let mut parked = Vec::new();
                for part in hide.chunks(parts) {
                    s.refresh_flags(part, &mut parked);
                }
                (s.rows.awake, s.rows.still, s.support, s.inactive)
            };
            let one_by_one = run(1);
            fell += one_by_one.0.iter().filter(|&&a| a).count();
            assert_eq!(run(hide.len()), one_by_one);
        }
        assert!(fell > 500, "{fell}");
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
