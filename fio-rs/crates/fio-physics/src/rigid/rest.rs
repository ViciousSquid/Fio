//! Coming to rest: sleep, and settling what goes to sleep.
//!
//! Python reference: `engine/physics/rigid.py` -- `_rest`, `_held_own`,
//! `_balanced`, `_on_still`, `_square`, `settle`.
//!
//! Doom 3 (dhewm3) counterparts: `_rest` is
//! `idPhysics_RigidBody::TestIfAtRest` (enough contacts under it, the
//! centre over what they span -- here `_balanced`, Doom 3's contact winding
//! -- and slow) plus `Rest`; `settle` plays `DropToFloorAndRest`'s part of
//! leaving a resting body exactly on its floor. Where they differ, Python
//! is followed.
//!
//! The world is asked only through the [`SpatialGrid`]
//! ([`world::world_contacts`]); body against body through
//! [`pairs::body_pairs`] / [`pairs::pair_axis_one`], as Python does.
//!
//! Numerics: NumPy's sums as [`super::bodies`] describes; `rel @
//! _AROUND.T` in `_balanced` is OpenBLAS's: `fma(r1, a1, r0 * a0)`, or
//! `fma(r0, a0, r1 * a1)` when there is one support point (a matrix-vector
//! product then). `_square` turns by `np.arcsin`, which on an AVX-512
//! machine is NumPy's own SVML kernel ([`super::svml::asin`]), not libm's.

use super::bodies::{add, cross, dot_c, dot_s, norm_rows, sub, Bodies, Contacts};
use super::pairs::{body_pairs, pair_axis_one, PairScratch, EDGE};
use super::roll::{across, ZERO_G_PULL};
use super::solve::SLOP;
use super::world::{self, WorldContacts};
use super::{qmat, qmul, Mat3, BOX, CYLINDER, SPHERE};
use crate::grid::SpatialGrid;
use fio_math::det;

/// `REST_SPEED`, `REST_SPIN`, `REST_TIME`.
pub const REST_SPEED: f64 = 8.0;
pub const REST_SPIN: f64 = 0.25;
pub const REST_TIME: f64 = 0.25;
/// `REST_CONTACTS`, by kind.
pub const REST_CONTACTS: [u32; 3] = [3, 2, 1];
/// `ZERO_G_REST_SPEED`, `ZERO_G_REST_SPIN`.
pub const ZERO_G_REST_SPEED: f64 = 1.0;
pub const ZERO_G_REST_SPIN: f64 = 0.05;
/// `BALANCE`.
pub const BALANCE: f64 = 1.0;
/// `np.cos(SQUARE)`, `SQUARE = np.radians(2.0)`.
pub const COS_SQUARE: f64 = 0.9993908270190958;

const UP: [f64; 3] = [0.0, 1.0, 0.0];

/// Reusable buffers of rest and settling.
#[derive(Debug, Default)]
pub struct RestScratch {
    support: Vec<u32>,
    sides: Vec<u32>,
    touching: Vec<u32>,
    held: Vec<bool>,
    slow: Vec<bool>,
    far: Vec<[f64; 16]>,
    rel: Vec<(u32, [f64; 2])>,
    going: Vec<bool>,
    upper: Vec<u32>,
    lower: Vec<u32>,
    blocked: Vec<u32>,
    sleep: Vec<usize>,
    rows: Vec<usize>,
    keys: Vec<f64>,
    ups: Vec<[f64; 3]>,
    owner: Vec<u32>,
    local: Vec<[f64; 3]>,
    one: Vec<[f64; 3]>,
    world: Vec<[f64; 3]>,
    centres: Vec<[f64; 3]>,
    tilted: Vec<bool>,
    most: Vec<[f64; 3]>,
    least: Vec<[f64; 3]>,
    mine: Vec<bool>,
    resting: Vec<bool>,
    lo: Vec<[f64; 3]>,
    hi: Vec<[f64; 3]>,
    a: Vec<u32>,
    b: Vec<u32>,
    found: Vec<(f64, u32, u32, [f64; 3], f64, f64)>,
    rotation: Vec<Mat3>,
    wc: WorldContacts,
    pairs: PairScratch,
}

/// `_points(kind, half, rotation, rows, up)`: the points of `rows` (boxes,
/// then cylinders, then spheres, each in `rows`' order) and their owners.
/// `up`: every body's up (None: the world's).
pub fn points_of(
    b: &Bodies,
    rotation: &[Mat3],
    rows: &[usize],
    up: Option<&[[f64; 3]]>,
    owner: &mut Vec<u32>,
    local: &mut Vec<[f64; 3]>,
) {
    owner.clear();
    local.clear();
    for k in [BOX, CYLINDER, SPHERE] {
        for &r in rows {
            if b.kind[r] != k {
                continue;
            }
            let before = local.len();
            let u = up.map_or(UP, |u| u[r]);
            world::points(k, b.half[r], &rotation[r], u, local);
            owner.extend(std::iter::repeat_n(r as u32, local.len() - before));
        }
    }
}

/// `_balanced(bodies, body, point, up)`: per body, whether its centre is
/// over the ground its supports (`body`, `point`) span. Into `out`.
pub fn balanced(
    b: &Bodies,
    body: &[u32],
    point: &[[f64; 3]],
    up: Option<&[[f64; 3]]>,
    far: &mut Vec<[f64; 16]>,
    out: &mut Vec<bool>,
) {
    let n = b.len();
    // (Of the bodies held up alone; no other's is read.)
    if far.len() < n {
        far.resize(n, [f64::NEG_INFINITY; 16]);
    }
    for &r in body {
        far[r as usize] = [f64::NEG_INFINITY; 16];
    }
    let single = body.len() == 1;
    // `_AROUND`: the same sixteen directions for every support.
    let around: [(f64, f64); 16] = std::array::from_fn(|j| {
        let a = (j as f64) * std::f64::consts::PI / 8.0;
        (det::cos(a), det::sin(a))
    });
    for (k, &r) in body.iter().enumerate() {
        let r = r as usize;
        let rel = match up {
            None => [
                point[k][0] - b.position[r][0],
                point[k][2] - b.position[r][2],
            ],
            Some(up) => {
                let (t1, t2) = across(up[r]);
                let d = sub(point[k], b.position[r]);
                [dot_c(d, t1), dot_c(d, t2)]
            }
        };
        let f = &mut far[r];
        for (slot, &(a0, a1)) in f.iter_mut().zip(&around) {
            // OpenBLAS: a matrix-vector product for one row, else dgemm.
            let v = if single {
                rel[0].mul_add(a0, rel[1] * a1)
            } else {
                rel[1].mul_add(a1, rel[0] * a0)
            };
            if v > *slot || slot.is_nan() {
                *slot = v;
            }
        }
    }
    out.clear();
    out.resize(n, false);
    for &r in body {
        let r = r as usize;
        out[r] = far[r].iter().all(|&v| v >= -BALANCE);
    }
}

/// Counts of supports, sides and contacts per body (`_rest` /
/// `_held_own`), and `held` for `rows`.
fn held_by(b: &Bodies, rows: &[usize], c: &Contacts, up: Option<&[[f64; 3]]>, s: &mut RestScratch) {
    let n = b.len();
    s.support.clear();
    s.support.resize(n, 0);
    s.sides.clear();
    s.sides.resize(n, 0);
    s.touching.clear();
    s.touching.resize(n, 0);
    s.rel.clear();
    // The supports' (body, point), under first then down, for _balanced.
    let mut sup_body: Vec<u32> = std::mem::take(&mut s.upper);
    let mut sup_point: Vec<[f64; 3]> = std::mem::take(&mut s.one);
    sup_body.clear();
    sup_point.clear();
    let along = |k: usize| -> (f64, f64) {
        let nrm = c.normal[k];
        match up {
            None => (nrm[1], nrm[1]),
            Some(up) => {
                let o = c.other[k].max(0) as usize;
                (dot_c(nrm, up[c.body[k] as usize]), dot_c(nrm, up[o]))
            }
        }
    };
    let ball = |k: usize| {
        c.other[k] >= 0
            && b.kind[c.body[k] as usize] == SPHERE
            && b.kind[c.other[k].max(0) as usize] == SPHERE
    };
    for k in 0..c.len() {
        let (ab, _) = along(k);
        if ab > 0.5 && !ball(k) {
            s.support[c.body[k] as usize] += 1;
            sup_body.push(c.body[k]);
            sup_point.push(c.point[k]);
        }
    }
    for k in 0..c.len() {
        let (_, ao) = along(k);
        if c.other[k] >= 0 && !ball(k) && ao < -0.5 {
            s.support[c.other[k] as usize] += 1;
            sup_body.push(c.other[k] as u32);
            sup_point.push(c.point[k]);
        }
    }
    for k in 0..c.len() {
        let (ab, ao) = along(k);
        s.touching[c.body[k] as usize] += 1;
        if ab.abs() <= 0.5 {
            s.sides[c.body[k] as usize] += 1;
        }
        if c.other[k] >= 0 {
            let o = c.other[k] as usize;
            s.touching[o] += 1;
            if ao.abs() <= 0.5 {
                s.sides[o] += 1;
            }
        }
    }
    let mut bal = std::mem::take(&mut s.tilted);
    balanced(b, &sup_body, &sup_point, up, &mut s.far, &mut bal);
    s.held.clear();
    for &r in rows {
        let need = REST_CONTACTS[b.kind[r] as usize];
        let held = s.support[r] >= need && bal[r];
        s.held
            .push(held || (s.support[r] >= 1 && s.sides[r] >= 1 && s.touching[r] >= need));
    }
    s.tilted = bal;
    s.upper = sup_body;
    s.one = sup_point;
}

/// `_rest(bodies, rows, contacts, dt, grid, up, pull)`: bodies of `rows`
/// slow, spinning slowly and held up for [`REST_TIME`] go to sleep and are
/// settled ([`settle`]). `own`: each body's own up and pull (`_ups`), or
/// None for the world's gravity.
pub fn rest(
    b: &mut Bodies,
    rows: &[usize],
    c: Option<&Contacts>,
    dt: f64,
    grid: Option<&SpatialGrid>,
    own: Option<(&[[f64; 3]], &[f64])>,
    s: &mut RestScratch,
) {
    s.slow.clear();
    for &r in rows {
        s.slow
            .push(norm_rows(b.velocity[r]) < REST_SPEED && norm_rows(b.spin[r]) < REST_SPIN);
    }
    let up = own.map(|o| o.0);
    match c {
        Some(c) if !c.is_empty() => held_by(b, rows, c, up, s),
        _ => {
            s.held.clear();
            s.held.resize(rows.len(), false);
        }
    }
    if let Some((_, pull)) = own {
        // _held_own: a body in zero-g is held wherever it is, slow enough
        // only when nearly still.
        for (k, &r) in rows.iter().enumerate() {
            if pull[r] < ZERO_G_PULL {
                s.held[k] = true;
                s.slow[k] = norm_rows(b.velocity[r]) < ZERO_G_REST_SPEED
                    && norm_rows(b.spin[r]) < ZERO_G_REST_SPIN;
            }
        }
    }
    s.sleep.clear();
    for (k, &r) in rows.iter().enumerate() {
        let held = s.held[k] || !b.falls[r];
        b.still[r] = if s.slow[k] && held {
            b.still[r] + dt
        } else {
            0.0
        };
        if b.still[r] >= REST_TIME {
            s.sleep.push(r);
        }
    }
    if s.sleep.is_empty() {
        return;
    }
    if let Some(c) = c.filter(|c| !c.is_empty()) {
        let mut sleep = std::mem::take(&mut s.sleep);
        on_still(b, c, &mut sleep, up, s);
        s.sleep = sleep;
    }
    if s.sleep.is_empty() {
        return;
    }
    for &r in &s.sleep {
        b.awake[r] = false;
        b.velocity[r] = [0.0; 3];
        b.spin[r] = [0.0; 3];
    }
    let sleep = std::mem::take(&mut s.sleep);
    settle(b, grid, &sleep, up, s);
    s.sleep = sleep;
}

/// `_on_still(bodies, contacts, sleep, up)`: of `sleep`, keep those not
/// resting on a body that goes on moving (in place).
pub fn on_still(
    b: &Bodies,
    c: &Contacts,
    sleep: &mut Vec<usize>,
    up: Option<&[[f64; 3]]>,
    s: &mut RestScratch,
) {
    let n = b.len();
    s.going.clear();
    s.going.resize(n, false);
    for &r in sleep.iter() {
        s.going[r] = true;
    }
    s.lower.clear();
    s.blocked.clear(); // the upper ones
    let along = |k: usize| -> (f64, f64) {
        let nrm = c.normal[k];
        match up {
            None => (nrm[1], nrm[1]),
            Some(up) => (
                dot_c(nrm, up[c.body[k] as usize]),
                dot_c(nrm, up[c.other[k].max(0) as usize]),
            ),
        }
    };
    for k in 0..c.len() {
        if c.other[k] >= 0 && along(k).0 > 0.5 {
            s.blocked.push(c.body[k]);
            s.lower.push(c.other[k] as u32);
        }
    }
    for k in 0..c.len() {
        if c.other[k] >= 0 && along(k).1 < -0.5 {
            s.blocked.push(c.other[k] as u32);
            s.lower.push(c.body[k]);
        }
    }
    let mut stop: Vec<u32> = std::mem::take(&mut s.a);
    for _ in 0..4 {
        stop.clear();
        for (&u, &l) in s.blocked.iter().zip(&s.lower) {
            if s.going[u as usize] && b.movable(l as usize) && !s.going[l as usize] {
                stop.push(u);
            }
        }
        if stop.is_empty() {
            break;
        }
        for &u in &stop {
            s.going[u as usize] = false;
        }
    }
    s.a = stop;
    sleep.retain(|&r| s.going[r]);
}

/// `_square(bodies, rows, grid, up)`: turn each of `rows` (not balls) whose
/// own axis nearest its up is within 2 degrees of it exactly onto it,
/// where everything under it is level. `up`: every body's up (None: the
/// world's).
pub fn square(
    b: &mut Bodies,
    rows: &[usize],
    grid: Option<&SpatialGrid>,
    up: Option<&[[f64; 3]]>,
    s: &mut RestScratch,
) {
    let u_of = |r: usize| up.map_or(UP, |u| u[r]);
    // The near-level ones, with the axis nearest their up.
    let mut near: Vec<usize> = std::mem::take(&mut s.rows);
    let mut axis_k: Vec<f64> = std::mem::take(&mut s.keys);
    near.clear();
    axis_k.clear();
    for &r in rows {
        if b.kind[r] == SPHERE {
            continue;
        }
        let m = qmat(b.orientation[r]);
        let u = u_of(r);
        // einsum('nij,ni->nj'): each own axis along the up (strided sum).
        let ups = [
            dot_s([m[0][0], m[1][0], m[2][0]], u),
            dot_s([m[0][1], m[1][1], m[2][1]], u),
            dot_s([m[0][2], m[1][2], m[2][2]], u),
        ];
        let mut k = 0;
        for i in 1..3 {
            if ups[i].abs() > ups[k].abs() {
                k = i;
            }
        }
        if ups[k].abs() > COS_SQUARE {
            near.push(r);
            axis_k.push(k as f64);
        }
    }
    if near.is_empty() {
        s.rows = near;
        s.keys = axis_k;
        return;
    }
    // Only on level ground: the world under each body's lowest points.
    let n = b.len();
    b.rotations_of(near.iter().copied(), &mut s.rotation);
    s.ups.clear();
    if let Some(up) = up {
        s.ups.extend_from_slice(up);
    }
    let full_up = up.map(|_| s.ups.as_slice());
    points_of(b, &s.rotation, &near, full_up, &mut s.owner, &mut s.local);
    s.world.clear();
    for (&o, &l) in s.owner.iter().zip(&s.local) {
        let o = o as usize;
        let w = add(b.position[o], super::bodies::to_world(&s.rotation[o], l));
        s.world.push(sub(w, u_of(o)));
    }
    s.tilted.clear();
    s.tilted.resize(n, false);
    if let Some(grid) = grid {
        world::world_contacts(grid, &s.world, &s.world, None, &mut s.wc);
        for (q, &o) in s.owner.iter().enumerate() {
            if s.wc.depth[q] > 0.0 && dot_c(s.wc.normal[q], u_of(o as usize)) < 0.999 {
                s.tilted[o as usize] = true;
            }
        }
    }
    for (&r, &k) in near.iter().zip(&axis_k) {
        if s.tilted[r] {
            continue;
        }
        let u = u_of(r);
        let q = b.orientation[r];
        let m = qmat(q);
        let k = k as usize;
        let mut axis = [m[0][k], m[1][k], m[2][k]];
        let sign = if dot_c(axis, u) >= 0.0 { 1.0 } else { -1.0 };
        axis = [axis[0] * sign, axis[1] * sign, axis[2] * sign];
        let t = cross(axis, u);
        let sn = norm_rows(t);
        if !(sn > 1e-12) {
            continue;
        }
        // np.arcsin: NumPy's SVML kernel (see the module docs).
        let angle = super::svml::asin(sn.max(0.0).min(1.0));
        let unit = [t[0] / sn, t[1] / sn, t[2] / sn];
        let half = angle * 0.5;
        let (c, h) = (det::cos(half), det::sin(half));
        let out = qmul([c, unit[0] * h, unit[1] * h, unit[2] * h], q);
        let l = (out[0] * out[0] + out[1] * out[1] + out[2] * out[2] + out[3] * out[3]).sqrt();
        b.orientation[r] = [out[0] / l, out[1] / l, out[2] / l, out[3] / l];
    }
    s.rows = near;
    s.keys = axis_k;
}

/// `settle(bodies, grid, rows, up)`: bodies `rows`, going to sleep, squared
/// up on level ground ([`square`]) and moved out of what they still
/// overlap by what separation left: out of the world, then off the
/// resting bodies they touch. Position only. `up`: every body's up (None:
/// the world's).
pub fn settle(
    b: &mut Bodies,
    grid: Option<&SpatialGrid>,
    rows: &[usize],
    up: Option<&[[f64; 3]]>,
    s: &mut RestScratch,
) {
    if rows.is_empty() {
        return;
    }
    let n = b.len();
    square(b, rows, grid, up, s);
    // Lowest first: what rests on another is moved after it.
    let mut order: Vec<usize> = std::mem::take(&mut s.sleep);
    order.clear();
    order.extend_from_slice(rows);
    let height = |b: &Bodies, r: usize| match up {
        None => b.position[r][1],
        Some(up) => dot_c(b.position[r], up[r]),
    };
    order.sort_by(|&p, &q| {
        height(b, p)
            .partial_cmp(&height(b, q))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    for _pass in 0..2 {
        b.rotations_of(order.iter().copied(), &mut s.rotation);
        points_of(b, &s.rotation, &order, up, &mut s.owner, &mut s.local);
        if !s.owner.is_empty() {
            s.world.clear();
            s.centres.clear();
            for (&o, &l) in s.owner.iter().zip(&s.local) {
                let o = o as usize;
                s.world.push(add(
                    b.position[o],
                    super::bodies::to_world(&s.rotation[o], l),
                ));
                s.centres.push(b.position[o]);
            }
            s.most.clear();
            s.most.resize(n, [0.0; 3]);
            s.least.clear();
            s.least.resize(n, [0.0; 3]);
            let mut hit = false;
            if let Some(grid) = grid {
                let query = world::Query {
                    sides: true,
                    centres: Some(&s.centres),
                    ..world::Query::default()
                };
                world::world_contacts_with(grid, &s.world, &s.world, query, &mut s.wc);
                // Each point's deepest contact, then the side contacts of
                // those whose deepest is a floor (`_seconds`).
                let firsts = s
                    .owner
                    .iter()
                    .enumerate()
                    .map(|(q, &o)| (o, s.wc.depth[q], s.wc.normal[q]));
                let seconds =
                    s.wc.second
                        .iter()
                        .enumerate()
                        .map(|(k, &q)| (s.owner[q], s.wc.s_depth[k], s.wc.s_normal[k]));
                for (o, d, nrm) in firsts.filter(|f| f.1 > 0.0).chain(seconds) {
                    hit = true;
                    let (most, least) = (&mut s.most[o as usize], &mut s.least[o as usize]);
                    for i in 0..3 {
                        let push = nrm[i] * d;
                        // np.maximum.at / np.minimum.at (scalar).
                        most[i] = if most[i] >= push { most[i] } else { push };
                        least[i] = if least[i] <= push { least[i] } else { push };
                    }
                }
            }
            for &r in order.iter().filter(|_| hit) {
                let (most, least) = (s.most[r], s.least[r]);
                let x = &mut b.position[r];
                for i in 0..3 {
                    // Pushed both ways along an axis: wedged; left as it is.
                    let shift = if most[i] > 0.0 && least[i] < 0.0 {
                        0.0
                    } else {
                        most[i] + least[i]
                    };
                    x[i] += shift;
                }
            }
        }
        // Against the bodies it touches that are not moving.
        s.resting.clear();
        s.resting
            .extend((0..n).map(|r| b.solid[r] && (!b.awake[r] || b.fixed[r])));
        if s.resting.iter().filter(|&&v| v).count() < 2 {
            continue;
        }
        s.mine.clear();
        s.mine.resize(n, false);
        for &r in &order {
            s.mine[r] = true;
        }
        for r in 0..n {
            s.mine[r] &= s.resting[r];
        }
        s.lo.clear();
        s.hi.clear();
        for r in 0..n {
            let radius = norm_rows(b.half[r]);
            let x = b.position[r];
            s.lo.push([x[0] - radius, x[1] - radius, x[2] - radius]);
            s.hi.push([x[0] + radius, x[1] + radius, x[2] + radius]);
        }
        body_pairs(
            &s.lo,
            &s.hi,
            &s.mine,
            &s.resting,
            &mut s.pairs,
            &mut s.a,
            &mut s.b,
        );
        if s.a.is_empty() {
            continue;
        }
        // Restore `mine` to "settling" (not only the resting ones).
        for r in 0..n {
            s.mine[r] = false;
        }
        for &r in &order {
            s.mine[r] = true;
        }
        s.found.clear();
        for (&i, &j) in s.a.iter().zip(&s.b) {
            let (i, j) = (i as usize, j as usize);
            for r in [i, j] {
                s.rotation[r] = qmat(b.orientation[r]);
            }
            let (nrm, depth) = pair_axis_one::<false>(
                b.kind[i],
                b.half[i],
                b.position[i],
                &s.rotation[i],
                b.kind[j],
                b.half[j],
                b.position[j],
                &s.rotation[j],
            );
            let (ny, height) = match up {
                None => (nrm[1], b.position[i][1].min(b.position[j][1])),
                Some(up) => {
                    let u = if s.mine[i] { up[i] } else { up[j] };
                    (
                        dot_c(nrm, u),
                        dot_c(b.position[i], u).min(dot_c(b.position[j], u)),
                    )
                }
            };
            let stacked = ny.abs() > 0.5;
            let touching = (depth > 0.0 || (stacked && depth > -SLOP))
                && depth <= 2.0 * SLOP + EDGE
                && depth != 0.0;
            if touching {
                s.found.push((height, i as u32, j as u32, nrm, depth, ny));
            }
        }
        // Stable: equal heights keep pair order.
        s.found
            .sort_by(|p, q| p.0.partial_cmp(&q.0).unwrap_or(std::cmp::Ordering::Equal));
        for &(_, i, j, nrm, d, ny) in &s.found {
            let (i, j) = (i as usize, j as usize);
            let mut move_i = s.mine[i] && !b.fixed[i];
            let mut move_j = s.mine[j] && !b.fixed[j];
            if ny.abs() > 0.5 {
                if ny > 0.0 {
                    move_j = false;
                } else {
                    move_i = false;
                }
            }
            if move_i && move_j {
                for k in 0..3 {
                    b.position[i][k] += nrm[k] * d * 0.5;
                    b.position[j][k] -= nrm[k] * d * 0.5;
                }
            } else if move_i {
                for k in 0..3 {
                    b.position[i][k] += nrm[k] * d;
                }
            } else if move_j {
                for k in 0..3 {
                    b.position[j][k] -= nrm[k] * d;
                }
            }
        }
    }
    s.sleep = order;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rigid::{inertia, UNTURNED};

    fn boxes(pos: &[[f64; 3]]) -> Bodies {
        let n = pos.len();
        let half = [10.0; 3];
        let m = inertia(BOX, half, 20.0);
        Bodies {
            position: pos.to_vec(),
            orientation: vec![UNTURNED; n],
            velocity: vec![[0.0; 3]; n],
            spin: vec![[0.0; 3]; n],
            still: vec![0.0; n],
            awake: vec![true; n],
            kind: vec![BOX; n],
            half: vec![half; n],
            inv_mass: vec![1.0 / 20.0; n],
            inv_moments: vec![[1.0 / m[0], 1.0 / m[1], 1.0 / m[2]]; n],
            friction: vec![0.55; n],
            restitution: vec![0.0; n],
            falls: vec![true; n],
            damping: vec![0.08; n],
            spin_damping: vec![0.6; n],
            moves: vec![true; n],
            solid: vec![true; n],
            fixed: vec![false; n],
            coarse: vec![false; n],
            gravity: vec![[f64::NAN; 3]; n],
            meshes: None,
        }
    }

    /// A box on four corners rests after REST_TIME; on one it does not.
    #[test]
    fn rests_on_its_corners_only() {
        let mut b = boxes(&[[0.0, 10.0, 0.0]]);
        let mut c = Contacts::default();
        for (x, z) in [(-10.0, -10.0), (-10.0, 10.0), (10.0, -10.0), (10.0, 10.0)] {
            c.push(0, -1, [x, 0.0, z], [0.0, 1.0, 0.0], 0.2);
        }
        let mut s = RestScratch::default();
        for _ in 0..7 {
            rest(&mut b, &[0], Some(&c), 1.0 / 30.0, None, None, &mut s);
        }
        assert!(b.still[0] >= REST_TIME - 1.0 / 30.0);
        rest(&mut b, &[0], Some(&c), 1.0 / 30.0, None, None, &mut s);
        assert!(!b.awake[0]);

        let mut b = boxes(&[[0.0, 10.0, 0.0]]);
        let mut one = Contacts::default();
        one.push(0, -1, [-10.0, 0.0, -10.0], [0.0, 1.0, 0.0], 0.2);
        for _ in 0..20 {
            rest(&mut b, &[0], Some(&one), 1.0 / 30.0, None, None, &mut s);
        }
        assert!(b.awake[0] && b.still[0] == 0.0);
    }

    /// One resting on a body still moving waits for it.
    #[test]
    fn waits_for_what_it_rests_on() {
        let b = boxes(&[[0.0, 10.0, 0.0], [0.0, 30.0, 0.0]]);
        let mut c = Contacts::default();
        c.push(1, 0, [0.0, 20.0, 0.0], [0.0, 1.0, 0.0], 0.1);
        let mut s = RestScratch::default();
        let mut sleep = vec![1];
        on_still(&b, &c, &mut sleep, None, &mut s);
        assert!(sleep.is_empty());
        let mut sleep = vec![0, 1];
        on_still(&b, &c, &mut sleep, None, &mut s);
        assert_eq!(sleep, vec![0, 1]);
    }

    #[test]
    fn balanced_over_its_supports() {
        let b = boxes(&[[0.0, 10.0, 0.0]]);
        let (mut far, mut out) = (Vec::new(), Vec::new());
        let around = [[-10.0, 0.0, -10.0], [10.0, 0.0, -10.0], [0.0, 0.0, 10.0]];
        balanced(&b, &[0, 0, 0], &around, None, &mut far, &mut out);
        assert_eq!(out, vec![true]);
        let aside = [[20.0, 0.0, -10.0], [30.0, 0.0, -10.0], [25.0, 0.0, 10.0]];
        balanced(&b, &[0, 0, 0], &aside, None, &mut far, &mut out);
        assert_eq!(out, vec![false]);
    }
}
