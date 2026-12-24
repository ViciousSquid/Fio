//! The plugins Python's editor ships (`plugins/*/plugin.py`), which are part
//! of this one: what the Plugins menu and the 2D view's menu offer of each
//! (`editor/ui.py` `_build_plugins_menu`), which are switched on, and the
//! rows of their entities (`api.register_properties`).

use crate::forms::{Field, Store};
use crate::settings::{get_ini, set_ini};
use fio_world::store::type_token;
use fio_world::World;

/// A menu item that opens a map bundled with the plugin.
#[derive(Debug, PartialEq, Eq)]
pub struct Demo {
    pub label: &'static str,
    pub file: &'static str,
    pub tip: &'static str,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Plugin {
    /// Its folder under `plugins`, and its name in settings.ini.
    pub key: &'static str,
    pub name: &'static str,
    pub version: &'static str,
    pub what: &'static str,
    /// Rust only: what of it runs here.
    pub here: &'static str,
    pub category: &'static str,
    pub demos: &'static [Demo],
    /// What it places: the menu's words, the class.
    pub entities: &'static [(&'static str, &'static str)],
}

pub const BIG_WORLD: usize = 0;
pub const DEATHMATCH: usize = 1;
pub const TIDY: usize = 2;

pub const PLUGINS: [Plugin; 3] = [
    Plugin {
        key: "bigworld",
        name: "Big World",
        version: "1.0.0",
        what: "Cell streaming: keep only the area around the player active in huge maps.",
        here: "Built into this editor: it streams a map that has a Big World Settings entity.",
        category: "Big World",
        demos: &[],
        entities: &[("Big World Settings", "BigWorld")],
    },
    Plugin {
        key: "deathmatch",
        name: "Deathmatch",
        version: "2.0.0",
        what: "Free-for-all arena combat with tactical bot opponents.",
        here: "Its entities are placed, edited and saved here. The match itself runs in the Python version only.",
        category: "Deathmatch",
        demos: &[
            Demo { label: "Load Demo map", file: "Deathmatch_Arena.json", tip: "Load the bundled Deathmatch arena" },
            Demo { label: "Load CTF map", file: "CTF_Arena.json", tip: "Load the red/blue CTF arena" },
            Demo {
                label: "Load Fortress arena",
                file: "Fortress_Arena.json",
                tip: "Large fortress: floors, courtyards, long sightlines",
            },
        ],
        entities: &[
            ("Match Settings", "DeathmatchSettings"),
            ("Bot Opponent", "DeathmatchBot"),
            ("Respawn Point", "DeathmatchSpawn"),
            ("Bot Navigation Node", "DeathmatchNode"),
            ("CTF Flag", "DeathmatchFlag"),
        ],
    },
    Plugin {
        key: "tidy",
        name: "Tidy",
        version: "2.0.0",
        what: "Put core Props away into categorized receptacles and goals.",
        here: "Built into this editor: it runs in Play while it is enabled.",
        category: "Tidy",
        demos: &[Demo { label: "Load Demo map", file: "Tidy_Test.json", tip: "Load the bundled Tidy demonstration map" }],
        entities: &[("Tidy Receptacle (shelf/bin)", "TidyReceptacle"), ("Tidy Goal", "TidyGoal")],
    },
];

/// Which plugins are on: those the user switched on, and those the map open
/// now needs (`auto_enable_for_map`), which go off again with it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Switches {
    chosen: [bool; 3],
    map: [bool; 3],
}

impl Switches {
    /// `[Plugins] disabled`. All three are off until switched on; the list
    /// is only written by a switch, so one it leaves out was switched on.
    pub fn load(ini: &str) -> Switches {
        let Some(off) = get_ini(ini, "Plugins", "disabled") else {
            return Switches::default();
        };
        let off: Vec<String> = off.split(',').map(|n| n.trim().to_lowercase()).collect();
        let on = |p: &Plugin| {
            !off.iter()
                .any(|n| n == p.key || *n == p.name.to_lowercase())
        };
        Switches {
            chosen: std::array::from_fn(|i| on(&PLUGINS[i])),
            map: [false; 3],
        }
    }

    /// The settings with this choice in them (`_persist_disabled`).
    pub fn save(&self, ini: &str) -> String {
        let off: Vec<&str> = (0..3)
            .filter(|&i| !self.chosen[i])
            .map(|i| PLUGINS[i].key)
            .collect();
        set_ini(ini, "Plugins", "disabled", &off.join(", "))
    }

    pub fn on(&self, i: usize) -> bool {
        // Big World is a part of Fio, with no menu to switch it: a map with
        // no Big World Settings has none of it (owner).
        i == BIG_WORLD || self.chosen[i] || self.map[i]
    }

    pub fn set(&mut self, i: usize, on: bool) {
        self.chosen[i] = on;
        self.map[i] = false;
    }

    /// A map has been opened: the plugins it uses are on while it is.
    pub fn map_opened(&mut self, w: &World) {
        self.map = used_by(w);
    }
}

/// `required_plugins_for_map`: the plugins with an entity in the map; Tidy
/// for a Prop with a Tidy category too (`map_uses_plugin`).
fn used_by(w: &World) -> [bool; 3] {
    let mut used = [false; 3];
    for (kind, p) in w.things.kind.iter().zip(&w.things.props) {
        let token = type_token(kind);
        match token.as_str() {
            "bigworld" | "bigworldsettings" => used[BIG_WORLD] = true,
            "prop" | "propphysics" => {
                used[TIDY] |= p
                    .get("tidy_category")
                    .is_some_and(|c| !fio_logic::pystr::py_str(c).trim().is_empty());
            }
            t => {
                for i in [DEATHMATCH, TIDY] {
                    used[i] |= PLUGINS[i]
                        .entities
                        .iter()
                        .any(|(_, class)| class.eq_ignore_ascii_case(t));
                }
            }
        }
    }
    used
}

// ---------------------------------------------------------------------------
// The rows of their entities
// ---------------------------------------------------------------------------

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

const TEAMS: &[(&str, &str)] = &[("red", "Red"), ("blue", "Blue")];

const MATCH: &[Field] = &[
    Field::Choice {
        key: "game_type",
        label: "Game Type",
        items: &[
            ("deathmatch", "Deathmatch"),
            ("teamdeathmatch", "Team Deathmatch"),
            ("ctf", "Capture the Flag"),
        ],
        default: "deathmatch",
        tip: "",
    },
    Field::Choice {
        key: "player_team",
        label: "Player Team",
        items: TEAMS,
        default: "red",
        tip: "",
    },
    check("friendly_fire", "Friendly Fire", false, ""),
    check("team_skins", "Team Skins", true, ""),
    whole("capture_limit", "Capture Limit", 10, 0, 1000, ""),
    number(
        "flag_return_time",
        "Flag Return Time",
        40.0,
        (1.0, 300.0),
        1.0,
        "",
    ),
    whole(
        "frag_limit",
        "Frag Limit",
        50,
        0,
        10000,
        "Frags to win. Zero disables this limit.",
    ),
    number(
        "time_limit",
        "Time Limit",
        1800.0,
        (0.0, 86400.0),
        30.0,
        "Match duration in seconds. Zero disables the timer.",
    ),
    number("respawn_delay", "Respawn Delay", 3.0, (0.1, 30.0), 0.5, ""),
    number(
        "spawn_protection",
        "Spawn Protection",
        1.5,
        (0.0, 10.0),
        0.5,
        "Invulnerability after spawning; firing ends it.",
    ),
    whole("seed", "Seed", 42, i32::MIN as i64, i32::MAX as i64, ""),
    check("show_hud", "Show HUD", true, ""),
];

const BOT: &[Field] = &[
    Field::Choice {
        key: "team",
        label: "Team",
        items: &[("auto", "Auto"), ("red", "Red"), ("blue", "Blue")],
        default: "auto",
        tip: "",
    },
    Field::Choice {
        key: "skill",
        label: "Skill",
        items: &[("easy", "Easy"), ("normal", "Normal"), ("hard", "Hard")],
        default: "normal",
        tip: "",
    },
    whole("max_health", "Max Health", 100, 1, 10000, ""),
    number(
        "vision_range",
        "Vision Range",
        1800.0,
        (64.0, 10000.0),
        64.0,
        "",
    ),
    number(
        "hearing_range",
        "Hearing Range",
        1000.0,
        (0.0, 10000.0),
        64.0,
        "",
    ),
    number(
        "field_of_view",
        "Field Of View",
        160.0,
        (30.0, 360.0),
        5.0,
        "",
    ),
    number(
        "preferred_range",
        "Preferred Range",
        480.0,
        (100.0, 2000.0),
        16.0,
        "",
    ),
    // A bot is a Monster.
    Field::MonsterType,
];

const SPAWN: &[Field] = &[
    Field::Choice {
        key: "team",
        label: "Team",
        items: &[("any", "Any"), ("red", "Red"), ("blue", "Blue")],
        default: "any",
        tip: "",
    },
    number(
        "angle",
        "Angle",
        0.0,
        (-360.0, 360.0),
        15.0,
        "Heading in degrees: 0 faces +Z, 90 faces +X.",
    ),
];

const NODE: &[Field] = &[
    check(
        "auto_link",
        "Auto Link",
        true,
        "Connect nearby potential neighbours once when this node is placed.",
    ),
    number(
        "link_range",
        "Link Range",
        512.0,
        (1.0, 10000.0),
        32.0,
        "Maximum horizontal neighbour distance for automatic placement links.",
    ),
    check("show_radius", "Show Radius", false, ""),
    number(
        "radius",
        "Radius",
        36.0,
        (1.0, 99999.0),
        4.0,
        "Horizontal arrival radius. Marker height does not set the walking floor.",
    ),
    text(
        "links",
        "Links",
        "Comma-separated node names; connections work in both directions.",
    ),
];

const FLAG: &[Field] = &[Field::Choice {
    key: "team",
    label: "Team",
    items: TEAMS,
    default: "red",
    tip: "",
}];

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
    Field::Heading("Tidy"),
    text(
        "accepts",
        "Accepts category",
        "Category accepted by this receptacle, or 'any'.",
    ),
    whole(
        "capacity",
        "Capacity",
        24,
        1,
        100_000,
        "Maximum number of Props this receptacle can hold.",
    ),
    check(
        "disabled",
        "Disabled",
        false,
        "When enabled, the receptacle refuses new objects.",
    ),
    Field::Heading("Placement"),
    whole(
        "slot_cols",
        "Slots per row",
        6,
        1,
        1000,
        "Number of slots across before a new row begins.",
    ),
    Field::Vec3Tip {
        key: "slot_spacing",
        label: "Slot spacing",
        default: [28.0, 40.0, 0.0],
        tip: "Spacing between successive slots as [x, y, z].",
    },
    Field::Vec3Tip {
        key: "slot_offset",
        label: "Slot offset",
        default: [0.0; 3],
        tip: "Offset of the first slot from the receptacle origin.",
    },
    number(
        "reach",
        "Placement reach",
        140.0,
        (1.0, 10000.0),
        10.0,
        "Maximum distance at which a held Prop can be placed.",
    ),
];

const GOAL: &[Field] = &[
    Field::Heading("Goal"),
    text(
        "target",
        "Target",
        "Use 'all' or enter a numeric target count.",
    ),
    text(
        "category",
        "Category",
        "Restrict progress to one Tidy category, or use 'any'.",
    ),
    check(
        "show_hud",
        "Show HUD",
        true,
        "Show the live Tidied: N / M counter.",
    ),
    check(
        "disabled",
        "Disabled",
        false,
        "When enabled, this goal stops counting progress.",
    ),
];

/// What Tidy adds to a Prop's rows while it is on (`register_extra_fields`).
pub const TIDY_PROP: &[Field] = &[
    Field::Heading("Tidy"),
    text(
        "tidy_category",
        "Tidy category",
        "Non-empty categories make this Prop a Tidy object.",
    ),
];

/// The rows of a plugin's entity (`property_schema_for`); none for others.
pub fn rows(kind: &str) -> &'static [Field] {
    match type_token(kind).as_str() {
        "bigworld" | "bigworldsettings" => WORLD,
        "deathmatchsettings" => MATCH,
        "deathmatchbot" => BOT,
        "deathmatchspawn" => SPAWN,
        "deathmatchnode" => NODE,
        "deathmatchflag" => FLAG,
        "tidyreceptacle" => RECEPTACLE,
        "tidygoal" => GOAL,
        _ => &[],
    }
}
