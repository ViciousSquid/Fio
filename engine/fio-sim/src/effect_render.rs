//! What the renderers read of the Effects: the Effect rows of the entity
//! table, and the instance rows the effect passes upload.
//!
//! Python references:
//!
//! * `engine/entity_table.py` -- the Effect columns `_resolve_row` resolves
//!   from an Effect's properties (`effect_params`, `effect_emitter*`,
//!   `effect_skip`, `effect_haze`, `effect_color`, `effect_light_*`,
//!   `sprite_size`, ...), the execution columns `_publish_effect_rows`
//!   copies from the `EffectStore` when its `generation` moves, and the
//!   clock's share `_advance_effects` works out each frame (`effect_alive`,
//!   the explosions' flash `_explosion_lights`, the fires' flicker
//!   `_effect_flicker`);
//! * `engine/effect_entity.py` -- `explosion_light_scale`, the sprite
//!   sheet's layout, the emitter presets;
//! * `engine/renderer/forward/explosion_rows.py` (Advanced's
//!   `hd_high/explosion_rows.py` is the same file) -- [`EffectTable::explosion_rows`];
//! * `renderer/forward/passes.py::draw_particles_instanced`'s rows
//!   ([`EffectTable::particle_rows`]) and `draw_fire_effects_instanced`'s
//!   GIF frame ([`fire_frame`]);
//! * `engine/renderer/core/heat_haze.py::haze_rows` ([`EffectTable::haze_rows`]);
//! * `engine/shaders.py`'s `PARTICLE_PRESETS` ([`PARTICLE_PRESETS`]).
//!
//! The table is re-resolved only when an Effect changes (the things journal
//! names it, or things come or go) and re-published from the store only when
//! its `generation` moves; what moves with the clock is [`EffectTable::advance`].
//! [`EffectTable::version`] moves whenever a row's authored or execution
//! state does, and [`EffectTable::alive_version`] whenever an Effect starts
//! or stops being drawn, so a renderer re-authors its instance rows only
//! then (the explosion shader takes the time from a uniform).
//!
//! ## Python quirks kept
//!
//! * `effect_seed` is always 1.0: `_resolve_row` works a seed out of the
//!   Effect's `effect_seed` and never stores it, so every emitter, fireball
//!   and haze has the same seed (the particles of two emitters fall in the
//!   same pattern).
//! * The fires' flicker takes `np.sin` of `float32` values: NumPy's own
//!   vectorised sine ([`numpy_sinf`]), not libm's, which differs in the
//!   last bit for about one value in seven -- and the flicker multiplies it
//!   by 43758.5 and keeps the fraction.

use std::collections::BTreeSet;

use fio_json::{Map, Value};
use fio_logic::pystr::{py_float_of, py_str};
use fio_math::det;
use fio_world::fasthash::FastMap;
use fio_world::{Handle, Kind, World};

use crate::explosions::effects::{EffectStore, FAMILY_EXPLOSION, FAMILY_FIRE, FAMILY_PARTICLES};

/// `EXPLOSION_TIME_WRAP`, `PARTICLE_TIME_WRAP`.
pub const EXPLOSION_TIME_WRAP: f64 = 4096.0;
pub const PARTICLE_TIME_WRAP: f64 = 4096.0;
/// `EXPLOSION_INSTANCE_FLOATS`, the particle rows' floats, `HEAT_HAZE_FLOATS`.
pub const EXPLOSION_FLOATS: usize = 16;
pub const PARTICLE_FLOATS: usize = 20;
pub const HAZE_FLOATS: usize = 6;
/// `EMITTER_MAX_PARTICLES` (`PARTICLES_PER_EMITTER`).
pub const PARTICLES_PER_EMITTER: u32 = 48;
/// `EMITTER_PRESETS`: the index is the preset id.
pub const EMITTER_PRESETS: [&str; 7] =
    ["NONE", "SMOKE", "STEAM", "SPARKS", "SPLASH", "MIST", "DUST"];
/// `EMITTER_SCALE_RANGE`.
pub const EMITTER_SCALE_RANGE: (f64, f64) = (0.1, 8.0);
/// `PARTICLE_PRESET_VEC4S` and `PARTICLE_PRESETS` in preset-id order
/// (NONE's rows are zero): `particle_preset_table()`.
pub const PARTICLE_PRESET_VEC4S: usize = 6;
pub const PARTICLE_PRESETS: [[[f32; 4]; PARTICLE_PRESET_VEC4S]; 7] = [
    [[0.0; 4]; 6],
    // SMOKE
    [
        [3.0, 28.0, 0.22, 0.45],
        [14.0, 10.0, 12.0, 48.0],
        [0.42, 0.42, 0.42, 1.0],
        [0.42, 0.12, 0.35, 1.0],
        [0.0, 0.6, 0.0, 1.0],
        [0.55, 0.0, 0.0, 0.0],
    ],
    // STEAM
    [
        [1.2, 95.0, 0.16, 1.6],
        [24.0, 14.0, 6.0, 44.0],
        [0.95, 0.96, 0.98, 1.0],
        [0.32, 0.08, 0.25, 1.0],
        [0.0, 1.0, 0.0, 0.8],
        [0.2, 0.0, 0.0, 0.0],
    ],
    // SPARKS
    [
        [0.8, 180.0, 0.32, 0.7],
        [-420.0, 4.0, 3.2, 1.2],
        [1.0, 0.55, 0.16, 0.0],
        [1.0, 0.02, 0.45, 0.0],
        [0.0, 0.0, 0.035, 0.0],
        [0.0, 0.8, 0.0, 0.0],
    ],
    // SPLASH
    [
        [0.7, 200.0, 0.22, 0.6],
        [-480.0, 6.0, 4.0, 16.0],
        [0.90, 0.94, 1.0, 0.8],
        [0.6, 0.05, 0.4, 1.0],
        [1.0, 1.5, 0.02, 0.2],
        [0.0, 0.6, 0.0, 0.0],
    ],
    // MIST
    [
        [4.0, 6.0, 1.0, 0.3],
        [2.0, 8.0, 40.0, 80.0],
        [0.85, 0.88, 0.92, 1.0],
        [0.16, 0.3, 0.5, 1.0],
        [0.0, 0.15, 0.0, 1.0],
        [0.0, 0.0, 0.0, 0.0],
    ],
    // DUST (not in Python): motes that hang and drift, seen only where a
    // lamp shines on them (the last row's third float).
    [
        [9.0, 3.0, 1.0, 0.25],
        [-0.15, 1.6, 0.9, 0.9],
        [1.0, 0.97, 0.9, 0.0],
        [0.9, 0.2, 0.7, 0.0],
        [0.0, 0.0, 0.0, 0.0],
        [0.0, 0.5, 1.0, 0.0],
    ],
];

/// `particle_preset_lives()`: each preset's particle life, seconds (as the
/// `float64` NumPy holds the `float` it was written as).
pub fn preset_life(id: u8) -> f64 {
    match id {
        1 => 3.0,
        2 => 1.2,
        3 => 0.8,
        4 => 0.7,
        5 => 4.0,
        6 => 9.0,
        _ => 0.0,
    }
}

/// The particle pass's constants (`PARTICLE_MAX_SCREEN`, `PARTICLE_NEAR_FADE`,
/// `PARTICLE_HOST_LIFT`, `PARTICLE_BURST_LIFT`, `PARTICLE_BURST_WINDOW`).
pub const PARTICLE_MAX_SCREEN: f32 = 0.35;
pub const PARTICLE_NEAR_FADE: (f32, f32) = (4.0, 32.0);
pub const PARTICLE_HOST_LIFT: f32 = 0.25;
pub const PARTICLE_BURST_LIFT: f32 = 0.6;
pub const PARTICLE_BURST_WINDOW: f64 = 1.2;

/// The EXPLOSION sprite sheet (`EXPLOSION_SHEET_COLUMNS`,
/// `EXPLOSION_FRAME_COUNT`, `EXPLOSION_CELL_UV`, `EXPLOSION_SHEET_TOP_UV`)
/// and the Preview's playback position (`EXPLOSION_PREVIEW_T`).
pub const EXPLOSION_SHEET_COLUMNS: f32 = 5.0;
pub const EXPLOSION_FRAME_COUNT: f32 = 17.0;
pub const EXPLOSION_CELL_UV: (f32, f32) = (0.2, 0.2);
pub const EXPLOSION_SHEET_TOP_UV: f32 = 0.1;
pub const EXPLOSION_PREVIEW_FRAME: f64 = 10.0;
pub const EXPLOSION_PREVIEW_T: f64 = (EXPLOSION_PREVIEW_FRAME - 0.5) / 17.0;
/// The explosions' haze (`EXPLOSION_HAZE_SIZE`, `_RISE`, `_BEND`) and the
/// fires' (`HEAT_HAZE_WIDTH`, `_HEIGHT`, `_START`, `_BEND`), and how far a
/// fire's is drawn (`HAZE_DISTANCE`).
pub const EXPLOSION_HAZE_SIZE: f32 = 1.5;
pub const EXPLOSION_HAZE_RISE: f32 = 0.35;
pub const EXPLOSION_HAZE_BEND: f32 = 0.04;
pub const HEAT_HAZE_WIDTH: f32 = 0.9;
pub const HEAT_HAZE_HEIGHT: f32 = 1.6;
pub const HEAT_HAZE_START: f32 = 0.0;
pub const HEAT_HAZE_BEND: f32 = 0.045;
pub const HAZE_DISTANCE: f64 = 2400.0;

/// `EXPLOSION_FLASH_GAIN`, `EXPLOSION_FLASH_DECAY`, `EXPLOSION_LIGHT_FADE_FROM`.
pub const EXPLOSION_FLASH_GAIN: f64 = 2.0;
pub const EXPLOSION_FLASH_DECAY: f64 = 0.035;
pub const EXPLOSION_LIGHT_FADE_FROM: f64 = 0.35;

/// `explosion_light_scale(elapsed, lifetime)`: how bright an explosion's
/// light is, as a multiple of its `light_intensity` (0 at the end).
pub fn explosion_light_scale(elapsed: f64, lifetime: f64) -> f64 {
    let t = if lifetime > 0.0 {
        elapsed / lifetime
    } else {
        1.0
    };
    if t >= 1.0 {
        return 0.0;
    }
    let flash =
        1.0 + EXPLOSION_FLASH_GAIN * det::exp(-py_max(elapsed, 0.0) / EXPLOSION_FLASH_DECAY);
    if t <= EXPLOSION_LIGHT_FADE_FROM {
        return flash;
    }
    let u = (t - EXPLOSION_LIGHT_FADE_FROM) / (1.0 - EXPLOSION_LIGHT_FADE_FROM);
    flash * (1.0 - u * u * (3.0 - 2.0 * u))
}

/// Python's `max(a, b)`: `a` unless `b` is greater (so a NaN `b` loses).
fn py_max(a: f64, b: f64) -> f64 {
    if b > a {
        b
    } else {
        a
    }
}

/// Python's `min(a, b)`.
fn py_min(a: f64, b: f64) -> f64 {
    if b < a {
        b
    } else {
        a
    }
}

/// Python's `x % m` for a positive `m` (`np.mod` too): the sign of `m`,
/// and `+0.0` for a zero result.
pub fn py_mod(x: f64, m: f64) -> f64 {
    let r = x % m;
    if r == 0.0 {
        0.0
    } else if r < 0.0 {
        r + m
    } else {
        r
    }
}

/// `np.mod` of `float32` values by a positive `m`.
fn py_mod32(x: f32, m: f32) -> f32 {
    let r = x % m;
    if r == 0.0 {
        0.0
    } else if r < 0.0 {
        r + m
    } else {
        r
    }
}

/// `np.sin` of a `float32`: NumPy's vectorised sine
/// (`loops_trigonometric.dispatch.cpp::simd_sincos_f32`, the FMA3 build):
/// Cody-Waite reduction by pi/2 in three fused steps and Myklebust's
/// polynomials, libm's `sinf` past 117435.992.
pub fn numpy_sinf(x: f32) -> f32 {
    if x.is_nan() {
        return f32::NAN;
    }
    if x.abs() > 117435.992f32 {
        return det::sin(x);
    }
    let two_over_pi = f32::from_bits(0x3f22f983); // 0x1.45f306p-1
    let pio2_high = -f32::from_bits(0x3fc90fd8); // -0x1.921fb0p+00
    let pio2_med = -f32::from_bits(0x34a8885a); // -0x1.5110b4p-22
    let pio2_low = -f32::from_bits(0x27c234c4); // -0x1.846988p-48
    let magic = f32::from_bits(0x4b400000); // 0x1.800000p+23
    let mut quadrant = x * two_over_pi;
    quadrant = quadrant + magic;
    quadrant = quadrant - magic;
    let mut r = quadrant.mul_add(pio2_high, x);
    r = quadrant.mul_add(pio2_med, r);
    r = quadrant.mul_add(pio2_low, r);
    let r2 = r * r;
    // simd_cosine_poly_f32
    let mut c = f32::from_bits(0x37cc730b).mul_add(r2, -f32::from_bits(0x3ab6036e)); // 0x1.98e616p-16, -0x1.6c06dcp-10
    c = c.mul_add(r2, f32::from_bits(0x3d2aaa9e)); // 0x1.55553cp-05
    c = c.mul_add(r2, -0.5);
    c = c.mul_add(r2, 1.0);
    // simd_sine_poly_f32
    let mut s = f32::from_bits(0x363e9dde).mul_add(r2, -f32::from_bits(0x395035dd)); // 0x1.7d3bbcp-19, -0x1.a06bbap-13
    s = s.mul_add(r2, f32::from_bits(0x3c0888cd)); // 0x1.11119ap-07
    s = s.mul_add(r2, -f32::from_bits(0x3e2aaaab)); // -0x1.555556p-03
    s = s.mul_add(r2, 0.0);
    s = s.mul_add(r, r);
    let q = quadrant as i32;
    let mut v = if q & 1 == 0 { s } else { c };
    if q & 2 == 2 {
        v = 0.0 - v;
    }
    v
}

/// `_effect_flicker(seed, elapsed)` of one fire (`float32` throughout).
pub fn flicker(seed: f32, elapsed: f32) -> f32 {
    let phase = elapsed * 10.0 + seed * 0.013f32;
    let cell = phase.floor();
    let frac = phase - cell;
    let smooth = frac * frac * (3.0 - 2.0 * frac);
    let k = 43758.5453123f32;
    let a = py_mod32(numpy_sinf((cell + seed) * 12.9898f32) * k, 1.0);
    let b = py_mod32(numpy_sinf((cell + 1.0 + seed) * 12.9898f32) * k, 1.0);
    a * (1.0 - smooth) + b * smooth
}

/// `draw_fire_effects_instanced`'s frame of an animation whose frames end
/// at `cumulative` (seconds, `float32`), `elapsed` seconds in from a start
/// `phase` of its cycle along: looping (FIRE, ORB, a looping CUSTOM) or
/// holding its last frame.
pub fn fire_frame(elapsed: f32, phase: f32, cumulative: &[f32], looping: bool) -> usize {
    let Some(&total) = cumulative.last() else {
        return 0;
    };
    let t = elapsed + phase * total;
    let local = if looping {
        py_mod32(t, total)
    } else if total < t {
        total
    } else {
        t
    };
    // `np.searchsorted(cumulative, local, side='right')`.
    let i = cumulative.partition_point(|&c| c <= local);
    i.min(cumulative.len() - 1)
}

/// The FIRE and ORB animations (`EFFECT_FIRE_TEXTURES`, `EFFECT_ORB_TEXTURES`).
pub const FIRE_TEXTURES: [&str; 5] = [
    "assets/textures/effects/fire01.gif",
    "assets/textures/effects/fire02.gif",
    "assets/textures/effects/fire03.gif",
    "assets/textures/effects/fire04.gif",
    "assets/textures/effects/fire05.gif",
];
pub const ORB_TEXTURES: [&str; 5] = [
    "assets/textures/effects/orb01.gif",
    "assets/textures/effects/orb02.gif",
    "assets/textures/effects/orb03.gif",
    "assets/textures/effects/orb04.gif",
    "assets/textures/effects/orb05.gif",
];
/// `assets/textures/effects/explosion.png`, the EXPLOSION sheet.
pub const EXPLOSION_SHEET: &str = "assets/textures/effects/explosion.png";

/// `_EFFECT_FIRE_LIGHT_COLOURS` (fire01-fire04) and `_EFFECT_ORB_LIGHT_COLOUR`.
const FIRE_LIGHT: [[u8; 3]; 4] = [
    [0xE4, 0x92, 0x34],
    [0xFF, 0x9A, 0x00],
    [0xFC, 0x24, 0x00],
    [0xFE, 0xAC, 0x1D],
];
const ORB_LIGHT: [u8; 3] = [0x4A, 0x9B, 0xFF];

fn rgb255(c: [u8; 3]) -> [f32; 3] {
    c.map(|v| v as f32 / 255.0)
}

/// `_effect_float(props, key, default)`.
fn effect_float(props: &Map, key: &str, default: f64) -> f64 {
    match props.get(key) {
        None => default,
        Some(v) => py_float_of(v).unwrap_or(default),
    }
}

/// `_effect_bool(props, key, default)`.
fn effect_bool(props: &Map, key: &str, default: bool) -> bool {
    match props.get(key) {
        None => default,
        Some(Value::Str(s)) => matches!(
            s.trim().to_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        ),
        Some(v) => v.truthy(),
    }
}

/// `_effect_colour(props, key, default)`: 0..1 `float32`, the default when
/// the value is not three numbers.
fn effect_colour(props: &Map, key: &str, default: [u8; 3]) -> [f32; 3] {
    let parsed = match props.get(key) {
        None => None,
        Some(Value::Array(a)) => {
            let v: Vec<f32> = a
                .iter()
                .take(3)
                .filter_map(|x| match x {
                    Value::Null | Value::Array(_) | Value::Object(_) => None,
                    other => py_float_of(other).map(|f| f as f32),
                })
                .collect();
            (v.len() == 3 && a.len() >= 3).then(|| [v[0], v[1], v[2]])
        }
        Some(_) => None,
    };
    match parsed {
        Some(c) => c.map(|v| {
            let x = v / 255.0;
            // `np.clip(x, 0, 1)`: NaN stays NaN.
            if x < 0.0 {
                0.0
            } else if x > 1.0 {
                1.0
            } else {
                x
            }
        }),
        None => rgb255(default),
    }
}

/// `emitter_id(props)`.
pub fn emitter_id(props: &Map) -> u8 {
    let name = match props.get("emitter") {
        None | Some(Value::Null) => "NONE".to_string(),
        Some(v) => py_str(v).trim().to_uppercase(),
    };
    EMITTER_PRESETS.iter().position(|p| *p == name).unwrap_or(0) as u8
}

/// What an Effect's row is resolved from its properties (`_resolve_row`'s
/// Effect branch): authored, so it changes only when the Effect does.
#[derive(Clone, Debug, PartialEq)]
pub struct EffectLook {
    /// `str(effect_type).strip().upper()`.
    pub effect_type: String,
    /// The family of the authored type (the row's without a store).
    pub authored_family: u8,
    /// `effect_fire_variant` (FIRE or ORB: 0..4).
    pub variant: u8,
    /// `custom_gif` of a CUSTOM, and `custom_loop`.
    pub custom_gif: Option<String>,
    pub custom_loop: bool,
    pub preview: bool,
    /// `effect_params`: width, intensity, light intensity, light radius.
    pub params: [f32; 4],
    pub emitter: u8,
    /// `effect_emitter_params`: rate, scale, width, height.
    pub emitter_params: [f32; 4],
    pub emitter_tint: [f32; 3],
    pub skip: f32,
    pub haze: bool,
    pub colour: [f32; 3],
    pub light_colour: [f32; 3],
    pub light_enabled: bool,
    /// `sprite_size`: width, height.
    pub size: [f32; 2],
    /// `lifetime` as `_resolve_row` reads it (the row's without a store).
    pub lifetime: f32,
}

/// `effect_seed` (see the module notes).
pub const EFFECT_SEED: f32 = 1.0;

fn variant_of(props: &Map, key: &str, list: &[&str; 5]) -> u8 {
    let v = match props.get(key) {
        None => list[0].to_string(),
        Some(v) => py_str(v).replace('\\', "/"),
    };
    list.iter().position(|p| *p == v).unwrap_or(0) as u8
}

impl EffectLook {
    pub fn of(props: &Map) -> EffectLook {
        let effect_type = match props.get("effect_type") {
            None => "FIRE".to_string(),
            Some(v) => py_str(v).trim().to_uppercase(),
        };
        let family = match effect_type.as_str() {
            "EXPLOSION" => FAMILY_EXPLOSION,
            "ORB" => 2,
            "CUSTOM" => 3,
            "PARTICLES" => FAMILY_PARTICLES,
            _ => FAMILY_FIRE,
        };
        let variant = match effect_type.as_str() {
            "ORB" => variant_of(props, "orb_texture", &ORB_TEXTURES),
            "FIRE" => variant_of(props, "fire_texture", &FIRE_TEXTURES),
            _ => 0,
        };
        let width = py_max(0.01, effect_float(props, "width", 32.0));
        let height = py_max(
            0.01,
            effect_float(
                props,
                "height",
                if effect_type == "ORB" { 32.0 } else { 46.0 },
            ),
        );
        let intensity = py_max(0.0, effect_float(props, "intensity", 1.0));
        let light_intensity = py_max(0.0, effect_float(props, "light_intensity", 2.5));
        let light_radius = py_max(0.01, effect_float(props, "light_radius", 128.0));
        let lifetime = py_max(0.01, effect_float(props, "lifetime", 0.5));
        let light_colour = if effect_type == "FIRE" && (variant as usize) < FIRE_LIGHT.len() {
            rgb255(FIRE_LIGHT[variant as usize])
        } else if effect_type == "ORB" {
            rgb255(ORB_LIGHT)
        } else {
            effect_colour(props, "light_colour", [255, 165, 70])
        };
        EffectLook {
            authored_family: family,
            variant,
            custom_gif: (effect_type == "CUSTOM").then(|| match props.get("custom_gif") {
                None => String::new(),
                Some(v) => py_str(v),
            }),
            custom_loop: effect_bool(props, "custom_loop", true),
            preview: effect_bool(props, "preview", false),
            params: [
                width as f32,
                intensity as f32,
                light_intensity as f32,
                light_radius as f32,
            ],
            emitter: emitter_id(props),
            emitter_params: [
                py_max(0.0, py_min(1.0, effect_float(props, "emitter_rate", 1.0))) as f32,
                py_max(
                    EMITTER_SCALE_RANGE.0,
                    py_min(
                        EMITTER_SCALE_RANGE.1,
                        effect_float(props, "emitter_scale", 1.0),
                    ),
                ) as f32,
                width as f32,
                height as f32,
            ],
            emitter_tint: effect_colour(props, "emitter_tint", [255, 255, 255]),
            skip: py_max(0.0, py_min(0.9, effect_float(props, "explosion_skip", 0.0))) as f32,
            haze: match effect_type.as_str() {
                "FIRE" | "EXPLOSION" => effect_bool(props, "heat_haze", true),
                "PARTICLES" => effect_bool(props, "heat_haze", false),
                _ => false,
            },
            colour: effect_colour(props, "colour", [255, 110, 25]),
            light_colour,
            light_enabled: effect_bool(props, "light_enabled", true),
            size: [width as f32, height as f32],
            lifetime: lifetime as f32,
            effect_type,
        }
    }
}

/// One Effect's row: its look, its execution state and the frame's.
#[derive(Clone, Debug, PartialEq)]
pub struct EffectRender {
    pub thing: Handle,
    /// `pos` (`float32`).
    pub pos: [f32; 3],
    /// `hidden` (`bool(props.get('hidden'))`): not drawn (it still lights).
    pub hidden: bool,
    pub look: EffectLook,
    /// `effect_type` (the family), `effect_lifetime`, `effect_spawn_time`
    /// (the clock origin for an Effect with no playback start),
    /// `effect_phase`, `effect_active`.
    pub family: u8,
    pub lifetime: f32,
    pub spawn: f64,
    pub phase: f32,
    pub active: bool,
    /// The frame's: `effect_elapsed`, `effect_alive`, and the light
    /// (`light_enabled`, `light_params[0]`; its radius is `look.params[3]`).
    pub elapsed: f32,
    pub alive: bool,
    pub light_on: bool,
    pub light_intensity: f32,
}

impl EffectRender {
    /// The Effect in `row`, not yet told what it plays.
    fn of(world: &World, row: usize, origin: f64) -> EffectRender {
        let t = &world.things;
        let p = t.pos[row];
        EffectRender {
            thing: t.handle(row),
            pos: [p.x as f32, p.y as f32, p.z as f32],
            hidden: t.hidden(row),
            look: EffectLook::of(&t.props[row]),
            family: 0,
            lifetime: 0.5,
            spawn: origin,
            phase: 0.0,
            active: false,
            elapsed: 0.0,
            alive: false,
            light_on: false,
            light_intensity: 0.0,
        }
    }

    /// Its light as a renderer's light row (`scene::LightRow`: source and
    /// intensity, colour and radius, then a point light's empty box).
    pub fn light_row(&self) -> Option<[f32; 16]> {
        if !self.light_on {
            return None;
        }
        let [x, y, z] = self.pos;
        let [r, g, b] = self.look.light_colour;
        Some([
            x,
            y,
            z,
            self.light_intensity,
            r,
            g,
            b,
            self.look.params[3],
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
        ])
    }
}

/// The Effect rows of a frame (the entity table's Effect columns).
#[derive(Debug, Default)]
pub struct EffectTable {
    pub rows: Vec<EffectRender>,
    /// Those drawn elsewhere than they are ([`EffectTable::place`]).
    placed: BTreeSet<Handle>,
    /// The render clock's origin (`_CLOCK_ORIGIN`): an Effect with no
    /// playback start animates from it.
    pub origin: f64,
    /// Moves when a row's look or execution state changes.
    pub version: u64,
    /// Moves when a row starts or stops being drawn, or its light does.
    pub alive_version: u64,
    /// Moves when any Effect light changes (its flash, a fire's flicker).
    pub light_version: u64,
    /// Whether the rows were ever read, and where each thing's is, by slot.
    read: bool,
    by_slot: FastMap<u32, u32>,
    store_generation: Option<u64>,
    /// Whether the last advance was Play's.
    runtime: bool,
}

impl EffectTable {
    pub fn new(origin: f64) -> EffectTable {
        EffectTable {
            origin,
            ..Default::default()
        }
    }

    /// Bring the rows up to date: every Effect afresh when things came or
    /// went (or `changed` is `None`), else only the things in `changed`
    /// (thing slots, from the things journal); then the execution columns
    /// from `store` when its generation moved. Returns whether anything
    /// changed.
    pub fn sync(
        &mut self,
        world: &World,
        store: Option<&EffectStore>,
        changed: Option<&[u32]>,
    ) -> bool {
        let t = &world.things;
        let mut moved = false;
        // An Effect came or went (a blast's fireball spawned, a burnt one
        // removed): its row alone.
        let full = changed.is_none() || !self.read;
        if let (false, Some(slots)) = (full, changed) {
            let live = |s: u32| {
                let effect = |r: &usize| t.kinds[*r] == Kind::Effect;
                t.slot_row(s).filter(effect).map(|r| t.handle(r))
            };
            let known = |me: &Self, s: u32| {
                let at = me.by_slot.get(&s);
                at.map(|&i| me.rows[i as usize].thing)
            };
            let news = |me: &Self, s: &u32| known(me, *s) != live(*s);
            if slots.iter().any(|s| news(self, s)) {
                self.rows.retain(|o| t.row(o.thing).is_some());
                self.index();
                for &s in slots.iter() {
                    if !news(self, &s) {
                        continue;
                    }
                    // (Its kind may have changed.)
                    self.rows.retain(|o| o.thing.slot != s);
                    if let Some(row) = live(s).and_then(|h| t.row(h)) {
                        let before = |o: &EffectRender| t.row(o.thing) < Some(row);
                        let at = self.rows.partition_point(before);
                        let mut new = EffectRender::of(world, row, self.origin);
                        Self::unstored(&mut new, self.origin);
                        self.rows.insert(at, new);
                    }
                    self.index();
                }
                self.store_generation = None;
                moved = true;
            }
        }
        if full {
            self.read = true;
            let mut rows = Vec::new();
            for r in t.of_kind(Kind::Effect) {
                let h = t.handle(r);
                let row = EffectRender::of(world, r, self.origin);
                // Keep the execution state of a row that was there.
                let row = match self.rows.iter().find(|o| o.thing == h) {
                    Some(old) => EffectRender {
                        family: old.family,
                        lifetime: old.lifetime,
                        spawn: old.spawn,
                        phase: old.phase,
                        active: old.active,
                        ..row
                    },
                    None => {
                        moved = true;
                        let mut row = row;
                        Self::unstored(&mut row, self.origin);
                        row
                    }
                };
                rows.push(row);
            }
            if rows != self.rows {
                moved = true;
                self.rows = rows;
            }
            self.index();
            self.store_generation = None;
        } else if let Some(slots) = changed {
            for &s in slots {
                let Some(r) = t.slot_row(s) else { continue };
                let Some(&i) = self.by_slot.get(&s) else {
                    continue;
                };
                let row = &mut self.rows[i as usize];
                let p = t.pos[r];
                let pos = [p.x as f32, p.y as f32, p.z as f32];
                let look = EffectLook::of(&t.props[r]);
                let hidden = t.hidden(r);
                if row.pos != pos || row.look != look || row.hidden != hidden {
                    row.pos = pos;
                    row.look = look;
                    row.hidden = hidden;
                    moved = true;
                    self.store_generation = None;
                }
            }
        }
        match store {
            Some(store) => {
                if self.store_generation != Some(store.generation) {
                    self.store_generation = Some(store.generation);
                    for row in &mut self.rows {
                        let Some(s) = store.row(row.thing) else {
                            // A row the store does not hold keeps what the
                            // resolve gave it.
                            continue;
                        };
                        let family = s.family;
                        let lifetime = s.lifetime.max(0.01);
                        let spawn = if s.spawn_time > 0.0 {
                            s.spawn_time
                        } else {
                            self.origin
                        };
                        let phase = s.phase.clamp(0.0, 1.0);
                        if (row.family, row.lifetime, row.spawn, row.phase, row.active)
                            != (family, lifetime, spawn, phase, s.active)
                        {
                            row.family = family;
                            row.lifetime = lifetime;
                            row.spawn = spawn;
                            row.phase = phase;
                            row.active = s.active;
                            moved = true;
                        }
                    }
                }
            }
            None => {
                if self.store_generation.is_some() || full {
                    self.store_generation = None;
                    for row in &mut self.rows {
                        Self::unstored(row, self.origin);
                    }
                }
            }
        }
        if moved {
            self.version += 1;
        }
        moved
    }

    /// Draw the Effects that are on their way (a burning barrel's fire, one a
    /// lift carries) where [`crate::motion`] has them, and those that have
    /// come where they are. After [`EffectTable::sync`].
    pub fn place(&mut self, world: &World, motion: Option<&crate::motion::Motion>) {
        let t = &world.things;
        let was = std::mem::take(&mut self.placed);
        let mut changed = false;
        let mut put = |rows: &mut [EffectRender], h: Handle, at: [f64; 3]| {
            let row = self.by_slot.get(&h.slot).map(|&i| &mut rows[i as usize]);
            let Some(row) = row.filter(|r| r.thing == h) else {
                return false;
            };
            let at = at.map(|v| v as f32);
            changed |= std::mem::replace(&mut row.pos, at) != at;
            true
        };
        for (h, d) in motion.into_iter().flat_map(|m| m.things()) {
            if put(&mut self.rows, h, d.at) {
                self.placed.insert(h);
            }
        }
        for h in was {
            if let Some(r) = t.row(h).filter(|_| !self.placed.contains(&h)) {
                put(&mut self.rows, h, t.pos[r].to_array());
            }
        }
        self.version += u64::from(changed);
    }

    /// Where each row's thing is among them.
    fn index(&mut self) {
        self.by_slot.clear();
        let slots = self.rows.iter().map(|r| r.thing.slot);
        self.by_slot.extend(slots.zip(0..));
    }

    /// The execution state of a row with no store (the editor): its
    /// authored family and lifetime, no playback start, playing unless an
    /// EXPLOSION; its phase from its look (Python's is a random draw per
    /// Effect object, see `effect_entity.Effect`).
    fn unstored(row: &mut EffectRender, origin: f64) {
        row.family = row.look.authored_family;
        row.lifetime = row.look.lifetime;
        row.spawn = origin;
        row.phase = 0.0;
        row.active = row.family != FAMILY_EXPLOSION;
    }

    /// Whether any Effect is drawn (the passes have work).
    pub fn any_alive(&self) -> bool {
        self.rows.iter().any(|r| r.alive)
    }

    /// Whether the frame's state moves with the clock: an explosion playing
    /// or a fire burning (its flicker, its animation).
    pub fn animating(&self) -> bool {
        self.rows.iter().any(|r| r.alive)
    }

    /// `_advance_effects(effect_runtime)` at `now`: each row's elapsed time,
    /// whether it is drawn, and its light. `runtime`: Play (an explosion
    /// plays on its own clock); the editor shows FIRE-likes and a Preview.
    pub fn advance(&mut self, now: f64, runtime: bool) {
        let origin = self.origin;
        let mut alive_moved = self.runtime != runtime;
        self.runtime = runtime;
        let mut lights_moved = false;
        // The editor: an explosion played from the panel runs as in a game,
        // and the frozen Preview stands aside while it does.
        let playing_any = !runtime
            && self
                .rows
                .iter()
                .any(|r| r.family == FAMILY_EXPLOSION && r.active);
        let mut frame: Vec<(f32, Option<bool>, bool)> = Vec::with_capacity(self.rows.len());
        for row in &self.rows {
            let explosion = row.family == FAMILY_EXPLOSION;
            let lifetime = row.lifetime.max(0.01);
            frame.push(if runtime {
                let e = py_max(now - row.spawn, 0.0) as f32;
                (e, Some(explosion && row.active && e < lifetime), false)
            } else {
                let mut e = if explosion {
                    0.0f32
                } else {
                    (now - origin) as f32
                };
                let mut preview = explosion && row.look.preview;
                let mut active = None;
                if playing_any {
                    let playing = explosion && row.active;
                    if playing {
                        e = py_max(now - row.spawn, 0.0) as f32;
                        preview = false;
                    }
                    active = Some(playing && e < lifetime);
                }
                (e, active, preview)
            });
        }
        if !runtime && !frame.iter().any(|f| f.1 == Some(true)) {
            // Played out (or none played): as if idle.
            for f in &mut frame {
                f.1 = None;
            }
        }
        for (row, (elapsed, explosion_active, preview)) in self.rows.iter_mut().zip(frame) {
            let explosion = row.family == FAMILY_EXPLOSION;
            let lifetime = row.lifetime.max(0.01);
            // The light: an explosion's flash while it plays; a fire's flicker.
            let (light_on, light_intensity) = if explosion {
                match explosion_active {
                    Some(play) => {
                        let scale = if play {
                            explosion_light_scale(elapsed as f64, lifetime as f64)
                        } else {
                            0.0
                        };
                        (
                            row.look.light_enabled && scale > 0.0,
                            (row.look.params[2] as f64 * scale) as f32,
                        )
                    }
                    None => (false, row.look.params[2]),
                }
            } else {
                let f = flicker(EFFECT_SEED, elapsed + row.phase);
                (
                    row.look.light_enabled,
                    row.look.params[2] * (0.78 + 0.38 * f),
                )
            };
            let elapsed = if preview {
                lifetime * EXPLOSION_PREVIEW_T as f32
            } else {
                elapsed
            };
            let alive = !explosion || explosion_active == Some(true) || preview;
            if alive != row.alive {
                alive_moved = true;
            }
            if (light_on, light_intensity) != (row.light_on, row.light_intensity) {
                lights_moved = true;
            }
            row.elapsed = elapsed;
            row.alive = alive;
            row.light_on = light_on;
            row.light_intensity = light_intensity;
        }
        if alive_moved {
            self.alive_version += 1;
        }
        if lights_moved {
            self.light_version += 1;
        }
    }

    /// `explosion_rows(table, slots, camera_xz, clock_origin)` of the live
    /// EXPLOSIONs (`EXPLOSION_INSTANCE_LAYOUT`), farthest from `camera_xz`
    /// first (`None`: in row order).
    pub fn explosion_rows(&self, camera_xz: Option<(f64, f64)>) -> Vec<[f32; EXPLOSION_FLOATS]> {
        let mut rows: Vec<[f32; EXPLOSION_FLOATS]> = self
            .rows
            .iter()
            .filter(|r| r.family == FAMILY_EXPLOSION && r.alive && !r.hidden)
            .map(|r| {
                let [x, y, z] = r.pos;
                let [cr, cg, cb] = r.look.colour;
                [
                    x,
                    y,
                    z,
                    py_mod(r.spawn - self.origin, EXPLOSION_TIME_WRAP) as f32,
                    r.look.params[0],
                    r.look.size[1],
                    r.look.params[1],
                    r.lifetime,
                    EFFECT_SEED,
                    if r.look.preview && !r.active {
                        1.0
                    } else {
                        0.0
                    },
                    r.look.skip,
                    if r.look.haze { 1.0 } else { 0.0 },
                    cr,
                    cg,
                    cb,
                    0.0,
                ]
            })
            .collect();
        if let (Some((cx, cz)), true) = (camera_xz, rows.len() > 1) {
            let far = |row: &[f32; EXPLOSION_FLOATS]| {
                let (dx, dz) = (row[0] as f64 - cx, row[2] as f64 - cz);
                -(dx * dx + dz * dz)
            };
            rows.sort_by(|a, b| far(a).total_cmp(&far(b)));
        }
        rows
    }

    /// Whether any of the explosion `rows` leaves heat haze (`any_haze`).
    pub fn any_haze(rows: &[[f32; EXPLOSION_FLOATS]]) -> bool {
        rows.iter().any(|r| r[11] > 0.0)
    }

    /// `draw_particles_instanced`'s emitter rows at `now`: every Effect with
    /// an emitter that is drawn -- a looping one while its Effect is alive,
    /// a burst (an EXPLOSION's) from its trigger until its particles have
    /// died -- farthest from `camera_xz` first.
    pub fn particle_rows(
        &self,
        now: f64,
        camera_xz: Option<(f64, f64)>,
    ) -> Vec<[f32; PARTICLE_FLOATS]> {
        let mut out: Vec<&EffectRender> = self
            .rows
            .iter()
            .filter(|r| r.look.emitter != 0 && !r.hidden)
            .filter(|r| {
                if r.family == FAMILY_EXPLOSION {
                    if r.active {
                        let since = now - r.spawn;
                        since >= 0.0 && since < preset_life(r.look.emitter) * PARTICLE_BURST_WINDOW
                    } else {
                        r.alive
                    }
                } else {
                    r.alive
                }
            })
            .collect();
        if let (Some((cx, cz)), true) = (camera_xz, out.len() > 1) {
            // `float32` arithmetic (the position column less a Python float).
            let (cx, cz) = (cx as f32, cz as f32);
            let far = |r: &EffectRender| {
                let (dx, dz) = (r.pos[0] - cx, r.pos[2] - cz);
                -(dx * dx + dz * dz)
            };
            out.sort_by(|a, b| far(a).total_cmp(&far(b)));
        }
        out.iter()
            .map(|r| {
                let p = &r.look.emitter_params;
                let burst = r.family == FAMILY_EXPLOSION;
                let mode = if burst {
                    if r.look.preview && !r.active {
                        2.0
                    } else {
                        1.0
                    }
                } else {
                    0.0
                };
                let lift = if r.family == FAMILY_PARTICLES {
                    0.0
                } else if burst {
                    PARTICLE_BURST_LIFT
                } else {
                    PARTICLE_HOST_LIFT
                };
                let [tr, tg, tb] = r.look.emitter_tint;
                let [lr, lg, lb] = r.look.light_colour;
                [
                    r.pos[0],
                    r.pos[1],
                    r.pos[2],
                    EFFECT_SEED,
                    r.look.emitter as f32,
                    (p[0] * PARTICLES_PER_EMITTER as f32).round_ties_even(),
                    p[1],
                    mode,
                    p[2],
                    p[3],
                    py_mod(r.spawn - self.origin, PARTICLE_TIME_WRAP) as f32,
                    lift,
                    tr,
                    tg,
                    tb,
                    if r.look.light_enabled { 1.0 } else { 0.0 },
                    lr,
                    lg,
                    lb,
                    0.0,
                ]
            })
            .collect()
    }

    /// `haze_rows(table, slots, camera_xz)`: the live FIREs and (Rust only)
    /// PARTICLES with heat haze
    /// nearer than `HAZE_DISTANCE` across the floor, in row order.
    pub fn haze_rows(&self, camera_xz: Option<(f64, f64)>) -> Vec<[f32; HAZE_FLOATS]> {
        let reach = (HAZE_DISTANCE * HAZE_DISTANCE) as f32;
        self.rows
            .iter()
            .filter(|r| matches!(r.family, FAMILY_FIRE | FAMILY_PARTICLES))
            .filter(|r| r.alive && r.look.haze && !r.hidden)
            .filter(|r| match camera_xz {
                None => true,
                Some((cx, cz)) => {
                    let (dx, dz) = (r.pos[0] - cx as f32, r.pos[2] - cz as f32);
                    dx * dx + dz * dz < reach
                }
            })
            .map(|r| {
                [
                    r.pos[0],
                    r.pos[1],
                    r.pos[2],
                    EFFECT_SEED,
                    r.look.size[0],
                    r.look.size[1],
                ]
            })
            .collect()
    }

    /// The render clock wrapped for the shaders' `uTime`.
    pub fn shader_time(&self, now: f64) -> f32 {
        py_mod(now - self.origin, EXPLOSION_TIME_WRAP) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn light_scale_flashes_then_fades_out() {
        assert_eq!(explosion_light_scale(0.0, 0.9), 3.0);
        assert!(explosion_light_scale(0.3, 0.9) > 0.99);
        assert_eq!(explosion_light_scale(0.9, 0.9), 0.0);
        assert_eq!(explosion_light_scale(0.1, 0.0), 0.0);
    }

    #[test]
    fn python_mod_is_positive_and_never_negative_zero() {
        assert_eq!(py_mod(-1.0, 4096.0), 4095.0);
        assert_eq!(py_mod(-0.0, 4096.0).to_bits(), 0.0f64.to_bits());
        assert_eq!(py_mod(5000.0, 4096.0), 904.0);
    }

    #[test]
    fn fire_frame_searches_right_and_holds_the_last() {
        let c = [0.1f32, 0.2, 0.3];
        assert_eq!(fire_frame(0.0, 0.0, &c, true), 0);
        assert_eq!(fire_frame(0.1, 0.0, &c, true), 1);
        assert_eq!(fire_frame(0.35, 0.0, &c, true), 0);
        assert_eq!(fire_frame(0.35, 0.0, &c, false), 2);
    }

    #[test]
    fn numpy_sine_is_close_to_libm() {
        for i in 0..2000 {
            let x = i as f32 * 37.77 - 30000.0;
            assert!((numpy_sinf(x) - det::sin(x)).abs() < 1e-6, "{x}");
        }
    }

    #[test]
    fn look_reads_defaults_and_clamps() {
        let mut p = Map::new();
        p.insert("effect_type", Value::Str("explosion".into()));
        p.insert("emitter", Value::Str("sparks".into()));
        p.insert("explosion_skip", Value::Float(3.0));
        p.insert("emitter_rate", Value::Float(f64::NAN));
        let l = EffectLook::of(&p);
        assert_eq!(l.authored_family, FAMILY_EXPLOSION);
        assert_eq!(l.emitter, 3);
        assert_eq!(l.skip, 0.9);
        assert_eq!(l.emitter_params[0], 1.0);
        assert_eq!(l.size, [32.0, 46.0]);
        assert!(l.haze);
        assert_eq!(l.colour, [1.0, 110.0 / 255.0, 25.0 / 255.0]);
    }

    /// Hot air alone: an emitter shimmers when it is ticked, never by itself.
    #[test]
    fn an_emitter_has_heat_haze_when_asked() {
        let mut p = Map::new();
        p.insert("effect_type", Value::Str("PARTICLES".into()));
        assert!(!EffectLook::of(&p).haze);
        p.insert("heat_haze", Value::Bool(true));
        assert!(EffectLook::of(&p).haze);
        p.insert("effect_type", Value::Str("ORB".into()));
        assert!(!EffectLook::of(&p).haze);
    }
}
