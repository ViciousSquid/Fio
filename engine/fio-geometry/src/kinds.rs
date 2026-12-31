//! Which brush kinds exclude each other (`engine/brush_kinds.py`), with the
//! small pieces of `engine.constants.is_water_brush`,
//! `engine.gravity_volumes`, `engine.physics.brush_body` and
//! `engine.actor_filters` it needs.

use fio_json::{Map, Value};

use crate::brush;
use crate::faces::{self, MaterialEdit};
use crate::py::{py_str, truthy};
use crate::tool_textures;

pub const GRAVITY_FLAG: &str = "is_gravity_volume";
pub const PHYSICS_FLAG: &str = "is_physics";
/// A section (Rust-only): a box round a part of the map, which is parked and
/// brought back as one (`fio_sim::sections`).
pub const SECTION_FLAG: &str = "is_section";
/// Whether a section is on when Play starts (on, when it does not say).
pub const SECTION_ON: &str = "section_on";
/// Whether a section is on only while a player is inside it.
pub const SECTION_AUTO: &str = "section_auto";
pub const GRAVITY_TEXTURE: &str = tool_textures::GRAVITY;
pub const VOLUME_TEXTURE: &str = tool_textures::TRIGGER;

pub const SHADER_KEYS: [&str; 32] = [
    "glass_color",
    "glass_opacity",
    "glass_distortion",
    "glass_refraction",
    "glass_roughness",
    "glass_fresnel",
    "glow_color",
    "glow_intensity",
    "glow_off",
    "emissive",
    "emissive_intensity",
    "emissive_radius",
    "water_tint",
    "water_opacity",
    "water_reflectivity",
    "water_wave_enabled",
    "water_wave_height",
    "water_wave_spread",
    "water_plane",
    "water_high_quality",
    "water_reflections",
    "water_distortion",
    "water_refraction",
    "water_roughness",
    "water_fresnel",
    "water_flow",
    "water_flow_speed",
    "water_caustics",
    "caustic_strength",
    "caustic_reach",
    "fog_color",
    "fog_density",
];
pub const COLOUR_KEYS: [&str; 2] = ["colour", "tint"];
const NO_SHADER: [&str; 5] = ["", "<None>", "None", "none", "<none>"];

pub const NOT_GRAVITY: &str =
    "A trigger, mover, door, prop_physics, water or fog brush cannot be a gravity volume";
pub const NOT_PHYSICS: &str =
    "A trigger, mover, door, water, fog or gravity volume brush cannot be a prop_physics";
pub const NOT_TRIGGER: &str =
    "A water, fog, prop_physics or gravity volume brush cannot be a trigger";
pub const NOT_MOVER: &str = "A prop_physics or gravity volume brush cannot be a mover or door";
pub const NOT_SHADER_VOLUME: &str = "A trigger or gravity volume cannot have a shader";
pub const NOT_WATER_FOG: &str =
    "A trigger, prop_physics or gravity volume brush cannot be water or fog";
pub const NOT_COLOUR: &str = "A trigger or gravity volume has no colour";
pub const NOT_LIGHT_VOLUME: &str =
    "A trigger, mover, door, prop_physics or gravity volume brush cannot be a light volume";
pub const NOT_CLIP: &str =
    "A clip or nodraw brush is always a plain solid brush: no behaviour, shader, colour or tint";
pub const NOT_SECTION: &str =
    "A trigger, mover, door, prop_physics, water, fog or gravity volume brush cannot be a section";
pub const NOT_IN_SECTION: &str =
    "A section is only a box round a part of the map: no other behaviour, shader or colour";
pub const NOT_CURVE: &str =
    "A curve is a surface: it cannot have a behaviour, or a shader other than Glass";
/// The one shader a curve may have (Rust only: curved glass).
pub const CURVE_SHADER: &str = "Glass";

pub const BEHAVIOUR_FLAGS: [&str; 6] = [
    "is_trigger",
    "is_mover",
    "is_door",
    PHYSICS_FLAG,
    GRAVITY_FLAG,
    SECTION_FLAG,
];
pub const TRIGGER_KEYS: [&str; 18] = [
    "trigger_type",
    "trigger_filters",
    "trigger_poll_interval",
    "trigger_activation",
    "trigger_action",
    "trigger_save",
    "use_label",
    "target_node",
    "show_aabb_bounds",
    "hurt",
    "hurt_amount",
    "trigger_deletes",
    "dolly_zoom",
    "dolly_strength",
    "dolly_max_fov",
    "dolly_ease_in",
    "dolly_return_time",
    "dolly_direction",
];
pub const MOVER_KEYS: [&str; 7] = [
    "speed",
    "distance",
    "direction",
    "path_target",
    "start_on",
    "rotate",
    "rot_axis",
];
pub const DOOR_KEYS: [&str; 13] = [
    "door_direction",
    "door_distance",
    "door_lip",
    "door_speed",
    "door_auto_open",
    "door_locked",
    "door_needs_key",
    "door_key_name",
    "door_link",
    "door_mode",
    "door_hinge",
    "door_swing_angle",
    "door_swing_side",
];
/// What each face showed before a trigger / gravity volume / section retextured it.
pub const STASH_KEY: &str = "plain_face_textures";
pub const CLIP_FILTERS_KEY: &str = "clip_filters";

/// `engine.gravity_volumes.DEFAULTS`, in order.
pub fn gravity_defaults() -> Vec<(&'static str, Value)> {
    vec![
        ("gravity_direction", Value::Str("down".into())),
        ("gravity_strength", Value::Float(1.0)),
        ("gravity_enabled", Value::Bool(true)),
        ("gravity_blend_time", Value::Float(0.5)),
        ("gravity_reorient", Value::Bool(true)),
        ("gravity_affects_player", Value::Bool(true)),
        ("gravity_affects_monsters", Value::Bool(true)),
        ("gravity_affects_physics", Value::Bool(true)),
    ]
}

/// The settings of a new section, in order.
pub fn section_defaults() -> [(&'static str, Value); 2] {
    [
        (SECTION_ON, Value::Bool(true)),
        (SECTION_AUTO, Value::Bool(false)),
    ]
}

/// `engine.physics.brush_body.DEFAULTS` keys.
pub const PHYSICS_KEYS: [&str; 10] = [
    "physics_density",
    "physics_collision",
    "physics_solid",
    "physics_gravity",
    "physics_friction",
    "physics_bounciness",
    "physics_linear_damping",
    "physics_angular_damping",
    "physics_rolls",
    "physics_topples",
];

/// The carry settings a physics brush shares with a prop_physics, same
/// names and meaning (`engine.prop_entity.PHYSICS_SETTING_DEFAULTS`'
/// `carry_*` and `drop_*`). Rust-only (owner, 2026-12-21): Python never
/// carries a brush.
pub const CARRY_KEYS: [&str; 6] = [
    "carry_enabled",
    "carry_reach",
    "carry_distance",
    "carry_offset",
    "drop_velocity",
    "drop_angular_velocity",
];

/// `brush_body.unmake`: a plain brush again, physics settings gone (its
/// carry settings with them).
pub fn unmake_physics(brush: &mut Map) {
    brush.remove(PHYSICS_FLAG);
    for k in PHYSICS_KEYS.iter().chain(&CARRY_KEYS) {
        brush.remove(k);
    }
}

// -- actor filters -------------------------------------------------------------

pub const PLAYER: &str = "player";
pub const PROPS: &str = "props";
pub const MONSTERS: &str = "monsters";
pub const ACTORS: [&str; 3] = [PLAYER, PROPS, MONSTERS];
pub const PASS_PLAYER: u32 = 1;
pub const PASS_PROPS: u32 = 2;
pub const PASS_MONSTERS: u32 = 4;
pub const PASS_SHOTS: u32 = 8;
pub const PASSES_KEY: &str = "_passes";

fn actor_alias(name: &str) -> Option<&'static str> {
    match name {
        "player" | "players" => Some(PLAYER),
        "props" | "prop" | "prop_physics" | "physics" | "physics_props" | "physics props" => {
            Some(PROPS)
        }
        "monsters" | "monster" => Some(MONSTERS),
        _ => None,
    }
}

/// `actor_filters.parse(value, default)`: the actors named, in [`ACTORS`] order.
pub fn parse_actors(value: Option<&Value>, default: &[&'static str]) -> Vec<&'static str> {
    let names: Vec<String> = match value {
        None | Some(Value::Null) => return default.to_vec(),
        Some(Value::Str(s)) => s
            .replace(',', " ")
            .split_whitespace()
            .map(String::from)
            .collect(),
        Some(Value::Array(a)) => a.iter().map(py_str).collect(),
        Some(_) => return default.to_vec(),
    };
    let found: Vec<&'static str> = names
        .iter()
        .filter_map(|n| actor_alias(&n.trim().to_lowercase()))
        .collect();
    ACTORS
        .iter()
        .copied()
        .filter(|a| found.contains(a))
        .collect()
}

// -- predicates -------------------------------------------------------------------

/// `"water" in s.lower()`, with no lower-case copy made: no letter outside
/// ASCII has one of these five for its lower case.
fn says_water(s: &str) -> bool {
    s.as_bytes()
        .windows(5)
        .any(|w| w.eq_ignore_ascii_case(b"water"))
}

/// `constants.is_water_brush(brush)`.
pub fn is_water_brush(brush: &Map) -> bool {
    if truthy(brush, "is_water") {
        return true;
    }
    if brush.get("shader").and_then(Value::as_str) == Some("Water") {
        return true;
    }
    let names_water = |v: &Value| v.as_str().is_some_and(says_water);
    if let Some(Value::Object(g)) = brush.get("geometry") {
        if g.get("planes").is_some_and(Value::truthy) {
            if let Some(Value::Array(planes)) = g.get("planes") {
                return planes
                    .iter()
                    .any(|p| p.get("texture").is_some_and(names_water));
            }
            return false;
        }
    }
    if let Some(Value::Object(t)) = brush.get("textures") {
        return t.values().any(names_water);
    }
    false
}

pub fn has_shader(brush: &Map) -> bool {
    match brush.get("shader") {
        None | Some(Value::Null) => false,
        Some(Value::Str(s)) => !NO_SHADER.contains(&s.as_str()),
        Some(_) => true,
    }
}

fn shader_is(brush: &Map, name: &str) -> bool {
    brush.get("shader").and_then(Value::as_str) == Some(name)
}

pub fn is_fog(brush: &Map) -> bool {
    truthy(brush, "is_fog") || shader_is(brush, "Fog")
}
pub fn is_water_or_fog(brush: &Map) -> bool {
    is_fog(brush) || is_water_brush(brush)
}
pub fn is_gravity_volume(brush: &Map) -> bool {
    truthy(brush, GRAVITY_FLAG)
}
pub fn is_section(brush: &Map) -> bool {
    truthy(brush, SECTION_FLAG)
}
/// Whether the section `brush` is on when Play starts.
pub fn section_on(brush: &Map) -> bool {
    brush.get(SECTION_ON).is_none_or(Value::truthy)
}
/// Whether the section `brush` is on only while a player is inside.
pub fn section_auto(brush: &Map) -> bool {
    truthy(brush, SECTION_AUTO)
}
pub fn is_physics(brush: &Map) -> bool {
    truthy(brush, PHYSICS_FLAG)
}
fn mover_or_door(brush: &Map) -> bool {
    truthy(brush, "is_mover") || truthy(brush, "is_door")
}
fn is_curve(brush: &Map) -> bool {
    brush::is_curve(brush)
}
fn no_shader(shader: Option<&str>) -> bool {
    shader.map_or(true, |s| NO_SHADER.contains(&s))
}

/// `solid_tool_kind(brush)`.
pub fn solid_tool_kind(brush: &Map) -> Option<&'static str> {
    faces::solid_tool_kind(brush)
}
/// `is_clip(brush)`: a clip or nodraw brush.
pub fn is_clip(brush: &Map) -> bool {
    solid_tool_kind(brush).is_some()
}

/// `has_behaviour(brush)`.
pub fn has_behaviour(brush: &Map) -> bool {
    BEHAVIOUR_FLAGS.iter().any(|f| truthy(brush, f))
}

/// What a brush may become (`refusal`'s *kind*).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind<'a> {
    Gravity,
    Section,
    Physics,
    Trigger,
    Mover,
    LightVolume,
    /// A shader by name (`None` / `"<None>"` and friends: no shader).
    Shader(Option<&'a str>),
    Colour,
}

/// `refusal(brush, kind, shader)`: why `brush` may not become `kind`.
pub fn refusal(brush: &Map, kind: Kind<'_>) -> Option<&'static str> {
    if is_curve(brush) {
        return match kind {
            Kind::Colour => None,
            Kind::Shader(s) if no_shader(s) || s == Some(CURVE_SHADER) => None,
            _ => Some(NOT_CURVE),
        };
    }
    if is_clip(brush) {
        return match kind {
            Kind::Shader(s) if no_shader(s) => None,
            _ => Some(NOT_CLIP),
        };
    }
    if is_section(brush) {
        return match kind {
            Kind::Section => None,
            Kind::Shader(s) if no_shader(s) => None,
            _ => Some(NOT_IN_SECTION),
        };
    }
    match kind {
        Kind::Section => (has_behaviour(brush) || is_water_or_fog(brush)).then_some(NOT_SECTION),
        Kind::LightVolume => has_behaviour(brush).then_some(NOT_LIGHT_VOLUME),
        Kind::Gravity => (truthy(brush, "is_trigger")
            || mover_or_door(brush)
            || is_physics(brush)
            || is_water_or_fog(brush))
        .then_some(NOT_GRAVITY),
        Kind::Physics => (truthy(brush, "is_trigger")
            || mover_or_door(brush)
            || is_gravity_volume(brush)
            || is_water_or_fog(brush))
        .then_some(NOT_PHYSICS),
        Kind::Trigger => (is_water_or_fog(brush) || is_physics(brush) || is_gravity_volume(brush))
            .then_some(NOT_TRIGGER),
        Kind::Mover => (is_physics(brush) || is_gravity_volume(brush)).then_some(NOT_MOVER),
        Kind::Shader(s) => {
            if no_shader(s) {
                None
            } else if truthy(brush, "is_trigger") || is_gravity_volume(brush) {
                Some(NOT_SHADER_VOLUME)
            } else if matches!(s, Some("Water") | Some("Fog")) && is_physics(brush) {
                Some(NOT_WATER_FOG)
            } else {
                None
            }
        }
        Kind::Colour => {
            (truthy(brush, "is_trigger") || is_gravity_volume(brush)).then_some(NOT_COLOUR)
        }
    }
}

/// `clip_blocks(brush)`: the actors a clip brush is solid to.
pub fn clip_blocks(brush: &Map) -> Vec<&'static str> {
    parse_actors(brush.get(CLIP_FILTERS_KEY), &ACTORS)
}

/// `blocks(brush, actor)`.
pub fn blocks(brush: &Map, actor: &str) -> bool {
    if !brush.contains_key(CLIP_FILTERS_KEY) {
        return true;
    }
    !faces::is_clip(brush) || clip_blocks(brush).contains(&actor)
}

/// `passes_mask(brush)`: what goes through a clip brush, as PASS_* bits.
pub fn passes_mask(brush: &Map) -> u32 {
    if !faces::is_clip(brush) {
        return 0;
    }
    let blocked = clip_blocks(brush);
    let mut mask = PASS_SHOTS;
    for (actor, bit) in [
        (PLAYER, PASS_PLAYER),
        (PROPS, PASS_PROPS),
        (MONSTERS, PASS_MONSTERS),
    ] {
        if !blocked.contains(&actor) {
            mask |= bit;
        }
    }
    mask
}

/// `mark_passes(brush)`: write `_passes` (none when 0); returns it.
pub fn mark_passes(brush: &mut Map) -> u32 {
    let mask = passes_mask(brush);
    if mask != 0 {
        brush.insert(PASSES_KEY, Value::Int(mask as i64));
    } else {
        brush.remove(PASSES_KEY);
    }
    mask
}

fn shader_word(brush: &Map) -> String {
    format!(
        "shader {}",
        py_str(brush.get("shader").unwrap_or(&Value::Null))
    )
}

fn behaviour_words(brush: &Map) -> Vec<String> {
    [
        ("is_trigger", "trigger"),
        ("is_mover", "mover"),
        ("is_door", "door"),
        (PHYSICS_FLAG, "prop_physics"),
        (GRAVITY_FLAG, "gravity volume"),
        (SECTION_FLAG, "section"),
    ]
    .iter()
    .filter(|(k, _)| truthy(brush, k))
    .map(|(_, w)| w.to_string())
    .collect()
}

fn look_words(brush: &Map, found: &mut Vec<String>) {
    if is_fog(brush) {
        found.push("fog".into());
    }
    if truthy(brush, "is_water") {
        found.push("water".into());
    }
    if has_shader(brush) && !shader_is(brush, "Water") && !shader_is(brush, "Fog") {
        found.push(shader_word(brush));
    } else if shader_is(brush, "Water") {
        found.push("water".into());
    }
}

/// What a clip or nodraw brush holds that it cannot be. Its colour is not
/// among them unless `colour`: nothing shows it, and it is the brush's look
/// again once a face is given a texture.
fn clip_conflicts(brush: &Map, colour: bool) -> Vec<String> {
    let mut found = behaviour_words(brush);
    look_words(brush, &mut found);
    if colour
        && COLOUR_KEYS
            .iter()
            .any(|k| brush.get(k).is_some_and(|v| !v.is_null()))
    {
        found.push("colour".into());
    }
    if brush.get("operation").and_then(Value::as_str) == Some("subtract") {
        found.push("subtract".into());
    }
    found
}

fn curve_conflicts(brush: &Map) -> Vec<String> {
    let mut found = behaviour_words(brush);
    look_words(brush, &mut found);
    // (Glass alone is a curve's to have: Python's curves had no shader.)
    if shader_is(brush, CURVE_SHADER) {
        let glass = shader_word(brush);
        found.retain(|w| *w != glass);
    }
    if brush.get("operation").and_then(Value::as_str) == Some("subtract") {
        found.push("subtract".into());
    }
    found
}

fn strip_kinds(brush: &mut Map) {
    for key in BEHAVIOUR_FLAGS
        .iter()
        .chain(&TRIGGER_KEYS)
        .chain(&MOVER_KEYS)
        .chain(&DOOR_KEYS)
    {
        if *key == PHYSICS_FLAG && truthy(brush, PHYSICS_FLAG) {
            unmake_physics(brush);
        }
        brush.remove(key);
    }
    for (k, _) in gravity_defaults().into_iter().chain(section_defaults()) {
        brush.remove(k);
    }
    brush.remove(STASH_KEY);
}

fn subtract_to_add(brush: &mut Map) {
    if brush.get("operation").and_then(Value::as_str) == Some("subtract") {
        brush.insert("operation", Value::Str("add".into()));
    }
}

/// `make_clip(brush)`: a clip/nodraw brush made a plain solid brush, for the
/// commands that make it one: its colour and glow settings go too. (A map
/// that is opened keeps them: [`sanitise`].)
pub fn make_clip(brush: &mut Map) -> Vec<String> {
    let found = clip_conflicts(brush, true);
    if found.is_empty() {
        return found;
    }
    strip_kinds(brush);
    clear_shader(brush);
    clear_colour(brush);
    subtract_to_add(brush);
    found
}

/// A clip/nodraw brush of a map that is opened: what it cannot be goes, its
/// colour stays, and so do the settings of a shader it does not have. (Rust
/// only: Python drops those as well, so that opening and saving a map lost
/// the colour of every brush with nodraw on all its faces.)
fn mend_clip(brush: &mut Map) -> Vec<String> {
    let found = clip_conflicts(brush, false);
    if found.is_empty() {
        return found;
    }
    let mut looks = Vec::new();
    look_words(brush, &mut looks);
    strip_kinds(brush);
    if !looks.is_empty() {
        clear_shader(brush);
    }
    subtract_to_add(brush);
    found
}

/// `strip_from_curve(brush)`: what a curve cannot be removed (colour stays).
pub fn strip_from_curve(brush: &mut Map) -> Vec<String> {
    let found = curve_conflicts(brush);
    if found.is_empty() {
        return found;
    }
    strip_kinds(brush);
    if !shader_is(brush, CURVE_SHADER) {
        clear_shader(brush);
    }
    subtract_to_add(brush);
    found
}

/// `conflicts(brush)`: the kinds the brush holds that its main kind excludes.
pub fn conflicts(brush: &Map) -> Vec<String> {
    if is_curve(brush) {
        return curve_conflicts(brush);
    }
    if is_clip(brush) {
        return clip_conflicts(brush, false);
    }
    let mut found: Vec<String> = Vec::new();
    let shader_other = has_shader(brush) && !shader_is(brush, "Water") && !shader_is(brush, "Fog");
    let has_colour_key = COLOUR_KEYS.iter().any(|k| brush.contains_key(k));
    if is_section(brush) {
        found = behaviour_words(brush);
        found.retain(|w| w != "section");
        look_words(brush, &mut found);
        if is_water_brush(brush) && !found.iter().any(|w| w == "water") {
            found.push("water".into());
        }
        if has_colour_key {
            found.push("colour".into());
        }
    } else if is_gravity_volume(brush) {
        for (k, w) in [
            ("is_trigger", "trigger"),
            ("is_mover", "mover"),
            ("is_door", "door"),
            (PHYSICS_FLAG, "prop_physics"),
        ] {
            if truthy(brush, k) {
                found.push(w.into());
            }
        }
        if is_water_brush(brush) {
            found.push("water".into());
        }
        if is_fog(brush) {
            found.push("fog".into());
        }
        if shader_other {
            found.push(shader_word(brush));
        }
        if has_colour_key {
            found.push("colour".into());
        }
    } else if is_physics(brush) {
        for (k, w) in [
            ("is_trigger", "trigger"),
            ("is_mover", "mover"),
            ("is_door", "door"),
        ] {
            if truthy(brush, k) {
                found.push(w.into());
            }
        }
        if is_water_brush(brush) {
            found.push("water".into());
        }
        if is_fog(brush) {
            found.push("fog".into());
        }
    } else if truthy(brush, "is_trigger") {
        if is_water_brush(brush) {
            found.push("water".into());
        }
        if is_fog(brush) {
            found.push("fog".into());
        }
        if shader_other {
            found.push(shader_word(brush));
        }
        if has_colour_key {
            found.push("colour".into());
        }
    }
    found
}

/// `clear_shader(brush)` (and Rust Fio's own fog keys).
pub fn clear_shader(brush: &mut Map) {
    for k in ["shader", "is_fog", "is_water", "fog_style", "fog_distance"]
        .iter()
        .chain(&SHADER_KEYS)
    {
        brush.remove(k);
    }
}

/// `clear_colour(brush)`.
pub fn clear_colour(brush: &mut Map) {
    for k in COLOUR_KEYS {
        brush.remove(k);
    }
}

fn dewater_faces(brush: &mut Map) {
    let water = |t: Option<&Value>| {
        t.and_then(Value::as_str)
            .is_some_and(|s| s.to_lowercase().contains("water"))
    };
    if faces::has_geometry(brush) {
        let planes = brush::planes_of(brush);
        for (index, p) in planes.iter().enumerate() {
            if water(p.get("texture")) {
                faces::set_face_material(
                    brush,
                    &format!("#{index}"),
                    &MaterialEdit::default().texture(VOLUME_TEXTURE),
                );
            }
        }
        return;
    }
    for face in faces::face_keys(brush) {
        if faces::face_record(brush, &face)
            .texture
            .as_deref()
            .is_some_and(|s| s.to_lowercase().contains("water"))
        {
            faces::set_face_material(
                brush,
                &face,
                &MaterialEdit::default().texture(VOLUME_TEXTURE),
            );
        }
    }
}

/// `clear_for_volume(brush)`: shader, water, fog, colour and tint go.
pub fn clear_for_volume(brush: &mut Map) {
    clear_shader(brush);
    clear_colour(brush);
    if is_water_brush(brush) {
        dewater_faces(brush);
    }
}

/// `sanitise(brush)`: mend kinds that exclude each other; returns what was
/// dropped (empty and untouched when the brush was fine).
pub fn sanitise(brush: &mut Map) -> Vec<String> {
    if is_curve(brush) {
        return strip_from_curve(brush);
    }
    if is_clip(brush) {
        return mend_clip(brush);
    }
    let main = [SECTION_FLAG, GRAVITY_FLAG, PHYSICS_FLAG, "is_trigger"];
    if !main.iter().any(|k| truthy(brush, k)) {
        return Vec::new();
    }
    let dropped = conflicts(brush);
    if dropped.is_empty() {
        return dropped;
    }
    if is_section(brush) {
        strip_for_section(brush);
    } else if is_gravity_volume(brush) {
        for k in ["is_trigger", "is_mover", "is_door"] {
            brush.remove(k);
        }
        if truthy(brush, PHYSICS_FLAG) {
            unmake_physics(brush);
        }
        clear_for_volume(brush);
    } else if is_physics(brush) {
        for k in ["is_trigger", "is_mover", "is_door"] {
            brush.remove(k);
        }
        if shader_is(brush, "Water") || shader_is(brush, "Fog") {
            clear_shader(brush);
        }
        brush.remove("is_fog");
        brush.remove("is_water");
        if is_water_brush(brush) {
            unmake_physics(brush);
        }
    } else {
        clear_for_volume(brush);
    }
    dropped
}

/// `playable(brush)`.
pub fn playable(brush: &Map) -> bool {
    if is_curve(brush) {
        return curve_conflicts(brush).is_empty();
    }
    if is_clip(brush) {
        return !has_behaviour(brush);
    }
    if truthy(brush, GRAVITY_FLAG) {
        return !(truthy(brush, "is_trigger")
            || mover_or_door(brush)
            || truthy(brush, PHYSICS_FLAG)
            || is_water_or_fog(brush));
    }
    if truthy(brush, PHYSICS_FLAG) {
        return !(truthy(brush, "is_trigger") || mover_or_door(brush) || is_water_or_fog(brush));
    }
    true
}

/// `make_gravity_volume(brush)`.
pub fn make_gravity_volume(brush: &mut Map) {
    stash_face_textures(brush);
    brush.insert(GRAVITY_FLAG, Value::Bool(true));
    for (k, v) in gravity_defaults() {
        if !brush.contains_key(k) {
            brush.insert(k, v);
        }
    }
    for k in ["is_trigger", "is_mover", "is_door"] {
        brush.remove(k);
    }
    if truthy(brush, PHYSICS_FLAG) {
        unmake_physics(brush);
    }
    clear_for_volume(brush);
    for face in faces::face_keys(brush) {
        faces::set_face_material(
            brush,
            &face,
            &MaterialEdit::default().texture(GRAVITY_TEXTURE),
        );
    }
}

/// `unmake_gravity_volume(brush)`.
pub fn unmake_gravity_volume(brush: &mut Map) {
    brush.remove(GRAVITY_FLAG);
    for (k, _) in gravity_defaults() {
        brush.remove(k);
    }
    settle_face_textures(brush);
}

/// What a section cannot be, gone from `brush`.
fn strip_for_section(brush: &mut Map) {
    for k in ["is_trigger", "is_mover", "is_door", GRAVITY_FLAG] {
        brush.remove(k);
    }
    if truthy(brush, PHYSICS_FLAG) {
        unmake_physics(brush);
    }
    clear_for_volume(brush);
}

/// Make `brush` a section: a box round a part of the map, on when Play
/// starts and not automatic. Its faces show the trigger tool texture.
pub fn make_section(brush: &mut Map) {
    stash_face_textures(brush);
    brush.insert(SECTION_FLAG, Value::Bool(true));
    for (k, v) in section_defaults() {
        if !brush.contains_key(k) {
            brush.insert(k, v);
        }
    }
    strip_for_section(brush);
    subtract_to_add(brush);
    for face in faces::face_keys(brush) {
        faces::set_face_material(
            brush,
            &face,
            &MaterialEdit::default().texture(VOLUME_TEXTURE),
        );
    }
}

/// A plain brush again, its faces as they were.
pub fn unmake_section(brush: &mut Map) {
    brush.remove(SECTION_FLAG);
    for (k, _) in section_defaults() {
        brush.remove(k);
    }
    settle_face_textures(brush);
}

/// `stash_face_textures(brush)`.
pub fn stash_face_textures(brush: &mut Map) {
    if matches!(brush.get(STASH_KEY), Some(Value::Object(_))) {
        return;
    }
    let mut stash = Map::new();
    for key in faces::face_keys(brush) {
        let t = faces::face_record(brush, &key).texture;
        stash.insert(key, t.map(Value::Str).unwrap_or(Value::Null));
    }
    brush.insert(STASH_KEY, Value::Object(stash));
}

/// `settle_face_textures(brush)`.
pub fn settle_face_textures(brush: &mut Map) {
    if truthy(brush, "is_trigger") || truthy(brush, GRAVITY_FLAG) || is_section(brush) {
        return;
    }
    let stash = match brush.remove(STASH_KEY) {
        Some(Value::Object(m)) => m,
        _ => Map::new(),
    };
    for key in faces::face_keys(brush) {
        let current = faces::face_record(brush, &key).texture;
        if let Some(stashed) = stash.get(&key) {
            let cur_v = current.clone().map(Value::Str).unwrap_or(Value::Null);
            if &cur_v != stashed {
                faces::set_face_material(
                    brush,
                    &key,
                    &MaterialEdit {
                        texture: Some(stashed.clone()),
                        ..Default::default()
                    },
                );
            }
        } else if matches!(
            current.as_deref(),
            Some(VOLUME_TEXTURE) | Some(GRAVITY_TEXTURE)
        ) {
            faces::set_face_material(
                brush,
                &key,
                &MaterialEdit::default().texture(faces::DEFAULT_TEXTURE),
            );
        }
    }
}

/// `make_trigger(brush)`.
pub fn make_trigger(brush: &mut Map) {
    stash_face_textures(brush);
    brush.insert("is_trigger", Value::Bool(true));
    clear_shader(brush);
    clear_colour(brush);
    for (k, v) in [
        ("trigger_type", Value::Str("Once".into())),
        (
            "trigger_filters",
            Value::Array(vec![Value::Str("player".into())]),
        ),
        ("trigger_poll_interval", Value::Float(1.0)),
    ] {
        if !brush.contains_key(k) {
            brush.insert(k, v);
        }
    }
    for face in faces::face_keys(brush) {
        faces::set_face_material(
            brush,
            &face,
            &MaterialEdit::default().texture(VOLUME_TEXTURE),
        );
    }
}

/// `unmake_trigger(brush)`.
pub fn unmake_trigger(brush: &mut Map) {
    brush.remove("is_trigger");
    for k in TRIGGER_KEYS {
        brush.remove(k);
    }
    settle_face_textures(brush);
}

/// `unmake_mover(brush)`.
pub fn unmake_mover(brush: &mut Map) {
    brush.remove("is_mover");
    for k in MOVER_KEYS {
        brush.remove(k);
    }
}

/// `unmake_door(brush)`.
pub fn unmake_door(brush: &mut Map) {
    brush.remove("is_door");
    for k in DOOR_KEYS {
        brush.remove(k);
    }
}
