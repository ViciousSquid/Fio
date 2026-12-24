//! A step of the bodies: forces, move, contacts, impulses, separation, rest.
//!
//! Python reference: `engine/physics/rigid.py` -- `step`,
//! `_step_own_gravity`, `_need_near` and `_substep`. Everything under them
//! is ported elsewhere in [`super`] and called from here in Python's order:
//! the points ([`rest::points_of`]), the sweep ([`sweep`]), the world's
//! contacts ([`world`]), round shapes' tangents ([`tangent`]), ledges
//! ([`ledges`]), world edges ([`edges`]), body pairs ([`pairs`]), the
//! solver and separation ([`solve`]), rolling resistance ([`roll`]) and
//! rest ([`rest`]).
//!
//! Doom 3 (dhewm3) counterpart: `idPhysics_RigidBody::Evaluate` -- gravity
//! and damping on the momenta, `Integrate` (here: position by velocity,
//! orientation by [`super::turn`]), `CheckForCollisions` (here: [`sweep`]
//! taking a body back to where a point met a wall), the contact solve and
//! `TestIfAtRest`. Soma steps every awake body together and solves their
//! contacts together; Python is followed where they differ.
//!
//! Numerics: every value is Python's, operation for operation. `np.exp` of
//! the damping is NumPy's own SVML kernel ([`super::svml::exp`]), not
//! libm's (they differ in the last bit for a few percent of arguments);
//! `math.exp` (the zero-g drift) is libm's. The reductions are NumPy's as
//! [`super::bodies`] describes.
//!
//! No allocation of its own after the first step: every buffer lives in
//! [`StepScratch`]. (The grid's `box_pairs`, under the world queries, still
//! returns fresh vectors.)

use super::bodies::{add, dot_c, norm_rows, sub, to_world, Bodies, Contacts};
use super::carry::{Carry, Part};
use super::edges::{world_edges, WorldEdges};
use super::ledges::{world_ledges, WorldLedges};
use super::pairs::{balls_met, body_pairs, pair_contacts_meshed, PairScratch, Substep};
use super::rest::{points_of, rest, RestScratch};
use super::roll::{roll_resist, roll_resist_up, ups, RollScratch, ROLLING_RESISTANCE, ZERO_G_PULL};
use super::solve::{closing, separate, solve, Along, SolveScratch};
use super::sweep::{sweep, Sweep};
use super::tangent::{tangent, Tangent};
use super::world::{world_contacts, world_contacts_with, Query, WorldContacts, SEAM};
use super::{qmat, turn, Mat3, Quat, SLOP};
use crate::grid::{kind as row_kind, SpatialGrid};
use fio_geometry::kinds::PASS_PROPS;
use fio_math::det;

/// `WAKE_SPEED`: a sleeping body is woken by a contact closing faster than
/// this, past what one step of gravity closes.
pub const WAKE_SPEED: f64 = 20.0;
/// `MAX_SUBSTEPS`.
pub const MAX_SUBSTEPS: usize = 4;
/// `ZERO_G_DAMPING`.
pub const ZERO_G_DAMPING: f64 = 0.1;

/// Awake bodies from which a step keeps [`HELPERS`] at hand
/// ([`fio_par::team`]), its stages sharing their work with them (Rust only;
/// the results are the same bits on any number of cores). Below it Soma is
/// on the World's thread alone: one core has a step of 500 bodies done in
/// half a tick, and the others are left to the renderer and the editor.
pub const SHARED_FROM: usize = 500;
/// Helper cores a big step takes. A second and third gain little
/// (THREADING.md).
pub const HELPERS: usize = 1;

/// `_substep`'s `wake`: one speed, or one a body.
#[derive(Debug, Clone, Copy)]
enum Wake<'a> {
    One(f64),
    Each(&'a [f64]),
}

/// `_substep`'s `h`: one for all of its rows, or one each (along the rows).
#[derive(Debug, Clone, Copy)]
enum Length<'a> {
    One(f64),
    Each(&'a [f64]),
}

/// When in the step a substep is: the step's length, and the share of it
/// before (for the bodies that take more than one).
#[derive(Debug, Clone, Copy)]
struct At {
    dt: f64,
    done: f64,
}

/// Reusable buffers of one substep.
#[derive(Debug, Default)]
pub struct SubstepScratch {
    before_x: Vec<[f64; 3]>,
    before_rot: Vec<Mat3>,
    rotation: Vec<Mat3>,
    some: Vec<usize>,
    turn_q: Vec<Quat>,
    turn_w: Vec<[f64; 3]>,
    by_body: Vec<f64>,
    values: Vec<f64>,
    solid_rows: Vec<usize>,
    owner: Vec<u32>,
    owner_us: Vec<usize>,
    local: Vec<[f64; 3]>,
    world: Vec<[f64; 3]>,
    before: Vec<[f64; 3]>,
    centres: Vec<[f64; 3]>,
    centres_before: Vec<[f64; 3]>,
    sweep: Sweep,
    when: Vec<f64>,
    wc: WorldContacts,
    hit: Vec<usize>,
    h_owner: Vec<usize>,
    h_local: Vec<[f64; 3]>,
    h_point: Vec<[f64; 3]>,
    h_normal: Vec<[f64; 3]>,
    h_depth: Vec<f64>,
    tangent: Tangent,
    ledges: WorldLedges,
    edges: WorldEdges,
    lo: Vec<[f64; 3]>,
    hi: Vec<[f64; 3]>,
    moving: Vec<bool>,
    candidates: Vec<bool>,
    a: Vec<u32>,
    b: Vec<u32>,
    marked: Vec<bool>,
    everyone: Vec<usize>,
    pairs: PairScratch,
    speed: Vec<f64>,
    woken: Vec<usize>,
    probe: Vec<[f64; 3]>,
    w_world: Vec<[f64; 3]>,
    along: Vec<[f64; 2]>,
    solve: SolveScratch,
    /// Per point: how much of a mover's way was ahead of it.
    left: Vec<f64>,
}

/// Reusable buffers of [`step`].
#[derive(Debug, Default)]
pub struct StepScratch {
    /// Keep the knocks of the substeps before the last, whose contacts
    /// [`step`] does not hand on (Rust only: Python never knows of them).
    pub hear: bool,
    /// They, while [`hear`](Self::hear): the contacts that closed, in order.
    pub knocks: Contacts,
    /// The movers that move in this step, and who rides them (Rust only).
    pub carry: Carry,
    rows: Vec<usize>,
    fast_rows: Vec<usize>,
    each: Vec<f64>,
    speed: Vec<f64>,
    own: Vec<f64>,
    go: Vec<f64>,
    need: Vec<f64>,
    up: Vec<[f64; 3]>,
    pull: Vec<f64>,
    wake: Vec<f64>,
    slowing: Vec<f64>,
    // _need_near
    fast: Vec<usize>,
    lo: Vec<[f64; 3]>,
    hi: Vec<[f64; 3]>,
    mine: Vec<bool>,
    solid_mine: Vec<bool>,
    thinnest: Vec<f64>,
    reach: Vec<f64>,
    loose: Vec<usize>,
    loose_lo: Vec<[f64; 3]>,
    loose_hi: Vec<[f64; 3]>,
    a: Vec<u32>,
    b: Vec<u32>,
    pairs: PairScratch,
    sub: SubstepScratch,
    roll: RollScratch,
    rest: RestScratch,
}

/// `np.exp` of a float64 array, one element (NumPy's SVML kernel).
#[inline]
fn np_exp(x: f64) -> f64 {
    super::svml::exp(x)
}

/// `step(bodies, grid, dt, gravity, sleep, gravity_vec)`: advance the
/// awake, moving, unfixed bodies of `b` by `dt` seconds under `gravity`
/// (along y; negative is down), or each under its own `gravity_vec` (one
/// acceleration a body, `_step_own_gravity`), and with `sleep` put to
/// sleep what has come to rest.
///
/// Reads `kind`, `half`, `inv_mass`, `inv_moments`, `friction`,
/// `restitution`, `falls`, `damping`, `spin_damping`, `moves`, `solid`,
/// `fixed`, `coarse`; changes `position`, `orientation`, `velocity`,
/// `spin`, `still` and `awake` in place (a knock wakes a sleeping body).
///
/// `out` becomes the contacts of the last substep (Python's return value),
/// and `true` is returned; when no body moves, `out` is emptied and `false`
/// is returned (Python's None).
#[allow(clippy::too_many_arguments)]
pub fn step(
    b: &mut Bodies,
    grid: &SpatialGrid,
    dt: f64,
    gravity: f64,
    sleep: bool,
    gravity_vec: Option<&[[f64; 3]]>,
    out: &mut Contacts,
    s: &mut StepScratch,
) -> bool {
    out.clear();
    s.knocks.clear();
    let n = b.len();
    s.rows.clear();
    s.rows
        .extend((0..n).filter(|&r| b.moves[r] && b.awake[r] && !b.fixed[r]));
    if s.rows.is_empty() {
        return false;
    }
    if s.rows.len() >= SHARED_FROM {
        fio_par::team(HELPERS, || {
            step_rows(b, grid, dt, gravity, sleep, gravity_vec, out, s)
        });
    } else {
        step_rows(b, grid, dt, gravity, sleep, gravity_vec, out, s);
    }
    true
}

/// [`step`] of the awake bodies `s.rows` (some).
#[allow(clippy::too_many_arguments)]
fn step_rows(
    b: &mut Bodies,
    grid: &SpatialGrid,
    dt: f64,
    gravity: f64,
    sleep: bool,
    gravity_vec: Option<&[[f64; 3]]>,
    out: &mut Contacts,
    s: &mut StepScratch,
) {
    let own = gravity_vec.is_some();
    if let Some(g) = gravity_vec {
        // _step_own_gravity
        ups(g, &mut s.up, &mut s.pull);
        for &r in &s.rows {
            if b.falls[r] {
                let v = &mut b.velocity[r];
                for k in 0..3 {
                    v[k] += g[r][k] * dt;
                }
            }
        }
    } else {
        let fall = gravity * dt;
        for &r in &s.rows {
            if b.falls[r] {
                b.velocity[r][1] += fall;
            }
        }
    }
    for &r in &s.rows {
        let keep = np_exp(-b.damping[r] * dt);
        let v = &mut b.velocity[r];
        for k in 0..3 {
            v[k] *= keep;
        }
    }
    for &r in &s.rows {
        let keep = np_exp(-b.spin_damping[r] * dt);
        let w = &mut b.spin[r];
        for k in 0..3 {
            w[k] *= keep;
        }
    }
    if own {
        // Zero-g: a little damped, drifting to a stop.
        let drift = det::exp(-ZERO_G_DAMPING * dt);
        for &r in &s.rows {
            if b.falls[r] && s.pull[r] < ZERO_G_PULL {
                for k in 0..3 {
                    b.velocity[r][k] *= drift;
                    b.spin[r][k] *= drift;
                }
            }
        }
    }

    s.carry.board(b, dt);

    // Substeps: nothing moves more than its smallest half-size at once.
    s.speed.clear();
    s.own.clear();
    s.go.clear();
    s.need.clear();
    for &r in &s.rows {
        let h = b.half[r];
        let speed = norm_rows(b.velocity[r]) + norm_rows(b.spin[r]) * h[0].max(h[1]).max(h[2]);
        let reach = h[0].min(h[1]).min(h[2]).max(1.0);
        let go = speed * dt;
        s.speed.push(speed);
        s.own.push(reach);
        s.go.push(go);
        s.need.push(go / reach);
    }
    if np_max(&s.need) > 1.0 {
        need_near(b, grid, s);
    }
    let top = np_max(&s.need).ceil();
    // int(min(MAX_SUBSTEPS, max(1, ceil))): Python's max/min keep the
    // first argument unless the second is strictly past it (NaN: 1).
    let most = if top > 1.0 { top } else { 1.0 };
    let substeps = if most < MAX_SUBSTEPS as f64 {
        most as usize
    } else {
        MAX_SUBSTEPS
    };
    let h = dt / substeps as f64;
    // What wakes a sleeping body is a knock, not the weight of one resting
    // on it: one step of gravity closes that fast.
    if own {
        s.wake.clear();
        s.wake.extend(s.pull.iter().map(|p| WAKE_SPEED + p * dt));
    }
    let wake_one = WAKE_SPEED + gravity.abs() * dt;
    let up = if own { Some(&s.up[..]) } else { None };
    let wake = if own {
        Wake::Each(&s.wake)
    } else {
        Wake::One(wake_one)
    };
    if substeps > 1 {
        // Only the bodies that need them take the substeps; the rest move
        // once, a whole step, in the last substep, with the fast ones' last.
        let all_fast = s.need.iter().all(|&v| v > 1.0);
        if all_fast {
            for k in 0..substeps {
                let (at, carry) = (
                    At {
                        dt,
                        done: k as f64 / substeps as f64,
                    },
                    &mut s.carry,
                );
                substep(
                    b,
                    grid,
                    &s.rows,
                    Length::One(h),
                    wake,
                    up,
                    at,
                    carry,
                    out,
                    &mut s.sub,
                );
                if s.hear && k + 1 < substeps {
                    s.knocks.extend_closing(out);
                }
            }
        } else {
            s.fast_rows.clear();
            s.each.clear();
            for (k, &r) in s.rows.iter().enumerate() {
                let fast = s.need[k] > 1.0;
                if fast {
                    s.fast_rows.push(r);
                }
                s.each.push(if fast { h } else { dt });
            }
            for k in 0..substeps - 1 {
                substep(
                    b,
                    grid,
                    &s.fast_rows,
                    Length::One(h),
                    wake,
                    up,
                    At {
                        dt,
                        done: k as f64 / substeps as f64,
                    },
                    &mut s.carry,
                    out,
                    &mut s.sub,
                );
                if s.hear {
                    s.knocks.extend_closing(out);
                }
            }
            substep(
                b,
                grid,
                &s.rows,
                Length::Each(&s.each),
                wake,
                up,
                At {
                    dt,
                    done: (substeps - 1) as f64 / substeps as f64,
                },
                &mut s.carry,
                out,
                &mut s.sub,
            );
        }
    } else {
        let at = At { dt, done: 0.0 };
        substep(
            b,
            grid,
            &s.rows,
            Length::One(h),
            wake,
            up,
            at,
            &mut s.carry,
            out,
            &mut s.sub,
        );
    }
    s.carry.alight(b);
    s.carry.land(b, out, dt, up);
    fio_prof::scope!("soma rest");
    if own {
        s.slowing.clear();
        let per = ROLLING_RESISTANCE * dt;
        s.slowing.extend(s.pull.iter().map(|p| p * per));
        roll_resist_up(b, out, &s.slowing, &s.up, &mut s.roll);
        if sleep {
            rest(
                b,
                &s.rows,
                Some(out),
                dt,
                Some(grid),
                Some((&s.up, &s.pull)),
                &mut s.rest,
            );
        }
    } else {
        roll_resist(b, out, gravity.abs() * ROLLING_RESISTANCE * dt, &mut s.roll);
        if sleep {
            rest(b, &s.rows, Some(out), dt, Some(grid), None, &mut s.rest);
        }
    }
}

/// `ndarray.max()`: NaN if any is NaN.
fn np_max(v: &[f64]) -> f64 {
    let mut m = f64::NEG_INFINITY;
    for &x in v {
        if x.is_nan() {
            return f64::NAN;
        }
        if x > m {
            m = x;
        }
    }
    m
}

/// `_need_near(bodies, grid, rows, need, go, own)` on `s.need` (along
/// `s.rows`): the substeps each fast row wants, from what it can meet on
/// the way. Near a body, going through the thinner of the two; near none,
/// its own size, except a blast's debris (`coarse`), which goes as far as
/// it likes unless a shaped brush (or a curve) is near.
fn need_near(b: &Bodies, grid: &SpatialGrid, s: &mut StepScratch) {
    let n = b.len();
    s.fast.clear();
    s.fast
        .extend((0..s.rows.len()).filter(|&k| s.need[k] > 1.0));
    s.lo.clear();
    s.hi.clear();
    for r in 0..n {
        let radius = norm_rows(b.half[r]);
        let x = b.position[r];
        s.lo.push([x[0] - radius, x[1] - radius, x[2] - radius]);
        s.hi.push([x[0] + radius, x[1] + radius, x[2] + radius]);
    }
    s.mine.clear();
    s.mine.resize(n, false);
    for &k in &s.fast {
        let (r, go) = (s.rows[k], s.go[k]);
        for i in 0..3 {
            s.lo[r][i] -= go;
            s.hi[r][i] += go;
        }
        s.mine[r] = true;
    }
    s.solid_mine.clear();
    s.solid_mine.extend((0..n).map(|r| s.mine[r] && b.solid[r]));
    s.thinnest.clear();
    s.thinnest.resize(n, f64::INFINITY);
    body_pairs(
        &s.lo,
        &s.hi,
        &s.solid_mine,
        &b.solid,
        &mut s.pairs,
        &mut s.a,
        &mut s.b,
    );
    let size = |r: usize| {
        let h = b.half[r];
        h[0].min(h[1]).min(h[2]).max(1.0)
    };
    for (&i, &j) in s.a.iter().zip(&s.b) {
        let (i, j) = (i as usize, j as usize);
        s.thinnest[i] = s.thinnest[i].min(size(j));
        s.thinnest[j] = s.thinnest[j].min(size(i));
    }
    s.reach.clear();
    for &k in &s.fast {
        let r = s.rows[k];
        let reach = s.own[k].max(s.thinnest[r]); // inf: no body near
        let alone = !reach.is_finite() && !b.coarse[r];
        s.reach.push(if alone { s.own[k] } else { reach });
    }
    s.loose.clear();
    s.loose
        .extend((0..s.fast.len()).filter(|&j| !s.reach[j].is_finite()));
    if !s.loose.is_empty() {
        s.loose_lo.clear();
        s.loose_hi.clear();
        for &j in &s.loose {
            let r = s.rows[s.fast[j]];
            s.loose_lo.push(s.lo[r]);
            s.loose_hi.push(s.hi[r]);
        }
        // Near a clipped brush, a mover or a mesh (which the sweep leaves
        // out) its own size holds.
        let (query, row) = grid.box_pairs(&s.loose_lo, &s.loose_hi, PASS_PROPS);
        for (&q, &rw) in query.iter().zip(row.iter()) {
            if grid.row_kind(rw) & row_kind::SHAPED == 0 {
                continue;
            }
            let q = q as usize;
            let bnd = grid.row_bounds(rw);
            let (l, h) = (s.loose_lo[q], s.loose_hi[q]);
            if (0..3).all(|i| l[i] <= bnd[3 + i]) && (0..3).all(|i| bnd[i] <= h[i]) {
                let j = s.loose[q];
                s.reach[j] = s.own[s.fast[j]];
            }
        }
    }
    for (j, &k) in s.fast.iter().enumerate() {
        s.need[k] = s.go[k] / s.reach[j];
    }
}

/// `_substep(bodies, grid, rows, h, wake, up)`: move `rows` on by `h`
/// seconds and meet what they meet: the world, its ledges and edges, and
/// every solid body near a moving one; wake a sleeping body knocked hard
/// enough; solve and separate. The contacts go to `out`.
#[allow(clippy::too_many_arguments)]
fn substep(
    b: &mut Bodies,
    grid: &SpatialGrid,
    rows: &[usize],
    h: Length,
    wake: Wake,
    up: Option<&[[f64; 3]]>,
    at: At,
    carry: &mut Carry,
    out: &mut Contacts,
    s: &mut SubstepScratch,
) {
    out.clear();
    carry.meet();
    let longest = match h {
        Length::One(h) => h,
        // (The last, with every body: as long as the fast ones' is.)
        Length::Each(_) => at.dt * (1.0 - at.done),
    };
    carry.advance(b, longest / at.dt);
    let n = b.len();
    // (Of what moves alone: what rests is where it was.)
    if s.before_x.len() < n {
        s.before_x.resize(n, [0.0; 3]);
    }
    for &r in rows {
        s.before_x[r] = b.position[r];
    }
    b.rotations_of(rows.iter().copied(), &mut s.before_rot);
    match h {
        Length::Each(each) => {
            // Each distinct length in turn, ascending (np.unique).
            s.values.clear();
            s.values.extend_from_slice(each);
            s.values
                .sort_by(|p, q| p.partial_cmp(q).unwrap_or(std::cmp::Ordering::Equal));
            s.values.dedup();
            for vi in 0..s.values.len() {
                let len = s.values[vi];
                s.some.clear();
                s.some.extend(
                    rows.iter()
                        .zip(each)
                        .filter(|(_, &e)| e == len)
                        .map(|(&r, _)| r),
                );
                move_rows(b, &s.some, len, &mut s.turn_q, &mut s.turn_w);
            }
            s.by_body.clear();
            s.by_body.resize(n, 0.0);
            for (&r, &e) in rows.iter().zip(each) {
                s.by_body[r] = e;
            }
        }
        Length::One(h) => move_rows(b, rows, h, &mut s.turn_q, &mut s.turn_w),
    }
    let h_pair = match h {
        Length::One(h) => Substep::One(h),
        Length::Each(_) => Substep::Each(&s.by_body),
    };
    b.rotations_of(rows.iter().copied(), &mut s.rotation);
    // How much of the step was before a body's substep, and is after it.
    let each = &s.by_body;
    let part = |r: usize| match h {
        Length::Each(_) if each[r] == at.dt || each[r] == 0.0 => Part {
            begun: 0.0,
            ahead: 0.0,
        },
        Length::Each(_) => Part {
            begun: at.done,
            ahead: (1.0 - at.done - each[r] / at.dt).max(0.0),
        },
        Length::One(h) => Part {
            begun: at.done,
            ahead: (1.0 - at.done - h / at.dt).max(0.0),
        },
    };

    // The points of the moving bodies against the world.
    let world_span = fio_prof::Scope::new("soma world contacts");
    s.solid_rows.clear();
    s.solid_rows
        .extend(rows.iter().copied().filter(|&r| b.solid[r]));
    points_of(
        b,
        &s.rotation,
        &s.solid_rows,
        up,
        &mut s.owner,
        &mut s.local,
    );
    s.owner_us.clear();
    s.owner_us.extend(s.owner.iter().map(|&o| o as usize));
    s.world.clear();
    s.before.clear();
    for (&o, &l) in s.owner_us.iter().zip(&s.local) {
        s.world
            .push(add(b.position[o], to_world(&s.rotation[o], l)));
        s.before
            .push(add(s.before_x[o], to_world(&s.before_rot[o], l)));
    }
    sweep(grid, &s.world, &s.before, SEAM, &mut s.sweep);
    if s.sweep.times.iter().any(|&t| t < 1.0) {
        // A body that went through a wall is taken back to where it met it.
        s.when.clear();
        s.when.resize(n, 1.0);
        for (&o, &t) in s.owner_us.iter().zip(&s.sweep.times) {
            // np.minimum.at
            if !(s.when[o] <= t) {
                s.when[o] = t;
            }
        }
        for &r in rows {
            let when = s.when[r];
            if when < 1.0 {
                let (x0, x) = (s.before_x[r], b.position[r]);
                b.position[r] = [
                    x0[0] + (x[0] - x0[0]) * when,
                    x0[1] + (x[1] - x0[1]) * when,
                    x0[2] + (x[2] - x0[2]) * when,
                ];
            }
        }
        for (k, (&o, &l)) in s.owner_us.iter().zip(&s.local).enumerate() {
            s.world[k] = add(b.position[o], to_world(&s.rotation[o], l));
        }
    }
    s.centres.clear();
    s.centres_before.clear();
    for &o in &s.owner_us {
        s.centres.push(b.position[o]);
        s.centres_before.push(s.before_x[o]);
    }
    s.left.clear();
    if !carry.is_empty() {
        s.left
            .extend(s.owner_us.iter().map(|&o| 1.0 - part(o).begun));
    }
    world_contacts_with(
        grid,
        &s.world,
        &s.before,
        Query {
            sides: true,
            centres: Some(&s.centres),
            centres_before: Some(&s.centres_before),
            moved: &carry.motions,
            left: &s.left,
        },
        &mut s.wc,
    );
    s.hit.clear();
    s.hit
        .extend((0..s.world.len()).filter(|&q| s.wc.depth[q] > 0.0));
    s.h_owner.clear();
    s.h_local.clear();
    s.h_point.clear();
    s.h_normal.clear();
    s.h_depth.clear();
    for &q in &s.hit {
        s.h_owner.push(s.owner_us[q]);
        s.h_local.push(s.local[q]);
        s.h_point.push(s.world[q]);
        s.h_normal.push(s.wc.normal[q]);
        s.h_depth.push(s.wc.depth[q]);
    }
    tangent(
        &b.kind,
        &b.half,
        &b.position,
        &s.rotation,
        &s.h_owner,
        &s.h_local,
        &s.h_point,
        &s.h_normal,
        &s.h_depth,
        &mut s.tangent,
    );
    let mut met = s.wc.met.iter().peekable();
    for (j, &q) in s.hit.iter().enumerate() {
        while met.next_if(|m| (m.0 as usize) < q).is_some() {}
        if s.tangent.keep[j] {
            if let Some(m) = met.peek().filter(|m| m.0 as usize == q) {
                carry.meets(out.len(), m.1);
            }
            out.push(
                s.owner_us[q],
                -1,
                s.tangent.point[j],
                s.wc.normal[q],
                s.tangent.depth[j],
            );
        }
    }
    for (k, &q) in s.wc.second.iter().enumerate() {
        out.push(
            s.owner_us[q],
            -1,
            s.world[q],
            s.wc.s_normal[k],
            s.wc.s_depth[k],
        );
    }
    let edges_from = out.len();
    world_ledges(
        grid,
        &b.kind,
        &b.position,
        &s.owner_us,
        &s.world,
        &s.before,
        &s.wc.depth,
        &s.wc.normal,
        &mut s.ledges,
    );
    for k in 0..s.ledges.body.len() {
        out.push(
            s.ledges.body[k],
            -1,
            s.ledges.point[k],
            s.ledges.normal[k],
            s.ledges.depth[k],
        );
    }
    world_edges(
        grid,
        &b.kind,
        &b.half,
        &b.position,
        &s.rotation,
        &s.solid_rows,
        &mut s.edges,
    );
    for k in 0..s.edges.body.len() {
        out.push(
            s.edges.body[k],
            -1,
            s.edges.point[k],
            s.edges.normal[k],
            s.edges.depth[k],
        );
    }

    carry.find(grid, out, edges_from);

    drop(world_span);
    // Bodies against bodies: any solid one near a moving one.
    let pairs_span = fio_prof::Scope::new("soma body pairs");
    s.lo.clear();
    s.hi.clear();
    for r in 0..n {
        let radius = norm_rows(b.half[r]);
        let x = b.position[r];
        s.lo.push([x[0] - radius, x[1] - radius, x[2] - radius]);
        s.hi.push([x[0] + radius, x[1] + radius, x[2] + radius]);
    }
    s.moving.clear();
    s.moving.resize(n, false);
    for &r in rows {
        s.moving[r] = true;
    }
    s.candidates.clear();
    s.candidates
        .extend((0..n).map(|r| s.moving[r] && b.solid[r]));
    body_pairs(
        &s.lo,
        &s.hi,
        &s.candidates,
        &b.solid,
        &mut s.pairs,
        &mut s.a,
        &mut s.b,
    );
    if !s.a.is_empty() {
        s.marked.clear();
        s.marked.resize(n, false);
        for (&i, &j) in s.a.iter().zip(&s.b) {
            s.marked[i as usize] = true;
            s.marked[j as usize] = true;
        }
        s.everyone.clear();
        s.everyone.extend((0..n).filter(|&r| s.marked[r]));
        for &r in s.everyone.iter().filter(|&&r| !s.moving[r]) {
            s.rotation[r] = qmat(b.orientation[r]);
        }
        points_of(b, &s.rotation, &s.everyone, up, &mut s.owner, &mut s.local);
        s.world.clear();
        for (&o, &l) in s.owner.iter().zip(&s.local) {
            let o = o as usize;
            s.world
                .push(add(b.position[o], to_world(&s.rotation[o], l)));
        }
        // A Mesh body standing as placed is met as its model
        // (`getattr(bodies, 'meshes', None)`).
        let from = pair_contacts_meshed(
            &b.kind,
            &b.half,
            &b.position,
            &s.rotation,
            &s.owner,
            &s.world,
            &s.a,
            &s.b,
            b.meshes.as_ref(),
            &mut s.pairs,
            out,
        );
        balls_met(
            &b.kind,
            &b.half,
            &b.position,
            &b.velocity,
            out,
            from,
            h_pair,
            up,
        );
    }
    drop(pairs_span);
    if out.is_empty() {
        return;
    }

    // A sleeping body met hard enough wakes, and is moved from now on:
    // either of a pair (the sleeping one may be the lower row).
    let asleep = (0..out.len()).any(|k| {
        let o = out.other[k];
        o >= 0 && (!b.awake[o as usize] || !b.awake[out.body[k] as usize])
    });
    if asleep {
        closing(
            b,
            &out.body,
            &out.other,
            &out.point,
            &out.normal,
            &mut s.speed,
        );
        s.marked.clear();
        s.marked.resize(n, false);
        for k in 0..out.len() {
            let o = out.other[k];
            if o < 0 {
                continue;
            }
            let (a, o) = (out.body[k] as usize, o as usize);
            let limit = match wake {
                Wake::One(w) => w,
                Wake::Each(w) => w[a].max(w[o]),
            };
            if !(s.speed[k] < -limit) {
                continue;
            }
            if !b.awake[o] {
                s.marked[o] = true;
            }
            if !b.awake[a] {
                s.marked[a] = true;
            }
        }
        s.woken.clear();
        s.woken
            .extend((0..n).filter(|&r| s.marked[r] && b.moves[r] && !b.fixed[r]));
        if !s.woken.is_empty() {
            for &r in &s.woken {
                b.awake[r] = true;
                b.still[r] = 0.0;
            }
            // Woken, it is held up by what it rests on from this substep
            // on: settled at rest, it stands exactly on it (no depth), so
            // it is looked for a little under each point.
            s.solid_rows.clear();
            s.solid_rows
                .extend(s.woken.iter().copied().filter(|&r| b.solid[r]));
            points_of(
                b,
                &s.rotation,
                &s.solid_rows,
                up,
                &mut s.owner,
                &mut s.local,
            );
            if !s.owner.is_empty() {
                s.w_world.clear();
                s.probe.clear();
                s.centres.clear();
                for (&o, &l) in s.owner.iter().zip(&s.local) {
                    let o = o as usize;
                    let w = add(b.position[o], to_world(&s.rotation[o], l));
                    let u = match up {
                        Some(up) => up[o],
                        None => [0.0, 1.0, 0.0],
                    };
                    s.w_world.push(w);
                    s.probe.push(match up {
                        Some(_) => sub(w, [u[0] * SLOP, u[1] * SLOP, u[2] * SLOP]),
                        None => [w[0] - 0.0, w[1] - SLOP, w[2] - 0.0],
                    });
                    s.centres.push(b.position[o]);
                }
                let woken_from = out.len();
                world_contacts(grid, &s.probe, &s.w_world, Some(&s.centres), &mut s.wc);
                for q in 0..s.owner.len() {
                    let o = s.owner[q] as usize;
                    let (d, nrm) = (s.wc.depth[q], s.wc.normal[q]);
                    let along = match up {
                        Some(up) => dot_c(nrm, up[o]),
                        None => nrm[1],
                    };
                    if d > 0.0 && along > 0.5 {
                        out.push(o, -1, s.w_world[q], nrm, (d - SLOP * along).max(0.0));
                    }
                }
                carry.find(grid, out, woken_from);
            }
        }
    }

    carry.surfaces(b, out, at.dt, part);

    // Each normal along both its bodies' own ups: which of two rests on
    // the other is the one whose gravity presses it into the other.
    let along = match up {
        None => Along::World,
        Some(up) => {
            s.along.clear();
            for k in 0..out.len() {
                let (a, o, nrm) = (out.body[k] as usize, out.other[k], out.normal[k]);
                let ob = if o >= 0 { o as usize } else { a };
                s.along.push([dot_c(nrm, up[a]), dot_c(nrm, up[ob])]);
            }
            Along::Two(&s.along)
        }
    };
    {
        fio_prof::scope!("soma solve");
        solve(b, &s.rotation, out, along, &mut s.solve);
    }
    fio_prof::scope!("soma separate");
    separate(b, &s.rotation, out, along, &mut s.solve);
}

/// `x[rows] += v[rows] * h; q[rows] = turn(q[rows], w[rows], h)`.
fn move_rows(
    b: &mut Bodies,
    rows: &[usize],
    h: f64,
    turn_q: &mut Vec<Quat>,
    turn_w: &mut Vec<[f64; 3]>,
) {
    for &r in rows {
        let v = b.velocity[r];
        let x = &mut b.position[r];
        for k in 0..3 {
            x[k] += v[k] * h;
        }
    }
    turn_q.clear();
    turn_w.clear();
    for &r in rows {
        turn_q.push(b.orientation[r]);
        turn_w.push(b.spin[r]);
    }
    turn(turn_q, turn_w, h);
    for (&r, &q) in rows.iter().zip(turn_q.iter()) {
        b.orientation[r] = q;
    }
}
