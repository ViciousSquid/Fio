//! The core entity classes of `editor/things.py`, each `__init__` ported
//! statement by statement (insertion order is the saved key order).

use crate::class::{Ctor, EntityClass};
use crate::pyval::py_str;
use fio_json::{Map, Value};
use fio_logic::values::{load_state_map, load_store};

pub const UNRESOLVED: &str = "UnresolvedThing";
/// `UnresolvedThing.map_type`: a token no map can contain.
pub const UNRESOLVED_TOKEN: &str = "\0unresolved";

/// `engine.constants`.
pub const SHADOW_SOFTNESS_DEFAULT: f64 = 1.25;
pub const SHADOW_BIAS_DEFAULT: f64 = 1.0;
/// `engine.monster_constants`.
pub const MONSTER_TYPES: [&str; 2] = ["human", "flying"];
pub const MONSTER_VARIANTS: [&str; 1] = ["variant1"]; // (a flying one is blue)
/// Rust only (owner): a human Python does not have, in a hazmat suit. Not
/// among those a spawner draws at random, which are Python's.
pub const HUMAN_LOOKS: [&str; 1] = ["hazmat"];
/// Rust only (owner): what a human monster can wear on his head: the choice,
/// and the folder of its pictures. `variant1` is the soldier's helmet,
/// `variant2` the hazmat suit's hood in the colour of what he wears.
pub const HELMETS: [(&str, &str); 3] = [
    ("<None>", "helmet_none"),
    ("variant1", "helmet_variant1"),
    ("variant2", "helmet_variant2"),
];
/// The helmets a human variant can wear, the one it comes with first; none
/// for a variant that is not Fio's own (no other head is drawn for it).
pub fn helmets_of(variant: &str) -> &'static [&'static str] {
    match variant {
        "" | "<None>" => &["variant1", "<None>", "variant2"],
        // (His hood is part of his suit: owner.)
        "hazmat" => &["variant2"],
        "variant1" => &["<None>", "variant1", "variant2"],
        _ => &[],
    }
}
/// Rust only (owner): a flying monster that is a winged eye, always turned to
/// who looks at it, its wings beating: the folder of its pictures.
pub const ANGEL: &str = "angel";
/// The colour of a flying `variant1` of old maps, which is any flyer in blue.
pub const BLUE_SKIN: [i64; 3] = [33, 61, 255];

/// How large a `variant` of a type is drawn, until it is given a size.
pub fn monster_size(t: &str, variant: &str) -> (i64, i64) {
    match (t, variant) {
        ("flying", ANGEL) => (192, 132),
        _ => monster_sprite_size(t),
    }
}

pub fn monster_sprite_size(t: &str) -> (i64, i64) {
    match t {
        "human" => (128, 192),
        "flying" => (160, 160),
        _ => (128, 128),
    }
}

/// `ENTITY_TYPES` keys in Python's order (Effect registers at the end of
/// things.py, Prop and prop_physics when engine.prop_entity loads).
pub const ENTITY_TYPES: [&str; 21] = [
    "PlayerStart",
    "Light",
    "LightVolume",
    "Speaker",
    "ReflectionProbe",
    "Decal",
    "Monster",
    "LogicRelay",
    "LogicGate",
    "LogicTimer",
    "LogicCommand",
    "LevelChanger",
    "PathNode",
    "LogicCamera",
    "LogicSpawner",
    "Shake",
    "Portal",
    "LogicState",
    "Effect",
    "Prop",
    "prop_physics",
];

/// `ENTITY_CATEGORIES`.
pub const ENTITY_CATEGORIES: [(&str, &[&str]); 4] = [
    (
        "Gameplay",
        &[
            "PlayerStart",
            "Monster",
            "Prop",
            "prop_physics",
            "LevelChanger",
        ],
    ),
    (
        "Environment",
        &[
            "Light",
            "LightVolume",
            "Effect",
            "Speaker",
            "ReflectionProbe",
            "Portal",
            "Decal",
            "Shake",
        ],
    ),
    (
        "Logic",
        &[
            "LogicRelay",
            "LogicGate",
            "LogicTimer",
            "LogicCommand",
            "LogicCamera",
            "LogicSpawner",
            "LogicState",
        ],
    ),
    ("AI", &["PathNode"]),
];

pub(crate) fn f(x: f64) -> Value {
    Value::Float(x)
}
pub(crate) fn i(x: i64) -> Value {
    Value::Int(x)
}
pub(crate) fn s(x: &str) -> Value {
    Value::Str(x.into())
}
pub(crate) fn b(x: bool) -> Value {
    Value::Bool(x)
}
pub(crate) fn fv(xs: &[f64]) -> Value {
    Value::Array(xs.iter().map(|x| f(*x)).collect())
}
pub(crate) fn iv(xs: &[i64]) -> Value {
    Value::Array(xs.iter().map(|x| i(*x)).collect())
}

/// The entity that switches world streaming on for a map, and the type
/// Python saves it under (its plugin class `BigWorldSettings`).
pub const STREAMING_SWITCH: &str = "BigWorld";
pub const STREAMING_SWITCH_TOKEN: &str = "bigworld";
pub const LEGACY_STREAMING_SWITCH_TOKEN: &str = "bigworldsettings";
/// The palette category it is placed from (the plugin's `category`).
pub const STREAMING_CATEGORY: &str = "Big World";

/// `BigWorld`: the map's streaming switch and configuration.
///
/// Python ships this as a plugin class, `plugins/bigworld/entities.py::
/// BigWorldSettings` (fields: `plugins/bigworld/config.py::FIELDS`, in
/// order, then the sprite). Here streaming is a core system, so the class
/// is core, and it is named for what it is. **This is the one deliberate
/// difference from Python's serialised form**: a record saved as
/// `"type": "bigworldsettings"` loads as this class and its type is
/// migrated to `"bigworld"` ([`Registry::from_dict`]); it is saved as
/// `"bigworld"`. Fields, defaults and their order are Python's.
///
/// [`Registry::from_dict`]: crate::class::Registry::from_dict
pub fn streaming_switch_class() -> EntityClass {
    let defaults: Map = [
        // plugins.bigworld.config.FIELDS
        ("enabled", b(true)),
        ("editor_streaming", b(true)),
        ("activation_radius", f(2048.0)),
        ("deactivation_radius", f(2304.0)),
        ("sim_near_radius", f(1024.0)),
        ("show_cell_debug", b(false)),
        ("terrain_fill", b(false)),
        ("terrain_infinite", b(false)),
        ("terrain_stream_radius", f(0.0)),
        ("terrain_stream", b(false)),
        ("disk_streaming", b(false)),
        ("render_mode", s("billboard")),
        ("sprite_path", s("assets/sprites/bigworldsettings.png")),
        ("sprite_size", fv(&[64.0, 64.0])),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v))
    .collect();
    let mut c = EntityClass::declarative(STREAMING_SWITCH, "Thing", None, defaults)
        .placeable(Some(STREAMING_CATEGORY));
    // setdefault("type", TYPE): a no-op after Thing's own default.
    c.declared = {
        let mut d = Map::new();
        d.insert("type", s(STREAMING_SWITCH_TOKEN));
        for (k, v) in c.declared.iter() {
            d.insert(k.clone(), v.clone());
        }
        d
    };
    c
}

/// Every core class in `find_subclasses(Thing)` order.
pub(crate) fn core_classes() -> Vec<EntityClass> {
    let t = "Thing";
    let mut v = vec![
        EntityClass::new("PlayerStart", t, player_start_init),
        EntityClass::new(UNRESOLVED, t, unresolved_init).map_type(UNRESOLVED_TOKEN),
        EntityClass::new("Light", t, light_init),
        EntityClass::new("LightVolume", t, light_volume_init),
        EntityClass::new("Speaker", t, speaker_init),
        EntityClass::new("ReflectionProbe", t, reflection_probe_init),
        EntityClass::new("Decal", t, decal_init),
        EntityClass::new("Monster", t, monster_init),
        EntityClass::new("Trigger", t, trigger_init),
        EntityClass::new("LogicRelay", t, logic_relay_init),
        EntityClass::new("LogicGate", t, logic_gate_init),
        EntityClass::new("LogicTimer", t, logic_timer_init),
        EntityClass::new("LogicCommand", t, logic_command_init),
        EntityClass::new("LevelChanger", t, level_changer_init),
        EntityClass::new("PathNode", t, path_node_init),
        EntityClass::new("LogicCamera", t, logic_camera_init),
        EntityClass::new("LogicSpawner", t, logic_spawner_init),
        EntityClass::new("Shake", t, shake_init),
        EntityClass::new("Portal", t, portal_init),
        EntityClass::new("LogicState", t, logic_state_init).map_type("logicstate"),
        EntityClass::new("Effect", t, crate::effect::effect_init),
        EntityClass::new("Prop", t, crate::prop::prop_init),
        EntityClass::new("prop_physics", "Prop", crate::prop::prop_physics_init)
            .map_type("propphysics"),
    ];
    for c in v.iter_mut() {
        match c.name.as_str() {
            UNRESOLVED => {
                c.to_dict = Some(crate::thing::unresolved_to_dict);
                c.after_duplicate = Some(crate::thing::unresolved_after_duplicate);
            }
            "LogicState" => c.to_dict = Some(crate::thing::logic_state_to_dict),
            "Effect" => c.after_duplicate = Some(crate::effect::effect_after_duplicate),
            "Prop" => c.adopt = Some(crate::prop::prop_adopt),
            _ => {}
        }
        if ENTITY_TYPES.contains(&c.name.as_str()) {
            c.placeable = true;
        }
    }
    v
}

/// `Thing.__init__`.
pub fn thing_init(c: &mut Ctor<'_>) {
    let lower = c.class.class.name.to_lowercase();
    c.setdefault("type", Value::Str(lower));
    c.setdefault("io_enabled", b(true));
    if !c.get("name").is_some_and(Value::truthy) {
        let class_name = c.class.class.name.clone();
        let name = c.cx.namer.next_name(&class_name);
        c.set("name", Value::Str(name));
    }
    if !c.has("id") {
        let id = c.cx.ids.new_id();
        c.set("id", Value::Str(id));
    }
    c.setdefault("_io_connections", Value::Array(vec![]));
}

fn player_start_init(c: &mut Ctor<'_>) {
    c.super_init();
    c.setdefault("type", s("playerstart"));
    c.setdefault("angle", f(0.0));
    c.setdefault("primary", b(false));
}

/// `UnresolvedThing.__init__(record, pos, properties)`.
fn unresolved_init(c: &mut Ctor<'_>) {
    let record = c.unresolved_record.take().unwrap_or_default();
    let mut props = record
        .get("properties")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    for (k, v) in std::mem::take(&mut c.props).into_entries() {
        props.insert(k, v);
    }
    c.props = props;
    // list(record.get('pos') or pos or [0, 0, 0])
    let source = record
        .get("pos")
        .filter(|v| v.truthy())
        .cloned()
        .or_else(|| Some(c.pos.clone()).filter(|v| v.truthy()))
        .unwrap_or_else(|| iv(&[0, 0, 0]));
    c.pos = match source {
        Value::Str(st) => Value::Array(st.chars().map(|ch| Value::Str(ch.to_string())).collect()),
        Value::Object(m) => Value::Array(m.keys().map(|k| Value::Str(k.to_string())).collect()),
        other => other, // a list; a scalar is refused by the caller
    };
    c.super_init();
    let ty = record
        .get("type")
        .filter(|v| v.truthy())
        .cloned()
        .or_else(|| c.get("type").cloned())
        .unwrap_or(Value::Null);
    c.set("type", ty);
    c.unresolved_record = Some(record);
}

fn light_init(c: &mut Ctor<'_>) {
    c.super_init();
    c.setdefault("type", s("light"));
    c.setdefault("colour", iv(&[255, 255, 255]));
    c.setdefault("intensity", f(1.0));
    c.setdefault("radius", f(512.0));
    c.setdefault("state", s("on"));
    c.setdefault("show_radius", b(false));
    c.setdefault("casts_shadows", b(false));
    c.setdefault("shadow_map_size", i(0));
    c.setdefault("shadow_softness", f(SHADOW_SOFTNESS_DEFAULT));
    c.setdefault("shadow_bias", f(SHADOW_BIAS_DEFAULT));
    c.setdefault("cookie_enabled", b(false));
    c.setdefault("cookie_texture", s(""));
    c.setdefault("cookie_shadow_floor", f(0.15));
    c.setdefault("parent_mover", s(""));
    c.setdefault("parent_offset", fv(&[0.0, 0.0, 0.0]));
    // engine.light_paths.LIGHT_PATH_DEFAULTS
    c.setdefault("path_target", s(""));
    c.setdefault("path_speed", f(64.0));
    c.setdefault("path_start_on", b(true));
}

fn light_volume_init(c: &mut Ctor<'_>) {
    c.super_init();
    c.set("type", s("light_volume"));
    c.setdefault("colour", iv(&[255, 255, 255]));
    c.setdefault("intensity", f(1.0));
    c.setdefault("state", s("on"));
    c.setdefault("volume_size", fv(&[256.0, 256.0, 256.0]));
    c.setdefault("source_offset", fv(&[0.0, 0.0, 0.0]));
    c.setdefault("falloff", s("round"));
    c.setdefault("casts_shadows", b(false));
    c.setdefault("shadow_map_size", i(0));
    c.setdefault("shadow_softness", f(SHADOW_SOFTNESS_DEFAULT));
    c.setdefault("shadow_bias", f(SHADOW_BIAS_DEFAULT));
}

fn speaker_init(c: &mut Ctor<'_>) {
    c.super_init();
    c.setdefault("type", s("speaker"));
    c.setdefault("sound_file", s(""));
    c.setdefault("radius", f(512.0));
    c.setdefault("global", b(false));
    c.setdefault("show_radius", b(false));
    c.setdefault("volume", f(1.0));
    c.setdefault("looping", b(false));
    c.setdefault("play_on_start", b(false));
    c.setdefault("state", s("off"));
}

fn reflection_probe_init(c: &mut Ctor<'_>) {
    c.super_init();
    // A no-op after Thing's `reflectionprobe`, as in the Python.
    c.setdefault("type", s("reflection_probe"));
    c.setdefault("radius", f(512.0));
    c.setdefault("show_radius", b(true));
}

fn decal_init(c: &mut Ctor<'_>) {
    c.super_init();
    c.set("type", s("decal"));
    c.remove("decal_type");
    let texture = crate::env::default_decal_texture(c.env);
    c.setdefault("texture", Value::Str(texture));
    c.setdefault("width", f(128.0));
    c.setdefault("height", f(128.0));
    c.setdefault("depth", f(32.0));
    c.setdefault("yaw", f(0.0));
    c.setdefault("pitch", f(-90.0));
    c.setdefault("roll", f(0.0));
    c.setdefault("mirrored", b(false));
    c.setdefault("opacity", f(1.0));
    c.setdefault("tint", fv(&[1.0, 1.0, 1.0]));
    c.setdefault("text", s(""));
    c.setdefault("font", s("Fio UI"));
    c.setdefault("text_colour", s("Black"));
    c.setdefault("text_scale", f(1.0));
    c.setdefault("text_offset_x", f(0.0));
    c.setdefault("text_offset_y", f(0.0));
    c.setdefault("emissive", b(false));
    c.setdefault("emissive_intensity", f(1.0));
    c.setdefault("emissive_radius", f(256.0));
}

/// `Monster.__init__` (public: a game's own monsters subclass it).
pub fn monster_init(c: &mut Ctor<'_>) {
    c.super_init();
    c.setdefault("type", s("monster"));
    let mt = c.get("monster_type").cloned().unwrap_or_else(|| s("human"));
    let monster_type = match &mt {
        Value::Str(t) if MONSTER_TYPES.contains(&t.as_str()) => t.clone(),
        _ => "human".to_string(),
    };
    c.set("monster_type", Value::Str(monster_type.clone()));
    c.setdefault("monster_id", i(0));
    c.setdefault("angle", f(0.0));
    c.setdefault("health", i(100));
    c.setdefault("damage", i(10));
    c.setdefault("triggered", b(false));
    c.setdefault("wake_on_sight", b(true));
    c.setdefault("awake", b(false));
    c.setdefault("patrol", b(false));
    c.setdefault("patrol_target", s(""));
    c.setdefault("patrol_mode", s("loop"));
    c.setdefault("portal_aware", b(false));
    // `custom` was the default's name for a day, bare-headed in white.
    if monster_type == "human" && c.get("variant").and_then(Value::as_str) == Some("custom") {
        c.setdefault("helmet", s("<None>"));
        c.setdefault("tint", Value::Array(vec![i(255); 3]));
    }
    if monster_type == "flying" && c.get("variant").and_then(Value::as_str) == Some("variant1") {
        c.setdefault("tint", Value::Array(BLUE_SKIN.map(i).to_vec()));
        c.set("variant", s("<None>"));
    }
    let variant = match c.get("variant") {
        None => "<None>".to_string(),
        Some(Value::Str(v)) if v == "<None>" || MONSTER_VARIANTS.contains(&v.as_str()) => v.clone(),
        Some(Value::Str(v)) if monster_type == "human" && HUMAN_LOOKS.contains(&v.as_str()) => {
            v.clone()
        }
        // A game may bring a flyer of its own (Rust only): the name of the
        // folder its pictures are in.
        Some(Value::Str(v)) if monster_type == "flying" && is_folder(v) => v.clone(),
        Some(_) => "<None>".to_string(),
    };
    let (w, h) = monster_size(&monster_type, &variant);
    c.set("variant", Value::Str(variant));
    c.setdefault("sprite_width", i(w));
    c.setdefault("sprite_height", i(h));
}

/// A plain name: small letters, digits and `_`, no longer than a word.
fn is_folder(name: &str) -> bool {
    let plain = |c: u8| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_';
    (1..=32).contains(&name.len()) && name.bytes().all(plain)
}

fn trigger_init(c: &mut Ctor<'_>) {
    c.super_init();
    c.setdefault("type", s("trigger"));
    c.setdefault("action", s("on_enter"));
}

fn logic_relay_init(c: &mut Ctor<'_>) {
    c.super_init();
    c.set("type", s("logic_relay"));
    c.setdefault("disabled", b(false));
    c.setdefault("fire_once", b(false));
}

fn logic_gate_init(c: &mut Ctor<'_>) {
    c.super_init();
    c.set("type", s("logic_gate"));
    c.setdefault("logic_type", s("AND"));
    c.setdefault("initial_state", s("off"));
}

fn logic_timer_init(c: &mut Ctor<'_>) {
    c.super_init();
    c.set("type", s("logic_timer"));
    c.setdefault("interval", f(1.0));
    c.setdefault("timer_enabled", b(false));
    c.setdefault("start_on", b(false));
    c.setdefault("one_shot", b(false));
    c.setdefault("show_on_screen", b(false));
    c.setdefault("screen_text", s(""));
}

fn logic_command_init(c: &mut Ctor<'_>) {
    c.super_init();
    c.set("type", s("logic_command"));
    c.setdefault("command", s(""));
    c.setdefault("disabled", b(false));
}

fn level_changer_init(c: &mut Ctor<'_>) {
    c.super_init();
    c.set("type", s("levelchanger"));
    c.setdefault("target_map", s("maps/Simple_Map_Test.json"));
    c.setdefault("delay", f(0.0));
    c.setdefault("fade_time", f(0.5));
    c.setdefault("show_radius", b(false));
    c.setdefault("radius", f(128.0));
    c.setdefault("usable", b(false));
    c.setdefault("destination_spawn", s(""));
    c.setdefault("generate_level", b(false));
}

fn path_node_init(c: &mut Ctor<'_>) {
    c.super_init();
    c.set("type", s("path_node"));
    c.setdefault("radius", f(256.0));
    c.setdefault("show_radius", b(false));
    c.setdefault("affects_type", s("both"));
    c.setdefault("next_node", s(""));
    c.setdefault("wait_time", f(0.0));
    c.setdefault("speed", f(1.0));
}

fn logic_camera_init(c: &mut Ctor<'_>) {
    c.super_init();
    c.set("type", s("logic_camera"));
    c.setdefault("cutscene_file", s(""));
    c.setdefault("path_target", s(""));
    c.setdefault("speed", f(200.0));
    c.setdefault("fov_override", f(0.0));
    c.setdefault("look_ahead", b(true));
    c.setdefault("lookat_return_time", f(5.0));
}

fn logic_spawner_init(c: &mut Ctor<'_>) {
    c.super_init();
    c.set("type", s("logic_spawner"));
    c.setdefault("spawn_type", s("Monster"));
    c.setdefault("target_node", s(""));
    c.setdefault("max_spawn", i(0));
    c.setdefault("spawn_properties", Value::Object(Map::new()));
    c.setdefault("spawn_count", i(1));
    c.setdefault("spawn_radius", f(0.0));
}

fn shake_init(c: &mut Ctor<'_>) {
    c.super_init();
    c.set("type", s("shake"));
    // engine.shake.SHAKE_DEFAULTS
    c.setdefault("intensity", f(0.5));
    c.setdefault("duration", f(1.0));
}

fn portal_init(c: &mut Ctor<'_>) {
    c.super_init();
    c.set("type", s("portal"));
    c.setdefault("portal_target", s(""));
    c.setdefault("width", f(128.0));
    c.setdefault("height", f(256.0));
    c.setdefault("fade_distance", f(2048.0));
    c.setdefault("rotation", fv(&[0.0, 0.0, 0.0]));
    c.setdefault("angle", f(0.0));
    c.setdefault("active", b(true));
    c.setdefault("portal_direction", s("both"));
    c.setdefault("color", iv(&[255, 255, 255]));
    c.setdefault("show_rim", b(true));
    c.setdefault("glasses", b(false)); // engine.entity_table.GLASSES_DEFAULT
    c.setdefault("transit_sound", s(""));
    c.setdefault("auto_open", b(false));
    c.setdefault("auto_open_distance", f(512.0));
    c.setdefault("shimmer", s("feather")); // SHIMMER_DEFAULT
    c.setdefault("shimmer_pulse", b(true)); // SHIMMER_PULSE_DEFAULT
    c.setdefault("parent_mover", s(""));
    c.setdefault("parent_offset", fv(&[0.0, 0.0, 0.0]));
    c.setdefault("parent_local_pos", Value::Null);
    c.setdefault("parent_local_yaw", f(0.0));
}

/// `LogicState.store_name`: `str(properties.get('store_name', '') or '')`.
pub fn store_name(props: &Map) -> String {
    match props.get("store_name").filter(|v| v.truthy()) {
        Some(v) => py_str(v),
        None => String::new(),
    }
}

fn logic_state_init(c: &mut Ctor<'_>) {
    c.super_init();
    c.set("type", s("logic_state"));
    let name = c.get("name").cloned().unwrap_or_else(|| s(""));
    c.setdefault("store_name", name);
    c.setdefault("initial_data", Value::Object(Map::new()));
    // _sync_from_persistent
    let store = store_name(&c.props);
    let runtime = match c.cx.stores.get(&store).filter(|_| !store.is_empty()) {
        Some(m) => load_state_map(m),
        None => c.get("initial_data").map(load_store).unwrap_or_default(),
    };
    c.runtime_data = Some(runtime);
}
