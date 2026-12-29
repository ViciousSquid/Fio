//! `engine/prop_entity.py`: Prop and prop_physics construction, collection
//! type normalisation, and the kilogram mass migration.

use crate::class::Ctor;
use crate::core_types::{b, f, fv, i, iv, s};
use crate::pyval::py_str;
use fio_json::{Map, Value};

pub const DEFAULT_MODEL_PATH: &str = "assets/models/Oil_Drum.obj";
pub const BALL_MODEL_PATH: &str = "assets/models/ball.obj";
/// A clear menu stand with room for one picture: a Player Start's person,
/// a flag, or whatever a Prop's Texture names.
pub const STAND_MODEL_PATH: &str = "assets/models/menu_stand.obj";
pub const KEY_SPRITES: [(&str, &str); 3] = [
    ("blue_key", "assets/sprites/bluekey.png"),
    ("red_key", "assets/sprites/redkey.png"),
    ("yellow_key", "assets/sprites/yellowkey.png"),
];
pub const DEFAULT_KEY_NAME: &str = "blue_key";
/// (`event`, Rust only: it gives nothing by itself; what taking it does is
/// up to its `OnCollected`. `rockets`, too: what the rocket launcher shoots;
/// `ammo` is for every other weapon. [`SML_HEALTH`], too: `health` is shown
/// as Med health, and it as Sml health.)
pub const COLLECT_TYPES: [&str; 7] = [
    "health", SML_HEALTH, "ammo", "rockets", "item", "key", "event",
];
/// Five health, which may go over the maximum for a while.
pub const SML_HEALTH: &str = "sml_health";
/// What one gives unless its `collect_value` says otherwise.
pub const SML_HEALTH_GIVES: i64 = 5;
pub const AMMO_SPRITE: &str = "assets/sprites/ammo.png";
pub const ROCKETS_SPRITE: &str = "assets/sprites/rockets.png";
pub const HEALTH_SPRITE: &str = "assets/sprites/health.png";
pub const SML_HEALTH_SPRITE: &str = "assets/sprites/sml_health.png";
pub const PICKUP_SPRITE: &str = "assets/sprites/pickup.png";
/// `engine.items.ITEM_IDS`; each one's shipped `world_sprite` is
/// `assets/sprites/<id>.png`.
pub const ITEM_IDS: [&str; 5] = ["gun1", "gun2", "gun3", "custom1", "custom2"];
pub const PROP_TYPE: &str = "prop";
pub const PROP_PHYSICS_TYPE: &str = "prop_physics";
pub const PROP_PHYSICS_COLLISION_SHAPE: &str = "simple";
pub const PHYSICS_ONLY_FLAGS: [&str; 4] = [
    "physics_enabled",
    "carry_enabled",
    "collect_enabled",
    "explosive",
];

/// `engine.physics.rules`.
pub const STANDARD_MASS: f64 = 20.0;
pub const MIN_MASS: f64 = 0.2;
pub use fio_format::level::{LEGACY_MASS_TO_KG, MASS_UNIT_KEY, MASS_UNIT_KG};

/// The console toast for a physics body given [`STANDARD_MASS`] for want
/// of a usable `mass` of its own (Rust-only; Python defaults silently).
pub fn no_mass_notice(name: &str) -> String {
    format!(
        "Soma: Object {name} has no mass (defaulting to {}KG)",
        STANDARD_MASS as i64
    )
}

fn item_world_sprite(id: &str) -> Option<String> {
    ITEM_IDS
        .contains(&id)
        .then(|| format!("assets/sprites/{id}.png"))
}

/// `PHYSICS_SETTING_DEFAULTS`, in order.
pub fn physics_setting_defaults() -> Vec<(&'static str, Value)> {
    vec![
        ("carry_enabled", b(false)),
        ("carry_reach", f(110.0)),
        ("carry_distance", f(55.0)),
        ("carry_offset", fv(&[0.0, -6.0, 0.0])),
        ("drop_velocity", f(0.0)),
        ("drop_angular_velocity", fv(&[0.0, 0.0, 0.0])),
        ("collect_enabled", b(false)),
        ("collect_type", s("item")),
        ("collect_value", i(25)),
        ("collect_activation", s("walk_over")),
        ("collect_collected", b(false)),
        ("collect_respawns", b(false)),
        ("collect_respawn_time", f(20.0)),
        ("collect_key_name", s(DEFAULT_KEY_NAME)),
        ("collect_item", s("gun1")),
        ("collect_custom_sprite", s("")),
        ("collect_lit", b(true)),
        ("mass", f(STANDARD_MASS)),
        ("gravity", b(true)),
        ("friction", f(0.55)),
        ("linear_damping", f(0.08)),
        ("angular_damping", f(0.12)),
    ]
}

/// `PROP_DEFAULTS` (with `ROTATE_DEFAULTS` spliced in), in order.
pub fn prop_defaults() -> Vec<(&'static str, Value)> {
    vec![
        ("render_mode", s("billboard")),
        ("sprite_path", s(PICKUP_SPRITE)),
        ("sprite_size", fv(&[32.0, 32.0])),
        ("collision_size", fv(&[0.0, 0.0, 0.0])),
        ("no_collision", b(true)),
        ("collision_shape", s("aabb")),
        ("disabled", b(false)),
        ("io_enabled", b(true)),
        ("rotate_enabled", b(false)),
        ("rotate_mode", s("continuous")),
        ("rotate_axis", s("auto")),
        ("rotate_speed", f(90.0)),
        ("rotate_angle", f(90.0)),
        ("rotate_ease", f(0.6)),
        ("rotate_autostart", b(false)),
        ("rotation", iv(&[0, 0, 0])),
        ("scale", iv(&[1, 1, 1])),
    ]
}

const PHYSICS_SETTINGS_EXTRA: [&str; 21] = [
    "physics_enabled",
    "bounciness",
    "rolls",
    "topples",
    "explosive",
    "explosive_health",
    "explosive_respawn",
    "explosion_damage",
    "explosion_radius",
    "explosion_force",
    "explosion_volume",
    "explosion_shake",
    "burn_time",
    "fuse",
    "wreck",
    "husk_launch",
    "husk_time",
    "debris",
    "scorch",
    "impact_damage",
    "heat_haze",
];

/// `is_physics_setting(key)`.
pub fn is_physics_setting(key: &str) -> bool {
    // The defaults' names, made once (this runs for every key of every
    // Prop at load).
    static NAMES: std::sync::OnceLock<Vec<&'static str>> = std::sync::OnceLock::new();
    let names = NAMES.get_or_init(|| {
        physics_setting_defaults()
            .into_iter()
            .map(|(k, _)| k)
            .collect()
    });
    key.starts_with("carry_")
        || key.starts_with("collect_")
        || key.starts_with("drop_")
        || PHYSICS_SETTINGS_EXTRA.contains(&key)
        || names.contains(&key)
}

/// `strip_physics_settings(properties)`.
pub fn strip_physics_settings(props: &mut Map) {
    props.retain(|k, _| !is_physics_setting(k));
}

/// `_flag(value)`.
pub fn flag(v: Option<&Value>) -> bool {
    match v {
        Some(Value::Str(t)) => matches!(
            t.trim().to_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        ),
        Some(v) => v.truthy(),
        None => false,
    }
}

/// `wants_physics_prop(properties)`.
pub fn wants_physics_prop(props: &Map) -> bool {
    PHYSICS_ONLY_FLAGS.iter().any(|k| flag(props.get(k)))
}

/// `Prop.__new__`: a plain Prop record asking for physics is a prop_physics.
pub(crate) fn prop_adopt(props: &Map) -> Option<&'static str> {
    if !wants_physics_prop(props) {
        return None;
    }
    let ty = match props.get("type").filter(|v| v.truthy()) {
        Some(v) => py_str(v),
        None => PROP_TYPE.into(),
    }
    .to_lowercase();
    (ty == PROP_TYPE || ty == PROP_PHYSICS_TYPE).then_some("prop_physics")
}

/// `_model_key(model_path)`.
pub fn model_key(model_path: Option<&Value>) -> String {
    let path = match model_path.filter(|v| v.truthy()) {
        Some(v) => py_str(v).replace('\\', "/"),
        None => String::new(),
    };
    match path.rfind("assets/models/") {
        Some(i) => path[i..].to_string(),
        None => path,
    }
}

/// `topples_by_default(model_path)`.
pub fn topples_by_default(model_path: Option<&Value>) -> bool {
    is_barrel(&model_key(model_path))
}

/// `normalise_collect_type(properties)`; returns the kind.
pub fn normalise_collect_type(props: &mut Map) -> String {
    if props.contains_key("collect_weapon") {
        let w = props.remove("collect_weapon").unwrap();
        props.insert("collect_item", w);
    }
    let raw = props
        .get("collect_type")
        .filter(|v| v.truthy())
        .map(py_str)
        .unwrap_or_else(|| "health".into());
    let mut kind = raw.to_lowercase();
    if kind == "weapon" {
        kind = "item".into();
    }
    if COLLECT_TYPES.contains(&kind.as_str()) {
        props.insert("collect_type", Value::Str(kind.clone()));
        return kind;
    }
    let sprite_v = props
        .get("collect_custom_sprite")
        .filter(|v| v.truthy())
        .or_else(|| props.get("sprite_path").filter(|v| v.truthy()));
    let sprite = sprite_v.map(py_str).unwrap_or_default().replace('\\', "/");
    if let Some(id) = ITEM_IDS
        .iter()
        .find(|id| item_world_sprite(id).as_deref() == Some(sprite.as_str()))
    {
        props.insert("collect_item", s(id));
        kind = "item".into();
    } else if let Some((key, _)) = KEY_SPRITES.iter().find(|(_, p)| *p == sprite) {
        props.insert("collect_key_name", s(key));
        kind = "key".into();
    } else {
        kind = if sprite == AMMO_SPRITE {
            "ammo".into()
        } else {
            "health".into()
        };
    }
    if kind != "health" {
        props.insert("collect_custom_sprite", s(""));
    }
    props.insert("collect_type", Value::Str(kind.clone()));
    kind
}

/// `Prop.get_collect_sprite_path()`.
pub fn collect_sprite_path(props: &Map) -> Value {
    let ct = props
        .get("collect_type")
        .cloned()
        .unwrap_or_else(|| s("health"));
    match ct.as_str() {
        Some("key") => {
            let key = props
                .get("collect_key_name")
                .cloned()
                .unwrap_or_else(|| s(DEFAULT_KEY_NAME));
            let path = KEY_SPRITES
                .iter()
                .find(|(k, _)| key.as_str() == Some(*k))
                .map(|(_, p)| *p)
                .unwrap_or(PICKUP_SPRITE);
            s(path)
        }
        Some("item") => {
            let item = props
                .get("collect_item")
                .and_then(Value::as_str)
                .and_then(item_world_sprite);
            Value::Str(item.unwrap_or_else(|| PICKUP_SPRITE.into()))
        }
        Some("ammo") => s(AMMO_SPRITE),
        Some("rockets") => s(ROCKETS_SPRITE),
        Some(SML_HEALTH) => s(SML_HEALTH_SPRITE),
        _ => props
            .get("collect_custom_sprite")
            .filter(|v| v.truthy())
            .cloned()
            .unwrap_or_else(|| s(HEALTH_SPRITE)),
    }
}

/// The kind `normalise_collect_type(properties)` would make the Prop,
/// without writing anything (the panel's rows read it every frame).
pub fn collect_kind(props: &Map) -> &'static str {
    let raw = props
        .get("collect_type")
        .filter(|v| v.truthy())
        .map(py_str)
        .unwrap_or_else(|| "health".into());
    let kind = raw.to_lowercase();
    let kind = if kind == "weapon" {
        "item".to_string()
    } else {
        kind
    };
    if let Some(k) = COLLECT_TYPES.iter().find(|k| **k == kind) {
        return k;
    }
    let sprite_v = props
        .get("collect_custom_sprite")
        .filter(|v| v.truthy())
        .or_else(|| props.get("sprite_path").filter(|v| v.truthy()));
    let sprite = sprite_v.map(py_str).unwrap_or_default().replace('\\', "/");
    if ITEM_IDS
        .iter()
        .any(|id| item_world_sprite(id).as_deref() == Some(sprite.as_str()))
    {
        "item"
    } else if KEY_SPRITES.iter().any(|(_, p)| *p == sprite) {
        "key"
    } else if sprite == AMMO_SPRITE {
        "ammo"
    } else {
        "health"
    }
}

/// `Prop.get_key_sprite_path(key_name)`.
pub fn key_sprite_path(key_name: &str) -> &'static str {
    KEY_SPRITES
        .iter()
        .find(|(k, _)| *k == key_name)
        .map(|(_, p)| *p)
        .unwrap_or(PICKUP_SPRITE)
}

/// `engine.pickup_look.is_lit(properties)`: whether a pickup is shaded by
/// the world's lights (`collect_lit`, default true).
pub fn pickup_is_lit(props: &Map) -> bool {
    match props.get("collect_lit") {
        None | Some(Value::Null) => true,
        v => flag(v),
    }
}

/// Whether a pickup that comes back shows in its place how many seconds it is
/// still away (`respawn_timer`): it does unless told otherwise.
pub fn shows_respawn_timer(props: &Map) -> bool {
    match props.get("respawn_timer") {
        None | Some(Value::Null) => true,
        v => flag(v),
    }
}

/// `Prop.__init__` (public: a game's own props subclass it).
pub fn prop_init(c: &mut Ctor<'_>) {
    c.super_init();
    c.set("type", s(PROP_TYPE));
    let exact = c.is_exactly("Prop");
    let authored_render_mode = c.has("render_mode");
    let authored_sprite_path = c.has("sprite_path");
    let authored_collect_value = c.has("collect_value");
    if exact {
        c.setdefault("no_collision", b(false));
        c.setdefault("collision_shape", s("mesh"));
    }
    c.setdefault("model_path", s(""));
    for (k, v) in prop_defaults() {
        c.setdefault(k, v);
    }
    if !exact {
        for (k, v) in physics_setting_defaults() {
            c.setdefault(k, v);
        }
        c.tuples.retain(|(k, _, _)| {
            k != "collect_type"
                && k != "collect_item"
                && k != "collect_custom_sprite"
                && k != "collect_key_name"
        });
        normalise_collect_type(&mut c.props);
    }
    if !authored_render_mode {
        let mode = if c.get("model_path").is_some_and(Value::truthy) {
            "model"
        } else {
            "billboard" // a sprite_path, or PROP_DEFAULTS' render_mode
        };
        c.set("render_mode", s(mode));
    }
    let is_model = c.get("render_mode").and_then(Value::as_str) == Some("model");
    if is_model && !c.get("model_path").is_some_and(Value::truthy) {
        c.set("model_path", s(DEFAULT_MODEL_PATH));
    }
    if !exact && !c.has("topples") {
        let t = is_model && topples_by_default(c.get("model_path"));
        c.set("topples", b(t));
    }
    if !authored_collect_value {
        match c.get("collect_type").and_then(Value::as_str) {
            Some("ammo") => c.set("collect_value", i(8)),
            Some("rockets") => c.set("collect_value", i(3)),
            Some(SML_HEALTH) => c.set("collect_value", i(SML_HEALTH_GIVES)),
            _ => {}
        }
    }
    if c.get("collect_enabled").is_some_and(Value::truthy) && !authored_sprite_path {
        let sp = collect_sprite_path(&c.props);
        c.set("sprite_path", sp);
    }
    if exact {
        c.tuples.retain(|(k, _, _)| !is_physics_setting(k));
        strip_physics_settings(&mut c.props);
    }
    // Python turns `carry_enabled` off on one already collected and has
    // `reset_collection` put it back at Play start (`_carry_before_collect`).
    // Here it is left as authored: what is collected is never carried
    // (`fio-sim::pickups`), and saving the map does not lose the setting.
}

/// `physics_prop_properties(properties)`.
pub fn physics_prop_properties(props: &mut Map) {
    if !flag(props.get("physics_enabled")) {
        let nc = props
            .get("no_collision")
            .cloned()
            .unwrap_or(Value::Bool(true));
        if flag(Some(&nc)) {
            props.insert("gravity", b(false));
        }
    }
    props.insert("physics_enabled", b(true));
    props.insert("type", s(PROP_PHYSICS_TYPE));
}

/// `physics_collision_shape(properties)`.
pub fn physics_collision_shape(props: &mut Map) {
    let engine_made = props.get("brush_body").is_some_and(Value::truthy)
        || props.get("is_debris").is_some_and(Value::truthy);
    if !engine_made {
        props.insert("collision_shape", s(PROP_PHYSICS_COLLISION_SHAPE));
    }
}

/// `prop_physics.__init__`.
pub fn prop_physics_init(c: &mut Ctor<'_>) {
    let adopted = std::mem::take(&mut c.adopted);
    if adopted && !flag(c.get("physics_enabled")) {
        c.tuples
            .retain(|(k, _, _)| k != "gravity" && k != "physics_enabled" && k != "type");
        physics_prop_properties(&mut c.props);
    } else if !flag(c.get("physics_enabled")) {
        c.setdefault("no_collision", b(false));
        c.setdefault("gravity", b(true));
        c.setdefault("collision_shape", s(PROP_PHYSICS_COLLISION_SHAPE));
        c.setdefault("carry_enabled", b(true));
        let no_sprite = !c.get("sprite_path").is_some_and(Value::truthy);
        let no_model = !c.get("model_path").is_some_and(Value::truthy);
        if !c.has("render_mode") && no_sprite && no_model {
            c.set("render_mode", s("model"));
        }
    }
    c.set("physics_enabled", b(true));
    c.super_init();
    c.set("type", s(PROP_PHYSICS_TYPE));
    c.set("physics_enabled", b(true));
    c.tuples.retain(|(k, _, _)| k != "collision_shape");
    physics_collision_shape(&mut c.props);
}

// ---------------------------------------------------------------------------
// Mass in kilograms
// ---------------------------------------------------------------------------

// One implementation, in fio-format (its map and save load paths apply it):
// `masses_are_kg`, `migrate_legacy_mass`, `legacy_record_in_kg`,
// `migrate_legacy_records` (which takes the `things` value, `records or ()`).
pub use fio_format::level::{
    legacy_record_in_kg, masses_are_kg, migrate_legacy_mass, migrate_legacy_records,
};

pub const BALL_NUMBERS_MODEL_PATH: &str = "assets/models/ball_numbers.obj";

/// `OIL_BARREL_VARIANTS`: the Oil Barrel's Variant list, each a model file.
/// (Owner, 2026-12-27: worn paint in five looks, all the same barrel.)
pub const OIL_BARREL_VARIANTS: [(&str, &str); 5] = [
    ("Blue", DEFAULT_MODEL_PATH),
    ("Orange", "assets/models/Oil_Drum_Orange.obj"),
    ("Avocado", "assets/models/Oil_Drum_Avocado.obj"),
    ("Black", "assets/models/Oil_Drum_Black.obj"),
    ("White", "assets/models/Oil_Drum_White.obj"),
];

/// What a full barrel weighs, in kilograms, until it is given another mass.
pub const BARREL_MASS: f64 = 190.0;

/// The barrel that explodes: always red, with a fire sign, and no other is.
pub const RED_BARREL: &str = "assets/models/Oil_Drum_Red.obj";

/// The grey barrel of older maps: blue now.
const GREY_BARREL: &str = "assets/models/Oil_Drum_Grey.obj";

/// Whether the model is a barrel, whichever.
pub fn is_barrel(model_path: &str) -> bool {
    let key = model_key(Some(&s(model_path)));
    [RED_BARREL, GREY_BARREL].contains(&&*key)
        || OIL_BARREL_VARIANTS.iter().any(|(_, p)| *p == key)
}

/// The model a barrel is drawn with: red if it `explosive`s and only then;
/// `None`: it is no barrel.
pub fn barrel_look(props: &Map) -> Option<&'static str> {
    let key = model_key(props.get("model_path"));
    if !is_barrel(&key) {
        return None;
    }
    if explosion_flag(props.get("explosive"), false) {
        return Some(RED_BARREL);
    }
    let own = OIL_BARREL_VARIANTS.iter().find(|(_, p)| *p == key);
    Some(own.map_or(DEFAULT_MODEL_PATH, |o| o.1))
}

/// The colour a barrel that does not explode is painted, 0 to 1: anything
/// but red, which turns orange.
pub fn barrel_paint([r, g, b]: [f64; 3]) -> [f64; 3] {
    let (most, least) = (r.max(g).max(b), r.min(g).min(b));
    // Red, pink and crimson: the red far over both others.
    let red = most == r && (r - least) > 0.25 * most && (g - b).abs() < 0.45 * (r - least);
    match red {
        true => [r, least + 0.5 * (r - least), least],
        false => [r, g, b],
    }
}

/// `MODEL_PRESETS`: the Presets list of the Prop panel, in order, with the
/// model each shows.
pub const MODEL_PRESETS: [(&str, &str); 3] = [
    ("Oil Barrel", DEFAULT_MODEL_PATH),
    ("Ball", BALL_MODEL_PATH),
    ("Menu Stand", STAND_MODEL_PATH),
];

/// `OIL_BARREL_SETTINGS` for one of its variants, in order.
fn oil_barrel_settings(path: &str) -> Vec<(&'static str, Value)> {
    vec![
        ("model_path", s(path)),
        ("collision_shape", s("aabb")),
        ("rolls", b(false)),
        ("topples", b(true)),
        ("bounciness", f(0.0)),
        ("scale", fv(&[1.0, 1.0, 1.0])),
        ("carry_distance", f(55.0)),
        ("mass", f(BARREL_MASS)),
    ]
}

/// `BALL_SETTINGS` (or `BALL_NUMBERS_SETTINGS`: the numbered Ball at twice
/// the size), in order.
fn ball_settings(path: &str, scale: f64) -> Vec<(&'static str, Value)> {
    vec![
        ("model_path", s(path)),
        ("physics_enabled", b(true)),
        ("gravity", b(true)),
        ("no_collision", b(false)),
        ("collision_shape", s("aabb")),
        ("carry_enabled", b(true)),
        ("rolls", b(true)),
        ("topples", b(false)),
        ("bounciness", f(0.5)),
        ("scale", fv(&[scale, scale, scale])),
        ("carry_distance", f(55.0)),
    ]
}

/// `model_settings(model_path)`: the settings the model brings with it.
pub fn model_settings(model_path: &str) -> Option<Vec<(&'static str, Value)>> {
    let key = model_key(Some(&s(model_path)));
    if key == BALL_MODEL_PATH {
        return Some(ball_settings(BALL_MODEL_PATH, 1.0));
    }
    if key == BALL_NUMBERS_MODEL_PATH {
        return Some(ball_settings(BALL_NUMBERS_MODEL_PATH, 2.0));
    }
    is_barrel(&key).then(|| oil_barrel_settings(&key))
}

/// `oil_barrel_variant(model_path)`: which one it is, or `None` when it is
/// not an Oil Barrel. (The red one is the first, that explodes.)
pub fn oil_barrel_variant(model_path: &str) -> Option<&'static str> {
    let key = model_key(Some(&s(model_path)));
    OIL_BARREL_VARIANTS
        .iter()
        .find(|(_, p)| *p == key)
        .map(|(n, _)| *n)
        .or_else(|| is_barrel(&key).then_some(OIL_BARREL_VARIANTS[0].0))
}

/// `model_preset_name(model_path)`: the Presets entry showing it (every
/// Oil Barrel variant is the Oil Barrel), or `None` for another model.
pub fn model_preset_name(model_path: &str) -> Option<&'static str> {
    let key = model_key(Some(&s(model_path)));
    if oil_barrel_variant(&key).is_some() {
        return Some("Oil Barrel");
    }
    MODEL_PRESETS
        .iter()
        .find(|(_, p)| *p == key)
        .map(|(n, _)| *n)
}

/// `scale_volume(scale)`: how many times a model's own volume the scale
/// (one number, or x, y, z) makes it.
pub fn scale_volume(scale: Option<&Value>) -> Option<f64> {
    let num = |v: &Value| match v {
        Value::Int(i) => Some(*i as f64),
        Value::Float(x) => Some(*x),
        Value::Bool(b) => Some(*b as i64 as f64),
        Value::Str(t) => t.trim().parse().ok(),
        _ => None,
    };
    let factors: Vec<f64> = match scale? {
        Value::Int(_) | Value::Float(_) => vec![num(scale?)?; 3],
        Value::Array(a) => a.iter().map(num).collect::<Option<_>>()?,
        _ => return None,
    };
    if factors.len() != 3 {
        return None;
    }
    let volume = (factors[0] * factors[1] * factors[2]).abs();
    (volume > 0.0 && !volume.is_nan()).then_some(volume)
}

/// Python's `round(x, 4)`: the value correctly rounded to four decimals,
/// a tie going to the even digit (Rust's formatting rounds the exact binary
/// value the same way).
pub fn py_round4(x: f64) -> f64 {
    if !x.is_finite() {
        return x;
    }
    format!("{x:.4}").parse().unwrap_or(x)
}

/// `scaled_mass(mass, old_scale, new_scale)`: `mass` for a body rescaled
/// from `old_scale` to `new_scale` -- it goes with the volume, so twice the
/// size is eight times the mass. `mass` as it is (a float) when either
/// scale is not one, or they hold the same volume; `mass` untouched when it
/// is not a number.
pub fn scaled_mass(mass: &Value, old_scale: Option<&Value>, new_scale: Option<&Value>) -> Value {
    let (old, new) = (scale_volume(old_scale), scale_volume(new_scale));
    let Some(m) = py_float(mass) else {
        return mass.clone();
    };
    match (old, new) {
        (Some(old), Some(new)) if old != new => f(MIN_MASS.max(py_round4(m * new / old))),
        _ => f(m),
    }
}

/// `rescale_mass` on a prop_physics' properties whose scale was
/// `old_scale`: its mass goes with the change in volume (`scaled_mass`).
/// Returns whether the mass changed.
pub fn rescale_mass(props: &mut Map, old_scale: Option<&Value>) -> bool {
    if props.get("type").and_then(Value::as_str) != Some(PROP_PHYSICS_TYPE) {
        return false;
    }
    let mass = props.get("mass").cloned().unwrap_or(f(STANDARD_MASS));
    let (Some(old), Some(new)) = (scale_volume(old_scale), scale_volume(props.get("scale"))) else {
        return false;
    };
    if old == new || !matches!(mass, Value::Int(_) | Value::Float(_) | Value::Str(_)) {
        return false;
    }
    let out = scaled_mass(&mass, old_scale, props.get("scale"));
    if !matches!(out, Value::Float(_)) || out == mass {
        return false;
    }
    props.insert("mass", out);
    true
}

/// `PROP_PHYSICS_DEFAULTS`, in order: what a newly placed prop_physics
/// starts as, beneath what it is given.
pub fn prop_physics_defaults() -> Vec<(&'static str, Value)> {
    vec![
        ("no_collision", b(false)),
        ("gravity", b(true)),
        ("collision_shape", s(PROP_PHYSICS_COLLISION_SHAPE)),
        ("carry_enabled", b(true)),
    ]
}

/// `is_physics_prop(thing)` on its properties.
pub fn is_physics_prop(props: &Map) -> bool {
    props.get("type").and_then(Value::as_str) == Some(PROP_PHYSICS_TYPE)
}

/// `set_physics(prop, enabled)` on a Prop's properties: a prop_physics
/// (every physics setting it lacks given its default) or a plain Prop
/// (every physics setting dropped). The record's own `type` is the
/// caller's (`prop_physics` / `prop`). Returns whether its kind changed.
pub fn set_physics(props: &mut Map, enabled: bool) -> bool {
    let changed = is_physics_prop(props) != enabled;
    if !enabled {
        strip_physics_settings(props);
        props.insert("type", s(PROP_TYPE));
        return changed;
    }
    for (k, v) in physics_setting_defaults() {
        if !props.contains_key(k) {
            props.insert(k, v);
        }
    }
    props.insert("physics_enabled", b(true));
    props.insert("type", s(PROP_PHYSICS_TYPE));
    physics_collision_shape(props);
    changed
}

/// `convert_prop(prop, physics)`: the editor's Convert To on a Prop's
/// properties -- a prop_physics (`physics`) or a plain Prop. Made a
/// prop_physics it starts as a newly placed one does
/// ([`prop_physics_defaults`]), with the material its model brings
/// ([`model_settings`]: the Ball rolls and bounces, a barrel topples) and
/// its (or the standard) mass scaled with its volume ([`scaled_mass`]); made a Prop
/// it loses every physics setting. Returns whether it changed (`false`:
/// already the kind asked for). The caller holds it to Props and sets the
/// record's `type`.
pub fn convert_prop(props: &mut Map, physics: bool) -> bool {
    if is_physics_prop(props) == physics {
        return false;
    }
    if !physics {
        return set_physics(props, false);
    }
    let model = if props.get("render_mode").and_then(Value::as_str) == Some("model") {
        props.get("model_path").cloned().unwrap_or(Value::Null)
    } else {
        s("")
    };
    let material: Vec<(&'static str, Value)> = model_settings(&model_key(Some(&model)))
        .unwrap_or_default()
        .into_iter()
        .filter(|(k, _)| is_physics_setting(k))
        .collect();
    for (k, v) in prop_physics_defaults() {
        props.insert(k, v);
    }
    for (k, v) in &material {
        props.insert(*k, v.clone());
    }
    physics_collision_shape(props);
    let mass = material.iter().find(|(k, _)| *k == "mass");
    let mass = mass.map_or(f(STANDARD_MASS), |m| m.1.clone());
    let one = fv(&[1.0, 1.0, 1.0]);
    let mass = scaled_mass(&mass, Some(&one), props.get("scale"));
    props.insert("mass", mass);
    if !props.contains_key("topples") {
        let topples = model.truthy() && topples_by_default(Some(&model));
        props.insert("topples", b(topples));
    }
    set_physics(props, true);
    normalise_collect_type(props);
    true
}

// ---------------------------------------------------------------------------
// Explosive Props (`engine/explosions.py`)
// ---------------------------------------------------------------------------

/// `EXPLOSION_SHAKE`: how hard an explosion shakes the screen at its
/// centre unless it says otherwise.
pub const EXPLOSION_SHAKE: f64 = 0.6;

/// `WRECKS` and `FUSES`.
pub const WRECKS: [&str; 3] = ["pieces", "husk", "launched"];
pub const FUSES: [&str; 2] = ["fixed", "damage"];

/// `EXPLOSIVE_DEFAULTS`, in order.
pub fn explosive_defaults() -> Vec<(&'static str, Value)> {
    vec![
        ("explosive", b(false)),
        ("explosive_health", i(20)),
        ("explosion_damage", i(60)),
        ("explosion_radius", f(192.0)),
        ("explosion_force", f(400.0)),
        ("explosion_volume", f(1.0)),
        ("explosion_shake", f(EXPLOSION_SHAKE)),
        ("burn_time", f(4.0)),
        ("fuse", s("damage")),
        ("wreck", s("pieces")),
        ("husk_launch", f(420.0)),
        ("husk_time", f(10.0)),
        ("debris", i(6)),
        ("scorch", b(true)),
        ("impact_damage", b(true)),
        ("heat_haze", b(true)),
    ]
}

/// `EXPLOSIVE_DEFAULTS[key]`.
pub fn explosive_default(key: &str) -> Option<Value> {
    explosive_defaults()
        .into_iter()
        .find(|(k, _)| *k == key)
        .map(|(_, v)| v)
}

/// `explosions._flag(value, default)`.
fn explosion_flag(v: Option<&Value>, default: bool) -> bool {
    match v {
        None | Some(Value::Null) => default,
        Some(Value::Str(t)) => !matches!(
            t.trim().to_lowercase().as_str(),
            "0" | "false" | "no" | "off" | ""
        ),
        Some(v) => v.truthy(),
    }
}

/// `float(raw)` as Python takes it, `None` when it raises.
fn py_float(v: &Value) -> Option<f64> {
    match v {
        Value::Int(i) => Some(*i as f64),
        Value::Float(x) => Some(*x),
        Value::Bool(b) => Some(*b as i64 as f64),
        Value::Str(t) => {
            let t = t.trim().to_lowercase();
            match t.as_str() {
                "nan" | "+nan" | "-nan" => Some(f64::NAN),
                "inf" | "+inf" | "infinity" | "+infinity" => Some(f64::INFINITY),
                "-inf" | "-infinity" => Some(f64::NEG_INFINITY),
                _ => t.parse().ok(),
            }
        }
        _ => None,
    }
}

/// `explosion_volume(props)`: how loud an explosion is, 0..1 (an old map's
/// `silent` is 0).
pub fn explosion_volume(props: &Map) -> f64 {
    match props.get("explosion_volume") {
        None | Some(Value::Null) => {
            if explosion_flag(props.get("silent"), false) {
                0.0
            } else {
                1.0
            }
        }
        Some(raw) => match py_float(raw) {
            Some(v) if !v.is_nan() => v.clamp(0.0, 1.0),
            _ => 1.0,
        },
    }
}

/// `explosion_shake(props)`: how hard an explosion shakes the screen at its
/// centre, 0..1.
pub fn explosion_shake(props: &Map) -> f64 {
    match props.get("explosion_shake") {
        None | Some(Value::Null) => EXPLOSION_SHAKE,
        Some(raw) => match py_float(raw) {
            Some(v) if !v.is_nan() => v.clamp(0.0, 1.0),
            _ => EXPLOSION_SHAKE,
        },
    }
}

/// `wreck_of(props)`: what a barrel leaves, its `wreck`; for a map from
/// before that setting, its `leaves_husk`.
pub fn wreck_of(props: &Map) -> &'static str {
    if let Some(w) = props
        .get("wreck")
        .and_then(Value::as_str)
        .and_then(|w| WRECKS.iter().find(|x| **x == w))
    {
        return w;
    }
    if props.contains_key("leaves_husk") {
        return if explosion_flag(props.get("leaves_husk"), true) {
            "launched"
        } else {
            "pieces"
        };
    }
    "pieces"
}

/// `fuse_of(props)`: how a barrel's burn goes.
pub fn fuse_of(props: &Map) -> &'static str {
    props
        .get("fuse")
        .and_then(Value::as_str)
        .and_then(|v| FUSES.iter().find(|x| **x == v))
        .copied()
        .unwrap_or("damage")
}

#[cfg(test)]
mod model_tests {
    use super::*;

    #[test]
    fn a_barrel_is_red_if_it_explodes_and_only_then() {
        let of = |path: &str, explodes: bool| {
            let mut p = Map::new();
            p.insert("model_path", s(path));
            p.insert("explosive", b(explodes));
            barrel_look(&p)
        };
        for (_, path) in OIL_BARREL_VARIANTS {
            assert_eq!(of(path, true), Some(RED_BARREL));
            assert_eq!(of(path, false), Some(path));
        }
        assert_eq!(of(RED_BARREL, false), Some(DEFAULT_MODEL_PATH));
        assert_eq!(of("assets/models/ball.obj", true), None);
        for red in [[1.0, 0.0, 0.0], [0.7, 0.1, 0.1], [0.9, 0.2, 0.25]] {
            let [r, g, _] = barrel_paint(red);
            assert!(g > 0.45 * r, "{red:?}");
        }
        for other in [[1.0, 0.6, 0.1], [0.2, 0.5, 0.9], [0.9, 0.9, 0.9]] {
            assert_eq!(barrel_paint(other), other);
        }
    }

    #[test]
    fn models_bring_their_settings_as_python_lists_them() {
        assert_eq!(
            model_preset_name("assets/models/Oil_Drum_Grey.obj"),
            Some("Oil Barrel")
        );
        assert_eq!(
            model_preset_name("C:\\fio\\assets\\models\\ball.obj"),
            Some("Ball")
        );
        assert_eq!(model_preset_name("assets/models/crate.obj"), None);
        assert_eq!(
            oil_barrel_variant("assets/models/Oil_Drum_Grey.obj"),
            Some("Blue")
        );
        assert_eq!(oil_barrel_variant("assets/models/ball.obj"), None);
        let grey = model_settings("assets/models/Oil_Drum_Grey.obj").unwrap();
        assert_eq!(
            grey[0],
            ("model_path", s("assets/models/Oil_Drum_Grey.obj"))
        );
        assert!(grey.contains(&("topples", b(true))));
        let numbers = model_settings(BALL_NUMBERS_MODEL_PATH).unwrap();
        assert!(numbers.contains(&("scale", fv(&[2.0, 2.0, 2.0]))));
        assert!(model_settings("assets/models/crate.obj").is_none());
    }

    #[test]
    fn a_physics_props_mass_goes_with_its_volume() {
        let mut p = Map::new();
        p.insert("type", s(PROP_PHYSICS_TYPE));
        p.insert("mass", f(20.0));
        p.insert("scale", fv(&[2.0, 2.0, 2.0]));
        assert!(rescale_mass(&mut p, Some(&iv(&[1, 1, 1]))));
        assert_eq!(p.get("mass"), Some(&f(160.0)));
        p.insert("scale", fv(&[0.01, 0.01, 0.01]));
        assert!(rescale_mass(&mut p, Some(&fv(&[2.0, 2.0, 2.0]))));
        assert_eq!(p.get("mass"), Some(&f(MIN_MASS)));
        p.insert("type", s(PROP_TYPE));
        assert!(!rescale_mass(&mut p, Some(&iv(&[1, 1, 1]))));
    }

    #[test]
    fn collect_kind_is_what_normalise_collect_type_makes_it() {
        let cases: &[&[(&str, Value)]] = &[
            &[],
            &[("collect_type", s("Weapon"))],
            &[("collect_type", s("KEY"))],
            &[("collect_type", s("Sml_Health"))],
            &[
                ("collect_type", s("custom")),
                ("sprite_path", s("assets\\sprites\\redkey.png")),
            ],
            &[
                ("collect_type", s("custom")),
                ("collect_custom_sprite", s("assets/sprites/gun2.png")),
            ],
            &[
                ("collect_type", s("custom")),
                ("sprite_path", s(AMMO_SPRITE)),
            ],
            &[
                ("collect_type", s("custom")),
                ("sprite_path", s("assets/sprites/heart.png")),
            ],
            &[("collect_type", Value::Null)],
        ];
        for case in cases {
            let mut p = Map::new();
            for (k, v) in *case {
                p.insert(*k, v.clone());
            }
            let kind = collect_kind(&p);
            assert_eq!(kind, normalise_collect_type(&mut p), "{case:?}");
        }
        assert_eq!(
            key_sprite_path("yellow_key"),
            "assets/sprites/yellowkey.png"
        );
        assert_eq!(key_sprite_path("green_key"), PICKUP_SPRITE);
    }

    #[test]
    fn a_pickup_counts_down_unless_told_not_to() {
        let mut p = Map::new();
        assert!(shows_respawn_timer(&p));
        for (v, shows) in [
            (Value::Bool(false), false),
            (s("off"), false),
            (Value::Bool(true), true),
            (Value::Null, true),
        ] {
            p.insert("respawn_timer", v);
            assert_eq!(shows_respawn_timer(&p), shows, "{p:?}");
        }
    }

    #[test]
    fn explosion_settings_read_as_engine_explosions_does() {
        let mut p = Map::new();
        assert_eq!(
            (explosion_volume(&p), explosion_shake(&p)),
            (1.0, EXPLOSION_SHAKE)
        );
        assert!(pickup_is_lit(&p));
        p.insert("silent", s("yes"));
        p.insert("collect_lit", s("off"));
        assert_eq!(explosion_volume(&p), 0.0);
        assert!(!pickup_is_lit(&p));
        p.insert("explosion_volume", s("2.5"));
        p.insert("explosion_shake", s("nan"));
        assert_eq!(
            (explosion_volume(&p), explosion_shake(&p)),
            (1.0, EXPLOSION_SHAKE)
        );
        assert_eq!((wreck_of(&p), fuse_of(&p)), ("pieces", "damage"));
        p.insert("leaves_husk", s("1"));
        assert_eq!(wreck_of(&p), "launched");
        p.insert("wreck", s("husk"));
        p.insert("fuse", s("Fixed"));
        assert_eq!((wreck_of(&p), fuse_of(&p)), ("husk", "damage"));
        assert_eq!(explosive_default("debris"), Some(i(6)));
    }
}
