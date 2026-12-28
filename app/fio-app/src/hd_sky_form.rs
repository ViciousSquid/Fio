//! The primary PlayerStart's "Picture", "HD Sky" (`editor/hd_sky_panel.py`) and
//! "Clouds" sections as data: a row per `hd_*` property, which of them the chosen sky uses, and
//! what an edit stores. Drawn by `forms_ui.rs`.

use fio_json::{Map, Value};
use fio_sim::hd_sky::{
    self, Default as Shipped, HdSky, Kind, SKY_NONE, SKY_PANORAMA, SKY_PROCEDURAL,
};

pub const NOTE: &str =
    "Drawn with full lighting (View > Quality: Medium and up). Simple lighting, at Low, \
     draws the Sky image only; these stay with the map.";

pub const CLOUDS_NOTE: &str =
    "A layer of clouds drifting with the wind while the map plays, over any sky \
     and at every quality.";

pub const PICTURE_NOTE: &str =
    "How light or dark this map looks, whatever its sky. Shown in the 3D view as you change it.";

/// The sections: title, note, and whether each is open from the start (else
/// only on a map that has set something of it).
pub const SECTIONS: [(&str, &str, bool); 3] = [
    ("Picture", PICTURE_NOTE, true),
    ("HD Sky", NOTE, false),
    ("Clouds", CLOUDS_NOTE, false),
];

/// The sky's kinds as the Sky box lists them (`SKY_LABELS`).
pub const SKIES: [(&str, &str); 3] = [
    ("None (indoor)", SKY_NONE),
    ("Panorama (the sky image)", SKY_PANORAMA),
    ("Procedural (sun, atmosphere)", SKY_PROCEDURAL),
];

/// The skies a row is shown for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum When {
    Always,
    /// In the Picture section, always.
    Picture,
    /// Any but None.
    Lit,
    Procedural,
    /// In the Clouds section, always; and while there are clouds.
    Clouds,
    Clouded,
}

pub struct Row {
    pub key: &'static str,
    pub label: &'static str,
    pub step: f64,
    pub decimals: usize,
    when: When,
    needs_sun: bool,
    pub tip: &'static str,
}

/// `hd_graphics.FIELDS`, as the sections show them.
pub const ROWS: [Row; 32] = [
    Row { key: "hd_sky", label: "Sky", step: 0.01, decimals: 2, when: When::Always, needs_sun: false, tip: "What lights an HD frame from above. Default: Panorama when the map has a sky image, otherwise None." },
    Row { key: "hd_sun", label: "Sun", step: 0.01, decimals: 2, when: When::Lit, needs_sun: false, tip: "A directional sun with a shadow map. On by default for a procedural sky, off for a panorama (which has no known sun)." },
    Row { key: "hd_sun_azimuth", label: "Azimuth", step: 1.0, decimals: 1, when: When::Lit, needs_sun: true, tip: "Compass bearing of the sun in degrees: 0 is +Z, 90 is +X." },
    Row { key: "hd_sun_elevation", label: "Elevation", step: 0.5, decimals: 1, when: When::Lit, needs_sun: true, tip: "Height of the sun above the horizon, in degrees." },
    Row { key: "hd_sun_color", label: "Colour", step: 0.01, decimals: 2, when: When::Lit, needs_sun: true, tip: "Colour of sunlight. Blank takes it from the atmosphere." },
    Row { key: "hd_sun_intensity", label: "Intensity", step: 0.1, decimals: 1, when: When::Lit, needs_sun: true, tip: "" },
    Row { key: "hd_shadow_strength", label: "Shadow strength", step: 0.05, decimals: 2, when: When::Lit, needs_sun: true, tip: "" },
    Row { key: "hd_sun_classic", label: "Sun in simple lighting", step: 0.1, decimals: 2, when: When::Lit, needs_sun: true, tip: "How bright this sun is in simple lighting, while Sun shadows is on (Low has it off). 0: there is no sun then, and a big lamp with Follows the sun stands in for it. 1: as bright as a lamp of Intensity 1 close by; those lamps are then out, as with full lighting. For example: 1.2 for an office with sunlight through its windows. With shadows off, or on a card with too little room, the lamps shine instead." },
    Row { key: "hd_turbidity", label: "Turbidity", step: 0.1, decimals: 1, when: When::Procedural, needs_sun: false, tip: "" },
    Row { key: "hd_rayleigh", label: "Rayleigh", step: 0.05, decimals: 2, when: When::Procedural, needs_sun: false, tip: "" },
    Row { key: "hd_mie", label: "Mie", step: 0.001, decimals: 3, when: When::Procedural, needs_sun: false, tip: "" },
    Row { key: "hd_mie_g", label: "Mie direction", step: 0.01, decimals: 2, when: When::Procedural, needs_sun: false, tip: "" },
    Row { key: "hd_clouds", label: "Moving clouds", step: 0.01, decimals: 2, when: When::Clouds, needs_sun: false, tip: "Clouds over the map's sky: its panorama, the procedural sky or the plain background, at every quality. Over a picture they take its light and stay behind its buildings. A procedural sky has them with full lighting, and with simple lighting once switched on here." },
    Row { key: "hd_cloud_cover", label: "Cover", step: 0.01, decimals: 2, when: When::Clouded, needs_sun: false, tip: "How much of the sky is cloud: 0 none, 1 nearly all." },
    Row { key: "hd_cloud_softness", label: "Softness", step: 0.01, decimals: 2, when: When::Clouded, needs_sun: false, tip: "Low: firm edges. High: thin, misty ones." },
    Row { key: "hd_wind_x", label: "Wind X", step: 1.0, decimals: 1, when: When::Clouded, needs_sun: false, tip: "Cloud drift along X, world units per second." },
    Row { key: "hd_wind_z", label: "Wind Z", step: 1.0, decimals: 1, when: When::Clouded, needs_sun: false, tip: "Cloud drift along Z, world units per second." },
    Row { key: "hd_cloud_shadows", label: "Shadows (full lighting)", step: 0.05, decimals: 2, when: When::Clouded, needs_sun: true, tip: "How dark the clouds' moving shadows are on the ground, with full lighting. They need the HD Sky's Sun." },
    Row { key: "hd_ground_color", label: "Ground colour", step: 0.01, decimals: 2, when: When::Procedural, needs_sun: false, tip: "The ground's colour, for the light it bounces back up." },
    Row { key: "hd_haze", label: "Haze density", step: 1e-05, decimals: 5, when: When::Lit, needs_sun: false, tip: "Aerial perspective: extinction per world unit. A map with distance fog switched on uses its fog instead." },
    Row { key: "hd_haze_falloff", label: "Haze falloff", step: 0.0001, decimals: 4, when: When::Lit, needs_sun: false, tip: "How fast the haze thins with height." },
    Row { key: "hd_brightness", label: "Brightness", step: 0.05, decimals: 2, when: When::Picture, needs_sun: false, tip: "How bright the whole picture is. 1: as it is made. For example: 1.3 for a map that is too dark on most screens, 0.7 for night. In simple lighting, more than 1 makes the map's lights, fog and ambient light brighter; the sky image, and the sunlight of terrain with Own sunlight, stay as they are." },
    Row { key: "hd_exposure", label: "Exposure", step: 0.1, decimals: 1, when: When::Picture, needs_sun: false, tip: "How much light the camera takes in, on top of what Fio works out from the map's sky and lights: 1 is twice as much, -1 half as much. Lamps glow more as it goes up. For example: 0.5 for a cellar with few lamps. Works with full lighting only (View > Quality: Medium and up); for simple lighting, at Low, use Brightness." },
    Row { key: "hd_bloom", label: "Bloom", step: 0.01, decimals: 2, when: When::Always, needs_sun: false, tip: "" },
    Row { key: "hd_ao", label: "Ambient occlusion", step: 0.05, decimals: 2, when: When::Always, needs_sun: false, tip: "" },
    Row { key: "hd_tint", label: "Tint", step: 0.01, decimals: 2, when: When::Always, needs_sun: false, tip: "White balance: a colour multiplied in before tone mapping." },
    Row { key: "hd_saturation", label: "Saturation", step: 0.01, decimals: 2, when: When::Always, needs_sun: false, tip: "" },
    Row { key: "hd_contrast", label: "Contrast", step: 0.01, decimals: 2, when: When::Picture, needs_sun: false, tip: "How far light and dark are apart. 1.05: the usual. For example: 1.25 for black shadows and bright lamps, 0.9 for mist. Works with full lighting only (View > Quality: Medium and up)." },
    Row { key: "hd_ambient_color", label: "Ambient light", step: 0.01, decimals: 2, when: When::Picture, needs_sun: false, tip: "The colour of the light that is everywhere, also where no lamp reaches. For example: pale blue for a moonlit yard. How much there is of it is the row below." },
    Row { key: "hd_ambient", label: "Ambient strength", step: 0.01, decimals: 2, when: When::Picture, needs_sun: false, tip: "How much light there is where no lamp reaches. 0.1: the usual. 0: none, so what no lamp reaches is black. For example: 0.3 for a map where you can see into every corner. The console command 'ambient' goes before it, till 'ambient default'." },
    Row { key: "hd_vignette", label: "Vignette", step: 0.01, decimals: 2, when: When::Always, needs_sun: false, tip: "" },
    Row { key: "hd_grain", label: "Film grain", step: 0.002, decimals: 3, when: When::Always, needs_sun: false, tip: "" },
];

impl Row {
    pub fn field(&self) -> &'static hd_sky::Field {
        hd_sky::field(self.key).expect("a row per field")
    }

    /// Which of [`SECTIONS`] it is in.
    pub fn section(&self) -> usize {
        match self.when {
            When::Picture => 0,
            When::Clouds | When::Clouded => 2,
            _ => 1,
        }
    }

    /// `refresh_visibility`.
    pub fn shown(&self, s: &HdSky) -> bool {
        let sky = match self.when {
            When::Always | When::Picture => true,
            When::Lit => s.sky != SKY_NONE,
            When::Procedural => s.sky == SKY_PROCEDURAL,
            When::Clouds => true,
            When::Clouded => s.has_clouds(),
        };
        sky && (!self.needs_sun || s.sun)
    }

    /// `_display_rgb`: the colour shown: the one stored, else the default
    /// (which is linear light), else `None` for "from the atmosphere".
    pub fn rgb(&self, stored: &Map) -> Option<[u8; 3]> {
        if let Some(a) = stored
            .get(self.key)
            .and_then(Value::as_array)
            .filter(|a| a.len() >= 3)
        {
            let c: Option<Vec<f64>> = a[..3].iter().map(Value::as_f64).collect();
            if let Some(c) = c {
                return Some([0, 1, 2].map(|i| c[i].round_ties_even().clamp(0.0, 255.0) as u8));
            }
        }
        match self.field().default {
            Shipped::Rgb(c) => {
                Some(c.map(|x| (255.0 * x.max(0.0).powf(1.0 / 2.2)).round_ties_even() as u8))
            }
            _ => None,
        }
    }

    /// What is stored for `value`: nothing for the default, so the map keeps
    /// only what its author set.
    pub fn stored(&self, value: Value) -> Option<Value> {
        if let (Kind::Float, Shipped::Num(d), Some(v)) =
            (self.field().kind, self.field().default, value.as_f64())
        {
            if (v - d).abs() <= self.step * 1e-3 {
                return None;
            }
        }
        Some(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(props: &str, image: &str) -> Vec<&'static str> {
        let p = fio_json::parse(props).unwrap();
        let s = hd_sky::sky_settings(p.as_object().unwrap(), image);
        ROWS.iter().filter(|r| r.shown(&s)).map(|r| r.key).collect()
    }

    #[test]
    fn a_row_for_every_field_in_order() {
        assert!(ROWS
            .iter()
            .map(|r| r.key)
            .eq(hd_sky::FIELDS.iter().map(|f| f.key)));
    }

    #[test]
    fn only_what_the_chosen_sky_uses_is_shown() {
        let none = shown("{}", "");
        assert!(
            none.contains(&"hd_sky")
                && none.contains(&"hd_bloom")
                && !none.contains(&"hd_sun")
                && !none.contains(&"hd_haze")
        );
        let panorama = shown("{}", "assets/x.webp");
        assert!(
            panorama.contains(&"hd_sun")
                && panorama.contains(&"hd_haze")
                && !panorama.contains(&"hd_sun_azimuth")
        );
        // A procedural sky has its sun unless the author took it away.
        assert_eq!(shown(r#"{"hd_sky": "procedural"}"#, "").len(), ROWS.len());
        assert!(
            !shown(r#"{"hd_sky": "procedural", "hd_sun": false}"#, "").contains(&"hd_sun_azimuth")
        );
    }

    #[test]
    fn a_default_is_not_stored_and_a_colour_shows_what_is_drawn() {
        let row = |k: &str| ROWS.iter().find(|r| r.key == k).unwrap();
        assert_eq!(row("hd_bloom").stored(Value::Float(0.1)), None);
        assert_eq!(
            row("hd_bloom").stored(Value::Float(0.11)),
            Some(Value::Float(0.11))
        );
        assert_eq!(row("hd_sun_color").rgb(&Map::new()), None);
        assert_eq!(
            row("hd_ground_color").rgb(&Map::new()),
            Some([123, 120, 114])
        );
        let mut m = Map::new();
        m.insert("hd_tint", fio_json::parse("[300, 10.6, -4]").unwrap());
        assert_eq!(row("hd_tint").rgb(&m), Some([255, 11, 0]));
    }

    /// Whatever the sky, and each in one place.
    #[test]
    fn the_picture_has_a_section_of_its_own_that_is_always_there() {
        assert_eq!((SECTIONS[0].0, SECTIONS[0].2), ("Picture", true));
        let picture = [
            "hd_brightness",
            "hd_exposure",
            "hd_contrast",
            "hd_ambient_color",
            "hd_ambient",
        ];
        for (props, image) in [
            ("{}", ""),
            ("{}", "assets/x.webp"),
            (r#"{"hd_sky": "procedural"}"#, ""),
        ] {
            let mut keys = shown(props, image);
            keys.retain(|k| ROWS.iter().any(|r| r.key == *k && r.section() == 0));
            assert_eq!(keys, picture, "{props} {image}");
        }
        let row = |k: &str| ROWS.iter().find(|r| r.key == k).unwrap();
        for (key, usual) in [
            ("hd_brightness", 1.0),
            ("hd_exposure", 0.0),
            ("hd_ambient", 0.1),
        ] {
            assert_eq!(row(key).stored(Value::Float(usual)), None, "{key}");
        }
        assert_eq!(row("hd_ambient_color").rgb(&Map::new()), Some([255; 3]));
    }

    #[test]
    fn clouds_have_a_section_of_their_own_under_any_sky() {
        let clouds = |props: &str, image: &str| -> Vec<&'static str> {
            let keys = shown(props, image);
            let of = |k: &&'static str| ROWS.iter().any(|r| r.key == *k && r.section() == 2);
            keys.into_iter().filter(of).collect()
        };
        for image in ["", "assets/x.webp"] {
            assert_eq!(clouds("{}", image), ["hd_clouds"]);
            let on = clouds(r#"{"hd_clouds": true}"#, image);
            assert_eq!(on.len(), 5, "{on:?}");
            assert!(!on.contains(&"hd_cloud_shadows"), "no sun, no shadows");
        }
        assert_eq!(clouds(r#"{"hd_sky": "procedural"}"#, "").len(), 6);
        assert_eq!(
            clouds(r#"{"hd_sky": "procedural", "hd_clouds": false}"#, ""),
            ["hd_clouds"]
        );
        // What the user sets is stored, the way it already is too.
        let row = ROWS.iter().find(|r| r.key == "hd_clouds").unwrap();
        assert_eq!(row.stored(Value::Bool(true)), Some(Value::Bool(true)));
        assert!(SKIES.iter().all(|k| !k.0.contains("cloud")));
    }
}
