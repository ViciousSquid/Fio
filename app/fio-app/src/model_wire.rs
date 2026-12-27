//! A model's edges, for the 2D views' projected wireframes
//! (`editor/model_wireframe.py`): made once, on the loader's thread, when
//! the model is read; the views draw every instance of it from them.

use crate::model_obj::Mesh;
use std::collections::{HashMap, HashSet};

/// More edges than this and the views draw a small box instead
/// (`MODEL_WIREFRAME_MAX_EDGES`).
pub const MAX_EDGES: usize = 200_000;

/// One model's distinct edges, the longest first, and its box.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Wire {
    /// Both ends of each edge, in the model's own space.
    pub ends: Vec<[f32; 3]>,
    /// Each edge's length, falling.
    pub lengths: Vec<f32>,
    pub lo: [f32; 3],
    pub hi: [f32; 3],
    /// Where it holds a picture ([`crate::model_obj::PICTURE`]): the middle
    /// and the half extents.
    pub picture: Option<[[f32; 3]; 2]>,
    /// Its corners, for the editor's hit tests.
    pub shape: std::sync::Arc<fio_editor::marks::ModelShape>,
}

impl Wire {
    /// The edges of `mesh`; None when it has none, too many, or a corner
    /// that is no number.
    pub fn of(mesh: &Mesh) -> Option<Wire> {
        let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
        // Corners at the same place are one (the vertices are split by
        // material and normal).
        let mut at: HashMap<[u32; 3], u32> = HashMap::new();
        let mut points: Vec<[f32; 3]> = Vec::new();
        let mut edges: HashSet<(u32, u32)> = HashSet::new();
        for t in mesh.vertices.chunks_exact(3) {
            let mut c = [0u32; 3];
            for (i, v) in c.iter_mut().zip(t) {
                if !v.pos.iter().all(|x| x.is_finite()) {
                    return None;
                }
                for a in 0..3 {
                    lo[a] = lo[a].min(v.pos[a]);
                    hi[a] = hi[a].max(v.pos[a]);
                }
                *i = *at.entry(v.pos.map(|x| (x + 0.0).to_bits())).or_insert_with(|| {
                    points.push(v.pos);
                    points.len() as u32 - 1
                });
            }
            for (a, b) in [(c[0], c[1]), (c[1], c[2]), (c[2], c[0])] {
                if a != b {
                    edges.insert((a.min(b), a.max(b)));
                }
            }
            if edges.len() > MAX_EDGES {
                return None;
            }
        }
        let length = |&(a, b): &(u32, u32)| {
            let (p, q) = (points[a as usize], points[b as usize]);
            (0..3).map(|i| (p[i] - q[i]).powi(2)).sum::<f32>().sqrt()
        };
        let mut edges: Vec<(f32, (u32, u32))> = edges.iter().map(|e| (length(e), *e)).collect();
        if edges.is_empty() {
            return None;
        }
        edges.sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        let framed = |v: &&crate::model_obj::ModelVertex| {
            mesh.groups.get(v.group as usize).is_some_and(|g| g.picture)
        };
        let picture = mesh.vertices.iter().filter(framed).fold(None, |b: Option<[[f32; 3]; 2]>, v| {
            let [lo, hi] = b.unwrap_or([v.pos; 2]);
            Some([std::array::from_fn(|i| lo[i].min(v.pos[i])), std::array::from_fn(|i| hi[i].max(v.pos[i]))])
        });
        let picture = picture.map(|[lo, hi]| {
            [std::array::from_fn(|i| (lo[i] + hi[i]) * 0.5), std::array::from_fn(|i| (hi[i] - lo[i]) * 0.5)]
        });
        Some(Wire {
            picture,
            ends: edges.iter().flat_map(|(_, (a, b))| [points[*a as usize], points[*b as usize]]).collect(),
            lengths: edges.iter().map(|e| e.0).collect(),
            lo,
            hi,
            shape: std::sync::Arc::new(fio_editor::marks::ModelShape { points }),
        })
    }

    pub fn edges(&self) -> usize {
        self.lengths.len()
    }

    /// How many edges to draw at `scale` pixels a model unit, the model
    /// `across` pixels over: those at least a pixel long, and enough of a
    /// finely cut one to show its shape.
    pub fn shown(&self, scale: f32, across: f32) -> usize {
        let long = self.lengths.partition_point(|l| l * scale >= 1.0);
        let least = (across.max(0.0) * 8.0) as usize;
        long.max(least.clamp(4, 512)).min(self.edges())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model_obj::ModelVertex;

    fn mesh(points: &[[f32; 3]]) -> Mesh {
        Mesh { vertices: points.iter().map(|p| ModelVertex { pos: *p, ..Default::default() }).collect(), ..Default::default() }
    }

    #[test]
    fn a_square_has_five_edges_the_diagonal_first() {
        let (a, b, c, d) = ([0.0; 3], [4.0, 0.0, 0.0], [4.0, 0.0, 4.0], [0.0, 0.0, 4.0]);
        let w = Wire::of(&mesh(&[a, b, c, a, c, d])).unwrap();
        assert_eq!(w.edges(), 5);
        assert_eq!((w.lo, w.hi), ([0.0; 3], [4.0, 0.0, 4.0]));
        assert!((w.lengths[0] - 32f32.sqrt()).abs() < 1e-6);
        assert!(w.lengths.windows(2).all(|p| p[0] >= p[1]));
        assert_eq!(w.shown(0.001, 1.0), 5);
    }

    #[test]
    fn no_wire_of_nothing_or_of_what_is_no_number() {
        assert!(Wire::of(&mesh(&[])).is_none());
        assert!(Wire::of(&mesh(&[[f32::NAN; 3], [0.0; 3], [1.0; 3]])).is_none());
    }
}
