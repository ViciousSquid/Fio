//! What a mover that moved has on it and against it (Rust only: Python never
//! wakes a body for a mover, which goes on through it).
//!
//! Before each step the host names the movers that moved since the last one
//! ([`Moved`]: its own list, the rows of the mover table). For each, the
//! bodies near its box are taken from the grid of the bodies' boxes
//! (`soma::cells`), and of those
//!
//! * one that rests on it goes with it, and so does what rests on that one,
//!   and so on up ([`Soma::board`]). As long as they sleep and nothing is in
//!   their way they are put where the mover has taken them, as they lie, and
//!   sleep on. Else they are awake, and the step moves them with the mover
//!   ([`crate::rigid::carry`]): walls and other bodies are met on the way;
//! * one it has come into is woken, and pushed by the step (one that a fast
//!   mover would be past before that goes with it for the step);
//! * a mover that has gone further than a step can follow ([`PUT`]) was put
//!   there. No body has that speed from it. What rests on it goes along, as
//!   the player does, if nothing is between; else it stays, awake, and falls;
//! * one that is not simulated (parked by the streaming, or in a distant
//!   cell) and rests on it is put where the mover has taken it.
//!
//! No other body is looked at, and with no mover moved nothing is.
//!
//! A brush made `prop_physics` is a body itself. What rests on one is woken
//! as it starts to go ([`Soma::wake_on_brushes`]); friction does the rest.

use fio_geometry::kinds::PASS_PROPS;
use fio_geometry::placement::Runtime;
use fio_world::fasthash::FastSet;

use super::after::TIER_DISTANT;
use super::{Soma, SyncWrite};
use crate::gravity_volumes::GravityVolumes;
use crate::grid::{kind as row_kind, SpatialGrid};
use crate::rigid::bodies::norm_rows;
use crate::rigid::carry::{Carry, Motion};
use crate::rigid::rest::{REST_SPEED, REST_SPIN};
use crate::rigid::roll::{up_of, ZERO_G_PULL};
use crate::rigid::{self, world};

/// How far under a body what holds it up is looked for, and how far into it
/// the body may be (`SEAM`: as deep as a contact is still with the top).
const REACH: f64 = 2.0;
/// The depths it is looked for at: a table's top is thinner than that.
const UNDER: [f64; 4] = [0.25, 0.5, 1.0, REACH];
const SUNK: f64 = world::SEAM;
/// How far a body and what it stands on must be over each other.
const OVER: f64 = 0.1;
/// Places a body's points are looked at on a fast mover's way, and on that of
/// one that was put somewhere.
const MOST_PARTS: f64 = 16.0;
const MOST_PARTS_PUT: f64 = 512.0;
/// A mover that has gone further than this in a step was put there: a step of
/// the bodies takes four parts of its way at the most, each longer then than
/// a small body.
const PUT: f64 = 64.0;

/// A mover's grid row, and where it was at the last step (as a runtime
/// transform; where it is now the grid has).
#[derive(Clone, Copy, Debug)]
pub struct Moved {
    pub row: u32,
    pub from: Runtime,
}

/// What a mover is to a body near it.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Meets {
    Nothing,
    /// It rests on it.
    On,
    /// The mover is in it now.
    Into,
    /// The mover was in it on its way, and is past it, or far into it.
    Past,
}

/// A body: a row of the live ones, or of the parked.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Body {
    pub parked: bool,
    pub row: usize,
}

impl Body {
    fn live(row: usize) -> Body {
        Body { parked: false, row }
    }
}

/// A body that goes with a mover.
#[derive(Clone, Copy, Debug)]
struct Goes {
    body: Body,
    /// Which of the movers that moved.
    with: usize,
    /// Where in the list the lowest of its stack is, which the mover has on
    /// it.
    lowest: usize,
}

#[derive(Debug, Default)]
pub(crate) struct Scratch {
    near: Vec<usize>,
    points: Vec<[f64; 3]>,
    motions: Vec<Motion>,
    /// Those that go.
    taken: FastSet<Body>,
    goes: Vec<Goes>,
    /// Of those in `goes` that are the lowest of a stack: it cannot be left
    /// asleep.
    stirs: Vec<bool>,
    placed: Vec<usize>,
    parked: Vec<usize>,
    /// No step comes: see [`Soma::board`].
    frozen: bool,
}

type Box3 = ([f64; 3], [f64; 3]);

/// Whether the body in box `own` stands on the one in box `other`.
fn stands_on(own: Box3, other: Box3, up: [f64; 3]) -> bool {
    let mut axis = 1;
    for k in [0, 2] {
        if up[k].abs() > up[axis].abs() {
            axis = k;
        }
    }
    let gap = if up[axis] >= 0.0 {
        own.0[axis] - other.1[axis]
    } else {
        other.0[axis] - own.1[axis]
    };
    let over = |k: usize| own.0[k] + OVER < other.1[k] && own.1[k] - OVER > other.0[k];
    (-REACH..=REACH).contains(&gap) && (0..3).all(|k| k == axis || over(k))
}

impl Soma {
    /// Whether a mover may take the body with it at all.
    fn may_go(&self, i: usize) -> bool {
        self.solid[i]
            && self.physics_enabled[i]
            && !self.kinematic[i]
            && !self.held[i]
            && self.rows.position[i].iter().all(|v| v.is_finite())
    }

    /// Its up, if it stands on things: not in the air, nor weightless. (One
    /// woken because what it rests on was parked has not moved yet.)
    fn standing_up(&self, i: usize, gravity: f64) -> Option<[f64; 3]> {
        let falling = self.rows.awake[i] && !self.grounded[i] && self.rows.velocity[i] != [0.0; 3];
        if !self.rows.falls[i] || falling {
            return None;
        }
        let own = self.rows.gravity[i];
        let own = if own[0].is_nan() {
            [0.0, gravity, 0.0]
        } else {
            own
        };
        let (up, pull) = up_of(own);
        (pull >= ZERO_G_PULL).then_some(up)
    }

    /// Each of `rows`, of the parked, has its own gravity read. (For this
    /// alone: it is asked anew when it is back.)
    fn ask_parked_gravity(
        &mut self,
        grid: &SpatialGrid,
        field: Option<&GravityVolumes>,
        rows: &[usize],
    ) {
        self.gravity_ready(grid, field, rows);
        for &row in rows {
            self.gravity_known[row] = false;
        }
    }

    /// What the mover on its way `m` is to row `i`.
    fn meets(
        &self,
        grid: &SpatialGrid,
        m: &Motion,
        i: usize,
        gravity: f64,
        points: &mut Vec<[f64; 3]>,
    ) -> Meets {
        let (x, r) = (self.rows.position[i], rigid::qmat(self.rows.orientation[i]));
        let stands = self.standing_up(i, gravity);
        let up = stands.unwrap_or([0.0, 1.0, 0.0]);
        points.clear();
        world::points(self.rows.kind[i], self.rows.half[i], &r, up, points);
        for p in points.iter_mut() {
            let w = rigid::mat_vec(&r, *p);
            *p = [x[0] + w[0], x[1] + w[1], x[2] + w[2]];
        }
        let along = |p: [f64; 3], by: f64| std::array::from_fn(|k| p[k] + up[k] * by);
        // (As it was before the mover went: with it, where both are now.)
        let on = |p: &[f64; 3]| {
            UNDER
                .iter()
                .any(|u| grid.solid_at(m.row, m.after(along(*p, -u))))
                && !grid.solid_at(m.row, m.after(along(*p, SUNK)))
        };
        if stands.is_some() && points.iter().any(on) {
            return Meets::On;
        }
        // A little inside the body, so that what only touches is not met.
        let inner = |p: &[f64; 3]| -> [f64; 3] {
            let d: [f64; 3] = std::array::from_fn(|k| x[k] - p[k]);
            let l = norm_rows(d).max(1e-9);
            std::array::from_fn(|k| p[k] + d[k] / l * (2.0 * OVER).min(l))
        };
        // From where the point was, seen from the mover, to where it is.
        let (h, y) = (self.rows.half[i], m.after(x));
        let way = norm_rows([y[0] - x[0], y[1] - x[1], y[2] - x[2]]);
        let least = h[0].min(h[1]).min(h[2]).max(1.0);
        if points.iter().any(|p| grid.solid_at(m.row, inner(p))) {
            // (Too far in for the step to part them.)
            return if way > least && !m.is_put {
                Meets::Past
            } else {
                Meets::Into
            };
        }
        if m.is_put {
            return Meets::Nothing;
        }
        let parts = (way / least).ceil();
        let parts = parts.min(MOST_PARTS) as usize;
        let past = |p: &[f64; 3]| {
            let p = inner(p);
            !grid.solid_at(m.row, m.after(p))
                && (1..parts)
                    .any(|k| grid.solid_at(m.row, m.after_part(p, k as f64 / parts as f64)))
        };
        if points.iter().any(past) {
            return Meets::Past;
        }
        Meets::Nothing
    }

    /// Those of the bodies near the box `on` that stand on it, and are not
    /// taken yet, to the end of the list, as `like` that one goes. (`&mut`:
    /// the grid of the boxes.)
    #[allow(clippy::too_many_arguments)]
    fn what_stands_on(
        &mut self,
        (grid, field): (&SpatialGrid, Option<&GravityVolumes>),
        parked: bool,
        on: Box3,
        like: Goes,
        gravity: f64,
        may: &mut impl FnMut(Body) -> bool,
        sc: &mut Scratch,
    ) {
        sc.near.clear();
        self.rows_near(
            on.0.map(|v| v - REACH),
            on.1.map(|v| v + REACH),
            &mut sc.near,
        );
        if parked {
            self.ask_parked_gravity(grid, field, &sc.near);
        } else {
            self.gravity_ready(grid, field, &sc.near);
        }
        for &row in &sc.near {
            let body = Body { parked, row };
            let goes = self.may_go(row)
                && (parked || sc.frozen || !self.inactive[row])
                && self
                    .standing_up(row, gravity)
                    .is_some_and(|up| stands_on(self.filed_box(row), on, up));
            if goes && !sc.taken.contains(&body) && may(body) {
                sc.taken.insert(body);
                sc.goes.push(Goes { body, ..like });
                // (Of one at rest since Play began it was not known.)
                self.support[row] = match like.body.parked == parked {
                    true => like.body.row as i64,
                    false => -1,
                };
            }
        }
    }

    /// Whether something keeps the sleeping row `i` from going the way of
    /// `motions[with]` as it lies: what is in its way, or what it stands on
    /// that stays behind.
    fn kept_back(&mut self, grid: &SpatialGrid, with: usize, i: usize, sc: &mut Scratch) -> bool {
        let m = &sc.motions[with];
        let (x, q) = (self.rows.position[i], self.rows.orientation[i]);
        // (What goes the same way is no more in it than the mover is.)
        let along = |row: u32| {
            let other = sc.motions.binary_search_by_key(&row, |o| o.row);
            other.is_ok_and(|k| {
                let (a, b) = (sc.motions[k].after(x), m.after(x));
                (0..3).all(|k| (a[k] - b[k]).abs() < 1e-6) && sc.motions[k].spin == m.spin
            })
        };
        let up = self.standing_up(i, self.gravity).unwrap_or([0.0, 1.0, 0.0]);
        let own = self.world_box(i);
        let (to, turned) = m.carried(x, q);
        let after = self.box_at(i, to, turned);
        let lo: [f64; 3] = std::array::from_fn(|k| own.0[k].min(after.0[k]));
        let hi: [f64; 3] = std::array::from_fn(|k| own.1[k].max(after.1[k]));
        let r = rigid::qmat(q);
        let points = &mut sc.points;
        points.clear();
        world::points(self.rows.kind[i], self.rows.half[i], &r, up, points);
        for p in points.iter_mut() {
            let w = rigid::mat_vec(&r, *p);
            *p = [x[0] + w[0], x[1] + w[1], x[2] + w[2]];
        }
        let h = self.rows.half[i];
        let way = norm_rows([to[0] - x[0], to[1] - x[1], to[2] - x[2]]);
        let parts = (way / h[0].min(h[1]).min(h[2]).max(1.0)).ceil();
        let most = if m.is_put { MOST_PARTS_PUT } else { MOST_PARTS };
        let parts = parts.clamp(1.0, most) as usize;
        // Whether it is in a box somewhere on its way, further than a body at
        // rest may be in another.
        let crosses = |b_lo: [f64; 3], b_hi: [f64; 3]| {
            let at = |from: f64, to: f64, k: usize| from + (to - from) * k as f64 / parts as f64;
            (0..parts).any(|k| {
                (0..3).all(|i| {
                    let (l, h) = (
                        |k| at(own.0[i], after.0[i], k),
                        |k| at(own.1[i], after.1[i], k),
                    );
                    b_lo[i] < h(k).max(h(k + 1)) - rigid::SLOP
                        && b_hi[i] > l(k).min(l(k + 1)) + rigid::SLOP
                })
            })
        };
        let in_solid = |solid: &dyn Fn([f64; 3]) -> bool| {
            points.iter().any(|p| {
                let under = |by: &f64| solid(std::array::from_fn(|k| p[k] - up[k] * by));
                let over = std::array::from_fn(|k| p[k] + up[k] * SUNK);
                let l = norm_rows([x[0] - p[0], x[1] - p[1], x[2] - p[2]]).max(1e-9);
                let inner = std::array::from_fn(|k| p[k] + (x[k] - p[k]) / l * rigid::SLOP);
                UNDER.iter().any(under) && !solid(over)
                    || (1..=parts).any(|k| solid(m.after_part(inner, k as f64 / parts as f64)))
            })
        };
        if let Some(terrain) = grid.terrain() {
            if in_solid(&|p| {
                let sides = terrain.has_sides();
                terrain.height_in_batch(p[0], p[2]) > p[1]
                    || sides && terrain.side_at(p[0], p[1], p[2], 0.0, 0.0).is_some()
            }) {
                return true;
            }
        }
        let mut held = false;
        let (from, till) = (lo.map(|v| v - SUNK), hi.map(|v| v + SUNK));
        grid.visit_box_pairs(&[from], &[till], PASS_PROPS, |_, row| {
            let b = grid.row_bounds(row);
            if held || !(0..3).all(|k| b[k] <= till[k] && b[k + 3] >= from[k]) || along(row) {
                return;
            }
            let plain = grid.row_kind(row) & row_kind::SHAPED == 0;
            held = plain && crosses([b[0], b[1], b[2]], [b[3], b[4], b[5]])
                || in_solid(&|p| grid.solid_at(row, p));
        });
        if held {
            return true;
        }
        // Another body, in its way or under it.
        sc.near.clear();
        self.rows_near(from, till, &mut sc.near);
        sc.near.iter().any(|&o| {
            let body = Body {
                parked: false,
                row: o,
            };
            if o == i || !self.solid[o] || self.inactive[o] || !self.physics_enabled[o] {
                return false;
            }
            if sc.taken.contains(&body) {
                return false;
            }
            let b = self.filed_box(o);
            crosses(b.0, b.1) || stands_on(own, b, up)
        })
    }

    /// The movers `moved` (by their rows, ascending) have moved since the
    /// last step: what rests on them is made ready to go with them in the
    /// step that is next ([`Soma::fixed_step`]), what they came into is
    /// woken. Those for which `may` does not hold are not there. The parked
    /// ones and those of distant cells are put where their mover has
    /// taken them: the live ones' poses into `writes`, the parked ones' into
    /// `parked_writes` (their rows being places in the stash).
    ///
    /// To be called before every step, with no mover too. With `steps` false
    /// no step comes (a cutscene plays, the bodies stand still while movers
    /// go on): all are put where their movers are, and `may` alone says which
    /// are there (what the bodies know of it is from before the cutscene).
    #[allow(clippy::too_many_arguments)]
    pub fn board(
        &mut self,
        grid: &SpatialGrid,
        field: Option<&GravityVolumes>,
        moved: &[Moved],
        steps: bool,
        mut may: impl FnMut(Body) -> bool,
        writes: &mut Vec<SyncWrite>,
        parked_writes: &mut Vec<SyncWrite>,
    ) {
        self.fixed_scratch.step.carry.clear();
        self.went_with.clear();
        if moved.is_empty() {
            return;
        }
        fio_prof::scope!("soma movers");
        let mut sc = std::mem::take(&mut self.aboard_scratch);
        let mut stash = self.stash.take();
        sc.frozen = !steps;
        sc.taken.clear();
        sc.goes.clear();
        sc.motions.clear();
        sc.motions.extend(moved.iter().filter_map(|mover| {
            let row = mover.row;
            let to = grid.mover_at(row).or_else(|| grid.mover_home(row))?;
            let met = grid.row_passes(row) & PASS_PROPS == 0;
            let mut m = Motion::between(row, &mover.from, &to).filter(|_| met)?;
            let b = grid.row_bounds(row);
            m.is_put = (0..8).any(|corner| {
                let p: [f64; 3] = std::array::from_fn(|k| b[k + 3 * (corner >> k & 1)]);
                let was = m.before(p);
                norm_rows(std::array::from_fn(|k| p[k] - was[k])) > PUT
            });
            Some(m)
        }));
        debug_assert!(sc.motions.is_sorted_by_key(|m| m.row));
        let mut carry = std::mem::take(&mut self.fixed_scratch.step.carry);
        // Which of them have a simulated body near them, and where in
        // `carry` those are.
        let mut near: Vec<Option<usize>> = vec![None; sc.motions.len()];
        for (with, near) in near.iter_mut().enumerate() {
            let live = self.find_aboard(grid, field, with, &mut stash, &mut may, &mut sc);
            if live && steps && !sc.motions[with].is_put {
                *near = Some(carry.motions.len());
                carry.motions.push(sc.motions[with]);
            }
        }
        self.send_off(grid, &near, steps, &mut stash, &mut carry, &mut sc);
        if let Some(s) = &mut stash {
            if !sc.parked.is_empty() {
                s.sync(&sc.parked, |_| (true, true), parked_writes);
            }
        }
        self.stash = stash;
        if !sc.placed.is_empty() {
            let placed = std::mem::take(&mut sc.placed);
            self.sync(&placed, |_| (true, true), writes);
            for &i in &placed {
                self.placed(i);
            }
            self.publish(&placed);
            self.boxes_moved(&placed);
            sc.placed = placed;
        }
        self.aboard_scratch = sc;
        self.fixed_scratch.step.carry = carry;
    }

    /// What goes with the mover `motions[with]`, to the end of `goes`; what
    /// it came into is woken. Whether a simulated body is near it.
    fn find_aboard(
        &mut self,
        grid: &SpatialGrid,
        field: Option<&GravityVolumes>,
        with: usize,
        stash: &mut Option<Box<Soma>>,
        may: &mut impl FnMut(Body) -> bool,
        sc: &mut Scratch,
    ) -> bool {
        let gravity = self.gravity;
        let m = sc.motions[with];
        // A box round all of its way (a turn's own bulge is a fraction of
        // the way).
        let b = grid.row_bounds(m.row);
        let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        for corner in 0..8 {
            let p = std::array::from_fn(|k| b[k + 3 * (corner >> k & 1)]);
            for q in [p, m.before(p)] {
                lo = std::array::from_fn(|k| lo[k].min(q[k]));
                hi = std::array::from_fn(|k| hi[k].max(q[k]));
            }
        }
        let round = REACH + if m.spin == [0.0; 3] { 0.0 } else { 8.0 };
        let (lo, hi) = (lo.map(|v| v - round), hi.map(|v| v + round));

        let first = sc.goes.len();
        sc.near.clear();
        self.rows_near(lo, hi, &mut sc.near);
        let frozen = sc.frozen;
        sc.near
            .retain(|&i| self.may_go(i) && (frozen || !self.inactive[i]) && may(Body::live(i)));
        if !sc.near.is_empty() {
            self.gravity_ready(grid, field, &sc.near);
        }
        let mut any = false;
        let take = |sc: &mut Scratch, body: Body| {
            sc.taken.insert(body);
            let lowest = sc.goes.len();
            sc.goes.push(Goes { body, with, lowest });
        };
        for k in 0..sc.near.len() {
            let row = sc.near[k];
            let body = Body { parked: false, row };
            let live = self.tier[row] < TIER_DISTANT;
            any |= live;
            if sc.taken.contains(&body) {
                continue;
            }
            match self.meets(grid, &m, row, gravity, &mut sc.points) {
                Meets::Nothing => {}
                Meets::Into if live => self.stir(row),
                Meets::Into => {}
                Meets::Past => {
                    if live {
                        self.stir(row);
                    }
                    take(sc, body);
                }
                Meets::On => take(sc, body),
            }
        }
        if let Some(stash) = stash {
            sc.near.clear();
            stash.rows_near(lo, hi, &mut sc.near);
            stash.gravity = gravity;
            stash.ask_parked_gravity(grid, field, &sc.near);
            for k in 0..sc.near.len() {
                let row = sc.near[k];
                let body = Body { parked: true, row };
                if stash.may_go(row)
                    && !sc.taken.contains(&body)
                    && stash.meets(grid, &m, row, gravity, &mut sc.points) == Meets::On
                    && may(body)
                {
                    take(sc, body);
                }
            }
        }
        // And what rests on those, and on those, ...
        let mut at = first;
        while at < sc.goes.len() {
            let like = sc.goes[at];
            at += 1;
            let on = match (&stash, like.body.parked) {
                (Some(s), true) => s.world_box(like.body.row),
                _ => self.world_box(like.body.row),
            };
            self.what_stands_on((grid, field), false, on, like, gravity, may, sc);
            if let Some(s) = stash {
                s.what_stands_on((grid, field), true, on, like, gravity, may, sc);
            }
        }
        any
    }

    /// Each of `goes` on its way: awake, asleep, or put there at once.
    fn send_off(
        &mut self,
        grid: &SpatialGrid,
        near: &[Option<usize>],
        steps: bool,
        stash: &mut Option<Box<Soma>>,
        carry: &mut Carry,
        sc: &mut Scratch,
    ) {
        sc.placed.clear();
        sc.parked.clear();
        sc.stirs.clear();
        sc.stirs.resize(sc.goes.len(), false);
        let paused = !steps || !(self.time_scale > 0.0);
        let live = |s: &Soma, g: &Goes| !g.body.parked && s.tier[g.body.row] < TIER_DISTANT;
        for k in 0..sc.goes.len() {
            let g = sc.goes[k];
            if live(self, &g) && !sc.stirs[g.lowest] {
                let (i, put) = (g.body.row, paused || sc.motions[g.with].is_put);
                sc.stirs[g.lowest] =
                    !put && self.rows.awake[i] || self.kept_back(grid, g.with, i, sc);
            }
        }
        for k in 0..sc.goes.len() {
            let g = sc.goes[k];
            let (m, i, stirs) = (sc.motions[g.with], g.body.row, sc.stirs[g.lowest]);
            if g.body.parked {
                if let Some(s) = stash.as_mut() {
                    s.take_along(&m, i);
                    sc.parked.push(i);
                }
                continue;
            }
            let goes = if !live(self, &g) {
                sc.placed.push(i);
                true
            } else if stirs {
                if !self.rows.awake[i] {
                    self.stir(i);
                }
                // (Else its mover has gone without it: it falls.)
                let rides = near[g.with];
                self.grounded[i] = rides.is_some();
                if let Some(motion) = rides {
                    carry.add(i, motion);
                }
                rides.is_some()
            } else if paused || self.rows.awake[i] {
                sc.placed.push(i);
                true
            } else {
                carry.add_sleeper(&self.rows, i, &m);
                true
            };
            if sc.placed.last() == Some(&i) {
                self.take_along(&m, i);
            }
            if goes {
                self.went_with.push((i as u32, m.row));
            }
        }
        self.went_with.sort_unstable();
        carry.rides.sort_unstable_by_key(|r| r.body);
        carry.sleepers.sort_unstable_by_key(|r| r.body);
    }

    /// The sleepers of this step are where their movers have taken them, and
    /// drawn on their way there. Whether there are any.
    pub(crate) fn carry_sleepers(
        &mut self,
        intact: &mut impl FnMut(usize) -> (bool, bool),
        writes: &mut Vec<SyncWrite>,
    ) -> bool {
        let carry = std::mem::take(&mut self.fixed_scratch.step.carry);
        let rows: Vec<usize> = carry.sleepers.iter().map(|s| s.body as usize).collect();
        if !rows.is_empty() {
            self.note_moving(&rows);
            for s in &carry.sleepers {
                let i = s.body as usize;
                (self.rows.position[i], self.rows.orientation[i]) = s.to;
            }
            self.sync(&rows, intact, writes);
            self.publish(&rows);
            self.boxes_moved(&rows);
            self.stepped.extend_from_slice(&rows);
        }
        self.fixed_scratch.step.carry = carry;
        !rows.is_empty()
    }

    /// Awake, and not on its way to rest.
    fn stir(&mut self, i: usize) {
        self.rows.awake[i] = true;
        self.rows.still[i] = 0.0;
        self.quiet[i] = false;
    }

    /// Put where the mover has taken it.
    fn take_along(&mut self, m: &Motion, i: usize) {
        let (x, q) = m.carried(self.rows.position[i], self.rows.orientation[i]);
        self.rows.position[i] = x;
        self.rows.orientation[i] = q;
    }

    /// Of the bodies `moving`, those that are brushes and go: what sleeps on
    /// one is woken, and what sleeps on that. (What it rests on is known of
    /// a body that came to rest in Play; of one that was at rest when Play
    /// began, or came back from the stash, it is not.) Whether any was.
    pub(crate) fn wake_on_brushes(
        &mut self,
        grid: &SpatialGrid,
        field: Option<&GravityVolumes>,
        moving: &[usize],
    ) -> bool {
        let goes = |s: &Soma, i: usize| {
            s.brush[i]
                && s.solid[i]
                && !(norm_rows(s.rows.velocity[i]) < REST_SPEED
                    && norm_rows(s.rows.spin[i]) < REST_SPIN)
        };
        if !moving.iter().any(|&i| goes(self, i)) {
            return false;
        }
        let mut sc = std::mem::take(&mut self.aboard_scratch);
        sc.frozen = false;
        sc.goes.clear();
        sc.taken.clear();
        for &row in moving.iter().filter(|&&i| goes(self, i)) {
            let body = Body { parked: false, row };
            sc.taken.insert(body);
            let lowest = sc.goes.len();
            sc.goes.push(Goes {
                body,
                with: 0,
                lowest,
            });
        }
        let brushes = sc.goes.len();
        let gravity = self.gravity;
        let mut at = 0;
        while at < sc.goes.len() {
            let like = sc.goes[at];
            let on = self.world_box(like.body.row);
            at += 1;
            let from = sc.goes.len();
            self.what_stands_on(
                (grid, field),
                false,
                on,
                like,
                gravity,
                &mut |_| true,
                &mut sc,
            );
            // (Those awake look after themselves.)
            let mut k = from;
            while k < sc.goes.len() {
                if self.rows.awake[sc.goes[k].body.row] {
                    sc.goes.remove(k);
                } else {
                    k += 1;
                }
            }
        }
        for k in brushes..sc.goes.len() {
            let row = sc.goes[k].body.row;
            self.stir(row);
            self.support[row] = -1;
        }
        let any = sc.goes.len() > brushes;
        self.aboard_scratch = sc;
        any
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::soma::tests::desc;

    /// What the look for brushes among the bodies awake costs a step, one of
    /// them in ten a brush that stands still. Middle of 41, nanoseconds.
    /// `cargo test --release -p fio-physics --lib -- --ignored --nocapture
    /// brushes_among`.
    #[test]
    #[ignore]
    fn brushes_among_the_awake_timed() {
        let grid = SpatialGrid::new();
        println!("awake | wake_on_brushes");
        for n in [10usize, 100, 1000, 5000] {
            let mut s = Soma::new();
            for k in 0..n {
                s.register(&desc([k as f64 * 32.0, 8.0, 0.0], [8.0; 3]));
                s.brush[k] = k % 10 == 0;
                s.rows.awake[k] = true;
            }
            let all: Vec<usize> = (0..n).collect();
            let mut took: Vec<f64> = (0..41)
                .map(|_| {
                    let t = std::time::Instant::now();
                    for _ in 0..100 {
                        let woke = s.wake_on_brushes(&grid, None, std::hint::black_box(&all));
                        assert!(!std::hint::black_box(woke));
                    }
                    t.elapsed().as_secs_f64() * 1e9 / 100.0
                })
                .collect();
            took.sort_by(f64::total_cmp);
            println!("{n:>5} | {:>8.0}", took[20]);
        }
    }
}
