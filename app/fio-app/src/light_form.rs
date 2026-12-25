//! The rows of a Light, a LightVolume and a LogicGate that are a control of
//! their own rather than a value (`property_editor.py`).

use crate::forms::{Field, Store};
use crate::props::Class;

/// A LogicGate's Logic Type.
pub const LOGIC_TYPE: &[Field] = &[Field::Choice {
    key: "logic_type",
    label: "Logic Type",
    items: &[
        ("AND", "AND"),
        ("OR", "OR"),
        ("NOT", "NOT"),
        ("NAND", "NAND"),
        ("NOR", "NOR"),
        ("XOR", "XOR"),
        ("XNOR", "XNOR"),
    ],
    default: "AND",
    tip: "What its inputs must be for it to be true",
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
const TURN: &[Field] = &[Field::Vec3Tip {
    key: "rotation",
    label: "Rotation",
    default: [0.0; 3],
    tip: "The box turned, in degrees: the middle number, about the\nvertical. A light volume does not tilt: the others do nothing.",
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
        "rotation" if volume => TURN,
        "falloff" if volume => FALLOFF,
        _ => return None,
    })
}
