//! Where curves touch, so they meet without a crack or a shading seam
//! (`engine/patch_seams.py`).
//!
//! Two curves touch along an edge when a whole boundary row or column of
//! one has the same control points, in the world, as one of the other's, in
//! either order. Linked edges are subdivided alike, at the finest of the
//! curves that meet through them (no T-junction, no crack), and where the
//! surfaces join within [`SMOOTH_DEGREES`] their edge vertices share one
//! normal. A sharper join stays a crease. A curve that touches nothing has
//! no seam.

use std::collections::HashMap;

use fio_json::{Map, Value};
use fio_math::DVec3;

use crate::kernel::dot;
use crate::patch::{self, Grid, KEY};
use crate::patch_mesh::{is_inverted, tessellate, visible_normals, PatchMesh, Seam};

/// How far apart two control points of a shared edge may be.
pub const TOUCH: f64 = 1e-3;
/// Edge vertices whose normals differ by less than this share one.
pub const SMOOTH_DEGREES: f64 = 30.0;
/// `cos(30 degrees)`.
const SMOOTH: f64 = 0.866_025_403_784_438_6;

/// Spatial-hash cell for the edges' first control points, and its offset: a
/// grid-snapped point lies well inside a cell, so it is looked for in one.
const CELL_SHIFT: f64 = 0.371;

/// A curve as the seam search sees it. Its normals are kept between
/// searches, so dragging one curve works out only its own again.
#[derive(Clone, Debug)]
pub struct SeamCurve {
    grid: Grid,
    pos: DVec3,
    sub: (usize, usize),
    inverted: bool,
    /// The four boundary lines in the world; empty for a pole.
    lines: [Vec<DVec3>; 4],
    normals: Option<((usize, usize), Vec<DVec3>)>,
}

impl SeamCurve {
    pub fn new(brush: &Map) -> Option<SeamCurve> {
        let p = brush.get(KEY)?.as_object()?;
        let grid = patch::grid(p).filter(Grid::is_patch)?;
        let pos = crate::py::pos_of(brush);
        let line = |mut l: Vec<DVec3>| {
            l.iter_mut().for_each(|q| *q = *q + pos);
            let (lo, hi) = l.iter().fold((l[0], l[0]), |(a, b), q| (a.min(*q), b.max(*q)));
            if (hi - lo).max_element() <= TOUCH {
                l.clear(); // a pole: every point the same
            }
            l
        };
        let lines = [
            line(grid.row(0)),
            line(grid.row(grid.height - 1)),
            line(grid.col(0)),
            line(grid.col(grid.width - 1)),
        ];
        Some(SeamCurve { pos, sub: patch::subdivisions(p), inverted: is_inverted(p), lines, normals: None, grid })
    }

    /// Would `brush` give the same seams as this curve does?
    pub fn is(&self, brush: &Map) -> bool {
        let Some(p) = brush.get(KEY).and_then(Value::as_object) else { return false };
        crate::py::pos_of(brush) == self.pos
            && patch::subdivisions(p) == self.sub
            && is_inverted(p) == self.inverted
            && patch::grid(p).as_ref() == Some(&self.grid)
    }

    fn normals(&mut self, sub: (usize, usize)) -> &[DVec3] {
        if self.normals.as_ref().is_none_or(|n| n.0 != sub) {
            self.normals = Some((sub, visible_normals(&self.grid, sub, self.inverted)));
        }
        &self.normals.as_ref().unwrap().1
    }

    /// The tessellation's `(rows, cols)` at `sub`.
    fn shape(&self, sub: (usize, usize)) -> (usize, usize) {
        ((self.grid.height - 1) / 2 * sub.1 + 1, (self.grid.width - 1) / 2 * sub.0 + 1)
    }
}

/// An edge two curves share: `(i, side_i, j, side_j, reversed)`, `i < j`;
/// sides are row 0, the last row, column 0, the last column.
pub type SharedEdge = (usize, usize, usize, usize, bool);

/// `shared_edges(brushes)`.
pub fn shared_edges(curves: &[&SeamCurve]) -> Vec<SharedEdge> {
    let lines: Vec<(usize, usize, &[DVec3])> = curves
        .iter()
        .enumerate()
        .flat_map(|(i, c)| c.lines.iter().enumerate().map(move |(s, l)| (i, s, l.as_slice())))
        .filter(|l| !l.2.is_empty())
        .collect();
    let cell = |p: DVec3, by: f64| -> [i64; 3] { [p.x, p.y, p.z].map(|v| (v + CELL_SHIFT + by).floor() as i64) };
    // Each line under the cell of each of its ends, looked up by the cells
    // its first point may be in.
    let mut cells: HashMap<[i64; 3], Vec<usize>> = HashMap::with_capacity(lines.len() * 2);
    for (k, (_, _, l)) in lines.iter().enumerate() {
        let (a, b) = (cell(l[0], 0.0), cell(l[l.len() - 1], 0.0));
        cells.entry(a).or_default().push(k);
        if a != b {
            cells.entry(b).or_default().push(k);
        }
    }
    let same = |a: DVec3, b: DVec3| (a - b).abs().max_element() <= TOUCH;
    let mut found = Vec::new();
    let mut near = Vec::new();
    for (k, &(i, side, line)) in lines.iter().enumerate() {
        near.clear();
        let (lo, hi) = (cell(line[0], -TOUCH), cell(line[0], TOUCH));
        for x in lo[0]..=hi[0] {
            for y in lo[1]..=hi[1] {
                for z in lo[2]..=hi[2] {
                    near.extend(cells.get(&[x, y, z]).into_iter().flatten().copied().filter(|&m| m > k));
                }
            }
        }
        near.sort_unstable();
        near.dedup();
        for &m in &near {
            let (j, side_j, other) = lines[m];
            if j == i || other.len() != line.len() {
                continue;
            }
            let rev = if line.iter().zip(other).all(|(a, b)| same(*a, *b)) {
                false
            } else if line.iter().zip(other.iter().rev()).all(|(a, b)| same(*a, *b)) {
                true
            } else {
                continue;
            };
            found.push((i, side, j, side_j, rev));
        }
    }
    found
}

fn find(parent: &mut [usize], a: usize) -> usize {
    let mut root = a;
    while parent[root] != root {
        root = parent[root];
    }
    let mut a = a;
    while parent[a] != root {
        a = std::mem::replace(&mut parent[a], root);
    }
    root
}

/// Join two sets; the smaller root stays, so a set is named by its least
/// member.
fn join(parent: &mut [usize], a: usize, b: usize) {
    let (a, b) = (find(parent, a), find(parent, b));
    parent[a.max(b)] = a.min(b);
}

fn edge_vertices(side: usize, (rows, cols): (usize, usize)) -> Vec<usize> {
    match side {
        0 => (0..cols).collect(),
        1 => (0..cols).map(|c| (rows - 1) * cols + c).collect(),
        2 => (0..rows).map(|r| r * cols).collect(),
        _ => (0..rows).map(|r| r * cols + cols - 1).collect(),
    }
}

/// `find_seams`: each curve's seam, `None` for one that touches no other.
pub fn find_seams(curves: &mut [&mut SeamCurve]) -> Vec<Option<Seam>> {
    let n = curves.len();
    let edges = shared_edges(&curves.iter().map(|c| &**c).collect::<Vec<_>>());
    let mut out: Vec<Option<Seam>> = vec![None; n];
    if edges.is_empty() {
        return out;
    }
    // Subdivisions: each curve's u (2i) and v (2i + 1) linked across the
    // shared edges, every linked set at the finest of its members.
    let mut subs: Vec<usize> = (0..2 * n).collect();
    let mut joined = vec![false; n];
    let axis = |side: usize| usize::from(side >= 2);
    for &(i, si, j, sj, _) in &edges {
        join(&mut subs, 2 * i + axis(si), 2 * j + axis(sj));
        joined[i] = true;
        joined[j] = true;
    }
    let mut finest = vec![0; 2 * n];
    for i in (0..n).filter(|&i| joined[i]) {
        for (a, own) in [curves[i].sub.0, curves[i].sub.1].into_iter().enumerate() {
            let root = find(&mut subs, 2 * i + a);
            finest[root] = finest[root].max(own);
        }
    }
    // Each joined curve's vertices numbered one after another.
    let mut offset = vec![0; n + 1];
    for i in 0..n {
        offset[i + 1] = offset[i];
        if joined[i] {
            let sub = (finest[find(&mut subs, 2 * i)], finest[find(&mut subs, 2 * i + 1)]);
            let (rows, cols) = curves[i].shape(sub);
            curves[i].normals(sub);
            offset[i + 1] += rows * cols;
            out[i] = Some(Seam { sub, normals: Vec::new() });
        }
    }
    let normal = |i: usize, v: usize| curves[i].normals.as_ref().unwrap().1[v];
    // Edge vertices joined smoothly share the normalised sum of the normals
    // of every vertex linked to them (a corner where several curves meet).
    let mut index: HashMap<usize, usize> = HashMap::new();
    let mut nodes: Vec<(usize, usize, usize)> = Vec::new(); // (number, curve, vertex)
    let mut pairs = Vec::new();
    for &(i, si, j, sj, rev) in &edges {
        let side = |i: usize, s: usize| edge_vertices(s, curves[i].shape(out[i].as_ref().unwrap().sub));
        let (a, mut b) = (side(i, si), side(j, sj));
        if rev {
            b.reverse();
        }
        if a.len() != b.len() {
            continue; // cannot happen: one control line, one subdivision
        }
        for (a, b) in a.into_iter().zip(b) {
            if dot(normal(i, a), normal(j, b)) >= SMOOTH {
                let mut node = |i: usize, v: usize| {
                    *index.entry(offset[i] + v).or_insert_with(|| {
                        nodes.push((offset[i] + v, i, v));
                        nodes.len() - 1
                    })
                };
                pairs.push((node(i, a), node(j, b)));
            }
        }
    }
    let mut parent: Vec<usize> = (0..nodes.len()).collect();
    for (a, b) in pairs {
        join(&mut parent, a, b);
    }
    // Summed and handed out in the vertices' order.
    let mut order: Vec<usize> = (0..nodes.len()).collect();
    order.sort_unstable_by_key(|&k| nodes[k].0);
    let mut sums = vec![DVec3::ZERO; nodes.len()];
    for &k in &order {
        let root = find(&mut parent, k);
        sums[root] = sums[root] + normal(nodes[k].1, nodes[k].2);
    }
    for &k in &order {
        let sum = sums[find(&mut parent, k)];
        let len = sum.length();
        if len > 1e-12 {
            let (_, i, v) = nodes[k];
            out[i].as_mut().unwrap().normals.push((v as u32, sum / len));
        }
    }
    out
}

/// `seam_meshes`: every curve's mesh with its seams (`None` for anything
/// that is not a curve). For tools and tests.
pub fn seam_meshes(brushes: &[Map]) -> Vec<Option<PatchMesh>> {
    let mut curves: Vec<Option<SeamCurve>> = brushes.iter().map(SeamCurve::new).collect();
    let mut some: Vec<&mut SeamCurve> = curves.iter_mut().flatten().collect();
    let mut seams = find_seams(&mut some).into_iter();
    curves
        .iter()
        .zip(brushes)
        .map(|(c, b)| {
            c.as_ref()?;
            let seam = seams.next().unwrap();
            tessellate(b.get(KEY)?.as_object()?, seam.as_ref())
        })
        .collect()
}
