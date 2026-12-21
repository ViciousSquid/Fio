//! A world box's edge running through a body.
//!
//! Doom 3 finds these as the edge contacts of its collision model
//! (`idClip::Contacts` over the brush's edges against the body's
//! polygons); Soma's shapes are points, so a world edge inside a body is
//! looked for separately here.
//!
//! Python reference: `engine/physics/rigid.py` -- `_world_edges` (its broad
//! phase, then NumPy) and `_world_edges_small` (the loop under
//! `EDGES_VECTOR_FROM` pairs). The two meet the same edges in the same
//! order but do not round alike: the loop adds a rotated vector's three
//! products left to right onto the centre and measures a cylinder's radial
//! distance with `math.hypot`; NumPy's `einsum('nij,nj->ni')` adds them as
//! `(p0 + p2) + p1` before the centre, and `np.hypot` is the platform's
//! `hypot`. Both are written here, picked by the pair count as Python
//! picks, so either path is matched to the bit.

use super::world::{dot_np, mat_t_vec, norm_rows, world_contacts, WorldContacts, EDGE, SEAM};
use super::{Mat3, BOX, CYLINDER, SLOP, SPHERE};
use crate::grid::{kind as row_kind, SpatialGrid};
use crate::num::py_hypot;
use fio_geometry::kinds::PASS_PROPS;
use fio_math::det;

/// `EDGES_VECTOR_FROM`: (body, box) pairs from which Python runs NumPy.
pub const EDGES_VECTOR_FROM: usize = 10;
/// `_TIE`.
pub const TIE: f64 = 1e-9;

/// `_CUBE_CORNERS`: picks of lo (0) or hi (1) per axis.
const CUBE_CORNERS: [[usize; 3]; 8] = [
    [0, 0, 0],
    [0, 0, 1],
    [0, 1, 0],
    [0, 1, 1],
    [1, 0, 0],
    [1, 0, 1],
    [1, 1, 0],
    [1, 1, 1],
];
/// `_CUBE_EDGES`.
const CUBE_EDGES: [(usize, usize); 12] = super::ledges::BOX_EDGES;
/// `_CUBE_EDGE_OUT`: out from each edge between its two faces.
const CUBE_EDGE_OUT: [[f64; 3]; 12] = [
    [-1.0, -1.0, 0.0],
    [-1.0, 0.0, -1.0],
    [0.0, -1.0, -1.0],
    [-1.0, 0.0, 1.0],
    [0.0, -1.0, 1.0],
    [-1.0, 1.0, 0.0],
    [0.0, 1.0, -1.0],
    [0.0, 1.0, 1.0],
    [1.0, -1.0, 0.0],
    [1.0, 0.0, -1.0],
    [1.0, 0.0, 1.0],
    [1.0, 1.0, 0.0],
];
/// `_CUBE_EDGE_ACROSS`: the two axes each edge does not run along.
const CUBE_EDGE_ACROSS: [(usize, usize); 12] = [
    (0, 1),
    (0, 2),
    (1, 2),
    (0, 2),
    (1, 2),
    (0, 1),
    (1, 2),
    (1, 2),
    (0, 1),
    (0, 2),
    (0, 2),
    (0, 1),
];

/// One edge found in a body: `(who, out, depth, a, d, t0, t1, out_of,
/// point)` of `_world_edges_small`'s `found`.
#[derive(Clone, Copy, Debug)]
struct Hit {
    who: usize,
    out: [f64; 3],
    depth: f64,
    a: [f64; 3],
    d: [f64; 3],
    t0: f64,
    t1: f64,
}

/// `_world_edges`' result (`(body, point, normal, depth)`; empty for
/// Python's None) and scratch.
#[derive(Debug, Default)]
pub struct WorldEdges {
    pub body: Vec<usize>,
    pub point: Vec<[f64; 3]>,
    pub normal: Vec<[f64; 3]>,
    pub depth: Vec<f64>,
    lo: Vec<[f64; 3]>,
    hi: Vec<[f64; 3]>,
    reach: Vec<f64>,
    pairs: Vec<(u32, (i64, i64, usize), u32)>,
    found: Vec<Hit>,
    probe: Vec<[f64; 3]>,
    contacts: WorldContacts,
}

/// `R @ v` onto `c`: the loop's `c[i] + R[i][0]*v[0] + R[i][1]*v[1] +
/// R[i][2]*v[2]`, or NumPy's `c + einsum('nij,nj->ni', R, v)`.
#[inline]
fn place(c: [f64; 3], r: &Mat3, v: [f64; 3], vector: bool) -> [f64; 3] {
    let mut out = [0.0; 3];
    for i in 0..3 {
        out[i] = if vector {
            c[i] + dot_np(r[i], v)
        } else {
            c[i] + r[i][0] * v[0] + r[i][1] * v[1] + r[i][2] * v[2]
        };
    }
    out
}

/// `R @ v`, negated: the normal (`-(R[i][0]*o[0] + ...)` or
/// `-einsum('nij,nj->ni', R, o)`).
#[inline]
fn turn_neg(r: &Mat3, v: [f64; 3], vector: bool) -> [f64; 3] {
    let mut out = [0.0; 3];
    for i in 0..3 {
        out[i] = -if vector {
            dot_np(r[i], v)
        } else {
            r[i][0] * v[0] + r[i][1] * v[1] + r[i][2] * v[2]
        };
    }
    out
}

/// `_world_edges(grid, kind, half, x, rotation, bodies_in)`: where an edge
/// of a world box runs through one of `bodies_in` (a post or a block's
/// corner in a body's face, which none of the body's own points is in).
/// The stretch of the edge inside the body is met at two points, a
/// quarter of the way in from each end, as deep as its middle, pushed out
/// through the body's face nearest it. `kind`, `half`, `x`, `rotation`
/// per body.
/// A degenerate edge contact's normal, in the body's frame: away from the
/// box across the edge (`out_of`), where the edge passes through a ball's
/// centre or a drum's axis and the middle of its stretch inside gives no
/// direction. A Rust-only guard (PARITY.md, Soma): Python divides by the
/// floored length and hands the solver a zero normal, which crashes it.
fn away(rot: &Mat3, out_of: [f64; 3]) -> [f64; 3] {
    let v = mat_t_vec(rot, out_of);
    let n = norm_rows(v);
    [-v[0] / n, -v[1] / n, -v[2] / n]
}

pub fn world_edges(
    grid: &SpatialGrid,
    kind: &[u8],
    half: &[[f64; 3]],
    x: &[[f64; 3]],
    rotation: &[Mat3],
    bodies_in: &[usize],
    out: &mut WorldEdges,
) {
    out.body.clear();
    out.point.clear();
    out.normal.clear();
    out.depth.clear();
    if bodies_in.is_empty() {
        return;
    }
    out.lo.clear();
    out.hi.clear();
    out.reach.clear();
    for &b in bodies_in {
        let r = norm_rows(half[b]);
        let c = x[b];
        out.reach.push(r);
        out.lo.push([c[0] - r, c[1] - r, c[2] - r]);
        out.hi.push([c[0] + r, c[1] + r, c[2] + r]);
    }
    let (query, row) = grid.box_pairs(&out.lo, &out.hi, PASS_PROPS);
    // An edge can be in a body only where the body's bounds take in a face
    // of the box on two axes.
    out.pairs.clear();
    for (&q, &r) in query.iter().zip(row.iter()) {
        if grid.row_kind(r) & row_kind::SHAPED != 0 {
            continue;
        }
        let (c, rr) = (x[bodies_in[q as usize]], out.reach[q as usize]);
        let bnd = grid.row_bounds(r);
        let faces = (0..3)
            .filter(|&i| {
                let (lo, hi) = (bnd[i], bnd[3 + i]);
                (c[i] - rr <= lo && lo <= c[i] + rr) || (c[i] - rr <= hi && hi <= c[i] + rr)
            })
            .count();
        if faces >= 2 {
            out.pairs.push((q, (0, 0, 0), r));
        }
    }
    if out.pairs.is_empty() {
        return;
    }
    let vector = out.pairs.len() >= EDGES_VECTOR_FROM;
    // Once each, in (query, row) order: rows as Python numbers them.
    for p in out.pairs.iter_mut() {
        p.1 = grid.cell_order(p.2);
    }
    out.pairs.sort_unstable();
    out.pairs.dedup();
    let inf = f64::INFINITY;
    out.found.clear();
    out.probe.clear();
    for &(q, _, r) in &out.pairs {
        let who = bodies_in[q as usize];
        let bnd = grid.row_bounds(r);
        let pick = |c: [usize; 3]| [bnd[3 * c[0]], bnd[1 + 3 * c[1]], bnd[2 + 3 * c[2]]];
        let rot = &rotation[who];
        let c = x[who];
        let k = kind[who];
        let h = half[who];
        let hmax = h[0].max(h[1]).max(h[2]);
        let bound = match k {
            SPHERE => [hmax; 3],
            CYLINDER => [h[0], h[1], h[0]],
            _ => h,
        };
        let reach2 = h[0] * h[0] + h[1] * h[1] + h[2] * h[2];
        for (e, &(i0, i1)) in CUBE_EDGES.iter().enumerate() {
            let (s, en) = (pick(CUBE_CORNERS[i0]), pick(CUBE_CORNERS[i1]));
            // Out of the body's reach across the two fixed axes: nowhere in
            // it (the loop's shortcut; NumPy clips every edge, and finds
            // such an edge outside the shape too: past its circumsphere,
            // its middle is deeper out than `EDGE` in).
            let (i, j) = CUBE_EDGE_ACROSS[e];
            let (si, sj) = (s[i] - c[i], s[j] - c[j]);
            if si * si + sj * sj > reach2 {
                continue;
            }
            let rel = [s[0] - c[0], s[1] - c[1], s[2] - c[2]];
            let run = [en[0] - s[0], en[1] - s[1], en[2] - s[2]];
            let a = mat_t_vec(rot, rel);
            let d = mat_t_vec(rot, run);
            let (mut enter, mut leave) = (-inf, inf);
            for i in 0..3 {
                let (lo_t, hi_t) = if d[i].abs() < 1e-9 {
                    if a[i].abs() < bound[i] {
                        (-inf, inf)
                    } else {
                        (inf, -inf)
                    }
                } else {
                    let (t_lo, t_hi) = ((-bound[i] - a[i]) / d[i], (bound[i] - a[i]) / d[i]);
                    (t_lo.min(t_hi), t_lo.max(t_hi))
                };
                enter = enter.max(lo_t);
                leave = leave.min(hi_t);
            }
            let (t0, t1) = (enter.max(0.0), leave.min(1.0));
            if !(t1 > t0) {
                continue;
            }
            let mid = (t0 + t1) * 0.5;
            let m = [a[0] + d[0] * mid, a[1] + d[1] * mid, a[2] + d[2] * mid];
            let (depth, out_n) = match k {
                SPHERE => {
                    let span = norm_rows(m);
                    if span <= 1e-9 {
                        // The edge runs through the centre: no way out
                        // from it, so away from the box across the edge.
                        (hmax - span, away(rot, CUBE_EDGE_OUT[e]))
                    } else {
                        (hmax - span, [m[0] / span, m[1] / span, m[2] / span])
                    }
                }
                CYLINDER => {
                    let radial = if vector {
                        det::hypot(m[0], m[2])
                    } else {
                        py_hypot(m[0], m[2])
                    };
                    let (side, cap) = (h[0] - radial, h[1] - m[1].abs());
                    if side < cap && radial <= 1e-9 {
                        // The edge runs through the axis: as a ball's.
                        (side, away(rot, CUBE_EDGE_OUT[e]))
                    } else if side < cap {
                        (side, [m[0] / radial, 0.0, m[2] / radial])
                    } else {
                        (cap, [0.0, if m[1] < -TIE { -1.0 } else { 1.0 }, 0.0])
                    }
                }
                _ => {
                    let gaps = [h[0] - m[0].abs(), h[1] - m[1].abs(), h[2] - m[2].abs()];
                    let mut axis = 0;
                    for i in 1..3 {
                        if gaps[i] < gaps[axis] {
                            axis = i;
                        }
                    }
                    let mut o = [0.0; 3];
                    o[axis] = if m[axis] >= -TIE { 1.0 } else { -1.0 };
                    (gaps[axis], o)
                }
            };
            if !(depth > EDGE) {
                continue;
            }
            let point = place(c, rot, m, vector);
            // `_extent` along the world's up: the up in the body's frame is
            // R's second row.
            let up = rot[1];
            let reach = match k {
                BOX => up[0].abs() * h[0] + up[1].abs() * h[1] + up[2].abs() * h[2],
                CYLINDER => {
                    let along = up[1].abs();
                    h[1] * along + h[0] * (1.0 - along * along).max(0.0).sqrt()
                }
                _ => hmax,
            };
            let out_of = CUBE_EDGE_OUT[e];
            if (out_of[1] > 0.0 && point[1] - (c[1] - reach) <= 2.0 * SLOP + EDGE)
                || (out_of[1] < 0.0 && (c[1] + reach) - point[1] <= 2.0 * SLOP + EDGE)
            {
                continue; // resting on it, not tripped by it
            }
            out.found.push(Hit {
                who,
                out: out_n,
                depth,
                a,
                d,
                t0,
                t1,
            });
            out.probe.push([
                point[0] + out_of[0] * SEAM,
                point[1] + out_of[1] * SEAM,
                point[2] + out_of[2] * SEAM,
            ]);
        }
    }
    if out.found.is_empty() {
        return;
    }
    world_contacts(grid, &out.probe, &out.probe, None, &mut out.contacts);
    let mut kept = 0;
    for i in 0..out.found.len() {
        if out.contacts.depth[i] <= 0.0 {
            out.found[kept] = out.found[i];
            kept += 1;
        }
    }
    out.found.truncate(kept);
    for share in [0.25, 0.75] {
        for f in &out.found {
            let rot = &rotation[f.who];
            let t = f.t0 + (f.t1 - f.t0) * share;
            let end = [
                f.a[0] + f.d[0] * t,
                f.a[1] + f.d[1] * t,
                f.a[2] + f.d[2] * t,
            ];
            out.body.push(f.who);
            out.point.push(place(x[f.who], rot, end, vector));
            out.normal.push(turn_neg(rot, f.out, vector));
            out.depth.push(f.depth);
        }
    }
}
