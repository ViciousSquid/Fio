//! The General rows of Big World Settings, a Receptacle, a Goal and a LogicDice, and the
//! category of a Prop (`api.register_properties` of the plugins they were in
//! Python).

use crate::forms::{Field, Store};
use fio_world::store::type_token;

const fn check(key: &'static str, label: &'static str, default: bool, tip: &'static str) -> Field {
    Field::Check {
        key,
        label,
        default,
        invert: false,
        tip,
    }
}

const fn whole(
    key: &'static str,
    label: &'static str,
    default: i64,
    min: i64,
    max: i64,
    tip: &'static str,
) -> Field {
    Field::Spin {
        key,
        label,
        min: min as f64,
        max: max as f64,
        step: 1.0,
        decimals: 0,
        suffix: "",
        default: default as f64,
        store: Store::Int,
        tip,
    }
}

const fn number(
    key: &'static str,
    label: &'static str,
    default: f64,
    range: (f64, f64),
    step: f64,
    tip: &'static str,
) -> Field {
    let decimals = if step < 1.0 { 2 } else { 1 };
    Field::Spin {
        key,
        label,
        min: range.0,
        max: range.1,
        step,
        decimals,
        suffix: "",
        default,
        store: Store::Float,
        tip,
    }
}

const fn text(key: &'static str, label: &'static str, tip: &'static str) -> Field {
    Field::Text {
        key,
        label,
        placeholder: "",
        tip,
    }
}

const RADIUS: (f64, f64) = (256.0, 65536.0);

/// `plugins/bigworld/config.py` `FIELDS`. (`editor_streaming`,
/// which Python's Fio read, is View > Camera > Editor > Streaming here, and
/// `disk_streaming` is Python's alone: its row, and Rust's `keep_in_memory`, are `props::row_for`'s.)
const WORLD: &[Field] = &[
    check("enabled", "Streaming enabled", true, "Turn cell streaming on for this map."),
    number("activation_radius", "Activation radius", 2048.0, RADIUS, 128.0, "Cells within this distance of the player become active."),
    number(
        "deactivation_radius",
        "Deactivation radius",
        2304.0,
        RADIUS,
        128.0,
        "Active cells are only dropped beyond this distance (hysteresis: must be at least the activation radius).",
    ),
    number(
        "sim_near_radius",
        "Full-simulation radius",
        1024.0,
        (0.0, 65536.0),
        128.0,
        "Entities within this distance are tiered NEAR (full simulation fidelity); beyond it, resident entities are ACTIVE \
         out to the activation radius. Clamped to the activation radius, so the streamed region and the simulated region \
         always agree. (A DISTANT band only appears for cells kept resident well past the activation radius: set a \
         deactivation radius more than an eighth beyond it.)",
    ),
    check("show_cell_debug", "Show debug overlay", false, "Draw the Big World stats panel and active-cell minimap in play mode."),
    check(
        "terrain_fill",
        "Fill world with terrain",
        false,
        "If the map has a procedural terrain, expand it to cover every cell of the world and stream its chunks around the \
         player (instead of tessellating the whole grid up-front). Off by default, so terrain is left exactly as authored.",
    ),
    check(
        "terrain_infinite",
        "Infinite terrain (generate forever)",
        false,
        "With 'Fill world with terrain' on, keep generating ground around the camera/player forever instead of stopping at \
         the world's content bounds, so you never walk off the edge. Only the chunks near you are ever resident.",
    ),
    number(
        "terrain_stream_radius",
        "Terrain stream radius",
        0.0,
        (0.0, 65536.0),
        128.0,
        "World units of terrain kept resident around the player. 0 derives it from the activation radius.",
    ),
    check(
        "terrain_stream",
        "Stream terrain within its bounds",
        false,
        "Keep only the terrain chunks within the terrain stream radius (or, at 0, the activation radius plus one chunk) \
         resident around the camera, without changing the terrain's authored bounds. For a large authored terrain that \
         'Fill world with terrain' would re-bound.",
    ),
];

const RECEPTACLE: &[Field] = &[
    Field::Heading("Receptacle"),
    text("accepts", "Accepts category", "The category of the Props that can be put in here, or 'any'."),
    whole("capacity", "Capacity", 24, 1, 100_000, "How many Props it holds."),
    check("disabled", "Disabled", false, "When ticked, nothing more can be put in."),
    Field::Heading("Placement"),
    whole("slot_cols", "Slots per row", 6, 1, 1000, "Number of slots across before a new row begins."),
    Field::Vec3Tip {
        key: "slot_spacing",
        label: "Slot spacing",
        default: [28.0, 40.0, 0.0],
        tip: "Spacing between slots: across, up, and how far each row is in front of the last.",
    },
    Field::Vec3Tip {
        key: "slot_offset",
        label: "Slot offset",
        default: [0.0; 3],
        tip: "Where the middle of the first row is, from the receptacle.",
    },
    Field::Vec3Tip {
        key: "rotation",
        label: "Rotation",
        default: [0.0; 3],
        tip: "Turns the slots, and what is put in them, in degrees. The middle number turns it about the upright.",
    },
    number("reach", "Placement reach", 140.0, (1.0, 10000.0), 10.0, "How far from the player's eyes it can be for a held Prop to be put in."),
];

const GOAL: &[Field] = &[
    Field::Heading("Goal"),
    Field::Choice {
        key: "counts",
        label: "Counts",
        items: &[("inputs", "Its inputs"), ("put_away", "Props put away")],
        default: "inputs",
        tip: "What it counts: what its inputs Add, Subtract and SetCount say, or the Props of its category that are in receptacles.",
    },
    text("target", "Target", "How many are needed: a number, or 'all' of the Props there are."),
    text("category", "Category", "Which Props it counts when it counts those put away: one category, or 'any'."),
    check("disabled", "Disabled", false, "When ticked, it does not count until its input Enable."),
    Field::Heading("On the screen"),
    check("show_hud", "Show progress", true, "Show how far the goal is, while Play runs."),
    text("label", "Words", "What the line begins with, as in 'Books: 3 / 20'."),
    Field::Heading("Achievement"),
    text("achievement", "Name", "Given to the player as the goal is reached. Empty: none."),
    text("achievement_text", "Text", "A line under its name."),
];

const DICE: &[Field] = &[
    Field::Heading("Dice"),
    Field::Text {
        key: "dice",
        label: "Dice",
        placeholder: "1d20",
        tip: "What its input Roll rolls: 1d6, 2d6+3, 1d20+1d4-1. If they can come to 20 totals at most, each has an output of its own.",
    },
    Field::Text {
        key: "target",
        label: "Target",
        placeholder: "(none)",
        tip: "What a roll must come to for OnSuccess; below it is OnFailure. Empty: neither.",
    },
    Field::Choice {
        key: "twice",
        label: "Rolled",
        items: &[("no", "Once"), ("advantage", "Twice, the better counts"), ("disadvantage", "Twice, the worse counts")],
        default: "no",
        tip: "Advantage and disadvantage.",
    },
    Field::Text {
        key: "seed",
        label: "Own seed",
        placeholder: "(the map's)",
        tip: "A number or a word that its random numbers come from, whatever the map's are. Empty: the map's.",
    },
    check("disabled", "Disabled", false, "When ticked, it rolls nothing until its input Enable."),
    Field::Heading("On the screen"),
    check("show", "Show the roll", true, "The dice tumble in a box on the screen."),
    text("label", "Words", "What the roll is for, over the dice."),
    Field::Text {
        key: "box_scale",
        label: "Scale",
        placeholder: "1",
        tip: "How large the dice and their box are: 0.5 is half, 2 is twice.",
    },
    Field::Text {
        key: "box_size",
        label: "Box",
        placeholder: "(as large as it needs)",
        tip: "The box across and down, as in 400x200: the dice fill it, unless a scale is given.",
    },
];

/// A Prop's category, for receptacles and goals.
pub const PROP_CATEGORY: &[Field] = &[text(
    "category",
    "Category",
    "What kind of thing this is, in a word of your own ('book'). A Prop with a category can be put into a Receptacle that takes it, and a Goal can count it.",
)];

/// The rows of such an entity; none for others.
pub fn rows(kind: &str) -> &'static [Field] {
    match type_token(kind).as_str() {
        "bigworld" | "bigworldsettings" => WORLD,
        "receptacle" => RECEPTACLE,
        "goal" => GOAL,
        "logicdice" => DICE,
        _ => &[],
    }
}
