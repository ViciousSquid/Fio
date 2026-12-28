//! What the renderers draw and how finely, as Settings > Advanced shows it
//! and `[Renderer]` in settings.ini keeps it: one table ([`ROWS`]), one entry
//! a row. An entry is all a row needs: the window draws it, the settings
//! file keeps it, "Reset All" resets it and [`Graphics`] holds
//! what it comes to. `docs/GRAPHICS.md` lists every feature, those without
//! a row too, and what they cost.
//!
//! **To add a row**: one entry in `rows!`, and read its value where the
//! feature is drawn, `graphics.get(Knob::Name)`.
//!
//! A row stands at Automatic (its key is missing, or `auto`) or at what the
//! user picked. Automatic is Advanced's full quality on every machine; in
//! Classic it is less on a low-power one. What was picked by hand counts
//! everywhere, in both directions.
//!
//! [`Graphics`] is worked out when the settings are read, and when they
//! change, never per frame: a dense table of numbers the passes read.

use crate::renderers::Renderer;
use crate::settings::{anisotropy, get_ini, parse_bool};

/// The Automatic of a switch that is as the map or the console has it.
pub const FOLLOWS: f32 = -1.0;
/// The section of every row's key.
pub const SECTION: &str = "Renderer";
/// The stored word for "Fio chooses".
pub const AUTO: &str = "auto";
/// `[Renderer] lowpower_mode`: `True`, `False`, or Fio finds out.
pub const LOW_POWER_KEY: &str = "lowpower_mode";

/// Whether Low-power Mode is on: as the user set it (`stored`), or else as
/// the `machine` is (`machine::low_power`).
pub fn low_power(stored: &str, machine: bool) -> bool {
    parse_bool(stored).unwrap_or(machine)
}

/// Which of a row's Automatics counts ([`Row::auto`]).
pub fn column(renderer: Renderer, low_power: bool) -> usize {
    match renderer {
        Renderer::Classic => usize::from(low_power),
        Renderer::Advanced => 2,
    }
}

/// One value a row can be set to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Choice {
    /// As settings.ini holds it.
    pub stored: &'static str,
    pub label: &'static str,
    pub value: f32,
}

const fn to(stored: &'static str, label: &'static str, value: f32) -> Choice {
    Choice {
        stored,
        label,
        value,
    }
}

/// Where the window shows a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// "Quality": a drop-down.
    Quality,
    /// "Features": a checkbox. Ticked is anything but 0; ticking it by hand
    /// is the full value (`auto[0]`, or on).
    Feature,
    /// Above those, in a box of its own.
    Own,
    /// Only in the file.
    File,
}

/// One row of the table.
#[derive(Clone, Copy, Debug)]
pub struct Row {
    pub knob: Knob,
    pub place: Place,
    pub label: &'static str,
    /// Its key in `[Renderer]`.
    pub key: &'static str,
    pub choices: &'static [Choice],
    /// Automatic: in Classic, in Classic on a low-power machine, in Advanced.
    pub auto: [f32; 3],
    /// Automatic goes with Shadow quality instead: at Low, Medium, High and
    /// Very High.
    pub with_shadows: Option<[f32; 4]>,
    /// Any number between these may stand in the file (the console writes
    /// them); without, only what `choices` lists.
    pub between: Option<(f32, f32)>,
    /// Classic has it. (Advanced has all.) The window shows no other row.
    pub in_classic: bool,
    /// The fragment shaders only this feature draws with: not made ahead of
    /// need while it is off (0).
    pub shaders: &'static [&'static str],
    pub tip: &'static str,
}

/// A row's fields that most leave alone.
const PLAIN: Row = Row {
    knob: Knob::RenderScale,
    place: Place::Feature,
    label: "",
    key: "",
    choices: SWITCH,
    auto: [1.0; 3],
    with_shadows: None,
    between: None,
    in_classic: true,
    shaders: &[],
    tip: "",
};

const SWITCH: &[Choice] = &[to("True", "On", 1.0), to("False", "Off", 0.0)];

macro_rules! rows {
    ($($knob:ident { $($field:ident: $value:expr),* $(,)? })*) => {
        /// The rows by name: a [`Graphics`]' index.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Knob { $($knob),* }

        /// Every row, in the window's order within its place.
        pub const ROWS: &[Row] = &[$(Row { knob: Knob::$knob, $($field: $value,)* ..PLAIN }),*];
    };
}

rows! {
    // -- A box of its own -----------------------------------------------------
    Anisotropy {
        place: Place::Own,
        label: "Anisotropy:",
        key: "anisotropy",
        choices: &[
            // (No choice of its own: 0 is what the file calls Automatic.)
            to("", "Default (Classic 2x, Advanced 8x)", 0.0),
            to("2", "2x", 2.0),
            to("4", "4x", 4.0),
            to("8", "8x", 8.0),
            to("16", "16x", 16.0),
        ],
        auto: [0.0; 3],
        tip: "How sharp textures stay on floors and walls seen at a slant. Classic stops at 4x.",
    }

    // -- Quality --------------------------------------------------------------
    // (Texture memory, before these, is `texture_budget.rs`'s, which reads
    // the next one's key too.)
    SmallestTexture {
        place: Place::Quality,
        label: "Smallest texture:",
        key: "texture_smallest",
        choices: &[
            to("64", "64 px", 64.0),
            to("128", "128 px", 128.0),
            to("256", "256 px", 256.0),
            to("512", "512 px", 512.0),
            to("1024", "1024 px", 1024.0),
        ],
        auto: [256.0; 3],
        tip: "When the texture memory is full the largest textures are shrunk first, step by step, to no less than this.",
    }
    RenderScale {
        place: Place::Quality,
        label: "Render scale:",
        key: "render_scale",
        choices: &[
            to("50", "50%", 50.0),
            to("67", "67%", 67.0),
            to("75", "75%", 75.0),
            to("100", "100%", 100.0),
            to("150", "150%", 150.0),
            to("200", "200%", 200.0),
        ],
        auto: [100.0, 75.0, 100.0],
        tip: "How many pixels the 3D view is drawn with before it is fitted to the window. Text and menus stay sharp.\n\
              The surest gain of all: 50% draws a quarter of the pixels, 200% four times as many.",
    }
    // (On or off is Enable Dynamic Shadows, and the user's alone.)
    ShadowSize {
        place: Place::Quality,
        label: "Shadow quality:",
        key: "shadow_map_size",
        choices: &[
            to("256", "Low", 256.0),
            to("512", "Medium", 512.0),
            to("1024", "High", 1024.0),
            to("2048", "Very High", 2048.0),
        ],
        auto: [1024.0, 512.0, 1024.0],
        between: Some((256.0, 2048.0)),
        tip: "The size of a lamp's shadow picture (256 to 2048 pixels), how soft its edges are, and the size of the sun's.\n\
              Each step up is four times the memory (High: 24 MB a lamp) and more to draw when something in its light moves.",
    }
    ShadowLamps {
        place: Place::Quality,
        label: "Shadowed lights:",
        key: "shadow_lamps",
        choices: &[
            to("1", "1", 1.0),
            to("2", "2", 2.0),
            to("4", "4", 4.0),
            to("8", "8", 8.0),
        ],
        auto: [8.0; 3],
        tip: "How many lamps cast shadows at once, the nearest first. The others still give light, through walls.\n\
              Every lamp costs its picture's memory, and time whenever something in its light moves.",
    }
    Water {
        place: Place::Quality,
        label: "Water quality:",
        key: "water_detail",
        choices: &[
            to("0", "Low", 0.0),
            to("1", "Medium", 1.0),
            to("2", "High", 2.0),
        ],
        auto: [2.0, 1.0, 2.0],
        tip: "High: each water as its map made it. Medium: none reflects what is on the screen or fades with depth.\n\
              Low: nor does it bend what is behind it, which saves a copy of the picture too.",
    }
    Reflections {
        place: Place::Quality,
        label: "Reflections:",
        key: "reflections",
        choices: &[
            to("8", "Low", 8.0),
            to("16", "Medium", 16.0),
            to("32", "High", 32.0),
            to("48", "Very High", 48.0),
        ],
        auto: [32.0; 3],
        in_classic: false,
        tip: "How far each shiny pixel feels its way across the picture for what it mirrors. Screen reflections, below, switches it off.",
    }
    SkySize {
        place: Place::Quality,
        label: "Sky quality:",
        key: "sky_cubemap_size",
        choices: &[
            to("128", "Low", 128.0),
            to("256", "Medium", 256.0),
            to("384", "High", 384.0),
            to("512", "Very High", 512.0),
            to("1024", "Ultra", 1024.0),
            to("2048", "Highest", 2048.0),
        ],
        auto: [384.0, 256.0, 384.0],
        between: Some((64.0, 2048.0)),
        tip: "The width of each side of the box a sky picture is drawn on, 128 to 2048 pixels.\n\
              A finer one takes memory (Very High: 6 MB, Highest: 96 MB), hardly any time.",
    }
    ModelDistance {
        place: Place::Quality,
        label: "Object distance:",
        key: "model_distance",
        choices: &[
            to("25", "25%", 25.0),
            to("50", "50%", 50.0),
            to("75", "75%", 75.0),
            to("100", "100%", 100.0),
        ],
        auto: [100.0, 75.0, 100.0],
        tip: "How far off models are drawn, of the map's view distance. Nearer saves their triangles; they appear closer by.",
    }
    FrameLimit {
        place: Place::Quality,
        label: "Frame rate limit:",
        key: "frame_limit",
        choices: &[
            to("0", "None", 0.0),
            to("30", "30", 30.0),
            to("60", "60", 60.0),
            to("75", "75", 75.0),
            to("120", "120", 120.0),
            to("144", "144", 144.0),
            to("240", "240", 240.0),
        ],
        auto: [0.0; 3],
        tip: "Fio waits rather than draw more pictures a second than this. Costs nothing; saves power, heat and fan noise.",
    }
    // The console's `antialiasing X` (`antialias.rs` reads it).
    Antialiasing {
        place: Place::Quality,
        label: "Antialiasing:",
        key: "antialiasing",
        choices: &[
            to("0", "Off", 0.0),
            to("1", "Edge filter", 1.0),
            to("2", "2 samples", 2.0),
            to("4", "4 samples", 4.0),
            to("8", "8 samples", 8.0),
        ],
        auto: [0.0, 0.0, 1.0],
        tip: "How edges are smoothed: a filter over the finished picture, or that many samples in each pixel.",
    }

    // -- Features -------------------------------------------------------------
    AmbientOcclusion {
        label: "Ambient occlusion",
        key: "ambient_occlusion",
        choices: &[
            to("0", "Off", 0.0),
            to("6", "Coarse", 6.0),
            to("12", "Normal", 12.0),
            to("16", "Fine", 16.0),
        ],
        auto: [12.0; 3],
        in_classic: false,
        shaders: &["ao_fs", "ao_blur_fs"],
        tip: "The soft dark where things meet. Two passes at half size.",
    }
    Bloom {
        label: "Bloom",
        key: "bloom",
        in_classic: false,
        shaders: &["bloom_down0_fs", "bloom_down_fs", "bloom_up_fs"],
        tip: "The glow round what is very bright, as strong as the map asks. Nine small passes.",
    }
    SunShafts {
        label: "Sun shafts",
        key: "sun_shafts",
        in_classic: false,
        shaders: &["shafts_fs"],
        tip: "The rays past an edge that hides the sun. One pass at half size, only while the sun is in or near the picture.",
    }
    SunShadows {
        label: "Sun shadows",
        key: "sun_shadows",
        tip: "The shadows the sun casts, where the map has a sun. Its picture (16 MB) is drawn again when something in it moves.\n\
              Classic has a sun where the Player Start's Sun in Classic says so. Off, lamps that follow the sun shine there instead.",
    }
    ScreenReflections {
        label: "Screen reflections",
        key: "screen_reflections",
        auto: [1.0, 0.0, 1.0],
        shaders: &["mip0_fs", "mip_fs"],
        tip: "What is on the screen, mirrored in polished floors (Advanced), water and wet patches (both).\n\
              Among Advanced's dearest: every shiny pixel feels its way across the picture.",
    }
    Probes {
        label: "Reflection probes",
        key: "reflection_probes",
        tip: "The surroundings a map's Reflection Probes picture, for shiny things and water. Off, those show the sky.\n\
              Each is six small views drawn once, when a map opens and when Play starts, and 0.5 MB.",
    }
    Mirrors {
        label: "Mirrors",
        key: "mirrors",
        choices: &[
            to("0", "Off", 0.0),
            to("1", "1", 1.0),
            to("2", "2", 2.0),
            to("4", "4", 4.0),
            to("8", "8", 8.0),
        ],
        auto: [8.0, 2.0, 8.0],
        tip: "Off, a mirror is a dark pane. Each in view draws the world once more, over the part of the view it fills.\n\
              Up to eight at once; two in Classic's low-power Automatic.",
    }
    Parallax {
        label: "Surface depth",
        key: "parallax",
        choices: &[
            to("0", "Off", 0.0),
            to("0.5", "Half", 0.5),
            to("1", "Normal", 1.0),
            to("2", "Double", 2.0),
        ],
        between: Some((0.0, crate::hd_material::PARALLAX_MAX)),
        in_classic: false,
        tip: "How deep bricks and tiles look (parallax; the console's r_parallax). Up to 20 look-ups in each near pixel.",
    }
    Cookies {
        label: "Light cookies",
        key: "light_cookies",
        tip: "The pictures lamps project (a window's bars, a fan's blades). Off, such a lamp shines evenly.\n\
              Each takes 1.3 MB, and one look-up in every pixel its lamp reaches.",
    }
    FogVolumes {
        label: "Fog volumes",
        key: "fog_volumes",
        choices: &[
            to("0", "Off", 0.0),
            to("1", "Flat", 1.0),
            to("2", "Half the steps", 2.0),
            to("3", "Full", 3.0),
        ],
        auto: [3.0, 2.0, 3.0],
        shaders: &["fog_fs", "march_fs", "fog_bake_fs"],
        tip: "The fog brushes of a map: up to 56 steps through each in every pixel of it (half in Classic's low-power Automatic).\n\
              A map's distance fog is not touched.",
    }
    HeatHaze {
        label: "Heat haze",
        key: "heat_haze",
        auto: [1.0, 0.0, 1.0],
        shaders: &["heat_haze_fs", "explosion_haze_fs", "trail_fs"],
        tip: "The shimmer over fires and explosions, and the warp behind whatever flies: a red flyer's has a touch of red.\n\
              Costs a copy of the picture while there is some.",
    }
    MuzzleLight {
        label: "Muzzle light",
        key: "muzzle_light",
        shaders: &[],
        tip: "A shot fired in the dark lights what is near for a moment. Example: a gun fight in an unlit tunnel.\n\
              Where it is light already there is none, and it costs nothing. It casts no shadows.",
    }
    Clouds {
        label: "Clouds",
        key: "clouds",
        shaders: &["clouds_fs"],
        tip: "Off, no map has moving clouds. Whether a map has any is its own setting.\n\
              One look-up in each pixel of sky, and 1.4 MB.",
    }
    Caustics {
        label: "Water caustics",
        key: "water_caustics",
        auto: [1.0, 0.0, 1.0],
        tip: "The dancing light water casts on what is round it, where the map asks for it.\n\
              Each water counts as one more lamp, with a pattern worked out in every pixel it reaches.",
    }
    Ripples {
        label: "Water ripples",
        key: "water_ripples",
        tip: "The small ripples on every water; its waves stay. Three look-ups in each pixel of water, and their picture's memory.",
    }
    LensWater {
        label: "Water on the lens",
        key: "lens_water",
        auto: [1.0, 0.0, 1.0],
        tip: "The drops left on the view on coming out of water. One pass and a copy of the picture while it is wet.",
    }
    Particles {
        label: "Particles",
        key: "particles",
        choices: &[
            to("0", "Off", 0.0),
            to("25", "A quarter", 25.0),
            to("50", "Half", 50.0),
            to("100", "All", 100.0),
        ],
        auto: [100.0, 50.0, 100.0],
        shaders: &["particle_fs"],
        tip: "The smoke, steam, sparks and mist of a map's Effects. Many big ones on top of one another are dear.\n\
              Fires and explosions stay. Half as many in Classic's low-power Automatic.",
    }
    FilmGrain {
        label: "Film grain",
        key: "film_grain",
        in_classic: false,
        tip: "The fine noise laid over the picture, as strong as the map asks. Costs next to nothing either way.",
    }
    Vignette {
        label: "Vignette",
        key: "vignette",
        in_classic: false,
        tip: "The picture's darker corners, as strong as the map asks. Costs next to nothing either way.",
    }

    // Never touched, it follows the map's or the console's (`Scene`).
    Radiosity {
        label: "Radiosity",
        key: "radiosity",
        auto: [FOLLOWS; 3],
        in_classic: false,
        tip: "Bounce lighting from the sky",
    }

    // -- Only in the file -----------------------------------------------------
    ShadowLimit {
        place: Place::File,
        label: "Lamps' own shadow sizes, at most",
        key: "shadow_map_limit",
        choices: &[
            to("4096", "As the map says", 4096.0),
            to("2048", "2048", 2048.0),
            to("1024", "1024", 1024.0),
            to("512", "512", 512.0),
        ],
        with_shadows: Some([512.0, 1024.0, 4096.0, 4096.0]),
        tip: "One lamp at 4096 takes 384 MB, and every other lamp's picture then has that size too.",
    }
    ShadowEdges {
        place: Place::File,
        label: "Shadow edges",
        key: "shadow_edges",
        choices: &[to("2", "Soft", 2.0), to("1", "Less soft", 1.0), to("0", "Hard", 0.0)],
        with_shadows: Some([0.0, 1.0, 2.0, 2.0]),
        tip: "How often each pixel looks at a lamp's shadow picture: soft 20 times in Classic and 9 in Advanced, less soft 4 times, hard once.",
    }
    SunShadowSize {
        place: Place::File,
        label: "Sun shadow size",
        key: "sun_shadow_size",
        choices: &[
            to("1024", "1024", 1024.0),
            to("2048", "2048", 2048.0),
            to("4096", "4096", 4096.0),
        ],
        with_shadows: Some([1024.0, 1024.0, 2048.0, 4096.0]),
        tip: "The size of the sun's shadow picture. 2048 takes 16 MB, 4096 takes 64 MB.",
    }
    CloudShadows {
        place: Place::File,
        label: "Cloud shadows",
        key: "cloud_shadows",
        in_classic: false,
        tip: "The shadows a procedural sky's clouds draw over the ground. Two look-ups in each sunlit pixel.",
    }
    MaterialMaps {
        place: Place::File,
        label: "Surface relief",
        key: "material_maps",
        in_classic: false,
        tip: "The bumps, gloss and metal of a texture, which Fio works out for those that come without.",
    }
    LodBias {
        place: Place::File,
        label: "Texture sharpness",
        key: "lodbias",
        choices: &[
            to("-1", "Sharper", -1.0),
            to("0", "Normal", 0.0),
            to("1", "Softer", 1.0),
            to("2", "Softest", 2.0),
        ],
        auto: [0.0; 3],
        between: Some((-crate::hd_material::LOD_BIAS_MAX, crate::hd_material::LOD_BIAS_MAX)),
        in_classic: false,
        tip: "Which size of a texture is taken at a distance (the console's r_lodbias).",
    }
    Grass {
        place: Place::File,
        label: "Grass",
        key: "grass",
        choices: &[
            to("100", "All", 100.0),
            to("50", "The near half", 50.0),
            to("0", "Off", 0.0),
        ],
        auto: [100.0, 50.0, 100.0],
        shaders: &["grass_fs"],
        tip: "The blades on a terrain. Off also lets a view with grass in it rest while nothing else moves.",
    }
    Decals {
        place: Place::File,
        label: "Decals",
        key: "decals",
        shaders: &["decal_fs", "blood_spec_fs", "stain_fs", "emissive_fs", "wet_fs"],
        tip: "Posters, stains and wet patches a map places, scorch marks and blood.",
    }
    PlayerShadows {
        place: Place::File,
        label: "Player shadows",
        key: "playershadows",
        auto: [0.0; 3],
        tip: "Players and monsters throw their own shape as a shadow, away from each lamp near them. Example: playershadows = True.",
    }
}

/// The rows the window shows in `place` while `renderer` draws.
pub fn shown(place: Place, renderer: Renderer) -> impl Iterator<Item = &'static Row> {
    ROWS.iter()
        .filter(move |r| r.place == place && (r.in_classic || renderer != Renderer::Classic))
}

/// How many rows there are.
pub const COUNT: usize = ROWS.len();

/// What a stored word sets a row to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pick {
    Auto,
    /// One of `choices`, by its place.
    Listed(usize),
    /// A number of the file's own, in the row's range.
    Own(f32),
}

impl Row {
    /// What `stored` means: Automatic when missing, unknown or 0 where 0 is
    /// no choice (`anisotropy`).
    pub fn pick(&self, stored: &str) -> Pick {
        // (Its own rule: what is between two of its steps is the lower.)
        let filter = (self.knob == Knob::Anisotropy).then(|| anisotropy(stored).to_string());
        let stored = filter.as_deref().unwrap_or(stored).trim();
        let same = |c: &Choice| !c.stored.is_empty() && c.stored.eq_ignore_ascii_case(stored);
        if let Some(i) = self.choices.iter().position(same) {
            return Pick::Listed(i);
        }
        let number = stored.parse::<f32>().ok().filter(|v| v.is_finite());
        let number = match (number, parse_bool(stored)) {
            // (`on` and `off`, whatever the row's own words are.)
            (None, Some(false)) => Some(0.0),
            (_, Some(on)) if self.choices[0].stored == "True" => Some(f32::from(u8::from(on))),
            (n, _) => n,
        };
        let Some(mut v) = number else {
            return Pick::Auto;
        };
        if let Some((low, high)) = self.between {
            v = v.clamp(low, high);
        }
        let listed = |c: &Choice| !c.stored.is_empty() && c.value == v;
        match (self.choices.iter().position(listed), self.between) {
            (Some(i), _) => Pick::Listed(i),
            (None, Some(_)) => Pick::Own(v),
            (None, None) => Pick::Auto,
        }
    }

    /// The stored word a checkbox writes.
    pub fn switched(&self, on: bool) -> &'static str {
        let full = match self.auto[0] {
            FOLLOWS => 1.0,
            v => v,
        };
        let v = if on { full } else { 0.0 };
        let listed = self.choices.iter().find(|c| c.value == v);
        listed.map_or(AUTO, |c| c.stored)
    }

    pub fn value(&self, stored: &str, auto: f32) -> f32 {
        match self.pick(stored) {
            Pick::Auto => auto,
            Pick::Listed(i) => self.choices[i].value,
            Pick::Own(v) => v,
        }
    }

    /// `v` in the row's words.
    pub fn name_of(&self, v: f32) -> String {
        let listed = self.choices.iter().find(|c| c.value == v);
        listed.map_or_else(|| crate::hd_material::show(v), |c| c.label.to_string())
    }
}

/// Every row's value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Graphics([f32; COUNT]);

impl Default for Graphics {
    /// All Automatic, in Classic on a machine that is not low-power.
    fn default() -> Graphics {
        Graphics::new(|_| None, 0)
    }
}

impl Graphics {
    /// `column`: which Automatics ([`column`]).
    fn new(stored: impl Fn(&Row) -> Option<String>, column: usize) -> Graphics {
        let mut g = Graphics([0.0; COUNT]);
        for r in ROWS.iter() {
            // (Shadow quality comes before what goes with it.)
            let step = [512.0, 1024.0, 2048.0].map(|least| g.get(Knob::ShadowSize) >= least);
            let step = step.into_iter().filter(|s| *s).count();
            let auto = r.with_shadows.map_or(r.auto[column], |by| by[step]);
            g.set(r.knob, r.value(&stored(r).unwrap_or_default(), auto));
        }
        g
    }

    /// As settings.ini's `text` has them, on this computer: while Classic
    /// draws, and while Advanced does (`[renderer as usize]`).
    pub fn read(text: &str) -> [Graphics; 2] {
        Graphics::read_on(text, crate::machine::low_power().low_power)
    }

    /// The same on a computer that is a low-power one, or not.
    pub fn read_on(text: &str, machine: bool) -> [Graphics; 2] {
        let word = get_ini(text, SECTION, LOW_POWER_KEY).unwrap_or_default();
        let low = low_power(&word, machine);
        crate::renderers::RENDERERS
            .map(|r| Graphics::new(|row| get_ini(text, SECTION, row.key), column(r, low)))
    }

    pub fn get(&self, knob: Knob) -> f32 {
        self.0[knob as usize]
    }

    pub fn on(&self, knob: Knob) -> bool {
        self.get(knob) > 0.0
    }

    /// A value for the run alone (tests, the console).
    pub fn set(&mut self, knob: Knob, value: f32) {
        self.0[knob as usize] = value;
    }

    /// Whether the pipeline of fragment shader `name` is one of a feature
    /// that is off: nobody makes it ahead of need.
    pub fn leaves_out(&self, name: &str) -> bool {
        let name = name.strip_suffix("_hd").unwrap_or(name);
        ROWS.iter()
            .any(|r| !self.on(r.knob) && r.shaders.contains(&name))
    }

    /// Advanced's preset with what is switched off, or set finer or coarser.
    /// (Whatever of `preset` is not Fio's own stays: `--hd-preset`.)
    pub fn limit(&self, preset: crate::hd::HdPreset) -> crate::hd::HdPreset {
        let own = crate::hd::HD_HIGH;
        let mut p = preset;
        let scale = |v: f64, knob: Knob| if self.on(knob) { v } else { 0.0 };
        p.bloom = scale(p.bloom, Knob::Bloom);
        p.sun_shafts = scale(p.sun_shafts, Knob::SunShafts);
        p.cloud_shadows = scale(p.cloud_shadows, Knob::CloudShadows);
        p.ambient_occlusion = scale(p.ambient_occlusion, Knob::AmbientOcclusion);
        if p.ao_taps == own.ao_taps && self.on(Knob::AmbientOcclusion) {
            p.ao_taps = self.get(Knob::AmbientOcclusion) as u32;
        }
        p.reflections &= self.on(Knob::ScreenReflections);
        if p.ssr_steps == own.ssr_steps {
            p.ssr_steps = self.get(Knob::Reflections) as u32;
        }
        if p.shadow_size == own.shadow_size {
            p.shadow_size = self.get(Knob::SunShadowSize) as u32;
        }
        if !self.on(Knob::SunShadows) {
            p.shadow_size = 0;
        }
        p
    }

    /// The map's look without what is switched off in its last pass.
    pub fn look(&self, look: crate::hd::Look) -> crate::hd::Look {
        let kept = |v: f32, knob: Knob| if self.on(knob) { v } else { 0.0 };
        crate::hd::Look {
            grain: kept(look.grain, Knob::FilmGrain),
            vignette: kept(look.vignette, Knob::Vignette),
            ..look
        }
    }

    /// A view of `size` pixels as it is drawn.
    pub fn drawn_size(&self, size: [u32; 2]) -> [u32; 2] {
        let k = self.get(Knob::RenderScale);
        if k == 100.0 {
            return size;
        }
        // (Every card takes 8192.)
        let k = (f64::from(k) / 100.0).min(8192.0 / f64::from(size[0].max(size[1]).max(1)));
        size.map(|v| ((f64::from(v) * k).round() as u32).max(1))
    }

    /// The least time between two pictures.
    pub fn frame_time(&self) -> Option<std::time::Duration> {
        let v = self.get(Knob::FrameLimit);
        (v > 0.0).then(|| std::time::Duration::from_secs_f64(1.0 / f64::from(v)))
    }
}

#[cfg(test)]
#[path = "graphics_tests.rs"]
mod tests;
