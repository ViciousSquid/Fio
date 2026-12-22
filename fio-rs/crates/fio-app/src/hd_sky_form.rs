//! The primary PlayerStart's HD Sky section (`editor/hd_sky_panel.py`,
//! `engine/hd_graphics.py`'s `FIELDS`): each field's label, step, the skies
//! it shows for and what it does. Ranges and defaults are
//! `fio_sim::hd_sky`'s. A field at its default is not stored.

use fio_json::{Map, Value};
use fio_sim::hd_sky::{self, Default as Def, Kind, SKY_NONE, SKY_PANORAMA, SKY_PROCEDURAL};

pub struct Look {
    pub key: &'static str,
    pub label: &'static str,
    pub step: f64,
    /// 0: every sky; 1: a panorama or procedural sky; 2: procedural only.
    pub level: u8,
    pub needs_sun: bool,
    pub tip: &'static str,
}

const fn l(key: &'static str, label: &'static str, step: f64, level: u8, needs_sun: bool, tip: &'static str) -> Look {
    Look { key, label, step, level, needs_sun, tip }
}

pub const SKIES: [(&str, &str); 3] = [
    (SKY_NONE, "None (indoor)"),
    (SKY_PANORAMA, "Panorama (the sky image)"),
    (SKY_PROCEDURAL, "Procedural (sun, atmosphere, clouds)"),
];

pub const NOTE: &str = "Drawn by the Advanced renderer (the Renderer box on the bottom bar). Classic keeps these with the map and changes nothing: it draws the Sky image only.";

pub const LOOKS: [Look; 27] = [
    l("hd_sky", "Sky", 0.0, 0, false, "What lights an Advanced frame from above. Default: Panorama when the map has a sky image, otherwise None."),
    l("hd_sun", "Sun", 0.0, 1, false, "A directional sun with a shadow map. On by default for a procedural sky, off for a panorama (which has no known sun)."),
    l("hd_sun_azimuth", "Azimuth", 1.0, 1, true, "Compass bearing of the sun in degrees: 0 is +Z, 90 is +X."),
    l("hd_sun_elevation", "Elevation", 0.5, 1, true, "Height of the sun above the horizon, in degrees."),
    l("hd_sun_color", "Colour", 0.0, 1, true, "Colour of sunlight. Blank takes it from the atmosphere."),
    l("hd_sun_intensity", "Intensity", 0.1, 1, true, "How bright the sun is"),
    l("hd_shadow_strength", "Shadow strength", 0.05, 1, true, "How dark the sun's shadows are"),
    l("hd_turbidity", "Turbidity", 0.1, 2, false, "How hazy the air is: more is whiter"),
    l("hd_rayleigh", "Rayleigh", 0.05, 2, false, "How blue the sky is"),
    l("hd_mie", "Mie", 0.001, 2, false, "How strong the glow around the sun is"),
    l("hd_mie_g", "Mie direction", 0.01, 2, false, "How tightly that glow keeps to the sun"),
    l("hd_cloud_cover", "Cloud cover", 0.01, 2, false, "How much of the sky is cloud"),
    l("hd_cloud_softness", "Cloud softness", 0.01, 2, false, "How soft the clouds' edges are"),
    l("hd_wind_x", "Wind X", 1.0, 2, false, "Cloud drift along X, world units per second."),
    l("hd_wind_z", "Wind Z", 1.0, 2, false, "Cloud drift along Z, world units per second."),
    l("hd_cloud_shadows", "Cloud shadows", 0.05, 2, false, "How dark the clouds' moving shadows are on the ground (High and Ultra)."),
    l("hd_ground_color", "Ground colour", 0.0, 2, false, "The ground's colour, for the light it bounces back up."),
    l("hd_haze", "Haze density", 0.00001, 1, false, "Aerial perspective: extinction per world unit. A map with distance fog switched on uses its fog instead."),
    l("hd_haze_falloff", "Haze falloff", 0.0001, 1, false, "How fast the haze thins with height."),
    l("hd_exposure", "Exposure (EV)", 0.1, 0, false, "Exposure compensation in stops, on top of the exposure Fio works out from the map's sky and lights."),
    l("hd_bloom", "Bloom", 0.01, 0, false, "How much bright things glow"),
    l("hd_ao", "Ambient occlusion", 0.05, 0, false, "How dark corners and creases are"),
    l("hd_tint", "Tint", 0.0, 0, false, "White balance: a colour multiplied in before tone mapping."),
    l("hd_saturation", "Saturation", 0.01, 0, false, "How strong colours are: 0 is grey"),
    l("hd_contrast", "Contrast", 0.01, 0, false, ""),
    l("hd_vignette", "Vignette", 0.01, 0, false, "How dark the corners of the view are"),
    l("hd_grain", "Film grain", 0.002, 0, false, ""),
];

/// What the section shows: the values in force and which rows they bring.
pub struct Shown {
    pub sky: &'static str,
    pub sun: bool,
    pub stored: Map,
}

/// `p`: the primary's properties; `rest`: what other starts still hold.
pub fn shown(p: &Map, rest: &Map) -> Shown {
    let stored = hd_sky::resolve_properties(Some(p), &[rest]);
    let set = hd_sky::sky_settings(&stored, &crate::forms::text_of(p, "sky_image", ""));
    Shown { sky: set.sky, sun: set.sun, stored }
}

impl Shown {
    pub fn row(&self, look: &Look) -> bool {
        let level = match self.sky {
            SKY_PROCEDURAL => 2,
            SKY_PANORAMA => 1,
            _ => 0,
        };
        look.level <= level && (!look.needs_sun || self.sun)
    }

    /// A number field's value, in its range.
    pub fn number(&self, key: &str) -> f64 {
        let f = hd_sky::field(key).expect("an hd_ field");
        let Def::Num(d) = f.default else { return 0.0 };
        crate::forms::number(&self.stored, key, d).clamp(f.low, f.high)
    }

    /// The colour shown: stored, else the default (which is linear light),
    /// else none ("from the atmosphere").
    pub fn colour(&self, key: &str) -> Option<[u8; 3]> {
        if let Some(c) = self.stored.get(key).and_then(hd_sky::colour) {
            return Some(c.map(|v| (v * 255.0).round() as u8));
        }
        match hd_sky::field(key)?.default {
            Def::Rgb(d) => Some(d.map(|c| (255.0 * c.max(0.0).powf(1.0 / 2.2)).round() as u8)),
            _ => None,
        }
    }
}

/// Store `key` on the primary: the values in force become its own first
/// (`canonicalize_hd_sky_ownership`); a number at its default is not kept,
/// nor is `None`.
pub fn store(p: &mut Map, rest: &Map, key: &'static str, value: Option<Value>) {
    for (k, v) in hd_sky::resolve_properties(Some(p), &[rest]).iter() {
        p.insert(k.as_str(), v.clone());
    }
    let f = hd_sky::field(key);
    let step = LOOKS.iter().find(|l| l.key == key).map_or(0.0, |l| l.step);
    let default = match (f.map(|f| (f.kind, f.default)), &value) {
        (Some((Kind::Float, Def::Num(d))), Some(v)) => v.as_f64().is_some_and(|x| (x - d).abs() <= step * 1e-3),
        _ => false,
    };
    match value {
        Some(v) if !default => {
            p.insert(key, v);
        }
        _ => {
            p.remove(key);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fields_are_the_renderers_in_its_order() {
        let keys: Vec<&str> = hd_sky::FIELDS.iter().map(|f| f.key).collect();
        assert_eq!(LOOKS.iter().map(|l| l.key).collect::<Vec<_>>(), keys);
    }

    #[test]
    fn a_sky_brings_its_rows_and_a_default_is_not_stored() {
        let (mut p, rest) = (Map::new(), Map::new());
        let rows = |p: &Map| LOOKS.iter().filter(|l| shown(p, &Map::new()).row(l)).count();
        let indoor = rows(&p);
        store(&mut p, &rest, "hd_sky", Some(Value::Str("procedural".into())));
        // A procedural sky has a sun unless told otherwise.
        assert!(shown(&p, &rest).sun);
        assert_eq!(rows(&p), LOOKS.len());
        assert!(indoor < LOOKS.len());
        store(&mut p, &rest, "hd_bloom", Some(Value::Float(0.3)));
        assert_eq!(p.get("hd_bloom"), Some(&Value::Float(0.3)));
        store(&mut p, &rest, "hd_bloom", Some(Value::Float(0.1)));
        assert_eq!(p.get("hd_bloom"), None);
    }

    #[test]
    fn what_other_starts_hold_becomes_the_primarys() {
        let mut p = Map::new();
        let mut rest = Map::new();
        rest.insert("hd_bloom", Value::Float(0.5));
        assert_eq!(shown(&p, &rest).number("hd_bloom"), 0.5);
        store(&mut p, &rest, "hd_grain", Some(Value::Float(0.05)));
        assert_eq!(p.get("hd_bloom"), Some(&Value::Float(0.5)));
    }
}
