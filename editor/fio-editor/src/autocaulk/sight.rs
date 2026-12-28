//! Autocaulk's own check: looking. Rays from places all over the inside, to
//! every face it has just taken away and in every direction, against the
//! faces of the map as Play draws them. It knows nothing of the cells the
//! faces were chosen by (`cells`), so a mistake there is seen here.

use fio_math::{det, DVec3};

use super::cells::Plane;

/// What a face is to somebody who looks at it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    /// Drawn.
    Drawn,
    /// Taken away now: nobody may see it.
    Gone,
    /// Drawn with nothing before already, on a brush that is drawn otherwise.
    Bare,
    /// Of a brush nothing of which is drawn: an invisible wall.
    Air,
}

#[derive(Clone, Debug)]
pub struct Shape {
    pub sides: Vec<(Plane, Look)>,
    pub lo: DVec3,
    pub hi: DVec3,
    /// What is behind it is not seen. Not so of one that may be away.
    pub stops: bool,
}

/// A side: its shape, and which of its sides.
pub type SideRef = (u32, u32);

/// How much nearer than what is drawn a face must be to be seen. (Two faces
/// that touch are at one distance.)
const NEARER: f64 = 0.1;

struct Box_ {
    lo: DVec3,
    hi: DVec3,
    /// The box beside it (its own first half is the next one), or the shapes
    /// `shapes[at..at + n]` in it.
    at: u32,
    n: u32,
}

pub struct Sight {
    pub shapes: Vec<Shape>,
    order: Vec<u32>,
    boxes: Vec<Box_>,
}

impl Sight {
    pub fn new(shapes: Vec<Shape>) -> Sight {
        let mut s = Sight {
            order: (0..shapes.len() as u32).collect(),
            shapes,
            boxes: Vec::new(),
        };
        let mut order = std::mem::take(&mut s.order);
        if !order.is_empty() {
            s.build(&mut order, 0);
        }
        s.order = order;
        s
    }

    fn build(&mut self, order: &mut [u32], from: u32) {
        let of = |i: u32| &self.shapes[i as usize];
        let (mut lo, mut hi) = (DVec3::splat(f64::MAX), DVec3::splat(f64::MIN));
        for &i in order.iter() {
            (lo, hi) = (lo.min(of(i).lo), hi.max(of(i).hi));
        }
        let me = self.boxes.len();
        let n = order.len();
        self.boxes.push(Box_ {
            lo,
            hi,
            at: from,
            n: n as u32,
        });
        if n <= 3 {
            return;
        }
        let size = hi - lo;
        let k = (0..3).fold(0, |a, b| if size[b] > size[a] { b } else { a });
        let shapes = &self.shapes;
        order.sort_by(|&a, &b| {
            let mid = |i: u32| shapes[i as usize].lo[k] + shapes[i as usize].hi[k];
            mid(a).total_cmp(&mid(b)).then(a.cmp(&b))
        });
        let (a, b) = order.split_at_mut(n / 2);
        self.build(a, from);
        let second = self.boxes.len() as u32;
        self.build(b, from + (n / 2) as u32);
        (self.boxes[me].at, self.boxes[me].n) = (second, 0);
    }

    /// The nearest face that is seen along a ray though nothing is drawn
    /// there: one that is [`Look::Gone`], or one that is [`Look::Bare`].
    pub fn along(&self, o: DVec3, dir: DVec3) -> [Option<SideRef>; 2] {
        self.look(o, dir).1
    }

    /// How far it is to what is drawn.
    pub fn far(&self, o: DVec3, dir: DVec3) -> f64 {
        self.look(o, dir).0
    }

    fn look(&self, o: DVec3, dir: DVec3) -> (f64, [Option<SideRef>; 2]) {
        let (drawn, seen, _) = self.all(o, dir);
        (drawn, seen)
    }

    /// How far it is to the nearest face that is drawn, and which way that
    /// faces.
    pub fn face(&self, o: DVec3, dir: DVec3) -> Option<(f64, DVec3)> {
        let (drawn, _, by) = self.all(o, dir);
        by.map(|(s, side)| (drawn, self.shapes[s as usize].sides[side as usize].0.n))
    }

    fn all(&self, o: DVec3, dir: DVec3) -> (f64, [Option<SideRef>; 2], Option<SideRef>) {
        let mut drawn = f64::MAX;
        let mut by = None;
        let mut seen: (f64, [Option<SideRef>; 2]) = (f64::MAX, [None; 2]);
        let inv = [1.0 / dir.x, 1.0 / dir.y, 1.0 / dir.z];
        // Where a ray comes into a box, if it does before `far`.
        let enters = |b: &Box_, far: f64| {
            let (mut t0, mut t1) = (0.0f64, far);
            for k in 0..3 {
                let (a, b) = ((b.lo[k] - o[k]) * inv[k], (b.hi[k] - o[k]) * inv[k]);
                // (A ray along a side of the box: no number, and no limit.)
                t0 = t0.max(a.min(b));
                t1 = t1.min(a.max(b));
            }
            (t0 <= t1 + 1e-9).then_some(t0)
        };
        let mut todo = [(0u32, 0.0f64); 64];
        let mut n = usize::from(!self.boxes.is_empty());
        while n > 0 {
            n -= 1;
            let (i, t) = todo[n];
            if t > drawn {
                continue;
            }
            let b = &self.boxes[i as usize];
            if b.n == 0 {
                // The nearer of its halves first: what is drawn there ends
                // the look.
                let halves = [i + 1, b.at].map(|i| (i, enters(&self.boxes[i as usize], drawn)));
                let mut push = |(i, t): (u32, Option<f64>)| {
                    if let Some(t) = t {
                        todo[n] = (i, t);
                        n += 1;
                    }
                };
                let [a, b] = halves;
                match a.1 > b.1 {
                    true => [a, b].map(&mut push),
                    false => [b, a].map(&mut push),
                };
                continue;
            }
            for &s in &self.order[b.at as usize..(b.at + b.n) as usize] {
                let shape = &self.shapes[s as usize];
                let Some((t, side, whole)) = shape.met(o, dir) else {
                    continue;
                };
                let who = Some((s, side));
                // (No look slips between two walls that touch, past the very edge
                // of the one, to the side of the other.)
                if shape.stops && t < drawn && (!whole || shape.sides[side as usize].1 == Look::Drawn) {
                    by = who;
                }
                if !whole {
                    drawn = if shape.stops { drawn.min(t) } else { drawn };
                    continue;
                }
                match shape.sides[side as usize].1 {
                    Look::Drawn if shape.stops => drawn = drawn.min(t),
                    Look::Drawn => {}
                    Look::Gone if t < seen.0 => seen = (t, [who, None]),
                    Look::Bare if t < seen.0 => seen = (t, [None, who]),
                    _ => {}
                }
            }
        }
        (drawn, if seen.0 < drawn - NEARER { seen.1 } else { [None; 2] }, by)
    }

    /// Whether a box fits there.
    pub fn free(&self, lo: DVec3, hi: DVec3) -> bool {
        let apart = |a: DVec3, b: DVec3| (0..3).any(|k| a[k] >= hi[k] || b[k] <= lo[k]);
        let (c, h) = ((lo + hi) * 0.5, (hi - lo) * 0.5);
        let mut todo: Vec<u32> = Vec::with_capacity(32);
        if !self.boxes.is_empty() {
            todo.push(0);
        }
        while let Some(i) = todo.pop() {
            let b = &self.boxes[i as usize];
            if apart(b.lo, b.hi) {
                continue;
            }
            if b.n == 0 {
                todo.extend([i + 1, b.at]);
                continue;
            }
            for &s in &self.order[b.at as usize..(b.at + b.n) as usize] {
                let shape = &self.shapes[s as usize];
                let mut sides = shape.sides.iter().map(|s| &s.0);
                if !apart(shape.lo, shape.hi) && !sides.any(|p| p.off(c) >= p.n.abs().dot(h)) {
                    return false;
                }
            }
        }
        true
    }
}

impl Shape {
    /// Where a ray comes into it, by which side, and whether it does more than
    /// graze an edge.
    fn met(&self, o: DVec3, dir: DVec3) -> Option<(f64, u32, bool)> {
        let (mut from, mut to, mut side) = (0.0, f64::MAX, None);
        for (i, (p, _)) in self.sides.iter().enumerate() {
            let (toward, off) = (p.n.dot(dir), p.off(o));
            if toward.abs() < 1e-12 {
                if off > 0.0 {
                    return None;
                }
                continue;
            }
            let t = -off / toward;
            if toward < 0.0 {
                // (Who stands right at a side looks at it, not into it.)
                if t > from || (side.is_none() && t >= -1e-9) {
                    (from, side) = (t, Some(i as u32));
                }
            } else {
                to = to.min(t);
            }
            if from > to + 1e-6 {
                return None;
            }
        }
        side.map(|s| (from, s, from <= to - 1e-4))
    }
}

/// `n` directions all round, evenly.
pub fn all_round(n: usize) -> Vec<DVec3> {
    let golden = std::f64::consts::PI * (3.0 - 5f64.sqrt());
    (0..n)
        .map(|i| {
            let y = 1.0 - (2 * i + 1) as f64 / n as f64;
            let (r, a) = ((1.0 - y * y).sqrt(), golden * i as f64);
            DVec3::new(r * det::cos(a), y, r * det::sin(a))
        })
        .collect()
}
