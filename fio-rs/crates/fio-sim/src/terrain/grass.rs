//! Where a chunk's grass grows: `Terrain._generate_grass_blades` and what
//! it asks (`_grass_chance`, `_ground_colors`, `_weld_grass_*`,
//! `_paint_cover_at`). Tufts are rolled from the seed and the chunk alone
//! (NumPy's `default_rng`, [`Pcg64`]), so a chunk's blades are the same
//! whichever thread grows them, and whenever.
//!
//! Python evaluates the heights here in `float64` NumPy; so does this
//! (the scalar height function), and every record is `float32` in the end.

use fio_math::det;

use super::frame::Frame;
use super::look::{self, ColorMode, Rgb};
use super::paint::{Paint, SIDE};
use super::style::np_clip;
use super::weld::{Group, Pcg64};
use super::Terrain;

/// `MAX_GRASS_DENSITY`, `LEGACY_GRASS_DENSITY_MAX`: tufts a square unit.
pub const MAX_DENSITY: f64 = 0.24;
const LEGACY_DENSITY_MAX: f64 = 0.06;
/// `DEFAULT_GRASS_HEIGHT`, `GRASS_HEIGHT_LIMITS`.
pub const DEFAULT_HEIGHT: f64 = 5.0;
pub const HEIGHT_RANGE: [f64; 2] = [0.1, 256.0];
/// `Terrain.GRASS_*`.
const MAX_PER_CHUNK: f64 = 4096.0;
const BLADES_PER_TUFT: usize = 5;
const TUFT_RADIUS: f64 = 2.5;
const MIN_NORMAL_Y: f64 = 0.78;
/// Blades are drawn no further than this from the camera.
pub const MAX_DISTANCE: f64 = 3072.0;

/// A blade: root `x, y, z`, size, yaw, tint, and the colour it takes from
/// the ground.
pub type Blade = [f32; 9];

/// What growing a chunk's grass needs beside its terrain.
pub struct Ground<'a> {
    pub frame: &'a Frame,
    /// Each terrain's paint in the set (a chunk reads its own terrain's).
    pub paint: &'a Paint,
    /// Mean colour of the sand, grass, rock and snow textures; `None` when
    /// they cannot be read.
    pub averages: Option<&'a [Rgb; 4]>,
}

impl Terrain {
    /// `_grass_density_now()`.
    fn grass_density_now(&self) -> f64 {
        if self.look.grass.enabled {
            self.look.grass.density
        } else {
            0.0
        }
    }

    /// `_normalized_layer_height(h)`.
    fn layer_fraction(h: f64, range: [f64; 2]) -> f64 {
        np_clip((h - range[0]) / (range[1] - range[0]).max(1e-3), 0.0, 1.0)
    }

    /// `_grass_chance(x, z, h0)`: how likely a tuft is to grow, by this
    /// terrain's rules alone. `range`: its `_layer_height_range()`.
    fn grass_chance(&self, x: f64, z: f64, h0: f64, range: [f64; 2]) -> f64 {
        let l = &self.look;
        let [low, high] = l.grass.height_range.unwrap_or([l.layers[0], l.layers[1]]);
        let weight = look::layer_weights(
            Self::layer_fraction(h0, range),
            [low, high, 1.0],
            l.appearance.layer_blend * 2.0,
        )[1];
        // Broad clearings, so a meadow is never an even carpet.
        let clearing = self.features.noise.noise2d(
            (x - self.offset_x) * 0.0035 + 91.7,
            (z - self.offset_z) * 0.0035 - 13.3,
        );
        weight * np_clip((clearing + 0.3) / 0.45, 0.0, 1.0)
    }

    /// `_ground_colors(slot, y, raw, slope)`: the colour terrain.frag paints
    /// at a point, unlit and without its details. `chunk`: the chunk's own
    /// height range (`None`: the terrain's).
    fn ground_color(
        &self,
        y: f32,
        raw: f64,
        slope: f64,
        range: [f64; 2],
        chunk: Option<[f64; 2]>,
        averages: Option<&[Rgb; 4]>,
    ) -> [f32; 3] {
        let l = &*self.look;
        let clamp = |c: Rgb| c.map(|v| np_clip(v, 0.0, 1.0) as f32);
        if l.flat_mode {
            return [0.7; 3];
        }
        if l.appearance.color_mode != ColorMode::Natural {
            return clamp(look::palette_ground(
                &l.appearance,
                y as f64,
                range,
                self.mesh_scale,
            ));
        }
        if let Some(averages) = averages.filter(|_| l.textures_active()) {
            let h = Self::layer_fraction(raw, range);
            return clamp(look::textured_ground(h, slope, l, averages));
        }
        let [lo, hi] = chunk.filter(|c| c[1] > c[0]).unwrap_or(range);
        // The heights are float32, and so is what is worked out from them.
        let h = (y - lo as f32) / (hi - lo).max(1e-3) as f32;
        l.gradient_at(h)
            .map(|v| super::np_clip_f32(v * 1.1, 0.0, 1.0))
    }

    /// `_blade_colours(y, raw, slope)`.
    fn blade_color(
        &self,
        y: f32,
        raw: f64,
        slope: f64,
        range: [f64; 2],
        averages: Option<&[Rgb; 4]>,
    ) -> [f32; 3] {
        if self.look.grass.color_custom {
            return self.look.grass.color.map(|v| v as f32);
        }
        self.ground_color(y, raw, slope, range, None, averages)
    }

    /// `_generate_grass_blades(slot)` for the chunk at `coord`, whose drawn
    /// heights span `chunk` (its grid's lowest and highest).
    pub fn grass_blades(
        &self,
        coord: (i64, i64),
        chunk: [f64; 2],
        ground: &Ground<'_>,
    ) -> Vec<Blade> {
        let range = ground.frame.range;
        let size = self.chunk_size;
        let origin = self.chunk_origin(coord);
        let weld = self.weld.as_deref();
        // Welded: near a join the grass of the terrains either side blends;
        // tufts are scattered at the densest of them.
        let near: Vec<usize> = weld.map_or_else(Vec::new, |w| {
            let band = w.group.reach();
            let own = self.rect();
            (0..w.group.members.len())
                .filter(|&i| i != w.own)
                .filter(|&i| {
                    let r = w.group.members[i].rect();
                    let touches = |x0: f64, x1: f64, z0: f64, z1: f64| {
                        r[0] - band < x1 && r[1] + band > x0 && r[2] - band < z1 && r[3] + band > z0
                    };
                    touches(own[0], own[1], own[2], own[3])
                        && touches(origin[0], origin[0] + size, origin[1], origin[1] + size)
                })
                .collect()
        });
        if near.is_empty() && !self.look.grass.enabled {
            return Vec::new();
        }
        let member = |i: usize| -> &Terrain {
            match weld {
                Some(w) if i != w.own => &w.group.members[i],
                _ => self,
            }
        };
        let density = if near.is_empty() {
            self.look.grass.density
        } else {
            near.iter().fold(self.grass_density_now(), |d, &i| {
                d.max(member(i).grass_density_now())
            })
        };
        let mut limit = MAX_PER_CHUNK;
        if density > LEGACY_DENSITY_MAX {
            limit = (limit * (density / LEGACY_DENSITY_MAX)).trunc();
        }
        let tufts = limit.min((density.max(0.0) * size * size).trunc()) as usize;
        if tufts == 0 {
            return Vec::new();
        }
        let seed = (self.seed as i128 * 73856093)
            ^ (coord.0 as i128 * 19349663)
            ^ (coord.1 as i128 * 83492791);
        let mut rng = Pcg64::from_seed((seed & 0xFFFF_FFFF) as u64);
        let xs: Vec<f64> = (0..tufts)
            .map(|_| origin[0] + rng.uniform(0.0, 1.0) * size)
            .collect();
        let zs: Vec<f64> = (0..tufts)
            .map(|_| origin[1] + rng.uniform(0.0, 1.0) * size)
            .collect();
        let rolls: Vec<f64> = (0..tufts).map(|_| rng.uniform(0.0, 1.0)).collect();
        // This terrain first, then its neighbours, with their weights.
        let own = weld.map_or(0, |w| w.own);
        let around: Vec<usize> = std::iter::once(own).chain(near.iter().copied()).collect();
        let weights = |x: f64, z: f64, of: &[usize]| -> Vec<f64> {
            let Some(w) = weld else { return Vec::new() };
            of.iter().map(|&i| w.group.weight(i, x, z)).collect()
        };
        struct Tuft {
            x: f64,
            z: f64,
            raw: f64,
            slope: f64,
        }
        let mut kept: Vec<Tuft> = Vec::new();
        for i in 0..tufts {
            let (x, z) = (xs[i], zs[i]);
            let h0 = self.height_scalar(x, z);
            // Where it grows first: most tufts that fall do so here, and
            // the slope costs two more heights.
            let chance = if near.is_empty() {
                self.grass_chance(x, z, h0, range)
            } else {
                let w = weights(x, z, &around);
                let total: f64 = w.iter().sum();
                let mut grows = 0.0;
                for (&i, w) in around.iter().zip(&w) {
                    let m = member(i);
                    let d = m.grass_density_now();
                    if d > 0.0 {
                        grows += w * d * m.grass_chance(x, z, h0, range);
                    }
                }
                grows / (total * density.max(1e-12)).max(1e-12)
            };
            if !(rolls[i] < chance) {
                continue;
            }
            let gx = self.height_scalar(x + 1.0, z) - h0;
            let gz = self.height_scalar(x, z + 1.0) - h0;
            let normal_y = 1.0 / (1.0 + gx * gx + gz * gz).sqrt();
            if normal_y >= MIN_NORMAL_Y {
                kept.push(Tuft {
                    x,
                    z,
                    raw: h0,
                    slope: 1.0 - normal_y,
                });
            }
        }
        if kept.is_empty() {
            return Vec::new();
        }
        let count = kept.len() * BLADES_PER_TUFT;
        let mut column =
            |lo: f64, hi: f64| -> Vec<f64> { (0..count).map(|_| rng.uniform(lo, hi)).collect() };
        let angle = column(0.0, 6.2831853);
        let radius = column(0.0, 1.0);
        let sizes = column(0.65, 1.25);
        let yaw = column(0.0, 6.2831853);
        let tint = column(0.82, 1.12);
        let g = &self.look.grass;
        // The terrains whose grass is on, for the blades' looks at a join.
        let looks: Vec<usize> = around
            .iter()
            .copied()
            .filter(|&i| member(i).look.grass.enabled)
            .collect();
        let mut out = Vec::with_capacity(count);
        for b in 0..count {
            let t = &kept[b / BLADES_PER_TUFT];
            let r = radius[b].sqrt() * TUFT_RADIUS;
            let bx = t.x + det::cos(angle[b]) * r;
            let bz = t.z + det::sin(angle[b]) * r;
            let (px, pz) = (bx as f32, bz as f32);
            // No grass on painted ground, blade by blade.
            if let Some(cover) = self.paint_cover(px as f64, pz as f64, ground.paint) {
                if grow_roll(px as f64, pz as f64) < cover as f64 {
                    continue;
                }
            }
            if self.in_holes(px as f64, pz as f64) {
                continue; // another terrain's
            }
            let y = self.height_function(bx, bz) as f32;
            let mut color = self.ground_color(
                y,
                t.raw,
                t.slope,
                range,
                (chunk[1] > chunk[0]).then_some(chunk),
                ground.averages,
            );
            let mut size = sizes[b] as f32;
            if weld.is_some() {
                if near.is_empty() {
                    if g.color_custom {
                        color = g.color.map(|v| v as f32);
                    }
                } else if !looks.is_empty() {
                    let w = weights(px as f64, pz as f64, &looks);
                    let total = w.iter().sum::<f64>().max(1e-12);
                    let mut mixed = [0.0f64; 3];
                    let mut height = 0.0;
                    for (&i, w) in looks.iter().zip(&w) {
                        let m = member(i);
                        let c = if i == own && !g.color_custom {
                            color
                        } else {
                            m.blade_color(y, t.raw, t.slope, range, ground.averages)
                        };
                        for k in 0..3 {
                            mixed[k] += w * c[k] as f64;
                        }
                        height += w * m.look.grass.height;
                    }
                    color = mixed.map(|v| (v / total) as f32);
                    size *= (height / total / g.height.max(1e-6)) as f32;
                }
            }
            out.push([
                px,
                y,
                pz,
                size,
                yaw[b] as f32,
                tint[b] as f32,
                color[0],
                color[1],
                color[2],
            ]);
        }
        out
    }

    /// `_paint_cover_at(x, z)` for one point: how covered by paint the
    /// ground is there, 0..1; `None` where its chunk is not painted.
    fn paint_cover(&self, x: f64, z: f64, paint: &Paint) -> Option<f32> {
        if paint.tiles.is_empty() {
            return None;
        }
        let fx = (x - self.offset_x) / self.chunk_size;
        let fz = (z - self.offset_z) / self.chunk_size;
        let (cx, cz) = (fx.floor(), fz.floor());
        let tile = paint.tiles.get(&(cx as i64, cz as i64))?;
        let at = |f: f64| ((f * SIDE as f64) as i64).clamp(0, SIDE as i64 - 1) as usize;
        let (ix, iz) = (at(fx - cx), at(fz - cz));
        Some(tile.rgba[(ix * SIDE + iz) * 4 + 3] as f32 * (1.0 / 255.0) as f32)
    }
}

/// `_grass_grow_roll(x, z)`: a blade's fixed roll against the paint over it.
fn grow_roll(x: f64, z: f64) -> f64 {
    let v = det::sin(x * 12.9898 + z * 78.233) * 43758.5453;
    v - v.floor()
}

/// Whether any member of `g` within reach of member `own` grows grass
/// (`Terrain._grass_active`).
pub(super) fn grows_over_join(g: &Group, own: usize) -> bool {
    let (band, r) = (g.reach(), g.members[own].rect());
    g.members.iter().enumerate().any(|(i, m)| {
        let o = m.rect();
        i != own
            && m.look.grass.enabled
            && o[0] - band < r[1]
            && o[1] + band > r[0]
            && o[2] - band < r[3]
            && o[3] + band > r[2]
    })
}
