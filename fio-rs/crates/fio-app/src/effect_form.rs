//! The Effect's panel (`property_editor.py`'s `_build_effect_ui`), and the
//! rows of other entities' forms that Python draws with a control of their
//! own: a light's shadow and cookie rows, a LightVolume's box, a LogicGate's
//! type, a Speaker's sound.

use crate::forms::{Cond, Eye, Field, Preview, Store};
use crate::props::Class;

const fn upper(name: &'static str) -> (&'static str, &'static str) {
    (name, name)
}

const TYPES: &[(&str, &str)] = &[upper("FIRE"), upper("ORB"), upper("EXPLOSION"), upper("CUSTOM"), upper("PARTICLES")];
const EMITTERS: &[(&str, &str)] =
    &[upper("NONE"), upper("SMOKE"), upper("STEAM"), upper("SPARKS"), upper("SPLASH"), upper("MIST")];
const FIRES: &[(&str, &str)] = &[
    ("assets/textures/effects/fire01.gif", "Fire 01"),
    ("assets/textures/effects/fire02.gif", "Fire 02"),
    ("assets/textures/effects/fire03.gif", "Fire 03"),
    ("assets/textures/effects/fire04.gif", "Fire 04"),
    ("assets/textures/effects/fire05.gif", "Fire 05"),
];
const ORBS: &[(&str, &str)] = &[
    ("assets/textures/effects/orb01.gif", "Orb 01"),
    ("assets/textures/effects/orb02.gif", "Orb 02"),
    ("assets/textures/effects/orb03.gif", "Orb 03"),
    ("assets/textures/effects/orb04.gif", "Orb 04"),
    ("assets/textures/effects/orb05.gif", "Orb 05"),
];

const fn range(
    key: &'static str,
    label: &'static str,
    (lo, hi): (f64, f64),
    default: f64,
    (decimals, suffix): (usize, &'static str),
    tip: &'static str,
) -> Field {
    Field::Range { key, label, lo, hi, default, decimals, suffix, tip }
}

const fn whole(key: &'static str, label: &'static str, max: f64, suffix: &'static str, default: f64, store: Store, tip: &'static str) -> Field {
    Field::Spin { key, label, min: 0.0, max, step: 1.0, decimals: 0, suffix, default, store, tip }
}

const fn is_type(value: &'static str) -> Cond {
    Cond::Is("effect_type", value, "FIRE")
}

const fn haze(tip: &'static str) -> Field {
    Field::Check { key: "heat_haze", label: "Heat haze", default: true, invert: false, tip }
}

/// `_build_effect_ui`, in its order.
pub const EFFECT: &[Field] = &[
    Field::Choice {
        key: "effect_type",
        label: "Type",
        items: TYPES,
        default: "FIRE",
        tip: "FIRE: a burning flame.\nORB: a glowing ball.\nEXPLOSION: a fireball, once.\nCUSTOM: a GIF of your own.\nPARTICLES: its emitter alone.",
    },
    Field::Check {
        key: "preview",
        label: "Preview",
        default: false,
        invert: false,
        tip: "Editor-only preview and billboard AABB. Runtime behaviour is unchanged.",
    },
    Field::Loudness {
        key: "explosion_volume",
        label: "Volume",
        tip: "How loud its explosion is. The sound always plays from the explosion itself, panned and fading with distance; 0 % is silent.",
    },
    Field::Loudness {
        key: "explosion_shake",
        label: "Shake",
        tip: "How hard its explosion shakes the screen, felt in full at the explosion and fading with the player's distance from it; 0 % does not shake. Purely visual: aim and the world are unmoved.",
    },
    Field::Heading("Blast"),
    // `BLAST_DEFAULTS`: an Effect hurts and pushes nothing until it is told to.
    whole(
        "explosion_damage",
        "Damage",
        9999.0,
        "",
        0.0,
        Store::Int,
        "Damage dealt to everything within the radius that the blast can see (walls stop it): the player, monsters, explosive props. 0: none.",
    ),
    Field::EyeSpin {
        spin: &whole("explosion_radius", "Radius", 4096.0, " u", 192.0, Store::Float, "How far the blast reaches, from the middle of its fireball."),
        eye: Eye::Blast,
        tip: "Show the blast radius in the 2D views",
    },
    whole(
        "explosion_force",
        "Push",
        5000.0,
        "",
        0.0,
        Store::Float,
        "How hard the blast pushes at its centre, falling to nothing at the radius. Monsters, the player and props with Physics on are shoved away; a prop with Physics off is never moved, nor is any when physics is off in Settings. 0: no push.",
    ),
    Field::Heading("Appearance"),
    Field::When {
        cond: is_type("fire"),
        fields: &[
            Field::Choice { key: "fire_texture", label: "Fire", items: FIRES, default: "assets/textures/effects/fire01.gif", tip: "Which flame it is" },
            haze("Hot air shimmers over the flame, bending what is seen through it."),
        ],
    },
    Field::When {
        cond: is_type("explosion"),
        fields: &[haze(
            "The air over and around the fireball shimmers, bending what is seen through it, and settles as the fireball burns out.",
        )],
    },
    Field::When {
        cond: is_type("orb"),
        fields: &[Field::Choice { key: "orb_texture", label: "Orb", items: ORBS, default: "assets/textures/effects/orb01.gif", tip: "Which orb it is" }],
    },
    Field::When {
        cond: is_type("custom"),
        fields: &[
            Field::Asset {
                key: "custom_gif",
                label: "GIF",
                dir: "assets/textures/effects",
                fallback: "assets/textures",
                exts: &["gif"],
                strip: "",
                placeholder: "Choose a GIF",
                tip: "Animated GIF used by the CUSTOM effect type.",
            },
            Field::Check {
                key: "custom_loop",
                label: "Loop",
                default: true,
                invert: false,
                tip: "Loop the CUSTOM GIF. Enabled by default, like FIRE and ORB.",
            },
        ],
    },
    range("width", "Width", (4.0, 256.0), 32.0, (1, ""), ""),
    range("height", "Height", (4.0, 256.0), 46.0, (1, ""), ""),
    range("intensity", "Intensity", (0.0, 3.0), 1.0, (2, ""), ""),
    Field::Rgb255 { key: "colour", label: "Colour", default: [255, 110, 25] },
    Field::Heading("Light"),
    Field::Check { key: "light_enabled", label: "Enable intrinsic light", default: true, invert: false, tip: "It lights what is around it" },
    range("light_radius", "Radius", (16.0, 512.0), 128.0, (1, ""), ""),
    range("light_intensity", "Brightness", (0.0, 8.0), 2.5, (2, ""), ""),
    Field::Rgb255 { key: "light_colour", label: "Light Colour", default: [255, 165, 70] },
    Field::Heading("Explosion"),
    range(
        "lifetime",
        "Lifetime",
        (0.05, 3.0),
        0.5,
        (2, " s"),
        "How long its explosion plays: an EXPLOSION's, or any Effect's when it is sent Explode.",
    ),
    Field::Preview(Preview::Explosion),
    Field::When { cond: Cond::Isnt("effect_type", "explosion", "FIRE"), fields: &[Field::BurnsAgain] },
    Field::Flames("this Effect"),
    Field::Heading("Particles"),
    Field::Choice {
        key: "emitter",
        label: "Emitter",
        items: EMITTERS,
        default: "NONE",
        tip: "Stateless GPU particles drawn with this Effect. On a PARTICLES Effect, Width and Height are the emitter's extent.",
    },
    Field::Enabled {
        cond: Cond::Emits,
        fields: &[
            range("emitter_rate", "Rate", (0.0, 1.0), 1.0, (2, ""), "Fraction of the emitter's particles alive at once."),
            range("emitter_scale", "Particle Scale", (0.1, 8.0), 1.0, (2, "x"), "Scales particle size, speed and spread."),
            Field::Rgb255 { key: "emitter_tint", label: "Particle Tint", default: [255, 255, 255] },
        ],
    },
];

/// A LogicGate's Logic Type.
pub const LOGIC_TYPE: &[Field] = &[Field::Choice {
    key: "logic_type",
    label: "Logic Type",
    items: &[upper("AND"), upper("OR"), upper("NOT"), upper("NAND"), upper("NOR"), upper("XOR"), upper("XNOR")],
    default: "AND",
    tip: "What its inputs must be for it to be true",
}];

/// A Speaker's Sound File (`add_sound_file_widget`).
pub const SOUND_FILE: &[Field] = &[Field::Asset {
    key: "sound_file",
    label: "Sound File",
    dir: "assets/sounds;assets/music",
    fallback: "assets/sounds",
    exts: &["wav", "mp3", "ogg"],
    strip: "",
    placeholder: "No sound",
    tip: "A sound from assets/sounds or assets/music\n(or double-click one in the Asset Browser's Audio tab).",
}];

const VOLUME_SIZE: &[Field] = &[Field::Vec3Tip {
    key: "volume_size",
    label: "Volume Size",
    default: [256.0, 256.0, 256.0],
    tip: "The box that is lit: its width, height and depth, centred on\nthe entity's position.",
}];
const SOURCE_OFFSET: &[Field] = &[Field::Vec3Tip {
    key: "source_offset",
    label: "Light Source",
    default: [0.0; 3],
    tip: "Where the light (and its shadows) come from, relative to the\nbox's centre. It may be outside the box.",
}];
const FALLOFF: &[Field] = &[Field::Choice {
    key: "falloff",
    label: "Falloff",
    items: &[("round", "Round"), ("flat", "Flat")],
    default: "round",
    tip: "How the light spreads through the box.\nRound: brightest at the centre, fading towards the corners.\nFlat: even throughout the box.\nEither way nothing outside the box is lit.",
}];
const SHADOW_MAP: &[Field] = &[Field::Spin {
    key: "shadow_map_size",
    label: "Shadow Map Size",
    min: 0.0,
    max: 4096.0,
    step: 128.0,
    decimals: 0,
    suffix: "",
    default: 0.0,
    store: Store::Int,
    tip: "Shadow-map resolution per cube face for this light.\nDefault uses [Renderer] shadow_map_size in settings.ini.\nHigher is sharper and costs 6 x size x size depth texels.",
}];
const SOFTNESS: &[Field] = &[Field::Spin {
    key: "shadow_softness",
    label: "Shadow Softness",
    min: 0.05,
    max: 16.0,
    step: 0.25,
    decimals: 2,
    suffix: "",
    default: 1.5,
    store: Store::Float,
    tip: "Shadow edge softness: the blur radius in shadow-map pixels.\nLower is sharper (and shows the map's pixels); higher is softer.\nDefault 1.50.",
}];
const BIAS: &[Field] = &[Field::Spin {
    key: "shadow_bias",
    label: "Shadow Bias",
    min: 0.05,
    max: 16.0,
    step: 0.1,
    decimals: 2,
    suffix: "",
    default: 1.0,
    store: Store::Float,
    tip: "Multiplier on the shadow's depth bias.\nRaise it if lit surfaces show speckled self-shadowing (acne);\nlower it if thin objects near a surface lose their shadow.\nDefault 1.00.",
}];
const COOKIE_ON: &[Field] = &[Field::Check {
    key: "cookie_enabled",
    label: "Project Image (Cookie)",
    default: false,
    invert: false,
    tip: "Project the Cookie Image onto everything around the light,\nin every direction (a square, octahedral-mapped image).\nWithout Casts Shadows it lights through walls, as any\nnon-shadow light does.",
}];
const COOKIE_FLOOR: &[Field] = &[Field::Spin {
    key: "cookie_shadow_floor",
    label: "Cookie Shadow Floor",
    min: 0.0,
    max: 1.0,
    step: 0.05,
    decimals: 2,
    suffix: "",
    default: 0.15,
    store: Store::Float,
    tip: "How bright the projected image stays inside this light's\nown shadow (needs Casts Shadows): 0 erases it, 1 ignores\nthe shadow. Other lights' shadows never affect it.",
}];

/// A Light's or LightVolume's row `key`, where it has a control of its own.
pub fn light_row(class: Class, key: &str) -> Option<&'static [Field]> {
    let volume = class == Class::LightVolume;
    Some(match key {
        "shadow_map_size" => SHADOW_MAP,
        "shadow_softness" => SOFTNESS,
        "shadow_bias" => BIAS,
        "cookie_enabled" if !volume => COOKIE_ON,
        "cookie_shadow_floor" if !volume => COOKIE_FLOOR,
        "volume_size" if volume => VOLUME_SIZE,
        "source_offset" if volume => SOURCE_OFFSET,
        "falloff" if volume => FALLOFF,
        _ => return None,
    })
}
