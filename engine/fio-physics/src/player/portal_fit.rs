//! `LogicPortals._box_fits` / `_box_meets_shape` (`engine/logic_portals.py`):
//! whether a world box is clear of every wall the player collides with --
//! the same gather the player's tick makes (grid colliders, then every mover
//! and door; portal holes cut out), tested with a little skin.

use fio_math::Vec3;

use super::{Extras, Player, Scene};
use crate::grid::{Collider, Shape, SpatialGrid};
use crate::num::v3;

/// Overlap with a wall the fit test lets pass (`_SAFE_EXIT_SKIN`).
pub const SAFE_EXIT_SKIN: f64 = 0.5;

/// `_box_meets_shape(lo, hi, shape, skin)` for a convex shape.
fn box_meets_shape(lo: &[f64; 3], hi: &[f64; 3], shape: &Shape, skin: f64) -> bool {
    let xs = [lo[0] + skin, hi[0] - skin];
    let ys = [lo[1] + skin, hi[1] - skin];
    let zs = [lo[2] + skin, hi[2] - skin];
    let mut corners = [[0.0f64; 3]; 8];
    let mut k = 0;
    for x in xs {
        for y in ys {
            for z in zs {
                corners[k] = match &shape.frame {
                    Some(f) => f.to_shape(x, y, z),
                    None => [x, y, z],
                };
                k += 1;
            }
        }
    }
    if shape.planes.is_empty() {
        let Some((blo, bhi)) = &shape.bounds else {
            return false;
        };
        return bounds_meet(&corners, blo, bhi);
    }
    for p in &shape.planes {
        let mut least = f64::INFINITY;
        for c in &corners {
            let v = p[0] * c[0] + p[1] * c[1] + p[2] * c[2];
            if v < least {
                least = v;
            }
        }
        if least - p[3] >= 0.0 {
            return false;
        }
    }
    true
}

fn bounds_meet(corners: &[[f64; 3]; 8], blo: &[f64; 3], bhi: &[f64; 3]) -> bool {
    for i in 0..3 {
        let (mut mn, mut mx) = (f64::INFINITY, f64::NEG_INFINITY);
        for c in corners {
            mn = mn.min(c[i]);
            mx = mx.max(c[i]);
        }
        if mx <= blo[i] || mn >= bhi[i] {
            return false;
        }
    }
    true
}

impl Player {
    /// `LogicPortals._box_fits(lo, hi, holes)`: `true` without a grid.
    pub fn box_fits(scene: &Scene<'_>, ex: &Extras<'_>, lo: [f64; 3], hi: [f64; 3]) -> bool {
        let Some(grid) = scene.grid else { return true };
        // (The movers that meet the box are filed in its cells.)
        let moving = Self::unfiled_moving(scene, grid);
        let fits = Self::box_fits_among(scene, grid, ex, lo, hi, &moving);
        debug_assert!(
            !fits
                || fio_prof::tally::aside(|| {
                    let all = Self::all_moving(scene);
                    Self::box_fits_among(scene, grid, ex, lo, hi, &all)
                }),
            "a mover met the box that is not filed there"
        );
        fits
    }

    fn box_fits_among(
        scene: &Scene<'_>,
        grid: &SpatialGrid,
        ex: &Extras<'_>,
        lo: [f64; 3],
        hi: [f64; 3],
        moving: &[Collider],
    ) -> bool {
        let (vlo, vhi): (Vec3, Vec3) = (v3(lo[0], lo[1], lo[2]), v3(hi[0], hi[1], hi[2]));
        let colliders: Vec<Collider> = grid
            .get_potential_colliders(vlo, vhi)
            .into_iter()
            .map(|r| grid.collider(r))
            .collect();
        // World space: the portal's box is a world box.
        let world = Extras { frame: None, ..*ex };
        let g = Self::gather(&colliders, moving, scene, &world, &mut Default::default());
        let skin = SAFE_EXIT_SKIN;
        for c in &g.aabb {
            let b = &c.aabb;
            if b[3] > lo[0] + skin
                && b[0] < hi[0] - skin
                && b[4] > lo[1] + skin
                && b[1] < hi[1] - skin
                && b[5] > lo[2] + skin
                && b[2] < hi[2] - skin
            {
                return false;
            }
        }
        for c in &g.mesh {
            if c.shape
                .as_deref()
                .is_some_and(|s| box_meets_shape(&lo, &hi, s, skin))
            {
                return false;
            }
        }
        if let Some(w) = ex.meshes {
            // A mesh proxy has no planes: met by its bounds.
            let mut ids = Vec::new();
            w.potential(vlo, vhi, &mut ids);
            let xs = [lo[0] + skin, hi[0] - skin];
            let ys = [lo[1] + skin, hi[1] - skin];
            let zs = [lo[2] + skin, hi[2] - skin];
            for i in ids {
                let (blo, bhi) = &w.proxies[i as usize].bounds;
                // Corners are the box's own: min/max per axis.
                let meets = !(xs[0].max(xs[1]) <= blo[0]
                    || xs[0].min(xs[1]) >= bhi[0]
                    || ys[0].max(ys[1]) <= blo[1]
                    || ys[0].min(ys[1]) >= bhi[1]
                    || zs[0].max(zs[1]) <= blo[2]
                    || zs[0].min(zs[1]) >= bhi[2]);
                if meets {
                    return false;
                }
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_box_meets_a_convex_shape_unless_a_face_separates_them() {
        // The unit cube about the origin as six planes.
        let planes = vec![
            [1.0, 0.0, 0.0, 1.0],
            [-1.0, 0.0, 0.0, 1.0],
            [0.0, 1.0, 0.0, 1.0],
            [0.0, -1.0, 0.0, 1.0],
            [0.0, 0.0, 1.0, 1.0],
            [0.0, 0.0, -1.0, 1.0],
        ];
        let shape = Shape {
            planes,
            bounds: None,
            frame: None,
        };
        assert!(box_meets_shape(&[0.0; 3], &[3.0; 3], &shape, 0.25));
        // Resting contact within the skin passes.
        assert!(!box_meets_shape(&[0.75, 0.0, 0.0], &[3.0; 3], &shape, 0.25));
        assert!(!box_meets_shape(&[2.0; 3], &[3.0; 3], &shape, 0.0));
    }
}
