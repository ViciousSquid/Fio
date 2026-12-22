//! Simplified collision meshes generated from models: a model's triangles
//! as a handful of boxes that follow its shape.
//!
//! Python reference: `engine/collision_simplify.py` (`simplify`,
//! `buried_share`, `_simplify_at`, `_sample`, `_close_flat`,
//! `_fill_enclosed`, `_greedy_boxes`, `_split_by_top`, `_fit_box`,
//! `_merge_boxes`, `_buries_floor`, `_box_mesh`, `SimpleMesh`).
//!
//! 1. The model's bounds are cut into a coarse grid ([`RESOLUTION`] cells
//!    along its longest side) and every cell a triangle passes through is
//!    marked, by sampling points over each triangle.
//! 2. Within every slice of the grid along each axis, holes narrower than
//!    [`CLOSE_CELLS`] cells are closed.
//! 3. Cells the outside cannot reach are solid.
//! 4. The solid cells are merged greedily into boxes; exposed faces are
//!    pulled back to the sampled surface; touching boxes merged while cheap.
//! 5. Each box is twelve outward-facing triangles, shared corners welded.
//!
//! Arithmetic is NumPy's elementwise `float64` in Python's order (no fused
//! operations: NumPy's `einsum` here sums plainly, measured), reductions over
//! three values left to right. Point order never matters (only the cells
//! they fall in and the extremes per cell are read), so the samples are
//! generated triangle by triangle.

use std::collections::HashMap;

/// Cells along the model's longest side.
pub const RESOLUTION: usize = 16;
/// A coarser try when the first gives more than [`MAX_BOXES`] boxes.
pub const FALLBACK_RESOLUTION: usize = 10;
/// Holes up to this many cells across (each way, within a slice) are closed.
pub const CLOSE_CELLS: usize = 3;
/// More boxes than this is no longer a crude shape.
pub const MAX_BOXES: usize = 48;
/// Sample points per cell width along a triangle's longest edge.
pub const SAMPLES_PER_CELL: f64 = 2.5;
/// Columns whose tops differ by more than this share of a cell's height
/// are separate boxes.
pub const TOP_TOLERANCE: f64 = 0.15;
/// A group of columns smaller than this share does not keep its own top.
pub const SMALL_GROUP: f64 = 0.25;
/// Two touching boxes are one when that adds no more than this share of
/// the model's bounding volume.
pub const MERGE_SHARE: f64 = 0.01;
/// A merge may raise a walkable top no more than this.
pub const MAX_RAISE: f64 = 9.0;
pub const WALKABLE: f64 = 16.0;
/// The player's step.
pub const STEP_HEIGHT: f64 = 18.0;
/// A simplified mesh burying more than this share of the model's walkable
/// surface is not used by default.
pub const BURY_LIMIT: f64 = 0.02;
/// How finely the walkable surface is sampled for that test.
pub const SURFACE_SPACING: f64 = 4.0;
/// The most subdivisions of one triangle's edge when sampling it.
pub const MAX_SPLITS: f64 = 96.0;

/// The twelve triangles of a box with corners numbered by bits (x, y, z),
/// all wound the same way (`_BOX_TRIS`; Python's comment says outward,
/// their right-hand normals point into the box).
pub const BOX_TRIS: [[usize; 3]; 12] = [
    [0, 2, 3],
    [0, 3, 1],
    [4, 5, 7],
    [4, 7, 6],
    [0, 1, 5],
    [0, 5, 4],
    [2, 6, 7],
    [2, 7, 3],
    [0, 4, 6],
    [0, 6, 2],
    [1, 3, 7],
    [1, 7, 5],
];

pub type V3 = [f64; 3];

/// `SimpleMesh`: vertices and triangles in the model's own space, how many
/// boxes it was made of (0 for a mesh read from a file), the convex pieces
/// it is made of, and the share of the model's walkable surface it buries.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SimpleMesh {
    pub vertices: Vec<V3>,
    pub triangles: Vec<[usize; 3]>,
    pub boxes: usize,
    pub pieces: Vec<Vec<V3>>,
    pub buried: f64,
}

impl SimpleMesh {
    /// `usable`: it buries no more than [`BURY_LIMIT`].
    pub fn usable(&self) -> bool {
        self.buried <= BURY_LIMIT
    }

    /// `edges()`: its distinct edges as sorted vertex index pairs.
    pub fn edges(&self) -> Vec<[usize; 2]> {
        let mut pairs: Vec<[usize; 2]> = Vec::with_capacity(self.triangles.len() * 3);
        for (a, b) in [(0, 1), (1, 2), (2, 0)] {
            for t in &self.triangles {
                let (p, q) = (t[a], t[b]);
                pairs.push(if p <= q { [p, q] } else { [q, p] });
            }
        }
        pairs.sort_unstable();
        pairs.dedup();
        pairs
    }

    /// `feature_edges(crease)`: edges between triangles not in one plane,
    /// and open edges (a box's twelve, not its faces' diagonals).
    pub fn feature_edges(&self, crease: f64) -> Vec<[usize; 2]> {
        let m = self.triangles.len();
        if m == 0 {
            return Vec::new();
        }
        let normals: Vec<V3> = self
            .triangles
            .iter()
            .map(|t| {
                let (a, b, c) = (self.vertices[t[0]], self.vertices[t[1]], self.vertices[t[2]]);
                let n = cross(sub(b, a), sub(c, a));
                let len = norm(n);
                let d = if len > 1e-12 { len } else { 1.0 };
                [n[0] / d, n[1] / d, n[2] / d]
            })
            .collect();
        // (pair, owner) in `concatenate` order, then a stable sort.
        let mut pairs: Vec<([usize; 2], usize)> = Vec::with_capacity(3 * m);
        for (a, b) in [(0, 1), (1, 2), (2, 0)] {
            for (k, t) in self.triangles.iter().enumerate() {
                let (p, q) = (t[a], t[b]);
                pairs.push((if p <= q { [p, q] } else { [q, p] }, k));
            }
        }
        pairs.sort_by_key(|p| p.0);
        let mut out = Vec::new();
        let mut s = 0;
        while s < pairs.len() {
            let mut e = s + 1;
            while e < pairs.len() && pairs[e].0 == pairs[s].0 {
                e += 1;
            }
            let keep = if e - s == 2 {
                let (a, b) = (normals[pairs[s].1], normals[pairs[s + 1].1]);
                a[0] * b[0] + a[1] * b[1] + a[2] * b[2] < crease
            } else {
                true
            };
            if keep {
                out.push(pairs[s].0);
            }
            s = e;
        }
        out
    }
}

#[inline]
fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// `np.cross` of two 3-vectors.
#[inline]
pub fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

/// `np.linalg.norm` of a 3-vector.
#[inline]
fn norm(a: V3) -> f64 {
    (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt()
}

/// `worth_it(model_triangles, simple_triangles)`.
pub fn worth_it(model_triangles: usize, simple_triangles: usize) -> bool {
    0 < simple_triangles && simple_triangles < model_triangles
}

/// `simplify(vertices, triangles)`: a [`SimpleMesh`] for the model, or
/// `None` when there is no simpler shape.
pub fn simplify(vertices: &[V3], triangles: &[[i64; 3]]) -> Option<SimpleMesh> {
    simplify_with(vertices, triangles, RESOLUTION)
}

pub fn simplify_with(vertices: &[V3], triangles: &[[i64; 3]], resolution: usize) -> Option<SimpleMesh> {
    if vertices.is_empty() || triangles.is_empty() {
        return None;
    }
    let n = vertices.len() as i64;
    let sound: Vec<&[i64; 3]> = triangles.iter().filter(|t| t.iter().all(|&i| 0 <= i && i < n)).collect();
    let corners: Vec<[V3; 3]> = sound
        .iter()
        .map(|t| [vertices[t[0] as usize], vertices[t[1] as usize], vertices[t[2] as usize]])
        .filter(|c| c.iter().flatten().all(|v| v.is_finite()))
        .collect();
    if corners.is_empty() {
        return None;
    }
    let mut found = None;
    for cells in [resolution, FALLBACK_RESOLUTION] {
        if let Some(mesh) = simplify_at(&corners, cells) {
            if mesh.boxes <= MAX_BOXES {
                found = Some(mesh);
                break;
            }
        }
    }
    let mut mesh = found?;
    if !worth_it(sound.len(), mesh.triangles.len()) {
        return None;
    }
    mesh.buried = buried_share(&corners, &mesh, STEP_HEIGHT);
    Some(mesh)
}

/// `buried_share(corners, mesh, depth)`.
pub fn buried_share(corners: &[[V3; 3]], mesh: &SimpleMesh, depth: f64) -> f64 {
    if mesh.pieces.is_empty() {
        return 0.0;
    }
    let up: Vec<[V3; 3]> = corners
        .iter()
        .filter(|c| {
            let n = cross(sub(c[1], c[0]), sub(c[2], c[0]));
            let len = norm(n);
            n[1] / len.max(1e-12) > 0.7
        })
        .copied()
        .collect();
    if up.is_empty() {
        return 0.0;
    }
    let spacing = SURFACE_SPACING;
    let spot = |p: &V3| ((p[0] / spacing).floor() as i64, (p[2] / spacing).floor() as i64);
    let mut tops: HashMap<(i64, i64), f64> = HashMap::new();
    sample(corners, spacing, |p| {
        let t = tops.entry(spot(&p)).or_insert(f64::NEG_INFINITY);
        if p[1] > *t {
            *t = p[1];
        }
    });
    let mut walk: Vec<V3> = Vec::new();
    sample(&up, spacing, |p| {
        let top = tops.get(&spot(&p)).copied().unwrap_or(f64::NEG_INFINITY);
        if p[1] >= top - 1.0 {
            walk.push(p);
        }
    });
    if walk.is_empty() {
        return 0.0;
    }
    let boxes: Vec<(V3, V3)> = mesh.pieces.iter().map(|p| min_max(p)).collect();
    let mut deeper = 0usize;
    for w in &walk {
        let mut deepest = 0.0f64;
        for (lo, hi) in &boxes {
            let inside = w[0] > lo[0] + 0.5
                && w[2] > lo[2] + 0.5
                && w[0] < hi[0] - 0.5
                && w[2] < hi[2] - 0.5
                && w[1] >= lo[1] - 0.5
                && w[1] < hi[1] - 0.5;
            if inside {
                deepest = deepest.max(hi[1] - w[1]);
            }
        }
        if deepest > depth {
            deeper += 1;
        }
    }
    deeper as f64 / walk.len() as f64
}

fn min_max(points: &[V3]) -> (V3, V3) {
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for p in points {
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    (lo, hi)
}

/// `_sample(corners, spacing)`: calls `f` with points over every triangle,
/// no more than `spacing` apart along any edge (corners included).
pub fn sample(corners: &[[V3; 3]], spacing: f64, mut f: impl FnMut(V3)) {
    for c in corners {
        f(c[0]);
        f(c[1]);
        f(c[2]);
    }
    let step = if spacing > 1e-9 { spacing } else { 1e-9 };
    for c in corners {
        let longest = norm(sub(c[1], c[0])).max(norm(sub(c[2], c[1]))).max(norm(sub(c[0], c[2])));
        let splits = (longest / step).ceil().clamp(1.0, MAX_SPLITS) as i64;
        if splits <= 1 {
            continue;
        }
        let kf = splits as f64;
        for i in 0..=splits {
            for j in 0..=(splits - i) {
                let a = i as f64 / kf;
                let b = j as f64 / kf;
                let w = [1.0 - a - b, a, b];
                f([
                    (w[0] * c[0][0] + w[1] * c[1][0]) + w[2] * c[2][0],
                    (w[0] * c[0][1] + w[1] * c[1][1]) + w[2] * c[2][1],
                    (w[0] * c[0][2] + w[1] * c[1][2]) + w[2] * c[2][2],
                ]);
            }
        }
    }
}

/// A 3-D boolean grid in C order.
#[derive(Clone, Debug, PartialEq)]
struct Grid {
    n: [usize; 3],
    v: Vec<bool>,
}

impl Grid {
    fn new(n: [usize; 3]) -> Grid {
        Grid { n, v: vec![false; n[0] * n[1] * n[2]] }
    }
    #[inline]
    fn at(&self, x: usize, y: usize, z: usize) -> usize {
        (x * self.n[1] + y) * self.n[2] + z
    }
    #[inline]
    fn get(&self, x: usize, y: usize, z: usize) -> bool {
        self.v[self.at(x, y, z)]
    }
    #[inline]
    fn set(&mut self, x: usize, y: usize, z: usize, b: bool) {
        let i = self.at(x, y, z);
        self.v[i] = b;
    }
    fn stride(&self, axis: usize) -> usize {
        match axis {
            0 => self.n[1] * self.n[2],
            1 => self.n[2],
            _ => 1,
        }
    }
    /// Padded by `r` empty cells each way along `axes`.
    fn pad(&self, r: [usize; 3]) -> Grid {
        let n = [self.n[0] + 2 * r[0], self.n[1] + 2 * r[1], self.n[2] + 2 * r[2]];
        let mut g = Grid::new(n);
        for x in 0..self.n[0] {
            for y in 0..self.n[1] {
                for z in 0..self.n[2] {
                    if self.get(x, y, z) {
                        g.set(x + r[0], y + r[1], z + r[2], true);
                    }
                }
            }
        }
        g
    }
    fn crop(&self, r: [usize; 3]) -> Grid {
        let n = [self.n[0] - 2 * r[0], self.n[1] - 2 * r[1], self.n[2] - 2 * r[2]];
        let mut g = Grid::new(n);
        for x in 0..n[0] {
            for y in 0..n[1] {
                for z in 0..n[2] {
                    g.set(x, y, z, self.get(x + r[0], y + r[1], z + r[2]));
                }
            }
        }
        g
    }
    /// `_shift_or` (`or`) / `_shift_and` (`!or`) by `r` along `axis`,
    /// outside the grid empty.
    fn shift(&self, axis: usize, r: usize, or: bool) -> Grid {
        if r == 0 {
            return self.clone();
        }
        let len = self.n[axis];
        let st = self.stride(axis);
        let mut out = Grid::new(self.n);
        for i in 0..self.v.len() {
            let pos = (i / st) % len;
            let mut acc = !or;
            for s in 0..=2 * r {
                let p = pos as i64 + s as i64 - r as i64;
                let cell = if p < 0 || p >= len as i64 {
                    false
                } else {
                    self.v[(i as i64 + (p - pos as i64) * st as i64) as usize]
                };
                if or {
                    acc |= cell;
                } else {
                    acc &= cell;
                }
            }
            out.v[i] = acc;
        }
        out
    }
}

/// `_close_flat(solid, normal_axis, r)`.
fn close_flat(solid: &Grid, normal_axis: usize, r: usize) -> Grid {
    let others: Vec<usize> = (0..3).filter(|&k| k != normal_axis).collect();
    let (a, b) = (others[0], others[1]);
    let mut pad = [r; 3];
    pad[normal_axis] = 0;
    let grid = solid.pad(pad);
    let grown = grid.shift(a, r, true).shift(b, r, true);
    let closed = grown.shift(a, r, false).shift(b, r, false);
    closed.crop(pad)
}

/// `_fill_enclosed(solid)`: every empty cell the outside cannot reach is
/// solid (the iterated growth's fixed point is the flood fill).
fn fill_enclosed(solid: &Grid) -> Grid {
    let g = solid.pad([1; 3]);
    let n = g.n;
    let mut outside = vec![false; g.v.len()];
    let mut stack = Vec::new();
    for x in 0..n[0] {
        for y in 0..n[1] {
            for z in 0..n[2] {
                let border = x == 0 || y == 0 || z == 0 || x == n[0] - 1 || y == n[1] - 1 || z == n[2] - 1;
                let i = g.at(x, y, z);
                if border && !g.v[i] {
                    outside[i] = true;
                    stack.push((x, y, z));
                }
            }
        }
    }
    while let Some((x, y, z)) = stack.pop() {
        let mut visit = |x: usize, y: usize, z: usize| {
            let i = g.at(x, y, z);
            if !g.v[i] && !outside[i] {
                outside[i] = true;
                stack.push((x, y, z));
            }
        };
        if x > 0 {
            visit(x - 1, y, z);
        }
        if x + 1 < n[0] {
            visit(x + 1, y, z);
        }
        if y > 0 {
            visit(x, y - 1, z);
        }
        if y + 1 < n[1] {
            visit(x, y + 1, z);
        }
        if z > 0 {
            visit(x, y, z - 1);
        }
        if z + 1 < n[2] {
            visit(x, y, z + 1);
        }
    }
    let mut out = Grid::new(solid.n);
    for x in 0..solid.n[0] {
        for y in 0..solid.n[1] {
            for z in 0..solid.n[2] {
                out.set(x, y, z, !outside[g.at(x + 1, y + 1, z + 1)]);
            }
        }
    }
    out
}

/// A box of cell indices, `hi` exclusive.
type CellBox = ([usize; 3], [usize; 3]);

/// `_greedy_boxes(solid)`.
fn greedy_boxes(solid: &Grid) -> Vec<CellBox> {
    let mut left = solid.clone();
    let [nx, ny, nz] = solid.n;
    let mut boxes = Vec::new();
    for y in 0..ny {
        for z in 0..nz {
            for x in 0..nx {
                if !left.get(x, y, z) {
                    continue;
                }
                let mut x1 = x + 1;
                while x1 < nx && left.get(x1, y, z) {
                    x1 += 1;
                }
                let mut z1 = z + 1;
                while z1 < nz && (x..x1).all(|i| left.get(i, y, z1)) {
                    z1 += 1;
                }
                let mut y1 = y + 1;
                while y1 < ny && (x..x1).all(|i| (z..z1).all(|k| left.get(i, y1, k))) {
                    y1 += 1;
                }
                for i in x..x1 {
                    for j in y..y1 {
                        for k in z..z1 {
                            left.set(i, j, k, false);
                        }
                    }
                }
                boxes.push(([x, y, z], [x1, y1, z1]));
            }
        }
    }
    boxes
}

/// `_simplify_at(corners, resolution)`.
fn simplify_at(corners: &[[V3; 3]], resolution: usize) -> Option<SimpleMesh> {
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for c in corners {
        for p in c {
            for k in 0..3 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
    }
    let extent = sub(hi, lo);
    let longest = extent[0].max(extent[1]).max(extent[2]);
    if !longest.is_finite() || longest <= 1e-6 {
        return None;
    }
    let target = longest / resolution as f64;
    let mut counts = [0usize; 3];
    let mut cell = [0.0; 3];
    for k in 0..3 {
        counts[k] = (extent[k] / target - 1e-9).ceil().max(1.0) as usize;
        cell[k] = if extent[k] > 1e-6 { extent[k] / counts[k] as f64 } else { target };
    }
    let size = counts[0] * counts[1] * counts[2];
    let mut solid = Grid::new(counts);
    let mut cell_lo = vec![[f64::INFINITY; 3]; size];
    let mut cell_hi = vec![[f64::NEG_INFINITY; 3]; size];
    let spacing = cell[0].min(cell[1]).min(cell[2]) / SAMPLES_PER_CELL;
    sample(corners, spacing, |p| {
        let mut idx = [0usize; 3];
        for k in 0..3 {
            let f = ((p[k] - lo[k]) / cell[k]).floor();
            // `astype(int64)` then `clip(0, counts - 1)`.
            let i = f as i64;
            idx[k] = i.clamp(0, counts[k] as i64 - 1) as usize;
        }
        let at = solid.at(idx[0], idx[1], idx[2]);
        solid.v[at] = true;
        for k in 0..3 {
            if p[k] < cell_lo[at][k] {
                cell_lo[at][k] = p[k];
            }
            if p[k] > cell_hi[at][k] {
                cell_hi[at][k] = p[k];
            }
        }
    });
    for axis in 0..3 {
        let closed = close_flat(&solid, axis, CLOSE_CELLS);
        for (s, c) in solid.v.iter_mut().zip(&closed.v) {
            *s |= *c;
        }
    }
    let solid = fill_enclosed(&solid);
    let boxes = greedy_boxes(&solid);
    if boxes.is_empty() {
        return None;
    }
    let empty = |boxes: usize| SimpleMesh { boxes, ..Default::default() };
    if boxes.len() > MAX_BOXES {
        return Some(empty(boxes.len()));
    }
    let tolerance = TOP_TOLERANCE * cell[1];
    let boxes: Vec<CellBox> = boxes
        .iter()
        .flat_map(|b| split_by_top(*b, &solid, &cell_hi, tolerance, cell))
        .collect();
    if boxes.len() > MAX_BOXES {
        return Some(empty(boxes.len()));
    }
    let shapes: Vec<(V3, V3)> = boxes.iter().map(|b| fit_box(*b, &solid, lo, cell, &cell_lo, &cell_hi)).collect();
    let span = [extent[0].max(cell[0]), extent[1].max(cell[1]), extent[2].max(cell[2])];
    let shapes = merge_boxes(shapes, MERGE_SHARE * (span[0] * span[1] * span[2]));
    Some(box_mesh(&shapes))
}

/// `_split_by_top(box, solid, cell_hi, tolerance, cell)`.
fn split_by_top(bx: CellBox, solid: &Grid, cell_hi: &[[f64; 3]], tolerance: f64, cell: V3) -> Vec<CellBox> {
    let ([x0, y0, z0], [x1, y1, z1]) = bx;
    let ny = solid.n[1];
    let (dx, dz) = (x1 - x0, z1 - z0);
    let at2 = |x: usize, z: usize| x * dz + z;
    let mut tops = vec![f64::NEG_INFINITY; dx * dz];
    let mut covered = vec![false; dx * dz];
    for x in 0..dx {
        for z in 0..dz {
            let mut t = f64::NEG_INFINITY;
            for y in y0..y1 {
                let h = cell_hi[solid.at(x0 + x, y, z0 + z)][1];
                if h > t {
                    t = h;
                }
            }
            tops[at2(x, z)] = t;
            if y1 < ny {
                covered[at2(x, z)] = solid.get(x0 + x, y1, z0 + z);
            }
        }
    }
    let known: Vec<bool> = (0..dx * dz).map(|i| tops[i].is_finite() && !covered[i]).collect();
    if !known.iter().any(|&k| k) {
        return vec![bx];
    }
    let any_covered = covered.iter().any(|&c| c);
    let mut heights: Vec<f64> = (0..dx * dz).filter(|&i| known[i]).map(|i| tops[i]).collect();
    heights.sort_by(by_number);
    heights.dedup();
    let mut group_of = vec![0i64; heights.len()];
    for k in 1..heights.len() {
        group_of[k] = group_of[k - 1] + i64::from(heights[k] - heights[k - 1] > tolerance);
    }
    if *group_of.last().unwrap() == 0 && !any_covered {
        return vec![bx];
    }
    let mut ids = vec![-1i64; dx * dz];
    for i in 0..dx * dz {
        if known[i] {
            let h = heights.partition_point(|&v| v < tops[i]);
            ids[i] = group_of[h];
        }
    }
    let total = known.iter().filter(|&&k| k).count() as f64;
    loop {
        let mut present: Vec<i64> = ids.iter().copied().filter(|&g| g >= 0).collect();
        present.sort_unstable();
        present.dedup();
        if present.len() <= 1 {
            break;
        }
        let size = |g: i64| ids.iter().filter(|&&v| v == g).count();
        let peak = |g: i64| {
            (0..ids.len()).filter(|&i| ids[i] == g).map(|i| tops[i]).fold(f64::NEG_INFINITY, f64::max)
        };
        let walkable = |g: i64| {
            let (mut xmin, mut xmax, mut zmin, mut zmax) = (usize::MAX, 0, usize::MAX, 0);
            for x in 0..dx {
                for z in 0..dz {
                    if ids[at2(x, z)] == g {
                        xmin = xmin.min(x);
                        xmax = xmax.max(x);
                        zmin = zmin.min(z);
                        zmax = zmax.max(z);
                    }
                }
            }
            (xmax - xmin + 1) as f64 * cell[0] >= WALKABLE && (zmax - zmin + 1) as f64 * cell[2] >= WALKABLE
        };
        let sizes: Vec<usize> = present.iter().map(|&g| size(g)).collect();
        let peaks: Vec<f64> = present.iter().map(|&g| peak(g)).collect();
        let mut small: Vec<(usize, usize)> = Vec::new();
        for gi in 0..present.len() {
            if sizes[gi] as f64 >= SMALL_GROUP * total {
                continue;
            }
            // `min(higher, key=peak)`: the first lowest of those above.
            let mut above: Option<usize> = None;
            for hi in 0..present.len() {
                if peaks[hi] > peaks[gi] && above.is_none_or(|a| peaks[hi] < peaks[a]) {
                    above = Some(hi);
                }
            }
            let Some(above) = above else { continue };
            if peaks[above] - peaks[gi] > MAX_RAISE && walkable(present[gi]) {
                continue;
            }
            small.push((gi, above));
        }
        if small.is_empty() {
            break;
        }
        let mut pick = small[0];
        for &s in &small[1..] {
            if sizes[s.0] < sizes[pick.0] {
                pick = s;
            }
        }
        let (g, above) = (present[pick.0], present[pick.1]);
        for v in ids.iter_mut() {
            if *v == g {
                *v = above;
            }
        }
    }
    {
        let mut present: Vec<i64> = ids.iter().copied().filter(|&g| g >= 0).collect();
        present.sort_unstable();
        present.dedup();
        if present.len() <= 1 && !any_covered {
            return vec![bx];
        }
    }
    let cover_id = ids.iter().copied().max().unwrap() + 1;
    for i in 0..ids.len() {
        if covered[i] {
            ids[i] = cover_id;
        }
    }
    while ids.iter().any(|&v| v < 0) {
        let mut grown = ids.clone();
        for axis in 0..2 {
            for step in [1i64, -1] {
                for x in 0..dx {
                    for z in 0..dz {
                        // np.roll(ids, step, axis), its wrapped edge cleared.
                        let (sx, sz) = if axis == 0 { (x as i64 - step, z as i64) } else { (x as i64, z as i64 - step) };
                        let shifted = if sx < 0 || sz < 0 || sx >= dx as i64 || sz >= dz as i64 {
                            -1
                        } else {
                            ids[at2(sx as usize, sz as usize)]
                        };
                        let i = at2(x, z);
                        if grown[i] < 0 && shifted >= 0 {
                            grown[i] = shifted;
                        }
                    }
                }
            }
        }
        if grown == ids {
            let top = ids.iter().copied().max().unwrap();
            for v in grown.iter_mut() {
                if *v < 0 {
                    *v = top;
                }
            }
        }
        ids = grown;
    }
    let mut left = vec![true; dx * dz];
    let mut parts = Vec::new();
    for z in 0..dz {
        for x in 0..dx {
            if !left[at2(x, z)] {
                continue;
            }
            let seed = ids[at2(x, z)];
            let mut xe = x + 1;
            while xe < dx && left[at2(xe, z)] && ids[at2(xe, z)] == seed {
                xe += 1;
            }
            let mut ze = z + 1;
            while ze < dz && (x..xe).all(|i| left[at2(i, ze)] && ids[at2(i, ze)] == seed) {
                ze += 1;
            }
            for i in x..xe {
                for k in z..ze {
                    left[at2(i, k)] = false;
                }
            }
            parts.push(([x0 + x, y0, z0 + z], [x0 + xe, y1, z0 + ze]));
        }
    }
    parts
}

/// `_fit_box(box, solid, lo, cell, cell_lo, cell_hi)`.
fn fit_box(bx: CellBox, solid: &Grid, lo: V3, cell: V3, cell_lo: &[[f64; 3]], cell_hi: &[[f64; 3]]) -> (V3, V3) {
    let (starts, ends) = bx;
    let mut b_lo = [0.0; 3];
    let mut b_hi = [0.0; 3];
    for k in 0..3 {
        b_lo[k] = lo[k] + starts[k] as f64 * cell[k];
        b_hi[k] = lo[k] + ends[k] as f64 * cell[k];
    }
    let mut s_lo = [f64::INFINITY; 3];
    let mut s_hi = [f64::NEG_INFINITY; 3];
    for x in starts[0]..ends[0] {
        for y in starts[1]..ends[1] {
            for z in starts[2]..ends[2] {
                let i = solid.at(x, y, z);
                for k in 0..3 {
                    s_lo[k] = s_lo[k].min(cell_lo[i][k]);
                    s_hi[k] = s_hi[k].max(cell_hi[i][k]);
                }
            }
        }
    }
    let shape = solid.n;
    for axis in 0..3 {
        for side in 0..2 {
            let k = if side == 0 { starts[axis] as i64 - 1 } else { ends[axis] as i64 };
            let mut exposed = true;
            if 0 <= k && k < shape[axis] as i64 {
                let mut s = starts;
                let mut e = ends;
                s[axis] = k as usize;
                e[axis] = k as usize + 1;
                let mut any = false;
                'scan: for x in s[0]..e[0] {
                    for y in s[1]..e[1] {
                        for z in s[2]..e[2] {
                            if solid.get(x, y, z) {
                                any = true;
                                break 'scan;
                            }
                        }
                    }
                }
                exposed = !any;
            }
            if !exposed {
                continue;
            }
            if side == 0 && s_lo[axis].is_finite() {
                if s_lo[axis] > b_lo[axis] {
                    b_lo[axis] = s_lo[axis];
                }
            } else if side == 1 && s_hi[axis].is_finite() && s_hi[axis] < b_hi[axis] {
                b_hi[axis] = s_hi[axis];
            }
        }
    }
    for k in 0..3 {
        if b_hi[k] - b_lo[k] < 1e-3 {
            b_hi[k] = b_lo[k] + 1e-3;
        }
    }
    (b_lo, b_hi)
}

fn volume(lo: V3, hi: V3) -> f64 {
    let d = [(hi[0] - lo[0]).max(0.0), (hi[1] - lo[1]).max(0.0), (hi[2] - lo[2]).max(0.0)];
    d[0] * d[1] * d[2]
}

/// `_buries_floor(lo, hi, merged_hi)`.
fn buries_floor(lo: V3, hi: V3, merged_hi: V3) -> bool {
    merged_hi[1] - hi[1] > MAX_RAISE && hi[0] - lo[0] >= WALKABLE && hi[2] - lo[2] >= WALKABLE
}

/// `_merge_boxes(shapes, budget)`.
fn merge_boxes(shapes: Vec<(V3, V3)>, budget: f64) -> Vec<(V3, V3)> {
    let mut boxes = shapes;
    let eps = 1e-3;
    let min3 = |a: V3, b: V3| [a[0].min(b[0]), a[1].min(b[1]), a[2].min(b[2])];
    let max3 = |a: V3, b: V3| [a[0].max(b[0]), a[1].max(b[1]), a[2].max(b[2])];
    while boxes.len() > 1 {
        let mut best: Option<(f64, usize, usize, V3, V3)> = None;
        for i in 0..boxes.len() {
            let (a_lo, a_hi) = boxes[i];
            for j in i + 1..boxes.len() {
                let (b_lo, b_hi) = boxes[j];
                if (0..3).any(|k| a_lo[k] > b_hi[k] + eps) || (0..3).any(|k| b_lo[k] > a_hi[k] + eps) {
                    continue;
                }
                let (u_lo, u_hi) = (min3(a_lo, b_lo), max3(a_hi, b_hi));
                if buries_floor(a_lo, a_hi, u_hi) || buries_floor(b_lo, b_hi, u_hi) {
                    continue;
                }
                let overlap = volume(max3(a_lo, b_lo), min3(a_hi, b_hi));
                let added = volume(u_lo, u_hi) - volume(a_lo, a_hi) - volume(b_lo, b_hi) + overlap;
                if added <= budget && best.as_ref().is_none_or(|b| added < b.0) {
                    best = Some((added, i, j, u_lo, u_hi));
                }
            }
        }
        let Some((_, i, j, u_lo, u_hi)) = best else { break };
        let mut next: Vec<(V3, V3)> = boxes.iter().enumerate().filter(|(k, _)| *k != i && *k != j).map(|(_, b)| *b).collect();
        next.push((u_lo, u_hi));
        boxes = next;
    }
    let within = |a: V3, b: V3, lo: bool| (0..3).all(|k| if lo { a[k] >= b[k] - 1e-6 } else { a[k] <= b[k] + 1e-6 });
    let mut kept = Vec::new();
    for (k, &(lo, hi)) in boxes.iter().enumerate() {
        let inside = boxes.iter().enumerate().any(|(m, &(o_lo, o_hi))| {
            m != k
                && within(lo, o_lo, true)
                && within(hi, o_hi, false)
                && !(m > k && within(o_lo, lo, true) && within(o_hi, hi, false))
        });
        if !inside {
            kept.push((lo, hi));
        }
    }
    kept
}

/// NumPy's `np.round(x, 4)`: `rint(x * 10000) / 10000`.
#[inline]
pub fn np_round4(x: f64) -> f64 {
    (x * 10000.0).round_ties_even() / 10000.0
}

/// `_box_mesh(shapes)`: one mesh of the boxes, shared corners welded.
fn box_mesh(shapes: &[(V3, V3)]) -> SimpleMesh {
    let mut corners: Vec<V3> = Vec::with_capacity(shapes.len() * 8);
    let mut tris: Vec<[usize; 3]> = Vec::with_capacity(shapes.len() * 12);
    for (b_lo, b_hi) in shapes {
        let base = corners.len();
        for bits in 0..8 {
            corners.push([
                if bits & 4 != 0 { b_hi[0] } else { b_lo[0] },
                if bits & 2 != 0 { b_hi[1] } else { b_lo[1] },
                if bits & 1 != 0 { b_hi[2] } else { b_lo[2] },
            ]);
        }
        for t in BOX_TRIS {
            tris.push([t[0] + base, t[1] + base, t[2] + base]);
        }
    }
    let (welded, inverse) = weld(&corners);
    let pieces = (0..shapes.len()).map(|k| corners[k * 8..(k + 1) * 8].to_vec()).collect();
    SimpleMesh {
        vertices: welded,
        triangles: tris.iter().map(|t| [inverse[t[0]], inverse[t[1]], inverse[t[2]]]).collect(),
        boxes: shapes.len(),
        pieces,
        buried: 0.0,
    }
}

/// Numbers in order; one that is no number (a damaged model's) has a place
/// too, where comparing it would stop the program.
fn by_number(a: &f64, b: &f64) -> std::cmp::Ordering {
    a.partial_cmp(b).unwrap_or_else(|| a.total_cmp(b))
}

/// `np.unique(np.round(corners, 4), axis=0, return_inverse=True)`, each
/// unique key's vertex the last corner mapped to it (`welded[inverse] =
/// corners`).
pub fn weld(corners: &[V3]) -> (Vec<V3>, Vec<usize>) {
    let keys: Vec<V3> = corners.iter().map(|c| c.map(np_round4)).collect();
    let mut order: Vec<usize> = (0..corners.len()).collect();
    let cmp = |a: &V3, b: &V3| {
        by_number(&a[0], &b[0]).then(by_number(&a[1], &b[1])).then(by_number(&a[2], &b[2]))
    };
    order.sort_by(|&i, &j| cmp(&keys[i], &keys[j]));
    let mut inverse = vec![0usize; corners.len()];
    let mut welded: Vec<V3> = Vec::new();
    let mut last_key: Option<V3> = None;
    for &i in &order {
        if last_key.is_none_or(|k| cmp(&k, &keys[i]) != std::cmp::Ordering::Equal) {
            welded.push([0.0; 3]);
            last_key = Some(keys[i]);
        }
        inverse[i] = welded.len() - 1;
    }
    for (i, c) in corners.iter().enumerate() {
        welded[inverse[i]] = *c;
    }
    (welded, inverse)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cube(lo: V3, hi: V3) -> (Vec<V3>, Vec<[i64; 3]>) {
        let mut v = Vec::new();
        for bits in 0..8 {
            v.push([
                if bits & 4 != 0 { hi[0] } else { lo[0] },
                if bits & 2 != 0 { hi[1] } else { lo[1] },
                if bits & 1 != 0 { hi[2] } else { lo[2] },
            ]);
        }
        (v, BOX_TRIS.iter().map(|t| [t[0] as i64, t[1] as i64, t[2] as i64]).collect())
    }

    #[test]
    fn a_box_is_not_worth_simplifying() {
        // Twelve triangles: one box would need as many.
        let (v, t) = cube([0.0; 3], [10.0, 20.0, 30.0]);
        assert!(simplify(&v, &t).is_none());
    }

    #[test]
    fn welding_keeps_the_last_corner_of_each_key() {
        let (w, inv) = weld(&[[1.0, 0.0, 0.0], [0.0, 0.0, 0.0], [1.00000001, 0.0, 0.0]]);
        assert_eq!(w, vec![[0.0, 0.0, 0.0], [1.00000001, 0.0, 0.0]]);
        assert_eq!(inv, vec![1, 0, 1]);
    }

    #[test]
    fn a_box_meshes_to_twelve_consistently_wound_triangles() {
        let m = box_mesh(&[([0.0; 3], [1.0, 2.0, 3.0])]);
        assert_eq!(m.vertices.len(), 8);
        assert_eq!(m.triangles.len(), 12);
        assert_eq!(m.feature_edges(0.999).len(), 12);
        assert_eq!(m.edges().len(), 18);
        for t in &m.triangles {
            let (a, b, c) = (m.vertices[t[0]], m.vertices[t[1]], m.vertices[t[2]]);
            let n = cross(sub(b, a), sub(c, a));
            let centre = [(a[0] + b[0] + c[0]) / 3.0 - 0.5, (a[1] + b[1] + c[1]) / 3.0 - 1.0, (a[2] + b[2] + c[2]) / 3.0 - 1.5];
            // Python's table winds every face the same way (its normals
            // point into the box).
            assert!(n[0] * centre[0] + n[1] * centre[1] + n[2] * centre[2] < 0.0);
        }
    }
}
