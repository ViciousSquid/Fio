//! Contacts with the curves' surfaces.
//!
//! Doom 3 collides with patches as triangle meshes in its collision model
//! (`idCollisionModelManager`, through `idClip`); Soma meets a curve's
//! rough mesh as a two-sided surface, triangle by triangle.
//!
//! Python reference: `engine/physics/rigid.py` -- `_curve_triangles`,
//! `_over_triangles`, `_over_each`, `_curve_pairs`, `curve_contacts`,
//! `_curve_crossings`.
//!
//! A solid curve collides as its rough triangle mesh
//! (`LogicCollision.build_curve_collision_brushes`), which Python files in
//! the spatial grid as a row flagged `curves`. In the Rust grid those rows
//! are [`CurveRows`], held by the grid ([`SpatialGrid::set_curves`]) as
//! the terrain is: each with the cells it is filed in, its row box
//! (`rows.lo` / `rows.hi`) and its triangles prepared once
//! (`_curve_triangles`, which Python keeps on the proxy). The broad phase,
//! [`CurveRows::pairs`], is `_curve_pairs`: `box_pairs` (each query box's
//! cells against the row's) less those further than `CURVE_REACH` from its
//! row box.
//!
//! Sums of three products are NumPy's einsum order ([`dot_np`]).

use super::world::{dot_np, keep_deepest, norm_rows, Found};
use super::SLOP;
use crate::grid::SpatialGrid;
use crate::mesh::MeshWorld;
use fio_world::spatial::cell_range;

/// `CURVE_REACH`: how far behind a curve's surface a point may be and
/// still be pushed back out of it.
pub const CURVE_REACH: f64 = 24.0;
/// `_CURVE_EDGE`: barycentric slack.
pub const CURVE_EDGE: f64 = 1e-3;

/// One curve's collision mesh as a grid row.
#[derive(Clone, Debug, Default)]
pub struct CurveRow {
    /// The grid cells it is filed under: `(cx0, cz0, cx1, cz1)`.
    pub cells: (i64, i64, i64, i64),
    /// `rows.lo[row]`, `rows.hi[row]`: its mesh box (`_mesh_box`'s centre
    /// -/+ half).
    pub lo: [f64; 3],
    pub hi: [f64; 3],
    /// `_curve_triangles`: a corner, its two edges, the unit normal and
    /// the barycentric terms, of each triangle that is not a sliver.
    pub a: Vec<[f64; 3]>,
    pub e1: Vec<[f64; 3]>,
    pub e2: Vec<[f64; 3]>,
    pub n: Vec<[f64; 3]>,
    pub d00: Vec<f64>,
    pub d01: Vec<f64>,
    pub d11: Vec<f64>,
    pub inv: Vec<f64>,
}

impl CurveRow {
    /// `_curve_triangles` of a mesh: `verts` three corners a triangle.
    pub fn new(verts: &[[[f64; 3]; 3]], bounds: ([f64; 3], [f64; 3]), cell_size: f64) -> CurveRow {
        let (lo, hi) = bounds;
        let c = [(lo[0] + hi[0]) * 0.5, (lo[1] + hi[1]) * 0.5, (lo[2] + hi[2]) * 0.5];
        let h = [(hi[0] - lo[0]) * 0.5, (hi[1] - lo[1]) * 0.5, (hi[2] - lo[2]) * 0.5];
        let mut row = CurveRow {
            cells: cell_range(c[0] - h[0], c[2] - h[2], c[0] + h[0], c[2] + h[2], cell_size),
            lo: [c[0] - h[0], c[1] - h[1], c[2] - h[2]],
            hi: [c[0] + h[0], c[1] + h[1], c[2] + h[2]],
            ..CurveRow::default()
        };
        for v in verts {
            let a = v[0];
            let e1 = sub(v[1], a);
            let e2 = sub(v[2], a);
            // np.cross: each component's two products, then the difference.
            let n = [
                e1[1] * e2[2] - e1[2] * e2[1],
                e1[2] * e2[0] - e1[0] * e2[2],
                e1[0] * e2[1] - e1[1] * e2[0],
            ];
            let length = norm_rows(n);
            if !(length > 1e-9) {
                continue; // no degenerate slivers
            }
            let d00 = dot_np(e1, e1);
            let d01 = dot_np(e1, e2);
            let d11 = dot_np(e2, e2);
            row.a.push(a);
            row.e1.push(e1);
            row.e2.push(e2);
            row.n.push([n[0] / length, n[1] / length, n[2] / length]);
            row.d00.push(d00);
            row.d01.push(d01);
            row.d11.push(d11);
            row.inv.push(1.0 / (d00 * d11 - d01 * d01));
        }
        row
    }

    /// Whether `p` lies over (projects into) triangle `t`
    /// (`_over_triangles` / `_over_each` for one pair).
    #[inline]
    pub fn over(&self, p: [f64; 3], t: usize) -> bool {
        let v = sub(p, self.a[t]);
        let d20 = dot_np(v, self.e1[t]);
        let d21 = dot_np(v, self.e2[t]);
        let bv = (self.d11[t] * d20 - self.d01[t] * d21) * self.inv[t];
        let bw = (self.d00[t] * d21 - self.d01[t] * d20) * self.inv[t];
        bv >= -CURVE_EDGE && bw >= -CURVE_EDGE && bv + bw <= 1.0 + CURVE_EDGE
    }

    /// Signed distance of `p` from triangle `t`'s plane.
    #[inline]
    fn side(&self, p: [f64; 3], t: usize) -> f64 {
        dot_np(sub(p, self.a[t]), self.n[t])
    }
}

/// The grid's curve rows, in the grid's row order.
#[derive(Clone, Debug, Default)]
pub struct CurveRows {
    pub rows: Vec<CurveRow>,
    pub cell_size: f64,
    /// Their boxes (`_mesh_box`: centre and half), in filing order: what the
    /// grid files for the readers that ask it of boxes alone (monsters,
    /// sight, a ray down).
    pub filed: Vec<fio_geometry::placement::CentreHalf>,
}

impl CurveRows {
    /// The rows of a session's solid curves (`build_curve_collision_brushes`'
    /// proxies), ordered as Python's `_CellRows` numbers them: by the first
    /// grid cell (x, then z) each is filed in, then in filing order.
    pub fn from_meshes(meshes: &MeshWorld) -> CurveRows {
        let cs = meshes.cell_size;
        let mut rows: Vec<CurveRow> = meshes
            .proxies
            .iter()
            .map(|p| {
                let verts: Vec<[[f64; 3]; 3]> = p.triangles.iter().map(|t| t.0).collect();
                CurveRow::new(&verts, p.bounds, cs)
            })
            .collect();
        let filed = rows
            .iter()
            .zip(&meshes.proxies)
            .map(|(_, p)| {
                let (lo, hi) = p.bounds;
                let c = |k: usize| (lo[k] + hi[k]) * 0.5;
                let h = |k: usize| (hi[k] - lo[k]) * 0.5;
                [c(0), c(1), c(2), h(0), h(1), h(2)]
            })
            .collect();
        rows.sort_by_key(|r| (r.cells.0, r.cells.1));
        CurveRows { rows, cell_size: cs, filed }
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// `_curve_pairs(grid, lo, hi)` for row `r`: whether box `lo..hi` is
    /// paired with it (shares a grid cell) and near it.
    #[inline]
    pub fn near(&self, r: usize, lo: [f64; 3], hi: [f64; 3]) -> bool {
        let row = &self.rows[r];
        let cs = self.cell_size;
        let (cx0, cz0, cx1, cz1) = row.cells;
        let (qx0, qz0) = ((lo[0] / cs).floor(), (lo[2] / cs).floor());
        let (qx1, qz1) = ((hi[0] / cs).floor(), (hi[2] / cs).floor());
        if !(qx0 <= cx1 as f64 && qx1 >= cx0 as f64 && qz0 <= cz1 as f64 && qz1 >= cz0 as f64) {
            return false;
        }
        (0..3).all(|k| lo[k] <= row.hi[k] + CURVE_REACH && row.lo[k] - CURVE_REACH <= hi[k])
    }
}

#[inline]
fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// Scratch for the curve passes.
#[derive(Debug, Default)]
pub struct CurveScratch {
    batch: Vec<Found>,
    side: Vec<Found>,
    snapshot: Vec<f64>,
}

/// `curve_contacts(grid, points, before, centres, depth, normal,
/// side_depth, side_normal, centres_before)`: contacts of `points` with the
/// curves' surfaces, written into `depth` / `normal` (and the side arrays,
/// when given: a wall-like contact) where deeper.
#[allow(clippy::too_many_arguments)]
pub fn curve_contacts(
    grid: &SpatialGrid,
    points: &[[f64; 3]],
    before: &[[f64; 3]],
    centres: Option<&[[f64; 3]]>,
    centres_before: Option<&[[f64; 3]]>,
    depth: &mut [f64],
    normal: &mut [[f64; 3]],
    mut side_depth: Option<&mut [f64]>,
    mut side_normal: Option<&mut [[f64; 3]]>,
    scratch: &mut CurveScratch,
) {
    let Some(curves) = grid.curves() else { return };
    if points.is_empty() {
        return;
    }
    let reference = centres_before.or(centres);
    let pad = CURVE_REACH;
    for (r, row) in curves.rows.iter().enumerate() {
        if row.a.is_empty() {
            continue;
        }
        for (q, &p) in points.iter().enumerate() {
            let lo = [p[0] - pad, p[1] - pad, p[2] - pad];
            let hi = [p[0] + pad, p[1] + pad, p[2] + pad];
            if !curves.near(r, lo, hi) {
                continue;
            }
            let b = before[q];
            for t in 0..row.a.len() {
                let s_p = row.side(p, t);
                let s_b = row.side(b, t);
                let s_ref = match reference {
                    None => s_b,
                    Some(c) => {
                        let s_c = row.side(c[q], t);
                        if s_c.abs() < 1e-6 {
                            s_b
                        } else {
                            s_c
                        }
                    }
                };
                let sign = if s_ref >= 0.0 { 1.0 } else { -1.0 };
                let ahead = sign * s_p;
                if !(ahead < 0.0 && ahead > -CURVE_REACH) {
                    continue;
                }
                let mut over = row.over(p, t);
                if !over && sign * s_b >= 0.0 {
                    // Come through it this substep: where the move crossed.
                    let share = s_b / (s_b - s_p);
                    let at = [
                        b[0] + (p[0] - b[0]) * share,
                        b[1] + (p[1] - b[1]) * share,
                        b[2] + (p[2] - b[2]) * share,
                    ];
                    over = row.over(at, t);
                }
                if !over {
                    continue;
                }
                let n = row.n[t];
                let nrm = [sign * n[0], sign * n[1], sign * n[2]];
                scratch.batch.push((q, -ahead, nrm));
                if side_depth.is_some() && nrm[1].abs() <= 0.5 {
                    scratch.side.push((q, -ahead, nrm));
                }
            }
        }
        keep_deepest(depth, normal, &mut scratch.batch, &mut scratch.snapshot);
        if let (Some(sd), Some(sn)) = (side_depth.as_deref_mut(), side_normal.as_deref_mut()) {
            keep_deepest(sd, sn, &mut scratch.side, &mut scratch.snapshot);
        }
        scratch.side.clear();
    }
}

/// `_curve_crossings(times, grid, points, before, index, seam)`: each of
/// `points` whose move from `before` went through a curve's triangle
/// further than `seam` gets, in `times[index[k]]`, the share of its move at
/// which it is just past the surface.
pub fn curve_crossings(
    times: &mut [f64],
    grid: &SpatialGrid,
    points: &[[f64; 3]],
    before: &[[f64; 3]],
    index: &[usize],
    seam: f64,
) {
    let Some(curves) = grid.curves() else { return };
    for (r, row) in curves.rows.iter().enumerate() {
        if row.a.is_empty() {
            continue;
        }
        for (k, (&p, &b)) in points.iter().zip(before).enumerate() {
            let lo = [p[0].min(b[0]), p[1].min(b[1]), p[2].min(b[2])];
            let hi = [p[0].max(b[0]), p[1].max(b[1]), p[2].max(b[2])];
            if !curves.near(r, lo, hi) {
                continue;
            }
            let mv = sub(p, b);
            let length = norm_rows(mv).max(1e-9);
            for t in 0..row.a.len() {
                let s_p = row.side(p, t);
                let s_b = row.side(b, t);
                if !(s_b * s_p < 0.0) {
                    continue;
                }
                let span = s_b - s_p;
                let share = s_b / if span == 0.0 { 1.0 } else { span };
                let past = (1.0 - share) * length;
                if !(past > seam) {
                    continue;
                }
                let at = [b[0] + mv[0] * share, b[1] + mv[1] * share, b[2] + mv[2] * share];
                if !row.over(at, t) {
                    continue;
                }
                let when = (share + SLOP / length).min(1.0);
                let slot = &mut times[index[k]];
                if when < *slot {
                    *slot = when;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn floor_row() -> CurveRow {
        // Two triangles making a 100 x 100 square at y = 10.
        let v = [
            [[0.0, 10.0, 0.0], [0.0, 10.0, 100.0], [100.0, 10.0, 0.0]],
            [[100.0, 10.0, 0.0], [0.0, 10.0, 100.0], [100.0, 10.0, 100.0]],
            [[0.0, 10.0, 0.0], [0.0, 10.0, 0.0], [1.0, 10.0, 0.0]],
        ];
        CurveRow::new(&v, ([0.0, 10.0, 0.0], [100.0, 10.0, 100.0]), 512.0)
    }

    #[test]
    fn slivers_are_dropped_and_normals_are_unit() {
        let r = floor_row();
        assert_eq!(r.a.len(), 2);
        assert_eq!(r.n[0], [0.0, 1.0, 0.0]);
    }

    #[test]
    fn over_takes_the_shared_edge() {
        let r = floor_row();
        assert!(r.over([10.0, 50.0, 10.0], 0));
        assert!(!r.over([90.0, 50.0, 90.0], 0));
        assert!(r.over([50.0, 0.0, 50.0], 0) && r.over([50.0, 0.0, 50.0], 1));
    }
}
