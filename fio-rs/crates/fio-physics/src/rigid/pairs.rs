//! Bodies against bodies: which may touch, and where they do.
//!
//! Python reference: `engine/physics/rigid.py` -- `body_pairs` (`_runs`,
//! `_swept_from`: a sort and sweep along x, not the grid), `_pair_axis`,
//! `_reach`, `_within`, `_expand`, `_pair_contacts` (with its ledge edges:
//! `_edges`, `_ledge_edges`, `_ledge` as the pair contacts use them),
//! `_support`, `overlap_box` / `_overlap_box_small`, `_balls_met`.
//!
//! Doom 3 finds a body's contacts by tracing its clip model through the
//! world (`idClip::Motion`, `idPhysics_RigidBody::CheckForCollisions`);
//! Soma instead tests each shape's points against the other (and a
//! separating-axis depth, `_pair_axis`), and Python is followed.
//!
//! Every reduction is in NumPy's order (see [`super::bodies`]), except
//! `_overlap_box_small`, which is Python's left-to-right loop:
//! [`overlap_box`] dispatches on [`OVERLAP_VECTOR_FROM`] exactly as Python
//! does, and the two paths can differ in the last bit.
//!
//! A Mesh body standing as placed is met as its model (`_mesh_meet`, the
//! `meshes` of `_pair_contacts`): [`pair_contacts_meshed`].
//!
//! All scratch lives in [`PairScratch`], reused call to call.

use super::bodies::{
    add, cross, dot_c, dot_p, matmul_row, norm_rows, np_sign, py_mod, radius, scale, sub, to_local,
    to_world, Contacts, MeshBodies,
};
use super::roll::across;
use super::{Mat3, BOX, CYLINDER, SPHERE};
use fio_math::det;

/// `EDGE`: a point this close to a face, inside or out, is on it.
pub const EDGE: f64 = 0.05;
/// `LEDGE_STEPS`.
pub const LEDGE_STEPS: u32 = 5;
/// `LEDGE_FLAT = np.sin(np.radians(2.0))`.
pub const LEDGE_FLAT: f64 = 0.03489949670250097;
/// `LEDGE_DEPTH`.
pub const LEDGE_DEPTH: f64 = 0.5;
/// `BALL_LEAN`.
pub const BALL_LEAN: f64 = 0.01;
/// `RIM_POINTS` (as `world::points` lays a cylinder's out).
const RIM_POINTS: usize = 8;
/// `OVERLAP_VECTOR_FROM`.
pub const OVERLAP_VECTOR_FROM: usize = 12;

/// `_BOX_EDGES`: corners (in `_points`' order) differing in one sign.
const BOX_EDGES: [(usize, usize); 12] = [
    (0, 1),
    (0, 2),
    (0, 4),
    (1, 3),
    (1, 5),
    (2, 3),
    (2, 6),
    (3, 7),
    (4, 5),
    (4, 6),
    (5, 7),
    (6, 7),
];

/// `_CYLINDER_EDGES`: around each rim, then rim to rim.
fn cylinder_edge(e: usize) -> (usize, usize) {
    let r = RIM_POINTS;
    if e < 2 * r {
        let (s, k) = (e / r, e % r);
        (s * r + k, s * r + (k + 1) % r)
    } else {
        let k = e - 2 * r;
        (k, r + k)
    }
}

/// Reusable buffers of the pair functions.
#[derive(Debug, Default)]
pub struct PairScratch {
    /// Pairs of boxes the last [`body_pairs`] compared.
    pub looked: usize,
    // body_pairs
    order: Vec<u32>,
    start: Vec<f64>,
    end: Vec<f64>,
    mine: Vec<u32>,
    widths: Vec<f64>,
    sorted_w: Vec<f64>,
    wide: Vec<bool>,
    big: Vec<u32>,
    codes: Vec<u64>,
    columns: Columns,
    // pair_contacts
    first: Vec<u32>,
    count: Vec<u32>,
    sorted: Vec<u32>,
    chunks: Vec<PairChunk>,
    // the model path
    model_at: Vec<(u32, u32)>,
    model_owner: Vec<u32>,
    model_point: Vec<[f64; 3]>,
    meet: MeshMeet,
}

/// The broad phase's square columns along x (one per cell of y and z),
/// each a list of its bodies in the sweep's order.
#[derive(Debug, Default)]
struct Columns {
    /// Per sorted position: its cell, or None for a wide one.
    cell: Vec<Option<(i64, i64)>>,
    /// Per hash bucket: the first position still ahead of the sweep.
    head: Vec<u32>,
    /// Per position: the next in its bucket.
    next: Vec<u32>,
    /// The wide positions, ascending.
    wide: Vec<u32>,
}

/// A run of the pairs and what they gave, each pair on its own: the unit
/// [`pair_contacts_meshed`] hands to a core.
#[derive(Debug, Default)]
struct PairChunk {
    /// The run, along `a` / `b`.
    range: std::ops::Range<usize>,
    pa: Vec<u32>,
    pb: Vec<u32>,
    pn: Vec<[f64; 3]>,
    overlap: Vec<f64>,
    sides: [Side; 2],
    ledges: Vec<Ledge>,
    deepest: Vec<f64>,
    /// Its contacts, in Python's order for these pairs alone, and where
    /// each of Python's stages ([`GROUPS`]) starts among them: Python lays
    /// every pair's first stage out before any pair's second.
    out: Contacts,
    cut: [usize; GROUPS + 1],
}

/// `_pair_contacts`' stages: each side's points; the ledges, by side, end
/// and kind of shape; crossed edges.
const GROUPS: usize = 2 + 8 + 1;
/// Pairs from which their contacts are found on several cores.
const PAIRS_PARALLEL_FROM: usize = 192;
/// Pairs a chunk holds at least.
const PAIRS_A_CHUNK: usize = 48;
/// Bodies from which the sweep may look in [`Columns`].
const COLUMNS_FROM: usize = 32;

/// `_mesh_meet`'s result (and scratch), reused call to call.
#[derive(Debug, Default)]
pub struct MeshMeet {
    /// Per point: in the model, how far under its surface, the surface's
    /// normal (world, out of the model).
    pub inside: Vec<bool>,
    pub depth: Vec<f64>,
    pub normal: Vec<[f64; 3]>,
    count: Vec<u32>,
    hits: Vec<u32>,
    p0: Vec<[f64; 3]>,
    top: Vec<f64>,
}

#[derive(Debug, Default)]
struct Side {
    /// Per point (pair-major): where it is, its pair, depth, kept, the
    /// normal it is met along (the pair's, or a model's surface).
    p: Vec<[f64; 3]>,
    which: Vec<u32>,
    depth: Vec<f64>,
    keep: Vec<bool>,
    nrm: Vec<[f64; 3]>,
    /// Per pair: its first point and the other's reach along the normal.
    at: Vec<u32>,
    reach: Vec<f64>,
    /// Kept points, per pair a run: `met_at[k]..met_at[k + 1]`.
    met: Vec<[f64; 3]>,
    met_at: Vec<u32>,
}

#[derive(Debug, Clone, Copy)]
struct Ledge {
    side: u8,
    /// Its stage among the ledges' eight.
    group: u8,
    which: u32,
    point: [f64; 3],
    normal: [f64; 3],
    depth: f64,
    near: f64,
}

/// `body_pairs(lo, hi, candidates, others)`: pairs `(i, j)`, `i < j`, of
/// overlapping boxes, at least one in `candidates`, both in `others`, in
/// Python's order (by the sweep's sorted positions). Appended to `a`, `b`
/// after clearing them.
pub fn body_pairs(
    lo: &[[f64; 3]],
    hi: &[[f64; 3]],
    candidates: &[bool],
    others: &[bool],
    s: &mut PairScratch,
    a: &mut Vec<u32>,
    b: &mut Vec<u32>,
) {
    a.clear();
    b.clear();
    s.order.clear();
    s.looked = 0;
    within_reach(lo, hi, candidates, others, &mut s.order);
    if s.order.len() < 2 {
        return;
    }
    // Stable: equal starts keep row order.
    s.order.sort_by(|&p, &q| {
        lo[p as usize][0]
            .partial_cmp(&lo[q as usize][0])
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let n = s.order.len();
    s.start.clear();
    s.end.clear();
    for &r in &s.order {
        s.start.push(lo[r as usize][0]);
        s.end.push(hi[r as usize][0]);
    }
    s.mine.clear();
    s.mine
        .extend((0..n as u32).filter(|&p| candidates[s.order[p as usize] as usize]));
    if s.mine.is_empty() {
        return;
    }
    // First sorted position whose start is past `v` (`side='right'`) or at
    // least `v` (`side='left'`).
    let right = |start: &[f64], v: f64| start.partition_point(|&x| x <= v);
    let left = |start: &[f64], v: f64| start.partition_point(|&x| x < v);
    s.codes.clear();
    if columns(lo, hi, candidates, s, a, b) {
        return;
    }
    if 2 * s.mine.len() < n {
        // `_swept_from`: swept from the candidates alone.
        s.widths.clear();
        s.widths
            .extend(s.start.iter().zip(&s.end).map(|(&st, &en)| en - st));
        s.wide.clear();
        let median = {
            let w = &mut s.sorted_w;
            w.clear();
            w.extend_from_slice(&s.widths);
            w.sort_by(|x, y| x.partial_cmp(y).unwrap_or(std::cmp::Ordering::Equal));
            if n % 2 == 1 {
                w[n / 2]
            } else {
                (w[n / 2 - 1] + w[n / 2]) / 2.0
            }
        };
        let limit = 4.0 * median.max(1.0);
        s.wide.extend(s.widths.iter().map(|&w| w > limit));
        let reach = s
            .widths
            .iter()
            .zip(&s.wide)
            .filter(|(_, &w)| !w)
            .map(|(&w, _)| w)
            .fold(f64::NEG_INFINITY, f64::max);
        let reach = if reach == f64::NEG_INFINITY {
            0.0
        } else {
            reach
        };
        s.big.clear();
        s.big.extend((0..n as u32).filter(|&p| s.wide[p as usize]));
        let nn = n as u64;
        for &m in &s.mine {
            let mi = m as usize;
            let first = left(&s.start, s.start[mi] - reach);
            let last = right(&s.start, s.end[mi]);
            for q in first..last.max(first) {
                let (p, q) = (m.min(q as u32) as u64, m.max(q as u32) as u64);
                if p != q {
                    s.codes.push(p * nn + q);
                }
            }
            for &q in &s.big {
                let (p, q) = (m.min(q) as u64, m.max(q) as u64);
                if p != q {
                    s.codes.push(p * nn + q);
                }
            }
        }
        s.codes.sort_unstable();
        s.codes.dedup();
    } else {
        let nn = n as u64;
        for p in 0..n {
            let last = right(&s.start, s.end[p]);
            for q in p + 1..last.max(p + 1) {
                s.codes.push(p as u64 * nn + q as u64);
            }
        }
    }
    let nn = n as u64;
    s.looked += s.codes.len();
    for &code in &s.codes {
        let (i, j) = (
            s.order[(code / nn) as usize] as usize,
            s.order[(code % nn) as usize] as usize,
        );
        let overlap = (0..3).all(|k| lo[i][k] <= hi[j][k] && lo[j][k] <= hi[i][k]);
        if overlap && (candidates[i] || candidates[j]) {
            a.push(i.min(j) as u32);
            b.push(i.max(j) as u32);
        }
    }
}

/// The rows of `others` a pair can be made of, into `order` (Rust only):
/// those whose box meets the one box round every candidate's. What rests far
/// from all that moves is then not sorted, however much of it there is. All
/// of `others` where some box is not finite: the sweep is as it was there.
fn within_reach(
    lo: &[[f64; 3]],
    hi: &[[f64; 3]],
    candidates: &[bool],
    others: &[bool],
    order: &mut Vec<u32>,
) {
    let (mut least, mut most) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    let mut finite = true;
    for r in (0..lo.len()).filter(|&r| others[r]) {
        for k in 0..3 {
            finite &= lo[r][k].is_finite() && hi[r][k].is_finite();
            if candidates[r] {
                least[k] = least[k].min(lo[r][k]);
                most[k] = most[k].max(hi[r][k]);
            }
        }
    }
    order.extend((0..lo.len() as u32).filter(|&r| {
        let r = r as usize;
        others[r] && (!finite || (0..3).all(|k| lo[r][k] <= most[k] && least[k] <= hi[r][k]))
    }));
}

/// [`body_pairs`]' answer another way (Rust only): the sweep along x, but
/// each body only against those in the nine square columns around it, so a
/// pile costs what touches in it, not the square of its bodies. The same
/// pairs in the same order. `false`, and nothing done, where the plain
/// sweep is as good (few bodies, or few of them side by side in x) or a
/// body is nowhere a cell can be told (not finite, or absurdly far).
fn columns(
    lo: &[[f64; 3]],
    hi: &[[f64; 3]],
    candidates: &[bool],
    s: &mut PairScratch,
    a: &mut Vec<u32>,
    b: &mut Vec<u32>,
) -> bool {
    let n = s.order.len();
    if n < COLUMNS_FROM {
        return false;
    }
    // What the plain sweep would look at, at least.
    let asked: usize = s
        .mine
        .iter()
        .map(|&p| {
            let end = s.end[p as usize];
            s.start
                .partition_point(|&x| x <= end)
                .saturating_sub(p as usize + 1)
        })
        .sum();
    if asked < 8 * n {
        return false;
    }
    const FAR: f64 = 1e9;
    let side = |r: usize| (hi[r][1] - lo[r][1]).max(hi[r][2] - lo[r][2]);
    s.sorted_w.clear();
    for &r in &s.order {
        let r = r as usize;
        if !(0..3).all(|k| lo[r][k].abs() < FAR && hi[r][k].abs() < FAR) {
            return false;
        }
        s.sorted_w.push(side(r));
    }
    let (_, median, _) = s.sorted_w.select_nth_unstable_by(n / 2, f64::total_cmp);
    let limit = 4.0 * median.max(1.0);
    // Two that overlap are then never more than a cell apart: a hundredth
    // over the widest is far past what rounding can move either.
    let widest = s
        .order
        .iter()
        .map(|&r| side(r as usize))
        .filter(|&w| w <= limit)
        .fold(1.0, f64::max);
    let size = widest * 1.01;

    let c = &mut s.columns;
    let mask = (2 * n).next_power_of_two() - 1;
    let bucket = |y: i64, z: i64| {
        let h = (y as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
            ^ (z as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
        (h ^ (h >> 32)) as usize & mask
    };
    const NONE: u32 = u32::MAX;
    c.cell.clear();
    c.wide.clear();
    for (p, &r) in s.order.iter().enumerate() {
        let r = r as usize;
        if side(r) <= limit {
            c.cell.push(Some((
                (lo[r][1] / size).floor() as i64,
                (lo[r][2] / size).floor() as i64,
            )));
        } else {
            c.cell.push(None);
            c.wide.push(p as u32);
        }
    }
    // Pushed from the last back, so each list is ascending.
    c.head.clear();
    c.head.resize(mask + 1, NONE);
    c.next.clear();
    c.next.resize(n, NONE);
    for p in (0..n).rev() {
        if let Some((y, z)) = c.cell[p] {
            let at = bucket(y, z);
            c.next[p] = c.head[at];
            c.head[at] = p as u32;
        }
    }
    let mut wide_from = 0;
    for p in 0..n {
        let i = s.order[p] as usize;
        let mine = candidates[i];
        let end = s.end[p];
        s.codes.clear();
        let mut look = |q: usize| {
            s.looked += 1;
            let j = s.order[q] as usize;
            if (mine || candidates[j])
                && (0..3).all(|k| lo[i][k] <= hi[j][k] && lo[j][k] <= hi[i][k])
            {
                s.codes.push(q as u64);
            }
        };
        if let Some((y, z)) = c.cell[p] {
            // `p` is the first left in its own list: everything still in a
            // list comes after it.
            c.head[bucket(y, z)] = c.next[p];
            for (dy, dz) in (-1..=1).flat_map(|dy| (-1..=1).map(move |dz| (dy, dz))) {
                let cell = (y + dy, z + dz);
                let mut q = c.head[bucket(cell.0, cell.1)];
                while q != NONE && s.start[q as usize] <= end {
                    // Another cell may share the bucket.
                    if c.cell[q as usize] == Some(cell) {
                        look(q as usize);
                    }
                    q = c.next[q as usize];
                }
            }
            for &q in &c.wide[wide_from..] {
                if s.start[q as usize] > end {
                    break;
                }
                look(q as usize);
            }
        } else {
            wide_from += 1;
            for q in p + 1..n {
                if s.start[q] > end {
                    break;
                }
                look(q);
            }
        }
        s.codes.sort_unstable();
        for &q in &s.codes {
            let j = s.order[q as usize] as usize;
            a.push(i.min(j) as u32);
            b.push(i.max(j) as u32);
        }
    }
    true
}

/// `_reach` (and `_extent`) of one shape along unit `axis`; `dot` is the
/// sum `np.einsum('pki,pi->pk')` (or the loop) makes of the box's terms.
#[inline]
fn reach_with(
    kind: u8,
    half: [f64; 3],
    rot: &Mat3,
    axis: [f64; 3],
    dot: fn([f64; 3], [f64; 3]) -> f64,
) -> f64 {
    let l = to_local(rot, axis);
    let local = [l[0].abs(), l[1].abs(), l[2].abs()];
    match kind {
        BOX => dot(local, half),
        CYLINDER => {
            let along = local[1];
            half[1] * along + half[0] * 0.0f64.max(1.0 - along * along).sqrt()
        }
        _ => radius(half),
    }
}

/// `_extent(kind, half, rotation, n)` for one shape, NumPy's sums.
#[inline]
pub fn extent_np(kind: u8, half: [f64; 3], rot: &Mat3, n: [f64; 3]) -> f64 {
    reach_with(kind, half, rot, n, dot_c)
}

/// `_pair_axis` for one pair: `(normal, depth)`, the normal from `b` into
/// `a`. `SMALL` sums as `_overlap_box_small`'s loop does (left to right);
/// otherwise as NumPy's einsum.
#[allow(clippy::too_many_arguments)]
pub fn pair_axis_one<const SMALL: bool>(
    ka: u8,
    ha: [f64; 3],
    xa: [f64; 3],
    ra: &Mat3,
    kb: u8,
    hb: [f64; 3],
    xb: [f64; 3],
    rb: &Mat3,
) -> ([f64; 3], f64) {
    axis_of::<SMALL, false>(ka, ha, xa, ra, kb, hb, xb, rb)
}

/// [`pair_axis_one`]; `TOUCHING`: for a caller who wants only pairs with a
/// depth over 0, which gives up at the first axis they are apart along (the
/// answer is then some depth not over 0, as the full search's would be).
#[allow(clippy::too_many_arguments)]
#[inline]
fn axis_of<const SMALL: bool, const TOUCHING: bool>(
    ka: u8,
    ha: [f64; 3],
    xa: [f64; 3],
    ra: &Mat3,
    kb: u8,
    hb: [f64; 3],
    xb: [f64; 3],
    rb: &Mat3,
) -> ([f64; 3], f64) {
    let dot: fn([f64; 3], [f64; 3]) -> f64 = if SMALL { dot_p } else { dot_c };
    let between = sub(xa, xb);
    if TOUCHING {
        // The line between them first: the likeliest to part them.
        let length = dot(between, between).sqrt();
        if length > 1e-6 {
            let l = length.max(1e-9);
            let unit = [between[0] / l, between[1] / l, between[2] / l];
            let reach = reach_with(ka, ha, ra, unit, dot) + reach_with(kb, hb, rb, unit, dot);
            let depth = reach - dot(unit, between).abs();
            if depth <= 0.0 {
                return (unit, depth);
            }
        }
    }
    let col = |m: &Mat3, k: usize| [m[0][k], m[1][k], m[2][k]];
    let mut axes = [[0.0; 3]; 16];
    for k in 0..3 {
        axes[k] = col(ra, k);
        axes[3 + k] = col(rb, k);
    }
    for i in 0..3 {
        for j in 0..3 {
            axes[6 + 3 * i + j] = cross(axes[i], axes[3 + j]);
        }
    }
    axes[15] = between;
    let mut best = f64::INFINITY;
    let mut best_n = [0.0; 3];
    for (k, &ax) in axes.iter().enumerate() {
        let length = dot(ax, ax).sqrt();
        let usable = length > 1e-6;
        let l = length.max(1e-9);
        let unit = [ax[0] / l, ax[1] / l, ax[2] / l];
        if SMALL {
            // The loop skips an unusable axis; the first least wins.
            if !usable {
                continue;
            }
            let reach = reach_with(kb, hb, rb, unit, dot) + reach_with(ka, ha, ra, unit, dot);
            let depth = reach - dot(unit, between).abs();
            if depth < best {
                best = depth;
                best_n = unit;
            }
        } else {
            // np.argmin over depths (inf where unusable): the first least.
            let depth = if usable {
                let reach = reach_with(ka, ha, ra, unit, dot) + reach_with(kb, hb, rb, unit, dot);
                reach - dot(unit, between).abs()
            } else {
                f64::INFINITY
            };
            if TOUCHING && depth <= 0.0 {
                return (unit, depth);
            }
            if k == 0 || depth < best {
                best = depth;
                best_n = unit;
            }
        }
    }
    let sign = if dot(best_n, between) > 0.0 {
        1.0
    } else {
        -1.0
    };
    (scale(best_n, sign), best)
}

/// `overlap_box(kind, half, position, rotation, centre, box_half)` for
/// bodies `rows`: each one's `(normal, depth)` against one upright box, the
/// normal from the body toward the box. Python's two paths by the count.
#[allow(clippy::too_many_arguments)]
pub fn overlap_box(
    kind: &[u8],
    half: &[[f64; 3]],
    position: &[[f64; 3]],
    rotation: &[Mat3],
    rows: &[usize],
    centre: [f64; 3],
    box_half: [f64; 3],
    out: &mut Vec<([f64; 3], f64)>,
) {
    out.clear();
    let id = super::qmat(super::UNTURNED);
    let small = rows.len() < OVERLAP_VECTOR_FROM;
    for &r in rows {
        out.push(if small {
            pair_axis_one::<true>(
                BOX,
                box_half,
                centre,
                &id,
                kind[r],
                half[r],
                position[r],
                &rotation[r],
            )
        } else {
            pair_axis_one::<false>(
                BOX,
                box_half,
                centre,
                &id,
                kind[r],
                half[r],
                position[r],
                &rotation[r],
            )
        });
    }
}

/// `_within`: whether `local` (in the shape's frame) is in it or within
/// [`EDGE`].
#[inline]
pub fn within(kind: u8, half: [f64; 3], l: [f64; 3]) -> bool {
    match kind {
        BOX => (0..3).all(|i| l[i].abs() <= half[i] + EDGE),
        CYLINDER => det::hypot(l[0], l[2]) <= half[0] + EDGE && l[1].abs() <= half[1] + EDGE,
        _ => norm_rows(l) <= radius(half) + EDGE,
    }
}

/// `_support`: the middle of the shape's face, edge or corner furthest
/// along unit `n`.
pub fn support(kind: u8, half: [f64; 3], position: [f64; 3], rot: &Mat3, n: [f64; 3]) -> [f64; 3] {
    let local = to_local(rot, n);
    let flat = |i: usize| local[i].abs() < 1e-6;
    let pick = |i: usize| if flat(i) { 0.0 } else { np_sign(local[i]) };
    let far = match kind {
        BOX => [pick(0) * half[0], pick(1) * half[1], pick(2) * half[2]],
        CYLINDER => {
            let across = det::hypot(local[0], local[2]);
            let ring = if across > 1e-6 {
                let a = across.max(1e-9);
                [local[0] / a, 0.0, local[2] / a]
            } else {
                [0.0; 3]
            };
            [ring[0] * half[0], pick(1) * half[1], ring[2] * half[0]]
        }
        _ => scale(local, radius(half)),
    };
    add(position, to_world(rot, far))
}

/// The other body's point test of one side (`meets` / `test` in
/// `_pair_contacts`): in its shape, and behind its surface along the pair's
/// normal. `(meets, depth)`.
#[inline]
fn meets(
    kind: u8,
    half: [f64; 3],
    x: [f64; 3],
    rot: &Mat3,
    sign: f64,
    n: [f64; 3],
    reach: f64,
    q: [f64; 3],
) -> (bool, f64) {
    let rel = to_local(rot, sub(q, x));
    let dep = sign * dot_c(sub(x, q), n) + reach;
    (within(kind, half, rel) && dep > 0.0, dep)
}

/// `_mesh_meet(meshes, position, rotation, owner, points)`: whether each
/// of `points` is in the model of Mesh body `owner[k]`, how far under its
/// surface, and the surface's normal (world, out of the model). The model
/// is asked in its own frame (where it was placed), so it goes where its
/// body goes. Into `out` (its vectors replaced).
///
/// Python works body by body (`np.unique(owner)`), each body's points as
/// one matmul; how OpenBLAS rounds a matmul depends on its row count
/// ([`super::bodies::gemm_row`]), so the points per body are counted
/// first (and the hits, for the normals).
pub fn mesh_meet(
    meshes: &MeshBodies,
    position: &[[f64; 3]],
    rotation: &[Mat3],
    owner: &[u32],
    points: &[[f64; 3]],
    out: &mut MeshMeet,
) {
    let n = points.len();
    out.inside.clear();
    out.inside.resize(n, false);
    out.depth.clear();
    out.depth.resize(n, 0.0);
    out.normal.clear();
    out.normal.resize(n, [0.0; 3]);
    out.p0.clear();
    out.top.clear();
    out.count.clear();
    out.count.resize(position.len(), 0);
    out.hits.clear();
    out.hits.resize(position.len(), 0);
    for &r in owner {
        out.count[r as usize] += 1;
    }
    let step = 2.0;
    for k in 0..n {
        let r = owner[k] as usize;
        let m = meshes.model[r]
            .as_deref()
            .expect("a standing Mesh body has a model");
        let rows = out.count[r] as usize;
        // (points - position) @ rotation; centre + local @ placed.T.
        let local = matmul_row(sub(points[k], position[r]), &rotation[r], false, rows);
        let p0 = add(m.centre, matmul_row(local, &m.placed, true, rows));
        let (bottom, top) = m.mesh.column(p0[0], p0[2], [0.0; 3]);
        let hit = bottom < p0[1] && p0[1] < top;
        out.inside[k] = hit;
        out.p0.push(p0);
        out.top.push(top);
        if hit {
            out.hits[r] += 1;
        }
    }
    for k in 0..n {
        if !out.inside[k] {
            continue;
        }
        let r = owner[k] as usize;
        let m = meshes.model[r]
            .as_deref()
            .expect("a standing Mesh body has a model");
        let rows = out.hits[r] as usize;
        let ([x, y, z], top) = (out.p0[k], out.top[k]);
        let (_, top_x) = m.mesh.column(x + step, z, [0.0; 3]);
        let (_, top_z) = m.mesh.column(x, z + step, [0.0; 3]);
        let n0 = super::world::slope_normal(top, top_x, top_z, step);
        out.depth[k] = (top - y) * n0[1];
        // (n0 @ placed) @ rotation.T
        let placed = matmul_row(n0, &m.placed, false, rows);
        out.normal[k] = matmul_row(placed, &rotation[r], true, rows);
    }
}

/// `_pair_contacts(kind, half, position, rotation, owner, world, a, b)`
/// with no `meshes`: [`pair_contacts_meshed`] with every body its shape.
#[allow(clippy::too_many_arguments)]
pub fn pair_contacts(
    kind: &[u8],
    half: &[[f64; 3]],
    position: &[[f64; 3]],
    rotation: &[Mat3],
    owner: &[u32],
    world: &[[f64; 3]],
    a: &[u32],
    b: &[u32],
    s: &mut PairScratch,
    out: &mut Contacts,
) -> usize {
    pair_contacts_meshed(
        kind, half, position, rotation, owner, world, a, b, None, s, out,
    )
}

/// `_pair_contacts(kind, half, position, rotation, owner, world, a, b,
/// meshes)`: the contacts of pairs `a`-`b`, appended to `out` (body always
/// the pair's `a`, normal out of `b` into `a`) in Python's order: `a`'s
/// points in `b`, `b`'s points in `a`, ledges of each side, then crossed
/// edges. `owner` / `world` are the points of every body of the pairs
/// (`_points` order) and where they are. A body standing in `meshes` is
/// its model, not its box: a point in its box but not its model meets
/// nothing, one in its model is pushed out of its surface where that is
/// nearer than the pair's axis, and it has no ledges or crossed edges.
/// Returns where the appended contacts start.
#[allow(clippy::too_many_arguments)]
pub fn pair_contacts_meshed(
    kind: &[u8],
    half: &[[f64; 3]],
    position: &[[f64; 3]],
    rotation: &[Mat3],
    owner: &[u32],
    world: &[[f64; 3]],
    a: &[u32],
    b: &[u32],
    meshes: Option<&MeshBodies>,
    s: &mut PairScratch,
    out: &mut Contacts,
) -> usize {
    let from = out.len();
    if a.is_empty() {
        return from;
    }
    // Each body's points, in owner order (a stable sort by owner).
    let n_bodies = position.len();
    s.count.clear();
    s.count.resize(n_bodies + 1, 0);
    for &o in owner {
        s.count[o as usize + 1] += 1;
    }
    for r in 0..n_bodies {
        s.count[r + 1] += s.count[r];
    }
    s.first.clear();
    s.first.extend_from_slice(&s.count[..n_bodies]);
    s.sorted.clear();
    s.sorted.resize(owner.len(), 0);
    for (q, &o) in owner.iter().enumerate() {
        let slot = &mut s.first[o as usize];
        s.sorted[*slot as usize] = q as u32;
        *slot += 1;
    }
    let with = Pairing {
        kind,
        half,
        position,
        rotation,
        world,
        count: &s.count,
        sorted: &s.sorted,
        meshes,
    };
    // Every pair stands alone, so a run of them goes to each core; what
    // they gave is laid out in Python's order after, however it was cut.
    let cores = fio_par::team_size();
    let chunks = if cores == 1 || a.len() < PAIRS_PARALLEL_FROM {
        1
    } else {
        (a.len() / PAIRS_A_CHUNK).min(4 * cores)
    };
    s.chunks.resize_with(chunks, PairChunk::default);
    for (k, c) in s.chunks.iter_mut().enumerate() {
        c.range = a.len() * k / chunks..a.len() * (k + 1) / chunks;
    }
    if !a.iter().chain(b).any(|&r| with.is_mesh(r as usize)) {
        fio_par::for_each_mut(&mut s.chunks, 2, |_, c| {
            with.points(a, b, c);
            with.contacts(c);
        });
    } else {
        fio_par::for_each_mut(&mut s.chunks, 2, |_, c| with.points(a, b, c));
        // How a model's points round depends on how many are asked at once
        // (`mesh_meet`), so every chunk's are asked together.
        for side in 0..2 {
            s.model_at.clear();
            s.model_owner.clear();
            s.model_point.clear();
            for (at, c) in s.chunks.iter().enumerate() {
                let (sd, theirs) = (&c.sides[side], if side == 0 { &c.pb } else { &c.pa });
                for q in 0..sd.p.len() {
                    let o = theirs[sd.which[q] as usize];
                    if sd.keep[q] && with.is_mesh(o as usize) {
                        s.model_at.push((at as u32, q as u32));
                        s.model_owner.push(o);
                        s.model_point.push(sd.p[q]);
                    }
                }
            }
            let Some(mb) = meshes.filter(|_| !s.model_at.is_empty()) else {
                continue;
            };
            mesh_meet(
                mb,
                position,
                rotation,
                &s.model_owner,
                &s.model_point,
                &mut s.meet,
            );
            let sign = if side == 0 { 1.0 } else { -1.0 };
            for (i, &(at, q)) in s.model_at.iter().enumerate() {
                let (sd, q) = (&mut s.chunks[at as usize].sides[side], q as usize);
                // In its model, or nothing.
                if !s.meet.inside[i] {
                    sd.keep[q] = false;
                } else if s.meet.depth[i] < sd.depth[q] {
                    sd.nrm[q] = scale(s.meet.normal[i], sign);
                    sd.depth[q] = s.meet.depth[i];
                }
            }
        }
        fio_par::for_each_mut(&mut s.chunks, 2, |_, c| with.contacts(c));
    }
    for g in 0..GROUPS {
        for c in &s.chunks {
            out.extend_from(&c.out, c.cut[g]..c.cut[g + 1]);
        }
    }
    from
}

/// What every pair of [`pair_contacts_meshed`] reads.
#[derive(Clone, Copy)]
struct Pairing<'a> {
    kind: &'a [u8],
    half: &'a [[f64; 3]],
    position: &'a [[f64; 3]],
    rotation: &'a [Mat3],
    world: &'a [[f64; 3]],
    /// `count[r]..count[r + 1]`: body `r`'s points, in `sorted`.
    count: &'a [u32],
    sorted: &'a [u32],
    meshes: Option<&'a MeshBodies>,
}

impl Pairing<'_> {
    fn is_mesh(&self, r: usize) -> bool {
        self.meshes.is_some_and(|m| m.is_mesh(r))
    }

    /// The chunk's touching pairs (`_pair_axis`), and each side's points
    /// against the other's shape.
    fn points(&self, a: &[u32], b: &[u32], s: &mut PairChunk) {
        let Pairing {
            kind,
            half,
            position,
            rotation,
            ..
        } = *self;
        s.pa.clear();
        s.pb.clear();
        s.pn.clear();
        s.overlap.clear();
        for (&i, &j) in a[s.range.clone()].iter().zip(&b[s.range.clone()]) {
            let (i_, j_) = (i as usize, j as usize);
            let (n, d) = axis_of::<false, true>(
                kind[i_],
                half[i_],
                position[i_],
                &rotation[i_],
                kind[j_],
                half[j_],
                position[j_],
                &rotation[j_],
            );
            if d > 0.0 {
                s.pa.push(i);
                s.pb.push(j);
                s.pn.push(n);
                s.overlap.push(d);
            }
        }
        for side in 0..2 {
            let (sign, mine, theirs) = if side == 0 {
                (1.0, &s.pa, &s.pb)
            } else {
                (-1.0, &s.pb, &s.pa)
            };
            let sd = &mut s.sides[side];
            sd.p.clear();
            sd.which.clear();
            sd.depth.clear();
            sd.keep.clear();
            sd.nrm.clear();
            sd.at.clear();
            sd.reach.clear();
            for k in 0..mine.len() {
                let (m, o) = (mine[k] as usize, theirs[k] as usize);
                let n = s.pn[k];
                let reach = extent_np(kind[o], half[o], &rotation[o], n);
                sd.at.push(sd.p.len() as u32);
                sd.reach.push(reach);
                for idx in self.count[m]..self.count[m + 1] {
                    let p = self.world[self.sorted[idx as usize] as usize];
                    let (keep, depth) = meets(
                        kind[o],
                        half[o],
                        position[o],
                        &rotation[o],
                        sign,
                        n,
                        reach,
                        p,
                    );
                    sd.p.push(p);
                    sd.which.push(k as u32);
                    sd.depth.push(depth);
                    sd.keep.push(keep);
                    sd.nrm.push(n);
                }
            }
        }
    }

    /// The chunk's contacts, from the points kept.
    fn contacts(&self, s: &mut PairChunk) {
        let Pairing {
            kind,
            half,
            position,
            rotation,
            ..
        } = *self;
        let pairs = s.pa.len();
        let out = &mut s.out;
        out.clear();
        s.cut = [0; GROUPS + 1];
        s.ledges.clear();
        s.deepest.clear();
        s.deepest.resize(pairs, 0.0);
        for side in 0..2 {
            let (sign, mine, theirs) = if side == 0 {
                (1.0, &s.pa, &s.pb)
            } else {
                (-1.0, &s.pb, &s.pa)
            };
            let sd = &mut s.sides[side];
            sd.met.clear();
            sd.met_at.clear();
            for k in 0..pairs {
                sd.met_at.push(sd.met.len() as u32);
                let end = if k + 1 < pairs {
                    sd.at[k + 1] as usize
                } else {
                    sd.p.len()
                };
                for q in sd.at[k] as usize..end {
                    if sd.keep[q] {
                        sd.met.push(sd.p[q]);
                        s.deepest[k] = s.deepest[k].max(sd.depth[q]);
                        out.push(
                            s.pa[k] as usize,
                            s.pb[k] as i64,
                            sd.p[q],
                            sd.nrm[q],
                            sd.depth[q],
                        );
                    }
                }
            }
            sd.met_at.push(sd.met.len() as u32);
            s.cut[side + 1] = out.len();
            // Ledges: edges of this side's shapes with one end meeting the other
            // and the other end clear, lying along it, over its edge.
            for pass in 0..2 {
                for kind_sel in [BOX, CYLINDER] {
                    let edges = if kind_sel == BOX { 12 } else { 3 * RIM_POINTS };
                    for k in 0..pairs {
                        let m = mine[k] as usize;
                        if kind[m] != kind_sel {
                            continue;
                        }
                        let o = theirs[k] as usize;
                        if self.is_mesh(o) {
                            continue; // a model's surface is met where its points are
                        }
                        let base = sd.at[k] as usize;
                        for e in 0..edges {
                            let (i, j) = if kind_sel == BOX {
                                BOX_EDGES[e]
                            } else {
                                cylinder_edge(e)
                            };
                            let (ea, eb) = (base + i, base + j);
                            let (ia, ib) = if pass == 0 { (ea, eb) } else { (eb, ea) };
                            if !(sd.keep[ia] && !sd.keep[ib]) {
                                continue;
                            }
                            let n = s.pn[k];
                            let d = sub(sd.p[ib], sd.p[ia]);
                            let along = dot_c(d, n);
                            if !(along.abs() < LEDGE_FLAT * norm_rows(d)) {
                                continue;
                            }
                            let reach = sd.reach[k];
                            let (kd, hd, xd, rd) = (kind[o], half[o], position[o], &rotation[o]);
                            let down = sub(sd.p[ib], scale(n, along));
                            if meets(kd, hd, xd, rd, sign, n, reach, down).0 {
                                continue;
                            }
                            // _ledge: halve toward the last point that meets.
                            let (mut lo, mut hi, mut dep) = (0.0f64, 1.0f64, 0.0f64);
                            for _ in 0..LEDGE_STEPS {
                                let mid = (lo + hi) * 0.5;
                                let q = add(sd.p[ia], scale(d, mid));
                                let (ok, dd) = meets(kd, hd, xd, rd, sign, n, reach, q);
                                if ok {
                                    lo = mid;
                                    dep = dd;
                                } else {
                                    hi = mid;
                                }
                            }
                            if lo > 0.0 && dep >= LEDGE_DEPTH * sd.depth[ia] {
                                s.ledges.push(Ledge {
                                    side: side as u8,
                                    group: (4 * side + 2 * pass + (kind_sel != BOX) as usize) as u8,
                                    which: k as u32,
                                    point: add(sd.p[ia], scale(d, lo)),
                                    normal: n,
                                    depth: dep,
                                    near: norm_rows(d) / (1u32 << LEDGE_STEPS) as f64 + EDGE,
                                });
                            }
                        }
                    }
                }
            }
        }
        // Ledges the other's own corners already hold are not new.
        let mut ledges = s.ledges.iter().peekable();
        for g in 2..GROUPS - 1 {
            while let Some(l) = ledges.next_if(|l| l.group as usize == g - 2) {
                let other = &s.sides[1 - l.side as usize];
                let k = l.which as usize;
                let close = other.met[other.met_at[k] as usize..other.met_at[k + 1] as usize]
                    .iter()
                    .any(|&o| {
                        let apart = sub(l.point, o);
                        let along = dot_c(apart, l.normal);
                        let apart = sub(apart, scale(l.normal, along));
                        norm_rows(apart) <= l.near
                    });
                if !close {
                    s.deepest[k] = s.deepest[k].max(l.depth);
                    out.push(s.pa[k] as usize, s.pb[k] as i64, l.point, l.normal, l.depth);
                }
            }
            s.cut[g + 1] = out.len();
        }
        // Two edges crossed: met once, between the nearest features.
        for k in 0..pairs {
            let ov = s.overlap[k];
            let (i, j) = (s.pa[k] as usize, s.pb[k] as usize);
            if ov > s.deepest[k] + EDGE && ov > EDGE && !self.is_mesh(i) && !self.is_mesh(j) {
                let n = s.pn[k];
                let sa = support(kind[i], half[i], position[i], &rotation[i], scale(n, -1.0));
                let sb = support(kind[j], half[j], position[j], &rotation[j], n);
                let point = [
                    0.5 * (sa[0] + sb[0]),
                    0.5 * (sa[1] + sb[1]),
                    0.5 * (sa[2] + sb[2]),
                ];
                out.push(i, j as i64, point, n, ov);
            }
        }
        s.cut[GROUPS] = out.len();
    }
}

/// A substep's length: one for all, or one a body (`_substep`'s `h`).
#[derive(Debug, Clone, Copy)]
pub enum Substep<'a> {
    One(f64),
    Each(&'a [f64]),
}

/// `_balls_met`: the normals of contacts `from..` of `c` (pair contacts)
/// between two balls turned to the way they met, and one dead on top of
/// another leant off it by [`BALL_LEAN`]. `up`: each body's up (None: the
/// world's).
pub fn balls_met(
    kind: &[u8],
    half: &[[f64; 3]],
    x: &[[f64; 3]],
    v: &[[f64; 3]],
    c: &mut Contacts,
    from: usize,
    h: Substep,
    up: Option<&[[f64; 3]]>,
) {
    let lean_up = (1.0 - BALL_LEAN * BALL_LEAN).sqrt();
    for k in from..c.len() {
        let (a, o) = (c.body[k] as usize, c.other[k]);
        if o < 0 || kind[a] != SPHERE || kind[o as usize] != SPHERE {
            continue;
        }
        let b = o as usize;
        let reach = radius(half[a]) + radius(half[b]);
        let d = sub(x[a], x[b]);
        let vr = sub(v[a], v[b]);
        let speed2 = dot_c(vr, vr);
        let along = dot_c(d, vr);
        let inside = dot_c(d, d) - reach * reach;
        let back = (along + (along * along - speed2 * inside).max(0.0).sqrt()) / speed2;
        let hh = match h {
            Substep::One(h) => h,
            Substep::Each(e) => e[a].max(e[b]),
        };
        let back = if speed2 > 1e-9 && inside < 0.0 && back.is_finite() {
            back.max(0.0).min(hh)
        } else {
            0.0
        };
        let met = sub(d, scale(vr, back));
        let length = norm_rows(met);
        if length > 1e-9 {
            c.normal[k] = [met[0] / length, met[1] / length, met[2] / length];
        }
        let n = c.normal[k];
        match up {
            Some(up) => {
                let u = up[a];
                let ny = dot_c(n, u);
                let off = sub(n, scale(u, ny));
                if norm_rows(off) < BALL_LEAN && ny.abs() > 0.5 {
                    let at = x[if ny > 0.0 { b } else { a }];
                    let (t1, t2) = across(u);
                    let angle = py_mod(
                        det::sin(dot_c(at, t1) * 12.9898 + dot_c(at, t2) * 78.233) * 43758.5453,
                        1.0,
                    ) * 2.0
                        * std::f64::consts::PI;
                    let (cs, sn, k_up) = (
                        det::cos(angle) * BALL_LEAN,
                        det::sin(angle) * BALL_LEAN,
                        np_sign(ny) * lean_up,
                    );
                    c.normal[k] = [
                        cs * t1[0] + sn * t2[0] + k_up * u[0],
                        cs * t1[1] + sn * t2[1] + k_up * u[1],
                        cs * t1[2] + sn * t2[2] + k_up * u[2],
                    ];
                }
            }
            None => {
                if det::hypot(n[0], n[2]) < BALL_LEAN {
                    let at = x[if n[1] > 0.0 { b } else { a }];
                    let angle =
                        py_mod(det::sin(at[0] * 12.9898 + at[2] * 78.233) * 43758.5453, 1.0)
                            * 2.0
                            * std::f64::consts::PI;
                    c.normal[k] = [
                        det::cos(angle) * BALL_LEAN,
                        np_sign(n[1]) * lean_up,
                        det::sin(angle) * BALL_LEAN,
                    ];
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rigid::{qmat, UNTURNED};

    #[test]
    fn pairs_of_overlapping_boxes() {
        let lo = [[0.0; 3], [5.0, 0.0, 0.0], [20.0, 0.0, 0.0], [9.0, 0.0, 0.0]];
        let hi = [
            [10.0; 3],
            [15.0, 10.0, 10.0],
            [30.0, 10.0, 10.0],
            [21.0, 10.0, 10.0],
        ];
        let mut s = PairScratch::default();
        let (mut a, mut b) = (Vec::new(), Vec::new());
        body_pairs(&lo, &hi, &[true; 4], &[true; 4], &mut s, &mut a, &mut b);
        // Sorted by lo.x: 0, 1, 3, 2.
        assert_eq!((a.clone(), b.clone()), (vec![0, 0, 1, 2], vec![1, 3, 3, 3]));
        // Only body 2 a candidate: the sweep from it alone.
        body_pairs(
            &lo,
            &hi,
            &[false, false, true, false],
            &[true; 4],
            &mut s,
            &mut a,
            &mut b,
        );
        assert_eq!((a, b), (vec![2], vec![3]));
    }

    #[test]
    fn stacked_boxes_meet_along_y() {
        let id = qmat(UNTURNED);
        let (n, d) = pair_axis_one::<false>(
            BOX,
            [10.0; 3],
            [0.0, 19.0, 0.0],
            &id,
            BOX,
            [10.0; 3],
            [0.0; 3],
            &id,
        );
        assert_eq!(n, [0.0, 1.0, 0.0]);
        assert_eq!(d, 1.0);
        let (n2, d2) = pair_axis_one::<true>(
            BOX,
            [10.0; 3],
            [0.0, 19.0, 0.0],
            &id,
            BOX,
            [10.0; 3],
            [0.0; 3],
            &id,
        );
        assert_eq!((n2, d2), (n, d));
    }

    #[test]
    fn support_of_a_box_is_its_face_middle() {
        let id = qmat(UNTURNED);
        assert_eq!(
            support(BOX, [1.0, 2.0, 3.0], [0.0; 3], &id, [0.0, 1.0, 0.0]),
            [0.0, 2.0, 0.0]
        );
        assert_eq!(
            support(SPHERE, [2.0; 3], [1.0, 0.0, 0.0], &id, [1.0, 0.0, 0.0]),
            [3.0, 0.0, 0.0]
        );
    }

    #[test]
    fn box_on_box_meets_at_its_corners() {
        let id = qmat(UNTURNED);
        let kind = [BOX, BOX];
        let half = [[10.0; 3], [10.0; 3]];
        let position = [[0.0, 19.0, 0.0], [0.0; 3]];
        let rotation = [id, id];
        let mut owner = Vec::new();
        let mut world = Vec::new();
        let mut local = Vec::new();
        for r in 0..2 {
            local.clear();
            crate::rigid::world::points(BOX, half[r], &id, [0.0, 1.0, 0.0], &mut local);
            for l in &local {
                owner.push(r as u32);
                world.push(add(position[r], *l));
            }
        }
        let mut s = PairScratch::default();
        let mut c = Contacts::default();
        pair_contacts(
            &kind,
            &half,
            &position,
            &rotation,
            &owner,
            &world,
            &[0],
            &[1],
            &mut s,
            &mut c,
        );
        // The upper box's four lower corners, then the lower's four upper.
        assert_eq!(c.len(), 8);
        assert!(c.normal.iter().all(|n| *n == [0.0, 1.0, 0.0]));
        assert!(c.depth.iter().all(|d| *d == 1.0));
    }
}
