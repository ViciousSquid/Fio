//! The property editor's model (`editor/property_editor.py`): which tabs a
//! page has, which rows each shows and what they hold, and what a control
//! writes. The panel (`props_ui.rs` in the binary) draws this and sends the
//! writes as editor commands.

use fio_geometry::kinds::{self, Kind};
use fio_json::{Map, Value};
use fio_logic::connection::OutputConnection;
use fio_logic::index::{SceneEntity, TargetIndex};
use fio_logic::manager::{EntityKind, EntityRef};
use fio_logic::pystr::py_str;
use fio_sim::views;
use fio_world::journal::{Cursor, Drained, STATE};
use fio_world::World;
use std::collections::{BTreeMap, HashSet};

/// The General tab's shader choices.
pub const SHADERS: [&str; 5] = ["<None>", "Glass", "Glow", "Water", "Fog"];

/// The Angle row's choices (`'0°'` .. `'315°'`, 45 degrees apart).
pub const ANGLES: [&str; 8] = ["0°", "45°", "90°", "135°", "180°", "225°", "270°", "315°"];

/// `str.title()` of `key.replace('_', ' ')`: each run of letters starts
/// upper case and continues lower case ("text_offset_x" -> "Text Offset X",
/// "fov_2d" -> "Fov 2D").
pub fn title(key: &str) -> String {
    // Said as the rest of the editor says it (Rust only).
    let key = if key == "generate_level" {
        "generate_world"
    } else {
        key
    };
    let mut out = String::with_capacity(key.len());
    let mut prev_cased = false;
    for c in key.chars() {
        let c = if c == '_' { ' ' } else { c };
        if c.is_alphabetic() {
            if prev_cased {
                out.extend(c.to_lowercase());
            } else {
                out.extend(c.to_uppercase());
            }
            prev_cased = true;
        } else {
            out.push(c);
            prev_cased = false;
        }
    }
    out
}

/// A world type token as Python's class tables key it
/// (`replace('_', '').lower()`: `path_node` is `pathnode`).
pub fn token(kind: &str) -> String {
    kind.replace('_', "").to_lowercase()
}

/// The Python Thing class a world type token (`replace('_','').lower()`)
/// is, for the rules that go by class.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Light,
    LightVolume,
    Prop,
    PropPhysics,
    Portal,
    Monster,
    PathNode,
    LogicCamera,
    Shake,
    LogicSpawner,
    LogicState,
    Other,
}

pub fn class_of(kind: &str) -> Class {
    match token(kind).as_str() {
        "light" => Class::Light,
        "lightvolume" => Class::LightVolume,
        "prop" => Class::Prop,
        "propphysics" => Class::PropPhysics,
        "portal" => Class::Portal,
        "monster" => Class::Monster,
        "pathnode" => Class::PathNode,
        "logiccamera" => Class::LogicCamera,
        "shake" => Class::Shake,
        "logicspawner" => Class::LogicSpawner,
        "logicstate" => Class::LogicState,
        _ => Class::Other,
    }
}

impl Class {
    fn is_prop(self) -> bool {
        matches!(self, Class::Prop | Class::PropPhysics)
    }
}

/// A kind as a person reads it: maps call a WorldChanger "levelchanger",
/// as Python does.
pub fn shown_kind(kind: &str) -> &str {
    match kind {
        "levelchanger" | "level_changer" => "worldchanger",
        "LevelChanger" => "WorldChanger",
        k => k,
    }
}

/// `EDITOR_PRIMARY_PROPERTIES` of the class with world type token `kind`
/// (read from `editor/things.py`).
pub fn primary_properties(kind: &str) -> &'static [&'static str] {
    const MONSTER: &[&str] = &[
        "monster_type",
        "monster_id",
        "angle",
        "health",
        "damage",
        "awake",
        "sprite_width",
        "sprite_height",
    ];
    match token(kind).as_str() {
        "bigworld" | "bigworldsettings" => &[
            "enabled",
            "activation_radius",
            "deactivation_radius",
            "sim_near_radius",
            "show_cell_debug",
            "terrain_fill",
            "terrain_infinite",
            "terrain_stream_radius",
            "terrain_stream",
            "keep_in_memory",
            "disk_streaming",
        ],
        "monster" => MONSTER,
        "prop" | "propphysics" => &["disabled"],
        "decal" => &[
            "texture",
            "width",
            "height",
            "depth",
            "yaw",
            "pitch",
            "roll",
            "mirrored",
            "opacity",
            "tint",
            "text",
            "font",
            "text_colour",
            "text_scale",
            "text_offset_x",
            "text_offset_y",
            "emissive",
            "emissive_intensity",
            "emissive_radius",
        ],
        "levelchanger" => &[
            "target_map",
            "delay",
            "fade_time",
            "show_radius",
            "radius",
            "usable",
            "generate_level",
        ],
        "light" => &[
            "intensity",
            "radius",
            "state",
            "show_radius",
            "casts_shadows",
            "shadow_map_size",
            "shadow_softness",
            "shadow_bias",
            "cookie_enabled",
            "cookie_texture",
            "cookie_shadow_floor",
        ],
        "lightvolume" => &[
            "volume_size",
            "rotation",
            "source_offset",
            "falloff",
            "intensity",
            "state",
            "casts_shadows",
            "shadow_map_size",
            "shadow_softness",
            "shadow_bias",
        ],
        "logiccommand" => &["command", "disabled"],
        "logicgate" => &["logic_type", "initial_state"],
        "logicrelay" => &["disabled", "fire_once"],
        "logictimer" => &[
            "interval",
            "timer_enabled",
            "start_on",
            "one_shot",
            "show_on_screen",
            "screen_text",
        ],
        "playerstart" => &["angle"],
        "portal" => &[
            "portal_target",
            "width",
            "height",
            "angle",
            "active",
            "portal_direction",
            "color",
            "show_rim",
            "glasses",
            "fade_distance",
            "transit_sound",
            "auto_open",
            "auto_open_distance",
            "shimmer",
            "shimmer_pulse",
        ],
        "reflectionprobe" => &["radius", "show_radius"],
        "speaker" => &[
            "sound_file",
            "radius",
            "global",
            "show_radius",
            "volume",
            "looping",
            "play_on_start",
            "state",
        ],
        "trigger" => &["action"],
        _ => &[],
    }
}

/// `EDITOR_ADVANCED_PROPERTIES`: only prop_physics has any.
pub fn advanced_properties(kind: &str) -> &'static [&'static str] {
    match token(kind).as_str() {
        "propphysics" => &[
            "carry_reach",
            "carry_distance",
            "carry_offset",
            "drop_velocity",
            "drop_angular_velocity",
        ],
        _ => &[],
    }
}

/// Classes whose own editors (Python's grouped sections) are not ported
/// yet: their remaining properties show as plain rows under "Other
/// Properties" until they are, so nothing becomes uneditable. None now:
/// the last, prop_physics, has its Interaction, Collection, Explosive and
/// Physics groups (`forms::PROP_PHYSICS`, `forms::PROP_PHYSICS_TAB`).
pub fn has_unported_groups(_class: Class) -> bool {
    false
}

const MONSTER_ONLY: [&str; 16] = [
    "awake",
    "damage",
    "health",
    "monster_type",
    "variant",
    "triggered",
    "wake_on_sight",
    "can_hear",
    "dead",
    "non_hostile",
    "lit_by_world",
    "portal_aware",
    "sight",
    "patrol",
    "patrol_target",
    "patrol_mode",
];

/// Whether `_iterate_thing_properties` leaves `key` to a dedicated widget
/// (or out) for `class`.
pub fn skipped(class: Class, key: &str) -> bool {
    // (`editor_streaming`: View > Camera > Editor > Streaming.)
    if matches!(
        key,
        "name" | "id" | "_io_connections" | "type" | "editor_streaming"
    ) {
        return true;
    }
    let any = |keys: &[&str]| keys.contains(&key);
    match class {
        Class::Light
            if any(&[
                "colour",
                "parent_mover",
                "parent_offset",
                "path_target",
                "path_speed",
                "path_start_on",
                "spot_enabled",
                "spot_yaw",
                "spot_pitch",
                "spot_angle",
                "follows_sun",
                "sun_aim",
            ]) =>
        {
            return true
        }
        c if c.is_prop()
            && any(&[
                "model_path",
                "scale",
                "rotation",
                "render_mode",
                "sprite_path",
                "sprite_size",
                "mass",
                "no_collision",
                "collision_size",
                "physics_enabled",
                "collision_shape",
            ]) =>
        {
            return true
        }
        Class::Portal
            if any(&[
                "rotation",
                "portal_target",
                "parent_mover",
                "parent_offset",
                "parent_local_pos",
                "parent_local_yaw",
                // Drawn with Shimmer.
                "color",
                "shimmer_pulse",
                "glare",
                "glare_strength",
                "glare_blind",
                "glare_clear",
                "glare_left",
                "rim_light",
                "rim_light_strength",
                "rim_light_reach",
                "light_through",
                "light_through_strength",
                "light_through_reach",
            ]) =>
        {
            return true
        }
        _ => {}
    }
    if class != Class::Monster && MONSTER_ONLY.contains(&key) {
        return true;
    }
    match class {
        Class::Monster => any(&[
            "lit_by_world",
            // Drawn above Monster Type.
            "awake",
            "triggered",
            "wake_on_sight",
            "can_hear",
            "dead",
            "non_hostile",
            "portal_aware",
            "sight",
            "patrol",
            "patrol_target",
            "patrol_mode",
            "variant",
            "team",
            "limited_ammo",
            "ammo",
            "takes_health",
            "takes_ammo",
            "seeks_pickups",
            "strays",
            "detours",
            "calls_lifts",
            "careful_fire",
            "rocket_jumps",
            "jumps",
            "shoots_every",
            "keeps_off",
            "leads",
            "fooled_by_dark",
            "remembers",
            "flees",
            "hunts",
            "ai_skill",
            "moves_props",
            "inventory_enabled",
            "inventory",
            "takes_keys",
            "uses_weapons",
            "drops_items",
            "weapon_in_hand",
        ]),
        Class::PathNode => any(&[
            "radius",
            "show_radius",
            "affects_type",
            "next_node",
            crate::cables::LINK,
            crate::cables::TENSION,
            "cable_sway",
            crate::cables::THICKNESS,
            crate::cables::COLOUR,
            crate::cables::TEXTURE,
            crate::cables::LOOK,
            crate::cables::FLAGS,
            crate::cables::BULBS,
            crate::cables::BULB_COLOUR,
            crate::cables::GIVES_LIGHT,
            crate::cables::STRENGTH,
            "wait_time",
            "speed",
            "patrol_speed",
        ]),
        Class::LogicCamera => any(&[
            "path_target",
            "speed",
            "fov_override",
            "look_ahead",
            "lookat_return_time",
            fio_sim::cutscene::SHOW_PLAYER,
            views::AT_START,
            views::TO_SPECTATORS,
            views::AT_END,
            views::SECONDS,
            views::ROTATION,
        ]),
        Class::Shake => any(&["intensity", "duration"]),
        Class::LogicSpawner => any(&[
            "spawn_type",
            "target_node",
            "max_spawn",
            "spawn_properties",
            "spawn_count",
            "spawn_radius",
        ]),
        Class::LogicState => any(&["store_name", "persistent", "initial_data", "_runtime_data"]),
        _ => false,
    }
}

/// One row of a property form.
#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    /// `angle`: the nearest of eight directions.
    Angle { key: String, index: usize },
    /// A checkbox: its label beside it (`"Enabled"` for a light's state).
    Check {
        key: String,
        label: String,
        on: bool,
    },
    /// A whole number (a `QSpinBox`), within `min..=max`.
    Int {
        key: String,
        label: String,
        value: i64,
        min: i64,
        max: i64,
        step: i64,
    },
    /// A decimal (a `QDoubleSpinBox`).
    Float {
        key: String,
        label: String,
        value: f64,
        min: f64,
        max: f64,
        step: f64,
        decimals: usize,
    },
    /// Anything else, as text (`str(value)`).
    Text {
        key: String,
        label: String,
        text: String,
    },
}

impl Row {
    pub fn key(&self) -> &str {
        match self {
            Row::Angle { key, .. }
            | Row::Check { key, .. }
            | Row::Int { key, .. }
            | Row::Float { key, .. }
            | Row::Text { key, .. } => key,
        }
    }
}

/// The row `_iterate_thing_properties` builds for `key` = `value`.
pub fn row_for(class: Class, key: &str, value: &Value) -> Row {
    let key_s = key.to_string();
    let label = title(key);
    let as_f = |v: &Value| match v {
        Value::Int(i) => Some(*i as f64),
        Value::Float(f) => Some(*f),
        Value::Str(s) => s.trim().parse().ok(),
        Value::Bool(b) => Some(*b as i64 as f64),
        _ => None,
    };
    if key == "angle" {
        let a = as_f(value).unwrap_or(0.0);
        let index = ((a / 45.0).round() as i64).rem_euclid(8) as usize;
        return Row::Angle { key: key_s, index };
    }
    if key == "keep_in_memory" {
        let label = "Keep Whole World In Memory In Play".into();
        return Row::Check {
            key: key_s,
            label,
            on: value.truthy(),
        };
    }
    if key == "disk_streaming" {
        let label = "Disk Streaming (Python's Fio only)".into();
        return Row::Check {
            key: key_s,
            label,
            on: value.truthy(),
        };
    }
    let light = matches!(class, Class::Light | Class::LightVolume);
    if light && key == "state" {
        return Row::Check {
            key: key_s,
            label: "Enabled".into(),
            on: value.truthy(),
        };
    }
    if class == Class::Light && key == "cookie_enabled" {
        return Row::Check {
            key: key_s,
            label: "Project Image (Cookie)".into(),
            on: value.truthy(),
        };
    }
    if class == Class::Light && key == "cookie_shadow_floor" {
        let v = as_f(value).unwrap_or(0.15);
        return Row::Float {
            key: key_s,
            label,
            value: v,
            min: 0.0,
            max: 1.0,
            step: 0.05,
            decimals: 2,
        };
    }
    if light && key == "shadow_map_size" {
        let v = as_f(value).unwrap_or(0.0).max(0.0) as i64;
        return Row::Int {
            key: key_s,
            label,
            value: v,
            min: 0,
            max: 4096,
            step: 128,
        };
    }
    if light && matches!(key, "shadow_softness" | "shadow_bias") {
        // engine.constants SHADOW_SOFTNESS_DEFAULT / SHADOW_BIAS_DEFAULT.
        let softness = key == "shadow_softness";
        let default = if softness { 1.5 } else { 1.0 };
        let v = as_f(value).filter(|v| *v > 0.0).unwrap_or(default);
        let step = if softness { 0.25 } else { 0.1 };
        return Row::Float {
            key: key_s,
            label,
            value: v,
            min: 0.05,
            max: 16.0,
            step,
            decimals: 2,
        };
    }
    match value {
        Value::Bool(b) => Row::Check {
            key: key_s,
            label,
            on: *b,
        },
        Value::Int(i) => Row::Int {
            key: key_s,
            label,
            value: *i,
            min: i32::MIN as i64,
            max: i32::MAX as i64,
            step: 1,
        },
        Value::Float(f) => Row::Float {
            key: key_s,
            label,
            value: *f,
            min: -999999.0,
            max: 999999.0,
            step: 0.1,
            decimals: 3,
        },
        Value::Null => Row::Text {
            key: key_s,
            label,
            text: String::new(),
        },
        v => Row::Text {
            key: key_s,
            label,
            text: py_str(v),
        },
    }
}

/// `_iterate_thing_properties(form, thing, property_keys)`: the rows for
/// the listed keys the thing has, in that order; with no list, every
/// property alphabetically.
pub fn thing_rows(kind: &str, props: &Map, keys: Option<&[&str]>) -> Vec<Row> {
    let class = class_of(kind);
    let mut items: Vec<(&str, &Value)> = match keys {
        Some(keys) => keys
            .iter()
            .filter_map(|k| match props.get(k) {
                Some(v) => Some((*k, v)),
                // Rust-only, and only in a map whose author has set it.
                None if *k == "keep_in_memory" => Some((*k, &Value::Bool(false))),
                None if *k == "rotation" => Some((*k, &Value::Null)),
                None => None,
            })
            .collect(),
        None => props.iter().map(|(k, v)| (k.as_str(), v)).collect(),
    };
    if keys.is_none() {
        items.sort_by(|a, b| a.0.cmp(b.0));
    }
    items
        .into_iter()
        .filter(|(k, _)| !skipped(class, k))
        .map(|(k, v)| row_for(class, k, v))
        .collect()
}

/// The rows "Other Properties" shows for a class whose own editors are not
/// ported: whatever the Properties tab does not, alphabetically.
pub fn other_rows(kind: &str, props: &Map) -> Vec<Row> {
    let primary = primary_properties(kind);
    let advanced = advanced_properties(kind);
    let mut items: Vec<(&str, &Value)> = props
        .iter()
        .map(|(k, v)| (k.as_str(), v))
        .filter(|(k, _)| !matches!(*k, "name" | "id" | "_io_connections" | "type"))
        .filter(|(k, _)| !primary.contains(k) && !advanced.contains(k))
        .collect();
    items.sort_by(|a, b| a.0.cmp(b.0));
    let class = class_of(kind);
    items
        .into_iter()
        .map(|(k, v)| row_for(class, k, v))
        .collect()
}

/// What a row's edit stores: the control's value in the type the property
/// had (`update_object_prop(key, value)`).
pub fn value_of(row: &Row, text: &str, previous: Option<&Value>) -> Value {
    match row {
        Row::Angle { .. } => Value::Float(0.0),
        Row::Check { .. } => Value::Bool(false),
        Row::Int { .. } => Value::Int(0),
        Row::Float { .. } => Value::Float(0.0),
        Row::Text { .. } => match previous {
            // A list or object edited as text keeps its shape when the text
            // still parses as one.
            Some(Value::Array(_) | Value::Object(_)) => fio_json::parse_bytes(text.as_bytes())
                .unwrap_or_else(|_| Value::Str(text.to_string())),
            _ => Value::Str(text.to_string()),
        },
    }
}

// ---------------------------------------------------------------------------
// Brushes
// ---------------------------------------------------------------------------

fn truthy(m: &Map, k: &str) -> bool {
    m.get(k).is_some_and(Value::truthy)
}

/// A brush's tabs, in Python's order, and whether each is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BrushTab {
    General,
    Trigger,
    Mover,
    Door,
    Physics,
    Gravity,
    Section,
    Shader,
    Appearance,
    Io,
}

impl BrushTab {
    pub const ALL: [BrushTab; 10] = [
        BrushTab::General,
        BrushTab::Trigger,
        BrushTab::Mover,
        BrushTab::Door,
        BrushTab::Physics,
        BrushTab::Gravity,
        BrushTab::Section,
        BrushTab::Shader,
        BrushTab::Appearance,
        BrushTab::Io,
    ];
    pub fn title(self) -> &'static str {
        match self {
            BrushTab::General => "General",
            BrushTab::Trigger => "Trigger",
            BrushTab::Mover => "Mover",
            BrushTab::Door => "Door",
            BrushTab::Physics => "Physics",
            BrushTab::Gravity => "Gravity",
            BrushTab::Section => "Section",
            BrushTab::Shader => "Shader",
            BrushTab::Appearance => "Appearance",
            BrushTab::Io => "I/O",
        }
    }
}

fn shader_name(brush: &Map) -> String {
    match brush.get("shader") {
        None | Some(Value::Null) => "<None>".into(),
        Some(v) => {
            let s = py_str(v);
            if matches!(s.to_lowercase().as_str(), "" | "none" | "<none>") {
                "<None>".into()
            } else {
                s
            }
        }
    }
}

/// The shader the General tab's combo shows.
pub fn shader_of(brush: &Map) -> String {
    shader_name(brush)
}

/// Which tabs `populate_for_brush` shows (after `_sync_brush_kind_widgets`).
pub fn brush_tabs(brush: &Map) -> Vec<BrushTab> {
    let section = kinds::is_section(brush);
    let volume = section || kinds::is_gravity_volume(brush);
    let trigger_flag = truthy(brush, "is_trigger");
    let trigger = trigger_flag || kinds::is_clip(brush);
    let curve = fio_geometry::patch::is_curve(brush);
    let shader = shader_name(brush) != "<None>";
    BrushTab::ALL
        .into_iter()
        .filter(|t| match t {
            BrushTab::General => true,
            BrushTab::Trigger => trigger_flag,
            BrushTab::Mover => truthy(brush, "is_mover"),
            BrushTab::Door => truthy(brush, "is_door"),
            BrushTab::Physics => kinds::is_physics(brush),
            BrushTab::Gravity => kinds::is_gravity_volume(brush),
            BrushTab::Section => section,
            // (A curve's one shader is glass.)
            BrushTab::Shader => {
                let glass = shader_name(brush) == kinds::CURVE_SHADER;
                shader && !(trigger || volume) && (!curve || glass)
            }
            BrushTab::Appearance => !(trigger || volume),
            BrushTab::Io => {
                trigger_flag || truthy(brush, "is_mover") || truthy(brush, "is_door") || volume
            }
        })
        .collect()
}

/// The General tab's behaviour boxes: key, label, tooltip.
pub const BEHAVIOURS: [(&str, &str, &str); 7] = [
    ("is_trigger", "Trigger", "Activates other objects"),
    ("is_mover", "Mover", "Moves back and forth"),
    ("is_door", "Door", "Opens when triggered"),
    (
        "is_physics",
        "Physics",
        "Falls, is pushed and tumbles in play",
    ),
    (
        "is_gravity_volume",
        "Gravity",
        "Changes gravity inside it in play",
    ),
    (
        "is_section",
        "Section",
        "Everything it touches can be turned off and on together",
    ),
    (
        "is_light_volume",
        "Light volume",
        "Replaces this brush with a light that lights exactly its box",
    ),
];

fn kind_of_flag(key: &str) -> Kind<'static> {
    match key {
        "is_trigger" => Kind::Trigger,
        "is_mover" | "is_door" => Kind::Mover,
        "is_physics" => Kind::Physics,
        "is_gravity_volume" => Kind::Gravity,
        "is_section" => Kind::Section,
        _ => Kind::LightVolume,
    }
}

/// Whether a behaviour box is ticked.
pub fn behaviour_on(brush: &Map, key: &str) -> bool {
    match key {
        "is_physics" => kinds::is_physics(brush),
        "is_gravity_volume" => kinds::is_gravity_volume(brush),
        "is_section" => kinds::is_section(brush),
        "is_light_volume" => false,
        k => truthy(brush, k),
    }
}

/// `_sync_brush_kind_widgets`: a box is usable when ticked (so the kind can
/// be undone) or when the brush may become that kind.
pub fn behaviour_enabled(brush: &Map, key: &str) -> bool {
    behaviour_on(brush, key) || kinds::refusal(brush, kind_of_flag(key)).is_none()
}

/// Whether the shader combo is usable (not on a gravity volume, section, trigger,
/// clip or nodraw brush).
pub fn shader_enabled(brush: &Map) -> bool {
    !(kinds::is_gravity_volume(brush)
        || kinds::is_section(brush)
        || truthy(brush, "is_trigger")
        || kinds::is_clip(brush))
}

/// Ticking or unticking a behaviour box (`on_trigger_changed`,
/// `on_mover_changed`, ...): the brush's new record, or why not.
pub fn set_behaviour(brush: &Map, key: &str, on: bool) -> Result<Map, String> {
    if on == behaviour_on(brush, key) {
        return Ok(brush.clone());
    }
    if matches!(key, "is_gravity_volume" | "is_section") && truthy(brush, "lock") {
        return Err("Cannot convert a locked brush".into());
    }
    if on {
        if let Some(why) = kinds::refusal(brush, kind_of_flag(key)) {
            return Err(why.into());
        }
    }
    let mut b = brush.clone();
    let setdefault = |b: &mut Map, k: &str, v: Value| {
        if !b.contains_key(k) {
            b.insert(k, v);
        }
    };
    match (key, on) {
        ("is_trigger", true) => kinds::make_trigger(&mut b),
        ("is_trigger", false) => kinds::unmake_trigger(&mut b),
        ("is_mover", true) => {
            if truthy(&b, "is_door") {
                kinds::unmake_door(&mut b);
            }
            b.insert("is_mover", Value::Bool(true));
            setdefault(&mut b, "speed", Value::Float(64.0));
            setdefault(&mut b, "distance", Value::Float(128.0));
            setdefault(
                &mut b,
                "direction",
                Value::Array(vec![Value::Int(0), Value::Int(1), Value::Int(0)]),
            );
        }
        ("is_mover", false) => kinds::unmake_mover(&mut b),
        ("is_door", true) => {
            if truthy(&b, "is_mover") {
                kinds::unmake_mover(&mut b);
            }
            b.insert("is_door", Value::Bool(true));
            setdefault(&mut b, "door_direction", Value::Str("up".into()));
            setdefault(&mut b, "door_distance", Value::Float(128.0));
            setdefault(&mut b, "door_lip", Value::Float(8.0));
            setdefault(&mut b, "door_speed", Value::Float(64.0));
        }
        ("is_door", false) => kinds::unmake_door(&mut b),
        ("is_physics", true) => fio_physics::brush_body::make(&mut b),
        ("is_physics", false) => fio_physics::brush_body::unmake(&mut b),
        ("is_gravity_volume", true) => kinds::make_gravity_volume(&mut b),
        ("is_gravity_volume", false) => kinds::unmake_gravity_volume(&mut b),
        ("is_section", true) => kinds::make_section(&mut b),
        ("is_section", false) => kinds::unmake_section(&mut b),
        // The brush is replaced by an entity: `App::light_volume_from_brush`.
        _ => return Err("A light volume is not a brush".into()),
    }
    Ok(b)
}

/// `on_shader_changed(shader)`: the brush's new record, or why not.
pub fn set_shader(brush: &Map, shader: &str) -> Result<Map, String> {
    let shader = if matches!(shader.to_lowercase().as_str(), "none" | "<none>" | "") {
        "<None>"
    } else {
        shader
    };
    if let Some(why) = kinds::refusal(brush, Kind::Shader(Some(shader))) {
        return Err(why.into());
    }
    let mut b = brush.clone();
    b.insert("shader", Value::Str(shader.into()));
    let f = Value::Float;
    let rgb = |r: f64, g: f64, bl: f64| Value::Array(vec![f(r), f(g), f(bl)]);
    let setdefault = |b: &mut Map, k: &str, v: Value| {
        if !b.contains_key(k) {
            b.insert(k, v);
        }
    };
    if shader == "<None>" {
        // Back to a solid normal brush: every shader and fog key goes.
        b.insert("is_fog", Value::Bool(false));
        for k in kinds::SHADER_KEYS {
            if k != "glow_off" {
                b.remove(k);
            }
        }
        b.remove(crate::fog_volume::STYLE_KEY);
        b.remove(crate::fog_volume::DISTANCE_KEY);
    } else if shader != "Fog" {
        b.insert("is_fog", Value::Bool(false));
    }
    match shader {
        "Glass" => {
            setdefault(&mut b, "glass_color", rgb(0.9, 0.95, 1.0));
            setdefault(&mut b, "glass_opacity", f(0.3));
            setdefault(&mut b, "glass_distortion", f(0.5));
            setdefault(&mut b, "glass_refraction", f(1.5));
            setdefault(&mut b, "glass_roughness", f(0.0));
            setdefault(&mut b, "glass_fresnel", f(0.5));
        }
        "Glow" => {
            b.insert("glow_intensity", f(10.0));
        }
        "Water" => {
            setdefault(&mut b, "water_opacity", f(0.5));
            setdefault(&mut b, "water_reflectivity", f(0.65));
            setdefault(&mut b, "water_tint", rgb(0.0, 0.4, 0.6));
            setdefault(&mut b, "water_wave_enabled", Value::Bool(true));
            setdefault(&mut b, "water_wave_height", f(0.5));
            setdefault(&mut b, "water_wave_spread", f(1.0));
            setdefault(&mut b, "water_distortion", f(0.5));
            setdefault(&mut b, "water_refraction", f(1.333));
            setdefault(&mut b, "water_roughness", f(0.0));
            let fresnel = b.get("water_reflectivity").cloned().unwrap_or(f(0.65));
            setdefault(&mut b, "water_fresnel", fresnel);
        }
        "Fog" => {
            b.insert("is_fog", Value::Bool(true));
            setdefault(&mut b, "fog_density", f(2.0));
            setdefault(&mut b, "fog_color", rgb(0.5, 0.6, 0.7));
        }
        _ => {}
    }
    if shader != "<None>" {
        b.remove("is_trigger");
    }
    Ok(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(pairs: &[(&str, Value)]) -> Map {
        let mut m = Map::new();
        for (k, v) in pairs {
            m.insert(*k, v.clone());
        }
        m
    }

    #[test]
    fn titles_are_pythons() {
        assert_eq!(title("text_offset_x"), "Text Offset X");
        assert_eq!(title("fov_2d"), "Fov 2D");
        assert_eq!(title("show_radius"), "Show Radius");
        assert_eq!(title("HP"), "Hp");
    }

    #[test]
    fn rows_follow_the_value_and_the_class() {
        let light = map(&[
            ("name", Value::Str("L".into())),
            ("intensity", Value::Float(1.5)),
            ("radius", Value::Int(300)),
            ("state", Value::Bool(true)),
            ("colour", Value::Array(vec![])),
            ("shadow_map_size", Value::Int(0)),
        ]);
        let rows = thing_rows("light", &light, Some(primary_properties("light")));
        let keys: Vec<&str> = rows.iter().map(Row::key).collect();
        // In EDITOR_PRIMARY_PROPERTIES order; colour and name are not rows.
        assert_eq!(keys, ["intensity", "radius", "state", "shadow_map_size"]);
        assert!(matches!(&rows[2], Row::Check { label, on: true, .. } if label == "Enabled"));
        assert!(matches!(
            &rows[3],
            Row::Int {
                max: 4096,
                step: 128,
                ..
            }
        ));
        let start = map(&[("angle", Value::Float(100.0))]);
        assert_eq!(
            thing_rows("playerstart", &start, Some(&["angle"])),
            [Row::Angle {
                key: "angle".into(),
                index: 2
            }]
        );
        // A monster's own keys never show on another class.
        let other = map(&[("health", Value::Int(5)), ("zeta", Value::Str("z".into()))]);
        assert_eq!(thing_rows("speaker", &other, None).len(), 1);
    }

    /// Rust's own switch shows on every Big World entity, off until its map
    /// says otherwise, beside Python's, which does nothing here.
    #[test]
    fn a_big_world_can_be_kept_in_memory() {
        let kept = |rows: &[Row]| match &rows[..] {
            [Row::Check { key, on, .. }, Row::Check {
                key: next,
                on: false,
                ..
            }] => {
                assert_eq!(
                    (key.as_str(), next.as_str()),
                    ("keep_in_memory", "disk_streaming")
                );
                *on
            }
            other => panic!("{other:?}"),
        };
        let mut p = map(&[("disk_streaming", Value::Bool(false))]);
        assert!(!kept(&thing_rows(
            "bigworld",
            &p,
            Some(primary_properties("bigworld"))
        )));
        p.insert("keep_in_memory", Value::Bool(true));
        assert!(kept(&thing_rows(
            "bigworldsettings",
            &p,
            Some(primary_properties("bigworldsettings"))
        )));
    }

    #[test]
    fn behaviours_exclude_each_other_as_brush_kinds_say() {
        let plain = map(&[
            ("pos", Value::Array(vec![])),
            ("size", Value::Array(vec![])),
        ]);
        let trig = set_behaviour(&plain, "is_trigger", true).unwrap();
        assert!(trig.get("is_trigger").is_some_and(Value::truthy));
        // A trigger cannot be a gravity volume or physics; it may be a mover.
        assert!(!behaviour_enabled(&trig, "is_gravity_volume"));
        assert!(!behaviour_enabled(&trig, "is_physics"));
        assert!(behaviour_enabled(&trig, "is_mover"));
        assert!(set_behaviour(&trig, "is_physics", true).is_err());
        assert!(!shader_enabled(&trig));
        assert_eq!(
            brush_tabs(&trig),
            [BrushTab::General, BrushTab::Trigger, BrushTab::Io]
        );
        // A door replaces a mover.
        let mover = set_behaviour(&plain, "is_mover", true).unwrap();
        assert_eq!(mover.get("speed"), Some(&Value::Float(64.0)));
        let door = set_behaviour(&mover, "is_door", true).unwrap();
        assert!(!door.get("is_mover").is_some_and(Value::truthy));
        assert_eq!(door.get("door_direction"), Some(&Value::Str("up".into())));
        // Unticked, the kind's settings go.
        let back = set_behaviour(&door, "is_door", false).unwrap();
        assert!(back.get("door_speed").is_none());
    }

    #[test]
    fn a_shader_brings_its_defaults_and_none_clears_them() {
        let plain = map(&[("pos", Value::Array(vec![]))]);
        let water = set_shader(&plain, "Water").unwrap();
        assert_eq!(water.get("water_fresnel"), Some(&Value::Float(0.65)));
        assert_eq!(
            brush_tabs(&water),
            [BrushTab::General, BrushTab::Shader, BrushTab::Appearance]
        );
        let fields = crate::forms::tab_fields(BrushTab::Shader, &water).unwrap();
        assert!(matches!(
            fields,
            [crate::forms::Field::Group {
                title: "Water Properties",
                ..
            }]
        ));
        let none = set_shader(&water, "<None>").unwrap();
        assert!(none.get("water_opacity").is_none());
        assert_eq!(none.get("is_fog"), Some(&Value::Bool(false)));
        // A trigger has no shader.
        let trig = set_behaviour(&plain, "is_trigger", true).unwrap();
        assert!(set_shader(&trig, "Glass").is_err());
    }
}

// ---------------------------------------------------------------------------
// "Targeted by"
// ---------------------------------------------------------------------------

/// The I/O reverse index over the editor's World (`find_targeting_sources`),
/// made of the objects that aim at something alone. The journals say which
/// objects to look at again, and it is made again when one of them aims
/// otherwise, or one it aims at comes or goes.
#[derive(Default)]
pub struct Targets {
    cursors: Option<(Cursor, Cursor)>,
    /// The brushes, and the things, that aim at something, by slot.
    aims: [BTreeMap<u32, Aim>; 2],
    /// The ids aimed at that no object had, and who has the others
    /// ([`by_slot`]), with its slot's generation.
    unknown: HashSet<String>,
    known: BTreeMap<EntityRef, u32>,
    index: TargetIndex,
}

/// What an object aims at: its connections, and the older `target` of a
/// trigger or a mover.
#[derive(PartialEq)]
struct Aim {
    gen: u32,
    wires: Vec<OutputConnection>,
    target: Option<(Value, bool)>,
}

/// An object by its slot, which no other's coming or going changes.
fn by_slot(o: fio_world::ObjectRef) -> EntityRef {
    match o {
        fio_world::ObjectRef::Brush(h) => EntityRef(h.slot * 2),
        fio_world::ObjectRef::Thing(h) => EntityRef(h.slot * 2 + 1),
    }
}

impl Aim {
    fn of(gen: u32, io: &[Value], target: Option<(Value, bool)>) -> Option<Aim> {
        let wires = io
            .iter()
            .filter_map(|v| OutputConnection::from_value(v).ok());
        let wires: Vec<OutputConnection> = wires.collect();
        (!wires.is_empty() || target.is_some()).then_some(Aim { gen, wires, target })
    }

    fn of_brush(w: &World, slot: u32) -> Option<Aim> {
        let r = w.brushes.slot_row(slot)?;
        let rec = &w.brushes.records[r];
        let on = |k: &str| rec.get(k).is_some_and(Value::truthy);
        let io = rec
            .get("_io_connections")
            .or_else(|| rec.get("io_connections"));
        let trigger = on("is_trigger");
        let target = rec
            .get("target")
            .filter(|t| t.truthy() && (trigger || on("is_mover")));
        Aim::of(
            w.brushes.handle(r).gen,
            io.and_then(Value::as_array).map_or(&[], |l| l),
            target.map(|t| (t.clone(), trigger)),
        )
    }

    fn of_thing(w: &World, slot: u32) -> Option<Aim> {
        let r = w.things.slot_row(slot)?;
        Aim::of(w.things.handle(r).gen, &w.things.io[r], None)
    }
}

/// Whether what `slot` aims at is another now.
fn put_aim(all: &mut BTreeMap<u32, Aim>, slot: u32, now: Option<Aim>) -> bool {
    let other = all.get(&slot) != now.as_ref();
    match now {
        Some(aim) => all.insert(slot, aim),
        None => all.remove(&slot),
    };
    other
}

impl Targets {
    /// The index as `world` is now.
    fn follow(&mut self, world: &mut World) {
        let known = self
            .cursors
            .filter(|c| world.owns_brush_cursor(c.0) && world.owns_thing_cursor(c.1));
        let (b, t) = *self.cursors.insert(known.unwrap_or_else(|| {
            (
                world.subscribe_brushes(STATE),
                world.subscribe_things(STATE),
            )
        }));
        let drained = (world.drain_brushes(b), world.drain_things(t));
        let w = &*world;
        let [brushes, things] = &mut self.aims;
        let mut stale = false;
        let (b, t): (Vec<u32>, Vec<u32>) = match drained {
            (Drained::Rows(b), Drained::Rows(t)) if known.is_some() => (
                b.into_iter().map(|r| r.0).collect(),
                t.into_iter().map(|r| r.0).collect(),
            ),
            _ => {
                brushes.clear();
                things.clear();
                stale = true;
                (
                    (0..w.brushes.len())
                        .map(|r| w.brushes.handle(r).slot)
                        .collect(),
                    (0..w.things.len())
                        .map(|r| w.things.handle(r).slot)
                        .collect(),
                )
            }
        };
        for s in b {
            let live = w.brushes.slot_row(s);
            let (gen, id) = live.map_or((None, ""), |r| {
                (Some(w.brushes.handle(r).gen), &*w.brushes.ids[r])
            });
            let now = Aim::of_brush(w, s);
            // (An object may be given the id it was aimed at by, or take one
            // with it.)
            let known = self.known.get(&EntityRef(s * 2));
            stale |= known.is_some_and(|g| Some(*g) != gen) || self.unknown.contains(id);
            stale |= put_aim(brushes, s, now);
        }
        for s in t {
            let live = w.things.slot_row(s);
            let (gen, id) = live.map_or((None, ""), |r| {
                (Some(w.things.handle(r).gen), &*w.things.ids[r])
            });
            let now = Aim::of_thing(w, s);
            let known = self.known.get(&EntityRef(s * 2 + 1));
            stale |= known.is_some_and(|g| Some(*g) != gen) || self.unknown.contains(id);
            stale |= put_aim(things, s, now);
        }
        if !stale {
            return;
        }
        let entity = |kind, o, props, aim| SceneEntity {
            entity: by_slot(o),
            kind,
            props,
            connections: aim,
            solid_tool: None, // (The index does not ask.)
        };
        // In the World's order.
        let rows = brushes
            .iter()
            .filter_map(|(&s, a)| Some((w.brushes.slot_row(s)?, a)));
        let mut rows: Vec<(usize, &Aim)> = rows.collect();
        rows.sort_unstable_by_key(|r| r.0);
        let brushes = rows.into_iter().map(|(r, aim)| {
            let o = fio_world::ObjectRef::Brush(w.brushes.handle(r));
            entity(EntityKind::Brush, o, &w.brushes.records[r], &aim.wires[..])
        });
        let brushes: Vec<SceneEntity<'_>> = brushes.collect();
        let rows = things
            .iter()
            .filter_map(|(&s, a)| Some((w.things.slot_row(s)?, a)));
        let mut rows: Vec<(usize, &Aim)> = rows.collect();
        rows.sort_unstable_by_key(|r| r.0);
        let things = rows.into_iter().map(|(r, aim)| {
            let o = fio_world::ObjectRef::Thing(w.things.handle(r));
            entity(EntityKind::Thing, o, &w.things.props[r], &aim.wires[..])
        });
        let things: Vec<SceneEntity<'_>> = things.collect();
        self.unknown.clear();
        self.known.clear();
        for c in brushes.iter().chain(&things).flat_map(|e| e.connections) {
            match w.lookup_id(&c.target_id) {
                Some(o) => {
                    let (fio_world::ObjectRef::Brush(h) | fio_world::ObjectRef::Thing(h)) = o;
                    self.known.insert(by_slot(o), h.gen);
                }
                None if c.target_id.is_empty() => {}
                None => {
                    self.unknown.insert(c.target_id.clone());
                }
            }
        }
        self.index = TargetIndex::build_of(&brushes, &things, |id| w.lookup_id(id).is_some());
    }

    /// `(source name, label)` for every connection aimed at `o`, by its
    /// UUID or its name.
    pub fn sources(&mut self, world: &mut World, o: fio_world::ObjectRef) -> Vec<(String, String)> {
        self.follow(world);
        let world = &*world;
        let (name, id) = match o {
            fio_world::ObjectRef::Brush(h) => match world.brushes.row(h) {
                Some(r) => (
                    world.brushes.records[r]
                        .get("name")
                        .map(py_str)
                        .unwrap_or_default(),
                    world.brushes.ids[r].to_string(),
                ),
                None => return Vec::new(),
            },
            fio_world::ObjectRef::Thing(h) => match world.things.row(h) {
                Some(r) => (
                    world.things.props[r]
                        .get("name")
                        .map(py_str)
                        .unwrap_or_default(),
                    world.things.ids[r].to_string(),
                ),
                None => return Vec::new(),
            },
        };
        // Names are read live: a rename shows at once.
        self.index.find_targeting_sources(&name, &id, |e| {
            let slot = e.0 / 2;
            let props = if e.0 % 2 == 0 {
                let row = world.brushes.slot_row(slot);
                row.map(|r| &world.brushes.records[r])
            } else {
                world.things.slot_row(slot).map(|r| &world.things.props[r])
            };
            match props.and_then(|p| p.get("name")) {
                Some(v) if v.truthy() => py_str(v),
                _ => "unnamed".into(),
            }
        })
    }
}

/// `_PER_OBJECT_KEYS`: never copied to the rest of a selection.
pub const PER_OBJECT_KEYS: [&str; 10] = [
    "name",
    "id",
    "pos",
    "type",
    "brush_group",
    "_io_connections",
    "io_connections",
    "primary",
    "creation_index",
    "targetname",
];

/// The other LogicStates whose store has the name of `h`'s, and whether each
/// is persistent (`None`: it does not say). One of no name is alone.
pub fn same_store(
    world: &fio_world::World,
    h: fio_world::Handle,
) -> Vec<(fio_world::Handle, Option<bool>)> {
    let own = world.things.row(h).map(|r| &world.things.props[r]);
    let name = own.map(fio_logic::store::store_name_of).unwrap_or_default();
    let mut all = stores_called(world, &name);
    all.retain(|(o, _)| *o != h);
    all
}

fn stores_called(world: &fio_world::World, name: &str) -> Vec<(fio_world::Handle, Option<bool>)> {
    let states = world.things.of_kind(fio_world::Kind::LogicState);
    let of = states.filter(|_| !name.is_empty()).filter_map(|r| {
        let props = &world.things.props[r];
        let on = props.get("persistent").map(Value::truthy);
        (fio_logic::store::store_name_of(props) == name).then(|| (world.things.handle(r), on))
    });
    of.collect()
}

/// The LogicStates `these` are given the store name `name`: if any of that
/// name is persistent then, all are.
pub fn joins_store(
    world: &fio_world::World,
    these: &[fio_world::ObjectRef],
    name: &Value,
) -> Vec<fio_editor::Command> {
    let name = name.as_str().unwrap_or_default();
    let mut all = stores_called(world, name);
    for t in these {
        let fio_world::ObjectRef::Thing(h) = *t else {
            continue;
        };
        let props = world.things.row(h).map(|r| &world.things.props[r]);
        let on = props.and_then(|p| p.get("persistent")).map(Value::truthy);
        all.push((h, on));
    }
    if name.is_empty() || !all.iter().any(|(_, on)| *on == Some(true)) {
        return Vec::new();
    }
    let rest = all.into_iter().filter(|(_, on)| *on != Some(true));
    rest.map(|(thing, _)| fio_editor::Command::SetThingProperty {
        thing,
        key: "persistent".into(),
        value: Value::Bool(true),
    })
    .collect()
}

/// `_shared_edit_targets(key)`: the other selected objects an edit of `key`
/// on `primary` also goes to: brushes to brushes that have the key (a Glow
/// brush has `glow_off` unstored), things to things that have it; never a
/// per-object key, an `_` key or a brush's `is_*` toggle.
pub fn shared_targets(
    world: &fio_world::World,
    selection: &[fio_world::ObjectRef],
    primary: fio_world::ObjectRef,
    key: &str,
) -> Vec<fio_world::ObjectRef> {
    use fio_world::ObjectRef;
    if selection.len() < 2 || PER_OBJECT_KEYS.contains(&key) || key.starts_with('_') {
        return Vec::new();
    }
    let brush_has = |h| {
        world.brushes.row(h).is_some_and(|r| {
            let b = &world.brushes.records[r];
            b.contains_key(key)
                || (key == "glow_off" && b.get("shader").and_then(Value::as_str) == Some("Glow"))
        })
    };
    selection
        .iter()
        .copied()
        .filter(|&o| o != primary)
        .filter(|&o| match (primary, o) {
            (ObjectRef::Brush(_), ObjectRef::Brush(h)) => !key.starts_with("is_") && brush_has(h),
            (ObjectRef::Thing(_), ObjectRef::Thing(h)) => world
                .things
                .row(h)
                .is_some_and(|r| world.things.props[r].contains_key(key)),
            _ => false,
        })
        .collect()
}
