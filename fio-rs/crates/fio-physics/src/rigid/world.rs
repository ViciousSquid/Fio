//! Contact points against the world.
//!
//! Python reference: `engine/physics/rigid.py` -- `_points` (a shape's
//! contact points), `world_contacts` with `_box_contacts_small` (boxes),
//! its shaped-brush columns, its terrain, and `_keep_deepest`.
//!
//! One function serves both of Python's paths (the loop under
//! `WORLD_VECTOR_FROM` pairs and NumPy above it): they meet the same faces
//! with the same arithmetic per point-box pair, which is what is written
//! here. The broad phase is the grid's (`box_pairs`); nothing is all-pairs.
//! All buffers live in [`WorldContacts`] and are reused call to call.
//!
//! Not ported: curve (patch) surfaces (`curve_contacts`), the second
//! "side" contact (`sides=True`), and NumPy's vectorised `arctan2` for a
//! tilted cylinder's rim phase (the platform `atan2` is used; on an AVX-512
//! machine NumPy's differs from it in the last bit for a few percent of
//! arguments -- an upright cylinder never reaches it).

use super::{Mat3, BOX, CYLINDER};
use crate::grid::{kind as row_kind, SpatialGrid};
use fio_geometry::kinds::PASS_PROPS;

/// `SEAM`, `EDGE`, `UNDER`, `RIM_POINTS`.
pub const SEAM: f64 = 4.0;
pub const EDGE: f64 = 0.05;
pub const UNDER: f64 = 2.0;
pub const RIM_POINTS: usize = 8;

const FACE_NORMALS: [[f64; 3]; 6] = [
    [-1.0, 0.0, 0.0],
    [0.0, -1.0, 0.0],
    [0.0, 0.0, -1.0],
    [1.0, 0.0, 0.0],
    [0.0, 1.0, 0.0],
    [0.0, 0.0, 1.0],
];

/// `_BOX_SIGNS`.
const BOX_SIGNS: [[f64; 3]; 8] = [
    [-1.0, -1.0, -1.0],
    [-1.0, -1.0, 1.0],
    [-1.0, 1.0, -1.0],
    [-1.0, 1.0, 1.0],
    [1.0, -1.0, -1.0],
    [1.0, -1.0, 1.0],
    [1.0, 1.0, -1.0],
    [1.0, 1.0, 1.0],
];

/// `_SPHERE_DIRS`: the six axes, then the eight diagonals, unit length.
fn sphere_dirs() -> [[f64; 3]; 14] {
    let mut d = [[0.0; 3]; 14];
    let axes = [
        [1.0, 0.0, 0.0],
        [-1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, -1.0, 0.0],
        [0.0, 0.0, 1.0],
        [0.0, 0.0, -1.0],
    ];
    d[..6].copy_from_slice(&axes);
    let len = (1.0f64 * 1.0 + 1.0 * 1.0 + 1.0 * 1.0).sqrt();
    for (k, s) in BOX_SIGNS.iter().enumerate() {
        d[6 + k] = [s[0] / len, s[1] / len, s[2] / len];
    }
    d
}

/// `_points` for one body: its contact points in its own frame, appended
/// to `out` (8 for a box, 16 for a cylinder, 14 for a sphere). `up` is the
/// body's up (the world's `[0, 1, 0]` unless it has its own gravity).
pub fn points(kind: u8, half: [f64; 3], rotation: &Mat3, up: [f64; 3], out: &mut Vec<[f64; 3]>) {
    match kind {
        BOX => out.extend(
            BOX_SIGNS
                .iter()
                .map(|s| [half[0] * s[0], half[1] * s[1], half[2] * s[2]]),
        ),
        CYLINDER => {
            // Each rim turned so one point is its lowest: where "down" falls
            // in the body's frame.
            let n = [-up[0], -up[1], -up[2]];
            let down = [
                rotation[0][0] * n[0] + rotation[1][0] * n[1] + rotation[2][0] * n[2],
                rotation[0][1] * n[0] + rotation[1][1] * n[1] + rotation[2][1] * n[2],
                rotation[0][2] * n[0] + rotation[1][2] * n[1] + rotation[2][2] * n[2],
            ];
            let phase = if down[0].hypot(down[2]) > 1e-3 {
                down[2].atan2(down[0])
            } else {
                0.0
            };
            for y in [-1.0, 1.0] {
                for k in 0..RIM_POINTS {
                    let angle = phase + k as f64 * (2.0 * std::f64::consts::PI / RIM_POINTS as f64);
                    out.push([half[0] * angle.cos(), half[1] * y, half[2] * angle.sin()]);
                }
            }
        }
        _ => {
            let radius = half[0].max(half[1]).max(half[2]);
            for d in sphere_dirs() {
                let w = [radius * d[0], radius * d[1], radius * d[2]];
                // einsum('nji,nkj->nki'): the world direction in the body frame.
                out.push([
                    rotation[0][0] * w[0] + rotation[1][0] * w[1] + rotation[2][0] * w[2],
                    rotation[0][1] * w[0] + rotation[1][1] * w[1] + rotation[2][1] * w[2],
                    rotation[0][2] * w[0] + rotation[1][2] * w[1] + rotation[2][2] * w[2],
                ]);
            }
        }
    }
}

/// `_slope_normal` for one column.
fn slope_normal(top: f64, top_x: f64, top_z: f64, step: f64) -> [f64; 3] {
    let gx = if top_x.is_finite() {
        (top_x - top) / step
    } else {
        0.0
    };
    let gz = if top_z.is_finite() {
        (top_z - top) / step
    } else {
        0.0
    };
    let n = [-gx, 1.0, -gz];
    let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    [n[0] / len, n[1] / len, n[2] / len]
}

/// `world_contacts`' result and its scratch space.
#[derive(Debug, Default)]
pub struct WorldContacts {
    /// Per point: how deep it is in the world (0: clear).
    pub depth: Vec<f64>,
    /// Per point: the normal out of what it is in.
    pub normal: Vec<[f64; 3]>,
    lo: Vec<[f64; 3]>,
    hi: Vec<[f64; 3]>,
    batch: Vec<(u32, f64, [f64; 3])>,
    snapshot: Vec<f64>,
}

impl WorldContacts {
    /// `_keep_deepest` over the collected batch: written in order of depth
    /// (stable), each where it is deeper than what the point had before.
    fn keep_deepest(&mut self) {
        if self.batch.is_empty() {
            return;
        }
        self.batch
            .sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
        self.snapshot.clear();
        self.snapshot.extend_from_slice(&self.depth);
        for &(q, d, n) in &self.batch {
            if d > self.snapshot[q as usize] {
                self.depth[q as usize] = d;
                self.normal[q as usize] = n;
            }
        }
        self.batch.clear();
    }
}

/// `world_contacts(grid, points, before, centres=...)`: for each point, how
/// deep it is in the world and the normal out. `before` is where each
/// point was at the start of the step; `centres`, each point's body's
/// centre.
pub fn world_contacts(
    grid: &SpatialGrid,
    points: &[[f64; 3]],
    before: &[[f64; 3]],
    centres: Option<&[[f64; 3]]>,
    out: &mut WorldContacts,
) {
    let m = points.len();
    out.depth.clear();
    out.depth.resize(m, 0.0);
    out.normal.clear();
    out.normal.resize(m, [0.0; 3]);
    if m == 0 {
        return;
    }
    let eps = 1e-3;
    out.lo.clear();
    out.hi.clear();
    out.lo
        .extend(points.iter().map(|p| [p[0] - eps, p[1] - eps, p[2] - eps]));
    out.hi.extend(
        points
            .iter()
            .map(|p| [p[0] + eps + 0.0, p[1] + eps + UNDER, p[2] + eps + 0.0]),
    );
    let (query, row) = grid.box_pairs(&out.lo, &out.hi, PASS_PROPS);

    // -- boxes (`_box_contacts_small`) --
    let inf = f64::INFINITY;
    for (&q, &r) in query.iter().zip(row.iter()) {
        let b = grid.row_bounds(r);
        let (l, h) = ([b[0], b[1], b[2]], [b[3], b[4], b[5]]);
        let (p, pb) = (points[q as usize], before[q as usize]);
        let reach = [0.0, UNDER, 0.0];
        if !(0..3).all(|k| p[k] > l[k] - EDGE - reach[k] && p[k] < h[k] + EDGE) {
            continue;
        }
        if grid.row_kind(r) & row_kind::SHAPED != 0 {
            continue;
        }
        let mut gaps = [
            p[0] - l[0],
            p[1] - l[1],
            p[2] - l[2],
            h[0] - p[0],
            h[1] - p[1],
            h[2] - p[2],
        ];
        let mut gaps_b = [
            pb[0] - l[0],
            pb[1] - l[1],
            pb[2] - l[2],
            h[0] - pb[0],
            h[1] - pb[1],
            h[2] - pb[2],
        ];
        let mut gaps_c = centres.map(|c| c[q as usize]).map(|c| {
            [
                c[0] - l[0],
                c[1] - l[1],
                c[2] - l[2],
                h[0] - c[0],
                h[1] - c[1],
                h[2] - c[2],
            ]
        });
        if gaps[1] <= -EDGE {
            // Under it: only its sides.
            let mut side = [0, 2, 3, 5].iter().any(|&i| gaps_b[i] < -EDGE);
            if let Some(c) = gaps_c.as_mut() {
                side = side || [0, 2, 3, 5].iter().any(|&i| c[i] < 0.0);
                c[1] = inf;
            }
            gaps[1] = if side { inf } else { -inf };
        }
        if -UNDER - EDGE < gaps_b[1] && gaps_b[1] <= -EDGE {
            gaps_b[1] = inf; // started just under it
        }
        let argmin = |v: &[f64; 6], keep: &dyn Fn(usize) -> bool| {
            let mut best = usize::MAX;
            for i in 0..6 {
                if keep(i) && (best == usize::MAX || v[i] < v[best]) {
                    best = i;
                }
            }
            best
        };
        let mut face = if gaps_b.iter().any(|g| *g < -EDGE) {
            argmin(&gaps, &|i| gaps_b[i] < -EDGE)
        } else if let Some(c) = gaps_c.filter(|c| c.iter().any(|g| *g < 0.0)) {
            argmin(&c, &|_| true)
        } else {
            argmin(&gaps_b, &|_| true)
        };
        let mut d = gaps[face];
        let mut inside = gaps.iter().all(|g| *g > -EDGE) && d > 0.0;
        if 0.0 < gaps[4] && gaps[4] <= SEAM {
            (face, d, inside) = (4, gaps[4], true);
        }
        // Deepest wins; of equals, the last.
        if inside && d > 0.0 && d >= out.depth[q as usize] {
            out.depth[q as usize] = d;
            out.normal[q as usize] = FACE_NORMALS[face];
        }
    }

    // -- shaped brushes: their solid columns --
    for (&q, &r) in query.iter().zip(row.iter()) {
        if grid.row_kind(r) & row_kind::SHAPED == 0 {
            continue;
        }
        let b = grid.row_bounds(r);
        let (l, h) = ([b[0], b[1], b[2]], [b[3], b[4], b[5]]);
        let (p, pb) = (points[q as usize], before[q as usize]);
        if !(p[0] > l[0] - EDGE && p[0] < h[0] + EDGE)
            || !(p[1] > l[1] - EDGE - UNDER && p[1] < h[1] + EDGE)
            || !(p[2] > l[2] - EDGE && p[2] < h[2] + EDGE)
        {
            continue;
        }
        let [x, y, z] = p;
        let step = 2.0;
        let (low, top) = grid.column(r, x, z);
        let centre_y = centres.map(|c| c[q as usize][1]);
        let mut under = low < y;
        if let Some(cy) = centre_y {
            under |= y > low - SEAM && y < cy;
        }
        if !(under && y < top) {
            continue;
        }
        let (bottom_x, top_x) = grid.column(r, x + step, z);
        let (bottom_z, top_z) = grid.column(r, x, z + step);
        let n = slope_normal(top, top_x, top_z, step);
        let up = top - y;
        let side = (x - l[0]).min(h[0] - x).min((z - l[2]).min(h[2] - z));
        let mut on_top = up <= SEAM || pb[1] >= top - SEAM;
        let below = match centre_y {
            Some(cy) => cy < low,
            None => pb[1] <= low,
        };
        let into = y - low;
        let mid = 0.5 * (low + top);
        on_top &= !(below && into < up && pb[1] < mid);
        if let Some(cy) = centre_y {
            on_top |= cy >= top;
        }
        let mut floor = on_top || up * n[1] <= side;
        let mut ceiling = !on_top && below && into > 0.0 && (into <= SEAM || pb[1] <= low + SEAM);
        let (mut n_low, mut d_low) = ([0.0; 3], 0.0);
        if ceiling {
            let s = slope_normal(low, bottom_x, bottom_z, step);
            n_low = [-s[0], -s[1], -s[2]];
            d_low = into * -n_low[1];
            ceiling = d_low <= side && d_low < up * n[1];
            floor &= !ceiling;
        }
        let back = [pb[0] - x, 0.0, pb[2] - z];
        let flat = (back[0] * back[0] + back[1] * back[1] + back[2] * back[2]).sqrt();
        let wall = flat.max(1e-9);
        let (nrm, d) = if ceiling {
            (n_low, d_low)
        } else if floor {
            (n, up * n[1])
        } else {
            (
                [back[0] / wall, back[1] / wall, back[2] / wall],
                flat.max(super::SLOP),
            )
        };
        if floor || ceiling || flat > 1e-6 {
            out.batch.push((q, d, nrm));
        }
    }
    out.keep_deepest();

    // -- terrain --
    out.lo.clear();
    let xs: Vec<f64> = points.iter().map(|p| p[0]).collect();
    let zs: Vec<f64> = points.iter().map(|p| p[2]).collect();
    if let Some(heights) = grid.terrain_heights(&xs, &zs) {
        for q in 0..m {
            let ht = heights[q];
            if !(ht.is_finite() && points[q][1] < ht) {
                continue;
            }
            let step = 2.0;
            let hx = grid
                .terrain_heights(&[xs[q] + step], &[zs[q]])
                .map_or(f64::NAN, |v| v[0]);
            let hz = grid
                .terrain_heights(&[xs[q]], &[zs[q] + step])
                .map_or(f64::NAN, |v| v[0]);
            let n = slope_normal(ht, hx, hz, step);
            out.batch.push((q as u32, (ht - points[q][1]) * n[1], n));
        }
        out.keep_deepest();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rigid::{qmat, SPHERE, UNTURNED};

    /// tests/physics/test_rigid.py: a box is its eight corners, a cylinder
    /// two rims of eight, a sphere fourteen points at its radius.
    #[test]
    fn point_counts_and_reach() {
        let id = qmat(UNTURNED);
        let mut out = Vec::new();
        points(BOX, [1.0, 2.0, 3.0], &id, [0.0, 1.0, 0.0], &mut out);
        assert_eq!(out.len(), 8);
        assert_eq!(out[0], [-1.0, -2.0, -3.0]);
        assert_eq!(out[7], [1.0, 2.0, 3.0]);
        out.clear();
        points(CYLINDER, [2.0, 5.0, 2.0], &id, [0.0, 1.0, 0.0], &mut out);
        assert_eq!(out.len(), 16);
        assert_eq!(out[0], [2.0, -5.0, 0.0]);
        assert_eq!(out[8], [2.0, 5.0, 0.0]);
        out.clear();
        points(SPHERE, [3.0; 3], &id, [0.0, 1.0, 0.0], &mut out);
        assert_eq!(out.len(), 14);
        for p in &out {
            assert!(((p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt() - 3.0).abs() < 1e-12);
        }
    }
}
