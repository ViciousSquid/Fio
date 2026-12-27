//! What is outside for certain: a big ball is rolled round the map, over it
//! and under it, and wherever a part of it gets to is the void. It does not
//! fit through a hole in a wall or a gap under a roof, but it falls into a
//! courtyard. (The cells of [`crate::cells`] cannot say that: open air that
//! is cut into many of them looks narrow in each.)
//!
//! On a grid. A brush fills every box of it that it touches, so a thin wall
//! has no holes in it.

use crate::cells::Plane;
use fio_math::DVec3;

/// How large the ball is: it falls into what is about two of these wide.
pub const RADIUS: f64 = 110.0;
/// The most boxes of the grid, about: for faces, and for floors, where a
/// quarter does and takes a quarter of the time.
pub const MOST: f64 = 3_000_000.0;
pub const QUICK: f64 = 750_000.0;
/// The least a box is wide.
const FINE: f64 = 16.0;

pub struct Ball {
    lo: DVec3,
    step: f64,
    many: [usize; 3],
    full: Vec<bool>,
    reached: Vec<bool>,
}

/// A brush: its sides and the box about it.
pub struct Solid<'a> {
    pub sides: Vec<&'a Plane>,
    pub lo: DVec3,
    pub hi: DVec3,
}

/// How many boxes a corner is deep.
const CORNERS: usize = 2;

/// The boxes that share a side with one.
fn beside([nx, ny, nz]: [usize; 3], i: usize) -> impl Iterator<Item = usize> {
    let (x, z, y) = (i % nx, i / nx % nz, i / nx / nz);
    let all = [
        (x > 0, i.wrapping_sub(1)),
        (x + 1 < nx, i + 1),
        (z > 0, i.wrapping_sub(nx)),
        (z + 1 < nz, i + nx),
        (y > 0, i.wrapping_sub(nx * nz)),
        (y + 1 < ny, i + nx * nz),
    ];
    all.into_iter().filter(|b| b.0).map(|b| b.1)
}

const FAR: f32 = 1e12;

/// The squared distance along a line to the nearest of the parabolas `f`
/// (Felzenszwalb and Huttenlocher).
fn along(f: &[f32]) -> Vec<f32> {
    let n = f.len();
    let (mut at, mut from) = (vec![0usize; n], vec![0f32; n + 1]);
    let mut k = 0;
    (from[0], from[1]) = (f32::MIN, f32::MAX);
    for q in 1..n {
        let meet = |v: usize| ((f[q] + (q * q) as f32) - (f[v] + (v * v) as f32)) / (2 * (q - v)) as f32;
        let mut s = meet(at[k]);
        while s <= from[k] && k > 0 {
            k -= 1;
            s = meet(at[k]);
        }
        if s > from[k] {
            k += 1;
        }
        (at[k], from[k], from[k + 1]) = (q, s, f32::MAX);
    }
    let mut k = 0;
    (0..n)
        .map(|q| {
            while from[k + 1] < q as f32 {
                k += 1;
            }
            let d = q as f32 - at[k] as f32;
            d * d + f[at[k]]
        })
        .collect()
}

/// The squared distance, in boxes, of each to the nearest that `is`.
fn distances([nx, ny, nz]: [usize; 3], is: &(dyn Fn(usize) -> bool + Sync)) -> Vec<f32> {
    let i = |x: usize, y: usize, z: usize| (y * nz + z) * nx + x;
    // A slice of the grid for each y, a line along x in it and then along z.
    let slices = fio_par::map_range(ny, 1, |y| {
        let mut slice: Vec<f32> = Vec::with_capacity(nx * nz);
        for z in 0..nz {
            let line: Vec<f32> = (0..nx).map(|x| if is(i(x, y, z)) { 0.0 } else { FAR }).collect();
            slice.extend(along(&line));
        }
        for x in 0..nx {
            let line: Vec<f32> = (0..nz).map(|z| slice[z * nx + x]).collect();
            for (z, d) in along(&line).into_iter().enumerate() {
                slice[z * nx + x] = d;
            }
        }
        slice
    });
    let mut all = slices.concat();
    let up = fio_par::map_range(nz, 1, |z| {
        let mut slab = Vec::with_capacity(nx * ny);
        for x in 0..nx {
            let line: Vec<f32> = (0..ny).map(|y| all[i(x, y, z)]).collect();
            slab.extend(along(&line));
        }
        slab
    });
    for (z, slab) in up.into_iter().enumerate() {
        for x in 0..nx {
            for y in 0..ny {
                all[i(x, y, z)] = slab[x * ny + y];
            }
        }
    }
    all
}

impl Ball {
    pub fn roll(solids: &[Solid], lo: DVec3, hi: DVec3, most: f64) -> Ball {
        let size = hi - lo + DVec3::splat(6.0 * RADIUS);
        let step = (size.x * size.y * size.z / most).cbrt().max(FINE);
        // (In a huge map the boxes are large, and so is the ball.)
        let radius = (RADIUS / step).max(2.5);
        let lo = lo - DVec3::splat((radius + 1.0) * step);
        let size = hi - lo + DVec3::splat((radius + 1.0) * step);
        let many = [size.x, size.y, size.z].map(|s| (s / step).ceil().max(1.0) as usize);
        let [nx, ny, nz] = many;
        let mut full = vec![false; nx * ny * nz];
        let filled = fio_par::map(solids, 32, |s| {
            let first = [0, 1, 2].map(|k| ((s.lo[k] - lo[k]) / step).floor().max(0.0) as usize);
            let last = [0, 1, 2].map(|k| (((s.hi[k] - lo[k]) / step).floor() as usize).min(many[k] - 1));
            let mut out = Vec::new();
            for y in first[1]..=last[1] {
                for z in first[2]..=last[2] {
                    for x in first[0]..=last[0] {
                        let c = lo + DVec3::new(x as f64 + 0.5, y as f64 + 0.5, z as f64 + 0.5) * step;
                        let half = step * 0.5;
                        let near = |p: &&Plane| p.off(c) < half * (p.n.x.abs() + p.n.y.abs() + p.n.z.abs());
                        if s.sides.iter().all(|p| near(&p)) {
                            out.push(((y * nz + z) * nx + x) as u32);
                        }
                    }
                }
            }
            out
        });
        filled.into_iter().flatten().for_each(|i| full[i as usize] = true);
        // Where the middle of the ball fits, and gets to from the edge.
        let room = distances(many, &|i| full[i]);
        let fits = |i: usize| room[i] > (radius * radius) as f32;
        let mut middle = vec![false; full.len()];
        let mut todo = Vec::new();
        let mut go = |i: usize, todo: &mut Vec<usize>| {
            if !middle[i] && fits(i) {
                middle[i] = true;
                todo.push(i);
            }
        };
        go(0, &mut todo);
        while let Some(i) = todo.pop() {
            beside(many, i).for_each(|j| go(j, &mut todo));
        }
        // And what the rest of it covers then; and from there up to the walls
        // and into their corners, which a ball does not fill, but not through
        // them.
        let from = distances(many, &|i| middle[i]);
        let near = (radius * radius) as f32;
        let mut reached: Vec<bool> = from.iter().map(|d| *d <= near).collect();
        for _ in 0..CORNERS {
            let more = fio_par::map_range(full.len(), 4096, |i| {
                !reached[i] && !full[i] && beside(many, i).any(|j| reached[j])
            });
            reached.iter_mut().zip(more).for_each(|(r, m)| *r |= m);
        }
        Ball {
            lo,
            step,
            many,
            full,
            reached,
        }
    }

    fn at(&self, p: DVec3) -> Option<usize> {
        let at = (p - self.lo) / self.step;
        let within = (0..3).all(|k| at[k] >= 0.0 && at[k] < self.many[k] as f64);
        let [nx, _, nz] = self.many;
        within.then(|| (at.y as usize * nz + at.z as usize) * nx + at.x as usize)
    }

    /// Whether the ball got there. (Beyond the grid it did.)
    pub fn reached(&self, p: DVec3) -> bool {
        self.at(p).is_none_or(|i| self.reached[i])
    }

    /// Whether it is too near a brush to say.
    pub fn unsure(&self, p: DVec3) -> bool {
        self.at(p).is_some_and(|i| self.full[i])
    }
}
