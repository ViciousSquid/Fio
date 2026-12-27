//! The long part of Autocaulk's check. From a hidden face that air touches a
//! look goes out as far as it gets, and every place on the way is asked
//! whether somebody can be there: a face that is seen only through two gaps,
//! from the far end of the map, is found so in a few hundred looks, where
//! looks from places picked beforehand need tens of thousands. What is found
//! is looked at once more from that place, with the check's own looks.

use fio_math::{det, DVec3};

use super::cells::Space;
use super::sight::Sight;

/// Numbers between 0 and 1, the same ones for the same start (SplitMix64).
pub struct Dice(pub u64);

impl Dice {
    pub fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
    }

    pub fn way(&mut self) -> DVec3 {
        let (y, a) = (2.0 * self.next() - 1.0, std::f64::consts::TAU * self.next());
        let r = (1.0 - y * y).max(0.0).sqrt();
        DVec3::new(r * det::cos(a), y, r * det::sin(a))
    }
}

/// How many boxes [`Room`] has at the most.
const BOXES: f64 = 1_500_000.0;

/// Where somebody can be, as boxes, to be asked quickly.
pub struct Room<'a> {
    space: &'a Space,
    air: &'a [bool],
    lo: DVec3,
    step: f64,
    n: [usize; 3],
    bits: Vec<bool>,
}

impl Room<'_> {
    /// The cells that are `inside`, and what is `high` over the floor for
    /// who stands at one of the `eyes`, `wide` about them.
    /// (`air`: the cells there is a way to.)
    pub fn of<'a>(space: &'a Space, inside: &[bool], air: &'a [bool], eyes: &[DVec3], wide: f64, high: [f64; 2]) -> Room<'a> {
        let size = space.hi - space.lo;
        let step = (size.x * size.y * size.z / BOXES).cbrt().max(12.0);
        let n = [0, 1, 2].map(|k| (size[k] / step).ceil().max(1.0) as usize);
        let mid = |x: usize, y: usize, z: usize| {
            space.lo + DVec3::new(x as f64 + 0.5, y as f64 + 0.5, z as f64 + 0.5) * step
        };
        let mut bits: Vec<bool> = fio_par::map_range(n[0], 2, |x| {
            let row = (0..n[1]).flat_map(|y| (0..n[2]).map(move |z| (y, z)));
            row.map(|(y, z)| inside[space.at(mid(x, y, z)) as usize]).collect::<Vec<_>>()
        })
        .concat();
        for e in eyes {
            let (a, b) = (*e + DVec3::new(-wide, high[0], -wide), *e + DVec3::new(wide, high[1], wide));
            let r = [0, 1, 2].map(|k| {
                let at = |v: f64| ((v - space.lo[k]) / step).floor().clamp(0.0, n[k] as f64 - 1.0) as usize;
                at(a[k])..=at(b[k])
            });
            for x in r[0].clone() {
                for y in r[1].clone() {
                    for z in r[2].clone() {
                        let i = (x * n[1] + y) * n[2] + z;
                        bits[i] = true;
                    }
                }
            }
        }
        Room { space, air, lo: space.lo, step, n, bits }
    }

    fn has(&self, p: DVec3) -> bool {
        let at = (p - self.lo) / self.step;
        let ok = (0..3).all(|k| at[k] >= 0.0 && at[k] < self.n[k] as f64);
        // (A box may lie in a wall, too.)
        ok && self.bits[(at.x as usize * self.n[1] + at.y as usize) * self.n[2] + at.z as usize]
            && self.air[self.space.at(p) as usize]
    }

    /// How far a look in `dir` from `o` stays within the boxes.
    fn within(&self, o: DVec3, dir: DVec3) -> f64 {
        (0..3).fold(f64::MAX, |far, k| {
            let end = if dir[k] > 0.0 { self.lo[k] + self.n[k] as f64 * self.step } else { self.lo[k] };
            if dir[k].abs() < 1e-12 { far } else { far.min((end - o[k]) / dir[k]) }
        })
    }
}

/// A place anywhere on a face.
fn anywhere(pts: &[DVec3], dice: &mut Dice) -> DVec3 {
    let size = |i: usize| (pts[i] - pts[0]).cross(pts[i + 1] - pts[0]).length();
    let all: f64 = (1..pts.len() - 1).map(size).sum();
    let mut at = dice.next() * all;
    let mut i = 1;
    while i + 2 < pts.len() && at > size(i) {
        at -= size(i);
        i += 1;
    }
    let (mut a, mut b) = (dice.next(), dice.next());
    if a + b > 1.0 {
        (a, b) = (1.0 - a, 1.0 - b);
    }
    pts[0] + (pts[i] - pts[0]) * a + (pts[i + 1] - pts[0]) * b
}

/// A place on a face, or in an opening: every other one near its border. What
/// is seen of a face that hardly is begins there, and a look through a slit
/// goes along one.
fn likely(pts: &[DVec3], dice: &mut Dice) -> DVec3 {
    let p = anywhere(pts, dice);
    if dice.next() < 0.5 {
        return p;
    }
    let i = ((dice.next() * pts.len() as f64) as usize).min(pts.len() - 1);
    let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
    let near = |v: f64| v * v * v;
    // (Near one of its corners, half of the time.)
    let along = if dice.next() < 0.5 { near(dice.next()) } else { dice.next() };
    let (a, b) = if dice.next() < 0.5 { (a, b) } else { (b, a) };
    (a + (b - a) * along).lerp(p, near(dice.next()).max(1e-4))
}

/// Somebody at a place, or anywhere so far about it and so high over it.
#[derive(Clone, Copy)]
pub struct Stood {
    pub at: DVec3,
    pub wide: f64,
    pub high: f64,
}

impl Stood {
    fn top(&self) -> DVec3 {
        self.at + DVec3::new(0.0, self.high, 0.0)
    }
}

/// Up to `looks` looks from a face (`out` is its normal): toward the
/// `places`, toward the openings the void is seen through (`holes`: their
/// corners), and anywhere. The first that meets somebody who sees a hidden
/// face, from there; and how many looks it took. `solid`: every brush whole,
/// `sight`: the map as it is drawn.
#[allow(clippy::too_many_arguments)]
pub fn from_a_face(
    pts: &[DVec3],
    out: DVec3,
    room: &Room,
    solid: &Sight,
    sight: &Sight,
    places: &[Stood],
    holes: &[&[DVec3]],
    looks: usize,
    dice: &mut Dice,
) -> (Option<(DVec3, DVec3)>, usize) {
    // Only who is before a face sees it: over the top of a wall that may be
    // the few who stand on something high.
    let d = pts[0].dot(out) + 0.02;
    let before = |s: &Stood| s.top().dot(out) > d || s.at.dot(out) > d || s.wide > 0.0 && s.at.dot(out) + s.wide > d;
    let places: Vec<&Stood> = places.iter().filter(|s| before(s)).collect();
    for n in 0..looks {
        let from = likely(pts, dice) + out * 0.02;
        let one = |list: usize, dice: &mut Dice| (dice.next() * list as f64) as usize;
        let to = match n % 5 {
            0 | 1 if !holes.is_empty() => {
                let hole = one(holes.len(), dice);
                likely(holes[hole], dice)
            }
            0..=3 if !places.is_empty() => {
                let s = places[one(places.len(), dice)];
                let to = |dice: &mut Dice| {
                    let mut aside = || (2.0 * dice.next() - 1.0) * s.wide;
                    s.at + DVec3::new(aside(), 0.0, aside()) + DVec3::new(0.0, s.high * dice.next(), 0.0)
                };
                // (A few throws for one that is before it.)
                (0..4).map(|_| to(dice)).find(|p| p.dot(out) > d).unwrap_or(s.at)
            }
            _ => from + dice.way(),
        };
        let mut dir = (to - from).normalize_or_zero();
        let toward = dir.dot(out);
        if n % 5 == 4 && toward < 0.0 {
            dir = -dir;
        } else if toward < 1e-4 {
            continue;
        }
        let far = solid.far(from, dir).min(room.within(from, dir)) - 0.5;
        let step = room.step * 0.8;
        let mut t = step * dice.next();
        while t < far {
            let eye = from + dir * t;
            if room.has(eye) && sight.along(eye, -dir).iter().any(Option::is_some) {
                return (Some((eye, -dir)), n + 1);
            }
            // (Once there is somebody it is all the same from further on.)
            t += step;
        }
    }
    (None, looks)
}

/// Those of the openings (each its corners) there is a straight way to from
/// a face: whoever sees it from inside looks through one of them.
pub fn openings_from<'a>(
    pts: &[DVec3],
    out: DVec3,
    openings: &'a [Vec<DVec3>],
    solid: &Sight,
    looks: usize,
    dice: &mut Dice,
) -> Vec<&'a [DVec3]> {
    let d = pts[0].dot(out);
    let mut to = |gap: &&Vec<DVec3>| {
        gap.iter().any(|p| p.dot(out) > d + 0.05)
            && (0..looks).any(|_| {
                let (from, to) = (likely(pts, dice) + out * 0.02, likely(gap, dice));
                let far = from.distance(to);
                let dir = (to - from) / far.max(1e-9);
                dir.dot(out) > 1e-4 && solid.far(from, dir) >= far - 0.02
            })
    };
    openings.iter().filter(|g| to(g)).map(|g| g.as_slice()).collect()
}
