//! What moving brushes do to bodies (Rust only: to Python's bodies a mover
//! is, in every step, a wall that has always stood where it is now).
//!
//! A step is given the movers that moved since the last one and have a body
//! near them ([`Motion`]) and the bodies that rest on them. One that is awake
//! rides ([`Ride`]): it goes with its mover, as the player does. Its velocity
//! is told against the mover, and in the step it has the mover's as well, so
//! it meets walls and other bodies as anything that moves does. One that
//! sleeps ([`Sleeper`]) is carried as it lies: to the others it is a thing
//! that moves as fast as the mover. Every contact with one of the movers is
//! with a surface that moves ([`super::bodies::Contacts::surface`]).
//!
//! With neither, a step does what it did without this module, to the bit.

use fio_geometry::placement::{rotation_matrix, Runtime};
use fio_math::det;

use super::bodies::{add, cross, dot_p, scale, sub, Bodies, Contacts};
use super::{turn, Mat3, Quat, SLOP};
use crate::grid::SpatialGrid;

/// One mover's way between two steps.
#[derive(Clone, Copy, Debug)]
pub struct Motion {
    /// Its row in the grid, which has it where it is now.
    pub row: u32,
    from: [f64; 3],
    to: [f64; 3],
    /// Its turn on the way (`None`: none), and the same as a vector: the
    /// axis, as long as the angle in radians.
    turned: Option<Mat3>,
    pub spin: [f64; 3],
    /// It has gone further than a step can follow: it was put there (by an
    /// input, or after time in which the bodies stood still), and is met as
    /// a thing that stands there.
    pub is_put: bool,
}

fn apply(m: &Mat3, v: [f64; 3]) -> [f64; 3] {
    [dot_p(m[0], v), dot_p(m[1], v), dot_p(m[2], v)]
}

fn apply_back(m: &Mat3, v: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|k| dot_p([m[0][k], m[1][k], m[2][k]], v))
}

impl Motion {
    /// From one placement to another; `None` when they are the same.
    pub fn between(row: u32, from: &Runtime, to: &Runtime) -> Option<Motion> {
        let (a, b) = (
            rotation_matrix(from.axis, from.angle),
            rotation_matrix(to.axis, to.angle),
        );
        let mut m = Motion {
            row,
            from: from.centre,
            to: to.centre,
            turned: None,
            spin: [0.0; 3],
            is_put: false,
        };
        if a != b {
            const NOT: Mat3 = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
            let (a, b) = (a.unwrap_or(NOT), b.unwrap_or(NOT));
            // now @ then.T
            let r: Mat3 = std::array::from_fn(|i| std::array::from_fn(|j| dot_p(b[i], a[j])));
            let axis = [r[2][1] - r[1][2], r[0][2] - r[2][0], r[1][0] - r[0][1]];
            let length = dot_p(axis, axis).sqrt();
            if length > 1e-12 {
                let angle = det::atan2(length, r[0][0] + r[1][1] + r[2][2] - 1.0);
                m.spin = scale(axis, angle / length);
                m.turned = Some(r);
            }
        }
        let still = m.from == m.to && m.turned.is_none();
        let finite = m.from.iter().chain(&m.to).chain(&m.spin);
        (!still && finite.into_iter().all(|v| v.is_finite())).then_some(m)
    }

    /// Where what is fixed to it at `p` before the way is after it.
    pub fn after(&self, p: [f64; 3]) -> [f64; 3] {
        let arm = sub(p, self.from);
        add(self.to, self.turned.map_or(arm, |r| apply(&r, arm)))
    }

    /// Where what is fixed to it at `p` now was before.
    pub fn before(&self, p: [f64; 3]) -> [f64; 3] {
        let arm = sub(p, self.to);
        add(self.from, self.turned.map_or(arm, |r| apply_back(&r, arm)))
    }

    /// [`after`](Self::after) of a point the mover has `left` (1: all) of
    /// its way still to go from.
    pub fn after_part(&self, p: [f64; 3], left: f64) -> [f64; 3] {
        add(p, scale(sub(self.after(p), p), left))
    }

    /// A body's centre and turn, carried the whole way.
    pub fn carried(&self, x: [f64; 3], q: Quat) -> ([f64; 3], Quat) {
        let mut turned = [q];
        turn(&mut turned, &[self.spin], 1.0);
        (self.after(x), turned[0])
    }
}

/// A body that goes with a mover in this step.
#[derive(Clone, Copy, Debug)]
pub struct Ride {
    pub body: u32,
    /// Its mover, in [`Carry::motions`].
    pub motion: u32,
    /// The mover's velocity where the body is, and its spin.
    velocity: [f64; 3],
    spin: [f64; 3],
    /// The body's own with those, before anything was met.
    had: [[f64; 3]; 2],
    on: bool,
}

/// A body that sleeps on a mover, carried from one pose to another.
#[derive(Clone, Copy, Debug)]
pub struct Sleeper {
    pub body: u32,
    pub from: ([f64; 3], Quat),
    pub to: ([f64; 3], Quat),
    velocity: [f64; 3],
    spin: [f64; 3],
    /// Awake when the step began, for some other reason: it moves itself.
    awake: bool,
    /// Its mover was put there ([`Motion::is_put`]): it is there already,
    /// and meets nothing at such a speed.
    put: bool,
}

/// The movers and the riders of one step.
#[derive(Debug, Default)]
pub struct Carry {
    /// By the grid's rows, ascending.
    pub motions: Vec<Motion>,
    /// By body, ascending, each once.
    pub rides: Vec<Ride>,
    /// By body, ascending, none of them in `rides`.
    pub sleepers: Vec<Sleeper>,
    /// Which of a substep's contacts are with which of `motions`.
    met: Vec<(u32, u32)>,
}

/// How far into a substep's step the mover's way is: it is where it is at
/// the end from the first substep on.
#[derive(Clone, Copy, Debug)]
pub struct Part {
    /// The share of the step before the substep.
    pub begun: f64,
    /// And after it.
    pub ahead: f64,
}

impl Carry {
    pub fn clear(&mut self) {
        self.motions.clear();
        self.rides.clear();
        self.sleepers.clear();
    }

    /// No mover near a body moves.
    pub fn is_empty(&self) -> bool {
        self.motions.is_empty()
    }

    pub fn add(&mut self, body: usize, motion: usize) {
        self.rides.push(Ride {
            body: body as u32,
            motion: motion as u32,
            velocity: [0.0; 3],
            spin: [0.0; 3],
            had: [[0.0; 3]; 2],
            on: false,
        });
    }

    /// A body that sleeps goes the way `m`, from where it is.
    pub fn add_sleeper(&mut self, b: &Bodies, body: usize, m: &Motion) {
        let from = (b.position[body], b.orientation[body]);
        self.sleepers.push(Sleeper {
            body: body as u32,
            from,
            to: m.carried(from.0, from.1),
            velocity: [0.0; 3],
            spin: m.spin,
            awake: false,
            put: m.is_put,
        });
    }

    /// Before the bodies move: the riders have their movers' velocity too,
    /// and those that sleep are where they were.
    pub fn board(&mut self, b: &mut Bodies, dt: f64) {
        for r in &mut self.rides {
            let i = r.body as usize;
            r.on = b.movable(i);
            if !r.on {
                continue;
            }
            let m = &self.motions[r.motion as usize];
            let x = b.position[i];
            r.velocity = scale(sub(m.after(x), x), 1.0 / dt);
            r.spin = scale(m.spin, 1.0 / dt);
            b.velocity[i] = add(b.velocity[i], r.velocity);
            b.spin[i] = add(b.spin[i], r.spin);
            r.had = [b.velocity[i], b.spin[i]];
        }
        for s in self.sleepers.iter_mut().filter(|s| !s.put) {
            let i = s.body as usize;
            let way = sub(s.to.0, s.from.0);
            s.velocity = scale(way, 1.0 / dt);
            s.spin = scale(s.spin, 1.0 / dt);
            // It has been put at its end already, turned.
            s.to.0 = b.position[i];
            s.from.0 = sub(s.to.0, way);
            b.position[i] = s.from.0;
            s.awake = b.movable(i);
            if s.awake {
                s.spin = [0.0; 3];
            }
            b.velocity[i] = add(b.velocity[i], s.velocity);
            b.spin[i] = add(b.spin[i], s.spin);
        }
    }

    /// Those that sleep a share of the step further (one that was knocked
    /// awake goes on with them to its end).
    pub fn advance(&self, b: &mut Bodies, share: f64) {
        for s in self.sleepers.iter().filter(|s| !s.awake && !s.put) {
            let x = &mut b.position[s.body as usize];
            *x = add(*x, scale(sub(s.to.0, s.from.0), share));
        }
    }

    /// After the last substep: each rider's velocity told against its mover
    /// again. What held it back (a wall) has taken that much of the mover's
    /// from it, and is not told as a speed of its own.
    pub fn alight(&self, b: &mut Bodies) {
        let own = |now: [f64; 3], had: [f64; 3], mover: [f64; 3]| {
            let all = dot_p(mover, mover);
            let lost = if all > 0.0 {
                // (Its own mover may have slowed it too, to its own speed:
                // only what it is short of that.)
                let short = |of| dot_p(sub(of, now), mover) / all;
                short(had).min(short(mover)).clamp(0.0, 1.0)
            } else {
                0.0
            };
            sub(now, scale(mover, 1.0 - lost))
        };
        for r in self.rides.iter().filter(|r| r.on) {
            let i = r.body as usize;
            b.velocity[i] = own(b.velocity[i], r.had[0], r.velocity);
            b.spin[i] = own(b.spin[i], r.had[1], r.spin);
        }
        for s in self.sleepers.iter().filter(|s| !s.put) {
            let i = s.body as usize;
            if b.awake[i] {
                b.velocity[i] = own(b.velocity[i], s.velocity, s.velocity);
                b.spin[i] = own(b.spin[i], s.spin, s.spin);
            } else {
                (b.velocity[i], b.spin[i]) = ([0.0; 3], [0.0; 3]);
                b.position[i] = s.to.0;
            }
        }
    }

    /// After the last substep, whose contacts are `c`: a body that came down
    /// on a mover in this step has its velocity told against the mover from
    /// now on (it rides in the next, and would have the mover's twice).
    /// `up`: each body's own (`None`: the world's).
    pub fn land(&self, b: &mut Bodies, c: &Contacts, dt: f64, up: Option<&[[f64; 3]]>) {
        let mut last = u32::MAX;
        for &(k, motion) in &self.met {
            let (body, n) = (c.body[k as usize], c.normal[k as usize]);
            let i = body as usize;
            let along = up.map_or(n[1], |u| dot_p(n, u[i]));
            let rides = self.rides.binary_search_by_key(&body, |r| r.body);
            // (A body's contacts with the world follow each other; and one
            // told already has nothing left of the mover's to take.)
            if along <= 0.5 || body == last || rides.is_ok() || !b.movable(i) {
                continue;
            }
            last = body;
            let m = &self.motions[motion as usize];
            let x = b.position[i];
            let under = scale(sub(x, m.before(x)), 1.0 / dt);
            let all = dot_p(under, under);
            if all > 0.0 {
                let has = (dot_p(b.velocity[i], under) / all).clamp(0.0, 1.0);
                b.velocity[i] = sub(b.velocity[i], scale(under, has));
            }
        }
    }

    /// A substep's contacts from here on.
    pub fn meet(&mut self) {
        self.met.clear();
    }

    /// Contact `k` is with the mover `motion`.
    pub fn meets(&mut self, k: usize, motion: u32) {
        self.met.push((k as u32, motion));
    }

    /// The contacts `from` on, of which it is not known what they are with:
    /// with the mover that is just behind the point, if one is.
    pub fn find(&mut self, grid: &SpatialGrid, c: &Contacts, from: usize) {
        let some = if self.is_empty() { c.len() } else { from };
        for k in some..c.len() {
            let behind = sub(c.point[k], scale(c.normal[k], SLOP));
            let on = |m: &Motion| grid.solid_at(m.row, behind);
            if c.other[k] < 0 {
                if let Some(m) = self.motions.iter().position(on) {
                    self.meets(k, m as u32);
                }
            }
        }
    }

    /// Those contacts are with surfaces that move, and as deep as they are
    /// with the mover as far on its way as the substep is.
    pub fn surfaces(&self, b: &Bodies, c: &mut Contacts, dt: f64, part: impl Fn(usize) -> Part) {
        if self.met.is_empty() {
            return;
        }
        c.surface.resize(c.len(), [0.0; 3]);
        for &(k, motion) in &self.met {
            let (k, m) = (k as usize, &self.motions[motion as usize]);
            let (i, p) = (c.body[k] as usize, c.point[k]);
            let ride = self.rides.binary_search_by_key(&(i as u32), |r| r.body);
            let mine = ride.ok().map(|at| &self.rides[at]);
            let v = match mine.filter(|r| r.on && r.motion == motion) {
                Some(r) => add(r.velocity, cross(r.spin, sub(p, b.position[i]))),
                None => scale(sub(p, m.before(p)), 1.0 / dt),
            };
            c.surface[k] = v;
            let ahead = part(i).ahead * dt * dot_p(v, c.normal[k]);
            c.depth[k] = (c.depth[k] - ahead).max(0.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(centre: [f64; 3], axis: [f64; 3], angle: f64) -> Runtime {
        Runtime {
            centre,
            axis,
            angle,
        }
    }

    fn near(a: [f64; 3], b: [f64; 3]) -> bool {
        (0..3).all(|k| (a[k] - b[k]).abs() < 1e-9)
    }

    #[test]
    fn a_way_there_and_back() {
        let up = [0.0, 1.0, 0.0];
        let m = Motion::between(0, &at([1.0, 2.0, 3.0], up, 350.0), &at([5.0; 3], up, 5.0));
        let m = m.unwrap();
        // The short way round, not back through 345 degrees.
        assert!(near(m.spin, [0.0, 15f64.to_radians(), 0.0]), "{:?}", m.spin);
        let p = [11.0, 2.5, -4.0];
        assert!(near(m.before(m.after(p)), p));
        assert!(near(m.after([1.0, 2.0, 3.0]), [5.0; 3]));
        // A body on it turns as a point fixed to it does.
        let (x, q) = m.carried(p, super::super::UNTURNED);
        let ahead = apply(&super::super::qmat(q), [1.0, 0.0, 0.0]);
        assert!(near(add(x, ahead), m.after(add(p, [1.0, 0.0, 0.0]))));
    }

    #[test]
    fn standing_still_is_no_way() {
        let r = at([1.0; 3], [0.0, 1.0, 0.0], 30.0);
        assert!(Motion::between(0, &r, &r).is_none());
        let lost = at([f64::NAN; 3], [0.0, 1.0, 0.0], 30.0);
        assert!(Motion::between(0, &r, &lost).is_none());
    }
}
