//! `engine/portal_sight.py::PortalSight`: the open portal pairs as monsters
//! see, shoot and walk through them.
//!
//! A linked pair of open portals A -> B shows, through A, what is in front
//! of B: a target in front of B has an *image* behind A. A monster whose
//! line to that image passes through A's aperture sees the target through
//! the pair; it aims, walks and measures to the image where that is the
//! shorter way ([`PREFER`]).
//!
//! The table is made again only when the set of open pairs changes or a
//! carried portal moves (`fio-sim`'s `Portals::update_sight`). With no open
//! pair it is empty (Python's `None`) and costs one length test. Python
//! switches to NumPy from 64 agents x pairs; the arithmetic here is the
//! scalar path's for every count -- the two agree but for the rounding of
//! NumPy's matrix product.

use fio_physics::portal_holes::HOLE_FRONT;
use fio_physics::SpatialGrid;
use fio_world::Handle;

type P3 = [f64; 3];
type Basis = [[f64; 3]; 3];

/// The image must be nearer than the target by this share to be taken.
pub const PREFER: f64 = 0.98;

/// How far a turned or angled wall may come before the opening in it: such
/// a wall and its portal are seldom set in one plane to the unit.
const ANGLED_FRONT: f64 = 8.0;

/// One open aperture: `portal` (the entrance) and its partner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SightPair {
    pub entrance: Handle,
    pub exit: Handle,
    pub a_pos: P3,
    pub a_basis: Basis,
    pub b_pos: P3,
    pub b_basis: Basis,
    /// Half the entrance's width and height.
    pub w2: f64,
    pub h2: f64,
}

/// What the entrances' mouths say of a point ([`PortalSight::mouths`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mouths {
    /// The pairs whose entrance's mouth holds the point.
    pub pairs: Vec<u32>,
    /// None holds it but one refuses it for its size.
    pub refused: bool,
}

/// The open portal pairs, and aiming through them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PortalSight {
    pub pairs: Vec<SightPair>,
    /// Which table this is (Python makes a new object each time): what was
    /// worked out from another one is looked up again.
    pub generation: u64,
}

#[inline]
fn local_of(o: &P3, r: &Basis, q: P3) -> P3 {
    let d = [q[0] - o[0], q[1] - o[1], q[2] - o[2]];
    std::array::from_fn(|i| r[i][0] * d[0] + r[i][1] * d[1] + r[i][2] * d[2])
}

#[inline]
fn world_of(o: &P3, r: &Basis, v: P3) -> P3 {
    std::array::from_fn(|j| o[j] + r[0][j] * v[0] + r[1][j] * v[1] + r[2][j] * v[2])
}

#[inline]
fn dist(a: P3, b: P3) -> f64 {
    let d = [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
}

impl PortalSight {
    /// No pair open (Python hands the AI `None` then).
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.pairs.is_empty()
    }

    /// `rebuild(pairs)`: a new table.
    pub fn rebuild(&mut self, pairs: impl IntoIterator<Item = SightPair>) {
        self.pairs.clear();
        self.pairs.extend(pairs);
        self.generation += 1;
    }

    /// The pair `entrance -> exit`'s index (`MonsterAI._pair_index`).
    pub fn index_of(&self, entrance: Handle, exit: Handle) -> Option<usize> {
        self.pairs
            .iter()
            .position(|p| p.entrance == entrance && p.exit == exit)
    }

    /// `_aim_one(p, g)`: the pair through which `g` is nearer to an agent
    /// at `p`, and `g`'s image behind its entrance.
    pub fn aim(&self, p: P3, g: P3) -> Option<(usize, P3)> {
        if self.pairs.is_empty() {
            return None;
        }
        let mut best = None;
        let mut best_d = dist(p, g) * PREFER;
        for (k, s) in self.pairs.iter().enumerate() {
            let [tx, ty, tz] = local_of(&s.b_pos, &s.b_basis, g);
            if tz <= 0.0 {
                continue; // behind B: not seen through it
            }
            let i = [-tx, ty, -tz];
            let [mx, my, mz] = local_of(&s.a_pos, &s.a_basis, p);
            if mz <= 0.0 {
                continue; // behind A: cannot look into it
            }
            let t = mz / (mz - i[2]);
            if (mx + t * (i[0] - mx)).abs() > s.w2 || (my + t * (i[1] - my)).abs() > s.h2 {
                continue; // the line misses the aperture
            }
            let image = world_of(&s.a_pos, &s.a_basis, i);
            let d = dist(p, image);
            if d < best_d {
                best = Some((k, image));
                best_d = d;
            }
        }
        best
    }

    /// `through(k, start, image)`: where the line passes through pair `k`'s
    /// entrance, and the matching point on its exit; `None` where it does
    /// not cross front to back inside the aperture.
    pub fn through(&self, k: usize, start: P3, image: P3) -> Option<(P3, P3)> {
        let s = &self.pairs[k];
        let m = local_of(&s.a_pos, &s.a_basis, start);
        let i = local_of(&s.a_pos, &s.a_basis, image);
        if !(m[2] > 0.0 && 0.0 > i[2]) {
            return None;
        }
        let t = m[2] / (m[2] - i[2]);
        let (hx, hy) = (m[0] + t * (i[0] - m[0]), m[1] + t * (i[1] - m[1]));
        if hx.abs() > s.w2 || hy.abs() > s.h2 {
            return None;
        }
        Some((
            world_of(&s.a_pos, &s.a_basis, [hx, hy, 0.0]),
            world_of(&s.b_pos, &s.b_basis, [-hx, hy, 0.0]),
        ))
    }

    /// `image(k, point)`: `point` carried back through the pair (exit ->
    /// entrance).
    pub fn image(&self, k: usize, point: P3) -> P3 {
        let s = &self.pairs[k];
        let [x, y, z] = local_of(&s.b_pos, &s.b_basis, point);
        world_of(&s.a_pos, &s.a_basis, [-x, y, -z])
    }

    /// `local(k, point)`: in the entrance's frame, (right, up, out).
    #[inline]
    pub fn local(&self, k: usize, point: P3) -> P3 {
        let s = &self.pairs[k];
        local_of(&s.a_pos, &s.a_basis, point)
    }

    /// `entrance_point(k, v)`: the inverse of [`Self::local`].
    pub fn entrance_point(&self, k: usize, v: P3) -> P3 {
        let s = &self.pairs[k];
        world_of(&s.a_pos, &s.a_basis, v)
    }

    /// `mouths(point, depth)`: the entrances whose mouth holds `point`
    /// (across the aperture, within `depth` of its plane), or whether one
    /// refuses it for its size. Allocates only for a point in a mouth.
    pub fn mouths(&self, point: P3, depth: f64) -> Mouths {
        let mut out = Mouths::default();
        let mut refused = false;
        for (k, s) in self.pairs.iter().enumerate() {
            let [x, y, z] = self.local(k, point);
            if x.abs() <= s.w2 && -depth <= z && z <= depth {
                let ay = y.abs();
                if ay <= s.h2 {
                    out.pairs.push(k as u32);
                } else if ay <= s.h2 + depth {
                    refused = true;
                }
            }
        }
        out.refused = refused && out.pairs.is_empty();
        out
    }

    /// `front(k, box)`: how far the world box reaches in front of pair
    /// `k`'s entrance plane.
    pub fn front(&self, k: usize, b: &[f64; 6]) -> f64 {
        let s = &self.pairs[k];
        let (ao, n) = (&s.a_pos, &s.a_basis[2]);
        let mut reach = 0.0;
        for j in 0..3 {
            let centre = (b[j] + b[3 + j]) * 0.5;
            reach += n[j] * (centre - ao[j]) + n[j].abs() * (b[3 + j] - b[j]) * 0.5;
        }
        reach
    }

    /// Whether the solid at `row` (its bounds: `b`) stands before pair `k`'s
    /// opening, in the way of a body that fills `lo..hi`. The wall the
    /// portal is in does not: not by its box, or, turned or angled, not by
    /// what of itself is where the body is.
    pub fn in_front(
        &self,
        k: usize,
        grid: &SpatialGrid,
        row: u32,
        b: &[f64; 6],
        lo: &P3,
        hi: &P3,
    ) -> bool {
        if self.front(k, b) <= HOLE_FRONT {
            return false;
        }
        let s = &self.pairs[k];
        let n = s.a_basis[2];
        let square = n.iter().filter(|v| v.abs() > 1e-6).count() == 1;
        if square && grid.row_shape(row).is_none() {
            return true;
        }
        let at = n[0] * s.a_pos[0] + n[1] * s.a_pos[1] + n[2] * s.a_pos[2];
        let body = [lo[0], lo[1], lo[2], hi[0], hi[1], hi[2]];
        grid.reaches_past(row, &body, n, at + ANGLED_FRONT)
    }

    /// One agent of `near(points, pad)`: whether `point` is within `pad` of
    /// pair `k`'s mouth.
    #[inline]
    pub fn near(&self, k: usize, point: P3, pad: f64) -> bool {
        let s = &self.pairs[k];
        let [x, y, z] = self.local(k, point);
        x.abs() <= s.w2 + pad && y.abs() <= s.h2 + pad && z.abs() <= pad
    }

    /// `carry(k, point, out)`: through the pair, `out` further in front of
    /// the exit.
    pub fn carry(&self, k: usize, point: P3, out: f64) -> P3 {
        let s = &self.pairs[k];
        let [x, y, z] = self.local(k, point);
        world_of(&s.b_pos, &s.b_basis, [-x, y, -z + out])
    }

    /// `carry_dir(k, d)`: a direction through the pair.
    pub fn carry_dir(&self, k: usize, d: P3) -> P3 {
        let s = &self.pairs[k];
        let (ra, rb) = (&s.a_basis, &s.b_basis);
        let [x, y, z]: P3 =
            std::array::from_fn(|i| ra[i][0] * d[0] + ra[i][1] * d[1] + ra[i][2] * d[2]);
        let v = [-x, y, -z];
        std::array::from_fn(|j| rb[0][j] * v[0] + rb[1][j] * v[1] + rb[2][j] * v[2])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h(slot: u32) -> Handle {
        Handle { slot, gen: 0 }
    }

    /// A at the origin facing +z, B at (1000, 0, 0) facing +z too.
    fn sight() -> PortalSight {
        let basis = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        let mut s = PortalSight::default();
        s.rebuild([SightPair {
            entrance: h(1),
            exit: h(2),
            a_pos: [0.0; 3],
            a_basis: basis,
            b_pos: [1000.0, 0.0, 0.0],
            b_basis: basis,
            w2: 64.0,
            h2: 128.0,
        }]);
        s
    }

    #[test]
    fn a_target_before_the_exit_is_aimed_at_behind_the_entrance() {
        let s = sight();
        let (k, image) = s.aim([0.0, 0.0, 200.0], [1000.0, 0.0, 300.0]).unwrap();
        assert_eq!((k, image), (0, [0.0, 0.0, -300.0]));
        let (at_a, at_b) = s.through(0, [10.0, 0.0, 200.0], image).unwrap();
        assert_eq!((at_a[2], at_b[2]), (0.0, 0.0));
        assert_eq!(at_b[0], 1000.0 - at_a[0]);
        assert_eq!(s.image(0, [1000.0, 0.0, 300.0]), image);
        // Behind the exit, behind the entrance, past the aperture's edge.
        assert!(s.aim([0.0, 0.0, 200.0], [1000.0, 0.0, -300.0]).is_none());
        assert!(s.aim([0.0, 0.0, -200.0], [1000.0, 0.0, 300.0]).is_none());
        assert!(s.aim([400.0, 0.0, 200.0], [1000.0, 0.0, 300.0]).is_none());
        // Nearer straight than through: never merely because it is there.
        assert!(s.aim([0.0, 0.0, 600.0], [200.0, 0.0, 600.0]).is_none());
    }

    #[test]
    fn a_mouth_holds_or_refuses_a_point() {
        let s = sight();
        assert_eq!(s.mouths([0.0, 0.0, 50.0], 128.0).pairs, [0]);
        let high = s.mouths([0.0, 200.0, 50.0], 128.0);
        assert!(high.pairs.is_empty() && high.refused);
        let beside = s.mouths([80.0, 0.0, 50.0], 128.0);
        assert!(beside.pairs.is_empty() && !beside.refused);
        // The wall the portal stands in, and a box before it.
        assert!(s.front(0, &[-100.0, -100.0, -16.0, 100.0, 100.0, 0.0]) <= 0.0);
        assert_eq!(s.front(0, &[-9.0, -9.0, 5.0, 9.0, 9.0, 25.0]), 25.0);
        assert_eq!(s.carry(0, [5.0, 1.0, -2.0], 8.0), [995.0, 1.0, 10.0]);
        assert_eq!(s.carry_dir(0, [0.0, 0.0, -1.0]), [0.0, 0.0, 1.0]);
    }
}
