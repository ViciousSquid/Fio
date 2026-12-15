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
        for t in 0..self.inv.len() {
            let dx = px - self.x0[t];
            let dz = pz - self.z0[t];
            let u = (dx * self.e2z[t] - dz * self.e2x[t]) * self.inv[t];
            let v = (self.e1x[t] * dz - self.e1z[t] * dx) * self.inv[t];
            if !(u >= -EDGE && v >= -EDGE && u + v <= 1.0 + EDGE) {
                continue;
            }
            let height = self.y0[t] + u * self.dy1[t] + v * self.dy2[t];
            // np.minimum / np.maximum: a NaN wins.
            low = if low < height || low.is_nan() { low } else { height };
            high = if high > height || high.is_nan() { high } else { height };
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
