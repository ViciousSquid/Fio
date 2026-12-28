//! A map's HD sky and look as data: the `hd_*` PlayerStart properties
//! (`engine/hd_graphics.py`: `FIELDS`, `resolve_properties`, `sky_settings`).
//!
//! Plain data and arithmetic, no GPU: the sky cycle ([`crate::sky_cycle`])
//! blends these values between its keyframes, and a renderer reads the
//! validated [`HdSky`] they give.

use fio_geometry::py::{py_float, py_str};
use fio_json::{Map, Value};
use fio_math::det;

/// `SKY_NONE`, `SKY_PANORAMA`, `SKY_PROCEDURAL`.
pub const SKY_NONE: &str = "none";
pub const SKY_PANORAMA: &str = "panorama";
pub const SKY_PROCEDURAL: &str = "procedural";

/// A field's kind (`Field.kind`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Choice,
    Bool,
    Float,
    /// `[r, g, b]` of 0..255 (or `#rrggbb`), or blank.
    Colour,
}

/// A field's default (`Field.default`): `None` is "decided from the rest".
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Default {
    None,
    Num(f64),
    /// A colour default, as `hd_graphics` holds it: 0..1 floats.
    Rgb([f64; 3]),
}

/// One `hd_*` PlayerStart property (`hd_graphics.Field`): what the sky
/// cycle and the settings need of it (label, step, group and tips are the
/// property editor's).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Field {
    pub key: &'static str,
    pub kind: Kind,
    pub default: Default,
    pub low: f64,
    pub high: f64,
}

const fn f(key: &'static str, default: f64, low: f64, high: f64) -> Field {
    Field {
        key,
        kind: Kind::Float,
        default: Default::Num(default),
        low,
        high,
    }
}

/// The light every place has with no lamp near, in display units: the 0.1
/// each shader adds by itself.
pub const OWN_AMBIENT: f64 = 0.1;

/// `hd_graphics.FIELDS`, in order (Levitate's `Environment` defaults).
/// `hd_clouds` is Rust's own: Python's clouds are the procedural sky's alone.
/// So are `hd_brightness` and the two of the ambient light.
pub const FIELDS: [Field; 32] = [
    Field {
        key: "hd_sky",
        kind: Kind::Choice,
        default: Default::None,
        low: 0.0,
        high: 1.0,
    },
    Field {
        key: "hd_sun",
        kind: Kind::Bool,
        default: Default::None,
        low: 0.0,
        high: 1.0,
    },
    f("hd_sun_azimuth", 135.0, 0.0, 360.0),
    f("hd_sun_elevation", 42.0, 1.0, 89.5),
    Field {
        key: "hd_sun_color",
        kind: Kind::Colour,
        default: Default::None,
        low: 0.0,
        high: 1.0,
    },
    f("hd_sun_intensity", 3.4, 0.0, 10.0),
    f("hd_shadow_strength", 1.0, 0.0, 1.0),
    // (Not a field Python's has.)
    f("hd_sun_classic", 0.0, 0.0, 4.0),
    f("hd_turbidity", 3.5, 1.0, 20.0),
    f("hd_rayleigh", 1.4, 0.0, 4.0),
    f("hd_mie", 0.005, 0.0, 0.1),
    f("hd_mie_g", 0.8, 0.0, 0.999),
    Field {
        key: "hd_clouds",
        kind: Kind::Bool,
        default: Default::None,
        low: 0.0,
        high: 1.0,
    },
    f("hd_cloud_cover", 0.42, 0.0, 1.0),
    f("hd_cloud_softness", 0.22, 0.01, 1.0),
    f("hd_wind_x", 26.0, -200.0, 200.0),
    f("hd_wind_z", 11.0, -200.0, 200.0),
    f("hd_cloud_shadows", 0.55, 0.0, 1.0),
    Field {
        key: "hd_ground_color",
        kind: Kind::Colour,
        default: Default::Rgb([0.20, 0.19, 0.17]),
        low: 0.0,
        high: 1.0,
    },
    f("hd_haze", 0.00003, 0.0, 0.01),
    f("hd_haze_falloff", 0.0008, 0.0, 0.05),
    f("hd_brightness", 1.0, 0.0, 3.0),
    f("hd_exposure", 0.0, -4.0, 4.0),
    f("hd_bloom", 0.10, 0.0, 1.0),
    f("hd_ao", 1.0, 0.0, 2.0),
    Field {
        key: "hd_tint",
        kind: Kind::Colour,
        default: Default::Rgb([1.0, 1.0, 1.0]),
        low: 0.0,
        high: 1.0,
    },
    f("hd_saturation", 1.04, 0.0, 2.0),
    f("hd_contrast", 1.05, 0.5, 2.0),
    Field {
        key: "hd_ambient_color",
        kind: Kind::Colour,
        default: Default::Rgb([1.0, 1.0, 1.0]),
        low: 0.0,
        high: 1.0,
    },
    f("hd_ambient", OWN_AMBIENT, 0.0, 1.0),
    f("hd_vignette", 0.22, 0.0, 1.0),
    f("hd_grain", 0.012, 0.0, 0.2),
];

/// `FIELD_BY_KEY[key]`.
pub fn field(key: &str) -> Option<&'static Field> {
    FIELDS.iter().find(|f| f.key == key)
}

/// `is_hd_key(key)`.
pub fn is_hd_key(key: &str) -> bool {
    field(key).is_some()
}

/// `_present(value)`: not `None` and not a blank string.
pub fn present(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Str(s)) => !s.trim().is_empty(),
        Some(_) => true,
    }
}

/// `_truth(value, default)` (`hd_graphics` and `sky_cycle` alike).
pub fn truth(v: Option<&Value>, default: bool) -> bool {
    match v {
        Some(Value::Bool(b)) => *b,
        Some(Value::Int(i)) => *i != 0,
        Some(Value::BigInt(_)) => true,
        Some(Value::Float(x)) => *x != 0.0,
        Some(Value::Str(s)) => match s.trim().to_lowercase().as_str() {
            "true" | "1" | "yes" | "on" => true,
            "false" | "0" | "no" | "off" => false,
            _ => default,
        },
        _ => default,
    }
}

/// Python `int(text, 16)` for the two-character pieces of a `#rrggbb`.
pub(crate) fn py_hex(text: &str) -> Option<i64> {
    let t = text.trim();
    let (neg, body) = match t.as_bytes().first() {
        Some(b'+') => (false, &t[1..]),
        Some(b'-') => (true, &t[1..]),
        _ => (false, t),
    };
    let body = body
        .strip_prefix("0x")
        .or_else(|| body.strip_prefix("0X"))
        .unwrap_or(body);
    if body.is_empty() || !body.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let v = i64::from_str_radix(body, 16).ok()?;
    Some(if neg { -v } else { v })
}

/// The three two-character pieces of a `#rrggbb` text (`text.strip()
/// .lstrip("#")`, six characters), each `int(piece, 16)`.
pub(crate) fn hex_rgb(s: &str) -> Option<[f64; 3]> {
    let chars: Vec<char> = s.trim().trim_start_matches('#').chars().collect();
    if chars.len() != 6 {
        return None;
    }
    let mut out = [0.0; 3];
    for (k, o) in out.iter_mut().enumerate() {
        let piece: String = chars[2 * k..2 * k + 2].iter().collect();
        *o = py_hex(&piece)? as f64;
    }
    Some(out)
}

/// `[float(v) for v in value[:3]]` for a list; `None` where Python raises
/// or has fewer than three.
pub(crate) fn first_three(v: &Value) -> Option<[f64; 3]> {
    let a = v.as_array()?;
    if a.len() < 3 {
        return None;
    }
    Some([py_float(&a[0])?, py_float(&a[1])?, py_float(&a[2])?])
}

/// `_colour(value)`: an authored `[r, g, b]` (0..255) or `#rrggbb` as
/// display 0..1 floats.
pub fn colour(v: &Value) -> Option<[f64; 3]> {
    if let Value::Str(s) = v {
        return hex_rgb(s).map(|c| c.map(|x| x / 255.0));
    }
    let rgb = first_three(v)?;
    if !rgb.iter().all(|x| x.is_finite()) {
        return None;
    }
    Some(rgb.map(|x| x.clamp(0.0, 255.0) / 255.0))
}

/// `to_linear(colour)`: display (gamma 2.2) to linear light.
pub fn to_linear(c: [f64; 3]) -> [f64; 3] {
    c.map(|v| det::powf(v.max(0.0), 2.2))
}

/// `_number(value, field)`: clamped to the field's range, the default
/// where it is not a finite number.
fn number(v: &Value, field: &Field) -> f64 {
    let d = match field.default {
        Default::Num(d) => d,
        _ => 0.0,
    };
    match py_float(v) {
        Some(x) if x.is_finite() => field.low.max(field.high.min(x)),
        _ => d,
    }
}

/// `resolve_properties(primary, others)`: the map's effective `hd_*`
/// values, as stored: each key from the primary PlayerStart where it has
/// it, else from the first of `others` that does.
pub fn resolve_properties(primary: Option<&Map>, others: &[&Map]) -> Map {
    let mut out = Map::new();
    for field in FIELDS.iter() {
        let found = primary
            .into_iter()
            .chain(others.iter().copied())
            .find_map(|p| p.get(field.key).filter(|v| present(Some(v))));
        if let Some(v) = found {
            out.insert(field.key, v.clone());
        }
    }
    out
}

/// What `sky_settings` gives (keys without `hd_`): the validated HD sky.
/// Colours are linear 0..1 (`sun_color` `None`: from the atmosphere).
#[derive(Clone, Debug, PartialEq)]
pub struct HdSky {
    pub sky: &'static str,
    pub sun: bool,
    pub sun_azimuth: f64,
    pub sun_elevation: f64,
    pub sun_color: Option<[f64; 3]>,
    pub sun_intensity: f64,
    pub shadow_strength: f64,
    /// The sun's strength in Classic; 0: Classic has none.
    pub sun_classic: f64,
    pub turbidity: f64,
    pub rayleigh: f64,
    pub mie: f64,
    pub mie_g: f64,
    /// The cloud layer as its author set it, for both renderers; `None`: a
    /// map that never said ([`HdSky::has_clouds`]).
    pub clouds: Option<bool>,
    pub cloud_cover: f64,
    pub cloud_softness: f64,
    pub wind_x: f64,
    pub wind_z: f64,
    pub cloud_shadows: f64,
    pub ground_color: Option<[f64; 3]>,
    pub haze: f64,
    pub haze_falloff: f64,
    /// The finished picture times this, in display units (1: as it is).
    pub brightness: f64,
    pub exposure: f64,
    pub bloom: f64,
    pub ao: f64,
    pub tint: Option<[f64; 3]>,
    pub saturation: f64,
    pub contrast: f64,
    /// The ambient light's colour (linear), and how much there is of it in
    /// all ([`OWN_AMBIENT`]: what a map always had).
    pub ambient_color: Option<[f64; 3]>,
    pub ambient: f64,
    pub vignette: f64,
    pub grain: f64,
}

impl HdSky {
    /// Whether clouds are drawn: as set, else as Python draws them, over a
    /// procedural sky (which only Advanced shows) and no other.
    pub fn has_clouds(&self) -> bool {
        self.clouds.unwrap_or(self.sky == SKY_PROCEDURAL)
    }

    /// The map's ambient light as the shaders take it: what it adds to (or
    /// takes from) [`OWN_AMBIENT`], in display units.
    pub fn ambient_light(&self) -> [f64; 3] {
        let colour = self.ambient_color.unwrap_or([1.0; 3]);
        colour.map(|v| det::powf(v, 1.0 / 2.2) * self.ambient - OWN_AMBIENT)
    }

    /// The settings as Python's dict holds them (keys in `FIELDS` order,
    /// colours as lists, `None` as null): for comparing and showing.
    pub fn to_value(&self) -> Value {
        let n = |x: f64| Value::Float(x);
        let c = |x: Option<[f64; 3]>| match x {
            Some(c) => Value::Array(c.iter().map(|&v| Value::Float(v)).collect()),
            None => Value::Null,
        };
        let mut m = Map::new();
        m.insert("sky", Value::Str(self.sky.to_string()));
        m.insert("sun", Value::Bool(self.sun));
        m.insert("sun_azimuth", n(self.sun_azimuth));
        m.insert("sun_elevation", n(self.sun_elevation));
        m.insert("sun_color", c(self.sun_color));
        m.insert("sun_intensity", n(self.sun_intensity));
        m.insert("shadow_strength", n(self.shadow_strength));
        m.insert("turbidity", n(self.turbidity));
        m.insert("rayleigh", n(self.rayleigh));
        m.insert("mie", n(self.mie));
        m.insert("mie_g", n(self.mie_g));
        // (Not keys Python's has.)
        if self.sun_classic > 0.0 {
            m.insert("sun_classic", n(self.sun_classic));
        }
        if let Some(on) = self.clouds {
            m.insert("clouds", Value::Bool(on));
        }
        m.insert("cloud_cover", n(self.cloud_cover));
        m.insert("cloud_softness", n(self.cloud_softness));
        m.insert("wind_x", n(self.wind_x));
        m.insert("wind_z", n(self.wind_z));
        m.insert("cloud_shadows", n(self.cloud_shadows));
        m.insert("ground_color", c(self.ground_color));
        m.insert("haze", n(self.haze));
        m.insert("haze_falloff", n(self.haze_falloff));
        if self.brightness != 1.0 {
            m.insert("brightness", n(self.brightness));
        }
        m.insert("exposure", n(self.exposure));
        m.insert("bloom", n(self.bloom));
        m.insert("ao", n(self.ao));
        m.insert("tint", c(self.tint));
        m.insert("saturation", n(self.saturation));
        m.insert("contrast", n(self.contrast));
        if self.ambient_light() != [0.0; 3] {
            m.insert("ambient_color", c(self.ambient_color));
            m.insert("ambient", n(self.ambient));
        }
        m.insert("vignette", n(self.vignette));
        m.insert("grain", n(self.grain));
        Value::Object(m)
    }
}

/// `sky_settings(properties, sky_image)`: validated HD sky settings from
/// stored `hd_*` properties (as [`resolve_properties`] gives them) and the
/// map's panorama path.
pub fn sky_settings(props: &Map, sky_image: &str) -> HdSky {
    let has_image = !sky_image.trim().is_empty();
    let chosen = match props.get("hd_sky") {
        Some(v) if v.truthy() => py_str(v).trim().to_lowercase(),
        _ => String::new(),
    };
    let mut sky = match chosen.as_str() {
        SKY_NONE => SKY_NONE,
        SKY_PANORAMA => SKY_PANORAMA,
        SKY_PROCEDURAL => SKY_PROCEDURAL,
        _ if has_image => SKY_PANORAMA,
        _ => SKY_NONE,
    };
    if sky == SKY_PANORAMA && !has_image {
        sky = SKY_NONE;
    }
    let num = |key: &str| {
        let field = field(key).expect("an hd_* float");
        match props.get(key) {
            Some(v) if present(Some(v)) => number(v, field),
            _ => match field.default {
                Default::Num(d) => d,
                _ => 0.0,
            },
        }
    };
    let col = |key: &str| {
        let field = field(key).expect("an hd_* colour");
        let authored = props.get(key).filter(|v| present(Some(v))).and_then(colour);
        match (authored, field.default) {
            (Some(c), _) => Some(to_linear(c)),
            (None, Default::Rgb(d)) => Some(d),
            (None, _) => None,
        }
    };
    let sun_default = sky == SKY_PROCEDURAL;
    let sun = match props.get("hd_sun") {
        v @ Some(_) if present(v) => truth(v, sun_default),
        _ => sun_default,
    };
    let clouds = props.get("hd_clouds").filter(|v| present(Some(v)));
    HdSky {
        sky,
        sun: sun && sky != SKY_NONE,
        sun_azimuth: num("hd_sun_azimuth"),
        sun_elevation: num("hd_sun_elevation"),
        sun_color: col("hd_sun_color"),
        sun_intensity: num("hd_sun_intensity"),
        shadow_strength: num("hd_shadow_strength"),
        sun_classic: num("hd_sun_classic"),
        turbidity: num("hd_turbidity"),
        rayleigh: num("hd_rayleigh"),
        mie: num("hd_mie"),
        mie_g: num("hd_mie_g"),
        clouds: clouds.map(|v| truth(Some(v), sky == SKY_PROCEDURAL)),
        cloud_cover: num("hd_cloud_cover"),
        cloud_softness: num("hd_cloud_softness"),
        wind_x: num("hd_wind_x"),
        wind_z: num("hd_wind_z"),
        cloud_shadows: num("hd_cloud_shadows"),
        ground_color: col("hd_ground_color"),
        haze: num("hd_haze"),
        haze_falloff: num("hd_haze_falloff"),
        brightness: num("hd_brightness"),
        exposure: num("hd_exposure"),
        bloom: num("hd_bloom"),
        ao: num("hd_ao"),
        tint: col("hd_tint"),
        saturation: num("hd_saturation"),
        contrast: num("hd_contrast"),
        ambient_color: col("hd_ambient_color"),
        ambient: num("hd_ambient"),
        vignette: num("hd_vignette"),
        grain: num("hd_grain"),
    }
}

/// The PlayerStart's property that has the map loaded with `radiosity` on.
pub const RADIOSITY: &str = "radiosity";

/// Whether the map has `radiosity` on. Only its primary PlayerStart says so.
pub fn map_radiosity(world: &fio_world::World) -> bool {
    let start = crate::session::pick_start(world).map(|s| &world.things.props[s.row]);
    start.is_some_and(|p| truth(p.get("primary"), false) && truth(p.get(RADIOSITY), false))
}

/// The PlayerStart's property that each Play of the map begins its random
/// numbers at (`fio_dice::seed_of`); empty, they are new each time.
pub const RANDOM_SEED: &str = "random_seed";

/// The map's own seed, if it has one. Only its primary PlayerStart says so.
pub fn map_seed(world: &fio_world::World) -> Option<u64> {
    let start = crate::session::pick_start(world).map(|s| &world.things.props[s.row]);
    let start = start.filter(|p| truth(p.get("primary"), false))?;
    match start.get(RANDOM_SEED)? {
        Value::Str(text) => fio_dice::seed_of(text),
        Value::Int(n) => fio_dice::seed_of(&n.to_string()),
        _ => None,
    }
}

/// The map's HD sky as the editor's view holds it (`hd_sky_settings`):
/// the primary PlayerStart's values, else the other starts', and the map's
/// sky image (the primary's, else the first start's that has one).
pub fn map_sky(world: &fio_world::World) -> HdSky {
    let t = &world.things;
    let primary = crate::session::pick_start(world).map(|s| s.row);
    let others: Vec<&Map> = (t.of_kind(fio_world::Kind::PlayerStart))
        .filter(|&r| Some(r) != primary)
        .map(|r| &t.props[r])
        .collect();
    let primary_props = primary.map(|r| &t.props[r]);
    let sky = primary_props
        .into_iter()
        .chain(others.iter().copied())
        .find_map(|p| match p.get("sky_image") {
            Some(Value::Str(s)) if !s.trim().is_empty() => Some(s.trim().to_string()),
            _ => None,
        })
        .unwrap_or_default();
    sky_settings(&resolve_properties(primary_props, &others), &sky)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(text: &str) -> Map {
        fio_json::parse(text).unwrap().as_object().unwrap().clone()
    }

    #[test]
    fn defaults_follow_the_sky_image() {
        let s = sky_settings(&Map::new(), "");
        assert_eq!((s.sky, s.sun), (SKY_NONE, false));
        assert_eq!(s.tint, Some([1.0, 1.0, 1.0]));
        assert_eq!(s.ground_color, Some([0.20, 0.19, 0.17]));
        assert_eq!(s.sun_color, None);
        assert_eq!(s.saturation, 1.04);
        let s = sky_settings(&Map::new(), "sky.webp");
        assert_eq!((s.sky, s.sun), (SKY_PANORAMA, false));
        let s = sky_settings(&map(r#"{"hd_sky": "Procedural "}"#), "");
        assert_eq!((s.sky, s.sun), (SKY_PROCEDURAL, true));
        let s = sky_settings(&map(r#"{"hd_sky": "panorama", "hd_sun": "yes"}"#), "");
        assert_eq!((s.sky, s.sun), (SKY_NONE, false));
    }

    /// Maps from before the clouds had a switch keep what they show: clouds
    /// with a procedural sky, none with any other.
    #[test]
    fn clouds_are_the_procedural_skys_until_they_are_set() {
        let of = |props: &str, image: &str| sky_settings(&map(props), image);
        for (props, image, has) in [
            ("{}", "", false),
            ("{}", "sky.webp", false),
            (r#"{"hd_cloud_cover": 0.9}"#, "sky.webp", false),
            (r#"{"hd_sky": "procedural"}"#, "", true),
            (r#"{"hd_sky": "procedural", "hd_clouds": ""}"#, "", true),
        ] {
            let s = of(props, image);
            assert_eq!((s.clouds, s.has_clouds()), (None, has), "{props} {image}");
            assert_eq!(s.to_value().get("clouds"), None);
        }
        let s = of(r#"{"hd_sky": "procedural", "hd_clouds": false}"#, "");
        assert_eq!((s.clouds, s.has_clouds()), (Some(false), false));
        for (props, image) in [
            (r#"{"hd_clouds": true}"#, ""),
            (r#"{"hd_clouds": "on"}"#, "sky.webp"),
        ] {
            assert!(of(props, image).has_clouds(), "{props}");
        }
    }

    /// `python3 -I -c "from engine import hd_graphics as h; print(h.sky_settings(
    /// {'hd_exposure': '9', 'hd_tint': '#ff8000', 'hd_sun_color': [300, 'x', 0],
    /// 'hd_contrast': 'nan', 'hd_grain': True}, 'a'))"`
    #[test]
    fn values_are_clamped_parsed_and_linearised_as_python() {
        let s = sky_settings(
            &map(
                r##"{"hd_exposure": "9", "hd_tint": "#ff8000", "hd_sun_color": [300, "x", 0], "hd_contrast": "nan", "hd_grain": true}"##,
            ),
            "a",
        );
        assert_eq!(s.exposure, 4.0);
        assert_eq!(s.tint, Some([1.0, 0.2195197180748679, 0.0]));
        assert_eq!(s.sun_color, None);
        assert_eq!(s.contrast, 1.05);
        assert_eq!(s.grain, 0.2);
    }

    /// A map that says nothing of brightness or ambient light has none of
    /// either changed, and Python's keys are all there are.
    #[test]
    fn the_picture_is_as_it_was_until_it_is_set() {
        for props in ["{}", r#"{"hd_exposure": -0.65, "hd_contrast": 1.25}"#] {
            let s = sky_settings(&map(props), "");
            assert_eq!((s.brightness, s.ambient_light()), (1.0, [0.0; 3]));
            let v = s.to_value();
            for key in ["brightness", "ambient", "ambient_color"] {
                assert_eq!(v.get(key), None, "{key}");
            }
        }
        let near = |a: [f64; 3], b: [f64; 3]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-9);
        // As the console's `ambient 0.28 0.18 0.08` lights it.
        let s = sky_settings(
            &map(
                r#"{"hd_ambient": 0.4, "hd_ambient_color": [242.25, 178.5, 114.75], "hd_brightness": 9}"#,
            ),
            "",
        );
        assert!(
            near(s.ambient_light(), [0.28, 0.18, 0.08]),
            "{:?}",
            s.ambient_light()
        );
        assert_eq!(s.brightness, 3.0);
        assert_eq!(s.to_value().get("ambient"), Some(&Value::Float(0.4)));
        // None at all: what the shaders add by themselves is taken away.
        let s = sky_settings(&map(r#"{"hd_ambient": 0}"#), "");
        assert_eq!(s.ambient_light(), [-0.1; 3]);
    }

    #[test]
    fn resolve_takes_the_primary_then_the_others() {
        let p = map(r#"{"hd_exposure": 1.5, "hd_bloom": " "}"#);
        let o = map(r#"{"hd_exposure": 2, "hd_bloom": 0.3, "hd_ao": null}"#);
        let r = resolve_properties(Some(&p), &[&o]);
        assert_eq!(r.get("hd_exposure"), Some(&Value::Float(1.5)));
        assert_eq!(r.get("hd_bloom"), Some(&Value::Float(0.3)));
        assert!(!r.contains_key("hd_ao"));
    }
}
