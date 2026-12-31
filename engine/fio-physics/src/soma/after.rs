//! Soma around the solver: what `_fixed_step` does to the bodies before and
//! after `rigid.step` (other than the player), what it tells the game, and
//! where it draws them between two steps.
//!
//! Python reference: `engine/physics/soma.py::Soma` -- `_refresh_carried`,
//! `_take_placement`'s tail and `_placed`, `_recover` (with
//! `_world_boxes`, `_placed_rows` and the `among` / own-gravity forms of
//! `_wake_floating_near_bodies` it calls), `_stop_lost`, `_limit_speed`,
//! `_impacts`, `_after_step`, `_tipped` over many rows, `drain_events`,
//! `set_rest_callback`, `on_rest`, `off_rest`, `on_impact`, `off_impact`,
//! `render_poses`, `render_positions`, `render_position`, the
//! interpolation bookkeeping of `_fixed_step` (`_prev_position`,
//! `_stepped`) and of `_pack` (new rows).
//!
//! # The glue's order (`_fixed_step(player)`)
//!
//! After `_pack`, `physics_steps += 1`, `_refresh_flags`,
//! `_wake_floating_near_bodies` (pending):
//!
//! 1. [`Soma::begin_fixed_step`] (the previous poses of what moved last);
//! 2. [`Soma::refresh_carried`] (`_refresh_carried`), then `_steer_held`;
//! 3. if [`Soma::recover_due`]: [`Soma::recover`] (then `_publish` of
//!    [`Soma::recovered`]);
//! 4. nothing awake and no settle due: return. Else `moves`, `solid`,
//!    `fixed`, `friction`, `damping`; `moving = live & awake` (none, or no
//!    time: return);
//! 5. [`Soma::stop_lost`] (`moving` shrinks), [`Soma::limit_speed`],
//!    [`Soma::note_moving`]; `_audit_flags`; `was_awake = awake.clone()`;
//!    `rows.falls &= !held`;
//! 6. [`Soma::ask_step_gravity`] (`soma::gravity`) -- `own_g` for
//!    `rigid.step`;
//! 7. `rigid.step`, `rows.falls` put back;
//! 8. [`Soma::after_solve`] (woken, `_stepped`, slept);
//! 9. [`Soma::after_step`] (then `_publish(moving)`, then the listeners:
//!    [`Soma::drain_notices`]); then `_player_after`.
//!
//! `step(delta, player)` runs [`Soma::wake_in_changed`] (`soma::gravity`)
//! first. After registering a batch of rows (Python's `_pack`), the glue
//! calls [`Soma::packed`]; to move a row where its entity is now, it calls
//! [`Soma::take_placement_at`] (Python's `_take_placement`, whose tail the
//! control's `take_placement` leaves out).
//!
//! # Events
//!
//! Python calls its listeners in the middle of `_after_step`. Here they are
//! queued as [`Notice`]s, in the order Python calls them (impact listeners
//! in `_impacts`' order, then per rested row its rest callback and rest
//! listeners), and the game's events (`drain_events`) as [`Event`]s. The
//! one difference: Python's listeners run before the rest of `_after_step`
//! (an impact listener before any rest), so one that changed the bodies
//! would be seen there; none of the ported listeners does.
//!
//! `_standing_meshes` is [`Soma::stand_meshes`] (`soma.rs`). Not here:
//! `_publish` (the
//! player's colliders: the glue's) and the NumPy path of `_sync` (from
//! `SYNC_VECTOR_FROM` = 56 rows, in `soma.rs`).

use super::beneath::{Ask, Beneath};
use super::{any_set, Soma, SyncWrite};
use crate::gravity_volumes::GravityVolumes;
use crate::grid::SpatialGrid;
use crate::rigid::bodies::{dot_c, norm_rows};
use crate::rigid::roll::ZERO_G_PULL;
use crate::rigid::{self, pairs, world, Mat3, Quat, BOX, CYLINDER, SLOP, SPHERE};

/// `engine.spatial.TIER_DISTANT`: from here a body's tier holds it.
pub const TIER_DISTANT: i8 = 2;
/// `MAX_SPEED`, `MAX_SPIN`.
pub const MAX_SPEED: f64 = 6000.0;
pub const MAX_SPIN: f64 = 60.0;
/// `RECOVERY_SPEED`: how fast bodies placed inside each other are parted.
pub const RECOVERY_SPEED: f64 = 240.0;
/// `IMPACT_SPEED`: a contact closing faster is an impact.
pub const IMPACT_SPEED: f64 = 50.0;

/// What `drain_events` reports (`(kind, entity, data)`; the entity is its
/// row).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    /// `'contact'`: it ran into something (`other`: the row it met, `None`
    /// for the world; `axis`: the main axis of the contact's normal).
    Contact {
        row: usize,
        other: Option<usize>,
        axis: usize,
        speed: f64,
        normal: [f64; 3],
    },
    /// `'landed'`: it came down onto the ground.
    Landed { row: usize, speed: f64 },
    /// `'toppled'`: it went over (`axis`, `sign`: the way it leans).
    Toppled { row: usize, axis: usize, sign: f64 },
    /// `'rest'`: it came to rest.
    Rest { row: usize },
}

/// A listener call `_after_step` makes, in Python's order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Notice {
    /// `listener(entity, speed, other)` of `on_impact`.
    Impact {
        row: usize,
        listener: u32,
        speed: f64,
        other: Option<usize>,
    },
    /// `body.rest_callback(entity)` (`set_rest_callback`: a Prop's OnRest).
    RestCallback { row: usize },
    /// `listener(entity)` of `on_rest`.
    Rest { row: usize, listener: u32 },
}

/// Reusable buffers (no allocation once grown).
#[derive(Debug, Default)]
pub(crate) struct Scratch {
    lo: Vec<[f64; 3]>,
    hi: Vec<[f64; 3]>,
    candidates: Vec<bool>,
    interest: Vec<bool>,
    pa: Vec<u32>,
    pb: Vec<u32>,
    pairs: pairs::PairScratch,
    rotation: Vec<Mat3>,
    normal: Vec<[f64; 3]>,
    depth: Vec<f64>,
    inv: Vec<f64>,
    held: Vec<bool>,
    shift: Vec<[f64; 3]>,
    length: Vec<f64>,
    moved: Vec<usize>,
    owner: Vec<usize>,
    local: Vec<[f64; 3]>,
    one: Vec<[f64; 3]>,
    before: Vec<[f64; 3]>,
    after: Vec<[f64; 3]>,
    was: Vec<f64>,
    contacts: world::WorldContacts,
    walled: Vec<bool>,
    found: Vec<usize>,
    ups: Vec<([f64; 3], f64)>,
    floor_held: Vec<bool>,
    beneath: Beneath,
    rows: Vec<usize>,
    flags: Vec<bool>,
    landing: Vec<f64>,
    up: Vec<bool>,
    down: Vec<bool>,
    order: Vec<usize>,
    seen: Vec<bool>,
    hits: Vec<(usize, f64, i64)>,
    imp_rows: Vec<usize>,
    imp_met: Vec<i64>,
    imp_closing: Vec<f64>,
    tipped: Vec<bool>,
}

/// `np.maximum(a, b)` (NaN wins).
#[inline]
fn np_maximum(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if b > a {
        b
    } else {
        a
    }
}

fn finite3(p: [f64; 3]) -> bool {
    p.iter().all(|v| v.is_finite())
}

/// `np.argmax(np.abs(v))`: the first largest.
fn main_axis(v: [f64; 3]) -> usize {
    let mut best = 0;
    for k in 1..3 {
        if v[k].abs() > v[best].abs() {
            best = k;
        }
    }
    best
}

impl Soma {
    // -- bookkeeping ----------------------------------------------------------

    /// `_pack()`'s work on the rows registered since the last pack, from
    /// row `first`: each one's `_was_tipped` read now; the drawn poses
    /// forgotten; and those rows looked at by the next [`Soma::recover`]
    /// (every row, if some were already due).
    pub fn packed(&mut self, first: usize, grid: &SpatialGrid, field: Option<&GravityVolumes>) {
        let n = self.len();
        for i in first..n {
            self.gravity_ready(grid, field, &[i]);
            self.was_tipped[i] = self.tipped(i);
        }
        self.prev_valid = false;
        self.stepped.clear();
        if self.recover_due() {
            self.recover_all = true;
        } else if first < n {
            for i in first..n {
                self.recover[i] = true;
            }
        }
    }

    /// `_recover_rows is None or _recover_rows`: [`Soma::recover`] is due.
    pub fn recover_due(&self) -> bool {
        self.recover_all || any_set(&self.recover)
    }

    /// `_placed(index)`: drawn where it is now, not on its way there.
    pub fn placed(&mut self, row: usize) {
        if self.prev_valid && self.prev_position.len() == self.len() {
            self.prev_position[row] = self.rows.position[row];
            self.prev_orientation[row] = self.rows.orientation[row];
        }
    }

    /// `_take_placement(index)`: the control's
    /// [`take_placement`](Soma::take_placement), then, put somewhere,
    /// drawn there ([`Soma::placed`]) and looked at by the next
    /// [`Soma::recover`].
    pub fn take_placement_at(
        &mut self,
        row: usize,
        origin: Option<[f64; 3]>,
        rotation: Option<[f64; 3]>,
    ) {
        let put = finite3(origin.unwrap_or([0.0; 3]));
        self.take_placement(row, origin, rotation);
        if put {
            self.placed(row);
            if !self.recover_all {
                self.recover[row] = true;
            }
        }
    }

    /// The top of `_fixed_step`: drawing between steps blends only what
    /// moved in the last step, so those rows' previous poses are made their
    /// present ones (every row's, the first time or after a repack).
    pub fn begin_fixed_step(&mut self) {
        let n = self.len();
        if !self.prev_valid || self.prev_position.len() != n {
            self.prev_position.clear();
            self.prev_position.extend_from_slice(&self.rows.position);
            self.prev_orientation.clear();
            self.prev_orientation
                .extend_from_slice(&self.rows.orientation);
            self.prev_valid = true;
            self.stepped.clear();
        } else if !self.stepped.is_empty() {
            for &i in &self.stepped {
                self.prev_position[i] = self.rows.position[i];
                self.prev_orientation[i] = self.rows.orientation[i];
            }
            self.stepped.clear();
        }
    }

    /// `_prev_position[moving] = position[moving]` (and the turns): where
    /// the moving bodies start this step.
    pub fn note_moving(&mut self, moving: &[usize]) {
        if !self.prev_valid {
            return;
        }
        for &i in moving {
            self.prev_position[i] = self.rows.position[i];
            self.prev_orientation[i] = self.rows.orientation[i];
        }
    }

    /// After `rigid.step` in `_fixed_step`: what the step woke is no longer
    /// quiet and wakes what rests on it; `_stepped` is what moved or woke
    /// (sorted); what fell asleep is nobody's doing any more and is looked
    /// at by the next [`Soma::recover`]. `was_awake`: every row's `awake`
    /// before the step.
    pub fn after_solve(&mut self, moving: &[usize], was_awake: &[bool]) {
        let mut woken = std::mem::take(&mut self.after_scratch.rows);
        woken.clear();
        woken.extend((0..self.len()).filter(|&i| self.rows.awake[i] && !was_awake[i]));
        if !woken.is_empty() {
            for &i in &woken {
                self.quiet[i] = false;
                // (The step has moved it too, and its entity, with its
                // origin, is written after the next.)
                self.cells.moved(i);
            }
            self.wake_dependents(&woken);
        }
        // np.union1d(moving, woken).
        self.stepped.clear();
        self.stepped.extend_from_slice(moving);
        self.stepped.extend_from_slice(&woken);
        self.stepped.sort_unstable();
        self.stepped.dedup();
        for &i in moving {
            if was_awake[i] && !self.rows.awake[i] {
                self.blame[i] = false;
                if !self.recover_all {
                    self.recover[i] = true;
                }
            }
        }
        self.after_scratch.rows = woken;
    }

    // -- before the solve -----------------------------------------------------

    /// `_refresh_carried()`: carried (kinematic) bodies are where the engine
    /// has put them -- `placement(row)` is the entity's `(origin,
    /// rotation)` as [`Soma::take_placement`] reads them -- moving at the
    /// speed they were moved at (kept when let go).
    pub fn refresh_carried(
        &mut self,
        mut placement: impl FnMut(usize) -> (Option<[f64; 3]>, Option<[f64; 3]>),
    ) {
        if !any_set(&self.kinematic) {
            return;
        }
        for i in 0..self.len() {
            if !self.kinematic[i] {
                continue;
            }
            let before = self.rows.position[i];
            let (origin, rotation) = placement(i);
            self.take_placement_at(i, origin, rotation);
            let p = self.rows.position[i];
            self.rows.velocity[i] = [
                (p[0] - before[0]) / Self::FIXED_DT,
                (p[1] - before[1]) / Self::FIXED_DT,
                (p[2] - before[2]) / Self::FIXED_DT,
            ];
        }
    }

    /// `_stop_lost(moving)`: `moving` without the bodies whose state is not
    /// a number, or (Rust only) that are out of the world; those stop where they are, asleep (an orientation lost is
    /// made unturned), until something puts them somewhere.
    pub fn stop_lost(&mut self, moving: &mut Vec<usize>) {
        moving.retain(|&i| {
            let b = &self.rows;
            let ok = fio_world::reach::in_world(b.position[i])
                && finite3(b.velocity[i])
                && finite3(b.spin[i])
                && b.orientation[i].iter().all(|v| v.is_finite());
            if !ok {
                let b = &mut self.rows;
                b.velocity[i] = [0.0; 3];
                b.spin[i] = [0.0; 3];
                b.awake[i] = false;
                b.moves[i] = false;
                if !b.orientation[i].iter().all(|v| v.is_finite()) {
                    b.orientation[i] = rigid::UNTURNED;
                    self.cells.moved(i);
                }
            }
            ok
        });
    }

    /// `_limit_speed(moving)`: no faster than [`MAX_SPEED`], no spin past
    /// [`MAX_SPIN`].
    pub fn limit_speed(&mut self, moving: &[usize]) {
        for (column, limit) in [(0, MAX_SPEED), (1, MAX_SPIN)] {
            for &i in moving {
                let v = if column == 0 {
                    &mut self.rows.velocity[i]
                } else {
                    &mut self.rows.spin[i]
                };
                let speed = norm_rows(*v);
                if speed > limit {
                    let k = limit / speed;
                    *v = [v[0] * k, v[1] * k, v[2] * k];
                }
            }
        }
    }

    // -- recovery ---------------------------------------------------------------

    /// `_world_boxes()` for one row, as NumPy sums it: the body's box in the
    /// world as it stands (a cylinder's from its rims, a ball's its radius).
    pub fn world_box_np(&self, i: usize) -> ([f64; 3], [f64; 3]) {
        let r = rigid::qmat(self.rows.orientation[i]);
        let h = self.rows.half[i];
        let abs = |row: [f64; 3]| [row[0].abs(), row[1].abs(), row[2].abs()];
        let half = match self.rows.kind[i] {
            BOX => [
                dot_c(abs(r[0]), h),
                dot_c(abs(r[1]), h),
                dot_c(abs(r[2]), h),
            ],
            CYLINDER => {
                let axis = [r[0][1], r[1][1], r[2][1]];
                axis.map(|a| a.abs() * h[1] + 0.0f64.max(1.0 - a * a).sqrt() * h[0])
            }
            _ => [h[0]; 3],
        };
        let p = self.rows.position[i];
        (
            [p[0] - half[0], p[1] - half[1], p[2] - half[2]],
            [p[0] + half[0], p[1] + half[1], p[2] + half[2]],
        )
    }

    /// Every row's `_world_boxes()` into the scratch.
    fn boxes_into(&self, lo: &mut Vec<[f64; 3]>, hi: &mut Vec<[f64; 3]>) {
        lo.clear();
        hi.clear();
        for i in 0..self.len() {
            let (l, h) = self.world_box_np(i);
            lo.push(l);
            hi.push(h);
        }
    }

    /// `rigid._points(kind, half, rotation, rows)` (the world's up): every
    /// contact point of `rows`, boxes first, then cylinders, then balls,
    /// each in row order, as `(owner, local)`.
    fn points_of(
        &self,
        rows: &[usize],
        rotation: &[Mat3],
        owner: &mut Vec<usize>,
        local: &mut Vec<[f64; 3]>,
        one: &mut Vec<[f64; 3]>,
    ) {
        owner.clear();
        local.clear();
        for kind in [BOX, CYLINDER, SPHERE] {
            for &i in rows {
                if self.rows.kind[i] != kind {
                    continue;
                }
                one.clear();
                world::points(kind, self.rows.half[i], &rotation[i], [0.0, 1.0, 0.0], one);
                owner.extend(std::iter::repeat_n(i, one.len()));
                local.extend_from_slice(one);
            }
        }
    }

    /// `_recover()`: part sleeping bodies placed inside each other -- each
    /// pair along the direction it overlaps least, by inverse mass, at most
    /// [`RECOVERY_SPEED`] a step, position only. A body the move would put
    /// into the world is held and the other takes the whole move. Looks at
    /// the pairs with a row due ([`Soma::recover_due`]). The moved rows are
    /// synced (`writes`, `intact` as [`Soma::sync`]), drawn there, wake what
    /// rests on them, wake if nothing holds them up, and are left in
    /// [`Soma::recovered`] for the glue's `_publish`.
    pub fn recover(
        &mut self,
        grid: &SpatialGrid,
        field: Option<&GravityVolumes>,
        mut intact: impl FnMut(usize) -> (bool, bool),
        writes: &mut Vec<SyncWrite>,
    ) {
        self.recovered.clear();
        let all = std::mem::replace(&mut self.recover_all, false);
        let n = self.len();
        let mut sc = std::mem::take(&mut self.after_scratch);
        // `wanted, self._recover_rows = self._recover_rows, set()`.
        sc.interest.clear();
        sc.interest.extend_from_slice(&self.recover);
        self.recover.fill(false);
        sc.candidates.clear();
        sc.candidates.extend((0..n).map(|i| {
            self.physics_enabled[i]
                && self.solid[i]
                && !self.inactive[i]
                && !self.rows.awake[i]
                && finite3(self.rows.position[i])
        }));
        if sc.candidates.iter().filter(|&&c| c).count() < 2 {
            self.after_scratch = sc;
            return;
        }
        for i in 0..n {
            sc.interest[i] = (all || sc.interest[i]) && sc.candidates[i];
        }
        self.boxes_into(&mut sc.lo, &mut sc.hi);
        pairs::body_pairs(
            &sc.lo,
            &sc.hi,
            &sc.interest,
            &sc.candidates,
            &mut sc.pairs,
            &mut sc.pa,
            &mut sc.pb,
        );
        if sc.pa.is_empty() {
            self.after_scratch = sc;
            return;
        }
        let met = sc.pa.iter().chain(&sc.pb).map(|&r| r as usize);
        self.rows.rotations_of(met, &mut sc.rotation);
        sc.normal.clear();
        sc.depth.clear();
        let mut kept = 0;
        for k in 0..sc.pa.len() {
            let (a, b) = (sc.pa[k] as usize, sc.pb[k] as usize);
            let r = &self.rows;
            let (normal, depth) = pairs::pair_axis_one::<false>(
                r.kind[a],
                r.half[a],
                r.position[a],
                &sc.rotation[a],
                r.kind[b],
                r.half[b],
                r.position[b],
                &sc.rotation[b],
            );
            if depth > SLOP {
                sc.pa[kept] = a as u32;
                sc.pb[kept] = b as u32;
                kept += 1;
                sc.normal.push(normal);
                sc.depth.push(depth);
            }
        }
        sc.pa.truncate(kept);
        sc.pb.truncate(kept);
        if kept == 0 {
            self.after_scratch = sc;
            return;
        }
        sc.inv.clear();
        sc.inv.extend((0..n).map(|i| {
            if !self.kinematic[i] && self.tier[i] < TIER_DISTANT {
                self.rows.inv_mass[i]
            } else {
                0.0
            }
        }));
        let limit = RECOVERY_SPEED * Self::FIXED_DT;
        sc.held.clear();
        sc.held.resize(n, false);
        sc.moved.clear();
        for _attempt in 0..3 {
            sc.shift.clear();
            sc.shift.resize(n, [0.0; 3]);
            // np.add.at(shift, a, ...), then np.add.at(shift, b, ...).
            for side in 0..2 {
                for k in 0..kept {
                    let (a, b) = (sc.pa[k] as usize, sc.pb[k] as usize);
                    let ia = if sc.held[a] { 0.0 } else { sc.inv[a] };
                    let ib = if sc.held[b] { 0.0 } else { sc.inv[b] };
                    let total = ia + ib;
                    let share = if total > 0.0 {
                        1.0 / total.max(1e-12)
                    } else {
                        0.0
                    };
                    let nrm = sc.normal[k];
                    let (row, part) = if side == 0 {
                        (a, nrm.map(|x| x * (sc.depth[k] * ia * share)))
                    } else {
                        (b, nrm.map(|x| -x * (sc.depth[k] * ib * share)))
                    };
                    let s = &mut sc.shift[row];
                    s[0] += part[0];
                    s[1] += part[1];
                    s[2] += part[2];
                }
            }
            sc.length.clear();
            sc.moved.clear();
            for i in 0..n {
                let length = norm_rows(sc.shift[i]);
                let f = 1.0f64.min(limit / length.max(1e-12));
                let s = &mut sc.shift[i];
                *s = [s[0] * f, s[1] * f, s[2] * f];
                if length > 1e-9 {
                    sc.moved.push(i);
                }
                sc.length.push(length);
            }
            if sc.moved.is_empty() {
                break;
            }
            let (mut owner, mut local, mut one) = (
                std::mem::take(&mut sc.owner),
                std::mem::take(&mut sc.local),
                std::mem::take(&mut sc.one),
            );
            self.points_of(&sc.moved, &sc.rotation, &mut owner, &mut local, &mut one);
            sc.before.clear();
            sc.after.clear();
            for (k, &i) in owner.iter().enumerate() {
                let w = world::mat_vec_np(&sc.rotation[i], local[k]);
                let p = self.rows.position[i];
                let before = [p[0] + w[0], p[1] + w[1], p[2] + w[2]];
                let s = sc.shift[i];
                sc.before.push(before);
                sc.after
                    .push([before[0] + s[0], before[1] + s[1], before[2] + s[2]]);
            }
            world::world_contacts(grid, &sc.before, &sc.before, None, &mut sc.contacts);
            sc.was.clear();
            sc.was.extend_from_slice(&sc.contacts.depth);
            world::world_contacts(grid, &sc.after, &sc.before, None, &mut sc.contacts);
            sc.walled.clear();
            sc.walled.resize(n, false);
            let mut any = false;
            for (k, &i) in owner.iter().enumerate() {
                if sc.contacts.depth[k] > sc.was[k] + pairs::EDGE {
                    sc.walled[i] = true;
                    any = true;
                }
            }
            (sc.owner, sc.local, sc.one) = (owner, local, one);
            if !any || (0..n).all(|i| !sc.walled[i] || sc.held[i]) {
                break;
            }
            for i in 0..n {
                if sc.walled[i] {
                    sc.held[i] = true;
                }
            }
        }
        sc.moved.retain(|&i| !sc.held[i]);
        if sc.moved.is_empty() {
            self.after_scratch = sc;
            return;
        }
        // Moved: looked at again next step, until they are apart.
        for &i in &sc.moved {
            self.recover[i] = true;
            let s = sc.shift[i];
            let p = &mut self.rows.position[i];
            *p = [p[0] + s[0], p[1] + s[1], p[2] + s[2]];
        }
        let moved = std::mem::take(&mut sc.moved);
        self.after_scratch = sc;
        self.sync(&moved, &mut intact, writes);
        for &i in &moved {
            self.placed(i);
        }
        self.wake_dependents(&moved);
        self.wake_floating(grid, field, Some(&moved));
        self.recovered.extend_from_slice(&moved);
        self.after_scratch.moved = moved;
    }

    /// `_wake_floating_near_bodies(among)`: wake every near body (of
    /// `among`, or all) with nothing under it -- neither the world within
    /// two units of its contact points, along its own up, nor another
    /// body's box (then it is filed as resting on that one). In zero-g
    /// nothing falls, so nothing wakes.
    pub fn wake_floating(
        &mut self,
        grid: &SpatialGrid,
        field: Option<&GravityVolumes>,
        among: Option<&[usize]>,
    ) {
        let n = self.len();
        let mut sc = std::mem::take(&mut self.after_scratch);
        sc.flags.clear();
        sc.flags.resize(n, among.is_none());
        if let Some(rows) = among {
            for &i in rows {
                sc.flags[i] = true;
            }
        }
        sc.found.clear();
        sc.found.extend((0..n).filter(|&i| {
            sc.flags[i]
                && self.physics_enabled[i]
                && self.solid[i]
                && !self.kinematic[i]
                && !self.rows.awake[i]
                && !self.inactive[i]
                && self.tier[i] == super::TIER_NEAR
        }));
        if sc.found.is_empty() {
            self.after_scratch = sc;
            return;
        }
        let found = std::mem::take(&mut sc.found);
        self.after_scratch = sc;
        self.gravity_ready(grid, field, &found);
        let own = self.any_own_gravity(&found);
        let mut sc = std::mem::take(&mut self.after_scratch);
        sc.ups.clear();
        sc.ups.resize(n, ([0.0; 3], 0.0));
        if own {
            for &i in &found {
                sc.ups[i] = self.up_pull(i);
            }
        }
        self.rows
            .rotations_of(found.iter().copied(), &mut sc.rotation);
        let (mut owner, mut local, mut one) = (
            std::mem::take(&mut sc.owner),
            std::mem::take(&mut sc.local),
            std::mem::take(&mut sc.one),
        );
        self.points_of(&found, &sc.rotation, &mut owner, &mut local, &mut one);
        sc.before.clear();
        for (k, &i) in owner.iter().enumerate() {
            let w = world::mat_vec_np(&sc.rotation[i], local[k]);
            let p = self.rows.position[i];
            let mut q = [p[0] + w[0], p[1] + w[1], p[2] + w[2]];
            if own {
                let u = sc.ups[i].0;
                q = [q[0] - u[0] * 2.0, q[1] - u[1] * 2.0, q[2] - u[2] * 2.0];
            } else {
                q[1] -= 2.0;
            }
            sc.before.push(q);
        }
        world::world_contacts(grid, &sc.before, &sc.before, None, &mut sc.contacts);
        sc.floor_held.clear();
        sc.floor_held.resize(n, false);
        for (k, &i) in owner.iter().enumerate() {
            let d = sc.contacts.depth[k];
            let nrm = sc.contacts.normal[k];
            let up = if own { dot_c(nrm, sc.ups[i].0) } else { nrm[1] };
            if d > 0.0 && up > 0.3 {
                sc.floor_held[i] = true;
            }
        }
        (sc.owner, sc.local, sc.one) = (owner, local, one);
        if own {
            for &i in &found {
                if sc.ups[i].1 < ZERO_G_PULL {
                    sc.floor_held[i] = true;
                }
            }
        }
        // `_world_boxes()`: kept for the queries after, as Python keeps them.
        self.world_boxes();
        sc.beneath.asks.clear();
        for &i in found.iter().filter(|&&i| !sc.floor_held[i]) {
            let (mut axis, mut up) = (1, true);
            if own {
                let u = sc.ups[i].0;
                axis = main_axis(u);
                up = u[axis] >= 0.0;
            }
            sc.beneath.asks.push(Ask { row: i, axis, up });
        }
        self.rest_or_wake(&mut sc.beneath);
        sc.found = found;
        self.after_scratch = sc;
    }

    /// Of the bodies that ask (`among.asks`, no floor under them): one
    /// standing on another body is held up too and filed as resting on it;
    /// the others wake. By the boxes kept.
    pub(crate) fn rest_or_wake(&mut self, among: &mut Beneath) {
        among.find(&self.boxes_lo, &self.boxes_hi, |o| {
            self.solid[o] && !self.inactive[o] && self.physics_enabled[o]
        });
        for (ask, on) in among.asks.iter().zip(&among.on) {
            match *on {
                Some(o) => self.support[ask.row] = o as i64,
                None => {
                    self.rows.awake[ask.row] = true;
                    self.quiet[ask.row] = false;
                }
            }
        }
    }

    // -- after the solve ----------------------------------------------------------

    /// `_tipped(rows)` into `out`: whether each is lying over -- its own up
    /// more than 45 degrees from the world's, or from its gravity's when any
    /// of `rows` has its own (then, in zero-g, none is). Asks the volumes
    /// first, as `_ups` does.
    pub fn tipped_rows(
        &mut self,
        grid: &SpatialGrid,
        field: Option<&GravityVolumes>,
        rows: &[usize],
        out: &mut Vec<bool>,
    ) {
        self.gravity_ready(grid, field, rows);
        out.clear();
        if self.any_own_gravity(rows) {
            for &i in rows {
                let (up, pull) = self.up_pull(i);
                let r = rigid::qmat(self.rows.orientation[i]);
                let axis = [r[0][1], r[1][1], r[2][1]];
                out.push(dot_c(axis, up) < 0.5f64.sqrt() && pull >= ZERO_G_PULL);
            }
        } else {
            for &i in rows {
                let q = self.rows.orientation[i];
                out.push(1.0 - 2.0 * (q[1] * q[1] + q[3] * q[3]) < 0.5f64.sqrt());
            }
        }
    }

    /// `_impacts(body, other, speed)` into the scratch's `hits`: each body
    /// met harder than [`IMPACT_SPEED`] this step, both sides of a contact
    /// between two, with the hardest of its contacts: `(row, speed, other
    /// row or -1)`.
    fn impacts(&self, c: &rigid::bodies::Contacts, sc: &mut Scratch) {
        sc.hits.clear();
        sc.imp_rows.clear();
        sc.imp_met.clear();
        sc.imp_closing.clear();
        // body[hard], then other[hard][pair].
        for k in 0..c.len() {
            let closing = -c.speed[k];
            if closing > IMPACT_SPEED {
                sc.imp_rows.push(c.body[k] as usize);
                sc.imp_met.push(i64::from(c.other[k]));
                sc.imp_closing.push(closing);
            }
        }
        if sc.imp_rows.is_empty() {
            return;
        }
        let hard = sc.imp_rows.len();
        for k in 0..hard {
            if sc.imp_met[k] >= 0 {
                let (o, b, cl) = (
                    sc.imp_met[k] as usize,
                    sc.imp_rows[k] as i64,
                    sc.imp_closing[k],
                );
                sc.imp_rows.push(o);
                sc.imp_met.push(b);
                sc.imp_closing.push(cl);
            }
        }
        sc.order.clear();
        sc.order.extend(0..sc.imp_rows.len());
        // np.argsort(-closing, kind='stable').
        let closing = &sc.imp_closing;
        sc.order.sort_by(|&p, &q| {
            (-closing[p])
                .partial_cmp(&-closing[q])
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        sc.seen.clear();
        sc.seen.resize(self.len(), false);
        for &k in &sc.order {
            let i = sc.imp_rows[k];
            if sc.seen[i] {
                continue;
            }
            sc.seen[i] = true;
            sc.hits.push((i, sc.imp_closing[k], sc.imp_met[k]));
        }
    }

    /// Which of the contacts hold their body up, and which the body it met
    /// (along each body's own up).
    fn which_way(&self, c: &rigid::bodies::Contacts, sc: &mut Scratch) {
        let own = self.own_g_on;
        sc.up.clear();
        sc.down.clear();
        for k in 0..c.len() {
            let (b, o, nrm) = (c.body[k] as usize, c.other[k], c.normal[k]);
            let (up, down) = if !own {
                (nrm[1] > 0.5, o >= 0 && nrm[1] < -0.5)
            } else {
                let ub = rigid::roll::up_of(self.own_g[b]).0;
                let uo = rigid::roll::up_of(self.own_g[o.max(0) as usize]).0;
                (dot_c(nrm, ub) > 0.5, o >= 0 && dot_c(nrm, uo) < -0.5)
            };
            sc.up.push(up);
            sc.down.push(down);
        }
    }

    /// `_after_step(moving, contacts, was_awake)`: from the step's
    /// contacts, what each moving body stands on (`grounded`, `support`,
    /// along its own up under a volume); the moving bodies synced
    /// (`writes`, `intact` as [`Soma::sync`]); the quiet ones that move
    /// again no longer quiet; `toppled` tracked; and what Python tells:
    /// `contact`, `landed`, `toppled` and `rest` events (while
    /// [`Soma::events_wanted`]) and the impact and rest listeners
    /// ([`Notice`]s). The glue runs `_publish(moving)` after this, then the
    /// notices.
    #[allow(clippy::too_many_arguments)]
    pub fn after_step(
        &mut self,
        grid: &SpatialGrid,
        field: Option<&GravityVolumes>,
        moving: &[usize],
        contacts: Option<&rigid::bodies::Contacts>,
        was_awake: &[bool],
        mut intact: impl FnMut(usize) -> (bool, bool),
        writes: &mut Vec<SyncWrite>,
    ) {
        let n = self.len();
        let wanted = self.events_wanted;
        let mut sc = std::mem::take(&mut self.after_scratch);
        sc.flags.clear();
        sc.flags.extend(moving.iter().map(|&i| self.grounded[i]));
        for &i in moving {
            self.grounded[i] = false;
            self.support[i] = -1;
        }
        sc.landing.clear();
        sc.landing.resize(n, 0.0);
        sc.hits.clear();
        if let Some(c) = contacts.filter(|c| !c.is_empty()) {
            self.which_way(c, &mut sc);
            for k in 0..c.len() {
                if sc.up[k] {
                    self.grounded[c.body[k] as usize] = true;
                }
            }
            for k in 0..c.len() {
                if sc.down[k] {
                    self.grounded[c.other[k] as usize] = true;
                }
            }
            for k in 0..c.len() {
                if sc.up[k] && c.other[k] >= 0 {
                    self.support[c.body[k] as usize] = i64::from(c.other[k]);
                }
            }
            for k in 0..c.len() {
                if sc.down[k] {
                    self.support[c.other[k] as usize] = i64::from(c.body[k]);
                }
            }
        }
        // What was met on the way as well: the hardest of the step's
        // substeps counts, not only the last's.
        let mut heard = std::mem::take(&mut self.knocks);
        if !heard.is_empty() {
            if let Some(c) = contacts {
                heard.extend_from(c, 0..c.len());
            }
            self.which_way(&heard, &mut sc);
        }
        let all = if heard.is_empty() {
            contacts
        } else {
            Some(&heard)
        };
        if let Some(c) = all.filter(|c| !c.is_empty()) {
            for k in 0..c.len() {
                if sc.up[k] {
                    let b = c.body[k] as usize;
                    sc.landing[b] = np_maximum(sc.landing[b], -c.speed[k]);
                }
            }
            if !self.impact_listeners.is_empty() {
                self.impacts(c, &mut sc);
            }
            if wanted {
                // Coming down on something is landing, not running into it.
                // np.argsort(speed): hardest first (ties in row order).
                sc.order.clear();
                sc.order.extend(0..c.len());
                let speed = &c.speed;
                sc.order.sort_by(|&p, &q| {
                    speed[p]
                        .partial_cmp(&speed[q])
                        .unwrap_or(std::cmp::Ordering::Equal)
                });
                sc.seen.clear();
                sc.seen.resize(n, false);
                for &k in &sc.order {
                    if !(-c.speed[k] > IMPACT_SPEED && !sc.up[k] && !sc.down[k]) {
                        continue;
                    }
                    let b = c.body[k] as usize;
                    if sc.seen[b] {
                        continue;
                    }
                    sc.seen[b] = true;
                    let o = c.other[k];
                    self.events.push(Event::Contact {
                        row: b,
                        other: (o >= 0).then_some(o as usize),
                        axis: main_axis(c.normal[k]),
                        speed: -c.speed[k],
                        normal: c.normal[k],
                    });
                }
            }
        }
        heard.clear();
        self.knocks = heard;
        self.after_scratch = sc;
        self.sync(moving, &mut intact, writes);
        let mut sc = std::mem::take(&mut self.after_scratch);
        for &i in moving {
            if norm_rows(self.rows.velocity[i]) > 30.0 {
                self.quiet[i] = false;
            }
        }
        if wanted {
            for (k, &i) in moving.iter().enumerate() {
                if self.grounded[i] && !sc.flags[k] {
                    self.events.push(Event::Landed {
                        row: i,
                        speed: sc.landing[i],
                    });
                }
            }
        }
        let mut tipped = std::mem::take(&mut sc.tipped);
        self.after_scratch = sc;
        self.tipped_rows(grid, field, moving, &mut tipped);
        let sc = std::mem::take(&mut self.after_scratch);
        for (k, &i) in moving.iter().enumerate() {
            let t = tipped[k] && self.topples[i];
            let went = t && !self.was_tipped[i];
            self.was_tipped[i] = t;
            if wanted && went {
                let r = rigid::qmat(self.rows.orientation[i]);
                let lean = [r[0][1], r[1][1], r[2][1]];
                let axis = if lean[0].abs() >= lean[2].abs() { 0 } else { 2 };
                self.events.push(Event::Toppled {
                    row: i,
                    axis,
                    sign: if lean[axis] >= 0.0 { 1.0 } else { -1.0 },
                });
            }
        }
        let mut sc = sc;
        sc.tipped = tipped;
        for &(i, speed, o) in &sc.hits {
            for &(row, listener) in &self.impact_listeners {
                if row as usize == i {
                    self.notices.push(Notice::Impact {
                        row: i,
                        listener,
                        speed,
                        other: (o >= 0).then_some(o as usize),
                    });
                }
            }
        }
        // Last, with every entity where its body is.
        for &i in moving {
            if !(was_awake[i] && !self.rows.awake[i]) {
                continue;
            }
            if self.quiet[i] {
                self.quiet[i] = false;
                continue;
            }
            if self.rest_callback[i] {
                self.notices.push(Notice::RestCallback { row: i });
            }
            for &(row, listener) in &self.rest_listeners {
                if row as usize == i {
                    self.notices.push(Notice::Rest { row: i, listener });
                }
            }
            if wanted {
                self.events.push(Event::Rest { row: i });
            }
        }
        self.after_scratch = sc;
    }

    // -- events ---------------------------------------------------------------------

    /// `set_rest_callback(entity, callback)`: the engine's one rest slot (a
    /// Prop's OnRest): on (`Notice::RestCallback`) or off.
    pub fn set_rest_callback(&mut self, row: usize, on: bool) {
        if let Some(r) = self.rest_callback.get_mut(row) {
            *r = on;
        }
    }

    /// `on_rest(entity, callback)`: also tell `listener` each time the row
    /// comes to rest. Added once.
    pub fn on_rest(&mut self, row: usize, listener: u32) {
        if row < self.len() && !self.rest_listeners.contains(&(row as u32, listener)) {
            self.rest_listeners.push((row as u32, listener));
        }
    }

    /// `off_rest(entity, callback)`.
    pub fn off_rest(&mut self, row: usize, listener: u32) {
        if let Some(k) = self
            .rest_listeners
            .iter()
            .position(|&e| e == (row as u32, listener))
        {
            self.rest_listeners.remove(k);
        }
    }

    /// `on_impact(entity, callback)`: tell `listener` each step the row
    /// meets something faster than [`IMPACT_SPEED`]. Costs nothing while
    /// nobody listens.
    pub fn on_impact(&mut self, row: usize, listener: u32) {
        if row < self.len() && !self.impact_listeners.contains(&(row as u32, listener)) {
            self.impact_listeners.push((row as u32, listener));
        }
    }

    /// `off_impact(entity, callback)`.
    pub fn off_impact(&mut self, row: usize, listener: u32) {
        if let Some(k) = self
            .impact_listeners
            .iter()
            .position(|&e| e == (row as u32, listener))
        {
            self.impact_listeners.remove(k);
        }
    }

    /// `drain_events()`: what happened since the last call (recorded only
    /// while [`Soma::events_wanted`]), into `out` (cleared; the buffers
    /// swap, nothing is allocated).
    pub fn drain_events(&mut self, out: &mut Vec<Event>) {
        out.clear();
        std::mem::swap(out, &mut self.events);
    }

    /// The listener calls of the last steps, in Python's order, into `out`
    /// (cleared; the buffers swap).
    pub fn drain_notices(&mut self, out: &mut Vec<Notice>) {
        out.clear();
        std::mem::swap(out, &mut self.notices);
    }

    // -- drawing ----------------------------------------------------------------------

    /// One row's pose for `render_poses`, if it is drawn between steps:
    /// it moved in the last step and is not carried.
    fn render_pose(&self, i: usize, alpha: f64) -> Option<([f64; 3], Quat)> {
        let (prev, prev_q) = (self.prev_position[i], self.prev_orientation[i]);
        let (p, b) = (self.rows.position[i], self.rows.orientation[i]);
        let changed = (0..3).any(|k| prev[k] != p[k]) || (0..4).any(|k| prev_q[k] != b[k]);
        if !changed || self.kinematic[i] {
            return None;
        }
        let centre = [
            prev[0] + (p[0] - prev[0]) * alpha,
            prev[1] + (p[1] - prev[1]) * alpha,
            prev[2] + (p[2] - prev[2]) * alpha,
        ];
        let a = prev_q;
        // einsum('ij,ij->i') of 4: its sign only.
        let dot = (a[0] * b[0] + a[2] * b[2]) + (a[1] * b[1] + a[3] * b[3]);
        let b = if dot < 0.0 { b.map(|x| -x) } else { b };
        let mut q: Quat = std::array::from_fn(|k| a[k] + (b[k] - a[k]) * alpha);
        let l = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
        q = q.map(|x| x / l);
        let t = world::mat_vec_np(&rigid::qmat(q), self.offset[i]);
        Some(([centre[0] - t[0], centre[1] - t[1], centre[2] - t[2]], q))
    }

    /// `render_poses()`: where each body that moved in the last step is
    /// drawn now, between that step and the next by
    /// [`Soma::interpolation_alpha`] -- never written to an entity. Into
    /// `rows`, `origins`, `turns` (cleared; empty when nothing moves).
    pub fn render_poses(
        &self,
        rows: &mut Vec<usize>,
        origins: &mut Vec<[f64; 3]>,
        turns: &mut Vec<Quat>,
    ) {
        rows.clear();
        origins.clear();
        turns.clear();
        let n = self.len();
        if !self.prev_valid || self.prev_position.len() != n || n == 0 {
            return;
        }
        let alpha = self.interpolation_alpha;
        for &i in &self.stepped {
            if i >= n {
                continue;
            }
            if let Some((origin, q)) = self.render_pose(i, alpha) {
                rows.push(i);
                origins.push(origin);
                turns.push(q);
            }
        }
    }

    /// `render_positions()`: [`Soma::render_poses`] without the turns.
    pub fn render_positions(&self, rows: &mut Vec<usize>, origins: &mut Vec<[f64; 3]>) {
        rows.clear();
        origins.clear();
        let n = self.len();
        if !self.prev_valid || self.prev_position.len() != n || n == 0 {
            return;
        }
        for &i in &self.stepped {
            if i < n {
                if let Some((origin, _)) = self.render_pose(i, self.interpolation_alpha) {
                    rows.push(i);
                    origins.push(origin);
                }
            }
        }
    }

    /// `render_position(entity)`: where the row's body is drawn now (its
    /// origin, when it is not drawn between steps); `None` without a body.
    pub fn render_position(&self, row: usize) -> Option<[f64; 3]> {
        let n = self.len();
        if row >= n {
            return None;
        }
        if self.prev_valid && self.prev_position.len() == n && self.stepped.contains(&row) {
            if let Some((origin, _)) = self.render_pose(row, self.interpolation_alpha) {
                return Some(origin);
            }
        }
        Some(self.origin[row])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::soma::tests::desc;

    fn two() -> Soma {
        let mut s = Soma::new();
        s.register(&desc([0.0, 10.0, 0.0], [4.0; 3]));
        s.register(&desc([30.0, 10.0, 0.0], [4.0; 3]));
        s
    }

    /// A body flung past the limits is slowed to them, along its way.
    #[test]
    fn speed_and_spin_are_capped() {
        let mut s = two();
        s.rows.velocity[0] = [8000.0, 0.0, 6000.0];
        s.rows.spin[1] = [0.0, 100.0, 0.0];
        s.limit_speed(&[0, 1]);
        assert!((norm_rows(s.rows.velocity[0]) - MAX_SPEED).abs() < 1e-9);
        assert_eq!(s.rows.spin[1], [0.0, 60.0, 0.0]);
    }

    /// A body whose state is lost stops, asleep, unturned if its turn is.
    #[test]
    fn lost_bodies_stop() {
        let mut s = two();
        s.rows.awake = vec![true, true];
        s.rows.velocity[0] = [f64::NAN, 0.0, 0.0];
        s.rows.orientation[1] = [f64::INFINITY, 0.0, 0.0, 0.0];
        let mut moving = vec![0, 1];
        s.stop_lost(&mut moving);
        assert!(moving.is_empty());
        assert_eq!(s.rows.velocity[0], [0.0; 3]);
        assert_eq!(s.rows.orientation[1], rigid::UNTURNED);
        assert!(!s.rows.awake[0] && !s.rows.awake[1]);
    }

    /// Events and listener calls are queued in Python's order and drained.
    #[test]
    fn rest_is_told_in_order() {
        let mut s = two();
        s.events_wanted = true;
        s.set_rest_callback(0, true);
        s.on_rest(0, 7);
        s.on_rest(0, 7);
        s.on_rest(0, 9);
        s.off_rest(0, 9);
        s.on_rest(0, 3);
        s.rows.awake = vec![false, false];
        let mut writes = Vec::new();
        let grid = SpatialGrid::new();
        s.after_step(
            &grid,
            None,
            &[0, 1],
            None,
            &[true, false],
            |_| (true, true),
            &mut writes,
        );
        let mut notices = Vec::new();
        s.drain_notices(&mut notices);
        assert_eq!(
            notices,
            [
                Notice::RestCallback { row: 0 },
                Notice::Rest {
                    row: 0,
                    listener: 7
                },
                Notice::Rest {
                    row: 0,
                    listener: 3
                }
            ]
        );
        let mut events = Vec::new();
        s.drain_events(&mut events);
        assert_eq!(events, [Event::Rest { row: 0 }]);
        assert!(s.events.is_empty());
        assert_eq!(writes.len(), 2);
    }

    /// Carried bodies take where the engine put them and the speed they were
    /// moved at; a body drawn between steps blends from where it was.
    #[test]
    fn carried_and_drawn() {
        let mut s = two();
        s.kinematic[1] = true;
        s.begin_fixed_step();
        s.refresh_carried(|_| (Some([33.0, 10.0, 0.0]), Some([0.0; 3])));
        assert_eq!(s.rows.position[1], [33.0, 10.0, 0.0]);
        assert!((s.rows.velocity[1][0] - 90.0).abs() < 1e-9);
        assert!(s.recover[1]);
        s.note_moving(&[0]);
        s.rows.position[0][0] += 3.0;
        s.after_solve(&[0], &[false, false]);
        s.interpolation_alpha = 0.5;
        let (mut rows, mut at, mut q) = (Vec::new(), Vec::new(), Vec::new());
        s.render_poses(&mut rows, &mut at, &mut q);
        assert_eq!(rows, [0]);
        assert_eq!(at[0], [1.5, 10.0, 0.0]);
        assert_eq!(s.render_position(1), Some(s.origin[1]));
    }

    /// Two bodies placed inside each other are parted, by inverse mass, no
    /// further than RECOVERY_SPEED a step.
    #[test]
    fn recover_parts_overlapping_bodies() {
        let mut s = Soma::new();
        s.register(&desc([0.0, 10.0, 0.0], [4.0; 3]));
        s.register(&desc([2.0, 10.0, 0.0], [4.0; 3]));
        s.packed(0, &SpatialGrid::new(), None);
        assert!(s.recover_due());
        let mut writes = Vec::new();
        s.recover(&SpatialGrid::new(), None, |_| (true, true), &mut writes);
        assert_eq!(s.recovered, [0, 1]);
        assert!(s.rows.position[0][0] < 0.0 && s.rows.position[1][0] > 2.0);
        assert!(s.recover[0] && s.recover[1] && !s.recover_all);
    }
}
