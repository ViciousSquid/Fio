//! The solid column of a triangle mesh over a point: how physics reads a
//! model's actual shape.
//!
//! Python reference: `engine/mesh_columns.py` (`prepare`, `column`).
//!
//! Physics meets most things as boxes. What is not its box -- an angled
//! brush baked to Mesh collision at Play start
//! (`LogicCollision.prepare_angled_brush_collision`), a Prop whose
//! Collision Shape is Mesh -- it asks one question of: over this point,
//! between what heights is it solid? The vertical line through the point
//! enters and leaves the model at the triangles it passes through; the
//! column runs from the lowest to the highest of them.
//!
//! The arithmetic is NumPy's elementwise `float64` (no fused operations),
//! per triangle in Python's order; the lowest and highest are order-free
//! (and a `-0.0` is made `+0.0` by the `+ shift[1]` Python always adds).
//! [`MeshColumns`] holds the prepared arrays as columns, built once.

/// Triangles whose projection onto the ground is thinner than this (world
/// units squared) are walls seen edge on (`_FLAT`).
pub const FLAT: f64 = 1e-9;
/// How far outside a triangle's edge a point still counts as on it
/// (`_EDGE`).
pub const EDGE: f64 = 1e-6;

/// `prepare(triangles)`'s arrays: per kept triangle its first corner
/// (`x0`, `z0`, `y0`), its two edges across the ground and up
/// (`e1x`, `e1z`, `dy1`, `e2x`, `e2z`, `dy2`) and `1 / det`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MeshColumns {
    x0: Vec<f64>,
    z0: Vec<f64>,
    y0: Vec<f64>,
    e1x: Vec<f64>,
    e1z: Vec<f64>,
    dy1: Vec<f64>,
    e2x: Vec<f64>,
    e2z: Vec<f64>,
    dy2: Vec<f64>,
    inv: Vec<f64>,
    /// A big mesh's triangles by the square of ground they lie over.
    squares: Option<Squares>,
}

/// From this many triangles a mesh's are filed by where they lie, so a
/// column reads those over its point and not the whole model.
const SQUARES_FROM: usize = 64;

/// A mesh's triangles by square of the ground under it. A column's lowest
/// and highest are order-free, so it answers as a walk of all of them.
#[derive(Clone, Debug, Default, PartialEq)]
struct Squares {
    x0: f64,
    z0: f64,
    /// Squares a unit.
    per: f64,
    nx: usize,
    nz: usize,
    /// Where each square's triangles start in `tris` (and the end).
    start: Vec<u32>,
    tris: Vec<u32>,
}

impl Squares {
    fn new(m: &MeshColumns) -> Option<Squares> {
        let n = m.len();
        if n < SQUARES_FROM {
            return None;
        }
        // Each triangle's box on the ground, with room for the slack at its
        // edges and rounding.
        let spans: Vec<[f64; 4]> = (0..n)
            .map(|t| {
                let (x, z) = (m.x0[t], m.z0[t]);
                let (ax, az) = (x + m.e1x[t], z + m.e1z[t]);
                let (bx, bz) = (x + m.e2x[t], z + m.e2z[t]);
                let size = m.e1x[t].abs() + m.e1z[t].abs() + m.e2x[t].abs() + m.e2z[t].abs();
                let pad = 8.0 * EDGE * size + 1e-9 * (1.0 + x.abs() + z.abs());
                [
                    x.min(ax).min(bx) - pad,
                    z.min(az).min(bz) - pad,
                    x.max(ax).max(bx) + pad,
                    z.max(az).max(bz) + pad,
                ]
            })
            .collect();
        let mut b = spans[0];
        for s in &spans {
            b = [b[0].min(s[0]), b[1].min(s[1]), b[2].max(s[2]), b[3].max(s[3])];
        }
        let (w, d) = (b[2] - b[0], b[3] - b[1]);
        // About a triangle a square, the squares square.
        let side = (w * d / n as f64).sqrt().max(w.max(d) / 256.0);
        if !(side > 0.0 && side.is_finite()) {
            return None;
        }
        let per = 1.0 / side;
        let count = |v: f64| ((v * per).floor() as usize + 1).min(257);
        let mut sq = Squares {
            x0: b[0],
            z0: b[1],
            per,
            nx: count(w),
            nz: count(d),
            ..Squares::default()
        };
        let cells = |s: &[f64; 4]| {
            let (i0, j0) = sq.at(s[0], s[1]);
            let (i1, j1) = sq.at(s[2], s[3]);
            (i0, j0, i1, j1)
        };
        let ranges: Vec<_> = spans.iter().map(cells).collect();
        // Triangles lying over most of the model gain nothing by it.
        let filed: usize = ranges
            .iter()
            .map(|&(i0, j0, i1, j1)| (i1 - i0 + 1) * (j1 - j0 + 1))
            .sum();
        if filed > 64 * n {
            return None;
        }
        let mut start = vec![0u32; sq.nx * sq.nz + 1];
        for &(i0, j0, i1, j1) in &ranges {
            for j in j0..=j1 {
                for i in i0..=i1 {
                    start[j * sq.nx + i + 1] += 1;
                }
            }
        }
        for k in 1..start.len() {
            start[k] += start[k - 1];
        }
        let mut next = start.clone();
        let mut tris = vec![0u32; *start.last().unwrap() as usize];
        for (t, &(i0, j0, i1, j1)) in ranges.iter().enumerate() {
            for j in j0..=j1 {
                for i in i0..=i1 {
                    let k = &mut next[j * sq.nx + i];
                    tris[*k as usize] = t as u32;
                    *k += 1;
                }
            }
        }
        (sq.start, sq.tris) = (start, tris);
        Some(sq)
    }

    /// The square over `(x, z)`, the nearest for one outside.
    fn at(&self, x: f64, z: f64) -> (usize, usize) {
        let i = |v: f64, n: usize| (v.max(0.0) as usize).min(n - 1);
        (
            i((x - self.x0) * self.per, self.nx),
            i((z - self.z0) * self.per, self.nz),
        )
    }

    fn over(&self, x: f64, z: f64) -> &[u32] {
        let (i, j) = self.at(x, z);
        let k = j * self.nx + i;
        &self.tris[self.start[k] as usize..self.start[k + 1] as usize]
    }
}

impl MeshColumns {
    /// `prepare(triangles)`: `None` for no usable triangle (none, a
    /// non-finite corner anywhere, or every one edge on).
    pub fn prepare<'a>(triangles: impl IntoIterator<Item = &'a [[f64; 3]; 3]>) -> Option<MeshColumns> {
        let tris: Vec<&[[f64; 3]; 3]> = triangles.into_iter().collect();
        if tris.is_empty() || !tris.iter().all(|t| t.iter().flatten().all(|v| v.is_finite())) {
            return None;
        }
        let mut m = MeshColumns::default();
        for [v0, v1, v2] in tris.into_iter().copied() {
            let (e1x, e1z) = (v1[0] - v0[0], v1[2] - v0[2]);
            let (e2x, e2z) = (v2[0] - v0[0], v2[2] - v0[2]);
            let det = e1x * e2z - e1z * e2x;
            if !(det.abs() > FLAT) {
                continue;
            }
            m.x0.push(v0[0]);
            m.z0.push(v0[2]);
            m.y0.push(v0[1]);
            m.e1x.push(e1x);
            m.e1z.push(e1z);
            m.dy1.push(v1[1] - v0[1]);
            m.e2x.push(e2x);
            m.e2z.push(e2z);
            m.dy2.push(v2[1] - v0[1]);
            m.inv.push(1.0 / det);
        }
        m.squares = Squares::new(&m);
        (!m.inv.is_empty()).then_some(m)
    }

    /// How many triangles a vertical line can pass through.
    pub fn len(&self) -> usize {
        self.inv.len()
    }

    pub fn is_empty(&self) -> bool {
        self.inv.is_empty()
    }

    /// `column(prepared, x, z, shift)` for one point: `(bottom, top)` of
    /// the mesh over `(x, z)`, NaN where the vertical line misses it.
    /// `shift` is how far the mesh has moved since it was prepared.
    pub fn column(&self, x: f64, z: f64, shift: [f64; 3]) -> (f64, f64) {
        let (px, pz) = (x - shift[0], z - shift[2]);
        let mut low = f64::INFINITY;
        let mut high = f64::NEG_INFINITY;
        let mut meet = |t: usize| {
            let dx = px - self.x0[t];
            let dz = pz - self.z0[t];
            let u = (dx * self.e2z[t] - dz * self.e2x[t]) * self.inv[t];
            let v = (self.e1x[t] * dz - self.e1z[t] * dx) * self.inv[t];
            if !(u >= -EDGE && v >= -EDGE && u + v <= 1.0 + EDGE) {
                return;
            }
            let height = self.y0[t] + u * self.dy1[t] + v * self.dy2[t];
            // np.minimum / np.maximum: a NaN wins.
            low = if low < height || low.is_nan() { low } else { height };
            high = if high > height || high.is_nan() { high } else { height };
        };
        match &self.squares {
            Some(s) if px.is_finite() && pz.is_finite() => {
                s.over(px, pz).iter().for_each(|&t| meet(t as usize))
            }
            _ => (0..self.inv.len()).for_each(meet),
        }
        if !high.is_finite() {
            return (f64::NAN, f64::NAN);
        }
        (low + shift[1], high + shift[1])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A unit square at height 2 (two triangles) and a wall edge on: the
    /// wall is dropped, the square answers over itself and on its edges,
    /// nothing beside it.
    #[test]
    fn a_flat_square_and_a_wall() {
        let tris = [
            [[0.0, 2.0, 0.0], [1.0, 2.0, 0.0], [1.0, 2.0, 1.0]],
            [[0.0, 2.0, 0.0], [1.0, 2.0, 1.0], [0.0, 2.0, 1.0]],
            [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 5.0, 0.0]],
        ];
        let m = MeshColumns::prepare(tris.iter()).unwrap();
        assert_eq!(m.len(), 2);
        assert_eq!(m.column(0.5, 0.5, [0.0; 3]), (2.0, 2.0));
        assert_eq!(m.column(1.0, 1.0, [0.0; 3]), (2.0, 2.0));
        let (b, t) = m.column(1.5, 0.5, [0.0; 3]);
        assert!(b.is_nan() && t.is_nan());
        // Moved by a shift: asked where it went.
        assert_eq!(m.column(10.5, 0.5, [10.0, 3.0, 0.0]), (5.0, 5.0));
        assert!(MeshColumns::prepare(tris[2..].iter()).is_none());
        assert!(MeshColumns::prepare([[[f64::NAN; 3]; 3]].iter()).is_none());
    }

    /// A big mesh read by squares answers as a walk of every triangle.
    #[test]
    fn a_big_mesh_answers_as_its_whole_list() {
        let mut seed = 7u64;
        let mut r = |k: f64| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as f64 / (1u64 << 31) as f64 * k
        };
        let tris: Vec<[[f64; 3]; 3]> = (0..900)
            .map(|i| {
                let size = if i % 50 == 0 { 300.0 } else { 20.0 };
                let c = [r(400.0) - 100.0, r(80.0), r(150.0)];
                std::array::from_fn(|_| std::array::from_fn(|k| c[k] + r(size)))
            })
            .collect();
        let m = MeshColumns::prepare(tris.iter()).unwrap();
        assert!(m.squares.is_some());
        let whole = MeshColumns { squares: None, ..m.clone() };
        let bits = |c: (f64, f64)| (c.0.to_bits(), c.1.to_bits());
        for k in 0..6000 {
            // Points anywhere, and exactly on corners.
            let (x, z) = match k % 3 {
                0 => (tris[k % 900][k % 3][0], tris[k % 900][k % 3][2]),
                _ => (r(800.0) - 250.0, r(600.0) - 150.0),
            };
            assert_eq!(bits(m.column(x, z, [0.0; 3])), bits(whole.column(x, z, [0.0; 3])), "{x} {z}");
        }
    }

    /// A tetrahedron's column runs from its lowest face to its highest.
    #[test]
    fn a_solid_spans_its_faces() {
        let (a, b, c, d) = ([0.0, 0.0, 0.0], [4.0, 0.0, 0.0], [0.0, 0.0, 4.0], [0.0, 4.0, 0.0]);
        let tris = [[a, b, c], [a, b, d], [a, c, d], [b, c, d]];
        let m = MeshColumns::prepare(tris.iter()).unwrap();
        let (bottom, top) = m.column(1.0, 1.0, [0.0; 3]);
        assert_eq!(bottom, 0.0);
        assert_eq!(top, 2.0);
    }
}
