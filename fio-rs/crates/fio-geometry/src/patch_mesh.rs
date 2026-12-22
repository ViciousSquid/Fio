//! A curve's drawn surface (`engine/patch_geometry.py`): positions, normals
//! and texture coordinates of its tessellation, the wire and the control
//! cage the editor draws, and the ray test that picks it where it is drawn.
//!
//! The surface is a regular grid of vertices, so a [`PatchMesh`] keeps the
//! texture coordinates per column and per row and derives its triangles
//! instead of storing an index list.

use fio_json::{Map, Value};
use fio_math::DVec3;

use crate::kernel::{cross, dot};
use crate::patch::{self, Grid, KEY, WIRE_SUBDIVISIONS};

/// Where a curve touches others (`engine.patch_seams`): the subdivisions
/// its neighbours share with it, and the normals both sides agree on at
/// its edge vertices (row-major indices, the visible side's).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Seam {
    pub sub: (usize, usize),
    pub normals: Vec<(u32, DVec3)>,
}

/// One curve's tessellation in the patch's own frame (`PatchMesh`).
#[derive(Clone, Debug, PartialEq)]
pub struct PatchMesh {
    pub rows: usize,
    pub cols: usize,
    pub positions: Vec<DVec3>,
    /// The visible side's normals.
    pub normals: Vec<DVec3>,
    /// 0..1 over the whole surface.
    pub uvs: Vec<[f64; 2]>,
    /// What a texture coordinate runs 0..1 over, in world units.
    pub extent: (f64, f64),
    pub inverted: bool,
    /// A cap's flat projection: the world axes its u and v run along.
    pub flat: Option<(usize, usize)>,
}

impl PatchMesh {
    /// The triangles, counter-clockwise about the visible side, in Python's
    /// order (`_grid_triangles`).
    pub fn triangles(&self) -> impl Iterator<Item = [u32; 3]> + '_ {
        let cols = self.cols as u32;
        let quads = move || {
            (0..self.rows as u32 - 1).flat_map(move |r| (0..cols - 1).map(move |c| r * cols + c))
        };
        let inv = self.inverted;
        let turn = move |t: [u32; 3]| if inv { [t[2], t[1], t[0]] } else { t };
        quads()
            .map(move |a| turn([a, a + 1, a + cols]))
            .chain(quads().map(move |a| turn([a + 1, a + cols + 1, a + cols])))
    }

    pub fn triangle_count(&self) -> usize {
        2 * (self.rows - 1) * (self.cols - 1)
    }

    /// How the surface moves per unit of the 0..1 texture coordinates at a
    /// vertex: `(dP/du, dP/dv)`, by differences between its neighbours (so
    /// a normal map turns smoothly across the surface). `None` where the
    /// surface is drawn to a point.
    pub fn axes(&self, i: usize) -> Option<(DVec3, DVec3)> {
        if let Some((a, b)) = self.flat {
            let mut u = DVec3::ZERO;
            let mut v = DVec3::ZERO;
            u[a] = self.extent.0;
            v[b] = self.extent.1;
            return Some((u, v));
        }
        let (r, c) = (i / self.cols, i % self.cols);
        let at = |r: usize, c: usize| r * self.cols + c;
        let (c0, c1) = (at(r, c.saturating_sub(1)), at(r, (c + 1).min(self.cols - 1)));
        let (r0, r1) = (at(r.saturating_sub(1), c), at((r + 1).min(self.rows - 1), c));
        let du = self.uvs[c1][0] - self.uvs[c0][0];
        let dv = self.uvs[r1][1] - self.uvs[r0][1];
        if !(du > 1e-12 && dv > 1e-12) {
            return None;
        }
        // A one-sided difference at an edge leans off the surface.
        let n = self.normals[i];
        let on = |d: DVec3| d - n * dot(d, n);
        let u = on((self.positions[c1] - self.positions[c0]) / du);
        let v = on((self.positions[r1] - self.positions[r0]) / dv);
        (u.length_squared() > 1e-12 && v.length_squared() > 1e-12).then_some((u, v))
    }

    /// `ray_hit`: the distance along a ray (in the curve's own frame) to
    /// where it meets the surface, from either side.
    pub fn ray_hit(&self, o: DVec3, d: DVec3) -> Option<f64> {
        self.hit(o, d, false).map(|h| h.0)
    }

    /// [`Self::ray_hit`] with the visible side's normal of the triangle
    /// met (not of unit length); with `drawn`, only where the surface shows
    /// its visible side to the ray.
    pub fn hit(&self, o: DVec3, d: DVec3, drawn: bool) -> Option<(f64, DVec3)> {
        const EPS: f64 = 1e-9;
        let mut best: Option<(f64, DVec3)> = None;
        for [a, b, c] in self.triangles() {
            let (a, b, c) = (
                self.positions[a as usize],
                self.positions[b as usize],
                self.positions[c as usize],
            );
            let (e1, e2) = (b - a, c - a);
            let p = cross(d, e2);
            let det = dot(e1, p);
            if !(det.abs() > EPS) || (drawn && det < 0.0) {
                continue;
            }
            let inv = 1.0 / det;
            let s = o - a;
            let u = dot(s, p) * inv;
            if !(u >= 0.0) {
                continue;
            }
            let q = cross(s, e1);
            let v = dot(q, d) * inv;
            if !(v >= 0.0 && u + v <= 1.0) {
                continue;
            }
            let t = dot(e2, q) * inv;
            if t >= 0.0 && best.is_none_or(|b| t < b.0) {
                best = Some((t, cross(e1, e2)));
            }
        }
        best
    }
}

fn basis(t: f64) -> ([f64; 3], [f64; 3]) {
    let s = 1.0 - t;
    (
        [s * s, 2.0 * s * t, t * t],
        [-2.0 * s, 2.0 * (s - t), 2.0 * t],
    )
}

fn section_params(sections: usize, sub: usize) -> Vec<(usize, f64)> {
    let mut out = Vec::with_capacity(sections * sub + 1);
    for s in 0..sections {
        for k in 0..sub {
            out.push((s, k as f64 / sub as f64));
        }
    }
    out.push((sections - 1, 1.0));
    out
}

/// Positions, `dP/du` and `dP/dv` at the parameters `(section, t)` given per
/// column and per row, row-major (`surface_at`; separable: along u, then v).
pub fn surface_at(
    g: &Grid,
    cu: &[(usize, f64)],
    cv: &[(usize, f64)],
) -> (Vec<DVec3>, Vec<DVec3>, Vec<DVec3>) {
    let cols = cu.len();
    let bu: Vec<_> = cu.iter().map(|&(s, t)| (2 * s, basis(t))).collect();
    let mut along = Vec::with_capacity(g.height * cols);
    let mut d_along = Vec::with_capacity(g.height * cols);
    let mix = |p: [DVec3; 3], b: &[f64; 3]| p[0] * b[0] + p[1] * b[1] + p[2] * b[2];
    for r in 0..g.height {
        for (base, (b, db)) in &bu {
            let p = [g.at(r, *base), g.at(r, base + 1), g.at(r, base + 2)];
            along.push(mix(p, b));
            d_along.push(mix(p, db));
        }
    }
    let n = cv.len() * cols;
    let (mut pos, mut du, mut dv) = (
        Vec::with_capacity(n),
        Vec::with_capacity(n),
        Vec::with_capacity(n),
    );
    for &(s, t) in cv {
        let (b, db) = basis(t);
        for c in 0..cols {
            let i = |k: usize| (2 * s + k) * cols + c;
            let a = [along[i(0)], along[i(1)], along[i(2)]];
            pos.push(mix(a, &b));
            dv.push(mix(a, &db));
            du.push(mix([d_along[i(0)], d_along[i(1)], d_along[i(2)]], &b));
        }
    }
    (pos, du, dv)
}

/// The largest side of the control points' box, or 1 (`scale`).
pub(crate) fn scale_of(g: &Grid) -> f64 {
    let (lo, hi) = g.bounds();
    let m = (hi - lo).max_element();
    if m == 0.0 {
        1.0
    } else {
        m
    }
}

/// `du x dv` normalised at each parameter; where a derivative vanishes (a
/// dome's pole, a cone's tip) the normal is taken a hair inside the section.
pub(crate) fn normals_at(
    g: &Grid,
    cu: &[(usize, f64)],
    cv: &[(usize, f64)],
    du: &[DVec3],
    dv: &[DVec3],
) -> Vec<DVec3> {
    let scale = scale_of(g);
    let least = 1e-9 * scale * scale;
    let cols = cu.len();
    let inside = |(s, t): (usize, f64)| (s, t.clamp(1e-3, 1.0 - 1e-3));
    du.iter()
        .zip(dv)
        .enumerate()
        .map(|(i, (a, b))| {
            let mut n = cross(*a, *b);
            let mut len = n.length();
            if len < least {
                let (_, a, b) = surface_at(g, &[inside(cu[i % cols])], &[inside(cv[i / cols])]);
                n = cross(a[0], b[0]);
                len = n.length();
            }
            n / if len < 1e-12 { 1.0 } else { len }
        })
        .collect()
}

/// The visible side's normals of a curve's tessellation at `sub`.
pub fn visible_normals(g: &Grid, sub: (usize, usize), inverted: bool) -> Vec<DVec3> {
    let cu = section_params((g.width - 1) / 2, sub.0.max(1));
    let cv = section_params((g.height - 1) / 2, sub.1.max(1));
    let (_, du, dv) = surface_at(g, &cu, &cv);
    let mut n = normals_at(g, &cu, &cv, &du, &dv);
    if inverted {
        n.iter_mut().for_each(|n| *n = -*n);
    }
    n
}

/// Is the patch block drawn inside out?
pub fn is_inverted(p: &Map) -> bool {
    p.get("inverted").is_some_and(Value::truthy)
}

/// `tessellate(patch)`: at the block's own subdivisions, or as `seam` has
/// it. `None` for a malformed block.
pub fn tessellate(p: &Map, seam: Option<&Seam>) -> Option<PatchMesh> {
    let g = patch::grid(p).filter(Grid::is_patch)?;
    let (su, sv) = seam.map_or_else(|| patch::subdivisions(p), |s| s.sub);
    let cu = section_params((g.width - 1) / 2, su.max(1));
    let cv = section_params((g.height - 1) / 2, sv.max(1));
    let (rows, cols) = (cv.len(), cu.len());
    let (pos, du, dv) = surface_at(&g, &cu, &cv);
    let mut normals = normals_at(&g, &cu, &cv, &du, &dv);

    let mut flat = None;
    let extent;
    let mut uvs = Vec::with_capacity(pos.len());
    if p.get("cap_texture").is_some_and(Value::truthy) {
        // Projected flat along the surface's main axis: a cap's texture
        // lies as on a brush face.
        let sum = normals.iter().fold(DVec3::ZERO, |a, n| a + *n);
        let axis = (0..3).fold(0, |b, k| if sum[k].abs() > sum[b].abs() { k } else { b });
        let (a, b) = [(1, 2), (0, 2), (0, 1)][axis];
        let (mut lo, mut hi) = (pos[0], pos[0]);
        for p in &pos {
            lo = lo.min(*p);
            hi = hi.max(*p);
        }
        extent = ((hi[a] - lo[a]).max(1e-6), (hi[b] - lo[b]).max(1e-6));
        uvs.extend(
            pos.iter()
                .map(|p| [(p[a] - lo[a]) / extent.0, (p[b] - lo[b]) / extent.1]),
        );
        flat = Some((a, b));
    } else {
        // By distance along the surface, averaged over the other direction:
        // continuous across sections, no shear, one texel per world unit at
        // Natural scale.
        let mut u = vec![0.0; cols];
        for c in 1..cols {
            let sum: f64 = (0..rows)
                .map(|r| (pos[r * cols + c] - pos[r * cols + c - 1]).length())
                .sum();
            u[c] = u[c - 1] + sum / rows as f64;
        }
        let mut v = vec![0.0; rows];
        for r in 1..rows {
            let sum: f64 = (0..cols)
                .map(|c| (pos[r * cols + c] - pos[(r - 1) * cols + c]).length())
                .sum();
            v[r] = v[r - 1] + sum / cols as f64;
        }
        extent = (u[cols - 1].max(1e-6), v[rows - 1].max(1e-6));
        for v in &v {
            uvs.extend(u.iter().map(|u| [u / extent.0, v / extent.1]));
        }
    }

    let inverted = is_inverted(p);
    if inverted {
        normals.iter_mut().for_each(|n| *n = -*n);
    }
    if let Some(s) = seam {
        for &(i, n) in &s.normals {
            if let Some(slot) = normals.get_mut(i as usize) {
                *slot = n;
            }
        }
    }
    Some(PatchMesh {
        rows,
        cols,
        positions: pos,
        normals,
        uvs,
        extent,
        inverted,
        flat,
    })
}

/// A curve brush's mesh, as it is alone (`cached_mesh`, without the cache).
pub fn mesh_of(brush: &Map) -> Option<PatchMesh> {
    tessellate(brush.get(KEY)?.as_object()?, None)
}

/// Where a world ray meets a curve brush's surface, as [`PatchMesh::hit`]
/// (the normal of unit length). One the ray's box test misses is not
/// tessellated.
pub fn world_hit(brush: &Map, o: DVec3, d: DVec3, drawn: bool) -> Option<(f64, DVec3)> {
    let p = brush.get(KEY)?.as_object()?;
    let at = crate::py::pos_of(brush);
    let (lo, hi) = patch::grid(p)?.bounds();
    let o = o - at;
    // The control points' box holds the surface: slabs, a little grown.
    let (mut t0, mut t1) = (0.0f64, f64::INFINITY);
    for k in 0..3 {
        let (a, b) = (lo[k] - 1e-6 - o[k], hi[k] + 1e-6 - o[k]);
        if d[k] == 0.0 {
            if a > 0.0 || b < 0.0 {
                return None;
            }
            continue;
        }
        let (a, b) = (a / d[k], b / d[k]);
        t0 = t0.max(a.min(b));
        t1 = t1.min(a.max(b));
    }
    if t0 > t1 {
        return None;
    }
    let (t, n) = tessellate(p, None)?.hit(o, d, drawn)?;
    Some((t, n / n.length()))
}

/// `wire_grid(brush)`: the world points a 2D view draws a curve's wire
/// through, `(rows, cols, points)`: every row and column is a line of it.
pub fn wire_grid(brush: &Map) -> Option<(usize, usize, Vec<DVec3>)> {
    let p = brush.get(KEY)?.as_object()?;
    let g = patch::grid(p).filter(Grid::is_patch)?;
    let (su, sv) = patch::subdivisions(p);
    let (rows, cols, mut pos) =
        patch::surface(&g, su.min(WIRE_SUBDIVISIONS), sv.min(WIRE_SUBDIVISIONS));
    let at = crate::py::pos_of(brush);
    pos.iter_mut().for_each(|p| *p = *p + at);
    Some((rows, cols, pos))
}

/// `cage_lines`: the control cage's segments as pairs of point indices,
/// every row's, then every column's.
pub fn cage_lines(width: usize, height: usize) -> impl Iterator<Item = (usize, usize)> {
    (0..height)
        .flat_map(move |r| (1..width).map(move |c| (r * width + c - 1, r * width + c)))
        .chain((1..height).flat_map(move |r| (0..width).map(move |c| ((r - 1) * width + c, r * width + c))))
}
