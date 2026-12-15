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

/// The finish a 3D view is drawn with: of the map's HD sky settings
/// (`hd_graphics.sky_settings`, as `apply` hands them to the compose pass)
/// the exposure compensation, white balance, saturation, contrast,
/// vignette and grain; and Classic's frame tint of a sky cycle's moment
/// (`Frame.classic_tint`, drawn by `qt_game_view._draw_classic_tint`).
/// Made when the map's PlayerStarts or the cycle's look change, never per
/// frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub exposure_ev: f64,
    /// Linear light (`settings["tint"]`).
    pub tint: [f32; 3],
    pub saturation: f32,
    pub contrast: f32,
    pub vignette: f32,
    pub grain: f32,
    /// Classic only, in Play with a sky cycle: the frame multiplied by it.
    pub classic_tint: Option<[f32; 3]>,
}

impl Default for Look {
    /// The look's defaults (`hd_graphics.FIELDS`), no Classic tint.
    fn default() -> Look {
        Look {
            exposure_ev: EXPOSURE_EV,
            tint: [1.0; 3],
            saturation: SATURATION,
            contrast: CONTRAST,
            vignette: VIGNETTE,
            grain: GRAIN,
            classic_tint: None,
        }
    }
}

impl Look {
    /// The look of HD sky settings `hd`, with a Classic tint.
    pub fn new(hd: &fio_sim::hd_sky::HdSky, classic_tint: Option<[f64; 3]>) -> Look {
        Look {
            exposure_ev: hd.exposure,
            tint: hd.tint.unwrap_or([1.0; 3]).map(|c| c as f32),
            saturation: hd.saturation as f32,
            contrast: hd.contrast as f32,
            vignette: hd.vignette as f32,
            grain: hd.grain as f32,
            classic_tint: classic_tint.map(|c| c.map(|v| v as f32)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_map_without_hd_values_has_the_default_look() {
        let hd = fio_sim::hd_sky::sky_settings(&fio_json::Map::new(), "");
        assert_eq!(Look::new(&hd, None), Look::default());
    }

    fn close(a: f64, b: f64) {
        assert!((a - b).abs() <= 1e-12 * b.abs().max(1.0), "{a} != {b}");
    }

    /// Values printed by Python's `engine.hd_graphics` and `hdr`.
    #[test]
    fn matches_python() {
        close(key_value(), 0.21595749691510388);
        close(classic_exposure(), 0.39992129058352566);
        for (x, want) in [(0.0, 0.0), (0.18, 0.15425847457627118), (1.0, 0.53125), (4.0, 1.0), (10.0, 1.0)] {
            close(tone(x), want);
        }
        let lamps = [(1.0, 512.0, [1.0, 1.0, 1.0]), (2.0, 256.0, [1.0, 0.5, 0.25]), (0.5, 1000.0, [0.2, 0.4, 0.9])];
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
