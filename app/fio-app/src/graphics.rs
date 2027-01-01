//! What the renderer draws and how finely, as Settings > Advanced shows it
//! and `[Renderer]` in settings.ini keeps it: one table ([`ROWS`]), one entry
//! a row. An entry is all a row needs: the window draws it, the settings
//! file keeps it, Reset and Detect give it back to Automatic and [`Graphics`] holds
//! what it comes to. `docs/GRAPHICS.md` lists every feature, those without
//! a row too, and what they cost.
//!
//! **To add a row**: one entry in `rows!`, and read its value where the
//! feature is drawn, `graphics.get(Knob::Name)`.
//!
//! A row stands at Automatic (its key is missing, or `auto`) or at what the
//! user picked. Automatic is what the level of quality has for it
//! (`quality.rs`), and the level goes by the machine until one is picked. What
//! was picked by hand counts at every level, in both directions.
//!
//! [`Graphics`] is worked out when the settings are read, and when they
//! change, never per frame: a dense table of numbers the passes read.

use crate::quality::{Lighting, Quality, LEVELS};
use crate::settings::{anisotropy, get_ini, parse_bool};

/// The Automatic of a switch that is as the map or the console has it.
pub const FOLLOWS: f32 = -1.0;
/// The section of every row's key.
pub const SECTION: &str = "Renderer";
/// The stored word for "Fio chooses".
pub const AUTO: &str = "auto";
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

/// The box of the window a row's slider is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Picture,
    Shadows,
    Textures,
    Distance,
    Water,
    Effects,
}

/// The boxes, from the top, and their titles.
pub const PLACES: [(Place, &str); 6] = [
    (Place::Picture, "Picture"),
    (Place::Shadows, "Shadows"),
    (Place::Textures, "Textures and surfaces"),
    (Place::Distance, "Distance and detail"),
    (Place::Water, "Water, mirrors and reflections"),
    (Place::Effects, "Light and effects"),
];

/// One row of the table.
#[derive(Clone, Copy, Debug)]
pub struct Row {
    pub knob: Knob,
    pub place: Place,
    pub label: &'static str,
    /// Its key in `[Renderer]`.
    pub key: &'static str,
    pub choices: &'static [Choice],
    /// Automatic: at Low, Medium, High and Ultra. Low is the least the row
    /// can be, always.
    pub auto: [f32; LEVELS.len()],
    /// Automatic goes with Shadow quality instead: at Low, Medium, High and
    /// Very High.
    pub with_shadows: Option<[f32; 4]>,
    /// Any number between these may stand in the file (the console writes
    /// them); without, only what `choices` lists.
    pub between: Option<(f32, f32)>,
    /// Simple lighting has it. (Full has all.) The window dims every other
    /// row while the view is lit simply.
    pub in_simple: bool,
    /// The fragment shaders only this feature draws with: not made ahead of
    /// need while it is off (0).
    pub shaders: &'static [&'static str],
    pub tip: &'static str,
}

/// A row's fields that most leave alone.
const PLAIN: Row = Row {
    knob: Knob::RenderScale,
    place: Place::Effects,
    label: "",
    key: "",
    choices: SWITCH,
    auto: [1.0; 4],
    with_shadows: None,
    between: None,
    in_simple: true,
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
    // How all of it is lit (`quality::Lighting`): the value is that enum's.
    // (Where the card cannot run the full one it is simple, whatever stands here.)
    Lighting {
        place: Place::Picture,
        label: "Lighting",
        key: "lighting",
        choices: &[
            to("simple", "Simple", Lighting::Simple as u8 as f32),
            to("full", "Full", Lighting::Full as u8 as f32),
        ],
        auto: [0.0, 1.0, 1.0, 1.0],
        tip: "Full: sun, sky, shiny and rough surfaces, light brighter than the screen. Simple: colours and lamps alone, for the weakest graphics.\n\
              The largest step of all but the render scale. With Simple the dimmed settings, which only Full has, do nothing.",
    }
    // (Texture memory, before these, is `texture_budget.rs`'s, which reads
    // the next one's key too.)
    SmallestTexture {
        place: Place::Textures,
        label: "Smallest texture",
        key: "texture_smallest",
        choices: &[
            to("64", "64 px", 64.0),
            to("128", "128 px", 128.0),
            to("256", "256 px", 256.0),
            to("512", "512 px", 512.0),
            to("1024", "1024 px", 1024.0),
        ],
        auto: [64.0, 256.0, 256.0, 256.0],
        tip: "When the texture memory is full the largest textures are shrunk first, step by step, to no less than this.",
    }
    Anisotropy {
        place: Place::Textures,
        label: "Anisotropy",
        key: "anisotropy",
        choices: &[
            to("2", "2x", 2.0),
            to("4", "4x", 4.0),
            to("8", "8x", 8.0),
            to("16", "16x", 16.0),
        ],
        auto: [2.0, 4.0, 8.0, 16.0],
        tip: "How sharp textures stay on floors and walls seen at a slant.",
    }
    RenderScale {
        place: Place::Picture,
        label: "Render scale",
        key: "render_scale",
        choices: &[
            to("50", "50%", 50.0),
            to("67", "67%", 67.0),
            to("75", "75%", 75.0),
            to("100", "100%", 100.0),
            to("150", "150%", 150.0),
            to("200", "200%", 200.0),
        ],
        auto: [50.0, 75.0, 100.0, 100.0],
        tip: "How many pixels the 3D view is drawn with before it is fitted to the window. Text and menus stay sharp.\n\
              The surest gain of all: 50% draws a quarter of the pixels, 200% four times as many.",
    }
    // (On or off is Dynamic shadows, before it, and the user's alone.)
    ShadowSize {
        place: Place::Shadows,
        label: "Shadow quality",
        key: "shadow_map_size",
        choices: &[
            to("256", "Low", 256.0),
            to("512", "Medium", 512.0),
            to("1024", "High", 1024.0),
            to("2048", "Very High", 2048.0),
        ],
        auto: [256.0, 512.0, 1024.0, 2048.0],
        between: Some((256.0, 2048.0)),
        tip: "The size of a lamp's shadow picture (256 to 2048 pixels), how soft its edges are, and the size of the sun's.\n\
              Each step up is four times the memory (High: 24 MB a lamp) and more to draw when something in its light moves.",
    }
    ShadowLamps {
        place: Place::Shadows,
        label: "Shadowed lights",
        key: "shadow_lamps",
        choices: &[
            to("1", "1", 1.0),
            to("2", "2", 2.0),
        ],
        // (Two is the most there is: the owner, 2026-12-28.)
        auto: [1.0, 2.0, 2.0, 2.0],
        tip: "How many lamps cast shadows at once, those in the picture first and of them the nearest: two at most, beside the sun. The others still give light, through walls.\n\
              Every lamp costs its picture's memory, and time whenever something in its light moves.",
    }
    Water {
        place: Place::Water,
        label: "Water quality",
        key: "water_detail",
        choices: &[
            to("0", "Low", 0.0),
            to("1", "Medium", 1.0),
            to("2", "High", 2.0),
        ],
        auto: [0.0, 1.0, 2.0, 2.0],
        tip: "High: each water as its map made it. Medium: none reflects what is on the screen or fades with depth.\n\
              Low: nor does it bend what is behind it, which saves a copy of the picture too.",
    }
    Reflections {
        place: Place::Water,
        label: "Reflections",
        key: "reflections",
        choices: &[
            to("8", "Low", 8.0),
            to("16", "Medium", 16.0),
            to("32", "High", 32.0),
            to("48", "Very High", 48.0),
        ],
        auto: [8.0, 16.0, 32.0, 48.0],
        in_simple: false,
        tip: "How far each shiny pixel feels its way across the picture for what it mirrors. Screen reflections switches it off.",
    }
    SkySize {
        place: Place::Picture,
        label: "Sky quality",
        key: "sky_cubemap_size",
        choices: &[
            to("64", "Lowest", 64.0),
            to("128", "Low", 128.0),
            to("256", "Medium", 256.0),
            to("384", "High", 384.0),
            to("512", "Very High", 512.0),
            to("1024", "Ultra", 1024.0),
            to("2048", "Highest", 2048.0),
        ],
        auto: [64.0, 256.0, 384.0, 1024.0],
        between: Some((64.0, 2048.0)),
        tip: "The width of each side of the box a sky picture is drawn on, 64 to 2048 pixels.\n\
              A finer one takes memory (Very High: 6 MB, Highest: 96 MB), hardly any time.",
    }
    ModelDistance {
        place: Place::Distance,
        label: "Object distance",
        key: "model_distance",
        choices: &[
            to("25", "25%", 25.0),
            to("50", "50%", 50.0),
            to("75", "75%", 75.0),
            to("100", "100%", 100.0),
        ],
        auto: [25.0, 100.0, 100.0, 100.0],
        tip: "How far off models are drawn, of the map's view distance. Nearer saves their triangles; they appear closer by.\n\
              Monsters and what can be taken are drawn as far off as ever.",
    }
    ModelDetail {
        place: Place::Distance,
        label: "Object detail",
        key: "model_detail",
        choices: &[
            to("25", "25%", 25.0),
            to("50", "50%", 50.0),
            to("75", "75%", 75.0),
            to("100", "100%", 100.0),
            to("150", "150%", 150.0),
            to("200", "200%", 200.0),
            to("400", "400%", 400.0),
        ],
        auto: [25.0, 75.0, 100.0, 200.0],
        between: Some((25.0, 1000.0)),
        tip: "How far off models keep their finer shapes. A model far away is drawn with fewer triangles, in up to three steps.\n\
              At 50% each step comes at half the distance: far fewer triangles, and shapes that look simpler from nearer by.",
    }
    SmallObjects {
        place: Place::Distance,
        label: "Smallest object",
        key: "smallest_object",
        choices: &[
            to("0", "All drawn", 0.0),
            to("1", "1 px", 1.0),
            to("2", "2 px", 2.0),
            to("4", "4 px", 4.0),
            to("8", "8 px", 8.0),
            to("16", "16 px", 16.0),
        ],
        auto: [16.0, 1.0, 0.0, 0.0],
        between: Some((0.0, 16.0)),
        tip: "Models that would be less than this many pixels across are left out. Example: cups on a desk at the far end of a hall.\n\
              Their shadows stay. Monsters and what can be taken are always drawn.",
    }
    TerrainDetail {
        place: Place::Distance,
        label: "Terrain detail",
        key: "terrain_detail",
        choices: &[
            to("25", "25%", 25.0),
            to("50", "50%", 50.0),
            to("75", "75%", 75.0),
            to("100", "100%", 100.0),
            to("150", "150%", 150.0),
            to("200", "200%", 200.0),
        ],
        auto: [25.0, 75.0, 100.0, 150.0],
        between: Some((25.0, 400.0)),
        tip: "How far off the ground keeps its finer shapes, in four steps. Only what is drawn: nobody walks differently on it.",
    }
    InnerViews {
        place: Place::Water,
        label: "Mirror and portal size",
        key: "inner_view_scale",
        choices: &[
            to("25", "25%", 25.0),
            to("50", "50%", 50.0),
            to("75", "75%", 75.0),
            to("100", "100%", 100.0),
        ],
        auto: [25.0, 75.0, 100.0, 100.0],
        between: Some((25.0, 100.0)),
        tip: "How many pixels what is seen in a mirror or through a portal is drawn with, of the view's own.\n\
              Each of them draws the world once more: at 50% with a quarter of the pixels.",
    }
    GuiDistance {
        place: Place::Distance,
        label: "Screens drawn from",
        key: "gui_draw_distance",
        choices: &[
            to("256", "256", 256.0),
            to("512", "512", 512.0),
            to("1024", "1024", 1024.0),
            to("2048", "2048", 2048.0),
            to("4096", "4096", 4096.0),
            to("0", "Any distance", 0.0),
        ],
        auto: [256.0, 1024.0, 1024.0, 2048.0],
        between: Some((0.0, 1.0e6)),
        tip: "How near one must be, in units, for a GUI screen in the world to be drawn. Example: a keypad beside a door.",
    }
    LightsAtOnce {
        place: Place::Distance,
        label: "Lights at once",
        key: "lights_at_once",
        choices: &[
            to("32", "32", 32.0),
            to("64", "64", 64.0),
            to("128", "128", 128.0),
            to("256", "256", 256.0),
            to("512", "512", 512.0),
        ],
        auto: [32.0, 512.0, 512.0, 512.0],
        tip: "How many lamps shine at a time, the nearest first. Only for a map with very many: a pixel pays for no lamp that does not reach it.\n\
              Fewer than are in view, and the far ones go out.",
    }
    FrameLimit {
        place: Place::Picture,
        label: "Frame rate limit",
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
        auto: [0.0; 4],
        tip: "Fio waits rather than draw more pictures a second than this. Costs nothing; saves power, heat and fan noise.",
    }
    // The console's `antialiasing X` (`antialias.rs` reads it).
    Antialiasing {
        place: Place::Picture,
        label: "Antialiasing",
        key: "antialiasing",
        choices: &[
            to("0", "Off", 0.0),
            to("1", "Edge filter", 1.0),
            to("2", "2 samples", 2.0),
            to("4", "4 samples", 4.0),
            to("8", "8 samples", 8.0),
        ],
        auto: [0.0, 1.0, 1.0, 4.0],
        tip: "How edges are smoothed: a filter over the finished picture, or that many samples in each pixel.",
    }

    AmbientOcclusion {
        place: Place::Effects,
        label: "Ambient occlusion",
        key: "ambient_occlusion",
        choices: &[
            to("0", "Off", 0.0),
            to("6", "Coarse", 6.0),
            to("12", "Normal", 12.0),
            to("16", "Fine", 16.0),
        ],
        auto: [0.0, 6.0, 12.0, 16.0],
        in_simple: false,
        shaders: &["ao_fs", "ao_blur_fs"],
        tip: "The soft dark where things meet. Two passes at half size.",
    }
    Bloom {
        place: Place::Effects,
        label: "Bloom",
        key: "bloom",
        auto: [0.0, 1.0, 1.0, 1.0],
        in_simple: false,
        shaders: &["bloom_down0_fs", "bloom_down_fs", "bloom_up_fs"],
        tip: "The glow round what is very bright, as strong as the map asks. Nine small passes.",
    }
    SunShafts {
        place: Place::Effects,
        label: "Sun shafts",
        key: "sun_shafts",
        in_simple: false,
        shaders: &["shafts_fs"],
        auto: [0.0, 1.0, 1.0, 1.0],
        tip: "The rays past an edge that hides the sun. One pass at half size, only while the sun is in or near the picture.",
    }
    SunShadows {
        place: Place::Shadows,
        label: "Sun shadows",
        key: "sun_shadows",
        auto: [0.0, 1.0, 1.0, 1.0],
        tip: "The shadows the sun casts, where the map has a sun. Its picture (16 MB) is drawn again when something in it moves.\n\
              With simple lighting there is a sun where the Player Start's Sun in simple lighting says so. Off, lamps that follow the sun shine there instead.",
    }
    ScreenReflections {
        place: Place::Water,
        label: "Screen reflections",
        key: "screen_reflections",
        auto: [0.0, 0.0, 1.0, 1.0],
        shaders: &["mip0_fs", "mip_fs"],
        tip: "What is on the screen, mirrored in polished floors (full lighting), water and wet patches.\n\
              Among the dearest: every shiny pixel feels its way across the picture.",
    }
    Probes {
        place: Place::Water,
        label: "Reflection probes",
        key: "reflection_probes",
        auto: [0.0, 1.0, 1.0, 1.0],
        tip: "The surroundings a map's Reflection Probes picture, for shiny things and water. Off, those show the sky.\n\
              Each is six small views drawn once, when a map opens and when Play starts, and 0.5 MB.",
    }
    Mirrors {
        place: Place::Water,
        label: "Mirrors",
        key: "mirrors",
        choices: &[
            to("0", "Off", 0.0),
            to("1", "1", 1.0),
            to("2", "2", 2.0),
            to("4", "4", 4.0),
            to("8", "8", 8.0),
        ],
        auto: [0.0, 4.0, 8.0, 8.0],
        tip: "Off, a mirror is a dark pane. Each in view draws the world once more, over the part of the view it fills.\n\
              Up to eight at once.",
    }
    Parallax {
        place: Place::Textures,
        label: "Surface depth",
        key: "parallax",
        choices: &[
            to("0", "Off", 0.0),
            to("0.5", "Half", 0.5),
            to("1", "Normal", 1.0),
            to("2", "Double", 2.0),
        ],
        between: Some((0.0, crate::hd_material::PARALLAX_MAX)),
        in_simple: false,
        auto: [0.0, 1.0, 1.0, 1.0],
        tip: "How deep bricks and tiles look (parallax; the console's r_parallax). Up to 20 look-ups in each near pixel.",
    }
    Cookies {
        place: Place::Effects,
        label: "Light cookies",
        key: "light_cookies",
        auto: [0.0, 1.0, 1.0, 1.0],
        tip: "The pictures lamps project (a window's bars, a fan's blades). Off, such a lamp shines evenly.\n\
              Each takes 1.3 MB, and one look-up in every pixel its lamp reaches.",
    }
    FogVolumes {
        place: Place::Effects,
        label: "Fog volumes",
        key: "fog_volumes",
        choices: &[
            to("0", "Off", 0.0),
            to("1", "Flat", 1.0),
            to("2", "Half the steps", 2.0),
            to("3", "Full", 3.0),
        ],
        auto: [0.0, 2.0, 3.0, 3.0],
        shaders: &["fog_fs", "march_fs", "fog_bake_fs"],
        tip: "The fog brushes of a map: up to 56 steps through each in every pixel of it (at Medium half as many).\n\
              A map's distance fog is not touched.",
    }
    HeatHaze {
        place: Place::Effects,
        label: "Heat haze",
        key: "heat_haze",
        auto: [0.0, 1.0, 1.0, 1.0],
        shaders: &["heat_haze_fs", "explosion_haze_fs", "trail_fs"],
        tip: "The shimmer over fires and explosions, and the warp behind whatever flies: a red flyer's has a touch of red.\n\
              Costs a copy of the picture while there is some.",
    }
    MuzzleLight {
        place: Place::Effects,
        label: "Muzzle light",
        key: "muzzle_light",
        auto: [0.0, 1.0, 1.0, 1.0],
        shaders: &[],
        tip: "A shot fired in the dark lights what is near for a moment. Example: a gun fight in an unlit tunnel.\n\
              Where it is light already there is none, and it costs nothing. It casts no shadows.",
    }
    Clouds {
        place: Place::Effects,
        label: "Clouds",
        key: "clouds",
        auto: [0.0, 1.0, 1.0, 1.0],
        shaders: &["clouds_fs"],
        tip: "Off, no map has moving clouds. Whether a map has any is its own setting.\n\
              One look-up in each pixel of sky, and 1.4 MB.",
    }
    Caustics {
        place: Place::Water,
        label: "Water caustics",
        key: "water_caustics",
        auto: [0.0, 1.0, 1.0, 1.0],
        tip: "The dancing light water casts on what is round it, where the map asks for it.\n\
              Each water counts as one more lamp, with a pattern worked out in every pixel it reaches.",
    }
    Ripples {
        place: Place::Water,
        label: "Water ripples",
        key: "water_ripples",
        auto: [0.0, 1.0, 1.0, 1.0],
        tip: "The small ripples on every water; its waves stay. Three look-ups in each pixel of water, and their picture's memory.",
    }
    LensWater {
        place: Place::Water,
        label: "Water on the lens",
        key: "lens_water",
        auto: [0.0, 1.0, 1.0, 1.0],
        tip: "The drops left on the view on coming out of water. One pass and a copy of the picture while it is wet.",
    }
    Particles {
        place: Place::Effects,
        label: "Particles",
        key: "particles",
        choices: &[
            to("0", "Off", 0.0),
            to("25", "A quarter", 25.0),
            to("50", "Half", 50.0),
            to("100", "All", 100.0),
        ],
        auto: [0.0, 100.0, 100.0, 100.0],
        shaders: &["particle_fs"],
        tip: "The smoke, steam, sparks and mist of a map's Effects. Many big ones on top of one another are dear.\n\
              Fires and explosions stay.",
    }
    FilmGrain {
        place: Place::Effects,
        label: "Film grain",
        key: "film_grain",
        auto: [0.0, 1.0, 1.0, 1.0],
        in_simple: false,
        tip: "The fine noise laid over the picture, as strong as the map asks. Costs next to nothing either way.",
    }
    Vignette {
        place: Place::Effects,
        label: "Vignette",
        key: "vignette",
        auto: [0.0, 1.0, 1.0, 1.0],
        in_simple: false,
        tip: "The picture's darker corners, as strong as the map asks. Costs next to nothing either way.",
    }

    // Never touched, it follows the map's or the console's (`Scene`).
    Radiosity {
        place: Place::Effects,
        label: "Radiosity",
        key: "radiosity",
        auto: [0.0, FOLLOWS, FOLLOWS, FOLLOWS],
        in_simple: false,
        tip: "Bounce lighting from the sky. Until it is moved it is as the map has it, but off at Low.",
    }

    ProbeSize {
        place: Place::Water,
        label: "Reflection probe size",
        key: "probe_size",
        choices: &[
            to("32", "32", 32.0),
            to("64", "64", 64.0),
            to("128", "128", 128.0),
            to("256", "256", 256.0),
        ],
        auto: [32.0, 128.0, 128.0, 256.0],
        tip: "The width of each of the six views a Reflection Probe takes. 128 takes 0.5 MB a probe, 256 takes 2 MB.",
    }
    WaterGrid {
        place: Place::Water,
        label: "Water surface",
        key: "water_grid",
        choices: &[
            to("16", "Coarse", 16.0),
            to("32", "Half", 32.0),
            to("64", "Full", 64.0),
        ],
        auto: [16.0, 64.0, 64.0, 64.0],
        tip: "How many pieces across a water's surface is, for its waves to bend. Full: 8,192 triangles a water.",
    }
    ShadowLimit {
        place: Place::Shadows,
        label: "Largest lamp shadow",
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
        place: Place::Shadows,
        label: "Shadow edges",
        key: "shadow_edges",
        choices: &[to("2", "Soft", 2.0), to("1", "Less soft", 1.0), to("0", "Hard", 0.0)],
        with_shadows: Some([0.0, 1.0, 2.0, 2.0]),
        tip: "How often each pixel looks at a lamp's shadow picture: soft 20 times in simple lighting and 9 in full, less soft 4 times, hard once.",
    }
    SunShadowSize {
        place: Place::Shadows,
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
        place: Place::Shadows,
        label: "Cloud shadows",
        key: "cloud_shadows",
        in_simple: false,
        auto: [0.0, 1.0, 1.0, 1.0],
        tip: "The shadows a procedural sky's clouds draw over the ground. Two look-ups in each sunlit pixel.",
    }
    MaterialMaps {
        place: Place::Textures,
        label: "Surface relief",
        key: "material_maps",
        auto: [0.0, 1.0, 1.0, 1.0],
        in_simple: false,
        tip: "The bumps, gloss and metal of a texture, which Fio works out for those that come without.",
    }
    LodBias {
        place: Place::Textures,
        label: "Texture sharpness",
        key: "lodbias",
        choices: &[
            to("-1", "Sharper", -1.0),
            to("0", "Normal", 0.0),
            to("1", "Softer", 1.0),
            to("2", "Softest", 2.0),
        ],
        auto: [2.0, 0.0, 0.0, 0.0],
        between: Some((-crate::hd_material::LOD_BIAS_MAX, crate::hd_material::LOD_BIAS_MAX)),
        in_simple: false,
        tip: "Which size of a texture is taken at a distance (the console's r_lodbias).",
    }
    Grass {
        place: Place::Distance,
        label: "Grass",
        key: "grass",
        choices: &[
            to("100", "All", 100.0),
            to("50", "The near half", 50.0),
            to("0", "Off", 0.0),
        ],
        auto: [0.0, 50.0, 100.0, 100.0],
        shaders: &["grass_fs"],
        tip: "The blades on a terrain. Off also lets a view with grass in it rest while nothing else moves.",
    }
    Decals {
        place: Place::Distance,
        label: "Scorch marks",
        key: "decals",
        auto: [0.0, 1.0, 1.0, 1.0],
        tip: "What an explosion leaves on a wall. Blood, and the signs, posters and stains a map places, are always drawn.",
    }
    Bodies {
        place: Place::Distance,
        label: "Bodies that stay",
        key: "bodies",
        choices: &[to("250", "250", 250.0), to("100", "100", 100.0)],
        auto: [100.0, 250.0, 250.0, 250.0],
        tip: "How many dead lie about at most in a match: one more, and the oldest goes. Settings > Play Modes > Corpses remain switches them off.",
    }
    PlayerShadows {
        place: Place::Shadows,
        label: "Player shadows",
        key: "playershadows",
        auto: [0.0; 4],
        tip: "Players and monsters throw their own shape as a shadow, away from each lamp near them.",
    }
}

/// `knob`'s row.
pub fn row(knob: Knob) -> &'static Row {
    &ROWS[knob as usize]
}

/// The rows of the window's box `place`, in their order.
pub fn shown(place: Place) -> impl Iterator<Item = &'static Row> {
    ROWS.iter().filter(move |r| r.place == place)
}

/// Where `v` stands among a slider's `stops` (ascending), 0 to 1: on the stop
/// it is, or between two.
pub fn along(stops: &[f32], v: f32) -> f32 {
    let above = stops.partition_point(|s| *s < v);
    let last = stops.len().saturating_sub(1).max(1) as f32;
    let at = match (above.checked_sub(1).map(|i| stops[i]), stops.get(above)) {
        (_, Some(s)) if *s == v => above as f32,
        (Some(under), Some(over)) => (above - 1) as f32 + (v - under) / (over - under),
        (None, _) => 0.0,
        (_, None) => last,
    };
    at / last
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

    /// A number that is larger the more `v` asks of the machine.
    pub fn work(&self, v: f32) -> f32 {
        match self.knob {
            Knob::SmallObjects | Knob::LodBias => -v,
            // (No limit.)
            Knob::FrameLimit | Knob::GuiDistance if v == 0.0 => f32::INFINITY,
            _ => v,
        }
    }

    /// Its choices as its slider has them, from the least work to the most.
    pub fn stops(&self) -> Vec<&'static Choice> {
        let mut stops: Vec<&Choice> = self.choices.iter().collect();
        stops.sort_by(|a, b| self.work(a.value).total_cmp(&self.work(b.value)));
        stops
    }

    /// Where its slider's handle is for the value `v`, 0 to 1.
    pub fn along(&self, v: f32) -> f32 {
        let stops: Vec<f32> = self.stops().iter().map(|c| self.work(c.value)).collect();
        along(&stops, self.work(v))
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
    /// All Automatic, at High.
    fn default() -> Graphics {
        Graphics::at(Quality::High)
    }
}

impl Graphics {
    /// Every row as `stored` has it, at `level` where it says nothing.
    pub fn new(stored: impl Fn(&Row) -> Option<String>, level: Quality) -> Graphics {
        let mut g = Graphics([0.0; COUNT]);
        for r in ROWS.iter() {
            // (Shadow quality comes before what goes with it.)
            let step = [512.0, 1024.0, 2048.0].map(|least| g.get(Knob::ShadowSize) >= least);
            let step = step.into_iter().filter(|s| *s).count();
            let auto = r.with_shadows.map_or(r.auto[level as usize], |by| by[step]);
            g.set(r.knob, r.value(&stored(r).unwrap_or_default(), auto));
        }
        g
    }

    /// All Automatic at `level`.
    pub fn at(level: Quality) -> Graphics {
        Graphics::new(|_| None, level)
    }

    /// As settings.ini's `text` has them on this computer.
    pub fn read(text: &str) -> Graphics {
        Graphics::read_on(text, Quality::automatic())
    }

    /// The same on a computer that `suits` suits.
    pub fn read_on(text: &str, suits: Quality) -> Graphics {
        Graphics::read_at(text, crate::quality::asked(text).unwrap_or(suits))
    }

    /// The rows picked by hand in `text`, the others at `level`.
    pub fn read_at(text: &str, level: Quality) -> Graphics {
        Graphics::new(|row| get_ini(text, SECTION, row.key), level)
    }

    /// How the view is to be lit.
    pub fn lighting(&self) -> Lighting {
        match self.on(Knob::Lighting) {
            true => Lighting::Full,
            false => Lighting::Simple,
        }
    }

    /// How near a GUI screen in the world is drawn.
    pub fn gui_distance(&self) -> f64 {
        match self.get(Knob::GuiDistance) {
            v if v > 0.0 => f64::from(v),
            _ => f64::INFINITY,
        }
    }

    /// A mirror's or a portal's view, of the `size` of the view it is seen in.
    pub fn inner_size(&self, size: [u32; 2]) -> [u32; 2] {
        let k = f64::from(self.get(Knob::InnerViews)) / 100.0;
        size.map(|v| ((f64::from(v) * k).ceil() as u32).clamp(1, v.max(1)))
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

    /// Full lighting's preset with what is switched off, or set finer or coarser.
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
