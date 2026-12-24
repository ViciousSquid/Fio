//! Soma's bodies under gravity volumes: each falling body asks the volumes
//! in play for its own gravity, keeps the answer and the box it holds in,
//! and a volume's change wakes (and, when its pull turns, lets go of) what
//! rests in it.
//!
//! Python reference: `engine/physics/soma.py::Soma` -- `_gravity_live`,
//! `_ask_gravity`, `_own_gravity`, `_ups`, `_wake_in_volumes`,
//! `_pull_turns`, `_release`, `gravity_moved`, the module's `_pull_of`, the
//! volume check at the top of `step` and the asking block of `_fixed_step`.
//!
//! # Python's `gravity_field`, here
//!
//! Soma holds no reference to the volumes: every function that reads them
//! takes the session's [`GravityVolumes`] (`None`: no field) and the
//! [`SpatialGrid`] their lookups go through. The token `_gravity_live`
//! compares (`id(field.volumes)`) is [`GravityVolumes::reads`].
//!
//! # `_ups`, split in two
//!
//! Python's `_ups(index)` both asks the volumes about a row never asked
//! since they were read and reads the answer. Here the asking half is
//! [`Soma::gravity_ready`] (it needs the volumes and the grid) and the
//! reading half is [`Soma::own_up`] (`&self`, in `soma::control`), which
//! reads what was asked. **Whoever calls a control that reaches `_ups`
//! (`hold`, `set_kinematic`, `tipped`) calls `gravity_ready(grid, field,
//! &[row])` first**, as Python's `_ups` would have asked at that moment;
//! the functions of `soma::after` that reach `_ups` call it themselves.
//!
//! # Order in a tick (`Soma.step`, `_fixed_step`)
//!
//! 1. top of `step(delta)`: [`Soma::wake_in_changed`] (the volumes that
//!    changed this tick wake what is in them);
//! 2. in `_fixed_step`, after `rows.falls` is masked by the held bodies and
//!    before `rigid.step`: [`Soma::ask_step_gravity`], which fills
//!    [`Soma::own_g`] (`gravity_vec` for `rigid.step` when
//!    [`Soma::own_g_on`]);
//! 3. a body put somewhere new (a portal, a teleport):
//!    [`Soma::gravity_moved`].

pub mod rng;

use super::after::TIER_DISTANT;
use super::Soma;
use crate::gravity_volumes::{GravityBoxes, GravityVolumes, Volume, AFFECTS_PHYSICS, GRACE_TIME};
use crate::grid::SpatialGrid;
use crate::rigid::bodies::{dot_c, norm_rows};
use crate::rigid::roll::up_of;
use fio_world::Handle;

/// `RELEASE_SPIN`: the spin (radians a second, between these) a turned
/// pull lets go of a resting body with.
pub const RELEASE_SPIN: (f64, f64) = (0.6, 2.0);
/// `RELEASE_DRIFT`: its drift across the new pull, up to this (units a
/// second).
pub const RELEASE_DRIFT: f64 = 30.0;

/// Reusable buffers (no allocation once grown).
#[derive(Debug, Default)]
pub(crate) struct Scratch {
    positions: Vec<[f64; 3]>,
    boxes: GravityBoxes,
    ask: Vec<usize>,
    found: Vec<usize>,
    hit: Vec<bool>,
    /// Per turned volume, `found.len()` flags (`held` of `turned`).
    turned: Vec<bool>,
    pulls: Vec<[f64; 3]>,
    turns: Vec<bool>,
    any_turned: Vec<bool>,
    pull_at: Vec<usize>,
    release: Vec<usize>,
    draws: Vec<[f64; 3]>,
    volumes: Vec<Handle>,
}

/// `_pull_of(volume)`: the way it pulls now (the world's while it is off).
pub fn pull_of(v: &Volume) -> [f64; 3] {
    if v.enabled {
        v.down
    } else {
        [0.0, -1.0, 0.0]
    }
}

/// `live` of `_fixed_step` for one row: simulated now.
fn live(s: &Soma, i: usize) -> bool {
    s.physics_enabled[i] && !s.kinematic[i] && !s.inactive[i] && s.tier[i] < TIER_DISTANT
}

fn finite(p: [f64; 3]) -> bool {
    p.iter().all(|v| v.is_finite())
}

impl Soma {
    /// `_gravity_live()`: whether gravity volumes are in play for bodies
    /// (`field` active, pulling physics). The volumes read anew (a new
    /// [`GravityVolumes::reads`]) ask every body anew and forget the pulls
    /// last seen. Kept in [`Soma::gravity_on`].
    pub fn gravity_live(&mut self, field: Option<&GravityVolumes>) -> bool {
        let on = match field {
            Some(f) if f.active && f.affects & AFFECTS_PHYSICS != 0 => {
                if self.gravity_token != Some(f.reads) {
                    self.gravity_token = Some(f.reads);
                    self.gravity_known.fill(false);
                    self.volume_downs.clear();
                    for v in &f.volumes {
                        let pull = pull_of(v);
                        match self.volume_downs.iter_mut().find(|(h, _)| *h == v.brush) {
                            Some(d) => d.1 = pull,
                            None => self.volume_downs.push((v.brush, pull)),
                        }
                    }
                }
                true
            }
            _ => false,
        };
        self.gravity_on = on;
        on
    }

    /// `_ask_gravity(field, index, dt)`: ask the volumes the gravity of
    /// rows `index` and keep it in their rows -- a volume's where one holds
    /// the body (and pulls otherwise than the world), else the one it left
    /// for [`GRACE_TIME`] (counted down by `dt`), else NaN (the world's) --
    /// with the box each answer holds in.
    pub fn ask_gravity(&mut self, grid: &SpatialGrid, field: &GravityVolumes, index: &[usize], dt: f64) {
        let mut sc = std::mem::take(&mut self.gravity_scratch);
        sc.positions.clear();
        sc.positions.extend(index.iter().map(|&i| self.rows.position[i]));
        field.gravity_boxes(grid, &sc.positions, AFFECTS_PHYSICS, &mut sc.boxes);
        let world_y = self.gravity;
        for (k, &i) in index.iter().enumerate() {
            self.gravity_lo[i] = sc.boxes.lo[k];
            self.gravity_hi[i] = sc.boxes.hi[k];
        }
        for (k, &i) in index.iter().enumerate() {
            if !sc.boxes.inside[k] {
                continue;
            }
            let s = sc.boxes.scale[k] * -world_y;
            let d = sc.boxes.down[k];
            let g = [d[0] * s, d[1] * s, d[2] * s];
            let g_world = [g[0], g[1] - world_y, g[2]];
            if g_world.iter().any(|v| v.abs() > 1e-6) {
                self.rows.gravity[i] = g;
                self.gravity_grace[i] = GRACE_TIME;
            } else {
                // Held by a volume pulling as the world does: the world's
                // at once, and no grace from a volume it came out of.
                self.rows.gravity[i] = [f64::NAN; 3];
                self.gravity_grace[i] = 0.0;
            }
        }
        for (k, &i) in index.iter().enumerate() {
            if sc.boxes.inside[k] {
                continue;
            }
            let left = self.gravity_grace[i] - dt;
            let keep = left > 0.0 && !self.rows.gravity[i][0].is_nan();
            self.gravity_grace[i] = if keep { left } else { 0.0 };
            if !keep {
                self.rows.gravity[i] = [f64::NAN; 3];
            } else {
                // Still pulled by the volume it left: an empty box, so it
                // is asked again each step until that is over.
                self.gravity_lo[i] = [f64::INFINITY; 3];
                self.gravity_hi[i] = [f64::NEG_INFINITY; 3];
            }
        }
        for &i in index {
            self.gravity_known[i] = true;
        }
        self.gravity_scratch = sc;
    }

    /// `_own_gravity([row])` for one row: its gravity, the world's
    /// (`[0, gravity, 0]`) where it has none of its own.
    pub fn own_gravity(&self, row: usize) -> [f64; 3] {
        let g = self.rows.gravity[row];
        if g[0].is_nan() {
            [0.0, self.gravity, 0.0]
        } else {
            g
        }
    }

    /// Whether any of `rows` has its own gravity while the volumes are in
    /// play: `_ups(rows)` (after [`Soma::gravity_ready`]) is not None.
    pub fn any_own_gravity(&self, rows: &[usize]) -> bool {
        self.gravity_on && rows.iter().any(|&i| !self.rows.gravity[i][0].is_nan())
    }

    /// `_ups(rows)[k]` for one row of a call that is not None: `(up,
    /// pull)` along its own gravity, the world's filled in.
    pub fn up_pull(&self, row: usize) -> ([f64; 3], f64) {
        up_of(self.own_gravity(row))
    }

    /// The asking half of `_ups(rows)`: with the volumes in play
    /// (`_gravity_live`), each of `rows` never asked since they were read
    /// (and put somewhere) is asked now. Returns whether they are in play.
    /// Call before [`Soma::own_up`] / [`Soma::tipped`] on a row.
    pub fn gravity_ready(&mut self, grid: &SpatialGrid, field: Option<&GravityVolumes>, rows: &[usize]) -> bool {
        if !self.gravity_live(field) {
            return false;
        }
        let Some(field) = field else { return false };
        let mut ask = std::mem::take(&mut self.gravity_scratch.ask);
        ask.clear();
        ask.extend(
            rows.iter()
                .copied()
                .filter(|&i| !self.gravity_known[i] && finite(self.rows.position[i])),
        );
        if !ask.is_empty() {
            // np.unique.
            ask.sort_unstable();
            ask.dedup();
            self.ask_gravity(grid, field, &ask, 0.0);
        }
        self.gravity_scratch.ask = ask;
        true
    }

    /// The gravity block of `_fixed_step`, before `rigid.step`: with the
    /// volumes in play, each simulated falling body not held in the hands
    /// asks them when its last answer may no longer hold -- never asked
    /// since they were read, out of the box that answer holds in, or a
    /// volume it left still pulling -- counting grace down by `dt`. Then
    /// `_own_gravity()`: [`Soma::own_g`] is every row's gravity (the
    /// world's filled in) and [`Soma::own_g_on`] whether any has its own
    /// (`gravity_vec` for `rigid.step`; off, the world's path).
    pub fn ask_step_gravity(&mut self, grid: &SpatialGrid, field: Option<&GravityVolumes>, dt: f64) {
        self.own_g_on = false;
        if !self.gravity_live(field) {
            return;
        }
        let Some(field) = field else { return };
        let mut ask = std::mem::take(&mut self.gravity_scratch.ask);
        ask.clear();
        for i in 0..self.len() {
            // `rows.falls` masked by the hands (`falls & ~_held`).
            if !(live(self, i) && self.rows.falls[i] && !self.held[i]) {
                continue;
            }
            let need = if !self.gravity_known[i] {
                true
            } else if self.rows.awake[i] {
                let at = self.rows.position[i];
                let (lo, hi) = (self.gravity_lo[i], self.gravity_hi[i]);
                (0..3).any(|k| at[k] < lo[k]) || (0..3).any(|k| at[k] > hi[k])
            } else {
                false
            };
            // Never one put nowhere: it has no place to be asked about.
            if need && finite(self.rows.position[i]) {
                ask.push(i);
            }
        }
        if !ask.is_empty() {
            self.ask_gravity(grid, field, &ask, dt);
        }
        self.gravity_scratch.ask = ask;
        let n = self.len();
        self.own_g.clear();
        self.own_g_on = (0..n).any(|i| !self.rows.gravity[i][0].is_nan());
        if self.own_g_on {
            for i in 0..n {
                let g = self.own_gravity(i);
                self.own_g.push(g);
            }
        }
    }

    /// The top of `step(delta)`: when the volumes in play pull bodies and
    /// some changed this tick, [`Soma::wake_in_volumes`] on those that pull
    /// physics.
    pub fn wake_in_changed(&mut self, grid: &SpatialGrid, field: Option<&GravityVolumes>) {
        let Some(f) = field else { return };
        if !(f.active && !f.changed.is_empty() && !self.is_empty() && f.affects & AFFECTS_PHYSICS != 0) {
            return;
        }
        let mut volumes = std::mem::take(&mut self.gravity_scratch.volumes);
        volumes.clear();
        volumes.extend(
            f.changed
                .iter()
                .copied()
                .filter(|&h| f.volume_of(h).is_some_and(|v| v.affects & AFFECTS_PHYSICS != 0)),
        );
        self.wake_in_volumes(grid, f, &volumes);
        self.gravity_scratch.volumes = volumes;
    }

    /// `_wake_in_volumes(volumes)`: gravity changed in `volumes`
    /// (direction, strength, on or off, or a blend under way). Every
    /// simulated body in one asks its gravity anew; those that fall wake
    /// (and what rests on them), and where a volume's pull turned, those
    /// whose own pull turns are let go of ([`Soma::release`]). A body whose
    /// kept answer's box the volume reaches asks again too, wherever it is.
    pub fn wake_in_volumes(&mut self, grid: &SpatialGrid, field: &GravityVolumes, volumes: &[Handle]) {
        let n = self.len();
        if n == 0 {
            return;
        }
        for &h in volumes {
            let Some(v) = field.volume_of(h) else { continue };
            for i in 0..n {
                let (lo, hi) = (self.gravity_lo[i], self.gravity_hi[i]);
                if (0..3).all(|k| lo[k] <= v.hi[k] && hi[k] >= v.lo[k]) {
                    self.gravity_known[i] = false;
                }
            }
        }
        let mut sc = std::mem::take(&mut self.gravity_scratch);
        sc.found.clear();
        sc.found.extend((0..n).filter(|&i| live(self, i)));
        if sc.found.is_empty() {
            self.gravity_scratch = sc;
            return;
        }
        let nf = sc.found.len();
        sc.hit.clear();
        sc.hit.resize(nf, false);
        sc.turned.clear();
        sc.pulls.clear();
        for &h in volumes {
            let Some(v) = field.volume_of(h) else { continue };
            let start = sc.turned.len();
            for (k, &i) in sc.found.iter().enumerate() {
                let x = self.rows.position[i];
                let reach = norm_rows(self.rows.half[i]);
                let held = (0..3).all(|a| x[a] + reach >= v.lo[a] && x[a] - reach <= v.hi[a]);
                sc.hit[k] |= held;
                sc.turned.push(held);
            }
            let pull = pull_of(v);
            let before = match self.volume_downs.iter_mut().find(|(b, _)| *b == v.brush) {
                Some(d) => Some(std::mem::replace(&mut d.1, pull)),
                None => {
                    self.volume_downs.push((v.brush, pull));
                    None
                }
            };
            if before.is_some_and(|b| b != pull) {
                sc.pulls.push(pull);
            } else {
                sc.turned.truncate(start);
            }
        }
        if !sc.hit.iter().any(|&h| h) {
            self.gravity_scratch = sc;
            return;
        }
        for (k, &i) in sc.found.iter().enumerate() {
            if sc.hit[k] {
                self.gravity_known[i] = false;
                self.gravity_grace[i] = 0.0;
            }
        }
        if !sc.pulls.is_empty() {
            // Only one whose own pull turns: in a smaller volume inside the
            // one that turned, its gravity is that one's still.
            sc.any_turned.clear();
            for (k, &i) in sc.found.iter().enumerate() {
                let any = (0..sc.pulls.len()).any(|t| sc.turned[t * nf + k]);
                sc.any_turned.push(self.rows.falls[i] && any);
            }
            self.pull_turns(grid, field, &mut sc);
            for t in 0..sc.pulls.len() {
                sc.release.clear();
                for k in 0..nf {
                    if sc.turned[t * nf + k] && sc.turns[k] {
                        sc.release.push(sc.found[k]);
                    }
                }
                let pull = sc.pulls[t];
                self.release(&mut sc.release, pull, &mut sc.draws);
            }
        }
        // Only what falls is woken by its gravity changing; awake ones
        // start their count to rest again.
        sc.release.clear();
        for (k, &i) in sc.found.iter().enumerate() {
            if sc.hit[k] && self.rows.falls[i] {
                self.rows.still[i] = 0.0;
                if !self.rows.awake[i] {
                    sc.release.push(i);
                }
            }
        }
        for &i in &sc.release {
            self.rows.awake[i] = true;
            self.quiet[i] = false;
        }
        if !sc.release.is_empty() {
            self.wake_dependents(&sc.release);
        }
        self.gravity_scratch = sc;
    }

    /// `_pull_turns(found, ask)` into `sc.turns`: of `sc.found`, which of
    /// `sc.any_turned` pull another way now than by their kept answer
    /// (`rows.gravity`, from before the change). A pull faded to nothing
    /// either side counts as turned.
    fn pull_turns(&mut self, grid: &SpatialGrid, field: &GravityVolumes, sc: &mut Scratch) {
        let nf = sc.found.len();
        sc.turns.clear();
        sc.turns.resize(nf, false);
        sc.pull_at.clear();
        sc.positions.clear();
        for k in 0..nf {
            let i = sc.found[k];
            if sc.any_turned[k] && finite(self.rows.position[i]) {
                sc.pull_at.push(k);
                sc.positions.push(self.rows.position[i]);
            }
        }
        if sc.pull_at.is_empty() {
            return;
        }
        field.gravity_boxes(grid, &sc.positions, AFFECTS_PHYSICS, &mut sc.boxes);
        let world = [0.0, self.gravity, 0.0];
        for (j, &k) in sc.pull_at.iter().enumerate() {
            let i = sc.found[k];
            let g = self.rows.gravity[i];
            let was = if g[0].is_nan() { world } else { g };
            let now = if sc.boxes.inside[j] {
                let s = sc.boxes.scale[j] * -world[1];
                let d = sc.boxes.down[j];
                [d[0] * s, d[1] * s, d[2] * s]
            } else {
                world
            };
            let (a, b) = (norm_rows(was), norm_rows(now));
            let live = a > 1e-9 && b > 1e-9;
            let same = live && dot_c(was, now) > (1.0 - 1e-9) * a * b;
            sc.turns[k] = !same;
        }
    }

    /// `_release(index, pull)`: let go of bodies `index` (not those in the
    /// hands), whose gravity just turned to `pull`, as a real one leaves
    /// where it lay: a spin of [`RELEASE_SPIN`] about a random axis and a
    /// drift of up to [`RELEASE_DRIFT`] across the pull, drawn from NumPy's
    /// `default_rng` seeded by the step and the count.
    fn release(&mut self, index: &mut Vec<usize>, pull: [f64; 3], draws: &mut Vec<[f64; 3]>) {
        index.retain(|&i| !self.held[i]);
        let n = index.len();
        if n == 0 {
            return;
        }
        let seed = self.physics_steps.wrapping_mul(1_000_003).wrapping_add(n as u64) & 0xFFFF_FFFF;
        let mut r = rng::DefaultRng::new(seed);
        let unit = |v: [f64; 3]| {
            let l = norm_rows(v).max(1e-9);
            [v[0] / l, v[1] / l, v[2] / l]
        };
        draws.clear();
        for _ in 0..n {
            draws.push([r.normal_std(), r.normal_std(), r.normal_std()]);
        }
        let (lo, hi) = RELEASE_SPIN;
        for (k, &i) in index.iter().enumerate() {
            let axis = unit(draws[k]);
            let u = r.uniform(lo, hi);
            let w = &mut self.rows.spin[i];
            for a in 0..3 {
                w[a] += axis[a] * u;
            }
        }
        draws.clear();
        for _ in 0..n {
            draws.push([r.normal_std(), r.normal_std(), r.normal_std()]);
        }
        for (k, &i) in index.iter().enumerate() {
            // Across the pull only: `drift -= outer(drift @ d, d)` (`d` is
            // one of the six axes, so the dot is exact in any order).
            let d = draws[k];
            let along = d[0] * pull[0] + d[1] * pull[1] + d[2] * pull[2];
            let across = [d[0] - along * pull[0], d[1] - along * pull[1], d[2] - along * pull[2]];
            let drift = unit(across);
            let u = r.uniform(0.0, RELEASE_DRIFT);
            let v = &mut self.rows.velocity[i];
            for a in 0..3 {
                v[a] += drift[a] * u;
            }
        }
    }

    /// `gravity_moved(entity)`: the row's body was put somewhere new (a
    /// portal, a teleport): it takes the gravity there at once, with no
    /// grace from where it was.
    pub fn gravity_moved(&mut self, row: usize) {
        if row >= self.len() {
            return;
        }
        self.gravity_known[row] = false;
        self.gravity_grace[row] = 0.0;
        self.rows.gravity[row] = [f64::NAN; 3];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A body moved through a portal forgets its gravity and its grace.
    #[test]
    fn gravity_moved_forgets() {
        let mut s = Soma::new();
        s.register(&crate::soma::tests::desc([0.0; 3], [4.0; 3]));
        s.rows.gravity[0] = [0.0, 800.0, 0.0];
        s.gravity_known[0] = true;
        s.gravity_grace[0] = 0.1;
        s.gravity_moved(0);
        assert!(s.rows.gravity[0][0].is_nan() && !s.gravity_known[0] && s.gravity_grace[0] == 0.0);
        s.gravity_moved(7);
    }

    /// Without a field nothing is in play: the world's way for every body.
    #[test]
    fn no_field_is_the_worlds() {
        let mut s = Soma::new();
        s.register(&crate::soma::tests::desc([0.0; 3], [4.0; 3]));
        assert!(!s.gravity_live(None));
        let empty = GravityVolumes::new();
        assert!(!s.gravity_live(Some(&empty)));
        assert_eq!(s.own_up(0), None);
        s.ask_step_gravity(&SpatialGrid::default(), Some(&empty), Soma::FIXED_DT);
        assert!(!s.own_g_on);
    }
}
