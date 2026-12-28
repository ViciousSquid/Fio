//! Advanced's numbers that are data, not GPU work: the tone curve, the
//! exposure an indoor frame is given, a display colour as the scene value
//! the tone curve brings back to it. Ports of `engine/hd_graphics.py` and
//! `engine/renderer/hd_high/hdr.py` (`display_to_scene`), checked against
//! values taken from them.
//!
//! The exposure is worked out when the lamps or the map's ambient change
//! (the renderer keys it on the light table's version), never per frame.

/// `POINT_LIGHT_GAIN`: a lamp's light on a white surface facing it.
pub const POINT_LIGHT_GAIN: f64 = 3.0;
/// `EMISSIVE_GAIN`: emissive surfaces glow at this many times their colour.
pub const EMISSIVE_GAIN: f64 = 5.0;
/// `TYPICAL_ALBEDO`, `LAMP_KEY_FALLOFF`, `LAMP_FACING`, `MID_GREY`,
/// `INDOOR_LATITUDE`, `TONE_WHITE`.
pub const TYPICAL_ALBEDO: f64 = 0.2;
pub const LAMP_KEY_FALLOFF: f64 = 0.75;
pub const LAMP_FACING: f64 = 0.8;
pub const MID_GREY: f64 = 0.18;
pub const INDOOR_LATITUDE: f64 = 1.25;
pub const TONE_WHITE: f64 = 4.0;
/// `hdr._DISPLAY_CEILING`.
pub const DISPLAY_CEILING: f64 = 0.97;
/// `Environment` defaults: surface roughness and metalness without a
/// material map.
pub const ROUGHNESS: f32 = 0.82;
pub const METALNESS: f32 = 0.0;

/// The look's defaults (`hd_graphics.FIELDS`): exposure compensation (EV),
/// bloom, tint, saturation, contrast, vignette, grain.
pub const EXPOSURE_EV: f64 = 0.0;
pub const BLOOM: f64 = 0.10;
pub const AO: f64 = 1.0;
pub const SATURATION: f32 = 1.04;
pub const CONTRAST: f32 = 1.05;
pub const VIGNETTE: f32 = 0.22;
pub const GRAIN: f32 = 0.012;

pub fn luminance(c: [f64; 3]) -> f64 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

pub fn to_linear(c: [f64; 3]) -> [f64; 3] {
    c.map(|v| v.max(0.0).powf(2.2))
}

/// The compose pass's tone curve (extended Reinhard), one channel.
pub fn tone(x: f64) -> f64 {
    let x = x.max(0.0);
    (x * (1.0 + x / (TONE_WHITE * TONE_WHITE)) / (1.0 + x)).min(1.0)
}

/// The linear scene value the tone curve maps to `display_linear`.
pub fn scene_value_for(display_linear: f64) -> f64 {
    let (mut low, mut high) = (0.0f64, 64.0f64);
    for _ in 0..60 {
        let middle = (low + high) * 0.5;
        if tone(middle) < display_linear {
            low = middle;
        } else {
            high = middle;
        }
    }
    (low + high) * 0.5
}

/// `KEY_VALUE`: the scene value that tone-maps to mid grey.
pub fn key_value() -> f64 {
    scene_value_for(MID_GREY)
}

/// One lamp for the exposure: `(intensity, radius, linear rgb)`.
pub type Lamp = (f64, f64, [f64; 3]);

/// `lamp_light`: the light a map's lamps put on an average surface in
/// their reach, lamps counted by the floor they cover.
pub fn lamp_light(lamps: impl IntoIterator<Item = Lamp>) -> f64 {
    let (mut total, mut weight) = (0.0, 0.0);
    for (intensity, radius, colour) in lamps {
        if radius <= 0.0 || intensity <= 0.0 {
            continue;
        }
        let area = radius * radius;
        total += area * (intensity * LAMP_KEY_FALLOFF).powf(2.2) * luminance(colour);
        weight += area;
    }
    if weight <= 0.0 {
        return 0.0;
    }
    total / weight * POINT_LIGHT_GAIN * LAMP_FACING
}

/// `scene_light` without sky or sun: the map's ambient (display 0..1) and
/// its lamps' light.
pub fn indoor_light(ambient: [f64; 3], lamps: f64) -> f64 {
    luminance(to_linear(ambient)) + lamps
}

/// `classic_exposure`: an HD frame as bright as classic Fio.
pub fn classic_exposure() -> f64 {
    1.0 / (POINT_LIGHT_GAIN * (MID_GREY / key_value()))
}

/// `base_exposure(light, indoor=True)`: held within `INDOOR_LATITUDE` of
/// classic brightness.
pub fn indoor_exposure(light: f64) -> f64 {
    let reflected = TYPICAL_ALBEDO * light;
    let classic = classic_exposure();
    if !(reflected.is_finite() && reflected > 1e-6) {
        return classic;
    }
    (key_value() / reflected).clamp(classic / INDOOR_LATITUDE, classic * INDOOR_LATITUDE)
}

/// `PANORAMA_SKY_GAIN`: a panorama's linear colour as daylight.
pub const PANORAMA_SKY_GAIN: f64 = 4.0;
/// `SUN_SHARE`, `EXPOSURE_RANGE`, `INDOOR_DEFAULT_EXPOSURE`.
pub const SUN_SHARE: f64 = 0.5;
pub const EXPOSURE_RANGE: (f64, f64) = (0.15, 6.0);
pub const INDOOR_DEFAULT_EXPOSURE: f64 = 1.0;

/// `scene_light`: light on a typical surface from the sky (its irradiance
/// on an upward surface), the sun's share, the map's ambient (display) and
/// the lamps' light (`lamp_light`, already worked out).
pub fn scene_light(
    sky_irradiance: [f64; 3],
    sun_radiance: [f64; 3],
    sun_elevation: f64,
    ambient: [f64; 3],
    lamps: f64,
) -> f64 {
    let sun = luminance(sun_radiance) * sun_elevation.to_radians().sin().max(0.0) * SUN_SHARE;
    luminance(sky_irradiance) + sun + luminance(to_linear(ambient)) + lamps
}

/// `base_exposure(light)` under a sky: a typical surface on mid grey,
/// within `EXPOSURE_RANGE`.
pub fn outdoor_exposure(light: f64) -> f64 {
    let reflected = TYPICAL_ALBEDO * light;
    if !(reflected.is_finite() && reflected > 1e-6) {
        return INDOOR_DEFAULT_EXPOSURE;
    }
    (key_value() / reflected).clamp(EXPOSURE_RANGE.0, EXPOSURE_RANGE.1)
}

/// The base exposure between the indoor and the outdoor one by how much
/// sky is over the view point (`_env_update_exposure`).
pub fn open_exposure(indoor: f64, outdoor: f64, openness: f64) -> f64 {
    (indoor.ln() * (1.0 - openness) + outdoor.ln() * openness).exp()
}

/// `final_exposure`: base times `2 ** EV`.
pub fn final_exposure(base: f64, ev: f64) -> f64 {
    base * 2f64.powf(ev)
}

/// `hdr.display_to_scene`: the *linear* scene value the compose pass's tone
/// curve, at exposure `base`, brings back to display colour `c`.
pub fn display_to_scene(c: [f64; 3], base: f64) -> [f64; 3] {
    let w2 = TONE_WHITE * TONE_WHITE;
    c.map(|v| {
        let f = v.max(0.0).powf(2.2).min(DISPLAY_CEILING);
        let b = 1.0 - f;
        let x = (-b + (b * b + 4.0 * f / w2).sqrt()) * (w2 * 0.5);
        x.max(0.0) / base.max(1e-6)
    })
}

/// What a reflection finds indoors (no sky): the environment map's one
/// colour, `TYPICAL_ALBEDO * luminance(to_linear(ambient + 0.1))`.
pub fn indoor_ground(ambient: [f64; 3]) -> f64 {
    TYPICAL_ALBEDO * luminance(to_linear(ambient.map(|a| a + 0.1)))
}

/// What Advanced is (`hd_graphics.HD_HIGH`): the sun's shadow map size,
/// the sample counts of the ambient occlusion and reflection passes, and
/// which effects are on. One configuration, as in Python; `--hd-preset`
/// replaces values of it for one run (as `hd_graphics.apply`'s *preset*
/// does, for measuring an effect).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HdPreset {
    pub shadow_size: u32,
    pub ambient_occlusion: f64,
    pub bloom: f64,
    pub fxaa: bool,
    pub reflections: bool,
    pub parallax: f64,
    pub sun_shafts: f64,
    pub cloud_shadows: f64,
    pub ao_taps: u32,
    pub ssr_steps: u32,
}

/// `hd_graphics.HD_HIGH`.
pub const HD_HIGH: HdPreset = HdPreset {
    shadow_size: 2048,
    ambient_occlusion: 1.0,
    bloom: 1.0,
    fxaa: true,
    reflections: true,
    parallax: 1.0,
    sun_shafts: 1.0,
    cloud_shadows: 1.0,
    ao_taps: 12,
    ssr_steps: 32,
};

impl Default for HdPreset {
    fn default() -> HdPreset {
        HD_HIGH
    }
}

impl HdPreset {
    /// `HD_HIGH` with `key=value` pairs (comma separated) replacing its
    /// values, as `--hd-preset bloom=0,reflections=0` gives them. An unknown
    /// key or a value that does not parse is an error naming it.
    pub fn parse(text: &str) -> Result<HdPreset, String> {
        let mut p = HD_HIGH;
        for item in text.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            let (k, v) = item
                .split_once('=')
                .ok_or_else(|| format!("{item}: expected key=value"))?;
            let (k, v) = (k.trim(), v.trim());
            let num = || {
                v.parse::<f64>()
                    .map_err(|_| format!("{k}: not a number: {v}"))
            };
            let flag = || match v.to_ascii_lowercase().as_str() {
                "1" | "true" | "on" | "yes" => Ok(true),
                "0" | "false" | "off" | "no" => Ok(false),
                _ => Err(format!("{k}: not a switch: {v}")),
            };
            match k {
                "shadow_size" => p.shadow_size = num()? as u32,
                "ambient_occlusion" => p.ambient_occlusion = num()?,
                "bloom" => p.bloom = num()?,
                "fxaa" => p.fxaa = flag()?,
                "reflections" => p.reflections = flag()?,
                "parallax" => p.parallax = num()?,
                "sun_shafts" => p.sun_shafts = num()?,
                "cloud_shadows" => p.cloud_shadows = num()?,
                "ao_taps" => p.ao_taps = num()? as u32,
                "ssr_steps" => p.ssr_steps = num()? as u32,
                _ => return Err(format!("unknown HD preset key: {k}")),
            }
        }
        Ok(p)
    }
}

/// `Environment.bloom_threshold`: bloom starts at this exposed brightness.
pub const BLOOM_THRESHOLD: f64 = 1.0;
/// `Environment.ao_radius` (world units).
pub const AO_RADIUS: f64 = 56.0;
/// `postfx.BLOOM_LEVELS`, `BLOOM_GAIN`: the chain starts at a quarter of
/// the frame and halves from there.
pub const BLOOM_LEVELS: usize = 5;
pub const BLOOM_GAIN: f64 = 6.0 / 5.0;
/// `postfx.REFLECTION_MAX_LOD`: the roughest level of the frame the
/// reflections read.
pub const REFLECTION_MAX_LOD: u32 = 6;

/// The post-processing an Advanced frame gets, as `hd_graphics.apply`
/// writes it onto the `Environment`: the look's bloom and ambient
/// occlusion times the preset's, the preset's sample counts and switches,
/// and the sun's shafts while the sky has a sun.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Effects {
    /// `env.bloom` (0: no bloom chain).
    pub bloom: f64,
    /// `env.ambient_occlusion` (0: no occlusion pass).
    pub ambient_occlusion: f64,
    /// `ao_taps` clamped to 4..16, as `_postfx_resolve` takes it.
    pub ao_taps: u32,
    pub reflections: bool,
    /// `ssr_steps` clamped to 8..48.
    pub ssr_steps: u32,
    /// `env.sun_shafts`: 0.35 times the preset's while there is a sun.
    pub sun_shafts: f64,
    pub fxaa: bool,
}

impl Effects {
    pub fn new(look: &Look, preset: &HdPreset) -> Effects {
        Effects {
            bloom: look.bloom * preset.bloom,
            ambient_occlusion: look.ao * preset.ambient_occlusion,
            ao_taps: preset.ao_taps.clamp(4, 16),
            reflections: preset.reflections,
            ssr_steps: preset.ssr_steps.clamp(8, 48),
            sun_shafts: if look.sun.is_some() {
                0.35 * preset.sun_shafts
            } else {
                0.0
            },
            fxaa: preset.fxaa,
        }
    }

    /// Whether the resolve pass runs (`_postfx_resolve`: occlusion or
    /// reflections).
    pub fn resolves(&self) -> bool {
        self.ambient_occlusion > 0.0 || self.reflections
    }
}

/// `Environment.sun_direction`: the unit vector toward the sun.
pub fn sun_direction(azimuth: f64, elevation: f64) -> [f64; 3] {
    let a = azimuth.to_radians();
    let e = elevation.clamp(1.0, 89.5).to_radians();
    let c = e.cos();
    [a.sin() * c, e.sin(), a.cos() * c]
}

/// `Environment.sun_radiance` for a sky with a sun: linear sunlight on a
/// surface facing it, from the authored colour or the atmosphere's own
/// extinction toward the sun, times the intensity.
pub fn sun_radiance(hd: &fio_sim::hd_sky::HdSky) -> [f64; 3] {
    let colour = match hd.sun_color {
        Some(c) => c,
        None => {
            let zenith = (90.0 - hd.sun_elevation.clamp(1.0, 89.5)).to_radians();
            let inv = 1.0 / (zenith.cos() + 0.15 * (93.885 - zenith.to_degrees()).powf(-1.253));
            let beta_r = [
                5.804542996261093e-6,
                1.3562911419845635e-5,
                3.0265902468824876e-5,
            ];
            let beta_m = [
                1.8399918514433978e14,
                2.7798023919660528e14,
                4.0790479543861094e14,
            ];
            let c: [f64; 3] = std::array::from_fn(|i| {
                let r = beta_r[i] * hd.rayleigh;
                let m = 0.434 * (0.2 * hd.turbidity) * 10e-18 * beta_m[i] * hd.mie;
                (-(r * 8.4e3 * inv + m * 1.25e3 * inv)).exp()
            });
            let top = c[0].max(c[1]).max(c[2]).max(1e-6);
            c.map(|v| 0.35 + 0.65 * (v / top))
        }
    };
    colour.map(|v| v * hd.sun_intensity)
}

/// Classic's light of `sun` on a surface that faces it, in display units as a
/// lamp's is: its colour at `strength` when the sun's Intensity is the usual
/// 3.4, and less or more as that is (a sky cycle's evening).
pub fn classic_sun(sun: &Sun, strength: f64) -> [f32; 3] {
    sun.rgb
        .map(|v| ((v / 3.4).max(0.0).powf(1.0 / 2.2) * strength) as f32)
}

/// The finish a 3D view is drawn with: of the map's HD sky settings
/// (`hd_graphics.sky_settings`, as `apply` hands them to the compose pass)
/// the exposure compensation, white balance, saturation, contrast,
/// vignette and grain; and Classic's frame tint of a sky cycle's moment
/// (`Frame.classic_tint`, drawn by `qt_game_view._draw_classic_tint`).
/// Made when the map's PlayerStarts or the cycle's look change, never per
/// frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    /// The finished picture times this, in display units (`hd_brightness`).
    pub brightness: f64,
    pub exposure_ev: f64,
    /// Linear light (`settings["tint"]`).
    pub tint: [f32; 3],
    pub saturation: f32,
    pub contrast: f32,
    pub vignette: f32,
    pub grain: f32,
    /// The map's ambient light, as the console's `ambient` gives one.
    pub ambient: [f64; 3],
    /// `hd_bloom`, `hd_ao`: the bloom's and the ambient occlusion's
    /// strength before the preset's (`Effects`).
    pub bloom: f64,
    pub ao: f64,
    /// The sun while the sky has one (`apply`: `sun_enabled`): toward it,
    /// and its radiance (`_env_sun_dir`, `_env_sun_rgb`).
    pub sun: Option<Sun>,
    /// How bright that sun is in Classic (`hd_sun_classic`); 0: not there.
    pub classic_sun: f64,
    /// Classic only, in Play with a sky cycle: the frame multiplied by it.
    pub classic_tint: Option<[f32; 3]>,
    /// The sky (`env.sky_mode`): what lights the world besides its lamps.
    pub sky: Sky,
    /// `env.haze`, `env.haze_falloff` (0 without a sky), the sun's
    /// elevation (for the exposure) and its shadow's strength.
    pub haze: f64,
    pub haze_falloff: f64,
    pub sun_elevation: f64,
    pub shadow_strength: f64,
    /// A procedural sky's own settings and light.
    pub atmosphere: Option<crate::atmosphere::Atmosphere>,
    /// The cloud layer, over any sky.
    pub clouds: Option<crate::clouds::Clouds>,
}

/// What the console asks of the picture in place of the map's own
/// (`r_brightness`, `r_contrast`, `r_exposure`), for this run of Fio.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Asked {
    pub brightness: Option<f64>,
    pub contrast: Option<f64>,
    pub exposure: Option<f64>,
}

impl Asked {
    /// `look` with what was asked for.
    pub fn of(&self, look: Look) -> Look {
        Look {
            brightness: self.brightness.unwrap_or(look.brightness),
            contrast: self.contrast.map_or(look.contrast, |v| v as f32),
            exposure_ev: self.exposure.unwrap_or(look.exposure_ev),
            ..look
        }
    }
}

/// `hd_graphics.SKY_MODES`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Sky {
    /// Indoors: no sky light at all.
    #[default]
    None,
    /// The map's panorama lights the world and is the environment map.
    Panorama,
    /// The atmosphere's sky (`crate::atmosphere`).
    Procedural,
}

impl Sky {
    pub fn of(mode: &str) -> Sky {
        match mode {
            fio_sim::hd_sky::SKY_PANORAMA => Sky::Panorama,
            fio_sim::hd_sky::SKY_PROCEDURAL => Sky::Procedural,
            _ => Sky::None,
        }
    }
}

fn field_default(key: &str) -> f64 {
    match fio_sim::hd_sky::field(key).map(|f| f.default) {
        Some(fio_sim::hd_sky::Default::Num(v)) => v,
        _ => 0.0,
    }
}

/// The sun of an HD sky that has one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sun {
    pub dir: [f64; 3],
    pub rgb: [f64; 3],
}

impl Default for Look {
    /// The look's defaults (`hd_graphics.FIELDS`), no Classic tint.
    fn default() -> Look {
        Look {
            brightness: 1.0,
            exposure_ev: EXPOSURE_EV,
            tint: [1.0; 3],
            saturation: SATURATION,
            contrast: CONTRAST,
            vignette: VIGNETTE,
            grain: GRAIN,
            ambient: [0.0; 3],
            bloom: BLOOM,
            ao: AO,
            sun: None,
            classic_sun: 0.0,
            classic_tint: None,
            sky: Sky::None,
            haze: 0.0,
            haze_falloff: field_default("hd_haze_falloff"),
            sun_elevation: field_default("hd_sun_elevation"),
            shadow_strength: 0.0,
            atmosphere: None,
            clouds: None,
        }
    }
}

impl Look {
    /// The look of HD sky settings `hd`, with a Classic tint.
    pub fn new(hd: &fio_sim::hd_sky::HdSky, classic_tint: Option<[f64; 3]>) -> Look {
        let sun = Sun {
            dir: sun_direction(hd.sun_azimuth, hd.sun_elevation),
            rgb: sun_radiance(hd),
        };
        Look {
            brightness: hd.brightness,
            exposure_ev: hd.exposure,
            tint: hd.tint.unwrap_or([1.0; 3]).map(|c| c as f32),
            saturation: hd.saturation as f32,
            contrast: hd.contrast as f32,
            vignette: hd.vignette as f32,
            grain: hd.grain as f32,
            ambient: hd.ambient_light(),
            bloom: hd.bloom,
            ao: hd.ao,
            sun: (hd.sun && hd.sky != fio_sim::hd_sky::SKY_NONE).then_some(sun),
            classic_sun: hd.sun_classic,
            classic_tint: classic_tint.map(|c| c.map(|v| v as f32)),
            sky: Sky::of(hd.sky),
            haze: if hd.sky != fio_sim::hd_sky::SKY_NONE {
                hd.haze
            } else {
                0.0
            },
            haze_falloff: hd.haze_falloff,
            sun_elevation: hd.sun_elevation,
            shadow_strength: if hd.sun && hd.sky != fio_sim::hd_sky::SKY_NONE {
                hd.shadow_strength
            } else {
                0.0
            },
            atmosphere: crate::atmosphere::Atmosphere::of(hd, sun.dir, sun.rgb),
            clouds: crate::clouds::Clouds::of(hd, sun.dir),
        }
    }
}

impl Look {
    /// The tint Advanced's compose pass takes: the brightness is in it, as
    /// linear light.
    pub fn compose_tint(&self) -> [f32; 3] {
        let k = self.brightness.powf(2.2) as f32;
        self.tint.map(|c| c * k)
    }

    /// What Classic's finished frame is multiplied by, if by anything: the
    /// sky cycle's tint, and in a player's own view (`own`: a portal's is
    /// seen in one) a brightness below 1.
    pub fn classic_frame(&self, own: bool) -> Option<[f32; 3]> {
        let k = if own {
            self.brightness.min(1.0) as f32
        } else {
            1.0
        };
        if k == 1.0 {
            return self.classic_tint;
        }
        Some(self.classic_tint.unwrap_or([1.0; 3]).map(|c| c * k))
    }

    /// What Classic's lamps, sun, ambient light and fog are multiplied by: a
    /// brightness above 1 (a finished frame can only be made darker).
    pub fn classic_gain(&self) -> f32 {
        self.brightness.max(1.0) as f32
    }
}

/// `Environment.shadow_range`: a world wider than twice this has its sun
/// map follow the view.
pub const SHADOW_RANGE: f64 = 9000.0;
/// `SHADOW_FOLLOW_STEP`: the steps (of the followed width) the map moves in.
pub const SHADOW_FOLLOW_STEP: f64 = 1.0 / 8.0;

/// The sun's view of the casters (`_env_sun_frame`): world to its map's
/// clip space (column-major, x and y -1..1 with y up, depth 0..1), and the
/// world units a texel covers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SunFrame {
    pub matrix: [f32; 16],
    pub texel: f64,
}

/// Whether the world between `low` and `high` is too wide for one sun map:
/// [`sun_frame`] then goes with the view point.
pub fn sun_follows(low: [f64; 3], high: [f64; 3]) -> bool {
    (high[0] - low[0]).max(high[2] - low[2]) > 2.0 * SHADOW_RANGE
}

/// `_env_sun_frame`: an orthographic box around `low`..`high` (the
/// standing casters, whole units) seen from `dir`, or around the view
/// point when the world is wider than [`SHADOW_RANGE`] twice, moved in
/// whole texels; `depth_low`..`depth_high` only adds depth.
pub fn sun_frame(
    dir: [f64; 3],
    low: [f64; 3],
    high: [f64; 3],
    depth_low: [f64; 3],
    depth_high: [f64; 3],
    size: u32,
    camera: Option<[f64; 3]>,
) -> SunFrame {
    let (mut low, mut high) = (low, high);
    let reach = SHADOW_RANGE;
    let follow = sun_follows(low, high) && camera.is_some();
    if let (true, Some(c)) = (follow, camera) {
        let step = 2.0 * reach * SHADOW_FOLLOW_STEP;
        let cx = (c[0] / step + 0.5).floor() * step;
        let cz = (c[2] / step + 0.5).floor() * step;
        (low[0], high[0]) = (cx - reach - step, cx + reach + step);
        (low[2], high[2]) = (cz - reach - step, cz + reach + step);
    }
    let up = if dir[1].abs() < 0.99 {
        [0.0, 1.0, 0.0]
    } else {
        [0.0, 0.0, 1.0]
    };
    let middle = [0, 1, 2].map(|i| (low[i] + high[i]) * 0.5);
    let eye = [0, 1, 2].map(|i| middle[i] + dir[i] * 1000.0);
    // glm.lookAt (right-handed).
    let norm = |v: [f64; 3]| {
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        v.map(|c| c / l)
    };
    let cross = |a: [f64; 3], b: [f64; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let f = norm([0, 1, 2].map(|i| middle[i] - eye[i]));
    let s = norm(cross(f, up));
    let u = cross(s, f);
    let view = [
        [s[0], s[1], s[2], -dot(s, eye)],
        [u[0], u[1], u[2], -dot(u, eye)],
        [-f[0], -f[1], -f[2], dot(f, eye)],
    ];
    let to_light = |p: [f64; 3]| view.map(|r| r[0] * p[0] + r[1] * p[1] + r[2] * p[2] + r[3]);
    let span_of = |a: [f64; 3], b: [f64; 3]| {
        let (mut lo, mut hi) = ([f64::MAX; 3], [f64::MIN; 3]);
        for k in 0..8 {
            let p = [
                if k & 4 != 0 { b[0] } else { a[0] },
                if k & 2 != 0 { b[1] } else { a[1] },
                if k & 1 != 0 { b[2] } else { a[2] },
            ];
            let q = to_light(p);
            for i in 0..3 {
                lo[i] = lo[i].min(q[i]);
                hi[i] = hi[i].max(q[i]);
            }
        }
        (lo, hi)
    };
    let (mut lo, mut hi) = span_of(low, high);
    let (dlo, dhi) = span_of(depth_low, depth_high);
    lo[2] = lo[2].min(dlo[2]);
    hi[2] = hi[2].max(dhi[2]);
    let span = (hi[0] - lo[0]).max(hi[1] - lo[1]) * 1.02;
    let texel = span / size.max(1) as f64;
    let (mut mid_x, mut mid_y) = ((lo[0] + hi[0]) * 0.5, (lo[1] + hi[1]) * 0.5);
    if follow {
        mid_x = (mid_x / texel).floor() * texel;
        mid_y = (mid_y / texel).floor() * texel;
    }
    // glm.ortho's box, its depth taken to 0..1: near -hi.z - 16, far
    // -lo.z + 16.
    let (near, far) = (-hi[2] - 16.0, -lo[2] + 16.0);
    let proj = [
        [2.0 / span, 0.0, 0.0, -2.0 * mid_x / span],
        [0.0, 2.0 / span, 0.0, -2.0 * mid_y / span],
        [0.0, 0.0, -1.0 / (far - near), -near / (far - near)],
    ];
    let mut matrix = [0.0f32; 16];
    for r in 0..3 {
        for c in 0..4 {
            let v: f64 = (0..3).map(|k| proj[r][k] * view[k][c]).sum::<f64>()
                + if c == 3 { proj[r][3] } else { 0.0 };
            matrix[c * 4 + r] = v as f32;
        }
    }
    matrix[15] = 1.0;
    SunFrame { matrix, texel }
}

#[cfg(test)]
mod tests {
    /// `_env_sun_frame` for Office_1970s' sun and casters (glm in Python).
    #[test]
    fn sun_frame_matches_python() {
        let dir = sun_direction(235.0, 30.0);
        let (low, high) = ([-2604.0, -228.0, -1611.0], [2607.0, 896.0, 5988.0]);
        let f = sun_frame(
            dir,
            low,
            high,
            low.map(|v| v - 64.0),
            high.map(|v| v + 64.0),
            2048,
            None,
        );
        // glm works in single precision.
        assert!((f.texel - 4.5888262016011865).abs() < 1e-6, "{}", f.texel);
        let want = [
            [
                -0.00012206458632135764,
                0.0,
                0.00017432634194847196,
                -0.38133007287979126,
            ],
            [
                8.716317097423598e-05,
                0.00018430159252602607,
                6.103229316067882e-05,
                -0.19525666534900665,
            ],
            [
                8.563815208617598e-05,
                -6.035900878487155e-05,
                5.9964466345263645e-05,
                0.3887992203235626,
            ],
        ];
        for r in 0..3 {
            for c in 0..4 {
                let got = f.matrix[c * 4 + r] as f64;
                assert!(
                    (got - want[r][c]).abs() <= want[r][c].abs() * 1e-5 + 1e-9,
                    "{r} {c}: {got} {}",
                    want[r][c]
                );
            }
        }
    }
    use super::*;

    #[test]
    fn a_map_without_hd_values_has_the_default_look() {
        let hd = fio_sim::hd_sky::sky_settings(&fio_json::Map::new(), "");
        assert_eq!(Look::new(&hd, None), Look::default());
    }

    /// Every picture is as it was at a brightness of 1; below it Classic's
    /// frame is darkened, above it its lights are brighter, never both.
    #[test]
    fn brightness_is_the_finished_pictures() {
        let look = Look::default();
        assert_eq!(look.compose_tint(), [1.0; 3]);
        assert_eq!((look.classic_frame(true), look.classic_gain()), (None, 1.0));
        let of = |brightness| Look {
            brightness,
            classic_tint: Some([1.0, 0.5, 0.5]),
            ..Look::default()
        };
        let dark = of(0.5);
        assert_eq!(dark.classic_frame(true), Some([0.5, 0.25, 0.25]));
        assert_eq!(dark.classic_frame(false), Some([1.0, 0.5, 0.5]));
        assert_eq!(dark.classic_gain(), 1.0);
        // (0.5 to the power of 2.2.)
        assert!((dark.compose_tint()[0] - 0.217_637_64).abs() < 1e-6);
        let bright = of(1.5);
        assert_eq!(bright.classic_frame(true), bright.classic_tint);
        assert_eq!(bright.classic_gain(), 1.5);
    }

    /// Values printed by Python's `Environment` after `hd_graphics.apply`.
    #[test]
    fn sun_and_effects_match_python() {
        let props = |pairs: &[(&str, fio_json::Value)]| {
            let mut m = fio_json::Map::new();
            for (k, v) in pairs {
                m.insert(*k, v.clone());
            }
            m
        };
        let s = |v: &str| fio_json::Value::Str(v.into());
        let hd = fio_sim::hd_sky::sky_settings(&props(&[("hd_sky", s("procedural"))]), "");
        let look = Look::new(&hd, None);
        let sun = look.sun.expect("a procedural sky has a sun");
        for (a, b) in
            sun.dir
                .iter()
                .zip([0.5254827454987588, 0.6691306063588582, -0.5254827454987588])
        {
            close(*a, b);
        }
        for (a, b) in sun
            .rgb
            .iter()
            .zip([3.4, 3.1136597815420037, 2.6198041603415136])
        {
            close(*a, b);
        }
        let fx = Effects::new(&look, &HD_HIGH);
        assert_eq!(
            (
                fx.sun_shafts,
                fx.bloom,
                fx.ambient_occlusion,
                fx.ssr_steps,
                fx.ao_taps
            ),
            (0.35, 0.1, 1.0, 32, 12)
        );
        let num = |v: f64| fio_json::Value::from(v);
        let colour = fio_json::Value::Array(vec![num(255.0), num(200.0), num(100.0)]);
        let hd = fio_sim::hd_sky::sky_settings(
            &props(&[
                ("hd_sky", s("panorama")),
                ("hd_sun", fio_json::Value::Bool(true)),
                ("hd_sun_azimuth", num(235.0)),
                ("hd_sun_elevation", num(30.0)),
                ("hd_sun_intensity", num(3.2)),
                ("hd_sun_color", colour),
            ]),
            "x.png",
        );
        let sun = Look::new(&hd, None).sun.expect("sun on");
        for (a, b) in sun.dir.iter().zip([
            -0.7094064799162223,
            0.49999999999999994,
            -0.49673176489215437,
        ]) {
            close(*a, b);
        }
        for (a, b) in sun
            .rgb
            .iter()
            .zip([3.2, 1.8751135486389163, 0.4080952890029506])
        {
            close(*a, b);
        }
        // No sky: no sun, no shafts.
        let indoor = Look::default();
        assert_eq!(Effects::new(&indoor, &HD_HIGH).sun_shafts, 0.0);
    }

    #[test]
    fn presets_parse() {
        assert_eq!(HdPreset::parse("").unwrap(), HD_HIGH);
        let p = HdPreset::parse("bloom=0, reflections=off,ao_taps=6,fxaa=0").unwrap();
        assert_eq!(
            (p.bloom, p.reflections, p.ao_taps, p.fxaa),
            (0.0, false, 6, false)
        );
        assert!(HdPreset::parse("bogus=1").is_err());
        assert!(HdPreset::parse("bloom").is_err());
        let fx = Effects::new(
            &Look::default(),
            &HdPreset::parse("ambient_occlusion=0,reflections=0").unwrap(),
        );
        assert!(!fx.resolves());
    }

    fn close(a: f64, b: f64) {
        assert!((a - b).abs() <= 1e-12 * b.abs().max(1.0), "{a} != {b}");
    }

    /// Values printed by Python's `engine.hd_graphics` and `hdr`.
    #[test]
    fn matches_python() {
        close(key_value(), 0.21595749691510388);
        close(classic_exposure(), 0.39992129058352566);
        for (x, want) in [
            (0.0, 0.0),
            (0.18, 0.15425847457627118),
            (1.0, 0.53125),
            (4.0, 1.0),
            (10.0, 1.0),
        ] {
            close(tone(x), want);
        }
        let lamps = [
            (1.0, 512.0, [1.0, 1.0, 1.0]),
            (2.0, 256.0, [1.0, 0.5, 0.25]),
            (0.5, 1000.0, [0.2, 0.4, 0.9]),
        ];
        let l = lamp_light(lamps);
        close(l, 0.5039190991523237);
        let own = indoor_light([0.1; 3], l);
        close(own, 0.5102286725971257);
        close(indoor_exposure(own), 0.49990161322940707);
        close(indoor_exposure(0.0), 0.39992129058352566);
        let s = display_to_scene([0.10, 0.10, 0.15], 1.234);
        close(s[0], 0.005143519530483641);
        close(s[2], 0.012658827427764774);
        close(indoor_ground([0.0; 3]), 0.0012619146889603862);
    }
}
