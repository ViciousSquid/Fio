//! Triangle-mesh collision proxies: what the player collides with where the
//! solid is a surface, not a box or a convex brush.
//!
//! Python reference: `engine/logic_collision.py::build_curve_collision_brushes`
//! (a solid curve's rough mesh, `patch_geometry.collision_triangles`, filed
//! in the spatial grid as a Prop's Mesh collision is) and the Mesh /
//! Simplified scenery models' proxies after them
//! (`build_model_collision_brushes`, built in `fio_sim::model_collision`),
//! `engine/brush_placement.py::triangles_near` / `_triangle_bounds`
//! (the per-pass triangle cull), `_mesh_box` / `world_bounds` (how a proxy
//! is filed) and `SpatialGrid.get_potential_colliders` (which proxies a
//! tick's gather sees: those sharing a grid cell with the padded hull).
//!
//! The proxies live beside the brush grid rather than in it: their cell
//! range is resolved once when they are built, so a tick's query is four
//! integer compares per proxy and allocates nothing. The player's passes
//! over them are in `player/mesh_passes.rs`.

use fio_geometry::patch;
use fio_json::Value;
use fio_math::Vec3;
use fio_world::fasthash::FastSet;
use fio_world::spatial::cell_range;
use fio_world::{Handle, World};
use std::sync::Arc;

use crate::num::{floor_i, rd};
use fio_world::spatial::CELL_SIZE;

/// From this many triangles `triangles_near` culls by bounds
/// (`MESH_CULL_VECTOR_FROM`); a shorter list is walked whole.
pub const MESH_CULL_VECTOR_FROM: usize = 32;

/// One triangle: its corners and its face normal (`_mesh_triangles` entry).
pub type Tri = ([[f64; 3]; 3], [f64; 3]);

/// A mesh's triangles with what is worked out from them once: the bounds
/// over every vertex and each triangle's own box. Shared (`Arc`) between
/// the proxies that file the same placed model, and kept between Play
/// sessions by the placed-mesh cache (`fio_sim::placed_cache`).
#[derive(Debug, PartialEq)]
pub struct MeshShape {
    pub triangles: Vec<Tri>,
    /// `_mesh_bounds`: `(lo, hi)` over every vertex.
    pub bounds: ([f64; 3], [f64; 3]),
    /// `_triangle_bounds`: each triangle's own box.
    tri_lo: Vec<[f64; 3]>,
    tri_hi: Vec<[f64; 3]>,
}

impl MeshShape {
    /// The shape of `triangles`; `None` for none.
    pub fn new(triangles: Vec<Tri>) -> Option<MeshShape> {
        if triangles.is_empty() {
            return None;
        }
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        let mut tri_lo = Vec::with_capacity(triangles.len());
        let mut tri_hi = Vec::with_capacity(triangles.len());
        for (v, _) in &triangles {
            let mut tl = v[0];
            let mut th = v[0];
            for p in &v[1..] {
                for k in 0..3 {
                    tl[k] = tl[k].min(p[k]);
                    th[k] = th[k].max(p[k]);
                }
            }
            for k in 0..3 {
                lo[k] = lo[k].min(tl[k]);
                hi[k] = hi[k].max(th[k]);
            }
            tri_lo.push(tl);
            tri_hi.push(th);
        }
        Some(MeshShape {
            triangles,
            bounds: (lo, hi),
            tri_lo,
            tri_hi,
        })
    }
}

/// A world-space collision mesh (`_collision_mode: 'mesh'` proxy): a
/// [`MeshShape`] (its triangles and bounds read through it, `proxy.bounds`)
/// filed for one source.
#[derive(Clone, Debug)]
pub struct MeshProxy {
    /// The brush the mesh stands in for (a curve), or the scenery proxy
    /// (`grid::scenery_handle`: a Mesh / Simplified model). The player's
    /// `ground_object` when it stands on the mesh.
    pub source: Handle,
    pub shape: Arc<MeshShape>,
    /// The grid cells it is filed under: `(cx0, cz0, cx1, cz1)`.
    cells: (i64, i64, i64, i64),
}

impl std::ops::Deref for MeshProxy {
    type Target = MeshShape;
    #[inline]
    fn deref(&self) -> &MeshShape {
        &self.shape
    }
}

impl MeshProxy {
    /// A proxy for `triangles`, filed at `cell_size`; `None` for none.
    pub fn new(source: Handle, triangles: Vec<Tri>, cell_size: f64) -> Option<MeshProxy> {
        Some(Self::of_shape(
            source,
            Arc::new(MeshShape::new(triangles)?),
            cell_size,
        ))
    }

    /// A proxy for a shape worked out before (shared, or kept from an
    /// earlier session), filed at `cell_size`.
    pub fn of_shape(source: Handle, shape: Arc<MeshShape>, cell_size: f64) -> MeshProxy {
        let (lo, hi) = shape.bounds;
        // world_bounds of a mesh proxy: _mesh_box's centre -/+ half.
        let (cx, hx) = ((lo[0] + hi[0]) * 0.5, (hi[0] - lo[0]) * 0.5);
        let (cz, hz) = ((lo[2] + hi[2]) * 0.5, (hi[2] - lo[2]) * 0.5);
        let cells = cell_range(cx - hx, cz - hz, cx + hx, cz + hz, cell_size);
        MeshProxy {
            source,
            shape,
            cells,
        }
    }

    /// `triangles_near(brush, triangles, lo, hi)`: calls `f` with each
    /// triangle whose bounds meet the box, in order; every triangle of a
    /// short mesh.
    #[inline]
    pub fn near<'a>(&'a self, lo: [f64; 3], hi: [f64; 3]) -> impl Iterator<Item = &'a Tri> + 'a {
        let all = self.triangles.len() < MESH_CULL_VECTOR_FROM;
        self.triangles.iter().enumerate().filter_map(move |(i, t)| {
            if all {
                return Some(t);
            }
            let (tl, th) = (&self.tri_lo[i], &self.tri_hi[i]);
            (tl[0] <= hi[0]
                && th[0] >= lo[0]
                && tl[1] <= hi[1]
                && th[1] >= lo[1]
                && tl[2] <= hi[2]
                && th[2] >= lo[2])
                .then_some(t)
        })
    }
}

/// Every mesh proxy of a Play session, in filing order.
#[derive(Clone, Debug)]
pub struct MeshWorld {
    pub proxies: Vec<MeshProxy>,
    pub cell_size: f64,
    /// The sources of those that are parked (`fio_sim::sections`): there for
    /// no player and no shot. One yet to be filed may be among them.
    pub away: FastSet<Handle>,
}

impl Default for MeshWorld {
    fn default() -> Self {
        MeshWorld {
            proxies: Vec::new(),
            cell_size: CELL_SIZE,
            away: FastSet::default(),
        }
    }
}

impl MeshWorld {
    /// `build_curve_collision_brushes()`: a proxy for each solid curve that
    /// is not hidden and not a subtraction, in brush order.
    pub fn from_curves(world: &World, cell_size: f64) -> MeshWorld {
        let store = &world.brushes;
        let mut proxies = Vec::new();
        for r in 0..store.len() {
            let rec = &store.records[r];
            if !patch::is_curve(rec) || !patch::collides(rec) {
                continue;
            }
            let t = |k: &str| rec.get(k).is_some_and(Value::truthy);
            if t("hidden")
                || t("authored_hidden")
                || rec.get("operation").and_then(Value::as_str) == Some("subtract")
            {
                continue;
            }
            let triangles: Vec<Tri> = patch::collision_triangles(rec)
                .into_iter()
                .map(|(v, n)| {
                    (
                        [
                            [v[0].x, v[0].y, v[0].z],
                            [v[1].x, v[1].y, v[1].z],
                            [v[2].x, v[2].y, v[2].z],
                        ],
                        [n.x, n.y, n.z],
                    )
                })
                .collect();
            if let Some(p) = MeshProxy::new(store.handle(r), triangles, cell_size) {
                proxies.push(p);
            }
        }
        MeshWorld {
            proxies,
            cell_size,
            ..MeshWorld::default()
        }
    }

    pub fn is_empty(&self) -> bool {
        self.proxies.is_empty()
    }

    /// The proxies that are there: the parked ones are not.
    pub fn there(&self) -> impl Iterator<Item = &MeshProxy> {
        self.proxies.iter().filter(|p| self.is_there(p))
    }

    #[inline]
    pub fn is_there(&self, p: &MeshProxy) -> bool {
        self.away.is_empty() || !self.away.contains(&p.source)
    }

    /// File more proxies after those there are (the scenery models' meshes
    /// after the curves, as `world_collision_brushes()` lists them).
    pub fn extend(&mut self, proxies: impl IntoIterator<Item = MeshProxy>) {
        self.proxies.extend(proxies);
    }

    /// The proxies `get_potential_colliders(lo, hi)` returns, appended to
    /// `out` in the order the grid's cells give them: cells by x then z,
    /// a cell's proxies in filing order (the curves, then the scenery in its
    /// things' order, whenever each was filed), each once.
    pub fn potential(&self, lo: Vec3, hi: Vec3, out: &mut Vec<u32>) {
        if self.proxies.is_empty() {
            return;
        }
        let cs = self.cell_size;
        let (min_x, max_x) = (floor_i(rd(lo.x) / cs), floor_i(rd(hi.x) / cs));
        let (min_z, max_z) = (floor_i(rd(lo.z) / cs), floor_i(rd(hi.z) / cs));
        let start = out.len();
        for (i, p) in self.proxies.iter().enumerate() {
            let (cx0, cz0, cx1, cz1) = p.cells;
            if cx0 <= max_x && cx1 >= min_x && cz0 <= max_z && cz1 >= min_z && self.is_there(p) {
                out.push(i as u32);
            }
        }
        if out.len() - start > 1 {
            // First cell of the walk (x major, z minor) that holds each.
            let first = |i: u32| {
                let p = &self.proxies[i as usize];
                let (cx0, cz0, _, _) = p.cells;
                let thing = crate::grid::scenery_index(p.source).map_or(0, |n| n + 1);
                (cx0.max(min_x), cz0.max(min_z), thing, i)
            };
            out[start..].sort_unstable_by_key(|&i| first(i));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tri(x: f64, z: f64) -> Tri {
        (
            [[x, 0.0, z], [x + 1.0, 0.0, z], [x, 0.0, z + 1.0]],
            [0.0, 1.0, 0.0],
        )
    }

    #[test]
    fn a_short_mesh_is_walked_whole_and_a_long_one_is_culled() {
        let h = Handle { slot: 0, gen: 0 };
        let short = MeshProxy::new(
            h,
            (0..4).map(|i| tri(i as f64 * 10.0, 0.0)).collect(),
            256.0,
        )
        .unwrap();
        assert_eq!(short.near([100.0; 3], [101.0; 3]).count(), 4);
        let long = MeshProxy::new(
            h,
            (0..40).map(|i| tri(i as f64 * 10.0, 0.0)).collect(),
            256.0,
        )
        .unwrap();
        // Touching counts as meeting.
        let got: Vec<f64> = long
            .near([11.0, -1.0, -1.0], [20.0, 1.0, 2.0])
            .map(|t| t.0[0][0])
            .collect();
        assert_eq!(got, vec![10.0, 20.0]);
        assert_eq!(long.bounds, ([0.0, 0.0, 0.0], [391.0, 0.0, 1.0]));
    }

    #[test]
    fn proxies_come_back_in_the_grids_cell_order() {
        let h = Handle { slot: 0, gen: 0 };
        let mk = |x: f64, z: f64| MeshProxy::new(h, vec![tri(x, z)], 256.0).unwrap();
        // Filed: 0 at cell (1, 0), 1 at cell (0, 1), 2 at cell (0, 0).
        let w = MeshWorld {
            proxies: vec![mk(300.0, 10.0), mk(10.0, 300.0), mk(10.0, 10.0)],
            cell_size: 256.0,
            ..MeshWorld::default()
        };
        let mut out = Vec::new();
        w.potential(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(400.0, 0.0, 400.0),
            &mut out,
        );
        assert_eq!(out, vec![2, 1, 0]);
        out.clear();
        w.potential(
            Vec3::new(600.0, 0.0, 0.0),
            Vec3::new(700.0, 0.0, 10.0),
            &mut out,
        );
        assert!(out.is_empty());
    }
}
