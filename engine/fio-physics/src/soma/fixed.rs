//! Soma's clock and its fixed step: `engine/physics/soma.py::Soma.step`
//! and `_fixed_step`, in Python's order, calling the parts the other
//! modules port (`soma::after`, `soma::gravity`, `soma::player`,
//! `soma::stow`, `rigid::step`).
//!
//! What needs the entities (`_refresh_flags`, `_audit_flags`, writing
//! `_sync`'s poses back) is the host's: `fio-sim::props::PropPhysics::step`
//! runs the clock as Python's `step` does --
//!
//! 1. [`Soma::step_head`] (`_wake_in_volumes` of the changed volumes);
//! 2. with a player: [`Soma::set_player_axes`] when its frame changed,
//!    `_refresh_flags` (the host's), [`Soma::player_push`],
//!    [`Soma::player_clear`];
//! 3. [`Soma::fixed_steps_due`] times: [`Soma::fixed_step_open`]; if it
//!    goes on, `_refresh_flags` (the host's); [`Soma::board`] (what the
//!    movers have on them: Rust only); then [`Soma::fixed_step`]
//!    and the host's `_audit_flags` of the rows it hands back.
//!
//! `_pack` has nothing to do here: rows are registered, removed and parked
//! at once (`soma::stow`).

use super::player::SteppedPlayer;
use super::{after, any_set, stow, Soma, SyncWrite};
use crate::gravity_volumes::GravityVolumes;
use crate::grid::SpatialGrid;
use crate::rigid::{self, bodies::Contacts, step::StepScratch};

/// The fixed step's reused buffers.
#[derive(Debug, Default)]
pub struct FixedScratch {
    pub(super) step: StepScratch,
    contacts: Contacts,
    moving: Vec<usize>,
    pending: Vec<usize>,
    was_awake: Vec<bool>,
    falls: Vec<bool>,
    own_g: Vec<[f64; 3]>,
}

impl Soma {
    /// The contacts the last fixed step solved (empty when nothing moved).
    pub fn last_contacts(&self) -> &Contacts {
        &self.fixed_scratch.contacts
    }

    /// `step`'s head: the bodies in the gravity volumes that changed are
    /// woken (`_wake_in_volumes`).
    pub fn step_head(&mut self, grid: &SpatialGrid, field: Option<&GravityVolumes>) {
        self.wake_in_changed(grid, field);
    }

    /// `step`'s clock: `delta` (zero for a negative or NaN one) added to
    /// the accumulator, and how many `FIXED_DT` steps it holds, at most
    /// `MAX_CATCHUP_STEPS` (the rest dropped); `interpolation_alpha` is set
    /// for what is left. Python subtracts after each `_fixed_step`, which
    /// reads neither, so counting first is the same.
    pub fn fixed_steps_due(&mut self, delta: f64) -> u32 {
        let delta = if delta > 0.0 { delta } else { 0.0 };
        let dt = Self::FIXED_DT;
        self.accumulator += delta;
        let mut steps = 0;
        while self.accumulator >= dt - 1e-9 {
            if steps >= Self::MAX_CATCHUP_STEPS {
                self.accumulator %= dt;
                break;
            }
            self.accumulator -= dt;
            steps += 1;
        }
        if self.accumulator < 0.0 {
            self.accumulator = 0.0;
        }
        self.interpolation_alpha = (self.accumulator / dt).min(1.0);
        steps
    }

    /// The time since the last fixed step: a saved game keeps it, or bodies
    /// would move on the other tick after a load.
    pub fn since_step(&self) -> f64 {
        self.accumulator
    }

    pub fn set_since_step(&mut self, since: f64) {
        let dt = Self::FIXED_DT;
        self.accumulator = if (0.0..dt).contains(&since) {
            since
        } else {
            0.0
        };
        self.interpolation_alpha = (self.accumulator / dt).min(1.0);
    }

    /// `_fixed_step`'s head: the step counted; whether it goes on (`false`
    /// with no body, live or parked: no flags to read). The host then runs
    /// `_refresh_flags` and, if any body is left, [`Soma::fixed_step`].
    pub fn fixed_step_open(&mut self) -> bool {
        self.physics_steps += 1;
        !(self.is_empty() && self.stowed_len() == 0)
    }

    /// `_fixed_step(player)` after `_refresh_flags`: the bodies stepped
    /// `FIXED_DT * time_scale`, and what that changed handed back --
    /// entity writes (`_sync`, appended to `writes`), events and notices
    /// (`drain_events`, `drain_notices`), the player shoved or crushed.
    /// `placement(row)` is the row's entity's `(origin, rotation)` (a
    /// carried body's, `_refresh_carried`); `intact(row)` is as for
    /// [`Soma::sync`]; `players` those whose bodies touch these, in order.
    /// `audit` is set to the rows the host should `_audit_flags` (empty
    /// but every `AUDIT_FLAGS_EVERY` steps).
    #[allow(clippy::too_many_arguments)]
    pub fn fixed_step<P, I>(
        &mut self,
        grid: &SpatialGrid,
        field: Option<&GravityVolumes>,
        players: &mut [SteppedPlayer<'_>],
        placement: P,
        mut intact: I,
        writes: &mut Vec<SyncWrite>,
        audit: &mut Vec<usize>,
    ) where
        P: FnMut(usize) -> (Option<[f64; 3]>, Option<[f64; 3]>),
        I: FnMut(usize) -> (bool, bool),
    {
        fio_prof::scope!("soma fixed step");
        audit.clear();
        if self.is_empty() {
            return;
        }
        // Drawing between steps blends only what moved in the last step.
        self.begin_fixed_step();
        let carried = self.carry_sleepers(&mut intact, writes);
        // (After those: they are over their movers again.)
        if self.wake_floating_pending {
            self.wake_floating_pending = false;
            self.wake_floating(grid, field, None);
        }
        self.refresh_carried(placement);
        self.steer_held();
        if self.recover_due() {
            self.recover(grid, field, &mut intact, writes);
            let moved = std::mem::take(&mut self.recovered);
            self.publish(&moved);
            self.recovered = moved;
        }
        if !any_set(&self.rows.awake) && !self.settle_due {
            // All asleep: nothing here is the size of the world.
            self.last_contact_pairs = 0;
            if carried {
                self.after_players(grid, players, &mut intact, writes);
            }
            return;
        }
        self.settle_due = false;
        let mut sc = std::mem::take(&mut self.fixed_scratch);
        let n = self.len();
        let live = |s: &Soma, i: usize| {
            s.physics_enabled[i]
                && !s.kinematic[i]
                && !s.inactive[i]
                && s.tier[i] < after::TIER_DISTANT
        };
        sc.pending.clear();
        sc.pending
            .extend((0..n).filter(|&i| self.pending_settle[i] && live(self, i)));
        if !sc.pending.is_empty() {
            self.settle_among(grid, &sc.pending, writes);
            for &i in &sc.pending {
                self.pending_settle[i] = false;
            }
        }
        let friction = self.controls.friction_scale.max(0.0);
        let damping = self.controls.damping_scale.max(0.0);
        for i in 0..n {
            let held = self.tier[i] >= after::TIER_DISTANT;
            self.rows.moves[i] = live(self, i);
            self.rows.solid[i] = self.solid[i] && self.physics_enabled[i] && !self.inactive[i];
            self.rows.fixed[i] = self.kinematic[i] || held;
            self.rows.friction[i] = self.friction[i] * friction;
            self.rows.damping[i] = self.damping[i] * damping;
        }
        let dt = Self::FIXED_DT * self.time_scale.max(0.0);
        let moving = |s: &Soma, out: &mut Vec<usize>| {
            out.clear();
            out.extend((0..n).filter(|&i| s.rows.moves[i] && s.rows.awake[i]));
        };
        moving(self, &mut sc.moving);
        if self.wake_on_brushes(grid, field, &sc.moving) {
            moving(self, &mut sc.moving);
        }
        if sc.moving.is_empty() || !(dt > 0.0) {
            self.last_contact_pairs = 0;
            self.fixed_scratch = sc;
            if carried {
                self.after_players(grid, players, &mut intact, writes);
            }
            return;
        }
        self.stop_lost(&mut sc.moving);
        self.limit_speed(&sc.moving);
        self.note_moving(&sc.moving);
        if stow::AUDIT_FLAGS_EVERY > 0 {
            self.audit_after += 1;
            if self.audit_after >= stow::AUDIT_FLAGS_EVERY {
                self.audit_after = 0;
                audit.extend_from_slice(&sc.moving);
            }
        }
        sc.was_awake.clear();
        sc.was_awake.extend_from_slice(&self.rows.awake);
        // Held in the hands: what holds it holds it up.
        sc.falls.clear();
        sc.falls.extend_from_slice(&self.rows.falls);
        if any_set(&self.held) {
            for i in 0..n {
                self.rows.falls[i] = sc.falls[i] && !self.held[i];
            }
        }
        self.stand_meshes();
        // Each falling body's own gravity, where a volume pulls it.
        self.ask_step_gravity(grid, field, dt);
        let own_g = if self.own_g_on {
            sc.own_g.clear();
            sc.own_g.extend_from_slice(&self.own_g);
            Some(sc.own_g.as_slice())
        } else {
            None
        };
        // (Nobody listening, nothing is kept.)
        sc.step.hear = self.events_wanted || !self.impact_listeners.is_empty();
        let rigid_span = fio_prof::Scope::new("soma rigid step");
        let stepped = rigid::step::step(
            &mut self.rows,
            grid,
            dt,
            self.gravity,
            self.controls.sleep_enabled,
            own_g,
            &mut sc.contacts,
            &mut sc.step,
        );
        drop(rigid_span);
        std::mem::swap(&mut self.knocks, &mut sc.step.knocks);
        self.rows.falls.copy_from_slice(&sc.falls);
        self.last_contact_pairs = if stepped { sc.contacts.body.len() } else { 0 };
        self.forget_boxes();
        self.after_solve(&sc.moving, &sc.was_awake);
        // (Gone with their movers, once.)
        let slept = sc.step.carry.sleepers.iter().map(|s| s.body as usize);
        self.stepped.extend(slept);
        if carried {
            self.stepped.sort_unstable();
            self.stepped.dedup();
        }
        sc.step.carry.clear();
        let contacts = stepped.then_some(&sc.contacts);
        {
            fio_prof::scope!("soma after step");
            self.after_step(
                grid,
                field,
                &sc.moving,
                contacts,
                &sc.was_awake,
                &mut intact,
                writes,
            );
        }
        self.publish(&sc.moving);
        self.after_players(grid, players, &mut intact, writes);
        self.fixed_scratch = sc;
    }

    /// `_player_after` for each player, in order.
    fn after_players<I: FnMut(usize) -> (bool, bool)>(
        &mut self,
        grid: &SpatialGrid,
        players: &mut [SteppedPlayer<'_>],
        intact: &mut I,
        writes: &mut Vec<SyncWrite>,
    ) {
        if !players.is_empty() {
            let prev_position = std::mem::take(&mut self.prev_position);
            let prev_orientation = std::mem::take(&mut self.prev_orientation);
            let prev = self
                .prev_valid
                .then_some((prev_position.as_slice(), prev_orientation.as_slice()));
            for p in players {
                self.set_player_axes(p.body.gravity_frame.as_ref());
                self.player_after(grid, p.body, p.ground, prev, &mut *intact, writes);
                if std::mem::take(&mut self.player_crushed) {
                    p.crushed = Some(self.player_crusher);
                }
            }
            self.prev_position = prev_position;
            self.prev_orientation = prev_orientation;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clock_counts_whole_steps_and_drops_what_it_cannot_catch_up() {
        let mut s = Soma::new();
        assert_eq!(s.fixed_steps_due(1.0 / 60.0), 0);
        assert_eq!(s.fixed_steps_due(1.0 / 60.0), 1);
        assert!(s.interpolation_alpha < 1e-6);
        assert_eq!(s.fixed_steps_due(1.0), 2);
        assert!(s.accumulator < Soma::FIXED_DT);
        assert_eq!(s.fixed_steps_due(f64::NAN), 0);
        assert_eq!(s.fixed_steps_due(-1.0), 0);
    }
}
