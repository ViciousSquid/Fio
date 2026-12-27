//! The map's procedural terrain: the height function, which collision and
//! the drawn ground both read.
//!
//! Python reference: `engine/terrain.py` -- `PerlinNoise` (scalar methods),
//! `TerrainFeatures` (scalar methods), `BiomeConfig`, `BIOMES`,
//! `Terrain.from_dict`, `_get_raw_height_scalar`, `_sample_sculpt_scalar`,
//! `_apply_csg_subtractions_scalar`, `get_height_at_safe`, `set_bounds`,
//! `set_world_extent`. The permutation table is NumPy's legacy
//! `np.random.seed(seed); np.random.shuffle(arange(256))` (MT19937,
//! `init_genrand`, masked rejection sampling), reproduced here.
//!
//! All arithmetic is Python's: scalar `float` (f64), in its order.
//!
//! # The batch query
//!
//! Physics asks for heights in bulk (`SpatialGrid.terrain_heights` ->
//! `get_heights_at_safe`), and where no chunk is built Python answers that
//! from the height function evaluated in NumPy **`float32`**
//! (`_get_heights_batch` on the points cast to `float32`): every array
//! operation rounds to `float32`, every Python scalar is cast to `float32`
//! first (NumPy 2's weak scalars, comparisons included), a `float32` minus
//! an `int32` is `float64` (the sculpt weights), and `np.power` on
//! `float32` is Intel SVML's `__svml_powf16` (NumPy's AVX-512 kernel).
//! [`Terrain::height_in_batch`] is one point of that query, operation for
//! operation; the noise is [`PerlinNoise::noise2d_f32`] and the power
//! [`svml_powf`], an emulation of the SVML kernel's arithmetic (its
//! directed roundings included) that equals NumPy on every `float32` input
//! it was checked on (11.9 million, every mantissa of one binade among
//! them). The scalar query (the player's) stays `float64`.
//!
//! # Terraces, heightmaps, tiles, several terrains
//!
//! * Terracing (`appearance.terrace_mode`: `smooth`, `sharp`, `blocks`;
//!   `style`): `_get_height_scalar` / `_get_heights_batch` reshape the raw
//!   surface (`terrace_heights`); `blocks` reads it at the block's centre.
//! * A heightmap overlay (`heightmap_blob`, `heightmap`): the `.npy` keeps
//!   its type, and a `float32` one turns the scalar query's arithmetic
//!   `float32` from the sample on, as NumPy's scalars do.
//! * Sculpt saved as tiles (`sculpt_tiles`, `sculpt`), over the legacy
//!   triples.
//! * Several terrains (`additional_terrains`, `set`): the first terrain
//!   that has a point answers; terrains that touch are welded into one
//!   surface (`weld`); Big World's fill makes the others holes in the
//!   first.
//!
//! # Drawing
//!
//! What a renderer is handed is made here, from the same height function:
//! `look` (`TerrainAppearance`, the biome's colours, grass), `mesh` (a
//! chunk's height grid, the Blocks look's columns, which edges have
//! walls), `grass`, `paint`, `frame` (ranges, walls, the weld's looks) and
//! `table` (which chunks exist, at what detail, and what an edit makes
//! stale). `fio-app::terrain` runs it for the 3D view.
//!
//! # Editing
//!
//! `edit` is what the Terrain Editor does to a terrain's record, `sculpt`
//! and `stamps` its brushes, [`TerrainSet::sculpted`] a stroke's ground
//! before the stroke is in the map.
//!
//! # Not ported
//!
//! * The built surface (`TerrainTable.height_at`): where a renderer has
//!   built a chunk, Python's collision reads that chunk's `float32` grid,
//!   interpolated over its triangles at the chunk's level of detail; which
//!   chunks are built when depends on the camera and on a per-frame time
//!   budget. A head-less session (the trace oracle) never builds one. Here
//!   the drawn chunks are the view's alone and every query is the height
//!   function, as head-less Python's is: what Play collides with does not
//!   depend on what is on screen.
//! * A `long double` heightmap: [`TerrainSet::from_level`] returns `None`
//!   for such a map rather than a wrong height.
//! * Paint stamps saved without their tiles are baked again when their
//!   terrain is next painted, not as the map loads.

use fio_math::det;
use std::collections::HashMap;

pub use self::svml::svml_powf;

use fio_json::{Map, Value};
use std::sync::Arc;

pub mod edit;
pub mod export;
pub mod frame;
pub mod grass;
mod heightmap;
pub use heightmap::encode as encode_heightmap;
pub mod look;
pub mod mesh;
pub mod paint;
pub mod parts;
pub mod sculpt;
mod set;
pub mod stack;
pub mod stamps;
mod style;
pub mod table;
mod weld;

pub use self::heightmap::Heightmap;
use self::heightmap::Sample;
pub use self::set::{kept, records, touching_side, TerrainSet};
pub use self::style::{terrace, Shape, TerraceMode};
use self::weld::Weld;

/// `Terrain.DEFAULT_CHUNK_SIZE`.
pub const DEFAULT_CHUNK_SIZE: f64 = 256.0;
/// `Terrain.MAX_SEED`.
pub const MAX_SEED: f64 = 4294967295.0 - 2000.0;
/// `Terrain.MAX_SCULPT_CELL`.
const MAX_SCULPT_CELL: i64 = 1 << 46;
/// `_MAX_CHUNK_INDEX`.
const MAX_CHUNK_INDEX: f64 = (1u64 << 20) as f64;
/// `Terrain.MAX_BOUNDED_CHUNKS`: saved bounds spanning more are ignored.
const MAX_BOUNDED_CHUNKS: i64 = 16384;

/// NumPy's legacy generator (`RandomState`): MT19937 seeded by
/// `init_genrand`.
struct Mt19937 {
    state: [u32; 624],
    index: usize,
}

impl Mt19937 {
    fn new(seed: u32) -> Self {
        let mut state = [0u32; 624];
        state[0] = seed;
        for i in 1..624 {
            let prev = state[i - 1];
            state[i] = 1812433253u32
                .wrapping_mul(prev ^ (prev >> 30))
                .wrapping_add(i as u32);
        }
        Mt19937 { state, index: 624 }
    }

    fn next_u32(&mut self) -> u32 {
        if self.index >= 624 {
            for i in 0..624 {
                let y = (self.state[i] & 0x8000_0000) | (self.state[(i + 1) % 624] & 0x7fff_ffff);
                let mut v = self.state[(i + 397) % 624] ^ (y >> 1);
                if y & 1 != 0 {
                    v ^= 0x9908_b0df;
                }
                self.state[i] = v;
            }
            self.index = 0;
        }
        let mut y = self.state[self.index];
        self.index += 1;
        y ^= y >> 11;
        y ^= (y << 7) & 0x9d2c_5680;
        y ^= (y << 15) & 0xefc6_0000;
        y ^ (y >> 18)
    }

    /// `random_interval(max)`: uniform in `0..=max` by masked rejection.
    fn interval(&mut self, max: u32) -> u32 {
        if max == 0 {
            return 0;
        }
        let mut mask = max;
        mask |= mask >> 1;
        mask |= mask >> 2;
        mask |= mask >> 4;
        mask |= mask >> 8;
        mask |= mask >> 16;
        loop {
            let v = self.next_u32() & mask;
            if v <= max {
                return v;
            }
        }
    }
}

/// `PerlinNoise(seed)`: the scalar noise.
#[derive(Clone, Debug)]
pub struct PerlinNoise {
    /// `np.tile(shuffled arange(256), 2)`.
    perm: [u16; 512],
}

impl PerlinNoise {
    pub fn new(seed: u32) -> Self {
        let mut rng = Mt19937::new(seed);
        let mut p: [u16; 256] = std::array::from_fn(|i| i as u16);
        // `np.random.shuffle`: `for i in reversed(range(1, n))`.
        for i in (1..256usize).rev() {
            let j = rng.interval(i as u32) as usize;
            p.swap(i, j);
        }
        let mut perm = [0u16; 512];
        for i in 0..512 {
            perm[i] = p[i & 255];
        }
        PerlinNoise { perm }
    }

    /// The first 256 entries of the table (for tests against NumPy).
    pub fn permutation(&self) -> &[u16] {
        &self.perm[..256]
    }

    #[inline]
    fn fade(t: f64) -> f64 {
        t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
    }

    #[inline]
    fn grad(hash: u16, x: f64, y: f64) -> f64 {
        match hash & 3 {
            0 => x + y,
            1 => -x + y,
            2 => x - y,
            _ => -x - y,
        }
    }

    /// `noise2d_scalar(x, y)`.
    pub fn noise2d(&self, x: f64, y: f64) -> f64 {
        let (fx, fy) = (x.floor(), y.floor());
        // `int(math.floor(x)) & 255` (two's complement, as Python's `&`).
        let xi = (fx as i64 & 255) as usize;
        let yi = (fy as i64 & 255) as usize;
        let (xf, yf) = (x - fx, y - fy);
        let (u, v) = (Self::fade(xf), Self::fade(yf));
        let p = &self.perm;
        let aa = p[p[xi] as usize + yi];
        let ab = p[p[xi] as usize + yi + 1];
        let ba = p[p[xi + 1] as usize + yi];
        let bb = p[p[xi + 1] as usize + yi + 1];
        let g_aa = Self::grad(aa, xf, yf);
        let g_ba = Self::grad(ba, xf - 1.0, yf);
        let g_ab = Self::grad(ab, xf, yf - 1.0);
        let g_bb = Self::grad(bb, xf - 1.0, yf - 1.0);
        let x1 = g_aa + u * (g_ba - g_aa);
        let x2 = g_ab + u * (g_bb - g_ab);
        x1 + v * (x2 - x1)
    }

    /// `fbm_scalar(x, y, octaves, persistence, lacunarity)`.
    pub fn fbm(&self, x: f64, y: f64, octaves: u32, persistence: f64, lacunarity: f64) -> f64 {
        let (mut total, mut amplitude, mut frequency, mut max_value) = (0.0, 1.0, 1.0, 0.0);
        for _ in 0..octaves {
            total += self.noise2d(x * frequency, y * frequency) * amplitude;
            max_value += amplitude;
            amplitude *= persistence;
            frequency *= lacunarity;
        }
        total / max_value
    }

    /// `noise2d_batch` for one `float32` point.
    pub fn noise2d_f32(&self, x: f32, y: f32) -> f32 {
        let (floor_x, floor_y) = (x.floor(), y.floor());
        // `floor.astype(np.int32) & 255`.
        let xi = (floor_x as i32 & 255) as usize;
        let yi = (floor_y as i32 & 255) as usize;
        let (xf, yf) = (x - floor_x, y - floor_y);
        let fade = |t: f32| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
        let (u, v) = (fade(xf), fade(yf));
        let p = &self.perm;
        let aa = p[p[xi] as usize + yi];
        let ab = p[p[xi] as usize + yi + 1];
        let ba = p[p[xi + 1] as usize + yi];
        let bb = p[p[xi + 1] as usize + yi + 1];
        // `_grad`: the low two bits pick each coordinate's sign.
        let grad = |h: u16, x: f32, y: f32| {
            let gx = if h & 1 != 0 { -x } else { x };
            let gy = if h & 2 != 0 { -y } else { y };
            gx + gy
        };
        let g_aa = grad(aa, xf, yf);
        let g_ba = grad(ba, xf - 1.0, yf);
        let g_ab = grad(ab, xf, yf - 1.0);
        let g_bb = grad(bb, xf - 1.0, yf - 1.0);
        let x1 = g_aa + u * (g_ba - g_aa);
        let x2 = g_ab + u * (g_bb - g_ab);
        x1 + v * (x2 - x1)
    }

    /// `fbm_batch` for one `float32` point (the Python-float amplitude,
    /// frequency and their sum cast to `float32` where they meet the
    /// array).
    pub fn fbm_f32(&self, x: f32, y: f32, octaves: u32, persistence: f64, lacunarity: f64) -> f32 {
        let (mut total, mut amplitude, mut frequency, mut max_value) =
            (0.0f32, 1.0f64, 1.0f64, 0.0f64);
        for _ in 0..octaves {
            let f = frequency as f32;
            total += self.noise2d_f32(x * f, y * f) * amplitude as f32;
            max_value += amplitude;
            amplitude *= persistence;
            frequency *= lacunarity;
        }
        total / max_value as f32
    }

    /// `ridge_batch` for one `float32` point.
    pub fn ridge_f32(
        &self,
        x: f32,
        y: f32,
        octaves: u32,
        persistence: f64,
        lacunarity: f64,
    ) -> f32 {
        let (mut total, mut amplitude, mut frequency, mut max_value) =
            (0.0f32, 1.0f64, 1.0f64, 0.0f64);
        for _ in 0..octaves {
            let f = frequency as f32;
            let n = 1.0 - self.noise2d_f32(x * f, y * f).abs();
            let n = n * n;
            total += n * amplitude as f32;
            max_value += amplitude;
            amplitude *= persistence;
            frequency *= lacunarity;
        }
        total / max_value as f32
    }

    /// `ridge_scalar(x, y, octaves, persistence, lacunarity)`.
    pub fn ridge(&self, x: f64, y: f64, octaves: u32, persistence: f64, lacunarity: f64) -> f64 {
        let (mut total, mut amplitude, mut frequency, mut max_value) = (0.0, 1.0, 1.0, 0.0);
        for _ in 0..octaves {
            let n = 1.0 - self.noise2d(x * frequency, y * frequency).abs();
            let n = n * n;
            total += n * amplitude;
            max_value += amplitude;
            amplitude *= persistence;
            frequency *= lacunarity;
        }
        total / max_value
    }
}

/// `np.clip(v, lo, hi)` on `float32`: `minimum(maximum(v, lo), hi)`, a
/// NaN kept.
#[inline]
fn np_clip_f32(v: f32, lo: f32, hi: f32) -> f32 {
    if v.is_nan() {
        return v;
    }
    let v = if v < lo { lo } else { v };
    if v > hi {
        hi
    } else {
        v
    }
}

/// Python's `max(a, b)` / `min(a, b)` for floats: the first wins a tie.
#[inline]
fn py_max(a: f64, b: f64) -> f64 {
    if b > a {
        b
    } else {
        a
    }
}

#[inline]
fn py_min(a: f64, b: f64) -> f64 {
    if b < a {
        b
    } else {
        a
    }
}

/// `TerrainFeatures(noise, seed)`: the scalar features.
#[derive(Clone, Debug)]
struct Features {
    noise: PerlinNoise,
    feature_noise: PerlinNoise,
    valley_noise: PerlinNoise,
}

impl Features {
    fn new(seed: u32) -> Self {
        Features {
            noise: PerlinNoise::new(seed),
            feature_noise: PerlinNoise::new(seed + 1000),
            valley_noise: PerlinNoise::new(seed + 2000),
        }
    }

    fn rolling_hills(&self, x: f64, z: f64, scale: f64) -> f64 {
        let hills = self.noise.fbm(x * scale, z * scale, 2, 0.4, 2.0);
        let big_hills = self
            .noise
            .fbm(x * scale * 0.3, z * scale * 0.3, 1, 0.5, 2.0);
        hills * 0.7 + big_hills * 0.3
    }

    fn mountains(&self, x: f64, z: f64, scale: f64, sharpness: f64) -> f64 {
        let mask_value = self
            .feature_noise
            .fbm(x * scale * 0.5, z * scale * 0.5, 2, 0.5, 2.0);
        let mask = py_max(0.0, (mask_value - 0.1) * 2.0);
        let mask = det::powf(mask, 1.5);
        let mask = py_min(1.0, mask);
        let ridge = self.noise.ridge(x * scale, z * scale, 3, 0.5, 2.2);
        let detail = self
            .noise
            .fbm(x * scale * 2.0, z * scale * 2.0, 2, 0.4, 2.0);
        let mountain_height =
            ridge * 0.8 + detail * 0.2 * (1.0 - sharpness) + ridge * sharpness * 0.2;
        mountain_height * mask
    }

    fn valleys(&self, x: f64, z: f64, scale: f64, depth: f64) -> f64 {
        let valley = self.valley_noise.fbm(x * scale, z * scale, 2, 0.4, 2.0);
        let valley = 1.0 - valley.abs();
        let valley = det::powf(valley, 3.0);
        -valley * depth
    }

    /// `get_rolling_hills_batch` for one point.
    fn rolling_hills_f32(&self, x: f32, z: f32, scale: f64) -> f32 {
        let s = scale as f32;
        let hills = self.noise.fbm_f32(x * s, z * s, 2, 0.4, 2.0);
        let big_hills = self.noise.fbm_f32(x * s * 0.3, z * s * 0.3, 1, 0.5, 2.0);
        hills * 0.7 + big_hills * 0.3
    }

    /// `get_mountains_batch` for one point.
    fn mountains_f32(&self, x: f32, z: f32, scale: f64, sharpness: f64) -> f32 {
        let s = scale as f32;
        let mask_value = self
            .feature_noise
            .fbm_f32(x * s * 0.5, z * s * 0.5, 2, 0.5, 2.0);
        let mask = np_clip_f32((mask_value - 0.1) * 2.0, 0.0, f32::INFINITY);
        let mask = svml_powf(mask, 1.5);
        let mask = np_clip_f32(mask, 0.0, 1.0);
        let ridge = self.noise.ridge_f32(x * s, z * s, 3, 0.5, 2.2);
        let detail = self.noise.fbm_f32(x * s * 2.0, z * s * 2.0, 2, 0.4, 2.0);
        let sh = sharpness as f32;
        let mountain_height =
            ridge * 0.8 + detail * 0.2 * (1.0 - sharpness) as f32 + ridge * sh * 0.2;
        mountain_height * mask
    }

    /// `get_valleys_batch` for one point.
    fn valleys_f32(&self, x: f32, z: f32, scale: f64, depth: f64) -> f32 {
        let s = scale as f32;
        let valley = self.valley_noise.fbm_f32(x * s, z * s, 2, 0.4, 2.0);
        let valley = 1.0 - valley.abs();
        let valley = svml_powf(valley, 3.0);
        -valley * depth as f32
    }

    /// `get_plateaus_batch` for one point.
    fn plateaus_f32(&self, x: f32, z: f32, scale: f64, flatness: f64) -> f32 {
        let s = scale as f32;
        let mask_value =
            self.feature_noise
                .fbm_f32(x * s * 0.4 + 50.0, z * s * 0.4 + 50.0, 2, 0.5, 2.0);
        let mask = np_clip_f32((mask_value - 0.2) * 2.5, 0.0, 1.0);
        let base = self.noise.fbm_f32(x * s, z * s, 1, 0.5, 2.0);
        let plateau_height = if base > 0.3 {
            0.3 + (base - 0.3) * (1.0 - flatness) as f32
        } else {
            base
        };
        plateau_height * mask
    }

    fn plateaus(&self, x: f64, z: f64, scale: f64, flatness: f64) -> f64 {
        let mask_value =
            self.feature_noise
                .fbm(x * scale * 0.4 + 50.0, z * scale * 0.4 + 50.0, 2, 0.5, 2.0);
        let mask = py_max(0.0, py_min(1.0, (mask_value - 0.2) * 2.5));
        let base = self.noise.fbm(x * scale, z * scale, 1, 0.5, 2.0);
        let plateau_height = if base > 0.3 {
            0.3 + (base - 0.3) * (1.0 - flatness)
        } else {
            base
        };
        plateau_height * mask
    }
}

/// The height-shaping fields of `BiomeConfig`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Biome {
    pub base_height: f64,
    pub height_scale: f64,
    pub hills_scale: f64,
    pub hills_intensity: f64,
    pub mountains_enabled: bool,
    pub mountains_scale: f64,
    pub mountains_intensity: f64,
    pub mountains_sharpness: f64,
    pub valleys_enabled: bool,
    pub valleys_scale: f64,
    pub valleys_depth: f64,
    pub plateaus_enabled: bool,
    pub plateaus_scale: f64,
    pub plateaus_intensity: f64,
    pub plateaus_flatness: f64,
}

impl Default for Biome {
    /// `BiomeConfig`'s field defaults.
    fn default() -> Self {
        Biome {
            base_height: 0.0,
            height_scale: 200.0,
            hills_scale: 0.005,
            hills_intensity: 1.0,
            mountains_enabled: false,
            mountains_scale: 0.002,
            mountains_intensity: 1.0,
            mountains_sharpness: 1.0,
            valleys_enabled: false,
            valleys_scale: 0.003,
            valleys_depth: 0.5,
            plateaus_enabled: false,
            plateaus_scale: 0.004,
            plateaus_intensity: 0.5,
            plateaus_flatness: 0.7,
        }
    }
}

impl Biome {
    /// `BIOMES[key]` (the height-shaping fields).
    pub fn preset(key: &str) -> Option<Biome> {
        let d = Biome::default();
        let hills = |base_height, height_scale, hills_scale, hills_intensity| Biome {
            base_height,
            height_scale,
            hills_scale,
            hills_intensity,
            ..d
        };
        let mountains = |b: Biome, scale, intensity, sharpness| Biome {
            mountains_enabled: true,
            mountains_scale: scale,
            mountains_intensity: intensity,
            mountains_sharpness: sharpness,
            ..b
        };
        let valleys = |b: Biome, scale, depth| Biome {
            valleys_enabled: true,
            valleys_scale: scale,
            valleys_depth: depth,
            ..b
        };
        let plateaus = |b: Biome, scale, intensity, flatness| Biome {
            plateaus_enabled: true,
            plateaus_scale: scale,
            plateaus_intensity: intensity,
            plateaus_flatness: flatness,
            ..b
        };
        Some(match key {
            "grassy_hills" => hills(0.0, 200.0, 0.005, 1.2),
            "low_poly_valley" => valleys(
                mountains(hills(10.0, 250.0, 0.004, 0.8), 0.006, 1.2, 0.2),
                0.003,
                0.2,
            ),
            "dark_cliffs" => plateaus(
                mountains(hills(0.0, 350.0, 0.008, 0.5), 0.005, 1.8, 0.9),
                0.01,
                0.5,
                0.7,
            ),
            "desert_canyon" => valleys(
                plateaus(hills(20.0, 200.0, 0.002, 0.3), 0.005, 1.5, 0.95),
                0.004,
                0.4,
            ),
            "jagged_peaks" => valleys(
                mountains(hills(50.0, 500.0, 0.005, 0.2), 0.004, 1.5, 1.0),
                0.002,
                0.3,
            ),
            "desert" => hills(0.0, 100.0, 0.008, 0.8),
            "mountains" => mountains(hills(0.0, 500.0, 0.005, 1.0), 0.002, 1.5, 1.0),
            "gentle_meadow" => valleys(hills(0.0, 80.0, 0.003, 0.8), 0.002, 0.15),
            "rolling_highlands" => valleys(
                mountains(hills(20.0, 150.0, 0.004, 0.7), 0.006, 0.5, 0.3),
                0.003,
                0.25,
            ),
            "rocky_mountains" => valleys(
                mountains(hills(50.0, 300.0, 0.003, 0.4), 0.008, 1.0, 0.6),
                0.004,
                0.35,
            ),
            "desert_mesas" => valleys(
                plateaus(hills(10.0, 180.0, 0.004, 0.5), 0.005, 0.9, 0.85),
                0.003,
                0.2,
            ),
            "alpine_forest" => valleys(
                mountains(hills(30.0, 220.0, 0.004, 0.6), 0.007, 0.8, 0.45),
                0.003,
                0.3,
            ),
            "coastal_cliffs" => plateaus(
                mountains(hills(0.0, 120.0, 0.005, 0.5), 0.01, 0.6, 0.7),
                0.008,
                0.4,
                0.6,
            ),
            _ => return None,
        })
    }

    /// `BiomeConfig.from_dict(data)`: a field of the wrong type keeps its
    /// default.
    pub fn from_dict(data: &Map) -> Biome {
        let d = Biome::default();
        let f = |k: &str, default: f64| match data.get(k) {
            None => default,
            Some(v) => finite_number(Some(v), default, -1e9, 1e9),
        };
        let b = |k: &str, default: bool| match data.get(k) {
            None => default,
            Some(v) => flag(Some(v), default),
        };
        Biome {
            base_height: f("base_height", d.base_height),
            height_scale: f("height_scale", d.height_scale),
            hills_scale: f("hills_scale", d.hills_scale),
            hills_intensity: f("hills_intensity", d.hills_intensity),
            mountains_enabled: b("mountains_enabled", d.mountains_enabled),
            mountains_scale: f("mountains_scale", d.mountains_scale),
            mountains_intensity: f("mountains_intensity", d.mountains_intensity),
            mountains_sharpness: f("mountains_sharpness", d.mountains_sharpness),
            valleys_enabled: b("valleys_enabled", d.valleys_enabled),
            valleys_scale: f("valleys_scale", d.valleys_scale),
            valleys_depth: f("valleys_depth", d.valleys_depth),
            plateaus_enabled: b("plateaus_enabled", d.plateaus_enabled),
            plateaus_scale: f("plateaus_scale", d.plateaus_scale),
            plateaus_intensity: f("plateaus_intensity", d.plateaus_intensity),
            plateaus_flatness: f("plateaus_flatness", d.plateaus_flatness),
        }
    }
}

/// A JSON number that is not a bool (`isinstance(value, (int, float))`).
fn number(v: Option<&Value>) -> Option<f64> {
    match v {
        Some(Value::Int(i)) => Some(*i as f64),
        Some(Value::Float(f)) => Some(*f),
        Some(Value::BigInt(s)) => s.parse().ok(),
        _ => None,
    }
}

/// `_finite_number(value, default, lo, hi)`.
fn finite_number(v: Option<&Value>, default: f64, lo: f64, hi: f64) -> f64 {
    match number(v) {
        Some(f) if f.is_finite() && lo <= f && f <= hi => f,
        _ => default,
    }
}

/// `_flag(value, default)`.
fn flag(v: Option<&Value>, default: bool) -> bool {
    match v {
        Some(Value::Bool(b)) => *b,
        other => match number(other) {
            Some(f) if f.is_finite() => f != 0.0,
            _ => default,
        },
    }
}

/// `_chunk_index(value, default)`.
fn chunk_index(v: Option<&Value>, default: i64) -> i64 {
    match number(v) {
        Some(f) if f.is_finite() && f == f.trunc() && f.abs() <= MAX_CHUNK_INDEX => f as i64,
        _ => default,
    }
}

/// `engine.terrain.Terrain`, as far as collision asks it.
#[derive(Clone, Debug)]
pub struct Terrain {
    /// `id` (`""` until [`TerrainSet::build`] gives one to a record
    /// without).
    pub id: String,
    pub enabled: bool,
    pub solid: bool,
    /// It lies on top of the terrains it overlaps (`stack.rs`).
    pub stacked: bool,
    pub seed: u32,
    pub biome: Biome,
    pub chunk_size: f64,
    pub mesh_scale: f64,
    pub offset_x: f64,
    pub offset_y: f64,
    pub offset_z: f64,
    /// `(x0, x1, z0, z1)` once resized.
    pub height_rect: Option<[f64; 4]>,
    pub height_gain: f64,
    pub height_bias: f64,
    /// How wide (chunks) it blends into welded neighbours.
    pub blend_width: f64,
    pub min_chunk_x: i64,
    pub max_chunk_x: i64,
    pub min_chunk_z: i64,
    pub max_chunk_z: i64,
    /// The appearance's Shape options (terracing).
    pub shape: Shape,
    pub sculpt_grid_resolution: f64,
    sculpt_offsets: Arc<HashMap<(i64, i64), f64>>,
    /// Whether `_dense_sculpt` packs the offsets into a `float32` grid
    /// (their bounding box at most `MAX_DENSE_SCULPT_CELLS`): the batch
    /// query then reads them rounded to `float32`.
    sculpt_dense: bool,
    /// `[min_x, min_y, min_z, max_x, max_y, max_z]` cutters.
    csg_subtractions: Vec<[f64; 6]>,
    heightmap: Option<Arc<Heightmap>>,
    /// `_holes`: world rectangles `(x0, x1, z0, z1)` another terrain holds.
    pub(crate) holes: Vec<[f64; 4]>,
    /// `_weld_members`, when it touches others.
    pub(crate) weld: Option<Arc<Weld>>,
    /// `_weld_joins`: the edges it shares, `(side, from, to)` with the
    /// sides -x, +x, -z, +z.
    pub(crate) joins: Vec<(u8, f64, f64)>,
    /// `_authored_bounds`: its own chunk bounds while Big World's fill
    /// holds others.
    pub(crate) authored: Option<[i64; 4]>,
    /// Its colours, textures and grass.
    pub look: Arc<look::Look>,
    features: Features,
}

impl Terrain {
    /// `Terrain.from_dict(data)`.
    pub fn from_dict(data: &Map) -> Option<Terrain> {
        let seed = finite_number(data.get("seed"), 42.0, 0.0, MAX_SEED);
        let seed = if seed == seed.trunc() {
            seed as u32
        } else {
            42
        };
        // A biome that is not a string reads as `grassy_hills`; a name that
        // is no preset leaves what a new Terrain starts as
        // (`preset_biome(DEFAULT_BIOME)`).
        let biome_name = data
            .get("biome")
            .and_then(Value::as_str)
            .unwrap_or("grassy_hills");
        let mut biome = Biome::preset(biome_name)
            .or_else(|| Biome::preset("rocky_mountains"))
            .unwrap_or_default();
        if let Some(custom) = data.get("custom_biome").and_then(Value::as_object) {
            biome = Biome::from_dict(custom);
        }
        let chunk_size = finite_number(data.get("chunk_size"), DEFAULT_CHUNK_SIZE, 1.0, 65536.0);
        let mesh_scale = finite_number(
            data.get("mesh_scale"),
            chunk_size / DEFAULT_CHUNK_SIZE,
            1e-3,
            1e3,
        );
        let height_rect = data
            .get("height_rect")
            .and_then(Value::as_array)
            .and_then(|r| {
                if r.len() != 4 {
                    return None;
                }
                let v: Vec<f64> = r
                    .iter()
                    .map(|x| finite_number(Some(x), 0.0, -1e9, 1e9))
                    .collect();
                (v[0] <= v[1] && v[2] <= v[3]).then(|| [v[0], v[1], v[2], v[3]])
            });
        let mut bounds = [
            chunk_index(data.get("min_chunk_x"), -2),
            chunk_index(data.get("max_chunk_x"), 2),
            chunk_index(data.get("min_chunk_z"), -2),
            chunk_index(data.get("max_chunk_z"), 2),
        ];
        let (span_x, span_z) = (bounds[1] - bounds[0] + 1, bounds[3] - bounds[2] + 1);
        if span_x < 1 || span_z < 1 || span_x.saturating_mul(span_z) > MAX_BOUNDED_CHUNKS {
            bounds = [-2, 2, -2, 2];
        }
        let mut sculpt_offsets = HashMap::new();
        for entry in data
            .get("sculpt_offsets")
            .and_then(Value::as_array)
            .map(|a| a.as_slice())
            .unwrap_or(&[])
        {
            let Some([gx, gz, val]) = entry
                .as_array()
                .and_then(|e| <&[Value; 3]>::try_from(e.as_slice()).ok())
            else {
                continue;
            };
            // `int(gx), int(gz), float(val)`: numbers only (a string would
            // parse in Python; a map never saves one).
            let (Some(gx), Some(gz), Some(val)) =
                (number(Some(gx)), number(Some(gz)), number(Some(val)))
            else {
                continue;
            };
            if !gx.is_finite() || !gz.is_finite() {
                continue;
            }
            let key = (gx.trunc() as i64, gz.trunc() as i64);
            if val.is_finite() && key.0.abs() < MAX_SCULPT_CELL && key.1.abs() < MAX_SCULPT_CELL {
                sculpt_offsets.insert(key, val);
            }
        }
        // Tiles, over the legacy triples (`update`): every finite cell.
        for entry in data
            .get("sculpt_tiles")
            .and_then(Value::as_array)
            .map(|a| a.as_slice())
            .unwrap_or(&[])
        {
            for (gx, gz, val) in sculpt::decode_tile(entry).unwrap_or_default() {
                if val.is_finite() {
                    sculpt_offsets.insert((gx, gz), val);
                }
            }
        }
        let mut csg_subtractions = Vec::new();
        for cut in data
            .get("csg_subtractions")
            .and_then(Value::as_array)
            .map(|a| a.as_slice())
            .unwrap_or(&[])
        {
            let Some(values) = cut.as_array() else {
                continue;
            };
            let v: Vec<f64> = values.iter().filter_map(|x| number(Some(x))).collect();
            if values.len() != 6 || v.len() != 6 || !v.iter().all(|x| x.is_finite()) {
                continue;
            }
            let lo = [v[0].min(v[3]), v[1].min(v[4]), v[2].min(v[5])];
            let hi = [v[0].max(v[3]), v[1].max(v[4]), v[2].max(v[5])];
            if (0..3).all(|k| hi[k] - lo[k] > 1e-6) {
                csg_subtractions.push([lo[0], lo[1], lo[2], hi[0], hi[1], hi[2]]);
            }
        }
        let heightmap = match data.get("heightmap_blob") {
            None => None,
            Some(blob) => {
                let strength = finite_number(data.get("heightmap_strength"), 100.0, -1e7, 1e7);
                let replace =
                    matches!(data.get("heightmap_blend"), Some(Value::Str(b)) if b == "replace");
                Heightmap::decode(blob, strength, replace)
                    .ok()?
                    .map(Arc::new)
            }
        };
        let id = match data.get("id") {
            Some(Value::Str(s)) if (1..=64).contains(&s.chars().count()) => s.clone(),
            _ => String::new(),
        };
        let sculpt_dense = dense_sculpt(&sculpt_offsets);
        Some(Terrain {
            id,
            enabled: flag(data.get("enabled"), true),
            solid: flag(data.get("solid"), true),
            stacked: flag(data.get("stacked"), false),
            seed,
            biome,
            chunk_size,
            mesh_scale,
            offset_x: finite_number(data.get("offset_x"), 0.0, -1e7, 1e7),
            offset_y: finite_number(data.get("offset_y"), 0.0, -1e7, 1e7),
            offset_z: finite_number(data.get("offset_z"), 0.0, -1e7, 1e7),
            height_rect,
            height_gain: finite_number(data.get("height_gain"), 1.0, 1e-3, 1e3),
            height_bias: finite_number(data.get("height_bias"), 0.0, -1e7, 1e7),
            blend_width: finite_number(data.get("blend_width"), 2.0, 0.25, 8.0),
            min_chunk_x: bounds[0],
            max_chunk_x: bounds[1],
            min_chunk_z: bounds[2],
            max_chunk_z: bounds[3],
            shape: Shape::from_appearance(data.get("appearance")),
            sculpt_grid_resolution: finite_number(
                data.get("sculpt_grid_resolution"),
                4.0,
                0.05,
                4096.0,
            ),
            sculpt_offsets: Arc::new(sculpt_offsets),
            sculpt_dense,
            csg_subtractions,
            heightmap,
            holes: Vec::new(),
            weld: None,
            joins: Vec::new(),
            authored: None,
            look: Arc::new(look::Look::from_dict(data)),
            features: Features::new(seed),
        })
    }

    /// The heightmap image's width and height.
    pub fn heightmap_size(&self) -> Option<[usize; 2]> {
        self.heightmap.as_ref().map(|h| [h.w, h.h])
    }

    /// The sculpt itself.
    pub fn sculpt_cells(&self) -> &Arc<sculpt::Cells> {
        &self.sculpt_offsets
    }

    /// This terrain with other sculpt.
    pub(crate) fn with_cells(&self, cells: sculpt::Cells) -> Terrain {
        let mut t = self.clone();
        t.sculpt_dense = dense_sculpt(&cells);
        t.sculpt_offsets = Arc::new(cells);
        t
    }

    /// `set_world_extent(min_wx, min_wz, max_wx, max_wz)`: the bounds that
    /// cover a world rectangle (its max edge exclusive).
    pub fn set_world_extent(&mut self, min_wx: f64, min_wz: f64, max_wx: f64, max_wz: f64) {
        let cs = self.chunk_size;
        let min_cx = ((min_wx - self.offset_x) / cs).floor() as i64;
        let min_cz = ((min_wz - self.offset_z) / cs).floor() as i64;
        let max_cx = min_cx.max(((max_wx - self.offset_x) / cs).ceil() as i64 - 1);
        let max_cz = min_cz.max(((max_wz - self.offset_z) / cs).ceil() as i64 - 1);
        self.authored.get_or_insert([
            self.min_chunk_x,
            self.max_chunk_x,
            self.min_chunk_z,
            self.max_chunk_z,
        ]);
        self.min_chunk_x = min_cx;
        self.max_chunk_x = max_cx;
        self.min_chunk_z = min_cz;
        self.max_chunk_z = max_cz;
    }

    /// `_sample_sculpt_scalar(world_x, world_z)`.
    fn sample_sculpt(&self, world_x: f64, world_z: f64) -> f64 {
        if self.sculpt_offsets.is_empty() {
            return 0.0;
        }
        let res = self.sculpt_grid_resolution;
        let (gx_f, gz_f) = (world_x / res, world_z / res);
        let (gx0, gz0) = (gx_f.floor(), gz_f.floor());
        let (fx, fz) = (gx_f - gx0, gz_f - gz0);
        let (gx0, gz0) = (gx0 as i64, gz0 as i64);
        let at = |x: i64, z: i64| self.sculpt_offsets.get(&(x, z)).copied().unwrap_or(0.0);
        let (h00, h10) = (at(gx0, gz0), at(gx0 + 1, gz0));
        let (h01, h11) = (at(gx0, gz0 + 1), at(gx0 + 1, gz0 + 1));
        let top = h00 + fx * (h10 - h00);
        let bot = h01 + fx * (h11 - h01);
        top + fz * (bot - top)
    }

    /// `get_terrain_bounds()` as `(x0, x1, z0, z1)`.
    pub fn rect(&self) -> [f64; 4] {
        let cs = self.chunk_size;
        [
            self.min_chunk_x as f64 * cs + self.offset_x,
            (self.max_chunk_x + 1) as f64 * cs + self.offset_x,
            self.min_chunk_z as f64 * cs + self.offset_z,
            (self.max_chunk_z + 1) as f64 * cs + self.offset_z,
        ]
    }

    /// `_in_holes(x, z)`: inside a hole (its edge is this terrain's).
    pub(crate) fn in_holes(&self, x: f64, z: f64) -> bool {
        self.holes
            .iter()
            .any(|h| x > h[0] && x < h[1] && z > h[2] && z < h[3])
    }

    /// Whether it has any sculpt.
    pub fn has_sculpt(&self) -> bool {
        !self.sculpt_offsets.is_empty()
    }

    /// `_heightmap_bounds()`: the rectangle a heightmap is stretched over.
    fn heightmap_rect(&self) -> [f64; 4] {
        self.height_rect.unwrap_or_else(|| self.rect())
    }

    /// `_terrace_step_world()`.
    pub fn terrace_step(&self) -> f64 {
        self.shape.step * self.mesh_scale
    }

    /// `_block_centre(x, z)` / `block_cell_centres`.
    fn block_centre(&self, x: f64, z: f64) -> (f64, f64) {
        style::block_centre(
            x,
            z,
            self.shape.block_size * self.mesh_scale,
            self.offset_x,
            self.offset_z,
        )
    }

    /// `terrace_heights(h, ...)` with this terrain's step, ramp and mode.
    fn terrace(&self, h: f64) -> f64 {
        style::terrace(h, self.terrace_step(), self.shape.ramp, self.shape.mode)
    }

    /// `_get_raw_height_scalar(world_x, world_z)`: the surface before any
    /// terracing (the scalar query's arithmetic, `float64` unless a
    /// `float32` heightmap's sample makes it `float32`).
    pub fn height_scalar(&self, world_x: f64, world_z: f64) -> f64 {
        let (surface_x, surface_z) = match self.height_rect {
            None => (world_x, world_z),
            Some(r) => (
                py_min(py_max(world_x, r[0]), r[1]),
                py_min(py_max(world_z, r[2]), r[3]),
            ),
        };
        let x = (surface_x - self.offset_x) / self.mesh_scale;
        let z = (surface_z - self.offset_z) / self.mesh_scale;
        let b = &self.biome;
        let mut height = self.features.rolling_hills(x, z, b.hills_scale);
        height *= b.hills_intensity;
        if b.mountains_enabled {
            let m = self
                .features
                .mountains(x, z, b.mountains_scale, b.mountains_sharpness);
            height += m * b.mountains_intensity;
        }
        if b.valleys_enabled {
            height += self
                .features
                .valleys(x, z, b.valleys_scale, b.valleys_depth);
        }
        if b.plateaus_enabled {
            let p = self
                .features
                .plateaus(x, z, b.plateaus_scale, b.plateaus_flatness);
            height += p * b.plateaus_intensity;
        }
        height = (height + 1.0) * 0.5;
        height = py_max(0.0, py_min(1.0, height));
        let mut base = b.base_height + height * b.height_scale + self.offset_y;
        // `_sample_heightmap_scalar`: a Python `0.0` without one (or off
        // it), else a NumPy scalar of the heightmap's type.
        let sample = match &self.heightmap {
            None => Sample::F64(0.0),
            Some(hm) => hm.sample_scalar(
                surface_x,
                surface_z,
                base,
                self.heightmap_rect(),
                b.base_height,
                self.offset_y,
            ),
        };
        let gained = self.height_gain != 1.0 || self.height_bias != 0.0;
        match sample {
            Sample::F64(v) => {
                base += v;
                base += self.sample_sculpt(world_x, world_z);
                base *= self.mesh_scale;
                if gained {
                    base = self.height_bias + base * self.height_gain;
                }
            }
            Sample::F32(v) => {
                // `base` is a NumPy float32 from here on.
                let mut b32 = base as f32 + v;
                b32 = b32 + self.sample_sculpt(world_x, world_z) as f32;
                b32 = b32 * self.mesh_scale as f32;
                if gained {
                    b32 = self.height_bias as f32 + b32 * self.height_gain as f32;
                }
                base = b32 as f64;
            }
        }
        if let Some(weld) = &self.weld {
            base = weld.merge(world_x as f32, world_z as f32, base as f32) as f64;
        }
        // `_apply_csg_subtractions_scalar`.
        for c in &self.csg_subtractions {
            if c[0] <= world_x
                && world_x <= c[3]
                && c[2] <= world_z
                && world_z <= c[5]
                && c[1] < base
                && base < c[4]
            {
                base = py_min(base, c[1]);
            }
        }
        base
    }

    /// `_get_height_scalar(world_x, world_z)`: the surface including any
    /// terracing (what collision sees where no chunk is built).
    pub fn height_function(&self, world_x: f64, world_z: f64) -> f64 {
        match self.shape.mode {
            TerraceMode::None => self.height_scalar(world_x, world_z),
            TerraceMode::Blocks => {
                let (x, z) = self.block_centre(world_x, world_z);
                self.terrace(self.height_scalar(x, z))
            }
            _ => self.terrace(self.height_scalar(world_x, world_z)),
        }
    }

    /// `_sample_sculpt_batch` for one `float32` point.
    fn sample_sculpt_f32(&self, world_x: f32, world_z: f32) -> f32 {
        if self.sculpt_offsets.is_empty() {
            return 0.0;
        }
        let res = self.sculpt_grid_resolution as f32;
        let (gx_f, gz_f) = (world_x / res, world_z / res);
        // `np.floor(...).astype(np.int32)`; `float32 - int32` is float64.
        let (gx0, gz0) = (gx_f.floor() as i32, gz_f.floor() as i32);
        let fx = gx_f as f64 - gx0 as f64;
        let fz = gz_f as f64 - gz0 as f64;
        let key = |dx: i32, dz: i32| (gx0 as i64 + dx as i64, gz0 as i64 + dz as i64);
        if self.sculpt_dense {
            // The packed grid: offsets as float32, their differences too.
            let at = |dx, dz| {
                self.sculpt_offsets
                    .get(&key(dx, dz))
                    .map_or(0.0, |v| *v as f32)
            };
            let (h00, h10, h01, h11) = (at(0, 0), at(1, 0), at(0, 1), at(1, 1));
            let top = h00 as f64 + fx * (h10 - h00) as f64;
            let bot = h01 as f64 + fx * (h11 - h01) as f64;
            return (top + fz * (bot - top)) as f32;
        }
        // The per-point loop over the dict (Python floats).
        let at = |dx, dz| {
            self.sculpt_offsets
                .get(&key(dx, dz))
                .copied()
                .unwrap_or(0.0)
        };
        let (h00, h10, h01, h11) = (at(0, 0), at(1, 0), at(0, 1), at(1, 1));
        let top = h00 + fx * (h10 - h00);
        let bot = h01 + fx * (h11 - h01);
        (top + fz * (bot - top)) as f32
    }

    /// `_surface_heights_batch(x, z, sculpt)` for one `float32` point: the
    /// terrain's own surface (generator, heightmap, sculpt unless asked
    /// not to, scale) -- no weld, no cutters.
    pub fn surface_f32(&self, world_x: f32, world_z: f32, sculpt: bool) -> f32 {
        let (surface_x, surface_z) = match self.height_rect {
            None => (world_x, world_z),
            Some(r) => (
                np_clip_f32(world_x, r[0] as f32, r[1] as f32),
                np_clip_f32(world_z, r[2] as f32, r[3] as f32),
            ),
        };
        let (ox, oz, ms) = (
            self.offset_x as f32,
            self.offset_z as f32,
            self.mesh_scale as f32,
        );
        let x = (surface_x - ox) / ms;
        let z = (surface_z - oz) / ms;
        let b = &self.biome;
        let mut height = self.features.rolling_hills_f32(x, z, b.hills_scale);
        height = height * b.hills_intensity as f32;
        if b.mountains_enabled {
            let m = self
                .features
                .mountains_f32(x, z, b.mountains_scale, b.mountains_sharpness);
            height = height + m * b.mountains_intensity as f32;
        }
        if b.valleys_enabled {
            height = height
                + self
                    .features
                    .valleys_f32(x, z, b.valleys_scale, b.valleys_depth);
        }
        if b.plateaus_enabled {
            let p = self
                .features
                .plateaus_f32(x, z, b.plateaus_scale, b.plateaus_flatness);
            height = height + p * b.plateaus_intensity as f32;
        }
        height = (height + 1.0) * 0.5;
        height = np_clip_f32(height, 0.0, 1.0);
        let mut result =
            b.base_height as f32 + height * b.height_scale as f32 + self.offset_y as f32;
        // `_sample_heightmap_batch`: float32 zeros without one (which still
        // make a -0.0 +0.0).
        let hm = match &self.heightmap {
            None => 0.0,
            Some(hm) => hm.sample_f32(
                surface_x,
                surface_z,
                result,
                self.heightmap_rect(),
                b.base_height,
                self.offset_y,
            ),
        };
        result = result + hm;
        if sculpt {
            result = result + self.sample_sculpt_f32(world_x, world_z);
        }
        result = result * ms;
        if self.height_gain != 1.0 || self.height_bias != 0.0 {
            result = self.height_bias as f32 + result * self.height_gain as f32;
        }
        result
    }

    /// `_sculpt_heights_batch(x, z)` for one point: the sculpt's part of
    /// the surface, in world units.
    pub(crate) fn sculpt_part_f32(&self, world_x: f32, world_z: f32) -> f64 {
        let out = self.sample_sculpt_f32(world_x, world_z) as f64 * self.mesh_scale;
        if self.height_gain != 1.0 {
            out * self.height_gain
        } else {
            out
        }
    }

    /// `_apply_csg_subtractions_batch` for one point.
    fn cut_f32(&self, world_x: f32, world_z: f32, mut result: f32) -> f32 {
        for c in &self.csg_subtractions {
            let c = c.map(|v| v as f32);
            if world_x >= c[0]
                && world_x <= c[3]
                && world_z >= c[2]
                && world_z <= c[5]
                && result > c[1]
                && result < c[4]
            {
                // `np.minimum(result, np.float32(min_y))`.
                result = if result < c[1] || result.is_nan() {
                    result
                } else {
                    c[1]
                };
            }
        }
        result
    }

    /// `_get_raw_heights_batch(x, z)` for one point already cast to
    /// `float32`: the surface, merged with the terrains it is welded to,
    /// cut by its cutters.
    pub fn height_f32(&self, world_x: f32, world_z: f32) -> f32 {
        let mut result = self.surface_f32(world_x, world_z, true);
        if let Some(weld) = &self.weld {
            result = weld.merge(world_x, world_z, result);
        }
        self.cut_f32(world_x, world_z, result)
    }

    /// `_get_heights_batch(x, z)` for one `float32` point: the raw heights
    /// terraced (`blocks`: read at the block's centre).
    pub fn heights_f32(&self, world_x: f32, world_z: f32) -> f32 {
        match self.shape.mode {
            TerraceMode::None => self.height_f32(world_x, world_z),
            TerraceMode::Blocks => {
                let (cx, cz) = self.block_centre(world_x as f64, world_z as f64);
                self.terrace(self.height_f32(cx as f32, cz as f32) as f64) as f32
            }
            _ => self.terrace(self.height_f32(world_x, world_z) as f64) as f32,
        }
    }

    /// Whether `(x, z)` is on this terrain: on, inside its bounds (edges
    /// included), not in a hole.
    fn holds(&self, x: f64, z: f64) -> bool {
        if !self.enabled {
            return false;
        }
        let r = self.rect();
        let outside = x < r[0] || x > r[1] || z < r[2] || z > r[3];
        !outside && !self.in_holes(x, z)
    }

    /// One point of `get_heights_at_safe(world_x, world_z)` (the batch
    /// query): NaN off the terrain; on it, no chunk being built here,
    /// [`heights_f32`](Self::heights_f32) of the point (a block's centre for
    /// `blocks`) cast to `float32`, as `float64`.
    pub fn height_in_batch(&self, world_x: f64, world_z: f64) -> f64 {
        if !self.holds(world_x, world_z) {
            return f64::NAN;
        }
        let (x, z) = match self.shape.mode {
            TerraceMode::Blocks => self.block_centre(world_x, world_z),
            _ => (world_x, world_z),
        };
        self.heights_f32(x as f32, z as f32) as f64
    }

    /// `get_height_at_safe(world_x, world_z)`.
    pub fn height_at_safe(&self, world_x: f64, world_z: f64) -> Option<f64> {
        if !self.holds(world_x, world_z) {
            return None;
        }
        // `get_height_at`: a block reads its centre (no chunk built: the
        // height function, which takes the centre again).
        let (x, z) = match self.shape.mode {
            TerraceMode::Blocks => self.block_centre(world_x, world_z),
            _ => (world_x, world_z),
        };
        Some(self.height_function(x, z))
    }

    /// The low end of `_layer_height_range()` of this terrain on its own
    /// (`own_height_range`): the least raw height (no weld) on a 48 x 48
    /// `linspace` grid over its bounds; NaN if any is.
    pub fn layer_low(&self) -> f64 {
        let r = self.rect();
        let (xs, zs) = (linspace48(r[0], r[1]), linspace48(r[2], r[3]));
        let mut low = f32::INFINITY;
        for &x in &xs {
            for &z in &zs {
                let (x, z) = (x as f32, z as f32);
                let h = self.cut_f32(x, z, self.surface_f32(x, z, true));
                if h.is_nan() {
                    return f64::NAN;
                }
                if h < low {
                    low = h;
                }
            }
        }
        low as f64
    }
}

/// `np.linspace(start, stop, 48)`.
fn linspace48(start: f64, stop: f64) -> [f64; 48] {
    let div = 47.0;
    let delta = stop - start;
    let step = delta / div;
    let mut out = [0.0; 48];
    for (i, v) in out.iter_mut().enumerate() {
        let y = i as f64;
        *v = if step == 0.0 {
            y / div * delta
        } else {
            y * step
        } + start;
    }
    out[47] = stop;
    out
}

impl fio_physics::Terrain for Terrain {
    fn is_solid(&self) -> bool {
        self.enabled && self.solid
    }

    fn height_at(&self, x: f64, z: f64) -> Option<f64> {
        self.height_at_safe(x, z)
    }

    fn height_in_batch(&self, x: f64, z: f64) -> f64 {
        Terrain::height_in_batch(self, x, z)
    }
}

/// `Terrain.MAX_DENSE_SCULPT_CELLS`.
const MAX_DENSE_SCULPT_CELLS: i64 = 16 * 1024 * 1024;

/// Whether `_dense_sculpt` packs `offsets` into a grid: their bounding box
/// has at most [`MAX_DENSE_SCULPT_CELLS`] cells.
fn dense_sculpt(offsets: &HashMap<(i64, i64), f64>) -> bool {
    let mut it = offsets.keys();
    let Some(&(x, z)) = it.next() else {
        return false;
    };
    let (mut lo, mut hi) = ((x, z), (x, z));
    for &(x, z) in it {
        lo = (lo.0.min(x), lo.1.min(z));
        hi = (hi.0.max(x), hi.1.max(z));
    }
    let (w, h) = ((hi.0 - lo.0 + 1) as i128, (hi.1 - lo.1 + 1) as i128);
    w * h <= MAX_DENSE_SCULPT_CELLS as i128
}

/// NumPy's `float32` `np.power` on an AVX-512 machine: Intel SVML's
/// `__svml_powf16` (`svml_z0_pow_s_la.s`, BSD-3-Clause, shipped in NumPy),
/// its arithmetic emulated lane by lane.
mod svml {
    use fio_math::det;
    /// `log2` of the reciprocal table: high parts, then low parts.
    const LOG_HI: [u32; 32] = [
        0x00000000, 0xbd35d000, 0xbdb32000, 0xbe046400, 0xbe2e0000, 0xbe567c00, 0xbe7de000,
        0xbe922000, 0xbea4d400, 0xbeb71200, 0xbec8de00, 0xbeda4000, 0xbeeb3a00, 0xbefbd400,
        0xbf060800, 0xbf0dfa00, 0x3ed48000, 0x3ec54400, 0x3eb65800, 0x3ea7b800, 0x3e996000,
        0x3e8b4e00, 0x3e7b0000, 0x3e5fe400, 0x3e454400, 0x3e2b2000, 0x3e116c00, 0x3df05800,
        0x3dbeb000, 0x3d8dd800, 0x3d3ba000, 0x3cba2000,
    ];
    const LOG_LO: [u32; 32] = [
        0x00000000, 0xb6d3758f, 0x3510536f, 0x369dcc96, 0xb651cfdf, 0x3687492c, 0xb635c813,
        0xb5f561c1, 0x35f6865d, 0x36f19318, 0x35aedc1d, 0x36a0463c, 0xb69f0197, 0xb5ad1961,
        0xb6201ac7, 0x36ee16a3, 0xb5d1cfdf, 0x36c055fe, 0x3676865d, 0xb589a627, 0xb48e4789,
        0x33a6c7e3, 0xb69d5be7, 0xb642c000, 0x364055fe, 0xb68f5801, 0x36b70aad, 0x35d74798,
        0x3492d9f7, 0x364a9801, 0xb6566c4d, 0xb48bcf06,
    ];
    /// `2^(j/16)`.
    const EXP2: [u32; 16] = [
        0x3f800000, 0x3f85aac3, 0x3f8b95c2, 0x3f91c3d3, 0x3f9837f0, 0x3f9ef532, 0x3fa5fed7,
        0x3fad583f, 0x3fb504f3, 0x3fbd08a4, 0x3fc5672a, 0x3fce248c, 0x3fd744fd, 0x3fe0ccdf,
        0x3feac0c7, 0x3ff5257d,
    ];

    #[inline]
    fn f(bits: u32) -> f32 {
        f32::from_bits(bits)
    }

    /// `(s, e)` with `s + e == a + b` exactly (Knuth's two-sum).
    #[inline]
    fn two_sum(a: f64, b: f64) -> (f64, f64) {
        let s = a + b;
        let bb = s - a;
        (s, (a - (s - bb)) + (b - bb))
    }

    /// The exact value `s + e` (`s` nearest it in `f64`) rounded to `f32`
    /// toward zero, or (`zero` false) down.
    fn round_directed(s: f64, e: f64, zero: bool) -> f32 {
        let r = s as f32;
        let d = s - r as f64;
        let (below, above) = if d != 0.0 {
            (d < 0.0, d > 0.0)
        } else {
            (e < 0.0, e > 0.0)
        };
        if !below && !above {
            return r;
        }
        let toward_zero = |r: f32| f32::from_bits(r.to_bits() - 1);
        if zero {
            if (r > 0.0 && below) || (r < 0.0 && above) {
                toward_zero(r)
            } else {
                r
            }
        } else if below {
            if r > 0.0 {
                toward_zero(r)
            } else if r == 0.0 {
                -f32::from_bits(1)
            } else {
                f32::from_bits(r.to_bits() + 1)
            }
        } else {
            r
        }
    }

    /// `vmulps {rz-sae}`.
    #[inline]
    fn mul_rz(a: f32, b: f32) -> f32 {
        round_directed(a as f64 * b as f64, 0.0, true)
    }
    /// `vfmadd {rz-sae}`: `a * b + c`.
    #[inline]
    fn fma_rz(a: f32, b: f32, c: f32) -> f32 {
        let (s, e) = two_sum(a as f64 * b as f64, c as f64);
        round_directed(s, e, true)
    }
    /// `vaddps {rz-sae}` / `{rd-sae}`.
    #[inline]
    fn add_dir(a: f32, b: f32, zero: bool) -> f32 {
        let (s, e) = two_sum(a as f64, b as f64);
        round_directed(s, e, zero)
    }

    /// `np.power(x, y)` for `float32` `x`, `y` as NumPy computes it on an
    /// AVX-512 machine. The kernel's main path: `log2(x)` from
    /// `getexp`/`getmant`, a 32-entry table indexed by the reciprocal of
    /// the mantissa rounded to 1/32 and a polynomial, in high and low
    /// parts; times `y` rounded toward zero; `2^z` from a 16-entry table, a
    /// polynomial and the exponent. The reciprocal is exact here where the
    /// kernel uses `vrcp14ps`: rounded to 1/32 they agree (checked on every
    /// mantissa). Its rare cases -- `x <= 0`, an infinity or NaN, `|y
    /// log2 x| > 125.5` -- go to a scalar routine in SVML; here the
    /// correctly rounded `float64` power stands in (`0^y` is `0`).
    pub fn svml_powf(x: f32, y: f32) -> f32 {
        let bits = x.to_bits();
        if !(x > 0.0) || !x.is_finite() || !y.is_finite() {
            return det::powf(x as f64, y as f64) as f32;
        }
        // getexp / getmant to [0.5, 1): x = mant * 2^(expon + 1).
        let (expon, mant) = if bits >> 23 == 0 {
            let shift = bits.leading_zeros() - 8;
            let b = bits << shift;
            (-126.0 - shift as f32, f((b & 0x007f_ffff) | 0x3f00_0000))
        } else {
            (
                ((bits >> 23) as i32 - 127) as f32,
                f((bits & 0x007f_ffff) | 0x3f00_0000),
            )
        };
        // The reciprocal to 5 fractional bits; R = rcp * mant - 1 (exact).
        let rcp = ((1.0 / mant) * 32.0).round_ties_even() / 32.0;
        let r = rcp.mul_add(mant, -1.0);
        let e = if rcp < 1.5 { expon + 1.0 } else { expon };
        let idx = ((rcp.to_bits() >> 18) & 31) as usize;
        let (th, tl) = (f(LOG_HI[idx]), f(LOG_LO[idx]));
        let mut p = f(0x3e93c705).mul_add(r, f(0xbeb8b3ed));
        p = p.mul_add(r, f(0x3ef6384f));
        p = p.mul_add(r, f(0xbf38aa3b));
        let poly_low = p.mul_add(r, f(0x32a570cc));
        let th_e = e + th;
        let c1h = f(0x3fb8aa3b);
        let high1 = c1h.mul_add(r, th_e);
        let tl2 = poly_low.mul_add(r, tl);
        let rc_high = high1 - th_e;
        let high = high1 + tl2;
        let rc_low = c1h.mul_add(r, -rc_high);
        // z = y * log2(x), high and low, toward zero.
        let zh = mul_rz(y, high);
        let tlh = high - high1;
        let yh_low = fma_rz(y, high, -zh);
        let tll = (tl2 - tlh) + rc_low;
        let zl = fma_rz(y, tll, yh_low);
        let z = add_dir(zh, zl, true);
        if !(z.abs() <= 125.5) {
            return det::powf(x as f64, y as f64) as f32;
        }
        let zz = z - zh;
        // The shifter: the integer and four fractional bits of z, down.
        let shifted = add_dir(z, f(0x494007f0), false);
        // vreduceps (round down): z less z floored to 1/16, rounded down.
        let floor16 = (z * 16.0).floor() / 16.0;
        let (rs, re) = two_sum(z as f64, -(floor16 as f64));
        let red = round_directed(rs, re, false);
        let rr = f((red + (zl - zz)).to_bits() & 0xbfff_ffff);
        let the = f(EXP2[(shifted.to_bits() & 15) as usize]);
        let scale = f((shifted.to_bits() << 19) & 0x7f80_0000);
        let r_the = rr * the;
        let mut q = f(0x3d6854cb).mul_add(rr, f(0x3e75f16c));
        q = rr.mul_add(q, f(0x3f317222));
        scale * r_the.mul_add(q, the)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn obj(pairs: &[(&str, Value)]) -> Map {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect()
    }

    #[test]
    fn the_permutation_is_a_permutation_and_noise_is_zero_on_the_lattice() {
        let n = PerlinNoise::new(42);
        let mut seen = [false; 256];
        for &p in n.permutation() {
            seen[p as usize] = true;
        }
        assert!(seen.iter().all(|&s| s));
        assert_eq!(n.noise2d(3.0, -7.0), 0.0);
        assert_eq!(n.noise2d(-300.0, 511.0), 0.0);
        let v = n.noise2d(0.37, 12.81);
        assert!(v.abs() <= 2.0 && v != 0.0);
        assert_eq!(n.fbm(0.37, 12.81, 1, 0.5, 2.0), v);
    }

    /// The ground of every map lies where its seed and biome put it: were it
    /// to move, everything built on it would float or be buried.
    #[test]
    fn the_ground_stays_where_it_was() {
        assert_eq!(
            PerlinNoise::new(0).permutation()[..6],
            [158, 83, 170, 101, 150, 200]
        );
        assert_eq!(
            PerlinNoise::new(42).permutation()[..6],
            [228, 6, 79, 206, 117, 185]
        );
        for (biome, seed, want) in [
            ("alpine_forest", 7, 120.955997002),
            ("coastal_cliffs", 8, 50.563543913),
            ("dark_cliffs", 9, 200.683586141),
            ("desert", 10, 56.546588386),
            ("desert_canyon", 11, 111.397789389),
            ("desert_mesas", 12, 88.289507506),
            ("gentle_meadow", 13, 39.937488392),
            ("grassy_hills", 14, 74.580962203),
            ("jagged_peaks", 15, 362.846276208),
            ("low_poly_valley", 16, 125.244827726),
            ("mountains", 17, 307.906949525),
            ("rocky_mountains", 18, 174.858193450),
            ("rolling_highlands", 19, 77.744135354),
        ] {
            let t =
                Terrain::from_dict(&obj(&[("biome", biome.into()), ("seed", Value::Int(seed))]))
                    .unwrap();
            let is = t.height_at_safe(123.0, -345.0).unwrap();
            assert!((is - want).abs() < 1e-6, "{biome}: {is}");
        }
    }

    #[test]
    fn outside_the_bounds_or_switched_off_there_is_no_height() {
        let mut t = Terrain::from_dict(&Map::new()).unwrap();
        // -2..=2 chunks of 256: -512..=768, both edges inclusive.
        assert!(t.height_at_safe(-512.0, 768.0).is_some());
        assert!(t.height_at_safe(-512.1, 0.0).is_none());
        assert!(t.height_at_safe(0.0, 768.1).is_none());
        t.set_world_extent(-1.0e7, -1.0e7, 1.0e7, 1.0e7);
        assert_eq!((t.min_chunk_x, t.max_chunk_x), (-39063, 39062));
        assert!(t.height_at_safe(-512.1, 9.0e6).is_some());
        t.enabled = false;
        assert!(t.height_at_safe(0.0, 0.0).is_none());
        assert!(!fio_physics::Terrain::is_solid(&t));
    }

    #[test]
    fn sculpt_is_bilinear_between_grid_points_and_cutters_lower_the_surface() {
        let flat = obj(&[
            ("hills_intensity", 0.0.into()),
            ("height_scale", 100.0.into()),
        ]);
        let data = obj(&[
            ("custom_biome", Value::Object(flat)),
            ("sculpt_grid_resolution", 4.0.into()),
            (
                "sculpt_offsets",
                Value::Array(vec![Value::Array(vec![
                    Value::Int(1),
                    Value::Int(1),
                    8.0.into(),
                ])]),
            ),
            (
                "csg_subtractions",
                Value::Array(vec![Value::Array(
                    [100.0, 10.0, 100.0, 200.0, 90.0, 200.0]
                        .iter()
                        .map(|&f| f.into())
                        .collect(),
                )]),
            ),
        ]);
        let t = Terrain::from_dict(&data).unwrap();
        // No hills: the surface is base + 0.5 * scale = 50 everywhere.
        assert_eq!(t.height_scalar(-40.0, -40.0), 50.0);
        assert_eq!(t.height_scalar(4.0, 4.0), 58.0);
        assert_eq!(t.height_scalar(2.0, 4.0), 54.0);
        assert_eq!(t.height_scalar(2.0, 2.0), 52.0);
        // Inside the cutter's footprint, with the surface between its
        // faces: down to its bottom.
        assert_eq!(t.height_scalar(150.0, 150.0), 10.0);
        assert_eq!(t.height_scalar(201.0, 150.0), 50.0);
    }

    #[test]
    fn terraces_heightmaps_and_tiles_load() {
        // A blob that is not one: the heightmap is dropped, the terrain kept
        // (`_decode_heightmap_blob`).
        let t = Terrain::from_dict(&obj(&[("heightmap_blob", Value::Str("x".into()))])).unwrap();
        assert!(t.heightmap.is_none());
        // A damaged tile is skipped.
        let t = Terrain::from_dict(&obj(&[(
            "sculpt_tiles",
            Value::Array(vec![Value::Object(Map::new())]),
        )]))
        .unwrap();
        assert!(!t.has_sculpt());
        let t = Terrain::from_dict(&obj(&[(
            "appearance",
            Value::Object(obj(&[("terrace_mode", "blocks".into())])),
        )]))
        .unwrap();
        assert_eq!(t.shape.mode, TerraceMode::Blocks);
        // Blocks: flat across a block, at a whole step.
        let (h0, h1) = (t.height_at_safe(1.0, 1.0), t.height_at_safe(15.0, 15.0));
        assert_eq!(h0, h1);
        let h = h0.unwrap();
        assert_eq!(h, (h / 12.0).floor() * 12.0);
        assert_eq!(
            t.height_in_batch(3.0, 9.0) as f32,
            t.height_in_batch(14.0, 2.0) as f32
        );
    }

    #[test]
    fn a_big_endian_heightmap_is_read() {
        // `np.save` of `np.ones((2, 2), '>f4')`.
        let mut npy = b"\x93NUMPY\x01\x00".to_vec();
        let header = "{'descr': '>f4', 'fortran_order': False, 'shape': (2, 2), }";
        let mut header = header.to_string();
        while (10 + header.len() + 1) % 64 != 0 {
            header.push(' ');
        }
        header.push('\n');
        npy.extend_from_slice(&(header.len() as u16).to_le_bytes());
        npy.extend_from_slice(header.as_bytes());
        npy.extend_from_slice(&[1f32.to_be_bytes(); 4].concat());
        let blob = base64(&npy);
        let t = Terrain::from_dict(&obj(&[("heightmap_blob", Value::Str(blob))])).unwrap();
        let flat = Terrain::from_dict(&obj(&[])).unwrap();
        let (x, z) = (t.offset_x + 3.0, t.offset_z + 3.0);
        assert_ne!(t.height_at_safe(x, z), flat.height_at_safe(x, z));
    }

    fn base64(bytes: &[u8]) -> String {
        const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::new();
        for c in bytes.chunks(3) {
            let n = (c[0] as u32) << 16
                | (*c.get(1).unwrap_or(&0) as u32) << 8
                | *c.get(2).unwrap_or(&0) as u32;
            for i in 0..4 {
                if i <= c.len() {
                    out.push(A[(n >> (18 - 6 * i) & 63) as usize] as char);
                } else {
                    out.push('=');
                }
            }
        }
        out
    }
}
