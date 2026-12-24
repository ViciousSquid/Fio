//! What a body stands on: for each of some bodies, the first (lowest row)
//! whose box is right under its own. Asked of every body in the air at Play
//! start, and of any the step has to tell the floor's from another body's.
//!
//! Python looks through every body for each. Here the pairs whose boxes can
//! touch come from the step's own broad phase ([`body_pairs`]), and only
//! those are looked at: the same body is found, at the cost of the
//! neighbours.

use crate::rigid::pairs::{body_pairs, PairScratch};

/// Two units: how far under itself a body is held up from.
const REACH: f64 = 2.0;
/// The boxes asked with are this much larger, so that what rounding does in
/// the broad phase cannot lose a pair that just touches; each pair found is
/// tested again with the boxes as they are.
const SPARE: f64 = 1.0;

/// Body `row` asks: along `axis` (0, 1, 2), its up being `+axis` if `up`,
/// else `-axis`.
#[derive(Clone, Copy, Debug)]
pub struct Ask {
    pub row: usize,
    pub axis: usize,
    pub up: bool,
}

/// Reused from call to call.
#[derive(Debug, Default)]
pub struct Beneath {
    /// The bodies that ask.
    pub asks: Vec<Ask>,
    /// The answers, one an ask.
    pub on: Vec<Option<usize>>,
    /// The pairs looked at by the last call.
    pub looked: usize,
    lo: Vec<[f64; 3]>,
    hi: Vec<[f64; 3]>,
    asking: Vec<bool>,
    others: Vec<bool>,
    /// Row -> its ask (where `asking`).
    ask_of: Vec<u32>,
    pairs: PairScratch,
    a: Vec<u32>,
    b: Vec<u32>,
}

/// Whether the body in box `other` holds up the one in box `own`.
#[inline]
fn holds(own: ([f64; 3], [f64; 3]), other: ([f64; 3], [f64; 3]), axis: usize, up: bool) -> bool {
    let (mut below, mut above) = own;
    if up {
        below[axis] -= REACH;
    } else {
        above[axis] += REACH;
    }
    (0..3).all(|k| other.0[k] <= above[k] && other.1[k] >= below[k])
        && if up {
            other.1[axis] <= own.0[axis] + REACH
        } else {
            other.0[axis] >= own.1[axis] - REACH
        }
}

impl Beneath {
    /// [`on`](Self::on) for [`asks`](Self::asks) (each row once): the lowest
    /// row of those `solid` says can hold another up, not the body itself.
    /// `lo`, `hi`: every row's box.
    pub fn find(&mut self, lo: &[[f64; 3]], hi: &[[f64; 3]], solid: impl Fn(usize) -> bool) {
        let n = lo.len();
        self.on.clear();
        self.on.resize(self.asks.len(), None);
        self.looked = 0;
        if self.asks.is_empty() {
            return;
        }
        // (A body that is nowhere holds nothing up, and nothing it.)
        let placed = |r: usize| (0..3).all(|k| lo[r][k].is_finite() && hi[r][k].is_finite());
        self.others.clear();
        self.others.extend((0..n).map(|r| placed(r) && solid(r)));
        self.asking.clear();
        self.asking.resize(n, false);
        self.ask_of.resize(n.max(self.ask_of.len()), 0);
        self.lo.clear();
        self.lo.extend_from_slice(lo);
        self.hi.clear();
        self.hi.extend_from_slice(hi);
        for (k, ask) in self.asks.iter().enumerate() {
            let r = ask.row;
            if !placed(r) {
                continue;
            }
            // (Both of a pair must be in `others`.)
            debug_assert!(self.others[r], "what asks is solid itself");
            self.asking[r] = true;
            self.ask_of[r] = k as u32;
            for i in 0..3 {
                self.lo[r][i] -= SPARE;
                self.hi[r][i] += SPARE;
            }
            if ask.up {
                self.lo[r][ask.axis] -= REACH;
            } else {
                self.hi[r][ask.axis] += REACH;
            }
        }
        body_pairs(
            &self.lo,
            &self.hi,
            &self.asking,
            &self.others,
            &mut self.pairs,
            &mut self.a,
            &mut self.b,
        );
        self.looked = self.pairs.looked;
        for (&a, &b) in self.a.iter().zip(&self.b) {
            for (i, o) in [(a as usize, b as usize), (b as usize, a as usize)] {
                if !self.asking[i] {
                    continue;
                }
                let k = self.ask_of[i] as usize;
                let ask = self.asks[k];
                if self.on[k].is_none_or(|was| o < was)
                    && holds((lo[i], hi[i]), (lo[o], hi[o]), ask.axis, ask.up)
                {
                    self.on[k] = Some(o);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A row of numbers that is the same each time (xorshift).
    struct Rng(u64);
    impl Rng {
        fn unit(&mut self) -> f64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 11) as f64 / (1u64 << 53) as f64
        }
        fn within(&mut self, a: f64, b: f64) -> f64 {
            a + (b - a) * self.unit()
        }
    }

    /// What was asked before: every body, for each.
    fn one_by_one(
        asks: &[Ask],
        lo: &[[f64; 3]],
        hi: &[[f64; 3]],
        solid: &[bool],
    ) -> Vec<Option<usize>> {
        let ask = |a: &Ask| {
            (0..lo.len()).find(|&o| {
                solid[o]
                    && o != a.row
                    && holds((lo[a.row], hi[a.row]), (lo[o], hi[o]), a.axis, a.up)
            })
        };
        asks.iter().map(ask).collect()
    }

    /// The same body as by looking at every one: stacks on whole numbers
    /// (faces and edges that just touch), loose heaps, some much larger,
    /// every up, some nowhere, some not solid, few and many asking.
    #[test]
    fn the_same_body_as_by_looking_at_every_one() {
        let mut r = Rng(0x9E37_79B9);
        let mut s = Beneath::default();
        let (mut held, mut free) = (0, 0);
        for case in 0..400 {
            let n = [1, 2, 20, 60, 300, 700][case % 6];
            let far = [0.0, -5000.0, 1e6][case / 6 % 3];
            let room = [60.0, 200.0, 700.0][case % 3];
            let asking = [1.0, 0.4, 0.02][case / 3 % 3];
            let whole = case % 2 == 0;
            let (mut lo, mut hi, mut solid) = (vec![], vec![], vec![]);
            for _ in 0..n {
                let big = r.unit() < 0.02;
                let mut h: [f64; 3] = std::array::from_fn(|_| {
                    if big {
                        r.within(60.0, 500.0)
                    } else {
                        r.within(4.0, 20.0)
                    }
                });
                let mut at: [f64; 3] = std::array::from_fn(|_| far + r.within(-room, room));
                if whole {
                    h = h.map(|v| (v / 8.0).ceil() * 8.0);
                    at = at.map(|v| (v / 8.0).round() * 8.0);
                }
                if r.unit() < 0.01 {
                    at[(r.unit() * 3.0) as usize % 3] = f64::NAN;
                }
                lo.push(std::array::from_fn(|k| at[k] - h[k]));
                hi.push(std::array::from_fn(|k| at[k] + h[k]));
                solid.push(r.unit() < 0.95);
            }
            s.asks.clear();
            for row in 0..n {
                if solid[row] && r.unit() < asking {
                    let (axis, up) = if case % 4 == 3 {
                        ((r.unit() * 3.0) as usize % 3, r.unit() < 0.5)
                    } else {
                        (1, true)
                    };
                    s.asks.push(Ask { row, axis, up });
                }
            }
            s.find(&lo, &hi, |o| solid[o]);
            assert_eq!(
                s.on,
                one_by_one(&s.asks, &lo, &hi, &solid),
                "case {case}, {n} bodies"
            );
            held += s.on.iter().flatten().count();
            free += s.on.iter().filter(|o| o.is_none()).count();
        }
        assert!(held > 1000 && free > 1000, "{held} held up, {free} not");
    }

    /// Bodies hanging in the air, all asking: twenty-five times as many look
    /// at twenty-five times as many others, not at six hundred.
    #[test]
    fn what_is_looked_at_grows_with_the_neighbours() {
        let looked = |n: usize| {
            let side = (n as f64).sqrt().ceil() as usize;
            let at = |r: usize| [(r % side) as f64 * 20.0, 100.0, (r / side) as f64 * 20.0];
            let lo: Vec<[f64; 3]> = (0..n).map(|r| at(r).map(|v| v - 9.5)).collect();
            let hi: Vec<[f64; 3]> = (0..n).map(|r| at(r).map(|v| v + 9.5)).collect();
            let mut s = Beneath::default();
            s.asks.extend((0..n).map(|row| Ask {
                row,
                axis: 1,
                up: true,
            }));
            s.find(&lo, &hi, |_| true);
            assert!(s.on.iter().all(Option::is_none));
            s.looked
        };
        let (few, many) = (looked(200), looked(5000));
        assert!(
            many <= 6 * 5000 && many <= 30 * few,
            "{few} pairs, then {many}"
        );
    }
}
