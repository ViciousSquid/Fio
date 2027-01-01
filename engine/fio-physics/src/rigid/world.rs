//! Contact points against the world.
//!
//! Python reference: `engine/physics/rigid.py` -- `_points` (a shape's
//! contact points), `world_contacts` with `_box_contacts_small` (boxes),
//! its shaped-brush columns, `curve_contacts` (in `curves.rs`), its
//! terrain, `_seconds` (`sides=True`), `_face` and `_keep_deepest`.
//!
//! Doom 3 (dhewm3) gathers a rigid body's contacts with the world through
//! `idClip::Contacts` from `idPhysics_RigidBody::EvaluateContacts`: a
//! `contactInfo_t` (point, normal, depth) per touching feature of its
//! clip model. Soma's shapes are point sets instead, and a contact is a
//! point found inside the world: `world_contacts` is that gathering, the
//! second contacts (`sides`) the extra feature Doom 3's polygon contacts
//! give at a wall's foot.
//!
//! One function serves both of Python's paths (the loop under
//! `WORLD_VECTOR_FROM` pairs and NumPy above it): they meet the same faces
//! with the same arithmetic per point-box pair (subtractions only), which
//! is what is written here. The broad phase is the grid's (`box_pairs`);
//! nothing is all-pairs. All buffers live in [`WorldContacts`] and are
//! reused call to call.
//!
//! A tilted cylinder's rim phase in [`points`] is NumPy's vectorised
//! `arctan2` ([`super::svml::atan2`]), not libm's: on an AVX-512 machine
//! they differ in the last bit for a few percent of arguments.

use super::carry::Motion;
use super::{Mat3, BOX, CYLINDER};
use crate::grid::{kind as row_kind, SpatialGrid};
use fio_geometry::kinds::PASS_PROPS;
use fio_math::det;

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
            // einsum('nji,nj->ni'): the strided sum, started at +0.0 (so a
            // zero is +0.0, which decides atan2's side at pi).
            let n = [-up[0], -up[1], -up[2]];
            let down = [
                ((0.0 + rotation[0][0] * n[0]) + rotation[1][0] * n[1]) + rotation[2][0] * n[2],
                ((0.0 + rotation[0][1] * n[0]) + rotation[1][1] * n[1]) + rotation[2][1] * n[2],
                ((0.0 + rotation[0][2] * n[0]) + rotation[1][2] * n[1]) + rotation[2][2] * n[2],
            ];
            let phase = if det::hypot(down[0], down[2]) > 1e-3 {
                super::svml::atan2(down[2], down[0])
            } else {
                0.0
            };
            for y in [-1.0, 1.0] {
                for k in 0..RIM_POINTS {
                    let angle = phase + k as f64 * (2.0 * std::f64::consts::PI / RIM_POINTS as f64);
                    out.push([
                        half[0] * det::cos(angle),
                        half[1] * y,
                        half[2] * det::sin(angle),
                    ]);
                }
            }
        }
        _ => {
            let radius = half[0].max(half[1]).max(half[2]);
            for d in sphere_dirs() {
                let w = [radius * d[0], radius * d[1], radius * d[2]];
                // einsum('nji,nkj->nki'): the world direction in the body
                // frame (strided sum, started at +0.0).
                out.push([
                    ((0.0 + rotation[0][0] * w[0]) + rotation[1][0] * w[1]) + rotation[2][0] * w[2],
                    ((0.0 + rotation[0][1] * w[0]) + rotation[1][1] * w[1]) + rotation[2][1] * w[2],
                    ((0.0 + rotation[0][2] * w[0]) + rotation[1][2] * w[1]) + rotation[2][2] * w[2],
                ]);
            }
        }
    }
}

/// `_slope_normal` for one column. (`np.linalg.norm(n, axis=1)` of an
/// `(m, 3)` array sums the squares left to right.)
pub fn slope_normal(top: f64, top_x: f64, top_z: f64, step: f64) -> [f64; 3] {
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
    let len = norm_rows(n);
    [n[0] / len, n[1] / len, n[2] / len]
}

/// `np.linalg.norm(v, axis=1)` for one row of an `(m, 3)` array: the
/// squares summed left to right, then the root.
#[inline]
pub fn norm_rows(v: [f64; 3]) -> f64 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

/// `np.einsum('ij,ij->i', a, b)` (and `'nj,nj->n'`, `'ktj,tj->kt'`,
/// `'nij,nj->ni'`: every einsum whose summed index is the contiguous last
/// one) for one row of three: NumPy's kernel adds the products in two
/// lanes started at `+0.0`, as `((0 + p0) + p2) + (0 + p1)` -- `(p0 + p2) +
/// p1`, never `-0.0`. Measured on the reference machine against every
/// other order.
#[inline]
pub fn dot_np(a: [f64; 3], b: [f64; 3]) -> f64 {
    let (p0, p1, p2) = (a[0] * b[0], a[1] * b[1], a[2] * b[2]);
    ((0.0 + p0) + p2) + (0.0 + p1)
}

/// `np.einsum('nij,nj->ni', R, v)` for one row: `R @ v`, each component
/// summed as [`dot_np`].
#[inline]
pub fn mat_vec_np(m: &Mat3, v: [f64; 3]) -> [f64; 3] {
    [dot_np(m[0], v), dot_np(m[1], v), dot_np(m[2], v)]
}

/// `np.einsum('nji,nj->ni', R, v)` for one row, and a Python loop's
/// `R[0][i]*v[0] + R[1][i]*v[1] + R[2][i]*v[2]`: `R^T v`, summed left to
/// right (the summed index is not the contiguous one).
#[inline]
pub fn mat_t_vec(m: &Mat3, v: [f64; 3]) -> [f64; 3] {
    [
        m[0][0] * v[0] + m[1][0] * v[1] + m[2][0] * v[2],
        m[0][1] * v[0] + m[1][1] * v[1] + m[2][1] * v[2],
        m[0][2] * v[0] + m[1][2] * v[1] + m[2][2] * v[2],
    ]
}

/// One contact waiting for `_keep_deepest`: `(point, depth, normal)`.
pub type Found = (usize, f64, [f64; 3]);

/// `_keep_deepest(depth, normal, index, d, n)` over `batch` (emptied):
/// written in order of depth (a stable sort), each where it is deeper than
/// what its point held before the call. `snapshot` is scratch.
pub fn keep_deepest(
    depth: &mut [f64],
    normal: &mut [[f64; 3]],
    batch: &mut Vec<Found>,
    snapshot: &mut Vec<f64>,
) {
    if batch.is_empty() {
        return;
    }
    // NumPy's stable argsort puts NaN last; nothing here makes one.
    batch.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
    snapshot.clear();
    snapshot.extend(batch.iter().map(|&(q, _, _)| depth[q]));
    for (k, &(q, d, n)) in batch.iter().enumerate() {
        if d > snapshot[k] {
            depth[q] = d;
            normal[q] = n;
        }
    }
    batch.clear();
}

/// What a world query asks besides the points (`world_contacts`' keyword
/// arguments).
#[derive(Clone, Copy, Debug, Default)]
pub struct Query<'a> {
    /// `sides=True`: also the second contacts (`_seconds`).
    pub sides: bool,
    /// Each point's body's centre.
    pub centres: Option<&'a [[f64; 3]]>,
    /// Where each point's body's centre was at the start of the step (the
    /// side of a curve's surface it is on).
    pub centres_before: Option<&'a [[f64; 3]]>,
    /// The movers that moved in the step, and per point how much of their
    /// way was still ahead at the start of the substep: a point has come
    /// into one from where it was *against the mover* (Rust only).
    pub moved: &'a [Motion],
    pub left: &'a [f64],
}

/// `world_contacts`' result and its scratch space.
#[derive(Debug, Default)]
pub struct WorldContacts {
    /// Per point: how deep it is in the world (0: clear).
    pub depth: Vec<f64>,
    /// Per point: the normal out of what it is in.
    pub normal: Vec<[f64; 3]>,
    /// With `sides`: `_seconds`' `(index, depth, normal)` -- a second
    /// contact for each point whose first is a floor and which is also in
    /// a box's side.
    pub second: Vec<usize>,
    pub s_depth: Vec<f64>,
    pub s_normal: Vec<[f64; 3]>,
    /// `(point, which of the query's moved)` of the points whose contact is
    /// with one of those.
    pub met: Vec<(u32, u32)>,
    on_moved: Vec<(u32, u32, f64, [f64; 3])>,
    side_depth: Vec<f64>,
    side_normal: Vec<[f64; 3]>,
    lo: Vec<[f64; 3]>,
    hi: Vec<[f64; 3]>,
    /// `(point, row)` of the boxes a point is in, or just off.
    pairs: Vec<(u32, u32)>,
    batch: Vec<Found>,
    snapshot: Vec<f64>,
    pub(crate) curve: super::curves::CurveScratch,
    /// Runs of the points, each on whichever core took it.
    parts: Vec<WorldContacts>,
}

/// Points from which a query is shared between cores.
const POINTS_PARALLEL_FROM: usize = 2048;
/// Points a part holds at least.
const POINTS_A_PART: usize = 512;

/// `argmin` over six gaps, first of equals; `keep` false counts as `inf`
/// (`min(range(6), key=lambda i: gaps[i] if entered[i] else inf)`).
#[inline]
fn argmin6(v: &[f64; 6], keep: impl Fn(usize) -> bool) -> usize {
    let at = |i: usize| if keep(i) { v[i] } else { f64::INFINITY };
    let mut best = 0;
    for i in 1..6 {
        if at(i) < at(best) {
            best = i;
        }
    }
    best
}

/// `_face(gap, gap_before, gap_centre)` for one point: which face of a
/// world box it is against -- the one it came in through; already in, the
/// one its body is outside of; else the one it was nearest at the start.
/// `(inside, depth, face)`.
pub fn face(
    gap: &[f64; 6],
    gap_before: &[f64; 6],
    gap_centre: Option<&[f64; 6]>,
) -> (bool, f64, usize) {
    let face = if gap_before.iter().any(|g| *g < -EDGE) {
        argmin6(gap, |i| gap_before[i] < -EDGE)
    } else if let Some(c) = gap_centre.filter(|c| c.iter().any(|g| *g < 0.0)) {
        argmin6(c, |_| true)
    } else {
        argmin6(gap_before, |_| true)
    };
    let d = gap[face];
    (gap.iter().all(|g| *g > -EDGE) && d > 0.0, d, face)
}

/// `world_contacts(grid, points, before, centres=centres)`: for each point,
/// how deep it is in the world and the normal out. `before` is where each
/// point was at the start of the step; `centres`, each point's body's
/// centre. (No sides; see [`world_contacts_with`].)
pub fn world_contacts(
    grid: &SpatialGrid,
    points: &[[f64; 3]],
    before: &[[f64; 3]],
    centres: Option<&[[f64; 3]]>,
    out: &mut WorldContacts,
) {
    world_contacts_with(
        grid,
        points,
        before,
        Query {
            centres,
            ..Query::default()
        },
        out,
    );
}

/// `world_contacts(grid, points, before, sides, centres, centres_before)`.
/// `out.depth` / `out.normal` per point; with `query.sides`, `out.second`,
/// `out.s_depth`, `out.s_normal` too (else they are left empty).
pub fn world_contacts_with(
    grid: &SpatialGrid,
    points: &[[f64; 3]],
    before: &[[f64; 3]],
    query: Query<'_>,
    out: &mut WorldContacts,
) {
    let m = points.len();
    let cores = fio_par::team_size();
    // A curve's points are asked together (`curve_contacts`).
    if cores == 1 || m < POINTS_PARALLEL_FROM || grid.any_curves() {
        contacts_of(grid, points, before, query, out);
        return;
    }
    // Every point stands alone, so a run of them goes to each core, and
    // the answers are laid end to end.
    let parts = (m / POINTS_A_PART).min(2 * cores);
    out.parts.resize_with(parts, WorldContacts::default);
    let run = |k: usize| m * k / parts..m * (k + 1) / parts;
    fio_par::for_each_mut(&mut out.parts, 2, |k, part| {
        let r = run(k);
        let query = Query {
            sides: query.sides,
            centres: query.centres.map(|c| &c[r.clone()]),
            centres_before: query.centres_before.map(|c| &c[r.clone()]),
            moved: query.moved,
            left: query.left.get(r.clone()).unwrap_or(&[]),
        };
        contacts_of(grid, &points[r.clone()], &before[r], query, part);
    });
    out.depth.clear();
    out.normal.clear();
    out.second.clear();
    out.s_depth.clear();
    out.s_normal.clear();
    out.met.clear();
    for (k, part) in out.parts.iter().enumerate() {
        let from = run(k).start;
        out.depth.extend_from_slice(&part.depth);
        out.normal.extend_from_slice(&part.normal);
        out.second.extend(part.second.iter().map(|q| from + q));
        out.s_depth.extend_from_slice(&part.s_depth);
        out.s_normal.extend_from_slice(&part.s_normal);
        out.met
            .extend(part.met.iter().map(|&(q, m)| (from as u32 + q, m)));
    }
}

/// [`world_contacts_with`] of a run of points.
fn contacts_of(
    grid: &SpatialGrid,
    points: &[[f64; 3]],
    before: &[[f64; 3]],
    query: Query<'_>,
    out: &mut WorldContacts,
) {
    let m = points.len();
    let Query {
        sides,
        centres,
        centres_before,
        moved,
        left,
    } = query;
    out.depth.clear();
    out.depth.resize(m, 0.0);
    out.normal.clear();
    out.normal.resize(m, [0.0; 3]);
    out.side_depth.clear();
    out.side_normal.clear();
    if sides {
        out.side_depth.resize(m, 0.0);
        out.side_normal.resize(m, [0.0; 3]);
    }
    out.second.clear();
    out.s_depth.clear();
    out.s_normal.clear();
    out.met.clear();
    out.on_moved.clear();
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
    // Those whose box the point is in, or just off: all that a solid box or
    // column is met by.
    out.pairs.clear();
    let near = &mut out.pairs;
    grid.visit_box_pairs(&out.lo, &out.hi, PASS_PROPS, |q, r| {
        let (p, b) = (&points[q as usize], grid.row_bounds(r));
        if p[0] > b[0] - EDGE
            && p[0] < b[3] + EDGE
            && p[2] > b[2] - EDGE
            && p[2] < b[5] + EDGE
            && p[1] > b[1] - EDGE - UNDER
            && p[1] < b[4] + EDGE
        {
            near.push((q, r));
        }
    });

    // -- boxes (`_box_contacts_small`; the NumPy path meets the same faces
    // with the same subtractions) --
    let inf = f64::INFINITY;
    for &(q, r) in &out.pairs {
        if grid.row_kind(r) & row_kind::SHAPED != 0 {
            continue;
        }
        let q = q as usize;
        let b = grid.row_bounds(r);
        let (l, h) = ([b[0], b[1], b[2]], [b[3], b[4], b[5]]);
        let (p, pb) = (points[q], before[q]);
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
        let mut gaps_c = centres.map(|c| c[q]).map(|c| {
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
        let (mut inside, mut d, mut f) = face(&gaps, &gaps_b, gaps_c.as_ref());
        if 0.0 < gaps[4] && gaps[4] <= SEAM {
            (f, d, inside) = (4, gaps[4], true);
        }
        if !inside {
            continue;
        }
        // Deepest wins; of equals, the last (as `_keep_deepest`).
        if d > 0.0 && d >= out.depth[q] {
            out.depth[q] = d;
            out.normal[q] = FACE_NORMALS[f];
        }
        if sides && f % 3 != 1 && d > 0.0 && d >= out.side_depth[q] {
            out.side_depth[q] = d;
            out.side_normal[q] = FACE_NORMALS[f];
        }
    }

    // -- shaped brushes: their solid columns (a curve's mesh is a surface
    // with no inside: met triangle by triangle) --
    for &(q, r) in &out.pairs {
        if grid.row_kind(r) & row_kind::SHAPED == 0 || grid.row_curve(r) {
            continue;
        }
        let q = q as usize;
        let b = grid.row_bounds(r);
        let (l, h) = ([b[0], b[1], b[2]], [b[3], b[4], b[5]]);
        let (p, mut pb) = (points[q], before[q]);
        let mover = moved.iter().position(|m| m.row == r);
        if let Some(m) = mover {
            pb = moved[m].after_part(pb, left[q]);
        }
        let [x, y, z] = p;
        let step = 2.0;
        let (low, top) = grid.column(r, x, z);
        let centre_y = centres.map(|c| c[q][1]);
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
        // (Rust only.) Beside it: the point came in through an upright side,
        // or its body is still outside one. `side` is as far as the sides of
        // its *box*, and so a diagonal wall's low piece lifted a drum pushed
        // at it out through its top, into the piece above.
        let over = |at: [f64; 3]| !grid.column(r, at[0], at[2]).1.is_nan();
        let came_in = !over(pb);
        let centre = centres.map(|c| c[q]).filter(|c| !over(*c));
        let beside = !on_top && mover.is_none() && (came_in || centre.is_some());
        let mut floor = on_top || (!beside && up * n[1] <= side);
        let mut ceiling = !on_top && below && into > 0.0 && (into <= SEAM || pb[1] <= low + SEAM);
        let (mut n_low, mut d_low) = ([0.0; 3], 0.0);
        if ceiling {
            let s = slope_normal(low, bottom_x, bottom_z, step);
            n_low = [-s[0], -s[1], -s[2]];
            d_low = into * -n_low[1];
            ceiling = d_low <= side && d_low < up * n[1];
            floor &= !ceiling;
        }
        let back = match centre {
            Some(c) if beside && !came_in => [c[0] - x, 0.0, c[2] - z],
            _ => [pb[0] - x, 0.0, pb[2] - z],
        };
        let flat = norm_rows(back);
        let wall = flat.max(1e-9);
        // Out of a wall that came to the point: as far as it is in, not as
        // far as the wall came.
        let flat = match mover {
            Some(_) if !floor && !ceiling => flat * way_out(grid, r, p, back),
            None if beside && !came_in && !floor && !ceiling => flat * way_out(grid, r, p, back),
            _ => flat,
        };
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
            if let Some(m) = mover {
                out.on_moved.push((q as u32, m as u32, d, nrm));
            }
        }
    }
    keep_deepest(
        &mut out.depth,
        &mut out.normal,
        &mut out.batch,
        &mut out.snapshot,
    );

    // -- curves --
    if grid.any_curves() {
        let (side_depth, side_normal) = if sides {
            (
                Some(&mut out.side_depth[..]),
                Some(&mut out.side_normal[..]),
            )
        } else {
            (None, None)
        };
        super::curves::curve_contacts(
            grid,
            points,
            before,
            centres,
            centres_before,
            &mut out.depth,
            &mut out.normal,
            side_depth,
            side_normal,
            &mut out.curve,
        );
    }

    // -- terrain --
    if let Some(terrain) = grid.terrain() {
        let step = 2.0;
        // `grid.terrain_heights`: the batch query.
        let at = |x: f64, z: f64| terrain.height_in_batch(x, z);
        let sides = terrain.has_sides();
        for (q, p) in points.iter().enumerate() {
            if let Some(w) = sides
                .then(|| terrain.side_at(p[0], p[1], p[2], 0.0, 0.0))
                .flatten()
            {
                out.batch.push((q, w.depth, [w.way[0], 0.0, w.way[1]]));
                continue;
            }
            let ht = at(p[0], p[2]);
            if !(ht.is_finite() && p[1] < ht) {
                continue;
            }
            let n = slope_normal(ht, at(p[0] + step, p[2]), at(p[0], p[2] + step), step);
            out.batch.push((q, (ht - p[1]) * n[1], n));
        }
        keep_deepest(
            &mut out.depth,
            &mut out.normal,
            &mut out.batch,
            &mut out.snapshot,
        );
    }
    if sides {
        seconds(out);
    }
    for k in 0..out.on_moved.len() {
        let (q, m, d, n) = out.on_moved[k];
        if out.depth[q as usize] == d && out.normal[q as usize] == n {
            out.met.push((q, m));
        }
    }
    // (Two movers with the same face: the first.)
    out.met.sort_unstable();
    out.met.dedup_by_key(|m| m.0);
}

/// The share of the way `back` (level) at which `p`, in row `r`, is out of
/// it, near enough; all of it when that is not out.
fn way_out(grid: &SpatialGrid, r: u32, p: [f64; 3], back: [f64; 3]) -> f64 {
    let (mut inside, mut out) = (0.0, 1.0);
    for _ in 0..8 {
        let t = 0.5 * (inside + out);
        if grid.solid_at(r, [p[0] + back[0] * t, p[1], p[2] + back[2] * t]) {
            inside = t;
        } else {
            out = t;
        }
    }
    out
}

/// `_seconds`: the side contacts of points whose deepest contact is a floor.
fn seconds(out: &mut WorldContacts) {
    for q in 0..out.depth.len() {
        if out.side_depth[q] > 0.0 && out.normal[q][1] > 0.5 && out.depth[q] > 0.0 {
            out.second.push(q);
            out.s_depth.push(out.side_depth[q]);
            out.s_normal.push(out.side_normal[q]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rigid::{qmat, SPHERE, UNTURNED};

    /// Only an entered face whose gap is finite... and when every entered
    /// gap is infinite, Python's `min(range(6), key=...)` answers face 0.
    #[test]
    fn face_follows_pythons_argmin() {
        let inf = f64::INFINITY;
        // Came in through -x: that face, however deep the others.
        let (inside, d, f) = face(
            &[1.0, 5.0, 5.0, 9.0, 0.5, 5.0],
            &[-1.0, 5.0, 5.0, 9.0, 0.5, 5.0],
            None,
        );
        assert_eq!((inside, d, f), (true, 1.0, 0));
        // Entered only through a face whose gap is now inf: face 0.
        let (_, d, f) = face(
            &[3.0, inf, 5.0, 9.0, 0.5, 5.0],
            &[1.0, -4.0, 5.0, 9.0, 0.5, 5.0],
            None,
        );
        assert_eq!((d, f), (3.0, 0));
        // Not entered, centre outside +z: the centre's nearest face.
        let (_, _, f) = face(&[3.0; 6], &[3.0; 6], Some(&[2.0, 2.0, 2.0, 2.0, 2.0, -1.0]));
        assert_eq!(f, 5);
    }

    #[test]
    fn keep_deepest_is_stable_and_deeper_than_before() {
        let mut depth = vec![0.0, 2.0];
        let mut normal = vec![[0.0; 3]; 2];
        let mut batch = vec![
            (0, 1.0, [1.0, 0.0, 0.0]),
            (0, 1.0, [0.0, 1.0, 0.0]),
            (1, 1.5, [0.0, 0.0, 1.0]),
            (0, 0.5, [0.0, 0.0, 1.0]),
        ];
        let mut snap = Vec::new();
        keep_deepest(&mut depth, &mut normal, &mut batch, &mut snap);
        // Of equals the last; nothing shallower than the point held.
        assert_eq!((depth[0], normal[0]), (1.0, [0.0, 1.0, 0.0]));
        assert_eq!((depth[1], normal[1]), (2.0, [0.0; 3]));
        assert!(batch.is_empty());
    }

    /// NumPy's einsum never sums to `-0.0`; the order is `(p0 + p2) + p1`.
    #[test]
    fn dot_np_order_and_zero() {
        let d = dot_np([-1.0, 0.0, 0.0], [0.0, 5.0, 0.0]);
        assert!(d == 0.0 && d.is_sign_positive());
        let (a, b) = ([1e16, 1.0, -1e16], [1.0, 1.0, 1.0]);
        assert_eq!(dot_np(a, b), 1.0);
    }

    /// A point under a flat terrain is as deep as it is under it, pushed
    /// straight up; a point over it is clear; no second contacts.
    #[test]
    fn terrain_contacts() {
        let mut grid = SpatialGrid::new();
        grid.set_terrain(Some(std::sync::Arc::new(crate::FlatTerrain {
            height: 10.0,
            solid: true,
        })));
        let pts = [[0.0, 7.0, 0.0], [5.0, 12.0, 5.0]];
        let mut out = WorldContacts::default();
        world_contacts_with(
            &grid,
            &pts,
            &pts,
            Query {
                sides: true,
                ..Query::default()
            },
            &mut out,
        );
        assert_eq!(out.depth, vec![3.0, 0.0]);
        assert_eq!(out.normal[0], [0.0, 1.0, 0.0]);
        assert!(out.second.is_empty());
    }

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
