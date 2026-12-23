//! What a terrain looks like: `engine/terrain_style.py`'s
//! `TerrainAppearance` (every option that is not Shape, sanitized), the
//! biome's colours and texture layers, grass, and the numbers the shaders
//! are handed (`shader_uniforms`, `Terrain.gradient_uniforms`).

use fio_format::pycompat::py_float;
use fio_json::{Map, Value};

use super::{finite_number, flag, number};

pub type Rgb = [f64; 3];

/// `Terrain.MAX_GRADIENT_STOPS`.
pub const MAX_GRADIENT_STOPS: usize = 32;
/// `terrain_style.MAX_PALETTE`.
pub const MAX_PALETTE: usize = 8;
/// `Terrain.TILING_SCALE`: world units a repeat of the ground's textures.
pub const TILING_SCALE: f64 = 64.0;

/// `COLOR_MODES`, in the shader's numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum ColorMode {
    Natural = 0,
    Palette = 1,
    Bands = 2,
}

/// `TerrainAppearance` without its Shape fields (`style::Shape`).
#[derive(Clone, Debug, PartialEq)]
pub struct Appearance {
    /// Blocks: solid sides at the terrain's edge.
    pub skirt: bool,
    /// Smooth terrain: cliff walls of rock strata at its edge.
    pub strata: bool,
    /// Blocks: the same rock down its sides, laid in blocks (Rust-only; off
    /// unless asked for, as `strata` is on in every Blocks map).
    pub strata_blocks: bool,
    pub strata_layers: i64,
    pub color_mode: ColorMode,
    /// `palette_colors()`: 2 to 8 colours.
    pub palette: Vec<Rgb>,
    pub band_height: f64,
    pub layer_heights: Option<[f64; 3]>,
    pub layer_blend: f64,
    pub slope_rock: f64,
    pub contour_lines: f64,
    pub contour_width: f64,
    pub grid_lines: f64,
    pub grid_size: f64,
    pub cell_variation: f64,
    pub wall_color: Rgb,
    pub wall_amount: f64,
    pub wall_stripes: f64,
    pub speckle_color: Rgb,
    pub speckle_amount: f64,
    pub patch_color: Rgb,
    pub patch_amount: f64,
    pub smooth_shading: bool,
    pub light_steps: i64,
    pub dither_levels: i64,
    pub fixed_lighting: bool,
}

/// `Terrain`'s grass settings.
#[derive(Clone, Debug, PartialEq)]
pub struct Grass {
    pub enabled: bool,
    pub density: f64,
    pub height: f64,
    pub color: Rgb,
    /// The blade colour was chosen (else blades take their ground's).
    pub color_custom: bool,
    pub tip_color: Option<Rgb>,
    pub height_range: Option<[f64; 2]>,
}

/// Everything about a terrain that changes its pixels and not its surface.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub appearance: Appearance,
    /// `biome.color_gradient`.
    pub gradient: Vec<(f64, Rgb)>,
    /// `_layer_heights()`: the appearance's, else the biome's.
    pub layers: [f64; 3],
    pub use_textures: bool,
    pub flat_mode: bool,
    pub grass: Grass,
}

/// A preset biome's display name, colours and texture layers
/// (`BIOMES[key]`, `BIOME_LAYER_HEIGHTS[key]`).
#[allow(clippy::type_complexity)]
fn preset(key: &str) -> Option<(&'static str, &'static [(f64, Rgb)], [f64; 3])> {
    Some(match key {
        "grassy_hills" => (
            "Grassy Hills",
            &[
                (0.0, [0.2, 0.3, 0.1]),
                (0.4, [0.1, 0.5, 0.2]),
                (0.7, [0.3, 0.3, 0.3]),
                (1.0, [1.0, 1.0, 1.0]),
            ],
            [0.06, 0.7, 1.0],
        ),
        "low_poly_valley" => (
            "Low Poly Valley",
            &[
                (0.0, [0.38, 0.6, 0.25]),
                (0.25, [0.35, 0.55, 0.22]),
                (0.28, [0.55, 0.4, 0.25]),
                (1.0, [0.65, 0.45, 0.3]),
            ],
            [0.05, 0.62, 0.92],
        ),
        "dark_cliffs" => (
            "Dark Cliffs",
            &[
                (0.0, [0.15, 0.15, 0.18]),
                (0.4, [0.25, 0.25, 0.28]),
                (0.7, [0.1, 0.1, 0.12]),
                (0.95, [0.28, 0.35, 0.25]),
            ],
            [0.0, 0.25, 0.9],
        ),
        "desert_canyon" => (
            "Desert Canyon",
            &[
                (0.0, [0.6, 0.4, 0.25]),
                (0.2, [0.6, 0.4, 0.25]),
                (0.21, [0.5, 0.3, 0.15]),
                (0.4, [0.5, 0.3, 0.15]),
                (0.41, [0.7, 0.5, 0.35]),
                (0.6, [0.7, 0.5, 0.35]),
                (0.61, [0.45, 0.25, 0.15]),
                (1.0, [0.45, 0.25, 0.15]),
            ],
            [0.72, 0.72, 1.0],
        ),
        "jagged_peaks" => (
            "Jagged Peaks",
            &[
                (0.0, [0.25, 0.3, 0.2]),
                (0.15, [0.35, 0.35, 0.35]),
                (0.6, [0.5, 0.5, 0.55]),
                (0.8, [0.9, 0.9, 0.95]),
            ],
            [0.02, 0.22, 0.72],
        ),
        "desert" => (
            "Desert",
            &[
                (0.0, [0.2, 0.3, 0.1]),
                (0.4, [0.1, 0.5, 0.2]),
                (0.7, [0.3, 0.3, 0.3]),
                (1.0, [1.0, 1.0, 1.0]),
            ],
            [0.8, 0.8, 1.0],
        ),
        "mountains" => (
            "Mountains",
            &[
                (0.0, [0.2, 0.3, 0.1]),
                (0.4, [0.1, 0.5, 0.2]),
                (0.7, [0.3, 0.3, 0.3]),
                (1.0, [1.0, 1.0, 1.0]),
            ],
            [0.0, 0.1, 0.65],
        ),
        "gentle_meadow" => (
            "Gentle Meadow",
            &[
                (0.0, [0.3, 0.5, 0.22]),
                (0.2, [0.38, 0.58, 0.28]),
                (0.5, [0.45, 0.62, 0.32]),
                (0.7, [0.5, 0.65, 0.35]),
                (1.0, [0.55, 0.68, 0.38]),
            ],
            [0.04, 0.85, 1.0],
        ),
        "rolling_highlands" => (
            "Rolling Highlands",
            &[
                (0.0, [0.28, 0.48, 0.2]),
                (0.25, [0.38, 0.55, 0.28]),
                (0.5, [0.45, 0.6, 0.32]),
                (0.7, [0.5, 0.55, 0.38]),
                (0.85, [0.55, 0.52, 0.42]),
                (1.0, [0.65, 0.62, 0.55]),
            ],
            [0.05, 0.6, 0.92],
        ),
        "rocky_mountains" => (
            "Rocky Mountains",
            &[
                (0.0, [0.3, 0.45, 0.22]),
                (0.15, [0.38, 0.52, 0.28]),
                (0.3, [0.42, 0.4, 0.32]),
                (0.5, [0.5, 0.45, 0.38]),
                (0.7, [0.58, 0.52, 0.45]),
                (0.85, [0.68, 0.65, 0.58]),
                (1.0, [0.88, 0.86, 0.82]),
            ],
            [0.0, 0.22, 0.75],
        ),
        "desert_mesas" => (
            "Desert Mesas",
            &[
                (0.0, [0.35, 0.5, 0.25]),
                (0.15, [0.55, 0.42, 0.28]),
                (0.3, [0.68, 0.5, 0.32]),
                (0.5, [0.75, 0.55, 0.35]),
                (0.7, [0.8, 0.62, 0.4]),
                (1.0, [0.85, 0.7, 0.48]),
            ],
            [0.6, 0.6, 1.0],
        ),
        "alpine_forest" => (
            "Alpine Forest",
            &[
                (0.0, [0.18, 0.35, 0.15]),
                (0.2, [0.25, 0.45, 0.2]),
                (0.4, [0.35, 0.52, 0.28]),
                (0.55, [0.42, 0.48, 0.32]),
                (0.7, [0.52, 0.5, 0.45]),
                (0.85, [0.65, 0.63, 0.58]),
                (1.0, [0.92, 0.94, 0.96]),
            ],
            [0.0, 0.45, 0.8],
        ),
        "coastal_cliffs" => (
            "Coastal Cliffs",
            &[
                (0.0, [0.25, 0.45, 0.2]),
                (0.2, [0.35, 0.52, 0.28]),
                (0.4, [0.4, 0.38, 0.3]),
                (0.6, [0.48, 0.44, 0.38]),
                (0.8, [0.55, 0.5, 0.42]),
                (1.0, [0.62, 0.58, 0.48]),
            ],
            [0.1, 0.4, 1.0],
        ),
        _ => return None,
    })
}

/// `DEFAULT_LAYER_HEIGHTS`.
const DEFAULT_LAYERS: [f64; 3] = [0.08, 0.55, 0.85];
/// `BiomeConfig`'s default gradient.
const DEFAULT_GRADIENT: [(f64, Rgb); 4] = [
    (0.0, [0.2, 0.3, 0.1]),
    (0.4, [0.1, 0.5, 0.2]),
    (0.7, [0.3, 0.3, 0.3]),
    (1.0, [1.0, 1.0, 1.0]),
];

/// `PALETTES[name]`.
fn palette(name: &str) -> Option<&'static [Rgb]> {
    Some(match name {
        "forest_tiles" => &[
            [0.2, 0.42, 0.2],
            [0.26, 0.5, 0.22],
            [0.33, 0.57, 0.24],
            [0.4, 0.62, 0.27],
        ],
        "meadow" => &[
            [0.3, 0.48, 0.2],
            [0.4, 0.58, 0.26],
            [0.52, 0.64, 0.32],
            [0.66, 0.7, 0.42],
        ],
        "dusty_tiles" => &[
            [0.66, 0.5, 0.28],
            [0.76, 0.6, 0.35],
            [0.84, 0.69, 0.42],
            [0.9, 0.77, 0.5],
            [0.95, 0.84, 0.58],
        ],
        "highland_strata" => &[
            [0.86, 0.8, 0.56],
            [0.74, 0.75, 0.38],
            [0.56, 0.65, 0.32],
            [0.43, 0.54, 0.28],
            [0.33, 0.45, 0.25],
            [0.44, 0.37, 0.28],
            [0.52, 0.48, 0.45],
            [0.7, 0.68, 0.65],
        ],
        "island_strata" => &[
            [0.93, 0.87, 0.66],
            [0.88, 0.84, 0.56],
            [0.8, 0.8, 0.38],
            [0.67, 0.73, 0.35],
            [0.54, 0.63, 0.36],
            [0.42, 0.53, 0.34],
        ],
        "canyon_strata" => &[
            [0.94, 0.85, 0.64],
            [0.91, 0.72, 0.47],
            [0.87, 0.6, 0.35],
            [0.81, 0.5, 0.28],
            [0.73, 0.44, 0.31],
            [0.63, 0.38, 0.27],
        ],
        "alpine" => &[
            [0.22, 0.38, 0.2],
            [0.36, 0.46, 0.28],
            [0.48, 0.46, 0.4],
            [0.62, 0.6, 0.56],
            [0.92, 0.93, 0.95],
        ],
        "autumn" => &[
            [0.42, 0.4, 0.16],
            [0.62, 0.44, 0.14],
            [0.74, 0.34, 0.12],
            [0.56, 0.22, 0.12],
            [0.8, 0.6, 0.24],
        ],
        "mono" => &[
            [0.35, 0.35, 0.37],
            [0.5, 0.5, 0.52],
            [0.65, 0.65, 0.67],
            [0.8, 0.8, 0.82],
        ],
        _ => return None,
    })
}

/// `biome_key_for_name(name)`: the preset a display name refers to, any
/// decoration an older map saved with it ignored.
fn biome_key_for_name(name: &str) -> String {
    let shown: String = name.chars().filter(|c| (' '..='~').contains(c)).collect();
    shown.trim().to_lowercase().replace(' ', "_")
}

/// `_num(v, default)`.
fn num(v: &Value, default: f64) -> f64 {
    match py_float(v) {
        Ok(f) if !f.is_nan() => f,
        _ => default,
    }
}

fn clip(v: f64, lo: f64, hi: f64) -> f64 {
    v.max(lo).min(hi)
}

/// `_color(v, default)`: the first three entries, clamped to 0..1.
pub(super) fn color(v: &Value) -> Option<Rgb> {
    let a = v.as_array().filter(|a| a.len() >= 3)?;
    let mut out = [0.0; 3];
    for (o, c) in out.iter_mut().zip(a) {
        // `max(0.0, min(1.0, float(v)))`: a NaN reads as 1.
        let c = py_float(c).ok()?;
        *o = if c < 1.0 { c.max(0.0) } else { 1.0 };
    }
    Some(out)
}

/// `_number_list(value, length)`.
fn numbers<const N: usize>(v: Option<&Value>) -> Option<[f64; N]> {
    let a = v?.as_array().filter(|a| a.len() >= N)?;
    let mut out = [0.0; N];
    for (o, v) in out.iter_mut().zip(a) {
        *o = number(Some(v)).filter(|f| f.is_finite())?;
    }
    Some(out)
}

/// `_gradient_stops(value)`.
fn gradient_stops(v: &Value) -> Option<Vec<(f64, Rgb)>> {
    let stops: Vec<(f64, Rgb)> = v
        .as_array()?
        .iter()
        .filter_map(|s| {
            let s = s.as_array().filter(|s| s.len() == 2)?;
            let h = number(Some(&s[0])).filter(|f| f.is_finite())?;
            s[1].as_array().filter(|c| c.len() == 3)?;
            Some((h, numbers::<3>(Some(&s[1]))?))
        })
        .collect();
    (!stops.is_empty()).then_some(stops)
}

impl Default for Appearance {
    /// `TerrainAppearance()`.
    fn default() -> Self {
        Appearance {
            skirt: true,
            strata: true,
            strata_blocks: false,
            strata_layers: 24,
            color_mode: ColorMode::Natural,
            palette: palette("meadow").unwrap_or_default().to_vec(),
            band_height: 12.0,
            layer_heights: None,
            layer_blend: 0.05,
            slope_rock: 0.8,
            contour_lines: 0.0,
            contour_width: 1.5,
            grid_lines: 0.0,
            grid_size: 16.0,
            cell_variation: 0.0,
            wall_color: [0.78, 0.45, 0.16],
            wall_amount: 0.0,
            wall_stripes: 0.0,
            speckle_color: [0.12, 0.30, 0.10],
            speckle_amount: 0.0,
            patch_color: [0.50, 0.55, 0.30],
            patch_amount: 0.0,
            smooth_shading: false,
            light_steps: 0,
            dither_levels: 0,
            fixed_lighting: false,
        }
    }
}

impl Appearance {
    /// `TerrainAppearance.from_dict(data)` (then `sanitize`), and what
    /// `Terrain.from_dict` adds: a look saved before Fixed Lighting was a
    /// choice has it on.
    pub fn from_dict(data: Option<&Value>) -> Appearance {
        let d = Appearance::default();
        let Some(m) = data.and_then(Value::as_object) else {
            return Appearance {
                fixed_lighting: true,
                ..d
            };
        };
        let f = |k: &str, default: f64, lo: f64, hi: f64| match m.get(k) {
            None => default,
            Some(v) => clip(num(v, default), lo, hi),
        };
        // `int(np.clip(_num(v), lo, hi))`.
        let i = |k: &str, default: i64, lo: f64, hi: f64| f(k, default as f64, lo, hi) as i64;
        let b = |k: &str, default: bool| m.get(k).map_or(default, Value::truthy);
        let c = |k: &str, default: Rgb| m.get(k).and_then(color).unwrap_or(default);
        let custom: Option<Vec<Rgb>> = m
            .get("custom_palette")
            .and_then(Value::as_array)
            .map(|a| a.iter().take(MAX_PALETTE).filter_map(color).collect())
            .filter(|p: &Vec<Rgb>| p.len() >= 2);
        let name = match m.get("palette") {
            Some(Value::Str(s)) => s.as_str(),
            _ => "meadow",
        };
        let palette = match (name, custom) {
            ("custom", Some(custom)) => custom,
            (name, _) => palette(name).map_or(d.palette, <[Rgb]>::to_vec),
        };
        // `sorted(_clamp01(v) for v in list(...)[:3])`, three of them.
        let layer_heights = m
            .get("layer_heights")
            .and_then(Value::as_array)
            .and_then(|a| color(&Value::Array(a.iter().take(3).cloned().collect())))
            .map(|mut l| {
                l.sort_by(f64::total_cmp);
                l
            });
        Appearance {
            skirt: b("skirt", d.skirt),
            strata: b("strata", d.strata),
            strata_blocks: b("strata_blocks", d.strata_blocks),
            strata_layers: i("strata_layers", d.strata_layers, 4.0, 80.0),
            color_mode: match m.get("color_mode") {
                Some(Value::Str(s)) if s == "palette" => ColorMode::Palette,
                Some(Value::Str(s)) if s == "bands" => ColorMode::Bands,
                _ => ColorMode::Natural,
            },
            palette,
            band_height: f("band_height", d.band_height, 1.0, 200.0),
            layer_heights,
            layer_blend: f("layer_blend", d.layer_blend, 0.005, 0.3),
            slope_rock: f("slope_rock", d.slope_rock, 0.0, 1.0),
            contour_lines: f("contour_lines", d.contour_lines, 0.0, 1.0),
            contour_width: f("contour_width", d.contour_width, 0.5, 6.0),
            grid_lines: f("grid_lines", d.grid_lines, 0.0, 1.0),
            grid_size: f("grid_size", d.grid_size, 1.0, 256.0),
            cell_variation: f("cell_variation", d.cell_variation, 0.0, 1.0),
            wall_color: c("wall_color", d.wall_color),
            wall_amount: f("wall_amount", d.wall_amount, 0.0, 1.0),
            wall_stripes: f("wall_stripes", d.wall_stripes, 0.0, 1.0),
            speckle_color: c("speckle_color", d.speckle_color),
            speckle_amount: f("speckle_amount", d.speckle_amount, 0.0, 1.0),
            patch_color: c("patch_color", d.patch_color),
            patch_amount: f("patch_amount", d.patch_amount, 0.0, 1.0),
            smooth_shading: b("smooth_shading", d.smooth_shading),
            light_steps: i("light_steps", d.light_steps, 0.0, 8.0),
            dither_levels: i("dither_levels", d.dither_levels, 0.0, 32.0),
            fixed_lighting: b("fixed_lighting", true),
        }
    }
}

impl Look {
    /// The look half of `Terrain.from_dict(data)`.
    pub fn from_dict(data: &Map) -> Look {
        let biome = data
            .get("biome")
            .and_then(Value::as_str)
            .unwrap_or("grassy_hills");
        // A name that is no preset leaves what a new Terrain starts as.
        let (mut name, mut gradient) = match preset(biome).or_else(|| preset("rocky_mountains")) {
            Some((n, g, _)) => (n.to_string(), g.to_vec()),
            None => (String::new(), DEFAULT_GRADIENT.to_vec()),
        };
        // The blade colour's default is read before `custom_biome` is.
        let first = gradient[0].1;
        if let Some(custom) = data.get("custom_biome").and_then(Value::as_object) {
            name = match custom.get("name") {
                Some(Value::Str(s)) => s.clone(),
                _ => "Custom".to_string(),
            };
            gradient = custom
                .get("color_gradient")
                .and_then(gradient_stops)
                .unwrap_or_else(|| DEFAULT_GRADIENT.to_vec());
        }
        let appearance = Appearance::from_dict(data.get("appearance"));
        let layers = appearance.layer_heights.unwrap_or_else(|| {
            preset(&biome_key_for_name(&name)).map_or(DEFAULT_LAYERS, |(_, _, l)| l)
        });
        let clamp3 = |c: [f64; 3]| c.map(|v| clip(v, 0.0, 1.0));
        let saved = numbers::<3>(data.get("grass_color"));
        let grass = Grass {
            enabled: flag(data.get("grass_enabled"), false),
            density: clip(
                finite_number(data.get("grass_density"), 0.02, f64::MIN, f64::MAX),
                0.0,
                super::grass::MAX_DENSITY,
            ),
            height: clip(
                finite_number(
                    data.get("grass_height"),
                    super::grass::DEFAULT_HEIGHT,
                    f64::MIN,
                    f64::MAX,
                ),
                super::grass::HEIGHT_RANGE[0],
                super::grass::HEIGHT_RANGE[1],
            ),
            color: saved.map_or(first, clamp3),
            color_custom: flag(data.get("grass_color_custom"), saved.is_some()),
            tip_color: numbers::<3>(data.get("grass_tip_color")).map(clamp3),
            height_range: numbers::<2>(data.get("grass_height_range")).map(|r| {
                let (a, b) = (clip(r[0], 0.0, 1.0), clip(r[1], 0.0, 1.0));
                [a.min(b), a.max(b)]
            }),
        };
        Look {
            appearance,
            gradient,
            layers,
            use_textures: flag(data.get("use_textures"), false),
            flat_mode: flag(data.get("flat_mode"), false),
            grass,
        }
    }

    /// `_textures_active()`.
    pub fn textures_active(&self) -> bool {
        self.use_textures && !self.flat_mode
    }

    /// `grass_tip_colour()`: the chosen one, else a sun-bleached shade.
    pub fn grass_tip(&self) -> Rgb {
        self.grass.tip_color.unwrap_or_else(|| {
            let bleached = [0.80, 0.78, 0.55];
            std::array::from_fn(|i| {
                clip(self.grass.color[i] * 1.3, 0.0, 1.0) * 0.7 + bleached[i] * 0.3
            })
        })
    }

    /// `_get_colors_batch(heights, normalized)` for one height fraction
    /// (`float32` throughout: NumPy casts a Python number that meets a
    /// `float32` array).
    pub fn gradient_at(&self, h: f32) -> [f32; 3] {
        let g = &self.gradient;
        let Some(&(last_h, last_c)) = g.last() else {
            return [0.5; 3];
        };
        let h = super::np_clip_f32(h, 0.0, 1.0);
        let mut out = [0.0f32; 3];
        for w in g.windows(2) {
            let ((h0, c0), (h1, c1)) = (w[0], w[1]);
            if !(h >= h0 as f32 && h <= h1 as f32) {
                continue;
            }
            let t = if h1 > h0 {
                (h - h0 as f32) / (h1 - h0) as f32
            } else {
                0.0
            };
            for j in 0..3 {
                out[j] = c0[j] as f32 + t * (c1[j] - c0[j]) as f32;
            }
        }
        if h > last_h as f32 {
            out = last_c.map(|v| v as f32);
        }
        out
    }

    /// `gradient_uniforms()`: the stops as the shader reads them, each
    /// value cast to `float32` once.
    pub fn gradient_rows(&self) -> GradientRows {
        let stops = &self.gradient[..self.gradient.len().min(MAX_GRADIENT_STOPS)];
        let mut out = GradientRows {
            count: stops.len() as u32,
            ..GradientRows::default()
        };
        for (i, (h, c)) in stops.iter().enumerate() {
            for j in 0..3 {
                out.color[i][j] = c[j] as f32;
            }
            out.color[i][3] = *h as f32;
        }
        for (i, w) in stops.windows(2).enumerate() {
            let ((h0, c0), (h1, c1)) = (w[0], w[1]);
            for j in 0..3 {
                out.delta[i][j] = (c1[j] - c0[j]) as f32;
            }
            out.delta[i][3] = if h1 > h0 { (h1 - h0) as f32 } else { 0.0 };
        }
        out
    }
}

/// The biome's gradient as the shader reads it: per stop its colour (w: its
/// height), per segment the colour difference (w: its width, 0 for none).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GradientRows {
    pub count: u32,
    pub color: [[f32; 4]; MAX_GRADIENT_STOPS],
    pub delta: [[f32; 4]; MAX_GRADIENT_STOPS],
}

/// `_smoothstep(e0, e1, x)`.
fn smoothstep(e0: f64, e1: f64, x: f64) -> f64 {
    let t = super::style::np_clip((x - e0) / (e1 - e0).max(1e-6), 0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// `effective_layer_heights`: sorted, with 0 and 1 pushed off the range.
pub fn effective_layers(l: [f64; 3]) -> [f64; 3] {
    let mut l = l;
    l.sort_by(f64::total_cmp);
    l.map(|v| {
        if v >= 0.999 {
            2.0
        } else if v <= 0.001 {
            -1.0
        } else {
            v
        }
    })
}

/// `layer_weights(h, layer_heights, blend)`: sand, grass, rock, snow.
pub fn layer_weights(h: f64, layers: [f64; 3], blend: f64) -> [f64; 4] {
    let b = effective_layers(layers);
    let s = b.map(|b| smoothstep(b - blend, b + blend, h));
    [1.0 - s[0], s[0] - s[1], s[1] - s[2], s[2]]
}

/// `palette_ground_colors` of one height (the shader's band colour without
/// its jitter).
pub fn palette_ground(a: &Appearance, y: f64, range: [f64; 2], scale: f64) -> Rgb {
    let band_h = (a.band_height * scale.max(1e-6)).max(1e-3);
    let band = (y / band_h + 0.12).floor();
    let t = (band * band_h - range[0]) / (range[1] - range[0]).max(1e-3);
    let n = a.palette.len();
    let x = super::style::np_clip(t, 0.0, 1.0) * (n - 1) as f64;
    let i = (x.floor() as usize).min(n - 1);
    let j = (i + 1).min(n - 1);
    let f = x - i as f64;
    let dark = a.color_mode == ColorMode::Bands && band.rem_euclid(2.0) >= 0.5;
    std::array::from_fn(|k| {
        let c = a.palette[i][k] * (1.0 - f) + a.palette[j][k] * f;
        if dark {
            c * 0.93
        } else {
            c
        }
    })
}

/// `textured_ground_colors` of one point: the layers' mean colours
/// (`averages`: sand, grass, rock, snow) by height, rock where steep.
pub fn textured_ground(h: f64, slope: f64, look: &Look, averages: &[Rgb; 4]) -> Rgb {
    let a = &look.appearance;
    let mut w = layer_weights(h, look.layers, a.layer_blend);
    let steep = smoothstep(0.25, 0.5, slope) * a.slope_rock;
    for v in &mut w {
        *v *= 1.0 - steep;
    }
    w[2] += steep;
    std::array::from_fn(|k| (0..4).map(|i| w[i] * averages[i][k]).sum::<f64>() * 1.1)
}
