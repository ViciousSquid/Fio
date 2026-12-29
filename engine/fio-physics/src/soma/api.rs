//! Soma's public API apart from stepping: bodies coming and going, the
//! world's controls, placements the engine makes, and pushes.
//!
//! Python reference: `engine/physics/soma.py::Soma` -- `add_body`,
//! `add_bodies`, `remove_body`, `clear`, `wake_all`, `reset_controls`,
//! `sync_entity_position`, `restore_placements`, `teleport_body`,
//! `impulse_radial`, `_apply`, `topple` / `_topple_index`, `stand`,
//! `_up_at`, and the restricted forms of `_settle_sunk_bodies` /
//! `_floor_tops` / `_wake_floating_near_bodies` they use.
//!
//! A body is its row (see `soma::query`); a body leaving reindexes the
//! rows behind it (`soma::stow`: [`Soma::row_map`], [`Soma::follow_rows`]).
//! Entity writes go out as [`SyncWrite`]s through [`Soma::sync`], with the
//! caller's `intact` (what `_written` remembers).
//!
//! Each is written in the order of NumPy's arithmetic for its expression
//! (`soma::query` docs). Inputs that are not finite are refused only where
//! a finite input gives Python's result: `topple`'s direction (Python's
//! infinite one spun the body NaN).
//!
//! Not here (they belong to the step and the player): `_placed`
//! (the interpolation's previous pose), `_recover_rows` (bodies that may
//! be inside another), `_publish` (the player's colliders) -- save in
//! `teleport_body`, which does all three as Python's does -- gravity
//! volumes' `_gravity_known` (`wake_all`, `_unstow`). A body's own gravity
//! is asked through `own_up`; the wake of floating bodies that knows it is
//! `Soma::wake_floating` (`after.rs`).

use super::beneath::Ask;
use super::control::capped;
use super::query::{ddot, gemv3, norm_ddot, np_maximum, np_minimum};
use super::{Soma, SyncWrite, TIER_NEAR};
use crate::grid::SpatialGrid;
use crate::rigid::bodies::{cross, dot_c, dot_s, norm_rows};
use crate::rigid::{self, roll::ZERO_G_PULL};
use crate::rules;
use fio_geometry::kinds::PASS_PROPS;

/// `MAX_SPEED`: the fastest a body moves, units a second.
pub const MAX_SPEED: f64 = 6000.0;
/// `MAX_SPIN`: the fastest a body spins, radians a second.
pub const MAX_SPIN: f64 = 60.0;
/// `PUSH_HIGH_SPEED`: thrown faster than this, a standing barrel goes
/// over.
pub const PUSH_HIGH_SPEED: f64 = 300.0;
/// `DEFAULT_TIME_SCALE`.
pub const DEFAULT_TIME_SCALE: f64 = 1.0;

const UP: [f64; 3] = [0.0, 1.0, 0.0];
/// So many floors, one on another, a body is lifted through at most.
pub(super) const LAYERS: usize = 4;

/// The console's controls besides `gravity` and `time_scale`
/// (`friction_scale`, `damping_scale`, `sleep_enabled`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Controls {
    pub friction_scale: f64,
    pub damping_scale: f64,
    pub sleep_enabled: bool,
}

impl Default for Controls {
    /// `DEFAULT_FRICTION_SCALE`, `DEFAULT_DAMPING_SCALE`,
    /// `DEFAULT_SLEEP_ENABLED`.
    fn default() -> Self {
        Controls {
            friction_scale: 1.0,
            damping_scale: 1.0,
            sleep_enabled: true,
        }
    }
}

/// `rigid._inv_inertia_apply` for one body, in NumPy's order: `R^T v`
/// strided, back with the contiguous sum.
pub(crate) fn inv_inertia_np(r: &rigid::Mat3, inv_moments: [f64; 3], v: [f64; 3]) -> [f64; 3] {
    let col = |k: usize| [r[0][k], r[1][k], r[2][k]];
    let local = [dot_s(col(0), v), dot_s(col(1), v), dot_s(col(2), v)];
    let l = [
        local[0] * inv_moments[0],
        local[1] * inv_moments[1],
        local[2] * inv_moments[2],
    ];
    [dot_c(r[0], l), dot_c(r[1], l), dot_c(r[2], l)]
}

impl Soma {
    /// `clear()`: no bodies, live or parked; the clock and the one-off work
    /// start again. The controls (`gravity`, `time_scale`, [`Controls`])
    /// stay as they are.
    pub fn clear(&mut self) {
        self.keep.clear();
        self.keep.resize(self.len(), false);
        self.retain_rows();
        self.stash = None;
        self.accumulator = 0.0;
        self.interpolation_alpha = 0.0;
        self.physics_steps = 0;
        self.wake_floating_pending = false;
        self.audit_after = 0;
        self.settle_due = false;
        self.boxes_fresh = false;
    }

    /// `add_body(brush)`: one body added while the session runs: registered,
    /// lifted onto its floor if placed sunk into it (`writes`), woken if
    /// nothing holds it up. The others carry on as they are. Its row.
    pub fn add_body(
        &mut self,
        desc: &super::BodyDesc,
        grid: &SpatialGrid,
        writes: &mut Vec<SyncWrite>,
    ) -> usize {
        let row = self.register(desc);
        self.settle_among(grid, &[row], writes);
        self.wake_floating_among(grid, Some(&[row]));
        row
    }

    /// `add_bodies(brushes)`: [`Soma::add_body`] for several (a barrel's
    /// debris), with one settle and one wake over them all. Their rows,
    /// into `rows`.
    pub fn add_bodies(
        &mut self,
        descs: &[super::BodyDesc],
        grid: &SpatialGrid,
        writes: &mut Vec<SyncWrite>,
        rows: &mut Vec<usize>,
    ) {
        rows.clear();
        for d in descs {
            rows.push(self.register(d));
        }
        if !rows.is_empty() {
            self.settle_among(grid, rows, writes);
            self.wake_floating_among(grid, Some(rows));
        }
    }

    /// `remove_body(entity)`: the row's body is gone (despawned); what stood
    /// on it falls. The rows behind it move down one ([`Soma::row_map`],
    /// [`Soma::follow_rows`]). Returns whether it was the last body, live
    /// or parked, and the world was cleared ([`Soma::clear`]).
    pub fn remove_body(&mut self, row: usize) -> bool {
        if row >= self.len() {
            return false;
        }
        self.wake_dependents(&[row]);
        self.rows.solid[row] = false;
        self.solid[row] = false;
        if self.len() == 1 && self.stowed_len() == 0 {
            self.clear();
            return true;
        }
        self.keep.clear();
        self.keep.resize(self.len(), true);
        self.keep[row] = false;
        self.retain_rows();
        false
    }

    /// `wake_all()`: every body that can move wakes (the console's controls
    /// changed).
    pub fn wake_all(&mut self) {
        for i in 0..self.len() {
            if self.physics_enabled[i] && !self.kinematic[i] {
                self.rows.awake[i] = true;
                self.rows.still[i] = 0.0;
            }
        }
    }

    /// `reset_controls()`: the world's controls back to their defaults;
    /// every body woken.
    pub fn reset_controls(&mut self) {
        self.gravity = -rules::SV_GRAVITY;
        self.time_scale = DEFAULT_TIME_SCALE;
        self.controls = Controls::default();
        self.wake_all();
    }

    /// `sync_entity_position(entity, wake)`: the engine moved the row's
    /// entity (a teleport, a cutscene) to `origin` turned `rotation` (its
    /// `pos` and `properties['rotation']`, `None` when unreadable): the body
    /// takes it, and what rests on it falls. With `wake`, it falls from
    /// there, still.
    pub fn sync_entity_position(
        &mut self,
        row: usize,
        origin: Option<[f64; 3]>,
        rotation: Option<[f64; 3]>,
        wake: bool,
    ) {
        if row >= self.len() {
            return;
        }
        self.take_placement(row, origin, rotation);
        self.wake_dependents(&[row]);
        self.forget_boxes();
        if wake {
            self.kinematic[row] = false;
            self.rows.velocity[row] = [0.0; 3];
            self.rows.spin[row] = [0.0; 3];
            self.rows.awake[row] = true;
            self.rows.still[row] = 0.0;
        }
    }

    /// `restore_placements(entities)`: a saved game put the rows' entities
    /// back where they were saved (`placement(row)`: as for
    /// [`Soma::sync_entity_position`]): taken, stopped; what rests on them
    /// wakes, and of them only those with nothing under them. One that slept
    /// and is put where it lay sleeps on: a map may have it a hair above
    /// what it stands on.
    pub fn restore_placements(
        &mut self,
        grid: &SpatialGrid,
        rows: &[usize],
        mut placement: impl FnMut(usize) -> (Option<[f64; 3]>, Option<[f64; 3]>),
    ) {
        let n = self.len();
        let mut found = std::mem::take(&mut self.picked);
        found.clear();
        found.extend(rows.iter().copied().filter(|&r| r < n));
        if !found.is_empty() {
            found.retain(|&i| {
                let was = (self.rows.position[i], self.rows.orientation[i]);
                let (origin, rotation) = placement(i);
                self.take_placement(i, origin, rotation);
                self.rows.velocity[i] = [0.0; 3];
                self.rows.spin[i] = [0.0; 3];
                let near =
                    |a: &[f64], b: &[f64]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-9);
                // (A turn and its negative are the same turn.)
                let turn = self.rows.orientation[i];
                let lay = near(&was.0, &self.rows.position[i])
                    && (near(&was.1, &turn) || near(&was.1, &turn.map(|v| -v)));
                self.rows.awake[i] || !lay
            });
            self.wake_dependents(&found);
            self.forget_boxes();
            self.wake_floating_among(grid, Some(&found));
        }
        self.picked = found;
    }

    /// The bodies at rest: `(row, whether it stands, the row it stands on or
    /// less than 0)`, for a save (Rust-only).
    pub fn at_rest(&self) -> impl Iterator<Item = (usize, bool, i64)> + '_ {
        (0..self.len())
            .filter(|&i| !self.rows.awake[i] && !self.kinematic[i])
            .map(|i| (i, self.grounded[i], self.support[i] as i64))
    }

    /// The body of `row` lies still where it is, as [`at_rest`](Self::at_rest)
    /// told of it.
    pub fn lay_to_rest(&mut self, row: usize, grounded: bool, support: Option<usize>) {
        if row >= self.len() || self.kinematic[row] {
            return;
        }
        self.rows.velocity[row] = [0.0; 3];
        self.rows.spin[row] = [0.0; 3];
        self.rows.awake[row] = false;
        self.grounded[row] = grounded;
        self.support[row] = support.filter(|&s| s < self.len()).map_or(-1, |s| s as _);
    }

    /// `teleport_body(entity, centre, orientation, velocity, spin)`: a
    /// portal transit. The body's centre put at `centre`, turned to the
    /// quaternion `orientation` (normalised), moving and spinning at
    /// `velocity` / `spin` when given and finite (capped at
    /// [`MAX_SPEED`] / [`MAX_SPIN`]); drawn there at once, awake, what stood
    /// on it falling, its entity written now. Whether it was put there (a
    /// non-finite centre or turn, or a zero turn, is refused).
    #[allow(clippy::too_many_arguments)]
    pub fn teleport_body(
        &mut self,
        row: usize,
        centre: [f64; 3],
        orientation: rigid::Quat,
        velocity: Option<[f64; 3]>,
        spin: Option<[f64; 3]>,
        intact: impl FnMut(usize) -> (bool, bool),
        writes: &mut Vec<SyncWrite>,
    ) -> bool {
        if row >= self.len() {
            return false;
        }
        let length = norm_ddot(&orientation);
        if !(centre.iter().all(|v| v.is_finite())
            && orientation.iter().all(|v| v.is_finite())
            && length > 1e-9)
        {
            return false;
        }
        self.wake_dependents(&[row]);
        self.rows.position[row] = centre;
        let q = orientation.map(|v| v / length);
        self.rows.orientation[row] = q;
        if let Some(v) = velocity.filter(|v| v.iter().all(|x| x.is_finite())) {
            self.rows.velocity[row] = capped(v, MAX_SPEED);
        }
        if let Some(w) = spin.filter(|w| w.iter().all(|x| x.is_finite())) {
            self.rows.spin[row] = capped(w, MAX_SPIN);
        }
        let t = gemv3(&rigid::qmat(q), self.offset[row]);
        self.set_origin(row, [centre[0] - t[0], centre[1] - t[1], centre[2] - t[2]]);
        // Drawn where it is now, not on its way there.
        self.placed(row);
        self.grounded[row] = false;
        self.support[row] = -1;
        self.quiet[row] = false;
        self.rows.awake[row] = true;
        self.rows.still[row] = 0.0;
        self.forget_boxes();
        // `_recover_rows.add(index)`: it may have come out inside another.
        if !self.recover_all && row < self.recover.len() {
            self.recover[row] = true;
        }
        self.sync(&[row], intact, writes);
        self.publish(&[row]);
        true
    }

    /// `_apply(rows, impulse, point)` for several rows at once: each
    /// one's velocity changed by its `impulse / mass` and, met at its
    /// point, its spin by the impulse's turn; all wake, and what rests on
    /// those that slept.
    pub fn apply_rows(&mut self, rows: &[usize], impulse: &[[f64; 3]], point: Option<&[[f64; 3]]>) {
        let mut asleep = std::mem::take(&mut self.found);
        asleep.clear();
        asleep.extend(rows.iter().copied().filter(|&r| !self.rows.awake[r]));
        for (k, &r) in rows.iter().enumerate() {
            let m = self.rows.inv_mass[r];
            let (v, j) = (self.rows.velocity[r], impulse[k]);
            self.rows.velocity[r] = [v[0] + j[0] * m, v[1] + j[1] * m, v[2] + j[2] * m];
            if let Some(points) = point {
                let p = self.rows.position[r];
                let at = points[k];
                let arm = [at[0] - p[0], at[1] - p[1], at[2] - p[2]];
                let turn = cross(arm, j);
                let rotation = rigid::qmat(self.rows.orientation[r]);
                let d = inv_inertia_np(&rotation, self.rows.inv_moments[r], turn);
                let w = self.rows.spin[r];
                self.rows.spin[r] = [w[0] + d[0], w[1] + d[1], w[2] + d[2]];
            }
        }
        for &r in rows {
            self.rows.awake[r] = true;
            self.rows.still[r] = 0.0;
            self.quiet[r] = false;
        }
        if !asleep.is_empty() {
            self.wake_dependents(&asleep);
        }
        self.found = asleep;
    }

    /// `impulse_radial(centre, radius, strength)`: an explosion. Every body
    /// within `radius` of `centre` pushed away from it, `strength` at the
    /// centre falling to nothing at the radius, where it is nearest the
    /// blast (so one off to one side turns too); a standing barrel thrown
    /// faster than a run goes over, away. The rows pushed, into `out`.
    pub fn impulse_radial(
        &mut self,
        centre: [f64; 3],
        radius: f64,
        strength: f64,
        out: &mut Vec<usize>,
    ) {
        out.clear();
        if !(radius > 0.0) || self.is_empty() || !centre.iter().all(|v| v.is_finite()) {
            return;
        }
        let mut found = std::mem::take(&mut self.picked);
        self.rows_in_box(
            centre.map(|v| v - radius),
            centre.map(|v| v + radius),
            &mut found,
        );
        found.retain(|&i| !self.kinematic[i] && self.physics_enabled[i]);
        let position = &self.rows.position;
        found.retain(|&i| {
            let p = position[i];
            norm_rows([p[0] - centre[0], p[1] - centre[1], p[2] - centre[2]]) < radius
        });
        if found.is_empty() {
            self.picked = found;
            return;
        }
        // `_ups(found)`: None unless one of them has its own gravity, and
        // then every one of them along its up (the world's from its pull).
        let own = found.iter().any(|&i| self.own_up(i).is_some());
        let world_up = rigid::roll::up_of([0.0, self.gravity, 0.0]);
        self.world_boxes();
        let mut impulses = std::mem::take(&mut self.points);
        let mut nearest = std::mem::take(&mut self.local);
        let mut dirs = std::mem::take(&mut self.sy);
        impulses.clear();
        nearest.clear();
        dirs.clear();
        for &i in &found {
            let p = self.rows.position[i];
            let away = [p[0] - centre[0], p[1] - centre[1], p[2] - centre[2]];
            let distance = norm_rows(away);
            let (up, pull) = if own {
                self.own_up(i).unwrap_or(world_up)
            } else {
                (UP, 0.0)
            };
            let straight_up = if own && pull >= ZERO_G_PULL { up } else { UP };
            let direction = if distance > 1e-6 {
                let d = np_maximum(distance, 1e-6);
                away.map(|v| v / d)
            } else {
                straight_up
            };
            let push = strength * (1.0 - distance / radius);
            let (lo, hi) = (self.boxes_lo[i], self.boxes_hi[i]);
            let mut near: [f64; 3] =
                std::array::from_fn(|k| np_minimum(np_maximum(centre[k], lo[k]), hi[k]));
            if own {
                let along = dot_c([near[0] - p[0], near[1] - p[1], near[2] - p[2]], up);
                near = std::array::from_fn(|k| near[k] - up[k] * along);
            } else {
                near[1] = p[1];
            }
            impulses.push(direction.map(|v| v * push));
            nearest.push(near);
            dirs.extend_from_slice(&direction);
            dirs.push(push);
        }
        self.apply_rows(&found, &impulses, Some(&nearest));
        for (k, &i) in found.iter().enumerate() {
            let push = dirs[4 * k + 3];
            if push * self.rows.inv_mass[i] >= PUSH_HIGH_SPEED && self.topples[i] {
                let d = [dirs[4 * k], dirs[4 * k + 1], dirs[4 * k + 2]];
                self.topple(i, d);
            }
        }
        out.extend_from_slice(&found);
        self.points = impulses;
        self.local = nearest;
        self.sy = dirs;
        self.picked = found;
    }

    /// `topple(entity, direction)` / `_topple_index`: knock the row's body
    /// over toward `direction`, if it falls over (a barrel), can be pushed
    /// and stands. Whether it was knocked. A non-finite direction knocks
    /// nothing (Rust-only guard: Python spun it NaN).
    pub fn topple(&mut self, row: usize, direction: [f64; 3]) -> bool {
        if !self.pushable(row) || !self.topples[row] || self.tipped(row) {
            return false;
        }
        if !direction.iter().all(|v| v.is_finite()) {
            return false;
        }
        let mut d = direction;
        let (mut up, mut pull) = (UP, self.gravity.abs());
        if let Some((u, p)) = self.own_up(row) {
            up = u;
            pull = p;
            if pull < ZERO_G_PULL {
                return false; // zero-g: there is no over
            }
            let along = ddot(&d, &up);
            d = std::array::from_fn(|k| d[k] - up[k] * along);
        } else {
            d[1] = 0.0;
        }
        let length = norm_ddot(&d);
        if !(length > 1e-9) {
            return false;
        }
        d = d.map(|v| v / length);
        // A shove at the top: enough to carry it past its balance.
        let half_height = self.rows.half[row][1];
        let radius = self.rows.half[row][0];
        let need =
            2.5 * (pull * rules::py_max(radius, 1.0)).sqrt() / rules::py_max(half_height, 1.0);
        let k = rules::py_max(need, 3.0);
        let c = cross(up, d);
        let w = self.rows.spin[row];
        self.rows.spin[row] = [w[0] + c[0] * k, w[1] + c[1] * k, w[2] + c[2] * k];
        let v = self.rows.velocity[row];
        self.rows.velocity[row] = [v[0] + d[0] * 30.0, v[1] + d[1] * 30.0, v[2] + d[2] * 30.0];
        self.wake(row, None);
        true
    }

    /// `stand(entity)`: stand the row's body up again if it is lying, its
    /// foot where it was, and hand its pose back. Whether it was lying.
    /// (As in Python, the kept world boxes are not forgotten.)
    pub fn stand(
        &mut self,
        row: usize,
        intact: impl FnMut(usize) -> (bool, bool),
        writes: &mut Vec<SyncWrite>,
    ) -> bool {
        if row >= self.len() || !self.tipped(row) {
            return false;
        }
        let (kind, half) = (self.rows.kind[row], self.rows.half[row]);
        let reach =
            |q: rigid::Quat, up: [f64; 3]| rigid::pairs::extent_np(kind, half, &rigid::qmat(q), up);
        match self.own_up(row).filter(|(up, _)| up[1] < 0.999) {
            Some((up, _)) => {
                // Stood up along its own gravity, its foot where it was.
                let p = self.rows.position[row];
                let along = ddot(&p, &up);
                let bottom = along - reach(self.rows.orientation[row], up);
                let q = super::control::upright(self.rows.orientation[row], Some(up));
                self.rows.orientation[row] = q;
                let k = bottom + reach(q, up) + 0.5 - along;
                self.rows.position[row] = std::array::from_fn(|i| p[i] + up[i] * k);
            }
            None => {
                let bottom = self.rows.position[row][1] - reach(self.rows.orientation[row], UP);
                let q = super::control::upright(self.rows.orientation[row], None);
                self.rows.orientation[row] = q;
                self.rows.position[row][1] = bottom + reach(q, UP) + 0.5;
            }
        }
        self.rows.velocity[row] = [0.0; 3];
        self.rows.spin[row] = [0.0; 3];
        self.sync(&[row], intact, writes);
        self.wake(row, None);
        true
    }

    /// `_up_at(row)`: the row's own up, or `None`: the world's.
    pub fn up_at(&self, row: usize) -> Option<[f64; 3]> {
        self.own_up(row).map(|(up, _)| up)
    }

    /// `_settle_sunk_bodies(among)`: of the rows `among`, each placed sunk
    /// into a floor is lifted onto its surface and handed back (`writes`;
    /// a new row is always written).
    pub fn settle_among(
        &mut self,
        grid: &SpatialGrid,
        among: &[usize],
        writes: &mut Vec<SyncWrite>,
    ) {
        let n = self.len();
        self.keep.clear();
        self.keep.resize(n, false);
        for &r in among {
            if r < n {
                self.keep[r] = true;
            }
        }
        let mut found = std::mem::take(&mut self.found);
        found.clear();
        found.extend((0..n).filter(|&i| {
            self.keep[i] && self.physics_enabled[i] && self.solid[i] && !self.inactive[i]
        }));
        self.keep.clear();
        if found.iter().any(|&i| self.own_up(i).is_some()) {
            // Lifted along the world's y only where that is its up.
            let world_up = rigid::roll::up_of([0.0, self.gravity, 0.0]).0;
            found.retain(|&i| self.own_up(i).map_or(world_up, |(u, _)| u)[1] > 0.999);
        }
        if found.is_empty() {
            self.found = found;
            return;
        }
        // Lifted onto a floor, one may be sunk in the next that lies on it (a
        // mat on a desk): on until it stands free, or it would be lifted
        // again whenever it wakes.
        let (mut all, mut left) = (Vec::new(), found.clone());
        for _ in 0..LAYERS {
            self.lift(grid, &mut left);
            if left.is_empty() {
                break;
            }
            all.extend(left.iter().copied());
        }
        all.sort_unstable();
        all.dedup();
        found.clone_from(&all);
        self.sync(&found, |_| (true, true), writes);
        self.found = found;
    }

    /// Each of `rows` that is sunk into the highest floor at or below its
    /// centre is lifted onto it; those that were not are taken out.
    fn lift(&mut self, grid: &SpatialGrid, rows: &mut Vec<usize>) {
        self.sx.clear();
        self.sz.clear();
        self.sy.clear();
        for &i in rows.iter() {
            let p = self.rows.position[i];
            self.sx.push(p[0]);
            self.sz.push(p[2]);
            self.sy.push(p[1]);
        }
        // `_floor_tops`: the highest floor top at or below each centre.
        let mut tops = grid.raycast_down_batch(&self.sx, &self.sz, &self.sy, PASS_PROPS);
        for t in tops.iter_mut() {
            if !t.is_finite() {
                *t = f64::NEG_INFINITY;
            }
        }
        if let Some(heights) = grid.terrain_heights(&self.sx, &self.sz) {
            for k in 0..tops.len() {
                let h = heights[k];
                if h.is_finite() && h <= self.sy[k] {
                    tops[k] = np_maximum(tops[k], h);
                }
            }
        }
        let mut lifted = 0;
        for k in 0..rows.len() {
            let i = rows[k];
            let rotation = rigid::qmat(self.rows.orientation[i]);
            let bottom = self.sy[k]
                - rigid::pairs::extent_np(self.rows.kind[i], self.rows.half[i], &rotation, UP);
            let floor = tops[k];
            if floor > bottom && floor <= self.sy[k] {
                self.rows.position[i][1] += floor - bottom;
                rows[lifted] = i;
                lifted += 1;
            }
        }
        rows.truncate(lifted);
    }

    /// `prepare()` as Play start makes it (`_wake_floating_near_bodies()`
    /// over every body, once), through [`Soma::wake_floating_among`]: with
    /// the world boxes kept as Python keeps them, and its points turned in
    /// NumPy's order. `_recover` (parting bodies placed inside each other)
    /// is not ported here: it is the step's.
    ///
    /// Under the gravity volumes (`field`), as `_wake_floating_near_bodies`
    /// asks `_gravity_live()`: a body resting on a floor in a chamber that
    /// pulls up is in the air ([`Soma::wake_floating`]).
    pub fn prepare_play(
        &mut self,
        grid: &SpatialGrid,
        field: Option<&crate::gravity_volumes::GravityVolumes>,
    ) {
        if self.is_empty() || !self.wake_floating_pending {
            return;
        }
        self.wake_floating_pending = false;
        self.wake_floating(grid, field, None);
    }

    /// `_wake_floating_near_bodies(among)` under the world's gravity: wake
    /// each NEAR body of `among` (`None`: all) with nothing under it --
    /// neither the world within two units of its contact points nor another
    /// body's (kept) box; one on another body rests on it.
    pub fn wake_floating_among(&mut self, grid: &SpatialGrid, among: Option<&[usize]>) {
        let n = self.len();
        self.keep.clear();
        match among {
            Some(among) => {
                self.keep.resize(n, false);
                for &r in among {
                    if r < n {
                        self.keep[r] = true;
                    }
                }
            }
            None => self.keep.resize(n, true),
        }
        let mut found = std::mem::take(&mut self.found);
        found.clear();
        found.extend((0..n).filter(|&i| {
            self.keep[i]
                && self.physics_enabled[i]
                && self.solid[i]
                && !self.kinematic[i]
                && !self.rows.awake[i]
                && !self.inactive[i]
                && self.tier[i] == TIER_NEAR
        }));
        self.keep.clear();
        if found.is_empty() {
            self.found = found;
            return;
        }
        self.points.clear();
        self.owner.clear();
        for &i in &found {
            let rotation = rigid::qmat(self.rows.orientation[i]);
            self.local.clear();
            rigid::world::points(
                self.rows.kind[i],
                self.rows.half[i],
                &rotation,
                UP,
                &mut self.local,
            );
            let p = self.rows.position[i];
            for l in &self.local {
                let w = rigid::world::mat_vec_np(&rotation, *l);
                self.points
                    .push([p[0] + w[0], p[1] + w[1] - 2.0, p[2] + w[2]]);
                self.owner.push(i);
            }
        }
        let mut c = std::mem::take(&mut self.contacts);
        rigid::world::world_contacts(grid, &self.points, &self.points, None, &mut c);
        self.floor_held.clear();
        self.floor_held.resize(n, false);
        for (k, &i) in self.owner.iter().enumerate() {
            if c.depth[k] > 0.0 && c.normal[k][1] > 0.3 {
                self.floor_held[i] = true;
            }
        }
        self.contacts = c;
        self.world_boxes();
        let mut beneath = std::mem::take(&mut self.beneath);
        beneath.asks.clear();
        let asks = found.iter().filter(|&&i| !self.floor_held[i]);
        beneath.asks.extend(asks.map(|&row| Ask {
            row,
            axis: 1,
            up: true,
        }));
        self.rest_or_wake(&mut beneath);
        self.beneath = beneath;
        self.found = found;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::soma::tests::desc;

    /// A blast pushes what is within its radius away from it, harder the
    /// nearer, and turns one met off its centre; nothing outside it.
    #[test]
    fn a_blast_pushes_away() {
        let mut s = Soma::new();
        s.register(&desc([50.0, 10.0, 0.0], [10.0; 3]));
        s.register(&desc([500.0, 10.0, 0.0], [10.0; 3]));
        let mut out = Vec::new();
        s.impulse_radial([0.0, 10.0, 0.0], 100.0, 1000.0, &mut out);
        assert_eq!(out, [0]);
        assert_eq!(s.rows.velocity[0], [25.0, 0.0, 0.0]);
        assert!(s.rows.awake[0] && !s.rows.awake[1]);
    }

    /// Removing a body renumbers the rows behind it and their supports;
    /// the last one clears the world.
    #[test]
    fn removal_renumbers_and_the_last_clears() {
        let mut s = Soma::new();
        for k in 0..3 {
            s.register(&desc([0.0, 20.0 + 40.0 * k as f64, 0.0], [10.0; 3]));
        }
        s.support[2] = 1;
        s.rows.awake[2] = true;
        s.physics_steps = 7;
        assert!(!s.remove_body(0));
        assert_eq!(s.row_map(), [-1, 0, 1]);
        assert_eq!(s.support, [-1, 0]);
        assert!(!s.remove_body(0));
        assert_eq!(s.support, [-1]);
        assert!(s.remove_body(0));
        assert!(s.is_empty());
        assert_eq!(s.physics_steps, 0);
    }

    /// A tall body knocked over spins over, away; lying, it is stood up
    /// with its foot where it was.
    #[test]
    fn topple_and_stand() {
        let mut s = Soma::new();
        let mut d = desc([0.0, 30.0, 0.0], [10.0, 30.0, 10.0]);
        d.topples = true;
        s.register(&d);
        assert!(!s.topple(0, [0.0, 1.0, 0.0]), "no way over");
        assert!(!s.topple(0, [f64::INFINITY, 0.0, 0.0]));
        assert!(s.topple(0, [2.0, 5.0, 0.0]));
        assert_eq!(s.rows.velocity[0], [30.0, 0.0, 0.0]);
        assert!(s.rows.spin[0][2] < 0.0);
        let mut w = Vec::new();
        assert!(!s.stand(0, |_| (true, true), &mut w));
        s.rows.orientation[0] = rigid::quat_from_rotation([0.0, 0.0, 90.0]);
        assert!(s.stand(0, |_| (true, true), &mut w));
        assert!(!s.tipped(0));
        assert_eq!(w.len(), 1);
    }
}
