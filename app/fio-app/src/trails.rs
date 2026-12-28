//! The heat haze of whoever flies (Rust only, owner's idea): what drives a
//! flying monster, or a player who looks like one, pulls space along behind
//! it. Its back half is drawn out over the way it came, the more the faster it
//! is, and springs back when it stops.
//!
//! Only drawn: the simulation knows nothing of it. Each has a tail of a few
//! links that it drags after itself, so that a turn leaves a bend rather than
//! a jet that swings round. How fast one flies is how far it was drawn from
//! where it was before, which may have been a few frames ago.

use crate::effects::HAZE_REACH;

/// Links of a tail, and the points along it that are drawn.
const LINKS: usize = 10;
const POINTS: usize = 6;
/// Its middle and the seed of its waves; its colour and how much of that; its
/// size, how strong it is, how long; then the points of its tail, from the
/// first behind its middle; and which way it looks (x and z, none: always at
/// whoever looks at it).
pub const TRAIL_FLOATS: usize = 12 + 3 * POINTS + 2;
pub type TrailRow = [f32; TRAIL_FLOATS];

type V3 = [f64; 3];

/// In how many seconds a flyer's haze has mostly come to how fast it flies.
const EASE: f64 = 0.16;
/// A flyer slower than the first has none (units a second), one faster than
/// the second all of it.
const SPEEDS: (f64, f64) = (10.0, 70.0);
/// Faster than anybody flies: one that far on was put there.
const FASTEST: f64 = 3000.0;
/// Seconds after which one that has not moved is no longer looked at. (A
/// monster far away moves only every few ticks.)
const PAUSE: f64 = 0.4;
/// How long the tail is, as a part of its size.
const LONG: f64 = 2.3;
/// So many times its size away it is too small to be seen, and is not drawn.
const SEEN: f64 = 16.0;
/// How often its corners are rounded.
const SMOOTH: usize = 8;
/// How straight it is, end to end, when none and when all of it shows.
const FOLDED: (f64, f64) = (0.1, 0.55);
/// How much of the haze what drives a flyer makes; a trail that was given
/// (Haste's) has all of it.
pub const DRIVE: f64 = 0.5;
/// How much of its colour is in the haze. (Before a plain wall bending alone
/// shows nothing.)
const TINT: f32 = 0.34;
/// A colour whose parts differ less than this is a grey: its haze is white.
const GREY: f32 = 0.15;

/// Who flies: a monster's slot and generation, or a player's place.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Who {
    Monster(u32, u32),
    Player(u32),
}

/// Somebody who flies, as drawn now.
#[derive(Clone, Copy, Debug)]
pub struct Flyer {
    pub at: V3,
    pub size: f64,
    /// Which way it looks across the ground, as the picture of it goes.
    pub faces: [f64; 2],
    pub colour: [f32; 3],
    /// How much of the haze they make, 1 all of it.
    pub much: f64,
}

/// One who has moved lately.
#[derive(Clone, Copy, Debug)]
struct Trail {
    who: Who,
    flyer: Flyer,
    /// When it last moved, how long after the time before, and how fast.
    moved: f64,
    after: f64,
    speed: f64,
    /// The speed its haze has come to.
    eased: f64,
    /// What it drags behind it, from its middle on.
    tail: [V3; LINKS],
}

#[derive(Debug, Default)]
pub struct Trails {
    trails: Vec<Trail>,
    clock: f64,
    pub rows: Vec<TrailRow>,
    pub version: u64,
}

fn far(a: V3, b: V3) -> f64 {
    (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f64>().sqrt()
}

/// From `a` towards `b`, `t` of the way.
fn towards(a: V3, b: V3, t: f64) -> V3 {
    std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t)
}

impl Trails {
    /// The haze at `now` of those who fly: `perhaps` anybody who may have
    /// moved since the last frame, `look` how one is now, if it is there and
    /// can fly. `eyes`: who sees it.
    pub fn sync(
        &mut self,
        perhaps: impl Iterator<Item = Who>,
        look: impl Fn(Who) -> Option<Flyer>,
        now: f64,
        eyes: &[V3],
    ) {
        let dt = now - self.clock;
        self.clock = now;
        // Another play, or a saved game: from nothing.
        if !(0.0..1.0).contains(&dt) {
            self.trails.clear();
        }
        for who in perhaps {
            if self.trails.iter().any(|t| t.who == who) {
                continue;
            }
            if let Some(flyer) = look(who) {
                self.trails.push(Trail {
                    who,
                    flyer,
                    moved: now,
                    after: 0.0,
                    speed: 0.0,
                    eased: 0.0,
                    tail: [flyer.at; LINKS],
                });
            }
        }
        let near = 1.0 - (-dt.clamp(0.0, 1.0) / EASE).exp();
        self.trails.retain_mut(|t| {
            let Some(flyer) = look(t.who) else {
                return false;
            };
            let was = std::mem::replace(&mut t.flyer, flyer);
            let passed = now - t.moved;
            if was.at != flyer.at && passed > 0.0 {
                let went = far(flyer.at, was.at) / passed;
                if went < FASTEST {
                    t.speed = went;
                    t.drag();
                } else {
                    // One that was put elsewhere.
                    (t.speed, t.eased, t.tail) = (0.0, 0.0, [flyer.at; LINKS]);
                }
                (t.moved, t.after) = (now, passed.min(PAUSE));
            } else if passed > 1.5 * t.after {
                t.speed = 0.0;
            }
            t.eased += (t.speed - t.eased) * near;
            now - t.moved < PAUSE || t.eased > SPEEDS.0
        });
        let rows: Vec<TrailRow> = self
            .trails
            .iter()
            .filter(|t| {
                let reach = HAZE_REACH.min(SEEN * t.flyer.size);
                eyes.iter().any(|eye| far(*eye, t.flyer.at) < reach)
            })
            .filter_map(|t| t.row())
            .collect();
        if rows != self.rows {
            self.rows = rows;
            self.version += 1;
        }
    }
}

impl Trail {
    /// The tail comes after its flyer: each link no farther from the one
    /// before than it is long. A long way at once is taken in short steps, so
    /// that the bend is the same however often it moves.
    fn drag(&mut self) {
        let link = self.flyer.size * LONG / (LINKS - 1) as f64;
        let from = self.tail[0];
        let steps = (far(from, self.flyer.at) / (0.25 * link))
            .ceil()
            .clamp(1.0, 64.0);
        for n in 1..=steps as usize {
            self.tail[0] = towards(from, self.flyer.at, n as f64 / steps);
            for i in 1..LINKS {
                let (to, at) = (self.tail[i - 1], self.tail[i]);
                let d = far(to, at);
                if d > link {
                    self.tail[i] = towards(to, at, link / d);
                }
            }
        }
    }

    /// The tail without its corners: whoever turns at once is followed in a
    /// curve.
    fn smooth(&self) -> [V3; LINKS] {
        let mut tail = self.tail;
        for _ in 0..SMOOTH {
            let was = tail;
            for i in 1..LINKS - 1 {
                tail[i] = towards(was[i], towards(was[i - 1], was[i + 1], 0.5), 0.6);
            }
        }
        tail
    }

    fn row(&self) -> Option<TrailRow> {
        let strong = ((self.eased - SPEEDS.0) / (SPEEDS.1 - SPEEDS.0)).min(1.0);
        if strong.is_nan() || strong <= 0.0 {
            return None;
        }
        let f = &self.flyer;
        let tail = self.smooth();
        // As much of the tail as it is fast, and less while it is folded: one
        // that turns back pulls itself in and out again.
        let whole: f64 = tail.windows(2).map(|w| far(w[0], w[1])).sum();
        let straight = far(tail[0], tail[LINKS - 1]) / whole.max(1e-9);
        let open = ((straight - FOLDED.0) / (FOLDED.1 - FOLDED.0)).clamp(0.0, 1.0);
        let open = open * open * (3.0 - 2.0 * open);
        let strong = strong * open;
        let long = whole * strong.sqrt();
        if long < 0.05 * f.size {
            return None;
        }
        let seed = match self.who {
            Who::Monster(slot, _) => slot % 64 + 8,
            Who::Player(place) => place % 8,
        };
        let (low, high) =
            (f.colour.iter()).fold((1.0f32, 0.0f32), |(a, b), &c| (a.min(c), b.max(c)));
        // As bright as that colour goes.
        let [r, g, b] = match high - low < GREY {
            true => [1.0; 3],
            false => f.colour.map(|c| c / high),
        };
        let mut row = [0.0; TRAIL_FLOATS];
        let at = f.at.map(|v| v as f32);
        row[..12].copy_from_slice(&[
            at[0],
            at[1],
            at[2],
            seed as f32,
            r,
            g,
            b,
            TINT,
            f.size as f32,
            (strong * f.much) as f32,
            long as f32,
            0.0,
        ]);
        let (mut link, mut passed) = (0, 0.0);
        for n in 0..POINTS {
            let want = long * (n + 1) as f64 / POINTS as f64;
            let mut piece = far(tail[link], tail[link + 1]);
            while passed + piece < want && link + 2 < LINKS {
                passed += piece;
                link += 1;
                piece = far(tail[link], tail[link + 1]);
            }
            let t = ((want - passed) / piece.max(1e-9)).clamp(0.0, 1.0);
            let p = towards(tail[link], tail[link + 1], t);
            for k in 0..3 {
                row[12 + 3 * n + k] = p[k] as f32;
            }
        }
        row[TRAIL_FLOATS - 2..].copy_from_slice(&f.faces.map(|v| v as f32));
        Some(row)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EYE: [V3; 1] = [[0.0; 3]];
    const WHO: Who = Who::Monster(3, 1);
    const RED: [f32; 3] = [1.0, 0.1, 0.1];

    /// Flies from `at` at `speed` for `seconds`, in frames of `dt`, moving in
    /// every `each`th; its row then, if any.
    fn fly(
        t: &mut Trails,
        at: &mut V3,
        speed: V3,
        seconds: f64,
        (dt, each): (f64, usize),
    ) -> Option<TrailRow> {
        for n in 1..=(seconds / dt).round() as usize {
            if n % each == 0 {
                *at = std::array::from_fn(|k| at[k] + speed[k] * dt * each as f64);
            }
            let flyer = Flyer {
                at: *at,
                size: 100.0,
                faces: [0.0, 1.0],
                colour: RED,
                much: 1.0,
            };
            let now = t.clock + dt;
            t.sync([WHO].into_iter(), |_| Some(flyer), now, &EYE);
        }
        assert!(t.rows.len() < 2);
        t.rows.first().copied()
    }

    #[test]
    fn it_is_behind_who_flies_and_gone_when_it_stops() {
        let (mut t, mut at) = (Trails::default(), [0.0; 3]);
        // Going along +x: its tail is behind it, towards -x.
        let r = fly(&mut t, &mut at, [150.0, 0.0, 0.0], 1.0, (0.01, 1)).unwrap();
        let end = |r: &TrailRow| [r[27], r[28], r[29]].map(f64::from);
        assert!((at[0] - f64::from(r[0])).abs() < 0.1, "{r:?}");
        assert!(
            end(&r)[0] < at[0] - 140.0 && end(&r)[1].abs() < 0.1,
            "{r:?}"
        );
        assert!(r[9] == 1.0 && r[30..] == [0.0, 1.0]);
        // Up: it comes round, and is beneath.
        let r = fly(&mut t, &mut at, [0.0, 150.0, 0.0], 1.0, (0.01, 1)).unwrap();
        assert!(end(&r)[1] < at[1] - 100.0);
        // It stops: some is left for a moment, then none.
        assert!(fly(&mut t, &mut at, [0.0; 3], 0.05, (0.01, 1)).is_some());
        assert!(fly(&mut t, &mut at, [0.0; 3], 1.0, (0.01, 1)).is_none());
        // One that only drifts has none.
        assert!(fly(&mut t, &mut at, [8.0, 0.0, 0.0], 1.0, (0.01, 1)).is_none());
        // Who has not moved for a while is not kept.
        for _ in 0..50 {
            let f = Flyer {
                at,
                size: 100.0,
                faces: [0.0, 1.0],
                colour: RED,
                much: 1.0,
            };
            let now = t.clock + 0.01;
            t.sync([].into_iter(), |_| Some(f), now, &EYE);
        }
        assert!(t.trails.is_empty());
    }

    #[test]
    fn it_is_the_same_however_often_it_is_drawn_or_moved() {
        let of = |frame| {
            let mut at = [0.0; 3];
            let v = [70.0, 30.0, 0.0];
            fly(&mut Trails::default(), &mut at, v, 1.2, frame).unwrap()
        };
        let best = of((0.004, 1));
        for frame in [(0.02, 1), (1.0 / 60.0, 1), (1.0 / 60.0, 2), (1.0 / 60.0, 6)] {
            let r = of(frame);
            for k in 8..TRAIL_FLOATS {
                // (Its tail, from where it is: a frame's way more or less.)
                let from = |r: &TrailRow| if k < 12 { 0.0 } else { r[(k - 12) % 3] };
                let (now, then) = (r[k] - from(&r), best[k] - from(&best));
                assert!(
                    (now - then).abs() < 0.03 * then.abs().max(100.0),
                    "{k} {frame:?}"
                );
            }
        }
    }

    #[test]
    fn a_grey_ones_is_white_and_a_dark_red_ones_is_red() {
        let colour = |colour| {
            let mut t = Trails::default();
            for n in 1..40 {
                let at = [3.0 * f64::from(n), 0.0, 0.0];
                let f = Flyer {
                    at,
                    size: 100.0,
                    faces: [0.0, 1.0],
                    colour,
                    much: 1.0,
                };
                let now = 0.02 * f64::from(n);
                t.sync([WHO].into_iter(), |_| Some(f), now, &EYE);
            }
            t.rows[0][4..8].to_vec()
        };
        assert_eq!(colour([0.2, 0.2, 0.22]), [1.0, 1.0, 1.0, TINT]);
        assert_eq!(colour([0.4, 0.1, 0.0]), [1.0, 0.25, 0.0, TINT]);
    }

    #[test]
    fn far_away_put_elsewhere_dead_or_after_a_load_there_is_none() {
        let mut far = [9000.0, 0.0, 0.0];
        let v = [150.0, 0.0, 0.0];
        assert!(fly(&mut Trails::default(), &mut far, v, 1.0, (0.01, 1)).is_none());
        let (mut t, mut at) = (Trails::default(), [0.0; 3]);
        fly(&mut t, &mut at, [0.0; 3], 0.1, (0.01, 1));
        at[0] += 500.0;
        assert!(fly(&mut t, &mut at, [0.0; 3], 0.1, (0.01, 1)).is_none());
        assert!(fly(&mut t, &mut at, v, 0.5, (0.01, 1)).is_some());
        let again = t.trails.clone();
        let now = t.clock + 0.01;
        t.sync([].into_iter(), |_| None, now, &EYE);
        assert!(t.rows.is_empty() && t.trails.is_empty());
        t.trails = again;
        let f = Some(t.trails[0].flyer);
        t.sync([].into_iter(), |_| f, 0.1, &EYE);
        assert!(t.trails.is_empty(), "the clock went back");
    }
}
