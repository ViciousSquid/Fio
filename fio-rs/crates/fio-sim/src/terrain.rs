//! The map's procedural terrain as collision sees it: the height function.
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
//! # Not ported
//!
//! * The built surface (`TerrainTable.height_at`): where a renderer has
//!   built a chunk Python answers from that chunk's float32 height grid,
//!   interpolated over its triangles at the chunk's level of detail. A
//!   head-less session (the trace oracle) never builds a chunk, so every
//!   query there is the height function, which is what this is.
//! * A heightmap overlay (`heightmap_blob`), terracing
//!   (`appearance.terrace_mode` other than `none`), sculpt saved as tiles
//!   (`sculpt_tiles`), several terrains welded (`engine/terrain_set.py`:
//!   `additional_terrains`, holes). [`Terrain::from_level`] returns `None`
//!   for a terrain that uses any of them, rather than a wrong height.
//! * Rendering, grass, paint, streaming of chunks, editing.

use std::collections::HashMap;

use fio_json::{Map, Value};
use fio_world::World;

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
        let mask = mask.powf(1.5);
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
        let valley = valley.powf(3.0);
        -valley * depth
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
    pub enabled: bool,
    pub solid: bool,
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
    pub min_chunk_x: i64,
    pub max_chunk_x: i64,
    pub min_chunk_z: i64,
    pub max_chunk_z: i64,
    pub sculpt_grid_resolution: f64,
    sculpt_offsets: HashMap<(i64, i64), f64>,
    /// `[min_x, min_y, min_z, max_x, max_y, max_z]` cutters.
    csg_subtractions: Vec<[f64; 6]>,
    features: Features,
}

impl Terrain {
    /// The terrain of `world` (`terrain_data`), or `None`: the map has
    /// none, or it uses something this port does not reproduce (see the
    /// module docs) and no height is better than a wrong one.
    pub fn from_level(world: &World) -> Option<Terrain> {
        if world
            .level_value("additional_terrains")
            .is_some_and(|v| v.as_array().is_some_and(|a| !a.is_empty()))
        {
            return None;
        }
        let data = world.level_value("terrain_data")?.as_object()?;
        Terrain::from_dict(data)
    }

    /// `Terrain.from_dict(data)`.
    pub fn from_dict(data: &Map) -> Option<Terrain> {
        if data.contains_key("heightmap_blob") {
            return None;
        }
        if data
            .get("sculpt_tiles")
            .and_then(Value::as_array)
            .is_some_and(|a| !a.is_empty())
        {
            return None;
        }
        let terrace = data
            .get("appearance")
            .and_then(Value::as_object)
            .and_then(|a| a.get("terrace_mode"))
            .and_then(Value::as_str)
            .unwrap_or("none");
        if terrace == "steps" || terrace == "blocks" || (terrace != "none" && terrace != "") {
            return None;
        }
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
        Some(Terrain {
            enabled: flag(data.get("enabled"), true),
            solid: flag(data.get("solid"), true),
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
            min_chunk_x: bounds[0],
            max_chunk_x: bounds[1],
            min_chunk_z: bounds[2],
            max_chunk_z: bounds[3],
            sculpt_grid_resolution: finite_number(
                data.get("sculpt_grid_resolution"),
                4.0,
                0.05,
                4096.0,
            ),
            sculpt_offsets,
            csg_subtractions,
            features: Features::new(seed),
        })
    }

    /// `set_world_extent(min_wx, min_wz, max_wx, max_wz)`: the bounds that
    /// cover a world rectangle (its max edge exclusive).
    pub fn set_world_extent(&mut self, min_wx: f64, min_wz: f64, max_wx: f64, max_wz: f64) {
        let cs = self.chunk_size;
        let min_cx = ((min_wx - self.offset_x) / cs).floor() as i64;
        let min_cz = ((min_wz - self.offset_z) / cs).floor() as i64;
        let max_cx = min_cx.max(((max_wx - self.offset_x) / cs).ceil() as i64 - 1);
        let max_cz = min_cz.max(((max_wz - self.offset_z) / cs).ceil() as i64 - 1);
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

    /// `_get_raw_height_scalar(world_x, world_z)` (which, untraced, is
    /// `_get_height_scalar`).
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
        // `_sample_heightmap_scalar`: no heightmap, 0.0.
        base += 0.0;
        base += self.sample_sculpt(world_x, world_z);
        base *= self.mesh_scale;
        if self.height_gain != 1.0 || self.height_bias != 0.0 {
            base = self.height_bias + base * self.height_gain;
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

    /// `get_height_at_safe(world_x, world_z)`.
    pub fn height_at_safe(&self, world_x: f64, world_z: f64) -> Option<f64> {
        if !self.enabled {
            return None;
        }
        let cs = self.chunk_size;
        let min_world_x = self.min_chunk_x as f64 * cs + self.offset_x;
        let max_world_x = (self.max_chunk_x + 1) as f64 * cs + self.offset_x;
        let min_world_z = self.min_chunk_z as f64 * cs + self.offset_z;
        let max_world_z = (self.max_chunk_z + 1) as f64 * cs + self.offset_z;
        if world_x < min_world_x
            || world_x > max_world_x
            || world_z < min_world_z
            || world_z > max_world_z
        {
            return None;
        }
        Some(self.height_scalar(world_x, world_z))
    }
}

impl fio_physics::Terrain for Terrain {
    fn is_solid(&self) -> bool {
        self.enabled && self.solid
    }

    fn height_at(&self, x: f64, z: f64) -> Option<f64> {
        self.height_at_safe(x, z)
    }
}

#[cfg(test)]
mod tests {
    //! The values are held against Python bit for bit in
    //! `tests/terrain_fixtures.rs`; these are the port's own invariants.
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
    fn a_terrain_this_port_cannot_answer_for_is_not_loaded() {
        for (key, value) in [
            ("heightmap_blob", Value::Str("x".into())),
            (
                "sculpt_tiles",
                Value::Array(vec![Value::Object(Map::new())]),
            ),
            (
                "appearance",
                Value::Object(obj(&[("terrace_mode", "blocks".into())])),
            ),
        ] {
            assert!(Terrain::from_dict(&obj(&[(key, value)])).is_none(), "{key}");
        }
        let plain = obj(&[(
            "appearance",
            Value::Object(obj(&[("terrace_mode", "none".into())])),
        )]);
        assert!(Terrain::from_dict(&plain).is_some());
    }
}
