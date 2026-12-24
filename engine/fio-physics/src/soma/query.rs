//! Asking Soma where its bodies are: boxes, rays, overlaps, and the rows
//! the monster side reads.
//!
//! Python reference: `engine/physics/soma.py::Soma` -- `_world_boxes`,
//! `_rows_in_box`, `bodies_in_box`, `bodies_near`, `overlap`, `raycast`,
//! `has_bodies`, `moving_rows`, `solid_rows`, `row_boxes`, `row_state`,
//! `row_entity` / `row_centre`, `portal_candidates`, and the read-only
//! accessors of `PhysicsBody` (`grounded`, `resting_on`, `toppled`,
//! `half_extents`, `size`, `offset`, `centre`, `shape`) as row methods.
//!
//! A body is its row: where Python hands back entities, these hand back
//! rows (the caller holds the row -> entity column, as
//! `fio_sim::props::PropPhysics::things`).
//!
//! The world boxes are kept as Python keeps `_boxes`: computed on the
//! first query and kept until [`Soma::forget_boxes`], so a query after a
//! move Python does not follow with `_boxes = None` (`stand`) reads the
//! boxes from before it, as Python's does.
//!
//! Arithmetic is in NumPy's order per expression (`rigid::bodies` docs):
//! `einsum('nij,nj->ni')` and `einsum('ij,ij->i')` as [`dot_c`], the
//! strided `einsum('nji,...')` as [`dot_s`], `np.linalg.norm` of a 1-D
//! vector as OpenBLAS's fused `ddot` ([`norm_ddot`]).

use super::stow::TIER_DISTANT;
use super::Soma;
use crate::rigid::bodies::{dot_c, dot_s};
use crate::rigid::{self, CYLINDER, SPHERE};

/// NumPy's `np.maximum` (a NaN on either side is NaN).
#[inline]
pub(crate) fn np_maximum(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if b > a {
        b
    } else {
        a
    }
}

/// NumPy's `np.minimum` (a NaN on either side is NaN).
#[inline]
pub(crate) fn np_minimum(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if b < a {
        b
    } else {
        a
    }
}

/// `np.linalg.norm(v)` of a 1-D vector: `sqrt(v @ v)`, OpenBLAS's `ddot`
/// with its fused multiply-adds (`diff/python/blas_dot_model.py`).
#[inline]
pub fn norm_ddot(v: &[f64]) -> f64 {
    ddot(v, v).sqrt()
}

/// `a @ b` of two 1-D vectors (OpenBLAS `ddot`, fused, left to right).
#[inline]
pub fn ddot(a: &[f64], b: &[f64]) -> f64 {
    let mut s = a[0] * b[0];
    for k in 1..a.len() {
        s = a[k].mul_add(b[k], s);
    }
    s
}

/// `R @ v` of a 3x3 matrix and a 3-vector (OpenBLAS `dgemv`, fused).
#[inline]
pub(crate) fn gemv3(m: &rigid::Mat3, v: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|i| m[i][2].mul_add(v[2], m[i][0].mul_add(v[0], m[i][1] * v[1])))
}

/// `PhysicsBody.shape`.
pub const SHAPES: [&str; 3] = ["box", "cylinder", "sphere"];

/// One of [`Soma::portal_candidates`]: a free body near a portal.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PortalCandidate {
    pub row: usize,
    /// Its centre.
    pub centre: [f64; 3],
    /// The half size of its box in the world.
    pub reach: [f64; 3],
}

/// `row_state(rows)` for one row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RowState {
    pub velocity: [f64; 3],
    pub mass: f64,
    /// What a monster cannot move (`_heavy_to_player`).
    pub heavy: bool,
    /// The player set it going.
    pub blame: bool,
}

impl Soma {
    /// `_boxes = None`: the world boxes are worked out again at the next
    /// query.
    #[inline]
    pub fn forget_boxes(&mut self) {
        self.boxes_fresh = false;
    }

    /// `_world_boxes()`: `(lo, hi)`, every body's box in the world as it
    /// stood when last worked out (see the module docs).
    pub fn world_boxes(&mut self) -> (&[[f64; 3]], &[[f64; 3]]) {
        if !self.boxes_fresh {
            let n = self.len();
            self.boxes_lo.clear();
            self.boxes_hi.clear();
            for i in 0..n {
                let (lo, hi) = self.kept_box(i);
                self.boxes_lo.push(lo);
                self.boxes_hi.push(hi);
            }
            self.boxes_fresh = true;
        }
        (&self.boxes_lo, &self.boxes_hi)
    }

    /// One of [`world_boxes`](Self::world_boxes), as the body stands now.
    fn kept_box(&self, i: usize) -> ([f64; 3], [f64; 3]) {
        let r = rigid::qmat(self.rows.orientation[i]);
        let h = self.rows.half[i];
        let half = match self.rows.kind[i] {
            CYLINDER => {
                let axis = [r[0][1], r[1][1], r[2][1]];
                axis.map(|a| a.abs() * h[1] + np_maximum(0.0, 1.0 - a * a).sqrt() * h[0])
            }
            SPHERE => [h[0]; 3],
            _ => {
                let abs = |k: usize| [r[k][0].abs(), r[k][1].abs(), r[k][2].abs()];
                [dot_c(abs(0), h), dot_c(abs(1), h), dot_c(abs(2), h)]
            }
        };
        let p = self.rows.position[i];
        (
            [p[0] - half[0], p[1] - half[1], p[2] - half[2]],
            [p[0] + half[0], p[1] + half[1], p[2] + half[2]],
        )
    }

    /// `rows` alone have moved: their boxes made again, where any are kept.
    pub(crate) fn boxes_moved(&mut self, rows: &[usize]) {
        if self.boxes_fresh {
            for &i in rows {
                (self.boxes_lo[i], self.boxes_hi[i]) = self.kept_box(i);
            }
        }
    }

    /// Whether the world boxes are kept (Python's `_boxes is not None`).
    pub fn boxes_kept(&self) -> bool {
        self.boxes_fresh
    }

    /// `_rows_in_box(lo, hi)`: the solid, active rows whose box overlaps
    /// `lo..hi`, ascending, into `out`.
    pub fn rows_in_box(&mut self, lo: [f64; 3], hi: [f64; 3], out: &mut Vec<usize>) {
        out.clear();
        if self.is_empty() {
            return;
        }
        self.world_boxes();
        for i in 0..self.len() {
            let (blo, bhi) = (self.boxes_lo[i], self.boxes_hi[i]);
            if (0..3).all(|k| blo[k] <= hi[k] && bhi[k] >= lo[k])
                && self.solid[i]
                && !self.inactive[i]
                && self.physics_enabled[i]
            {
                out.push(i);
            }
        }
    }

    /// `bodies_in_box(lo, hi)`: the rows whose (solid, simulated) body
    /// overlaps the box.
    pub fn bodies_in_box(&mut self, lo: [f64; 3], hi: [f64; 3], out: &mut Vec<usize>) {
        self.rows_in_box(lo, hi, out);
    }

    /// `bodies_near(point, radius)`: the rows whose centre is within
    /// `radius` of `point` (none for a negative or NaN radius or a
    /// non-finite point).
    pub fn bodies_near(&mut self, point: [f64; 3], radius: f64, out: &mut Vec<usize>) {
        out.clear();
        if !(radius >= 0.0) || !point.iter().all(|v| v.is_finite()) {
            return;
        }
        self.rows_in_box(point.map(|v| v - radius), point.map(|v| v + radius), out);
        let r2 = radius * radius;
        let position = &self.rows.position;
        out.retain(|&i| {
            let p = position[i];
            let away = [p[0] - point[0], p[1] - point[1], p[2] - point[2]];
            dot_c(away, away) <= r2
        });
    }

    /// `overlap(entity, other)`: how far the two rows' bodies are inside
    /// each other as they are turned (zero or less: apart); `None` for one
    /// row twice or a row that is not there.
    pub fn overlap(&self, i: usize, j: usize) -> Option<f64> {
        if i == j || i >= self.len() || j >= self.len() {
            return None;
        }
        let b = &self.rows;
        let (ra, rb) = (rigid::qmat(b.orientation[i]), rigid::qmat(b.orientation[j]));
        let (_, depth) = rigid::pairs::pair_axis_one::<false>(
            b.kind[i],
            b.half[i],
            b.position[i],
            &ra,
            b.kind[j],
            b.half[j],
            b.position[j],
            &rb,
        );
        Some(depth)
    }

    /// `raycast(origin, direction, reach)`: the first body a ray meets,
    /// `(row, distance)`. Each body is tested as its box, in its own frame.
    pub fn raycast(
        &mut self,
        origin: [f64; 3],
        direction: [f64; 3],
        reach: f64,
    ) -> Option<(usize, f64)> {
        if self.is_empty() {
            return None;
        }
        let length = norm_ddot(&direction);
        if !(0.0 < length && length < f64::INFINITY)
            || !origin.iter().all(|v| v.is_finite())
            || !(reach >= 0.0)
        {
            return None;
        }
        let d = direction.map(|v| v / length);
        // Python's min(reach, 1e9).
        let far = if 1e9 < reach { 1e9 } else { reach };
        let end: [f64; 3] = std::array::from_fn(|k| origin[k] + d[k] * far);
        let lo: [f64; 3] = std::array::from_fn(|k| np_minimum(origin[k], end[k]) - 1.0);
        let hi: [f64; 3] = std::array::from_fn(|k| np_maximum(origin[k], end[k]) + 1.0);
        let mut found = std::mem::take(&mut self.picked);
        self.rows_in_box(lo, hi, &mut found);
        let mut best: Option<(usize, f64)> = None;
        for &i in &found {
            let r = rigid::qmat(self.rows.orientation[i]);
            let p = self.rows.position[i];
            let rel = [origin[0] - p[0], origin[1] - p[1], origin[2] - p[2]];
            let col = |k: usize| [r[0][k], r[1][k], r[2][k]];
            let lo_ = [dot_s(col(0), rel), dot_s(col(1), rel), dot_s(col(2), rel)];
            let dir_ = [dot_s(col(0), d), dot_s(col(1), d), dot_s(col(2), d)];
            let half = self.rows.half[i];
            let mut enter = f64::NEG_INFINITY;
            let mut leave = f64::INFINITY;
            for k in 0..3 {
                let t1 = (-half[k] - lo_[k]) / dir_[k];
                let t2 = (half[k] - lo_[k]) / dir_[k];
                let flat = dir_[k].abs() < 1e-12;
                let inside = lo_[k].abs() <= half[k];
                let (near, farther) = if flat {
                    if inside {
                        (f64::NEG_INFINITY, f64::INFINITY)
                    } else {
                        (f64::INFINITY, f64::NEG_INFINITY)
                    }
                } else {
                    (np_minimum(t1, t2), np_maximum(t1, t2))
                };
                // `near.max(axis=1)` / `far.min(axis=1)`: NaN propagates.
                enter = if k == 0 {
                    near
                } else {
                    np_maximum(enter, near)
                };
                leave = if k == 0 {
                    farther
                } else {
                    np_minimum(leave, farther)
                };
            }
            let met = enter <= leave && leave >= 0.0 && enter <= reach;
            let distance = if met {
                np_maximum(enter, 0.0)
            } else {
                f64::INFINITY
            };
            // `argmin`: the first least (NaN would win; a met one is not NaN).
            match best {
                Some((_, d)) if !(distance < d) => {}
                _ => best = Some((i, distance)),
            }
        }
        self.picked = found;
        best.filter(|&(_, d)| d < f64::INFINITY)
    }

    /// The least distance within `reach` along the unit ray at which it
    /// meets a solid, simulated body `keep` answers for: each as its box, as
    /// it is turned.
    pub fn first_body(
        &self,
        origin: [f64; 3],
        d: [f64; 3],
        reach: f64,
        keep: impl Fn(usize) -> bool,
    ) -> Option<f64> {
        self.first_body_row(origin, d, reach, keep).map(|b| b.1)
    }

    /// [`first_body`](Self::first_body), and which: `(row, distance)`.
    pub fn first_body_row(
        &self,
        origin: [f64; 3],
        d: [f64; 3],
        reach: f64,
        keep: impl Fn(usize) -> bool,
    ) -> Option<(usize, f64)> {
        let mut best: Option<(usize, f64)> = None;
        for i in 0..self.len() {
            if !(self.solid[i] && !self.inactive[i] && self.physics_enabled[i]) {
                continue;
            }
            let half = self.rows.half[i];
            let p = self.rows.position[i];
            let rel = [origin[0] - p[0], origin[1] - p[1], origin[2] - p[2]];
            // Not one the ray passes well clear of.
            let along = -(rel[0] * d[0] + rel[1] * d[1] + rel[2] * d[2]);
            let size2 = half[0] * half[0] + half[1] * half[1] + half[2] * half[2];
            let far2 = rel[0] * rel[0] + rel[1] * rel[1] + rel[2] * rel[2] - along * along;
            if far2 > size2 + 1.0 || !keep(i) {
                continue;
            }
            let r = rigid::qmat(self.rows.orientation[i]);
            let (mut enter, mut leave) = (0.0f64, best.map_or(reach, |b| b.1));
            for k in 0..3 {
                let col = [r[0][k], r[1][k], r[2][k]];
                let (at, go) = (dot_s(col, rel), dot_s(col, d));
                if go.abs() < 1e-12 {
                    if at.abs() > half[k] {
                        leave = -1.0;
                    }
                    continue;
                }
                let (a, b) = ((-half[k] - at) / go, (half[k] - at) / go);
                enter = enter.max(a.min(b));
                leave = leave.min(a.max(b));
            }
            if enter <= leave {
                best = Some((i, enter));
            }
        }
        best
    }

    /// `has_bodies()`: any body simulated now (parked ones are not).
    pub fn has_bodies(&self) -> bool {
        !self.is_empty()
    }

    /// `moving_rows()`: awake, simulated, solid, in a live tier.
    pub fn moving_rows(&self, out: &mut Vec<usize>) {
        out.clear();
        if !super::any_set(&self.rows.awake) {
            return;
        }
        out.extend((0..self.len()).filter(|&i| {
            self.rows.awake[i]
                && self.physics_enabled[i]
                && self.solid[i]
                && !self.kinematic[i]
                && !self.inactive[i]
                && self.tier[i] < TIER_DISTANT
        }));
    }

    /// `solid_rows()`: every solid, simulated body, moving or not.
    pub fn solid_rows(&self, out: &mut Vec<usize>) {
        out.clear();
        out.extend(
            (0..self.len())
                .filter(|&i| self.solid[i] && self.physics_enabled[i] && !self.inactive[i]),
        );
    }

    /// `row_boxes(rows)` for one row: its world box `(lo, hi)`.
    pub fn row_box(&mut self, row: usize) -> ([f64; 3], [f64; 3]) {
        let (lo, hi) = self.world_boxes();
        (lo[row], hi[row])
    }

    /// `_heavy_to_player([row])`: what the player (or a monster) cannot
    /// move: heavy, carried or held far away.
    pub fn heavy_to_player(&self, row: usize) -> bool {
        self.mass[row] >= crate::rules::HEAVY_MASS
            || self.kinematic[row]
            || self.tier[row] >= TIER_DISTANT
    }

    /// `row_state(rows)` for one row.
    pub fn row_state(&self, row: usize) -> RowState {
        RowState {
            velocity: self.rows.velocity[row],
            mass: self.mass[row],
            heavy: self.heavy_to_player(row),
            blame: self.blame[row],
        }
    }

    /// `row_centre(row)`: the world centre of the body.
    pub fn row_centre(&self, row: usize) -> [f64; 3] {
        self.rows.position[row]
    }

    /// `portal_candidates(lo, hi)`: the free bodies (neither held nor
    /// carried) whose box overlaps `lo..hi`, with their centres and the half
    /// sizes of their boxes.
    pub fn portal_candidates(
        &mut self,
        lo: [f64; 3],
        hi: [f64; 3],
        out: &mut Vec<PortalCandidate>,
    ) {
        out.clear();
        let mut found = std::mem::take(&mut self.picked);
        self.rows_in_box(lo, hi, &mut found);
        found.retain(|&i| !(self.held[i] || self.kinematic[i]));
        if !found.is_empty() {
            self.world_boxes();
            for &i in &found {
                let (blo, bhi) = (self.boxes_lo[i], self.boxes_hi[i]);
                out.push(PortalCandidate {
                    row: i,
                    centre: self.rows.position[i],
                    reach: std::array::from_fn(|k| (bhi[k] - blo[k]) * 0.5),
                });
            }
        }
        self.picked = found;
    }

    // -- PhysicsBody's read-only accessors, by row ---------------------------

    /// `PhysicsBody.grounded`.
    pub fn grounded(&self, row: usize) -> bool {
        self.grounded[row]
    }

    /// `PhysicsBody.resting_on`: the row this one stands on, or `None`.
    pub fn resting_on(&self, row: usize) -> Option<usize> {
        let s = self.support[row];
        (s >= 0).then_some(s as usize)
    }

    /// `PhysicsBody.toppled`: lying over (a ball never is).
    pub fn toppled(&self, row: usize) -> bool {
        self.rows.kind[row] != SPHERE && self.tipped(row)
    }

    /// `PhysicsBody.half_extents`.
    pub fn half_extents(&self, row: usize) -> [f64; 3] {
        self.rows.half[row]
    }

    /// `PhysicsBody.size`: twice the half extents.
    pub fn size(&self, row: usize) -> [f64; 3] {
        self.rows.half[row].map(|v| v * 2.0)
    }

    /// `PhysicsBody.offset`: where the centre is from the entity's origin,
    /// in the world.
    pub fn centre_offset(&self, row: usize) -> [f64; 3] {
        let (p, o) = (self.rows.position[row], self.origin[row]);
        [p[0] - o[0], p[1] - o[1], p[2] - o[2]]
    }

    /// `PhysicsBody.centre`.
    pub fn centre(&self, row: usize) -> [f64; 3] {
        self.rows.position[row]
    }

    /// `PhysicsBody.shape`: `"box"`, `"cylinder"` or `"sphere"`.
    pub fn shape(&self, row: usize) -> &'static str {
        SHAPES[usize::from(self.rows.kind[row]).min(2)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::soma::tests::desc;

    fn world() -> Soma {
        let mut s = Soma::new();
        s.register(&desc([0.0, 10.0, 0.0], [10.0, 10.0, 10.0]));
        let mut ball = desc([100.0, 10.0, 0.0], [5.0, 8.0, 3.0]);
        ball.rolls = true;
        s.register(&ball);
        s
    }

    /// The boxes are kept until forgotten, as Python's `_boxes`.
    #[test]
    fn boxes_are_kept_until_forgotten() {
        let mut s = world();
        assert_eq!(s.row_box(1), ([92.0, 2.0, -8.0], [108.0, 18.0, 8.0]));
        s.rows.position[1][0] = 0.0;
        assert_eq!(s.row_box(1).0[0], 92.0, "stale until forgotten");
        s.forget_boxes();
        assert_eq!(s.row_box(1).0[0], -8.0);
    }

    /// A ray meets the nearest body's box; one that starts inside is met
    /// at once; one pointing away meets nothing.
    #[test]
    fn raycast_meets_the_nearest_box() {
        let mut s = world();
        assert_eq!(
            s.raycast([-50.0, 10.0, 0.0], [2.0, 0.0, 0.0], 1000.0),
            Some((0, 40.0))
        );
        assert_eq!(
            s.raycast([0.0, 10.0, 0.0], [1.0, 0.0, 0.0], 5.0),
            Some((0, 0.0))
        );
        assert_eq!(
            s.raycast([-50.0, 10.0, 0.0], [-1.0, 0.0, 0.0], 1000.0),
            None
        );
        assert_eq!(s.raycast([-50.0, 10.0, 0.0], [0.0; 3], 1000.0), None);
        let mut near = Vec::new();
        s.bodies_near([95.0, 10.0, 0.0], 6.0, &mut near);
        assert_eq!(near, [1]);
        assert_eq!(s.overlap(0, 0), None);
        assert!(s.overlap(0, 1).unwrap() < 0.0);
    }
}
