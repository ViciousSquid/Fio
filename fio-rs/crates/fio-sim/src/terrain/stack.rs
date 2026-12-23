//! A terrain's sides, and terrains on top of others (both Rust-only).
//!
//! *Sides.* The strata walls round a solid terrain stop what comes from
//! outside, as far down and as far out as they are drawn (Python lifts what
//! is under the ground to its top). A terrain that is not solid has none.
//!
//! *On top* (`stacked`). Python refuses two terrains that overlap, and where
//! a map has them the first answers. One on top is welded to nothing, the
//! highest ground at a place is the ground, and its sides are cliffs down
//! to the terrain below.

use std::sync::atomic::{AtomicBool, Ordering};

use fio_physics::WallPush;

use super::{TerraceMode, Terrain, TerrainSet};

/// A side this much higher than a body's feet stops it: a step.
const STEP: f64 = 18.0;
/// Further than this inside the edge it is in the ground, not its side.
const DEEP: f64 = 64.0;
/// How finely a shot's way through a side is looked at.
const LOOK: f64 = 4.0;

static OPEN_EDGES: AtomicBool = AtomicBool::new(false);

/// For the tests that compare with Python, whose terrains have no walls:
/// from now on none in this process has.
pub fn open_edges() {
    OPEN_EDGES.store(true, Ordering::Relaxed);
}

/// The walls round a solid terrain.
#[derive(Clone, Debug)]
pub(super) struct Side {
    /// How far they lean out for each unit down.
    lean: f64,
    floor: f64,
    /// No ground of it is higher.
    high: f64,
}

/// How far `(x, z)` is outside `r` (inside: below 0), and past which side
/// (low x, high x, low z, high z).
fn outside(r: [f64; 4], x: f64, z: f64) -> (f64, usize) {
    let ways = [r[0] - x, x - r[1], r[2] - z, z - r[3]];
    let mut best = 0;
    for k in 1..4 {
        if ways[k] > ways[best] {
            best = k;
        }
    }
    (ways[best], best)
}

const WAY: [[f64; 2]; 4] = [[-1.0, 0.0], [1.0, 0.0], [0.0, -1.0], [0.0, 1.0]];

impl TerrainSet {
    pub(super) fn has_stacked(&self) -> bool {
        self.terrains.iter().any(|t| t.stacked)
    }

    /// Each terrain's walls, worked out once.
    pub(super) fn sides(&self) -> &[Option<Side>] {
        self.sides.get_or_init(|| {
            if OPEN_EDGES.load(Ordering::Relaxed) {
                return vec![None; self.terrains.len()];
            }
            let frames = self.frames();
            let side = |(t, f): (&Terrain, &super::frame::Frame)| {
                if !(t.enabled && t.solid) {
                    return None;
                }
                let [low, high] = f.range;
                // (The range is a sample of the ground.)
                let high = high + 0.25 * (high - low) + 64.0;
                let blocks = t.shape.mode == TerraceMode::Blocks;
                match &f.skirt {
                    Some(s) => Some(Side { lean: if blocks { 0.0 } else { s.lean }, floor: s.floor, high }),
                    None if t.stacked => {
                        let low = frames.iter().map(|f| f.range[0]).fold(low, f64::min);
                        Some(Side { lean: 0.0, floor: low, high })
                    }
                    None => None,
                }
            };
            self.terrains.iter().zip(&frames).map(side).collect()
        })
    }

    fn walled(&self) -> impl Iterator<Item = (usize, &Terrain, &Side)> {
        let each = self.terrains.iter().zip(self.sides()).enumerate();
        each.filter_map(|(i, (t, s))| Some((i, t, s.as_ref()?)))
    }

    /// The ground at `(x, z)` with every terrain on top counted in, `base`
    /// being the ground without them and `ask` a terrain's height.
    pub(super) fn topped(
        &self,
        base: Option<f64>,
        x: f64,
        z: f64,
        ask: impl Fn(&Terrain, f64, f64) -> Option<f64>,
    ) -> Option<f64> {
        let mut top = base;
        for (_, t, s) in self.walled().filter(|w| w.1.stacked) {
            if let Some(h) = ask(t, x, z) {
                top = Some(top.map_or(h, |b| b.max(h)));
                continue;
            }
            // Down its side, where that stands on something.
            let Some(b) = top.filter(|_| s.lean > 0.0) else { continue };
            let r = t.rect();
            let (d, _) = outside(r, x, z);
            if d <= 0.0 || d > s.lean * (s.high - b) {
                continue;
            }
            if let Some(h) = ask(t, x.clamp(r[0], r[1]), z.clamp(r[2], r[3])) {
                top = Some(b.max(h - d / s.lean));
            }
        }
        top
    }

    /// [`fio_physics::Terrain::side_at`].
    pub(super) fn side_push(&self, x: f64, foot: f64, z: f64, radius: f64, tall: f64) -> Option<WallPush> {
        for (i, t, s) in self.walled() {
            let y = foot.max(s.floor);
            if foot + tall < s.floor || y >= s.high {
                continue;
            }
            let r = t.rect();
            let (d, side) = outside(r, x, z);
            if d < -DEEP || d >= radius + s.lean * (s.high - y) {
                continue;
            }
            let (ex, ez) = (x.clamp(r[0], r[1]), z.clamp(r[2], r[3]));
            if t.joined_at(side, if side < 2 { ez } else { ex }) {
                continue;
            }
            let Some(top) = t.height_at_safe(ex, ez) else { continue };
            // From a step under the top it comes on little by little: what
            // falls past slides down it.
            let up = top - y - STEP;
            let depth = radius * (up / STEP).min(1.0) + s.lean * up - d;
            if up <= 0.0 || depth <= 0.0 || -d > up + STEP {
                continue;
            }
            // Where the ground outside is as high there is no side.
            let way = WAY[side];
            let out = (x + way[0] * depth, z + way[1] * depth);
            if self.without(i, out.0, out.1).is_some_and(|h| h > y + STEP) {
                continue;
            }
            return Some(WallPush { way, depth });
        }
        None
    }

    /// The highest ground at a place, terrain `i` left out.
    fn without(&self, i: usize, x: f64, z: f64) -> Option<f64> {
        let others = self.terrains.iter().enumerate().filter(|(k, _)| *k != i);
        others.filter_map(|(_, t)| t.height_at_safe(x, z)).reduce(f64::max)
    }

    /// [`fio_physics::Terrain::side_met`].
    pub(super) fn side_met(&self, o: [f64; 3], d: [f64; 3], reach: f64) -> Option<f64> {
        let mut found: Option<f64> = None;
        for (_, t, s) in self.walled() {
            let reach = found.unwrap_or(reach);
            let r = t.rect();
            let wide = s.lean * (s.high - s.floor) + 1e-3;
            // What of the ray is in the box round it.
            let (mut t0, mut t1) = (0.0f64, reach);
            let lo = [r[0] - wide, s.floor, r[2] - wide];
            let hi = [r[1] + wide, s.high, r[3] + wide];
            for k in 0..3 {
                if d[k].abs() < 1e-12 {
                    if o[k] < lo[k] || o[k] > hi[k] {
                        t1 = -1.0;
                    }
                    continue;
                }
                let (a, b) = ((lo[k] - o[k]) / d[k], (hi[k] - o[k]) / d[k]);
                t0 = t0.max(a.min(b));
                t1 = t1.min(a.max(b));
            }
            if t0 > t1 {
                continue;
            }
            // Whether it is in the wall there, and whether over the ground.
            let look = |k: f64| {
                let p: [f64; 3] = std::array::from_fn(|i| o[i] + d[i] * k);
                let (off, side) = outside(r, p[0], p[2]);
                let (ex, ez) = (p[0].clamp(r[0], r[1]), p[2].clamp(r[2], r[3]));
                let within = off <= 0.0;
                if p[1] < s.floor || (!within && s.lean <= 0.0) || t.joined_at(side, if side < 2 { ez } else { ex }) {
                    return (false, within);
                }
                let top = t.height_at_safe(ex, ez).unwrap_or(f64::NEG_INFINITY);
                let slope = if within { 0.0 } else { off / s.lean };
                (p[1] < top - slope, within)
            };
            let mut last = t0;
            let first = look(t0);
            // (One that sets out from within it, or over it, meets no side.)
            if (first.0 && t0 <= 0.0) || first.1 {
                continue;
            }
            let mut at = t0;
            let hit = loop {
                let (wall, within) = look(at);
                if wall {
                    break Some(at);
                }
                if within || at >= t1 {
                    break None;
                }
                last = at;
                at = (at + LOOK).min(t1);
            };
            if let Some(mut hi) = hit {
                let mut lo = last;
                for _ in 0..24 {
                    let mid = (lo + hi) / 2.0;
                    if look(mid).0 { hi = mid } else { lo = mid }
                }
                found = Some(hi);
            }
        }
        found
    }
}
