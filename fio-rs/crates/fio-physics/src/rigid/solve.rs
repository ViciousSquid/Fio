//! Contact impulses and separation.
//!
//! Python reference: `engine/physics/rigid.py` -- `_closing`, `_share`,
//! `_alongs`, `_stacked`, `_solve` / `_solve_small` / `_solve_world`,
//! `_separate` / `_separate_small`, `_level`.
//!
//! Doom 3 (dhewm3) resolves one collision at a time
//! (`idPhysics_RigidBody::CollisionImpulse`: stop or bounce the point by
//! the restitution) and then applies each contact's friction in isolation
//! (`ContactFriction`); Soma solves all of a substep's contacts together
//! -- normal impulse, restitution above [`BOUNCE_MIN`], friction clamped
//! to the friction cone -- in [`ITERATIONS`] Jacobi passes, each contact's
//! push scaled by its bodies' contact count ([`share`]). Where they
//! differ, Python is followed.
//!
//! Python has two paths for each of `_solve` and `_separate`: a scalar loop
//! under [`SOLVE_VECTOR_FROM`] / [`SEPARATE_VECTOR_FROM`] contacts and
//! NumPy from there. They are the same algorithm (Jacobi passes, each body's
//! changes summed in contact order) but **not** the same to the bit, so
//! both are here, as one code path with a `VECTOR` switch, dispatched on the
//! contact count as Python does. Where they differ:
//!
//! * sums of three products: the loop's left to right, NumPy's einsum
//!   `(p0 + p2) + p1` ([`super::bodies`]);
//! * square roots: the loop's `x ** 0.5` is libm `pow(x, 0.5)` (which is
//!   not always `sqrt(x)`), NumPy's `np.sqrt` / `np.linalg.norm` is `sqrt`;
//! * the share `1 / most ** 0.75`: the loop's libm `pow`, NumPy's own
//!   AVX-512 `power` kernel, which differs from libm for some counts
//!   ([`NUMPY_POW_075`], measured; beyond its last entry libm is used);
//! * `_separate`'s move: the loop's `excess * ((0.8 * share) / total)`,
//!   NumPy's `((0.8 * excess) * share) / total`;
//! * NumPy adds every body's (zero) change to every body, turning a `-0.0`
//!   velocity, spin or position component into `+0.0`.
//!
//! `_solve_world` (the loop when every contact is with the world) is the
//! loop's arithmetic written out; it is not separate here.

use super::bodies::{cross, dot_c, dot_p, dot_s, radius, sub, Bodies, Contacts};
use super::{turn, Mat3, Quat, SPHERE};
use fio_math::det;

/// `ITERATIONS`.
pub const ITERATIONS: usize = 20;
/// `SLOP`.
pub const SLOP: f64 = 0.5;
/// `SEPARATION`.
pub const SEPARATION: f64 = 0.8;
/// `BOUNCE_MIN`.
pub const BOUNCE_MIN: f64 = 60.0;
/// `STACK_SCALE`.
pub const STACK_SCALE: f64 = 0.2;
/// `SEPARATION_PASSES`.
pub const SEPARATION_PASSES: usize = 4;
/// `SHARE_POWER`.
pub const SHARE_POWER: f64 = 0.75;
/// `BALL_GRIP`.
pub const BALL_GRIP: f64 = 0.1;
/// `LEVEL`.
pub const LEVEL: f64 = 0.5;
/// `SOLVE_VECTOR_FROM`.
pub const SOLVE_VECTOR_FROM: usize = 80;
/// `SEPARATE_VECTOR_FROM`.
pub const SEPARATE_VECTOR_FROM: usize = 56;

/// `np.maximum(n, 1) ** 0.75` where NumPy's AVX-512 `power` differs from
/// libm's `pow(n, 0.75)`, for `n` up to 1024 (measured with NumPy 2.5 on
/// an AVX-512 machine: `diff/python/emit_rigid_solver_fixtures.py` checks
/// this table against the NumPy it runs).
pub const NUMPY_POW_075: [(u32, u64); 54] = [
    (10, 0x40167e600b234625),
    (26, 0x4027073829f09824),
    (49, 0x4032852fb49899cc),
    (55, 0x40343241569f74bc),
    (83, 0x403b7f9be3f59475),
    (84, 0x403bbf1fe2792414),
    (85, 0x403bfe738e824b18),
    (93, 0x403df296c2f84ae1),
    (155, 0x4045f6e10aae3364),
    (160, 0x40467e600b234625),
    (175, 0x40480eb13a4da33e),
    (178, 0x40485db4fe42e9f6),
    (179, 0x404877f897ac04f1),
    (189, 0x40497ca2f31ccc67),
    (238, 0x404e4c1657cdf539),
    (312, 0x40528f1e7edffd6c),
    (350, 0x40543ad28090e908),
    (360, 0x4054a967c48a2a47),
    (371, 0x40552229e84c1942),
    (387, 0x4055d03a8d436b87),
    (407, 0x4056a74d8082df91),
    (416, 0x4057073829f09824),
    (459, 0x4058ca9377aa769f),
    (468, 0x405927ae5f207238),
    (469, 0x405931ff96486a42),
    (476, 0x40597a10e494b9f4),
    (483, 0x4059c1de7e014a23),
    (494, 0x405a322dffcd4576),
    (507, 0x405ab61b994a0bc3),
    (515, 0x405b06dfa35edf30),
    (518, 0x405b2514685f0752),
    (536, 0x405bd968db2fd149),
    (554, 0x405c8c3b4568b3d5),
    (570, 0x405d29f7c55cad31),
    (598, 0x405e3b5fdef50391),
    (621, 0x405f1991b6f22a9d),
    (622, 0x405f232ec477843a),
    (639, 0x405fc606f33796a1),
    (727, 0x4061803c238ba883),
    (738, 0x4061b2fb28bba81c),
    (753, 0x4061f7e07d3def16),
    (770, 0x4062458ba6ef6909),
    (772, 0x40624ea797f3c116),
    (784, 0x4062852fb49899cc),
    (792, 0x4062a96cc32ca5dc),
    (863, 0x4063e729b4f6ee7a),
    (880, 0x40643241569f74bc),
    (915, 0x4064cbba2e6491fc),
    (926, 0x4064fba8045cc6be),
    (930, 0x40650d0cb9db14d8),
    (957, 0x406581f89d71e0f5),
    (991, 0x4066140a37013cc3),
    (995, 0x406625243269c7f0),
    (1012, 0x40666da1d28cfb2c),
];

/// libm `pow(x, y)`, never folded into `sqrt` or anything else.
#[inline]
fn pow(x: f64, y: f64) -> f64 {
    det::powf(x, std::hint::black_box(y))
}

/// `1 / max(most, 1) ** SHARE_POWER`: the loop's (libm) or NumPy's.
#[inline]
pub fn share<const VECTOR: bool>(most: u32) -> f64 {
    let most = most.max(1);
    if VECTOR {
        if let Ok(k) = NUMPY_POW_075.binary_search_by_key(&most, |e| e.0) {
            return 1.0 / f64::from_bits(NUMPY_POW_075[k].1);
        }
    }
    1.0 / pow(most as f64, SHARE_POWER)
}

/// How each contact's normal lies along its bodies' ups (`_alongs`).
#[derive(Debug, Clone, Copy)]
pub enum Along<'a> {
    /// None: the normal's y for both.
    World,
    /// One column: the same for both.
    One(&'a [f64]),
    /// Two columns: along the body's own up, along the other's.
    Two(&'a [[f64; 2]]),
}

impl Along<'_> {
    /// `_alongs` for contact `c`: `(own, other's)`.
    #[inline]
    pub fn at(&self, c: usize, normal: [f64; 3]) -> (f64, f64) {
        match self {
            Along::World => (normal[1], normal[1]),
            Along::One(a) => (a[c], a[c]),
            Along::Two(a) => (a[c][0], a[c][1]),
        }
    }
}

/// `_stacked` for one contact: the inverse-mass scales `(a, b)`.
#[inline]
pub fn stacked(has_b: bool, ny: f64, nb: f64, ball_a: bool, ball_b: bool) -> (f64, f64) {
    (
        if has_b && nb < -0.5 && !ball_a {
            STACK_SCALE
        } else {
            1.0
        },
        if has_b && ny > 0.5 && !ball_b {
            STACK_SCALE
        } else {
            1.0
        },
    )
}

/// `_closing`: each contact's normal speed of its point on `body` against
/// `other` (negative: closing), NumPy's sums, into `out`.
pub fn closing(
    b: &Bodies,
    body: &[u32],
    other: &[i32],
    point: &[[f64; 3]],
    normal: &[[f64; 3]],
    out: &mut Vec<f64>,
) {
    out.clear();
    for k in 0..body.len() {
        let a = body[k] as usize;
        let p = point[k];
        let va = add3(b.velocity[a], cross(b.spin[a], sub(p, b.position[a])));
        let vb = if other[k] >= 0 {
            let o = other[k] as usize;
            add3(b.velocity[o], cross(b.spin[o], sub(p, b.position[o])))
        } else {
            [0.0; 3]
        };
        out.push(dot_c(sub(va, vb), normal[k]));
    }
}

#[inline]
fn add3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

/// `_inv_inertia_apply` for one body: the loop's sums or NumPy's.
#[inline]
fn inv_inertia_apply<const VECTOR: bool>(m: &Mat3, inv: [f64; 3], v: [f64; 3]) -> [f64; 3] {
    let first = if VECTOR { dot_s } else { dot_p };
    let second = if VECTOR { dot_c } else { dot_p };
    let col = |i: usize| [m[0][i], m[1][i], m[2][i]];
    let local = [
        first(col(0), v) * inv[0],
        first(col(1), v) * inv[1],
        first(col(2), v) * inv[2],
    ];
    [
        second(m[0], local),
        second(m[1], local),
        second(m[2], local),
    ]
}

/// One contact's constants for the passes.
#[derive(Debug, Clone, Copy, Default)]
struct Row {
    /// Its bodies' slots (`NONE`: the world).
    a: u32,
    b: u32,
    /// Where each is among the part's own (`NONE`: another part's, or the
    /// world).
    own_a: u32,
    own_b: u32,
    ra: [f64; 3],
    rb: [f64; 3],
    n: [f64; 3],
    t1: [f64; 3],
    t2: [f64; 3],
    sa: [[f64; 3]; 3],
    sb: [[f64; 3]; 3],
    k: [f64; 3],
    /// The surface's velocity, where the world moves.
    under: [f64; 3],
    ima: f64,
    imb: f64,
    mu: f64,
    target: f64,
}

/// No body.
const NONE: u32 = u32::MAX;
/// Contacts from which the solve is shared between cores.
const SOLVE_PARALLEL_FROM: usize = 512;
/// Contacts a part holds at least.
const CONTACTS_A_PART: usize = 256;

/// The bodies one core solves for, and every contact on any of them. A
/// contact between two parts' bodies is worked out by both (from the same
/// velocities, so to the same bits), and each adds it to its own body: a
/// pass then needs the parts to meet once, to show each other the new
/// velocities.
#[derive(Debug, Default)]
struct Part {
    /// The slots of its bodies.
    slots: Vec<u32>,
    /// Contacts, ascending: each body sums its own in contact order.
    contacts: Vec<u32>,
    rows: Vec<Row>,
    /// Per contact: its closing speed before the impulses.
    speed: Vec<f64>,
    jn: Vec<[f64; 3]>,
    /// Per own body: dv from `a`, dw from `a`, dv from `b`, dw from `b`.
    acc: Vec<[[f64; 3]; 4]>,
    /// Per own body: its velocity and spin after the pass.
    next: Vec<[[f64; 3]; 2]>,
}

/// Reusable buffers of [`solve`] and [`separate`].
#[derive(Debug, Default)]
pub struct SolveScratch {
    /// Per body: its slot among the touched (`u32::MAX`: none).
    slot: Vec<u32>,
    /// The touched bodies, ascending.
    rows: Vec<u32>,
    touching: Vec<u32>,
    parts: Vec<Part>,
    /// Per slot: velocity and spin, as every part reads them in a pass.
    moving: Vec<[[f64; 3]; 2]>,
    /// Per slot: its part, and where it is in it.
    home: Vec<(u32, u32)>,
    by_place: Vec<(f64, u32)>,
    /// [`share`] by contact count, each worked out once.
    shares: Vec<f64>,
    // separate
    /// Per slot: move from `a`, -, move from `b`, -.
    acc: Vec<[[f64; 3]; 4]>,
    ia: Vec<f64>,
    ib: Vec<f64>,
    mv: Vec<f64>,
    shift: Vec<[f64; 3]>,
    excess: Vec<f64>,
    held: Vec<(u32, [f64; 3], [f64; 3], f64)>,
    many: Vec<u32>,
    total: Vec<f64>,
    angle: Vec<[f64; 3]>,
    turned: Vec<u32>,
    turn_q: Vec<Quat>,
    turn_w: Vec<[f64; 3]>,
}

impl SolveScratch {
    /// Slot the bodies of the contacts; count each body's contacts.
    fn slot_bodies(&mut self, n_bodies: usize, body: &[u32], other: &[i32]) {
        if self.slot.len() < n_bodies {
            self.slot.resize(n_bodies, u32::MAX);
        }
        for &r in &self.rows {
            self.slot[r as usize] = u32::MAX;
        }
        self.rows.clear();
        let other_of = |k: usize| other.get(k).copied().unwrap_or(-1);
        for (k, &a) in body.iter().enumerate() {
            let o = other_of(k);
            for r in [a as i64, o as i64] {
                if r >= 0 && self.slot[r as usize] == u32::MAX {
                    self.slot[r as usize] = 0;
                    self.rows.push(r as u32);
                }
            }
        }
        self.rows.sort_unstable();
        for (k, &r) in self.rows.iter().enumerate() {
            self.slot[r as usize] = k as u32;
        }
        self.touching.clear();
        self.touching.resize(self.rows.len(), 0);
        for (k, &a) in body.iter().enumerate() {
            let o = other_of(k);
            self.touching[self.slot[a as usize] as usize] += 1;
            if o >= 0 {
                self.touching[self.slot[o as usize] as usize] += 1;
            }
        }
    }

    /// [`share`] of every count up to the most a body has.
    fn share_all<const VECTOR: bool>(&mut self) {
        let most = self.touching.iter().copied().max().unwrap_or(0) as usize;
        self.shares.clear();
        self.shares.resize(most + 1, f64::NAN);
        for &t in &self.touching {
            let at = &mut self.shares[t as usize];
            if at.is_nan() {
                *at = share::<VECTOR>(t);
            }
        }
    }

    /// Hand the slots out to `parts` parts, side by side along the axis the
    /// bodies are most spread on (so few contacts lie between two), about
    /// as many contacts each; and each part its contacts.
    fn hand_out(&mut self, parts: usize, b: &Bodies, body: &[u32], other: &[i32]) {
        let size = self.rows.len();
        self.parts.resize_with(parts, Part::default);
        for p in &mut self.parts {
            p.slots.clear();
            p.contacts.clear();
        }
        self.home.clear();
        if parts == 1 {
            self.home.extend((0..size as u32).map(|k| (0, k)));
            self.parts[0].slots.extend(0..size as u32);
            self.parts[0].contacts.extend(0..body.len() as u32);
            return;
        }
        let spread = |k: usize| {
            let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
            for &r in &self.rows {
                let x = b.position[r as usize][k];
                (lo, hi) = (lo.min(x), hi.max(x));
            }
            hi - lo
        };
        let axis = if spread(2) > spread(0) { 2 } else { 0 };
        self.by_place.clear();
        self.by_place.extend(
            self.rows
                .iter()
                .enumerate()
                .map(|(k, &r)| (b.position[r as usize][axis], k as u32)),
        );
        self.by_place
            .sort_unstable_by(|p, q| p.0.total_cmp(&q.0).then(p.1.cmp(&q.1)));
        let total: usize = self.touching.iter().map(|&t| t as usize).sum();
        self.home.resize(size, (0, 0));
        let mut so_far = 0;
        for &(_, k) in &self.by_place {
            let part = (so_far * parts / total.max(1)).min(parts - 1);
            let slots = &mut self.parts[part].slots;
            self.home[k as usize] = (part as u32, slots.len() as u32);
            slots.push(k);
            so_far += self.touching[k as usize] as usize;
        }
        for (k, (&a, &o)) in body.iter().zip(other).enumerate() {
            let pa = self.home[self.slot[a as usize] as usize].0;
            self.parts[pa as usize].contacts.push(k as u32);
            if o >= 0 {
                let po = self.home[self.slot[o as usize] as usize].0;
                if po != pa {
                    self.parts[po as usize].contacts.push(k as u32);
                }
            }
        }
    }

    #[inline]
    fn most(&self, a: u32, o: i32) -> u32 {
        let ta = self.touching[self.slot[a as usize] as usize];
        if o >= 0 {
            ta.max(self.touching[self.slot[o as usize] as usize])
        } else {
            ta
        }
    }
}

/// `_solve(bodies, rotation, body, other, point, normal, along)`: apply the
/// contact impulses to the bodies' velocity and spin; each contact's
/// closing speed before them goes to `c.speed`. `rotation`: `qmat` of every
/// body's orientation.
pub fn solve(
    b: &mut Bodies,
    rotation: &[Mat3],
    c: &mut Contacts,
    along: Along,
    s: &mut SolveScratch,
) {
    if c.len() < SOLVE_VECTOR_FROM {
        solve_with::<false>(b, rotation, c, along, s);
    } else {
        solve_with::<true>(b, rotation, c, along, s);
    }
}

/// [`solve`] by one path: `VECTOR` NumPy's, else the loop's.
pub fn solve_with<const VECTOR: bool>(
    b: &mut Bodies,
    rotation: &[Mat3],
    c: &mut Contacts,
    along: Along,
    s: &mut SolveScratch,
) {
    let count = c.len();
    c.speed.clear();
    c.speed.resize(count, 0.0);
    if count == 0 {
        return;
    }
    s.slot_bodies(b.len(), &c.body, &c.other);
    s.share_all::<VECTOR>();
    let cores = fio_par::team_size();
    let parts = if cores == 1 || count < SOLVE_PARALLEL_FROM {
        1
    } else {
        (count / CONTACTS_A_PART).min(cores)
    };
    s.hand_out(parts, b, &c.body, &c.other);
    s.moving.clear();
    s.moving.extend(
        s.rows
            .iter()
            .map(|&r| [b.velocity[r as usize], b.spin[r as usize]]),
    );
    let mut parts = std::mem::take(&mut s.parts);
    {
        let (b, c, s) = (&*b, &*c, &*s);
        fio_par::for_each_mut(&mut parts, 2, |at, p| {
            prepare::<VECTOR>(at as u32, p, b, rotation, c, along, s);
        });
    }
    for p in &parts {
        // Two parts' contact: the same speed from both.
        for (&k, &v) in p.contacts.iter().zip(&p.speed) {
            c.speed[k as usize] = v;
        }
    }

    // Jacobi passes: every contact from the same velocities, then each
    // body's changes summed in contact order.
    for _ in 0..ITERATIONS {
        let moving = &s.moving;
        fio_par::for_each_mut(&mut parts, 2, |_, p| pass::<VECTOR>(p, moving));
        for p in &parts {
            for (&k, &v) in p.slots.iter().zip(&p.next) {
                s.moving[k as usize] = v;
            }
        }
    }
    s.parts = parts;
    for (&r, m) in s.rows.iter().zip(&s.moving) {
        b.velocity[r as usize] = m[0];
        b.spin[r as usize] = m[1];
    }
    if VECTOR {
        // `v += bincount(...)` adds zero to every other body.
        for (v, w) in b.velocity.iter_mut().zip(b.spin.iter_mut()) {
            for i in 0..3 {
                v[i] += 0.0;
                w[i] += 0.0;
            }
        }
    }
}

/// A part's contacts made ready for the passes: their arms, tangents,
/// masses along each and shares, and their closing speeds.
fn prepare<const VECTOR: bool>(
    at: u32,
    part: &mut Part,
    b: &Bodies,
    rotation: &[Mat3],
    c: &Contacts,
    along: Along,
    s: &SolveScratch,
) {
    let dot: fn([f64; 3], [f64; 3]) -> f64 = if VECTOR { dot_c } else { dot_p };
    let root = |x: f64| if VECTOR { x.sqrt() } else { pow(x, 0.5) };
    let mine = |slot: u32| match s.home.get(slot as usize) {
        Some(&(part, k)) if part == at => k,
        _ => NONE,
    };
    part.rows.clear();
    part.speed.clear();
    for &k in &part.contacts {
        let k = k as usize;
        let a = c.body[k] as usize;
        let ob = c.other[k];
        let has_b = ob >= 0;
        let o = if has_b { ob as usize } else { 0 };
        let n = c.normal[k];
        let p = c.point[k];
        let ball_a = b.kind[a] == SPHERE;
        let ball_b = has_b && b.kind[o] == SPHERE;
        let (ny, nb) = along.at(k, n);
        let (scale_a, scale_b) = stacked(has_b, ny, nb, ball_a, ball_b);
        let ma = if b.movable(a) { scale_a } else { 0.0 };
        let mb = if has_b && b.movable(o) { scale_b } else { 0.0 };
        let ima = b.inv_mass[a] * ma;
        let imb = if has_b { b.inv_mass[o] * mb } else { 0.0 };
        let im = b.inv_moments[a];
        let iia = [im[0] * ma, im[1] * ma, im[2] * ma];
        let iib = if has_b {
            let im = b.inv_moments[o];
            [im[0] * mb, im[1] * mb, im[2] * mb]
        } else {
            [0.0; 3]
        };
        let xa = b.position[a];
        // A ball is met on its surface straight along the normal.
        let ra = if ball_a {
            let r = radius(b.half[a]);
            let on = [xa[0] - n[0] * r, xa[1] - n[1] * r, xa[2] - n[2] * r];
            sub(on, xa)
        } else {
            sub(p, xa)
        };
        let rb = if !has_b {
            [0.0; 3]
        } else if ball_b {
            let (xb, r) = (b.position[o], radius(b.half[o]));
            let on = [xb[0] + n[0] * r, xb[1] + n[1] * r, xb[2] + n[2] * r];
            sub(on, xb)
        } else {
            sub(p, b.position[o])
        };
        let helper = if n[1].abs() < 0.9 {
            [0.0, 1.0, 0.0]
        } else {
            [1.0, 0.0, 0.0]
        };
        let t1 = cross(n, helper);
        // A unit normal gives a tangent at least 0.43 long; a zero one (a
        // degenerate contact that got this far) gives none, and its
        // impulses come out exactly 0 rather than NaN.
        let length = root(t1[0] * t1[0] + t1[1] * t1[1] + t1[2] * t1[2]);
        let length = if length > 0.0 { length } else { 1.0 };
        let t1 = [t1[0] / length, t1[1] / length, t1[2] / length];
        let t2 = cross(n, t1);
        let slot_a = s.slot[a];
        let slot_b = if has_b { s.slot[o] } else { NONE };
        let mut row = Row {
            a: slot_a,
            b: slot_b,
            own_a: mine(slot_a),
            own_b: mine(slot_b),
            ra,
            rb,
            n,
            t1,
            t2,
            ima,
            imb,
            ..Row::default()
        };
        for (i, d) in [n, t1, t2].into_iter().enumerate() {
            let sa = inv_inertia_apply::<VECTOR>(&rotation[a], iia, cross(ra, d));
            let mut kk = ima + imb + dot(cross(sa, ra), d);
            let sb = if has_b {
                let sb = inv_inertia_apply::<VECTOR>(&rotation[o], iib, cross(rb, d));
                kk += dot(cross(sb, rb), d);
                sb
            } else {
                kk += 0.0;
                [0.0; 3]
            };
            row.sa[i] = sa;
            row.sb[i] = sb;
            row.k[i] = if kk > 1e-12 { kk } else { 1e-12 };
        }
        let (mu, e) = if has_b {
            let mut mu = root(b.friction[a] * b.friction[o]);
            if ball_a || ball_b {
                mu *= BALL_GRIP;
            }
            (mu, b.restitution[a].max(b.restitution[o]))
        } else {
            (b.friction[a], b.restitution[a].max(0.0))
        };
        let mut rel = add3(b.velocity[a], cross(b.spin[a], ra));
        if has_b {
            rel = sub(rel, add3(b.velocity[o], cross(b.spin[o], rb)));
        } else if let Some(&under) = c.surface.get(k) {
            row.under = under;
            rel = sub(rel, under);
        }
        let closing = dot(rel, n);
        let sh = s.shares[s.most(a as u32, ob) as usize];
        row.k = [sh / row.k[0], sh / row.k[1], sh / row.k[2]];
        row.mu = mu;
        row.target = if closing < -BOUNCE_MIN {
            -e * closing
        } else {
            0.0
        };
        part.speed.push(closing);
        part.rows.push(row);
    }
    part.jn.clear();
    part.jn.resize(part.rows.len(), [0.0; 3]);
    part.next.clear();
    part.next.resize(part.slots.len(), [[0.0; 3]; 2]);
}

/// One Jacobi pass of a part: its contacts' impulses from the velocities
/// `moving`, and its own bodies' after them into `next`.
fn pass<const VECTOR: bool>(part: &mut Part, moving: &[[[f64; 3]; 2]]) {
    #[inline(always)]
    fn dot<const VECTOR: bool>(a: [f64; 3], b: [f64; 3]) -> f64 {
        if VECTOR {
            dot_c(a, b)
        } else {
            dot_p(a, b)
        }
    }
    part.acc.clear();
    part.acc.resize(part.slots.len(), [[0.0; 3]; 4]);
    for (r, j) in part.rows.iter().zip(&mut part.jn) {
        let [p, q] = moving[r.a as usize];
        let mut x = p[0] + (q[1] * r.ra[2] - q[2] * r.ra[1]);
        let mut y = p[1] + (q[2] * r.ra[0] - q[0] * r.ra[2]);
        let mut z = p[2] + (q[0] * r.ra[1] - q[1] * r.ra[0]);
        if r.b != NONE {
            let [p, q] = moving[r.b as usize];
            x -= p[0] + (q[1] * r.rb[2] - q[2] * r.rb[1]);
            y -= p[1] + (q[2] * r.rb[0] - q[0] * r.rb[2]);
            z -= p[2] + (q[0] * r.rb[1] - q[1] * r.rb[0]);
        } else {
            // (Taking a zero away changes no bit.)
            x -= r.under[0];
            y -= r.under[1];
            z -= r.under[2];
        }
        let rel = [x, y, z];
        let old = j[0];
        let mut new = old + (r.target - dot::<VECTOR>(rel, r.n)) * r.k[0];
        if new < 0.0 {
            new = 0.0;
        }
        let dn = new - old;
        j[0] = new;
        let limit = r.mu * new;
        let clamp = |v: f64| {
            if v < -limit {
                -limit
            } else if v > limit {
                limit
            } else {
                v
            }
        };
        let old = j[1];
        let new = clamp(old - dot::<VECTOR>(rel, r.t1) * r.k[1]);
        let d1 = new - old;
        j[1] = new;
        let old = j[2];
        let new = clamp(old - dot::<VECTOR>(rel, r.t2) * r.k[2]);
        let d2 = new - old;
        j[2] = new;
        let imp = [
            dn * r.n[0] + d1 * r.t1[0] + d2 * r.t2[0],
            dn * r.n[1] + d1 * r.t1[1] + d2 * r.t2[1],
            dn * r.n[2] + d1 * r.t1[2] + d2 * r.t2[2],
        ];
        let turn_of = |sp: &[[f64; 3]; 3], i: usize| dn * sp[0][i] + d1 * sp[1][i] + d2 * sp[2][i];
        if r.own_a != NONE {
            let acc = &mut part.acc[r.own_a as usize];
            for i in 0..3 {
                acc[0][i] += imp[i] * r.ima;
                acc[1][i] += turn_of(&r.sa, i);
            }
        }
        if r.own_b != NONE {
            let acc = &mut part.acc[r.own_b as usize];
            for i in 0..3 {
                acc[2][i] += imp[i] * r.imb;
                acc[3][i] += turn_of(&r.sb, i);
            }
        }
    }
    for ((&k, acc), next) in part.slots.iter().zip(&part.acc).zip(&mut part.next) {
        let [v, w] = moving[k as usize];
        for i in 0..3 {
            next[0][i] = (v[i] + acc[0][i]) - acc[2][i];
            next[1][i] = (w[i] + acc[1][i]) - acc[3][i];
        }
    }
}

/// `_separate(bodies, rotation, body, other, point, normal, depth, along)`:
/// move bodies out of what they are still inside past [`SLOP`] (position
/// only), then turn each a little toward level ([`level`]). `c.depth`
/// becomes each contact's depth left.
pub fn separate(
    b: &mut Bodies,
    rotation: &[Mat3],
    c: &mut Contacts,
    along: Along,
    s: &mut SolveScratch,
) {
    if c.len() < SEPARATE_VECTOR_FROM {
        separate_with::<false>(b, rotation, c, along, s);
    } else {
        separate_with::<true>(b, rotation, c, along, s);
    }
}

/// [`separate`] by one path: `VECTOR` NumPy's, else the loop's.
pub fn separate_with<const VECTOR: bool>(
    b: &mut Bodies,
    rotation: &[Mat3],
    c: &mut Contacts,
    along: Along,
    s: &mut SolveScratch,
) {
    let count = c.len();
    if count == 0 {
        return;
    }
    let dot: fn([f64; 3], [f64; 3]) -> f64 = if VECTOR { dot_c } else { dot_p };
    s.slot_bodies(b.len(), &c.body, &c.other);
    s.share_all::<VECTOR>();
    s.ia.clear();
    s.ib.clear();
    s.mv.clear();
    s.total.clear();
    for k in 0..count {
        let (a, ob, n) = (c.body[k] as usize, c.other[k], c.normal[k]);
        let has_b = ob >= 0;
        let o = if has_b { ob as usize } else { 0 };
        let (ny, nb) = along.at(k, n);
        let ball_b = has_b && b.kind[o] == SPHERE;
        let (scale_a, scale_b) = stacked(has_b, ny, nb, b.kind[a] == SPHERE, ball_b);
        let ia = (if b.movable(a) { b.inv_mass[a] } else { 0.0 }) * scale_a;
        let ib = (if has_b && b.movable(o) {
            b.inv_mass[o]
        } else {
            0.0
        }) * scale_b;
        let total = ia + ib;
        let total = if total > 1e-12 { total } else { 1e-12 };
        let sh = s.shares[s.most(a as u32, ob) as usize];
        s.ia.push(ia);
        s.ib.push(ib);
        // The loop's factor; NumPy's order is applied per pass.
        if VECTOR {
            s.mv.push(sh);
            s.total.push(total);
        } else {
            s.mv.push(SEPARATION * sh / total);
        }
    }
    let size = s.rows.len();
    s.shift.clear();
    s.shift.resize(size, [0.0; 3]);
    let apart = |shift: &[[f64; 3]], slot: &[u32], k: usize| {
        let p = shift[slot[c.body[k] as usize] as usize];
        let ob = c.other[k];
        if ob >= 0 {
            let q = shift[slot[ob as usize] as usize];
            dot(sub(p, q), c.normal[k])
        } else if VECTOR {
            dot(sub(p, [0.0; 3]), c.normal[k])
        } else {
            dot(p, c.normal[k])
        }
    };
    if c.depth.iter().any(|&d| d > SLOP) {
        for _ in 0..SEPARATION_PASSES {
            s.excess.clear();
            for k in 0..count {
                let e = c.depth[k] - apart(&s.shift, &s.slot, k) - SLOP;
                s.excess.push(if 0.0 > e { 0.0 } else { e });
            }
            if !s.excess.iter().any(|&e| e != 0.0) {
                break;
            }
            s.acc.clear();
            s.acc.resize(size, [[0.0; 3]; 4]);
            for k in 0..count {
                let e = s.excess[k];
                if e == 0.0 {
                    continue;
                }
                let n = c.normal[k];
                let m = if VECTOR {
                    SEPARATION * e * s.mv[k] / s.total[k]
                } else {
                    e * s.mv[k]
                };
                let mv = [m * n[0], m * n[1], m * n[2]];
                let acc = &mut s.acc[s.slot[c.body[k] as usize] as usize][0];
                for i in 0..3 {
                    acc[i] += mv[i] * s.ia[k];
                }
                if c.other[k] >= 0 {
                    let acc = &mut s.acc[s.slot[c.other[k] as usize] as usize][2];
                    for i in 0..3 {
                        acc[i] += mv[i] * s.ib[k];
                    }
                }
            }
            for j in 0..size {
                let (p, acc) = (&mut s.shift[j], &s.acc[j]);
                for i in 0..3 {
                    p[i] = (p[i] + acc[0][i]) - acc[2][i];
                }
            }
        }
        if VECTOR {
            // `position += shift`: every body, zero where untouched.
            for x in b.position.iter_mut() {
                for v in x.iter_mut() {
                    *v += 0.0;
                }
            }
        }
        for (j, &row) in s.rows.iter().enumerate() {
            let sh = s.shift[j];
            if VECTOR || sh != [0.0; 3] {
                let x = &mut b.position[row as usize];
                for i in 0..3 {
                    x[i] += sh[i];
                }
            }
        }
    }
    s.excess.clear();
    for k in 0..count {
        s.excess.push(c.depth[k] - apart(&s.shift, &s.slot, k));
    }
    c.depth.copy_from_slice(&s.excess);

    // _level: against what holds it up, the world or the body under it.
    s.held.clear();
    for k in 0..count {
        let (a, ob, n) = (c.body[k], c.other[k], c.normal[k]);
        if (ob < 0 || along.at(k, n).0 > 0.5) && b.movable(a as usize) {
            s.held.push((a, c.point[k], n, c.depth[k]));
        }
    }
    for k in 0..count {
        let (ob, n) = (c.other[k], c.normal[k]);
        if ob >= 0 && along.at(k, n).1 < -0.5 && b.movable(ob as usize) {
            s.held
                .push((ob as u32, c.point[k], [-n[0], -n[1], -n[2]], c.depth[k]));
        }
    }
    level_held::<VECTOR>(b, rotation, s);
}

/// `_level(bodies, rotation, body, point, normal, depth, None)`: each body
/// of the contacts turned a little toward meeting them equally deep.
/// `VECTOR`: NumPy's sums (`_level` itself), else `_separate_small`'s.
pub fn level<const VECTOR: bool>(
    b: &mut Bodies,
    rotation: &[Mat3],
    body: &[u32],
    point: &[[f64; 3]],
    normal: &[[f64; 3]],
    depth: &[f64],
    s: &mut SolveScratch,
) {
    s.held.clear();
    for k in 0..body.len() {
        s.held.push((body[k], point[k], normal[k], depth[k]));
    }
    s.slot_bodies(b.len(), body, &[]);
    level_held::<VECTOR>(b, rotation, s);
}

fn level_held<const VECTOR: bool>(b: &mut Bodies, rotation: &[Mat3], s: &mut SolveScratch) {
    if s.held.len() < 2 {
        return;
    }
    // Every held body is among the slotted ones.
    let size = s.rows.len();
    s.many.clear();
    s.many.resize(size, 0);
    for h in &s.held {
        s.many[s.slot[h.0 as usize] as usize] += 1;
    }
    s.total.clear();
    s.total.resize(size, 0.0);
    s.angle.clear();
    s.angle.resize(size, [0.0; 3]);
    let mut any = false;
    for h in &s.held {
        let j = s.slot[h.0 as usize] as usize;
        if s.many[j] >= 2 {
            s.total[j] += h.3;
            any = true;
        }
    }
    if !any {
        return;
    }
    let dot: fn([f64; 3], [f64; 3]) -> f64 = if VECTOR { dot_c } else { dot_p };
    for &(row, p, n, d) in &s.held {
        let j = s.slot[row as usize] as usize;
        let many = s.many[j];
        if many < 2 {
            continue;
        }
        let row = row as usize;
        let mean = s.total[j] / many.max(1) as f64;
        let arm = sub(p, b.position[row]);
        let turn_ = inv_inertia_apply::<VECTOR>(&rotation[row], b.inv_moments[row], cross(arm, n));
        let k = dot(cross(turn_, arm), n);
        let step = (if k > 1e-9 {
            LEVEL * (d - mean) / k.max(1e-9)
        } else {
            0.0
        }) / many as f64;
        let a = &mut s.angle[j];
        for i in 0..3 {
            a[i] += turn_[i] * step;
        }
    }
    s.turned.clear();
    s.turn_q.clear();
    s.turn_w.clear();
    for (j, &row) in s.rows.iter().enumerate() {
        if s.many[j] >= 2 && s.angle[j] != [0.0; 3] {
            s.turned.push(row);
            s.turn_q.push(b.orientation[row as usize]);
            s.turn_w.push(s.angle[j]);
        }
    }
    if s.turned.is_empty() {
        return;
    }
    turn(&mut s.turn_q, &s.turn_w, 1.0);
    for (&j, &q) in s.turned.iter().zip(&s.turn_q) {
        b.orientation[j as usize] = q;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rigid::{inertia, qmat, BOX, UNTURNED};

    fn one_box(v: [f64; 3]) -> Bodies {
        let m = inertia(BOX, [10.0; 3], 20.0);
        Bodies {
            position: vec![[0.0, 9.5, 0.0]],
            orientation: vec![UNTURNED],
            velocity: vec![v],
            spin: vec![[0.0; 3]],
            still: vec![0.0],
            awake: vec![true],
            kind: vec![BOX],
            half: vec![[10.0; 3]],
            inv_mass: vec![1.0 / 20.0],
            inv_moments: vec![[1.0 / m[0], 1.0 / m[1], 1.0 / m[2]]],
            friction: vec![0.55],
            restitution: vec![0.5],
            falls: vec![true],
            damping: vec![0.08],
            spin_damping: vec![0.6],
            moves: vec![true],
            solid: vec![true],
            fixed: vec![false],
            coarse: vec![false],
            gravity: vec![[f64::NAN; 3]],
            meshes: None,
        }
    }

    fn floor_contacts() -> Contacts {
        let mut c = Contacts::default();
        for (x, z) in [(-10.0, -10.0), (-10.0, 10.0), (10.0, -10.0), (10.0, 10.0)] {
            c.push(0, -1, [x, 0.0, z], [0.0, 1.0, 0.0], 0.5 + 0.5);
        }
        c
    }

    /// A zero normal (a degenerate contact) among good ones: no NaN, no
    /// impulse from it, and the good contacts give exactly what they give
    /// alone (a Rust-only guard; Python divides by zero here).
    #[test]
    fn a_zero_normal_gives_nothing_and_breaks_nothing() {
        let rot = [qmat(UNTURNED)];
        let mut s = SolveScratch::default();
        let mut alone = one_box([0.0, -30.0, 0.0]);
        let mut c = floor_contacts();
        solve(&mut alone, &rot, &mut c, Along::World, &mut s);
        let mut b = one_box([0.0, -30.0, 0.0]);
        let mut c = Contacts::default();
        c.push(0, -1, [0.0, 0.0, 0.0], [0.0; 3], 10.0);
        let mut zero = one_box([0.0, -30.0, 0.0]);
        solve(&mut zero, &rot, &mut c, Along::World, &mut s);
        assert_eq!(
            (zero.velocity[0], zero.spin[0]),
            ([0.0, -30.0, 0.0], [0.0; 3])
        );
        assert_eq!(c.speed, [0.0]);
        // With the floor's four: the shares count it, as they count any
        // contact, but nothing goes NaN.
        let mut c = floor_contacts();
        c.push(0, -1, [0.0, 0.0, 0.0], [0.0; 3], 10.0);
        solve(&mut b, &rot, &mut c, Along::World, &mut s);
        assert!(b.velocity[0]
            .iter()
            .chain(b.spin[0].iter())
            .all(|v| v.is_finite()));
        assert!(
            b.velocity[0][1].abs() < 1.0,
            "{:?} (alone {:?})",
            b.velocity[0],
            alone.velocity[0]
        );
    }

    /// A box landing slowly on four corners stops; landing fast, bounces.
    #[test]
    fn stops_or_bounces() {
        let rot = [qmat(UNTURNED)];
        let mut s = SolveScratch::default();
        let mut b = one_box([0.0, -30.0, 0.0]);
        let mut c = floor_contacts();
        solve(&mut b, &rot, &mut c, Along::World, &mut s);
        assert!(c.speed.iter().all(|&v| v == -30.0));
        // Twenty shared Jacobi passes stop it to within a few hundredths.
        assert!(b.velocity[0][1].abs() < 0.01, "{:?}", b.velocity[0]);
        let mut b = one_box([0.0, -200.0, 0.0]);
        solve(&mut b, &rot, &mut c, Along::World, &mut s);
        assert!(b.velocity[0][1] > 50.0, "{:?}", b.velocity[0]);
    }

    /// Friction all but stops a slow slide; separation lifts the box by its depth
    /// past the slop, a share at a time.
    #[test]
    fn friction_and_separation() {
        let rot = [qmat(UNTURNED)];
        let mut s = SolveScratch::default();
        let mut b = one_box([5.0, -10.0, 0.0]);
        let mut c = floor_contacts();
        solve(&mut b, &rot, &mut c, Along::World, &mut s);
        assert!(
            b.velocity[0][0].abs() < 0.5 && b.velocity[0][0] >= 0.0,
            "{:?}",
            b.velocity[0]
        );
        let y = b.position[0][1];
        separate(&mut b, &rot, &mut c, Along::World, &mut s);
        assert!(b.position[0][1] > y);
        assert!(c.depth.iter().all(|&d| d < 1.0), "{:?}", c.depth);
        // The two paths agree to rounding.
        let mut b2 = one_box([5.0, -10.0, 0.0]);
        let mut c2 = floor_contacts();
        solve_with::<true>(&mut b2, &rot, &mut c2, Along::World, &mut s);
        separate_with::<true>(&mut b2, &rot, &mut c2, Along::World, &mut s);
        assert!((b2.position[0][1] - b.position[0][1]).abs() < 1e-12);
    }

    #[test]
    fn numpy_share_table() {
        assert_eq!(share::<false>(1), 1.0);
        assert_ne!(share::<true>(10), share::<false>(10));
        assert_eq!(share::<true>(11), share::<false>(11));
        assert!(NUMPY_POW_075.windows(2).all(|w| w[0].0 < w[1].0));
    }
}
