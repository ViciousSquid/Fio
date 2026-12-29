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
///
/// `round`: what stands there is a player, who is round to what is turned
/// (`Player::convex_relax`'s spheres), as wide as the box. The box's own
/// corners would reach 1.4 times as far across a wall at an angle: a player
/// that brushed the frame of a turned doorway did not "fit" where they
/// stood, and came out of its portal a step away.
fn box_meets_shape(lo: &[f64; 3], hi: &[f64; 3], shape: &Shape, skin: f64, round: bool) -> bool {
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
    let (wide, deep) = (hi[0] - lo[0], hi[2] - lo[2]);
    let round = round && (wide - deep).abs() < 1e-6;
    for p in &shape.planes {
        if round && round_clears(p, lo, hi, shape, skin) {
            return false;
        }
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

/// Whether the upright round body that stands in the box is all in front of
/// the face `p`: its reach across the face is its radius however the face is
/// turned. (Equal to the box's across a face along the world's axes.)
fn round_clears(p: &[f64; 4], lo: &[f64; 3], hi: &[f64; 3], shape: &Shape, skin: f64) -> bool {
    let at = |x: f64, y: f64, z: f64| {
        let v = match &shape.frame {
            Some(f) => f.to_shape(x, y, z),
            None => [x, y, z],
        };
        p[0] * v[0] + p[1] * v[1] + p[2] * v[2]
    };
    let mid: [f64; 3] = std::array::from_fn(|k| (lo[k] + hi[k]) * 0.5);
    let centre = at(mid[0], mid[1], mid[2]);
    let nx = at(mid[0] + 1.0, mid[1], mid[2]) - centre;
    let ny = at(mid[0], mid[1] + 1.0, mid[2]) - centre;
    let nz = at(mid[0], mid[1], mid[2] + 1.0) - centre;
    let radius = (hi[0] - lo[0]) * 0.5 - skin;
    let tall = (hi[1] - lo[1]) * 0.5 - skin;
    centre - radius * (nx * nx + nz * nz).sqrt() - tall * ny.abs() - p[3] >= 0.0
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
        Self::fits(scene, ex, lo, hi, false)
    }

    /// [`Self::box_fits`] for the hull of a player, who is round to turned
    /// walls: clear wherever walking could have put them.
    pub fn hull_fits(scene: &Scene<'_>, ex: &Extras<'_>, lo: [f64; 3], hi: [f64; 3]) -> bool {
        Self::fits(scene, ex, lo, hi, true)
    }

    fn fits(scene: &Scene<'_>, ex: &Extras<'_>, lo: [f64; 3], hi: [f64; 3], round: bool) -> bool {
        let Some(grid) = scene.grid else { return true };
        // (The movers that meet the box are filed in its cells.)
        let moving = Self::unfiled_moving(scene, grid);
        let fits = Self::box_fits_among(scene, grid, ex, lo, hi, &moving, round);
        debug_assert!(
            !fits
                || fio_prof::tally::aside(|| {
                    let all = Self::all_moving(scene);
                    Self::box_fits_among(scene, grid, ex, lo, hi, &all, round)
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
        round: bool,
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
                .is_some_and(|s| box_meets_shape(&lo, &hi, s, skin, round))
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
            world: Default::default(),
        };
        assert!(box_meets_shape(&[0.0; 3], &[3.0; 3], &shape, 0.25, false));
        // Resting contact within the skin passes.
        assert!(!box_meets_shape(
            &[0.75, 0.0, 0.0],
            &[3.0; 3],
            &shape,
            0.25,
            false
        ));
        assert!(!box_meets_shape(&[2.0; 3], &[3.0; 3], &shape, 0.0, false));
    }

    /// Across a wall turned 35 degrees the corners of a 50-wide box reach
    /// 34.8, a player 25; across one along the world's axes both reach 25.
    #[test]
    fn a_player_is_round_to_a_turned_wall_only() {
        let wall = |deg: f64| {
            let (s, c) = fio_math::det::sin_cos(f64::to_radians(deg));
            Shape {
                planes: vec![[c, 0.0, -s, 0.0], [-c, 0.0, s, 8.0]],
                bounds: None,
                frame: None,
                world: Default::default(),
            }
        };
        let meets = |deg: f64, gap: f64, round: bool| {
            let (s, c) = fio_math::det::sin_cos(f64::to_radians(deg));
            let at = [c * gap, 0.0, -s * gap];
            let half = [25.0, 50.0, 25.0];
            box_meets_shape(
                &std::array::from_fn(|k| at[k] - half[k]),
                &std::array::from_fn(|k| at[k] + half[k]),
                &wall(deg),
                SAFE_EXIT_SKIN,
                round,
            )
        };
        assert!(meets(35.0, 30.0, false) && !meets(35.0, 30.0, true));
        assert!(meets(35.0, 24.0, true) && !meets(35.0, 24.6, true));
        for gap in [0.0, 10.0, 24.0, 24.6, 30.0] {
            assert_eq!(meets(0.0, gap, false), meets(0.0, gap, true));
            assert_eq!(meets(90.0, gap, false), meets(90.0, gap, true));
        }
    }
}
