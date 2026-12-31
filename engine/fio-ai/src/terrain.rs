//! Monsters on the map's terrain (Rust only: Python's monsters see brushes
//! alone). The surface is the one the player stands on
//! (`fio_physics::Terrain::height_at`), asked at one point under the middle
//! of the body, by the per-monster path and the dense one alike:
//!
//! * the ground under a monster is the higher of the terrain and the brush
//!   tops under it, and terrain is never above anybody: whoever is below it
//!   is put on it, as the player is;
//! * a walker keeps to a surface that falls away under it, down to
//!   [`STEP`] at a time, and falls off anything higher;
//! * it climbs what the player's slope rule calls ground
//!   (`PM_GROUND_NORMAL`, with the normal the player's own terrain support
//!   takes), and steps of [`STEP`]; anything steeper stops it as a wall
//!   does. A flyer climbs by the same rule, and else goes round or over.
//!
//! A monster under a gravity volume that pulls it another way than down does
//! not meet the terrain, as the player does not. A map without solid terrain
//! takes none of this: every answer is what the grid alone gives.

use fio_geometry::kinds::PASS_MONSTERS;
use fio_math::Vec3;
use fio_physics::constants::PM_GROUND_NORMAL;
use fio_physics::gravity_volumes::AFFECTS_MONSTERS;
use fio_physics::SpatialGrid;
use fio_world::fasthash::FastSet as HashSet;
use fio_world::{Handle, World};

use crate::ai::{pos64, set_pos, v3, Cx, MonsterAi};
use crate::gravity::{up_index, STEP};

/// How far ahead, up the slope, a step is told from a hillside: further than
/// a slope it may climb takes to rise [`STEP`].
const LOOK: f64 = 20.0;
/// The player's normal is measured this far each way.
const PROBE: f64 = 1.0;
/// A walker is carried over a slit this wide.
const SLIT: f64 = 16.0;
/// Going along a slope, not up it: this much rise for its run.
const LEVEL: f64 = 0.05;
/// This near the surface it stands on it.
const STANDS: f64 = 1.0;
/// It comes this near a wall at the terrain's edge.
const BESIDE: f64 = 16.0;
/// On terrain, how far off the surface is left alone.
pub(crate) const REST: f64 = 0.05;
/// A monster the map puts no further than this above the terrain stands on
/// it from the start.
const SETTLE: f64 = 64.0;
/// Monsters from which the dense pass asks the terrain on all cores.
pub(crate) const PARALLEL_MIN: usize = 64;

/// The terrain's surface at `(x, z)`: `None` off it, or without any.
#[inline]
pub(crate) fn surface(grid: &SpatialGrid, x: f64, z: f64) -> Option<f64> {
    grid.monster_terrain()?
        .height_at(x, z)
        .filter(|h| h.is_finite())
}

/// The ground given the highest brush top `solid`, and whether it is the
/// terrain.
#[inline]
pub(crate) fn ground(
    grid: &SpatialGrid,
    solid: Option<f64>,
    x: f64,
    z: f64,
) -> (Option<f64>, bool) {
    match (surface(grid, x, z), solid) {
        (Some(h), Some(s)) if s >= h => (Some(s), false),
        (Some(h), _) => (Some(h), true),
        (None, _) => (solid, false),
    }
}

/// `raycast_down`, over the terrain too.
#[inline]
pub(crate) fn ground_under(
    grid: &SpatialGrid,
    x: f64,
    z: f64,
    start_y: f64,
) -> (Option<f64>, bool) {
    ground(grid, grid.raycast_down(x, z, start_y, PASS_MONSTERS), x, z)
}

/// The ground of one with its feet at `foot`, given the one under its middle:
/// where that is the bottom of a slit far narrower than it is, the brushes on
/// both sides of the slit carry it. (Asked only of who would fall.)
pub(crate) fn over_slit(grid: &SpatialGrid, x: f64, z: f64, foot: f64, ground: f64) -> f64 {
    if !(foot - ground > STEP) {
        return ground;
    }
    // (It may be nearer to one side than to the other.)
    let side = |dx: f64, dz: f64| {
        [SLIT / 2.0, SLIT].into_iter().find_map(|far| {
            let (x, z) = (x + dx * far, z + dz * far);
            let top = grid.raycast_down(x, z, foot + 1.0, PASS_MONSTERS);
            top.filter(|top| *top > ground + STEP)
        })
    };
    let (a, b) = (1.0, std::f64::consts::FRAC_1_SQRT_2);
    [(a, 0.0), (0.0, a), (b, b), (b, -b)]
        .into_iter()
        .filter_map(|(dx, dz)| Some(side(dx, dz)?.max(side(-dx, -dz)?)))
        .fold(ground, f64::max)
}

/// The floor under a flyer with its middle at `y`, which it may have sunk into
/// by up to `half`. What is higher than its middle is a ceiling its head is in,
/// not a floor to be put on top of.
pub(crate) fn floor_under(grid: &SpatialGrid, x: f64, z: f64, y: f64, half: f64) -> Option<f64> {
    match ground_under(grid, x, z, y + half).0 {
        Some(top) if top > y => ground_under(grid, x, z, y).0,
        floor => floor,
    }
}

/// [`ground_under`] for many: NaN where nothing is below, and which stand on
/// the terrain (empty without any).
pub(crate) fn ground_under_batch(
    grid: &SpatialGrid,
    x: &[f64],
    z: &[f64],
    y: &[f64],
) -> (Vec<f64>, Vec<bool>) {
    let mut tops = grid.raycast_down_batch(x, z, y, PASS_MONSTERS);
    if grid.monster_terrain().is_none() {
        return (tops, Vec::new());
    }
    let found = fio_par::map_range(x.len(), PARALLEL_MIN, |i| {
        ground(grid, Some(tops[i]).filter(|t| !t.is_nan()), x[i], z[i])
    });
    let mut on = Vec::with_capacity(found.len());
    for (top, (y, terrain)) in tops.iter_mut().zip(found) {
        *top = y.unwrap_or(f64::NAN);
        on.push(terrain);
    }
    (tops, on)
}

/// How a walker with its feet at `foot`, falling at `vel`, meets the ground
/// `g`: whether it is put on it now, and how far off it is left alone.
/// (Brushes: within a unit, as ever.)
#[inline]
pub(crate) fn stands(foot: f64, vel: f64, g: f64, terrain: bool) -> (bool, f64) {
    match terrain {
        true => (foot <= g + if vel == 0.0 { STEP } else { STANDS }, REST),
        false => (!(foot > g + 1.0), 1.0),
    }
}

/// Whether the terrain stops a body `half` high going from `from` to `to`.
pub(crate) fn too_steep(grid: &SpatialGrid, half: f64, from: Vec3, to: Vec3) -> bool {
    let Some(t) = grid.monster_terrain() else {
        return false;
    };
    let height = |x: f64, z: f64| t.height_at(x, z).filter(|h| h.is_finite());
    let (x, z) = (to.x as f64, to.z as f64);
    let foot = to.y as f64 - half;
    if t.has_sides() {
        // Into the wall round it; one that is in it may leave.
        if let Some(p) = t.side_at(x, foot, z, BESIDE, half * 2.0) {
            if (x - from.x as f64) * p.way[0] + (z - from.z as f64) * p.way[1] < 0.0 {
                return true;
            }
        }
    }
    let Some(there) = height(x, z) else {
        return false;
    };
    if there <= foot {
        return false; // over it, or going down
    }
    let (fx, fz) = (from.x as f64, from.z as f64);
    let here = height(fx, fz).map_or(foot, |h| h.max(foot));
    let (dx, dz) = (x - fx, z - fz);
    let run = (dx * dx + dz * dz).sqrt();
    let rise = there - here;
    if rise <= run * LEVEL || run < 1e-6 {
        return false;
    }
    // Up which way: the slope's own where its normal says it is too steep,
    // else the step's where that rises too much for its run (a cliff).
    let most = (1.0 - PM_GROUND_NORMAL * PM_GROUND_NORMAL).sqrt() / PM_GROUND_NORMAL;
    let sides = (
        height(x - PROBE, z),
        height(x + PROBE, z),
        height(x, z - PROBE),
        height(x, z + PROBE),
    );
    let up = match sides {
        (Some(l), Some(r), Some(b), Some(f)) => ((r - l) / (2.0 * PROBE), (f - b) / (2.0 * PROBE)),
        _ => (0.0, 0.0),
    };
    let slope = (up.0 * up.0 + up.1 * up.1).sqrt();
    let way = if slope > most {
        (up.0 / slope, up.1 / slope)
    } else if rise > run * most {
        (dx / run, dz / run)
    } else {
        return false;
    };
    let ahead = height(fx + way.0 * LOOK, fz + way.1 * LOOK).unwrap_or(there);
    there.max(ahead) - here > STEP
}

/// Where a body `half` high that went from `from` to `to` comes to be:
/// out of the terrain, and a walker that stood on it still on it.
pub(crate) fn follow(grid: &SpatialGrid, half: f64, flying: bool, from: Vec3, to: Vec3) -> Vec3 {
    let (x, z) = (to.x as f64, to.z as f64);
    let Some(there) = surface(grid, x, z) else {
        return to;
    };
    let foot = to.y as f64 - half;
    if foot < there {
        return Vec3::new(to.x, (there + half) as f32, to.z);
    }
    if flying || foot - there <= REST || foot - there > STEP {
        return to;
    }
    let stood = surface(grid, from.x as f64, from.z as f64)
        .is_some_and(|h| (from.y as f64 - half - h).abs() <= STANDS);
    if !stood {
        return to;
    }
    // (Onto a brush in the slope, if one is higher.)
    match ground_under(grid, x, z, to.y as f64 + 10.0).0 {
        Some(g) if g <= foot => Vec3::new(to.x, (g + half) as f32, to.z),
        _ => to,
    }
}

impl MonsterAi {
    /// Whether the terrain meets `monster`: not one a gravity volume stands
    /// another way up.
    #[inline]
    fn meets_terrain(&self, cx: &Cx, monster: Handle) -> bool {
        cx.grid.monster_terrain().is_some()
            && self
                .gravity
                .current
                .or_else(|| self.gravity_row_of(monster))
                .is_none_or(|row| self.table.g[row].axis == 0)
    }

    /// Half a monster's height, as its gravity takes it.
    /// Half as tall as it is.
    pub fn half_tall(&self, world: &World, h: Handle) -> f64 {
        self.half_height(world, h)
    }

    pub(crate) fn half_height(&self, world: &World, h: Handle) -> f64 {
        self.fact(world, h).sprite_height / 2.0
    }

    /// Where `monster` comes to be, having stepped to `moved`: a
    /// flyer never in the floor, anybody as the terrain has it ([`follow`]).
    pub(crate) fn landed(
        &mut self,
        cx: &mut Cx,
        monster: Handle,
        flying: bool,
        from: Vec3,
        moved: Vec3,
    ) -> Vec3 {
        if flying && moved.y < from.y {
            return self.floor_clamp(cx, monster, moved);
        }
        match self.meets_terrain(cx, monster) {
            true => follow(
                cx.grid,
                self.half_height(cx.world, monster),
                flying,
                from,
                moved,
            ),
            false => moved,
        }
    }

    /// Whether the terrain stops `monster` going from `from` to `to`.
    #[inline]
    pub(crate) fn hill_stops(&self, cx: &Cx, monster: Handle, from: Vec3, to: Vec3) -> bool {
        self.meets_terrain(cx, monster)
            && too_steep(cx.grid, self.half_height(cx.world, monster), from, to)
    }

    /// [`Self::hill_stops`], for one shoved along.
    pub fn slope_stops(&self, cx: &Cx, monster: Handle, from: [f64; 3], to: [f64; 3]) -> bool {
        self.hill_stops(
            cx,
            monster,
            v3(from[0], from[1], from[2]),
            v3(to[0], to[1], to[2]),
        )
    }

    /// Monsters new to the map: one sunk in the terrain, or a little above
    /// it, stands on it before it does anything (it may sleep for long).
    pub(crate) fn settle_new(&mut self, cx: &mut Cx) {
        let list = Some(self.roll.generation);
        if cx.grid.monster_terrain().is_none() || self.settled_list == list {
            return;
        }
        self.settled_list = list;
        let known: HashSet<Handle> = self.settled.drain(..).collect();
        let monsters = self.roll.monsters().to_vec();
        for &h in &monsters {
            if known.contains(&h) || self.states.contains_key(&h) {
                continue; // (or in a saved game's midst)
            }
            let f = self.fact(cx.world, h);
            let flying = f.flying;
            if f.dead {
                continue; // it falls
            }
            let at = pos64(cx.world, h);
            let sideways = cx.host.gravity_volumes().is_some_and(|v| {
                v.active
                    && v.affects & AFFECTS_MONSTERS != 0
                    && v.volumes.iter().any(|v| {
                        v.enabled
                            && up_index(v.down) != 0
                            && (0..3).all(|a| at[a] >= v.lo[a] && at[a] <= v.hi[a])
                    })
            });
            if sideways {
                continue;
            }
            let half = f.sprite_height / 2.0;
            let (Some(g), true) = ground_under(cx.grid, at[0], at[2], at[1] + 10.0) else {
                continue;
            };
            let above = at[1] - half - g;
            if above < -REST || (!flying && above > REST && above <= SETTLE) {
                set_pos(cx.world, h, [at[0], g + half, at[2]]);
            }
        }
        self.settled = monsters;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fio_physics::Terrain;
    use std::sync::Arc;

    /// Level, then up at `slope` from x = 0 for ever; `x` past `cliff` is
    /// `drop` higher.
    struct Ramp {
        slope: f64,
        cliff: f64,
        drop: f64,
    }
    impl Terrain for Ramp {
        fn is_solid(&self) -> bool {
            true
        }
        fn height_at(&self, x: f64, _z: f64) -> Option<f64> {
            Some(x.max(0.0) * self.slope + if x > self.cliff { self.drop } else { 0.0 })
        }
    }
    fn grid(slope: f64, cliff: f64, drop: f64) -> SpatialGrid {
        let mut g = SpatialGrid::new();
        g.set_terrain(Some(Arc::new(Ramp { slope, cliff, drop })));
        g
    }
    fn at(g: &SpatialGrid, x: f64, z: f64) -> Vec3 {
        v3(x, surface(g, x, z).unwrap() + 64.0, z)
    }

    #[test]
    fn the_players_slope_is_the_monsters() {
        // PM_GROUND_NORMAL 0.7: a rise of 1.0202 for a run of 1.
        for (slope, stops) in [(0.5, false), (1.0, false), (1.05, true), (3.0, true)] {
            let g = grid(slope, f64::INFINITY, 0.0);
            let from = at(&g, 50.0, 0.0);
            let to = |dx: f64, dz: f64| Vec3::new(from.x + dx as f32, from.y, from.z + dz as f32);
            assert_eq!(too_steep(&g, 64.0, from, to(3.0, 0.0)), stops, "up {slope}");
            assert_eq!(
                too_steep(&g, 64.0, from, to(2.0, 2.0)),
                stops,
                "slantwise {slope}"
            );
            assert!(!too_steep(&g, 64.0, from, to(-3.0, 0.0)), "down {slope}");
            assert!(!too_steep(&g, 64.0, from, to(0.0, 3.0)), "along {slope}");
        }
    }

    #[test]
    fn steps_are_climbed_and_cliffs_are_not() {
        for (drop, stops) in [(17.0, false), (19.0, true), (400.0, true)] {
            let g = grid(0.0, 10.0, drop);
            let from = at(&g, 9.0, 0.0);
            assert_eq!(
                too_steep(&g, 64.0, from, Vec3::new(12.0, from.y, 0.0)),
                stops,
                "{drop}"
            );
        }
    }

    #[test]
    fn a_walker_keeps_to_the_slope_and_a_flyer_is_only_lifted() {
        let g = grid(0.5, f64::INFINITY, 0.0);
        let from = at(&g, 100.0, 0.0);
        for (dx, fly, want) in [
            (4.0, false, 2.0),
            (4.0, true, 2.0),
            (-4.0, false, -2.0),
            (-4.0, true, 0.0),
        ] {
            let to = Vec3::new(from.x + dx, from.y, 0.0);
            assert!(
                (follow(&g, 64.0, fly, from, to).y - from.y - want).abs() < 1e-4,
                "{dx} {fly}"
            );
        }
        // In the air it stays there; off a drop it falls.
        let high = from + Vec3::new(0.0, 5.0, 0.0);
        assert_eq!(follow(&g, 64.0, false, high, high), high);
        let g = grid(0.0, 0.0, 40.0);
        let edge = at(&g, 1.0, 0.0);
        let over = edge - Vec3::new(3.0, 0.0, 0.0);
        assert_eq!(follow(&g, 64.0, false, edge, over), over);
    }

    #[test]
    fn no_terrain_answers_nothing() {
        let g = SpatialGrid::new();
        let (a, b) = (Vec3::ZERO, Vec3::new(3.0, -50.0, 0.0));
        assert!(!too_steep(&g, 64.0, a, b));
        assert_eq!(follow(&g, 64.0, false, a, b), b);
        assert_eq!(ground_under(&g, 0.0, 0.0, 10.0), (None, false));
    }
}
