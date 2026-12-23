//! The terrain as rays and lines of sight see it: its height every [`STEP`] units,
//! straight between, each worked out when first wanted and then kept.
//! (Asking the terrain itself costs as much as a whole line does here.)
//!
//! What is kept is only ever what would be worked out again, so neither who
//! asks first, nor how many ask at once, nor when it is let go shows.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, RwLock};

use fio_math::DVec3;
use fio_physics::{SpatialGrid, Terrain};
use fio_world::fasthash::FastMap;

/// Between one height and the next.
const STEP: f64 = 32.0;
/// How far apart a ray looks at it.
const LOOK: f64 = 16.0;
/// Heights along a tile's side.
const SIDE: i32 = 32;
/// Tiles kept: 16 MB.
const MOST_TILES: usize = 4096;
/// Beyond this there is no terrain.
const EDGE: f64 = 1e9;
/// A height not worked out yet: no number, and not the one off the terrain.
const UNKNOWN: u32 = u32::MAX;

type Tile = [AtomicU32; (SIDE * SIDE) as usize];

#[derive(Default)]
pub(super) struct Ground {
    /// Whose heights these are (held, so that no other can take its place
    /// unnoticed).
    terrain: Option<Arc<dyn Terrain>>,
    tiles: RwLock<FastMap<(i32, i32), Arc<Tile>>>,
}

impl std::fmt::Debug for Ground {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Ground")
    }
}

impl Ground {
    /// The terrain is `grid`'s from here on.
    pub(super) fn follow(&mut self, grid: &SpatialGrid) {
        let now = grid.terrain_shared().filter(|t| t.is_solid());
        let at = |t: &Arc<dyn Terrain>| Arc::as_ptr(t).cast::<()>();
        let tiles = self.tiles.get_mut().unwrap_or_else(|e| e.into_inner());
        if self.terrain.as_ref().map(at) != now.map(at) || tiles.len() >= MOST_TILES {
            tiles.clear();
            self.terrain = now.cloned();
        }
    }

    /// One thread's way to it; none without a terrain.
    pub(super) fn reader(&self) -> Option<Reader<'_>> {
        Some(Reader { ground: self, terrain: &**self.terrain.as_ref()?, last: Default::default() })
    }
}

/// With the tiles it looked at last.
pub(super) struct Reader<'a> {
    ground: &'a Ground,
    terrain: &'a dyn Terrain,
    last: [Option<((i32, i32), Arc<Tile>)>; 16],
}

impl Reader<'_> {
    fn read(&mut self, x: i32, z: i32) -> f32 {
        let ask = |t: &dyn Terrain| t.height_in_batch(x as f64 * STEP, z as f64 * STEP) as f32;
        let key = (x.div_euclid(SIDE), z.div_euclid(SIDE));
        let slot = &mut self.last[((key.0 & 3) << 2 | key.1 & 3) as usize];
        if slot.as_ref().is_none_or(|s| s.0 != key) {
            let tiles = &self.ground.tiles;
            let found = tiles.read().unwrap_or_else(|e| e.into_inner()).get(&key).cloned();
            let tile = found.or_else(|| {
                let mut tiles = tiles.write().unwrap_or_else(|e| e.into_inner());
                if tiles.len() >= MOST_TILES && !tiles.contains_key(&key) {
                    return None;
                }
                let new = || Arc::new(std::array::from_fn(|_| AtomicU32::new(UNKNOWN)));
                Some(tiles.entry(key).or_insert_with(new).clone())
            });
            let Some(tile) = tile else { return ask(self.terrain) };
            *slot = Some((key, tile));
        }
        let Some((_, tile)) = slot else { return f32::NAN };
        let kept = &tile[(x.rem_euclid(SIDE) * SIDE + z.rem_euclid(SIDE)) as usize];
        match kept.load(Ordering::Relaxed) {
            UNKNOWN => {
                let height = ask(self.terrain);
                let height = if height.is_nan() { f32::NAN } else { height };
                kept.store(height.to_bits(), Ordering::Relaxed);
                height
            }
            bits => f32::from_bits(bits),
        }
    }

    /// The height at a place; not a number off the terrain. At its edges,
    /// where one of the four is missing, the terrain's own.
    fn height(&mut self, x: f64, z: f64) -> f64 {
        if !(x.abs() < EDGE && z.abs() < EDGE) {
            return f64::NAN;
        }
        let place = (x, z);
        let (x, z) = (x / STEP, z / STEP);
        let (cx, cz) = (x.floor(), z.floor());
        let (u, v) = (x - cx, z - cz);
        let (cx, cz) = (cx as i32, cz as i32);
        let mut at = |i, k| self.read(cx + i, cz + k) as f64;
        let near = at(0, 0) * (1.0 - v) + at(0, 1) * v;
        let far = at(1, 0) * (1.0 - v) + at(1, 1) * v;
        let height = near * (1.0 - u) + far * u;
        if height.is_nan() { self.terrain.height_in_batch(place.0, place.1) } else { height }
    }

    /// Where the unit ray goes down into the terrain: about, by the heights
    /// kept, then exactly, by the terrain's own.
    pub(super) fn met(&mut self, o: DVec3, d: DVec3, reach: f64) -> Option<f64> {
        let side = match self.terrain.has_sides() {
            true => self.terrain.side_met(o.to_array(), d.to_array(), reach),
            false => None,
        };
        self.met_ground(o, d, side.unwrap_or(reach)).or(side)
    }

    fn met_ground(&mut self, o: DVec3, d: DVec3, reach: f64) -> Option<f64> {
        let mut above = |t: f64| {
            let p = o + d * t;
            p.y - self.height(p.x, p.z)
        };
        let steps = (reach / LOOK).ceil() as usize;
        let mut last = (0.0, above(0.0));
        for i in 1..=steps {
            let t = (i as f64 * LOOK).min(reach);
            let h = above(t);
            if last.1 >= 0.0 && h < 0.0 {
                let exactly = |t: f64| {
                    let p = o + d * t;
                    p.y - self.terrain.height_in_batch(p.x, p.z)
                };
                let (mut lo, mut hi) = (last.0, t);
                // (The two may differ by a little, one step either way.)
                for near in [(lo, hi), ((lo - LOOK).max(0.0), lo), (hi, (hi + LOOK).min(reach))] {
                    if exactly(near.0) >= 0.0 && exactly(near.1) < 0.0 {
                        (lo, hi) = near;
                        break;
                    }
                }
                for _ in 0..24 {
                    let mid = (lo + hi) / 2.0;
                    if exactly(mid) < 0.0 { hi = mid } else { lo = mid }
                }
                return Some(hi);
            }
            last = (t, h);
        }
        None
    }

    /// Whether the terrain's surface is between two places: a hill, or one
    /// is above it and the other under it.
    pub(super) fn between(&mut self, a: DVec3, b: DVec3) -> bool {
        let way = b - a;
        if self.terrain.has_sides() {
            let far = way.length();
            if far > 0.0 && self.terrain.side_met(a.to_array(), (way / far).to_array(), far).is_some() {
                return true;
            }
        }
        // (The same places from either end.)
        let steps = (way.length() / STEP).ceil().max(1.0) as u32;
        let mut above: Option<bool> = None;
        for i in 0..=steps {
            let p = a + way * (i as f64 / steps as f64);
            let over = p.y - self.height(p.x, p.z);
            if over.is_nan() {
                continue;
            }
            if above.is_some_and(|was| was != (over >= 0.0)) {
                return true;
            }
            above = Some(over >= 0.0);
        }
        false
    }
}
