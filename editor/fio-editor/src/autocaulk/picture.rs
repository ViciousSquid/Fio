//! The shape of a map for Autocaulk's window, in two colours: the inside, and
//! all that is not. A place is inside when anything over or under it is,
//! whatever brushes there are too. It is drawn cell by cell as they are
//! found, from above, or from the side for a map that is much higher than
//! wide.

use fio_math::{det, DVec3};

/// It is known not to be inside, so far: a brush is there, or the void.
pub const OUTSIDE: u8 = 1;
/// It is inside.
pub const INSIDE: u8 = 2;

/// So many times higher than wide, a map is looked at from the side.
const TOWER: f64 = 1.5;
/// The longer side of the picture, in pixels.
const SIDE: f64 = 1024.0;
/// Beside the map there is this much of the picture's side free.
const RIM: f64 = 0.03;

/// `x0..x1` of row `y`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub y: u16,
    pub x0: u16,
    pub x1: u16,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Picture {
    pub w: usize,
    pub h: usize,
    /// The axes of the map across and down, and whether down is up there.
    across: usize,
    down: usize,
    /// The map's place at the top left corner, and the units a pixel is.
    lo: [f64; 2],
    step: f64,
    pub bits: Vec<u8>,
}

impl Picture {
    /// An empty one of the map between `lo` and `hi`: as wide and as high as
    /// that is.
    pub fn new(lo: DVec3, hi: DVec3) -> Picture {
        let size = hi - lo;
        let (across, down) = match size.y > TOWER * size.x.max(size.z) {
            true if size.z > size.x => (2, 1),
            true => (0, 1),
            false => (0, 2),
        };
        let long = size[across].max(size[down]).max(1.0);
        let rim = long * RIM;
        let (x, y) = (size[across] + 2.0 * rim, size[down] + 2.0 * rim);
        let step = x.max(y) / SIDE;
        let (w, h) = ((x / step).ceil().max(1.0), (y / step).ceil().max(1.0));
        let top = match down {
            1 => -hi.y,
            _ => lo[down],
        };
        Picture {
            w: w as usize,
            h: h as usize,
            across,
            down,
            lo: [lo[across] - rim, top - rim],
            step,
            bits: vec![0; w as usize * h as usize],
        }
    }

    pub fn from_the_side(&self) -> bool {
        self.down == 1
    }

    /// Where a place of the map is in the picture: 0 to 1 across and down.
    pub fn part(&self, p: &DVec3) -> (f64, f64) {
        let (x, y) = self.flat(p);
        (x / self.w.max(1) as f64, y / self.h.max(1) as f64)
    }

    fn flat(&self, p: &DVec3) -> (f64, f64) {
        let y = if self.down == 1 { -p.y } else { p[self.down] };
        ((p[self.across] - self.lo[0]) / self.step, (y - self.lo[1]) / self.step)
    }

    /// Whether the picture has a place as inside: what is over or under it is
    /// all one (from the side, what is before or behind it).
    pub fn inside(&self, p: DVec3) -> bool {
        let (x, y) = self.flat(&p);
        let within = x >= 0.0 && y >= 0.0 && x < self.w as f64 && y < self.h as f64;
        within && self.bits[y as usize * self.w + x as usize] & INSIDE != 0
    }

    /// It to be asked whether the inside is before a face.
    pub fn known(&self) -> Known<'_> {
        let mut sum = Vec::with_capacity((self.w + 1) * self.h);
        for row in self.bits.chunks(self.w) {
            let mut n = 0;
            sum.push(0);
            sum.extend(row.iter().map(|b| {
                n += u32::from(b & INSIDE != 0);
                n
            }));
        }
        Known { of: self, sum }
    }

    /// How much of it is inside, 0..1.
    pub fn share(&self) -> f64 {
        let inside = self.bits.iter().filter(|b| **b & INSIDE != 0).count();
        inside as f64 / self.bits.len().max(1) as f64
    }

    /// It in colours, `w` wide and `h` high: the inside, what is not, the line
    /// between them, `thick` of these pixels wide, and what is not known yet.
    pub fn drawn(&self, [w, h]: [usize; 2], thick: f64, colours: [[u8; 3]; 4]) -> Vec<[u8; 3]> {
        let [inside, outside, line, not_yet] = colours;
        let mut dots: Vec<[u8; 3]> = (self.bits.iter())
            .map(|b| match b {
                b if b & INSIDE != 0 => inside,
                0 => not_yet,
                _ => outside,
            })
            .collect();
        // The line lies about the edges between two pixels.
        let per = [self.w as f64 / w as f64, self.h as f64 / h as f64];
        let far = (thick * per[0].max(per[1]) * 0.5).max(0.5);
        let is = |x: usize, y: usize| self.bits[y * self.w + x] & INSIDE != 0;
        let mut mark = |x: f64, y: f64| {
            let range = |c: f64, most: usize| {
                let first = (c - far).ceil().max(0.0) as usize;
                first..=((c + far).floor().max(0.0) as usize).min(most - 1)
            };
            for j in range(y, self.h) {
                for i in range(x, self.w) {
                    if det::hypot(i as f64 - x, j as f64 - y) <= far {
                        dots[j * self.w + i] = line;
                    }
                }
            }
        };
        for y in 0..self.h {
            for x in 0..self.w {
                let here = is(x, y);
                if x + 1 < self.w && is(x + 1, y) != here {
                    mark(x as f64 + 0.5, y as f64);
                }
                if y + 1 < self.h && is(x, y + 1) != here {
                    mark(x as f64, y as f64 + 0.5);
                }
            }
        }
        // Every pixel shown is the mean of what it covers.
        let parts = |k: usize, i: usize, most: usize| {
            let (a, b) = (i as f64 * per[k], (i + 1) as f64 * per[k]);
            let last = (b.ceil() as usize).min(most);
            (a as usize..last).map(move |p| (p, (b.min(p as f64 + 1.0) - a.max(p as f64)).max(0.0)))
        };
        let rows = fio_par::map_range(h, 16, |y| {
            let one = |x: usize| {
                let (mut sum, mut all) = ([0.0f64; 3], 0.0);
                for (j, b) in parts(1, y, self.h) {
                    for (i, a) in parts(0, x, self.w) {
                        let of = dots[j * self.w + i];
                        (0..3).for_each(|k| sum[k] += of[k] as f64 * a * b);
                        all += a * b;
                    }
                }
                sum.map(|s| (s / all.max(1e-9)).round() as u8)
            };
            (0..w).map(one).collect::<Vec<_>>()
        });
        rows.concat()
    }

    /// The pixels a convex thing with these corners covers.
    pub fn spans(&self, corners: &[DVec3]) -> Vec<Span> {
        let all: Vec<(f64, f64)> = corners.iter().map(|p| self.flat(p)).collect();
        let hull = fio_geometry::convex::convex_hull_2d(&all);
        if hull.len() < 3 {
            return Vec::new();
        }
        let low = hull.iter().map(|p| p.1).fold(f64::MAX, f64::min);
        let high = hull.iter().map(|p| p.1).fold(f64::MIN, f64::max);
        let first = (low - 0.5).ceil().max(0.0) as usize;
        let mut out = Vec::new();
        for y in first..self.h {
            let at = y as f64 + 0.5;
            if at > high {
                break;
            }
            let (mut x0, mut x1) = (f64::MAX, f64::MIN);
            for i in 0..hull.len() {
                let (a, b) = (hull[i], hull[(i + 1) % hull.len()]);
                if (a.1 <= at) != (b.1 <= at) {
                    let x = a.0 + (b.0 - a.0) * (at - a.1) / (b.1 - a.1);
                    (x0, x1) = (x0.min(x), x1.max(x));
                }
            }
            let x0 = (x0 - 0.5).ceil().max(0.0);
            let x1 = (x1 - 0.5).ceil().min(self.w as f64);
            if x0 < x1 {
                out.push(Span {
                    y: y as u16,
                    x0: x0 as u16,
                    x1: x1 as u16,
                });
            }
        }
        out
    }

    /// Mark them: how many were not marked so before.
    pub fn mark(&mut self, spans: &[Span], bit: u8) -> usize {
        let mut new = 0;
        for s in spans {
            let row = s.y as usize * self.w;
            for b in &mut self.bits[row + s.x0 as usize..row + s.x1 as usize] {
                new += usize::from(*b & bit == 0);
                *b |= bit;
            }
        }
        new
    }

    /// All of it is known now: these are inside.
    pub fn redraw(&mut self, inside: Vec<Vec<Span>>) {
        self.bits.fill(OUTSIDE);
        for spans in inside {
            self.mark(&spans, INSIDE);
        }
    }
}

/// What of the inside a picture has before a face.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Before {
    /// None: not over it, not under it, nor right before it.
    Nothing,
    /// There is some, but it may be on another floor.
    Some,
    /// It is right before a wall, all along it.
    Wall,
}

/// A [`Picture`] with how much of each row is inside up to each pixel.
pub struct Known<'a> {
    of: &'a Picture,
    sum: Vec<u32>,
}

impl Known<'_> {
    /// What is before a face with these corners that looks along `n`.
    pub fn before(&self, pts: &[DVec3], n: DVec3) -> Before {
        let p = self.of;
        let ahead = |far: f64| pts.iter().map(|v| *v + n * (far * p.step)).collect::<Vec<_>>();
        // Over it and a little before it, with a pixel all round.
        let both: Vec<DVec3> = pts.iter().copied().chain(ahead(2.0)).collect();
        if self.count(&both, 1.0).0 == 0 {
            return Before::Nothing;
        }
        let along = (n[p.across] * n[p.across] + n[p.down] * n[p.down]).sqrt();
        let (inside, all) = self.count(&ahead(2.0), 0.0);
        match along > 0.7 && inside == all && all > 0 {
            true => Before::Wall,
            false => Before::Some,
        }
    }

    /// How many pixels are inside of those within `rim` of what these corners
    /// cover, and how many there are. (A line covers those it goes through.)
    fn count(&self, pts: &[DVec3], rim: f64) -> (u32, u32) {
        let p = self.of;
        let all: Vec<(f64, f64)> = pts.iter().map(|v| p.flat(v)).collect();
        let hull = fio_geometry::convex::convex_hull_2d(&all);
        let hull = if hull.is_empty() { all } else { hull };
        let low = hull.iter().map(|v| v.1).fold(f64::MAX, f64::min) - rim;
        let high = hull.iter().map(|v| v.1).fold(f64::MIN, f64::max) + rim;
        let (mut inside, mut many) = (0, 0);
        let last = high.floor().min(p.h as f64 - 1.0);
        for y in low.floor().max(0.0) as i64..=last as i64 {
            // The piece of it in this row, and `rim` beyond.
            let (top, end) = (y as f64 - rim, y as f64 + 1.0 + rim);
            let (mut x0, mut x1) = (f64::MAX, f64::MIN);
            for i in 0..hull.len() {
                let (a, b) = (hull[i], hull[(i + 1) % hull.len()]);
                let (a, b) = if a.1 <= b.1 { (a, b) } else { (b, a) };
                if b.1 < top || a.1 > end {
                    continue;
                }
                let at = |y: f64| match b.1 - a.1 > 1e-9 {
                    true => a.0 + (b.0 - a.0) * ((y - a.1) / (b.1 - a.1)).clamp(0.0, 1.0),
                    false => a.0,
                };
                for x in [at(top), at(end)] {
                    (x0, x1) = (x0.min(x), x1.max(x));
                }
                if b.1 - a.1 <= 1e-9 {
                    (x0, x1) = (x0.min(b.0), x1.max(b.0));
                }
            }
            if x0 > x1 {
                continue;
            }
            let w = p.w as f64;
            let a = (x0 - rim).floor().clamp(0.0, w) as usize;
            let b = ((x1 + rim).floor() + 1.0).clamp(0.0, w) as usize;
            if a < b {
                let row = y as usize * (p.w + 1);
                inside += self.sum[row + b] - self.sum[row + a];
                many += (b - a) as u32;
            }
        }
        (inside, many)
    }
}
