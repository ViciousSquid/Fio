//! The property editor's brush kind tabs, as data: each tab of
//! `editor/property_editor.py` (`_create_trigger_tab`, `_create_mover_tab`,
//! `_create_door_tab`, `_create_physics_tab`, `_create_gravity_tab`, the
//! shader groups and `_create_appearance_tab`) is a list of [`Field`]s in
//! Python's order, with its labels, ranges, defaults and tooltips.
//!
//! The panel draws a list against a working copy of the brush; a control
//! writes through [`set`], which also does what Python's handler does
//! besides (a Hurt action ticks "Hurts on contact", a key door gets a key
//! name, turning a mover's rotation on zeroes its direction ...). What
//! changed is then sent as editor commands, so it is undoable.

use fio_geometry::kinds::{self, Kind};
use fio_json::{Map, Value};
use fio_logic::pystr::py_str;

/// A condition on the brush, for a row shown (or enabled) only sometimes.
#[derive(Clone, Copy, Debug)]
pub enum Cond {
    /// `str(brush.get(key, default)).lower() == value`.
    Is(&'static str, &'static str, &'static str),
    /// Not [`Cond::Is`].
    Isnt(&'static str, &'static str, &'static str),
    /// `bool(brush.get(key, default))`.
    On(&'static str, bool),
    /// Not [`Cond::On`].
    Off(&'static str, bool),
    /// The actor filter `key` (default `default`) lacks `actor`.
    Lacks(&'static str, &'static [&'static str], &'static str),
    /// The model is an Oil Barrel (`oil_barrel_variant(model_path)`).
    OilBarrel,
}

impl Cond {
    pub fn holds(&self, b: &Map) -> bool {
        match *self {
            Cond::Is(k, v, d) => text_of(b, k, d).to_lowercase() == v,
            Cond::Isnt(k, v, d) => text_of(b, k, d).to_lowercase() != v,
            Cond::On(k, d) => flag(b, k, d),
            Cond::Off(k, d) => !flag(b, k, d),
            Cond::Lacks(k, d, a) => !actors(b, k, d).contains(&a),
            Cond::OilBarrel => fio_entities::prop::oil_barrel_variant(&text_of(b, "model_path", "")).is_some(),
        }
    }
}

/// One control of a tab.
#[derive(Clone, Copy, Debug)]
pub enum Field {
    /// A checkbox. `invert`: ticked means the key is false (Glowing is
    /// `not glow_off`).
    Check { key: &'static str, label: &'static str, default: bool, invert: bool, tip: &'static str },
    /// A combo of `(stored, shown)` choices.
    Choice {
        key: &'static str,
        label: &'static str,
        items: &'static [(&'static str, &'static str)],
        default: &'static str,
        tip: &'static str,
    },
    /// A combo of numbers: the choice nearest the value shows.
    Nearest { key: &'static str, label: &'static str, items: &'static [(&'static str, f64)], default: f64, tip: &'static str },
    /// A line of text, stored trimmed.
    Line { key: &'static str, label: &'static str, placeholder: &'static str, tip: &'static str },
    /// A `QLineEdit` holding a number: `float(text)`, or `default` empty.
    Number { key: &'static str, label: &'static str, default: f64 },
    /// A spin box. `int`: whole numbers, stored as an int unless `float`.
    Spin {
        key: &'static str,
        label: &'static str,
        min: f64,
        max: f64,
        step: f64,
        decimals: usize,
        suffix: &'static str,
        default: f64,
        store: Store,
        tip: &'static str,
    },
    /// A slider and its value (`_make_slider`): `lo..=hi` in steps of one,
    /// the value being the step over `scale`.
    Slider {
        key: &'static str,
        label: &'static str,
        lo: i64,
        hi: i64,
        scale: f64,
        default: f64,
        decimals: usize,
        tip: &'static str,
    },
    /// X, Y, Z (`_vec3_row`).
    Vec3 { key: &'static str, label: &'static str, default: [f64; 3] },
    /// A colour button, stored as three 0..1 floats.
    Colour { key: &'static str, label: &'static str, default: [f64; 3] },
    /// The brush's one colour (`colour`, or a console `tint`), with Reset
    /// when `reset`.
    BrushColour { label: &'static str, reset: bool, tip: &'static str },
    /// The actor checkboxes (`engine.actor_filters`) of a list key.
    Actors { key: &'static str, default: &'static [&'static str] },
    /// The path node names, editable (`_pathnode_combo`); `(none)` is "".
    PathNode { key: &'static str, label: &'static str },
    /// A physics brush's Mass (kg): sets its density.
    Mass,
    /// Water's Caustics combo, Reach and Strength.
    Caustics,
    /// Water's Direction checkbox, its N/S/E/W and Flow Speed.
    Flow,
    /// A slider of 0..100 per cent, stored as 0..1 (the Shake's Intensity).
    Percent { key: &'static str, label: &'static str, default: f64, tip: &'static str },
    /// An editable combo of `items` (and the current value when it is none
    /// of them); `(none)` is "".
    Pick { key: &'static str, label: &'static str, items: &'static [&'static str], tip: &'static str },
    /// A monster's type, then its sprite variant.
    MonsterType,
    /// A monster's patrol node: the path nodes it may use, the others
    /// greyed with what they want.
    PatrolNode,
    /// A path node's Next Node: the others, not itself.
    NextNode,
    /// A camera's cutscene file (`cutscenes/*.json`).
    Cutscene,
    /// A colour swatch stored as three 0..255 ints
    /// (`add_color_picker_widget`).
    Rgb255 { key: &'static str, label: &'static str, default: [u8; 3] },
    /// "Attach to Mover": a checkbox showing the Parent Mover combo
    /// (`_build_attach_to_mover`).
    AttachMover,
    /// A light's "Follow Path": a checkbox showing Path Start, Path Speed
    /// and Start moving with Play (`_build_follow_path`).
    FollowPath,
    /// A picture under the project's `assets`: its name (read-only),
    /// Browse... and Clear. The list starts in `dir` (`fallback` when that
    /// is missing); the stored name has `strip` taken off the front.
    Asset {
        key: &'static str,
        label: &'static str,
        dir: &'static str,
        fallback: &'static str,
        exts: &'static [&'static str],
        strip: &'static str,
        placeholder: &'static str,
        tip: &'static str,
    },
    /// The u0 v0 u1 v1 boxes of a light's `colour_region`.
    Region,
    /// A line of text stored as typed (a decal's words).
    Text { key: &'static str, label: &'static str, placeholder: &'static str, tip: &'static str },
    /// A slider of `lo..=hi` per cent stored as hundredths, its value shown
    /// as a percentage (`+` signed when `signed`).
    PercentSlider { key: &'static str, label: &'static str, lo: i64, hi: i64, default: f64, signed: bool, tip: &'static str },
    /// A Tint swatch of 0..1 floats with Reset to white (`_add_tint_widget`).
    Tint { key: &'static str, tip: &'static str },
    /// A decal's Font (`decal_text.font_names`).
    Font,
    /// A PlayerStart's "Start: Primary" box (`_build_player_start_primary`).
    StartPrimary,
    /// The primary PlayerStart's Sky image: None, Clouds, Space or a
    /// custom panorama (`_build_player_start_sky_image`).
    SkyImage,
    /// The primary PlayerStart's Sky cycle: what it is, Edit... and Clear
    /// (`sky_cycle_panel.build_sky_cycle_row`).
    SkyCycle,
    /// A spawner's Fire: the FIRE variant its Effects are made with
    /// (`spawn_properties.fire_texture`), while it spawns FIRE Effects.
    SpawnFire,
    /// A spawner's Monster Spawn Settings: type, variant and "random", in
    /// `spawn_properties`.
    SpawnMonster,
    /// A LogicState's store: Store name, Capacity and the Key / Type /
    /// Value / State table of its designer defaults
    /// (`_build_keyvalue_group`).
    KeyValue,
    /// A portal's Portal Target: the other portals, and "Select ->"
    /// (`_build_portal_target`).
    PortalTarget,
    /// A portal's Shimmer, its Pulse (Feather) and Rim Colour (Rim, or Show
    /// Rim) (`_build_portal_shimmer`).
    Shimmer,
    /// A plain line of text.
    Note(&'static str),
    /// A pointer elsewhere, blue and italic across the field column
    /// (`color: #88AAFF; font-style: italic`).
    Hint(&'static str),
    /// A warning across the field column, orange (`color: #FFAC1C`).
    Warn(&'static str),
    /// A collapsible section (`CollapsibleSection(title, expanded=True,
    /// count=rows)`).
    Section { title: &'static str, fields: &'static [Field] },
    /// A Prop's Representation: Model or Sprite (`render_mode` "model" or
    /// "billboard"), with what switching brings (`set_representation`).
    Representation,
    /// A Prop's Presets: the built-in models by name (another model by its
    /// file name) and Browse... (`add_model_path_widget`).
    ModelPreset,
    /// The Oil Barrel's Variant, shown for an Oil Barrel only.
    BarrelVariant,
    /// Three bare boxes (`add_vector3_widget`): typing one changes only
    /// that component on the rest of a selection.
    Vector { key: &'static str, label: &'static str },
    /// A sprite's width and height, 1 to 4096 (`sprite_size`).
    SpriteSize,
    /// A read-only path and "..." listing `dir`'s pictures; stored from the
    /// Fio root.
    File { key: &'static str, label: &'static str, dir: &'static str, exts: &'static [&'static str] },
    /// A plain Prop's Collision: Off, AABB, Mesh or Simplified, each a set
    /// of keys (`PROP_COLLISION_CHOICES`).
    PropCollision,
    /// `QGroupBox(title)` in `colour`.
    Group { title: &'static str, colour: [u8; 3], fields: &'static [Field] },
    /// Rows of another list, in place.
    Rows(&'static [Field]),
    /// Rows shown only when `cond` holds.
    When { cond: Cond, fields: &'static [Field] },
    /// Rows greyed out unless `cond` holds.
    Enabled { cond: Cond, fields: &'static [Field] },
}

/// How a spin box stores its value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Store {
    Float,
    Int,
}

// ---------------------------------------------------------------------------
// Reading the brush
// ---------------------------------------------------------------------------

/// `str(brush.get(key, default))` (an absent or null key is the default).
pub fn text_of(b: &Map, key: &str, default: &str) -> String {
    match b.get(key) {
        None | Some(Value::Null) => default.to_string(),
        Some(v) => py_str(v),
    }
}

/// A flag as Python reads one (hand-edited maps may hold "false" or "0").
pub fn flag(b: &Map, key: &str, default: bool) -> bool {
    match b.get(key) {
        None | Some(Value::Null) => default,
        Some(Value::Str(s)) => !matches!(s.trim().to_lowercase().as_str(), "false" | "0" | "no" | "off" | ""),
        Some(v) => v.truthy(),
    }
}

/// `float(brush.get(key, default))`, the default when that fails.
pub fn number(b: &Map, key: &str, default: f64) -> f64 {
    match b.get(key) {
        Some(Value::Int(i)) => *i as f64,
        Some(Value::Float(f)) if f.is_finite() => *f,
        Some(Value::Bool(x)) => *x as i64 as f64,
        Some(Value::Str(s)) => s.trim().parse().ok().filter(|f: &f64| f.is_finite()).unwrap_or(default),
        _ => default,
    }
}

/// Three numbers (a missing or short list is the default).
pub fn vec3(b: &Map, key: &str, default: [f64; 3]) -> [f64; 3] {
    match b.get(key).and_then(Value::as_array) {
        Some(a) if a.len() >= 3 => {
            let n = |v: &Value| v.as_f64().unwrap_or(0.0);
            [n(&a[0]), n(&a[1]), n(&a[2])]
        }
        _ => default,
    }
}

/// `actor_filters.parse(brush.get(key), default)`, in `ACTORS` order.
pub fn actors(b: &Map, key: &str, default: &[&'static str]) -> Vec<&'static str> {
    let names: Vec<String> = match b.get(key) {
        None | Some(Value::Null) => return ACTORS.iter().copied().filter(|a| default.contains(a)).collect(),
        Some(Value::Str(s)) => s.replace(',', " ").split_whitespace().map(str::to_string).collect(),
        Some(Value::Array(a)) => a.iter().map(py_str).collect(),
        Some(_) => return ACTORS.iter().copied().filter(|a| default.contains(a)).collect(),
    };
    let found: Vec<&str> = names
        .iter()
        .filter_map(|n| match n.trim().to_lowercase().as_str() {
            "player" | "players" => Some("player"),
            "props" | "prop" | "prop_physics" | "physics" | "physics_props" | "physics props" => Some("props"),
            "monsters" | "monster" => Some("monsters"),
            _ => None,
        })
        .collect();
    ACTORS.iter().copied().filter(|a| found.contains(a)).collect()
}

/// `actor_filters.ACTORS` and their `LABELS`.
pub const ACTORS: [&str; 3] = ["player", "props", "monsters"];
pub const ACTOR_LABELS: [&str; 3] = ["Player", "Physics Props", "Monsters"];
const ACTOR_TIPS: [&str; 3] = [
    "Allow the player to activate this trigger",
    "Allow physics props (prop_physics) to activate this trigger. A plain Prop is scenery and never does.",
    "Allow monsters to activate this trigger",
];

/// The tooltip of an actor checkbox.
pub fn actor_tip(i: usize) -> &'static str {
    ACTOR_TIPS[i]
}

/// `MainWindow.brush_colour`: its tint if set, else its colour, 0..1.
pub fn brush_colour(b: &Map) -> [f64; 3] {
    let v = b.get("tint").filter(|v| v.truthy()).or_else(|| b.get("colour"));
    normalize_color(v, [0.8, 0.8, 0.8])
}

/// `constants.normalize_color(rgb, default)`: three 0..1 components (one
/// above 1 is read as 0..255), or `default` for a missing or malformed one.
pub fn normalize_color(rgb: Option<&Value>, default: [f64; 3]) -> [f64; 3] {
    let Some(Value::Array(a)) = rgb else { return default };
    if a.len() < 3 {
        return default;
    }
    let mut out = [0.0; 3];
    for (o, v) in out.iter_mut().zip(a) {
        let c = fio_geometry::py::num(v).unwrap_or(0.0);
        *o = if c > 1.0 { c / 255.0 } else { c };
    }
    out
}

/// A 0..255 colour (`thing.properties.get(key) or default`).
pub fn rgb255(b: &Map, key: &str, default: [u8; 3]) -> [u8; 3] {
    match b.get(key).and_then(Value::as_array) {
        Some(list) if list.len() >= 3 => {
            let mut out = default;
            for (o, v) in out.iter_mut().zip(list) {
                if let Some(x) = v.as_f64() {
                    *o = x.round().clamp(0.0, 255.0) as u8;
                }
            }
            out
        }
        _ => default,
    }
}

/// The colour a colour button shows (`_update_color_button`: above 1 is
/// 0..255).
pub fn colour_of(b: &Map, key: &str, default: [f64; 3]) -> [f64; 3] {
    let c = vec3(b, key, default);
    if c.iter().any(|x| *x > 1.0) {
        [c[0] / 255.0, c[1] / 255.0, c[2] / 255.0]
    } else {
        c
    }
}

/// The path node names (`_pathnode_combo`), `(none)` first.
pub fn path_nodes(world: &fio_world::World) -> Vec<String> {
    let mut out = vec!["(none)".to_string()];
    for (r, kind) in world.things.kind.iter().enumerate() {
        if crate::props::token(kind) == "pathnode" {
            let n = world.things.props[r].get("name").map(py_str).unwrap_or_default();
            if !n.is_empty() {
                out.push(n);
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Writing the brush
// ---------------------------------------------------------------------------

/// Set `key` to `value` on the working brush, with what Python's handler
/// does besides. `Err`: refused, with the reason (a toast in Python).
pub fn set(b: &mut Map, key: &str, value: Value) -> Result<(), String> {
    match key {
        // _on_action_changed: Hurt ticks "Hurts on contact"; leaving Hurt
        // unticks it.
        "trigger_action" => {
            let was_hurt = text_of(b, "trigger_action", "target") == "hurt";
            let hurt = value.as_str() == Some("hurt");
            b.insert(key, value);
            if hurt {
                set_hurt(b, true);
            } else if was_hurt {
                b.insert("hurt", Value::Bool(false));
            }
        }
        // on_hurt_changed.
        "hurt" => set_hurt(b, value.truthy()),
        // _disable_trigger_damage_if_props: a trigger the props set off
        // deals no damage.
        "trigger_filters" => {
            let props = value.as_array().is_some_and(|a| a.iter().any(|v| v.as_str() == Some("props")));
            b.insert(key, value);
            if props && flag(b, "hurt", false) {
                b.insert("hurt", Value::Bool(false));
            }
        }
        // on_door_needs_key_changed.
        "door_needs_key" => {
            let on = value.truthy();
            b.insert(key, value);
            if on && !b.get("door_key_name").is_some_and(Value::truthy) {
                b.insert("door_key_name", Value::Str(DEFAULT_KEY_NAME.into()));
            }
        }
        // The mover's on_rotate: a rotating mover does not travel.
        "rotate" => {
            let on = value.truthy();
            b.insert(key, value);
            let dir = if on { [0.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
            b.insert("direction", floats(dir));
        }
        // MainWindow.set_brush_colour: the one colour; a console tint goes.
        "colour" => {
            if let Some(why) = kinds::refusal(b, Kind::Colour) {
                return Err(why.to_string());
            }
            b.insert(key, value);
            b.remove("tint");
        }
        _ => {
            b.insert(key, value);
        }
    }
    Ok(())
}

fn set_hurt(b: &mut Map, on: bool) {
    b.insert("hurt", Value::Bool(on));
    if on && !b.contains_key("hurt_amount") {
        b.insert("hurt_amount", Value::Int(10));
    }
}

/// Set `key` on an entity's properties, with what Python's handler does
/// besides.
pub fn set_thing(p: &mut Map, key: &str, value: Value) {
    use fio_entities::prop::{is_physics_setting, PROP_PHYSICS_TYPE, PROP_TYPE};
    let ty = p.get("type").and_then(Value::as_str).unwrap_or("");
    let physics = ty == PROP_PHYSICS_TYPE;
    // update_object_prop: whether a Prop has physics is what it is, not a
    // setting, and a plain Prop is scenery (a preset bringing physics, the
    // Ball, leaves it be).
    if (ty == PROP_TYPE || physics) && (key == "physics_enabled" || (is_physics_setting(key) && !physics)) {
        return;
    }
    match key {
        // A prop_physics always collides as its Simplified shape.
        "collision_shape" if physics => {
            p.insert(key, Value::Str(fio_entities::prop::PROP_PHYSICS_COLLISION_SHAPE.into()));
        }
        // Its mass goes with its volume.
        "scale" if physics => {
            let old = p.get("scale").cloned();
            p.insert(key, value);
            fio_entities::prop::rescale_mass(p, old.as_ref());
        }
        // on_type_changed: the type's sprite size, no variant.
        "monster_type" => {
            let (w, h) = match value.as_str() {
                Some("human") => (128, 192),
                Some("flying") => (160, 160),
                _ => (128, 128),
            };
            p.insert(key, value);
            p.insert("sprite_width", Value::Int(w));
            p.insert("sprite_height", Value::Int(h));
            p.insert("variant", Value::Str("<None>".into()));
        }
        // update_visibility: a spawner of anything but monsters keeps no
        // monster settings.
        "spawn_type" => {
            let monster = value.as_str() == Some("Monster");
            p.insert(key, value);
            if !monster && p.get(SPAWNED).and_then(Value::as_object).is_some_and(|m| ["monster_type", "variant", "random"].iter().any(|k| m.contains_key(k))) {
                set_spawned(p, |sp| remove(sp, &["monster_type", "variant", "random"]));
            }
        }
        // _on_patrol: no patrol, no target.
        "patrol" => {
            let on = value.truthy();
            p.insert(key, value);
            if !on {
                p.insert("patrol_target", Value::Str(String::new()));
            }
        }
        _ => {
            p.insert(key, value);
        }
    }
}

/// A spawner's settings for what it makes.
pub const SPAWNED: &str = "spawn_properties";

/// `FIRE_VARIANTS`: (shown, GIF path).
pub const FIRE_VARIANTS: [(&str, &str); 5] = [
    ("Fire 01", "assets/textures/effects/fire01.gif"),
    ("Fire 02", "assets/textures/effects/fire02.gif"),
    ("Fire 03", "assets/textures/effects/fire03.gif"),
    ("Fire 04", "assets/textures/effects/fire04.gif"),
    ("Fire 05", "assets/textures/effects/fire05.gif"),
];

/// A spawner's `spawn_properties` (an empty one when it has none).
pub fn spawned(p: &Map) -> Map {
    p.get(SPAWNED).and_then(Value::as_object).cloned().unwrap_or_default()
}

/// Write `spawn_properties` back, changed by `f`.
pub fn set_spawned(p: &mut Map, f: impl FnOnce(&mut Map)) {
    let mut sp = spawned(p);
    f(&mut sp);
    p.insert(SPAWNED, Value::Object(sp));
}

/// Whether the Fire row shows: the spawner makes Effects, FIRE ones.
pub fn spawns_fire(p: &Map) -> bool {
    text_of(p, "spawn_type", "").to_lowercase() == "effect" && text_of(&spawned(p), "effect_type", "FIRE").to_uppercase() == "FIRE"
}

/// `MONSTER_TYPES` and `MONSTER_VARIANTS`.
pub const MONSTER_TYPES: [&str; 2] = ["human", "flying"];
pub fn monster_variants(kind: &str) -> &'static [&'static str] {
    match kind {
        "human" | "flying" => &["<None>", "variant1"],
        _ => &["<None>"],
    }
}

/// What a thing's page needs from the World: the path nodes' names with
/// what each accepts (`affects_type`), and the cutscene files.
#[derive(Clone, Debug, Default)]
pub struct Lists {
    pub nodes: Vec<(String, String)>,
    pub cutscenes: Vec<String>,
    /// The named movers and where each is (`is_mover` brushes).
    pub movers: Vec<(String, [f64; 3])>,
    /// A decal page's fonts (`font_names`).
    pub fonts: Vec<String>,
}

impl Lists {
    pub fn of(world: &fio_world::World, root: &std::path::Path, cutscenes: bool) -> Lists {
        let mut nodes = Vec::new();
        for (r, kind) in world.things.kind.iter().enumerate() {
            if crate::props::token(kind) == "pathnode" {
                let p = &world.things.props[r];
                let n = p.get("name").map(py_str).unwrap_or_default();
                if !n.is_empty() {
                    let a = text_of(p, "affects_type", "both").trim().to_lowercase();
                    let a = if matches!(a.as_str(), "human" | "flying" | "both") { a } else { "both".into() };
                    nodes.push((n, a));
                }
            }
        }
        let mut files = Vec::new();
        if cutscenes {
            if let Ok(dir) = std::fs::read_dir(root.join("cutscenes")) {
                for e in dir.flatten() {
                    let name = e.file_name().to_string_lossy().to_string();
                    if name.ends_with(".json") {
                        files.push(format!("cutscenes/{name}"));
                    }
                }
            }
            files.sort();
        }
        let mut movers = Vec::new();
        for (r, b) in world.brushes.records.iter().enumerate() {
            if b.get("is_mover").is_some_and(Value::truthy) {
                let n = b.get("name").map(py_str).unwrap_or_default();
                if !n.is_empty() {
                    let p = world.brushes.pos[r];
                    movers.push((n, [p.x, p.y, p.z]));
                }
            }
        }
        Lists { nodes, cutscenes: files, movers, fonts: Vec::new() }
    }

    /// The path node names a light may start along: sorted, once each.
    pub fn light_path_nodes(&self) -> Vec<String> {
        let mut names: Vec<String> = self.nodes.iter().map(|(n, _)| n.clone()).collect();
        names.sort();
        names.dedup();
        names
    }
}

/// Attach `p` (at `pos`) to the mover `name` (`_build_attach_to_mover`'s
/// on_changed): "" detaches; a mover found sets the offset from it, one
/// missing keeps the offset there is.
pub fn attach_to_mover(p: &mut Map, name: &str, pos: [f64; 3], movers: &[(String, [f64; 3])]) {
    if name.is_empty() {
        p.insert("parent_mover", Value::Str(String::new()));
        p.insert("parent_offset", floats([0.0; 3]));
        return;
    }
    p.insert("parent_mover", Value::Str(name.into()));
    if let Some((_, m)) = movers.iter().find(|(n, _)| n == name) {
        p.insert("parent_offset", floats([pos[0] - m[0], pos[1] - m[1], pos[2] - m[2]]));
    }
}

/// `engine.texture_light`: the property, region and gain keys.
pub const TEXTURE_COLOUR: &str = "colour_from_texture";
pub const REGION: &str = "colour_region";
pub const GAIN: &str = "colour_gain";
pub const MAX_GAIN: f64 = 64.0;

/// `texture_light.region_of`: `(u0, v0, u1, v1)` of a stored region, or
/// None for the whole picture (absent or unreadable).
pub fn region_of(value: Option<&Value>) -> Option<[f64; 4]> {
    let list = value?.as_array()?;
    if list.len() < 4 {
        return None;
    }
    let mut r = [0.0; 4];
    for (o, v) in r.iter_mut().zip(list) {
        *o = v.as_f64()?.clamp(0.0, 1.0);
    }
    if r[2] < r[0] {
        r.swap(0, 2);
    }
    if r[3] < r[1] {
        r.swap(1, 3);
    }
    if r == [0.0, 0.0, 1.0, 1.0] {
        return None;
    }
    Some(r.map(|v| (v * 10000.0).round() / 10000.0))
}

/// What `set_region` stores for the boxes `values`: the region, or "" for
/// the whole picture.
pub fn region_value(values: [f64; 4]) -> Value {
    let rounded = Value::Array(values.iter().map(|v| Value::Float((v * 1000.0).round() / 1000.0)).collect());
    match region_of(Some(&rounded)) {
        Some(r) => Value::Array(r.iter().map(|v| Value::Float(*v)).collect()),
        None => Value::Str(String::new()),
    }
}

/// The pictures under `root/dir` with one of `exts`, as paths relative to
/// `root` with `/` (what `_normalise_project_asset_path` stores), sorted.
pub fn asset_files(root: &std::path::Path, dir: &str, exts: &[&str]) -> Vec<String> {
    fn walk(root: &std::path::Path, at: &std::path::Path, exts: &[&str], out: &mut Vec<String>) {
        let Ok(entries) = std::fs::read_dir(at) else { return };
        for e in entries.flatten() {
            let path = e.path();
            if path.is_dir() {
                walk(root, &path, exts, out);
            } else {
                let ext = path.extension().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();
                if exts.contains(&ext.as_str()) {
                    if let Ok(rel) = path.strip_prefix(root) {
                        out.push(rel.to_string_lossy().replace('\\', "/"));
                    }
                }
            }
        }
    }
    let mut out = Vec::new();
    walk(root, &root.join(dir), exts, &mut out);
    out.sort_by_key(|s| s.to_lowercase());
    out
}

/// The light-path defaults (`engine.light_paths`).
pub const PATH_SPEED: f64 = 64.0;
pub const MAX_PATH_SPEED: f64 = 100000.0;

/// Take `keys` off the brush (`_remove_object_props`).
pub fn remove(b: &mut Map, keys: &[&str]) {
    for k in keys {
        b.remove(k);
    }
}

/// `[x, y, z]` as floats.
pub fn floats(v: [f64; 3]) -> Value {
    Value::Array(v.iter().map(|x| Value::Float(*x)).collect())
}

/// Water's Caustics choice (`_add_water_caustics_row.chosen`): Off takes
/// the caustic keys off; another sets it, and reach and strength when not
/// their defaults.
pub fn set_caustics(b: &mut Map, choice: &str, reach: f64, strength: f64) {
    if choice == "off" {
        remove(b, &["water_caustics", "caustic_reach", "caustic_strength"]);
        return;
    }
    b.insert("water_caustics", Value::Str(choice.into()));
    if reach != CAUSTIC_REACH {
        b.insert("caustic_reach", Value::Float(reach));
    }
    if strength != CAUSTIC_STRENGTH {
        b.insert("caustic_strength", Value::Float(strength));
    }
}

/// Water's Direction box (`_add_water_flow_rows.toggled`).
pub fn set_flow(b: &mut Map, on: bool, direction: &str, speed: f64) {
    if on {
        b.insert("water_flow", Value::Str(direction.into()));
        b.insert("water_flow_speed", Value::Float(speed));
    } else {
        remove(b, &["water_flow", "water_flow_speed"]);
    }
}

/// `water_caustics.mode_of` as its choice: off, top, side or both.
pub fn caustics_of(b: &Map) -> &'static str {
    match b.get("water_caustics") {
        Some(Value::Bool(true)) => "top",
        Some(Value::Str(s)) => match s.trim().to_lowercase().as_str() {
            "top" | "up" => "top",
            "side" | "sides" => "side",
            "both" => "both",
            _ => "off",
        },
        _ => "off",
    }
}

/// `reach_of` / `strength_of`: clamped, the default when unreadable.
pub fn caustic_reach(b: &Map) -> f64 {
    number(b, "caustic_reach", CAUSTIC_REACH).clamp(16.0, 4096.0)
}
pub fn caustic_strength(b: &Map) -> f64 {
    number(b, "caustic_strength", CAUSTIC_STRENGTH).clamp(0.0, 8.0)
}

/// The water's flow: `Some(direction)` when it flows.
pub fn flow_of(b: &Map) -> Option<&'static str> {
    let d = b.get("water_flow").and_then(Value::as_str).map(|s| s.trim().to_uppercase())?;
    FLOW_DIRECTIONS.iter().copied().find(|x| **x == d)
}

/// `water_flow_speed(brush)`.
pub fn flow_speed(b: &Map) -> f64 {
    number(b, "water_flow_speed", 40.0).clamp(1.0, 256.0)
}

pub const CAUSTICS: [&str; 4] = ["off", "top", "side", "both"];
pub const CAUSTICS_SHOWN: [&str; 4] = ["Off", "Top", "Side", "Both"];
const CAUSTIC_REACH: f64 = 384.0;
const CAUSTIC_STRENGTH: f64 = 1.0;
pub const FLOW_DIRECTIONS: [&str; 4] = ["N", "S", "E", "W"];
/// `Prop.DEFAULT_KEY_NAME`.
pub const DEFAULT_KEY_NAME: &str = "blue_key";

// ---------------------------------------------------------------------------
// The tabs
// ---------------------------------------------------------------------------

const ORANGE: [u8; 3] = [0xF0, 0x80, 0x00];
const ONCE_MULTIPLE: &[(&str, &str)] = &[("Once", "Once"), ("Multiple", "Multiple")];
const TOUCH_USE: &[(&str, &str)] = &[("touch", "touch"), ("use", "use")];
const POLL: &[(&str, f64)] = &[("1.0 s", 1.0), ("0.5 s", 0.5), ("0.25 s", 0.25)];
const ACTIONS: &[(&str, &str)] = &[("target", "target"), ("hurt", "hurt"), ("teleport", "teleport")];
const SAVES: &[(&str, &str)] = &[("none", "none"), ("quicksave", "quicksave"), ("quickload", "quickload")];
const DOLLY_WAYS: &[(&str, &str)] =
    &[("auto", "Auto"), ("east", "East"), ("west", "West"), ("north", "North"), ("south", "South")];

/// `_create_trigger_tab`.
pub const TRIGGER: &[Field] = &[
    Field::Check { key: "show_aabb_bounds", label: "Show AABB", default: false, invert: false, tip: "" },
    Field::Choice { key: "trigger_type", label: "Trigger Type", items: ONCE_MULTIPLE, default: "Once", tip: "" },
    Field::Choice {
        key: "trigger_activation",
        label: "Activation",
        items: TOUCH_USE,
        default: "touch",
        tip: "touch — fires when player walks inside\nuse — fires when player presses E while inside",
    },
    Field::Nearest {
        key: "trigger_poll_interval",
        label: "Poll interval",
        items: POLL,
        default: 1.0,
        tip: "How often this trigger checks for collect_activation",
    },
    Field::When {
        cond: Cond::Is("trigger_activation", "use", "touch"),
        fields: &[Field::Line { key: "use_label", label: "Use Label", placeholder: "Activate", tip: "" }],
    },
    Field::Group {
        title: "Detection Filters",
        colour: [0x42, 0xA5, 0xF5],
        fields: &[Field::Actors { key: "trigger_filters", default: &["player"] }],
    },
    Field::Choice {
        key: "trigger_action",
        label: "Action",
        items: ACTIONS,
        default: "target",
        tip: "target — fire I/O outputs\nhurt — damage player\nteleport — move player to PathNode",
    },
    Field::Choice {
        key: "trigger_save",
        label: "Save",
        items: SAVES,
        default: "none",
        tip: "none — no save action\nquicksave — save the session to the quicksave slot when fired\nquickload — load the quicksave slot when fired",
    },
    Field::When {
        cond: Cond::Is("trigger_action", "teleport", "target"),
        fields: &[Field::PathNode { key: "target_node", label: "Target Node" }],
    },
    Field::Enabled {
        cond: Cond::Lacks("trigger_filters", &["player"], "props"),
        fields: &[Field::Group {
            title: "Damage",
            colour: ORANGE,
            fields: &[
                Field::Check { key: "hurt", label: "Hurts on contact", default: false, invert: false, tip: "" },
                Field::Enabled {
                    cond: Cond::On("hurt", false),
                    fields: &[Field::Spin {
                        key: "hurt_amount",
                        label: "Damage Amount",
                        min: 1.0,
                        max: 1000.0,
                        step: 1.0,
                        decimals: 0,
                        suffix: "",
                        default: 10.0,
                        store: Store::Int,
                        tip: "",
                    }],
                },
            ],
        }],
    },
    Field::Group {
        title: "Dolly Zoom",
        colour: ORANGE,
        fields: &[
            Field::Check {
                key: "dolly_zoom",
                label: "Dolly zoom while walking through",
                default: false,
                invert: false,
                tip: "The player's view widens as they walk towards the wall ahead,\nin the trigger's Direction, while they look down it; they keep\ncontrol. Once: the first walk through only. Multiple: every time.\nClassic and HD_High both draw it.",
            },
            Field::When {
                cond: Cond::On("dolly_zoom", false),
                fields: &[
                    Field::Choice {
                        key: "dolly_direction",
                        label: "Direction",
                        items: DOLLY_WAYS,
                        default: "auto",
                        tip: "Which way the walk runs: the corridor the player looks down.\nEast +X, West -X, North +Z, South -Z; the 2D views draw it as\norange arrows on the trigger. The effect fades while the player\nlooks away from it, and comes back when they look down it again.\nA set direction is also the way in: a player walking through the\nother way sets nothing off (no zoom, no outputs), and a Once\ntrigger is still to come.\nAuto: the trigger's long side, the way the player faces on entry.",
                    },
                    Field::Spin {
                        key: "dolly_strength",
                        label: "Strength",
                        min: 0.1,
                        max: 5.0,
                        step: 0.1,
                        decimals: 2,
                        suffix: "",
                        default: 2.0,
                        store: Store::Float,
                        tip: "1: the far wall keeps its size (the classic dolly zoom).\nAbove 1: the far wall shrinks as the player nears it -- the\ncorridor grows longer. Below 1: a gentler stretch.",
                    },
                    Field::Spin {
                        key: "dolly_max_fov",
                        label: "Max FOV",
                        min: 60.0,
                        max: 170.0,
                        step: 5.0,
                        decimals: 0,
                        suffix: "°",
                        default: 130.0,
                        store: Store::Float,
                        tip: "The widest the view goes (degrees).",
                    },
                    Field::Spin {
                        key: "dolly_ease_in",
                        label: "Ease In",
                        min: 0.0,
                        max: 4096.0,
                        step: 16.0,
                        decimals: 0,
                        suffix: " u",
                        default: 64.0,
                        store: Store::Float,
                        tip: "How far into the trigger the effect takes to come in (world units).",
                    },
                    Field::Spin {
                        key: "dolly_return_time",
                        label: "Return Time",
                        min: 0.0,
                        max: 10.0,
                        step: 0.1,
                        decimals: 2,
                        suffix: " s",
                        default: 0.6,
                        store: Store::Float,
                        tip: "Seconds back to the player's own view after they step out.",
                    },
                ],
            },
        ],
    },
];

/// `_create_mover_tab`.
pub const MOVER: &[Field] = &[
    Field::Enabled {
        cond: Cond::Off("rotate", false),
        fields: &[
            Field::Number { key: "speed", label: "Speed", default: 64.0 },
            Field::Number { key: "distance", label: "Distance", default: 128.0 },
            Field::Vec3 { key: "direction", label: "Direction", default: [0.0, 1.0, 0.0] },
        ],
    },
    Field::Group {
        title: "PathNode Waypoint",
        colour: [0x26, 0xA6, 0x9A],
        fields: &[Field::PathNode { key: "path_target", label: "Path Target" }],
    },
    Field::Group {
        title: "Options",
        colour: ORANGE,
        fields: &[
            Field::Check { key: "start_on", label: "Start moving immediately", default: false, invert: false, tip: "" },
            Field::Check {
                key: "rotate",
                label: "Rotate continuously (func_rotating)",
                default: false,
                invert: false,
                tip: "",
            },
            Field::When {
                cond: Cond::On("rotate", false),
                fields: &[Field::Vec3 { key: "rot_axis", label: "", default: [0.0, 1.0, 0.0] }],
            },
        ],
    },
];

const DOOR_MODES: &[(&str, &str)] = &[("slide", "Slide"), ("swing", "Swing (hinged)")];
const DOOR_WAYS: &[(&str, &str)] =
    &[("up", "up"), ("down", "down"), ("north", "north"), ("south", "south"), ("east", "east"), ("west", "west")];
const HINGES: &[(&str, &str)] = &[("min", "-X / -Z end"), ("max", "+X / +Z end")];
const SIDES: &[(&str, &str)] =
    &[("away", "Away from the opener"), ("positive", "Towards +X / +Z"), ("negative", "Towards -X / -Z")];
const KEYS: &[(&str, &str)] =
    &[("blue_key", "blue_key"), ("red_key", "red_key"), ("yellow_key", "yellow_key"), ("custom", "custom")];

/// `_create_door_tab`.
pub const DOOR: &[Field] = &[
    Field::Choice {
        key: "door_mode",
        label: "Mode",
        items: DOOR_MODES,
        default: "slide",
        tip: "Slide: the leaf moves along Open Direction.\nSwing: it turns on a hinge at one end of its\nlong side, like a real door.",
    },
    Field::When {
        cond: Cond::Isnt("door_mode", "swing", "slide"),
        fields: &[
            Field::Choice { key: "door_direction", label: "Open Direction", items: DOOR_WAYS, default: "up", tip: "" },
            Field::Number { key: "door_distance", label: "Open Distance", default: 128.0 },
            Field::Number { key: "door_lip", label: "Lip (stay closed)", default: 8.0 },
        ],
    },
    Field::Number { key: "door_speed", label: "Speed", default: 64.0 },
    Field::When {
        cond: Cond::Is("door_mode", "swing", "slide"),
        fields: &[
            Field::Choice {
                key: "door_hinge",
                label: "Hinge",
                items: HINGES,
                default: "min",
                tip: "The end of the leaf's long side it hangs from.",
            },
            Field::Spin {
                key: "door_swing_angle",
                label: "Swing Angle",
                min: 1.0,
                max: 180.0,
                step: 1.0,
                decimals: 0,
                suffix: "°",
                default: 90.0,
                store: Store::Float,
                tip: "How wide it opens.",
            },
            Field::Choice {
                key: "door_swing_side",
                label: "Opens",
                items: SIDES,
                default: "away",
                tip: "Away: it swings away from whoever opens it (a\ndouble-acting door). Or always the one way.",
            },
        ],
    },
    Field::Line {
        key: "door_link",
        label: "Linked Doors",
        placeholder: "e.g. lobby_doors",
        tip: "Doors with the same link give way together: when one reopens for a player, every closing door of the link does.",
    },
    Field::Group {
        title: "Door Options",
        colour: ORANGE,
        fields: &[
            Field::Check {
                key: "door_auto_open",
                label: "Auto-open when player is near",
                default: false,
                invert: false,
                tip: "",
            },
            Field::Check {
                key: "door_locked",
                label: "Locked (requires trigger to open)",
                default: false,
                invert: false,
                tip: "",
            },
            Field::Check { key: "door_needs_key", label: "Requires key to open", default: false, invert: false, tip: "" },
            Field::When {
                cond: Cond::On("door_needs_key", false),
                fields: &[Field::Choice { key: "door_key_name", label: "Key Name", items: KEYS, default: "blue_key", tip: "" }],
            },
        ],
    },
];

const SHAPES: &[(&str, &str)] = &[("mesh", "Mesh"), ("aabb", "AABB")];

const fn unit_spin(key: &'static str, label: &'static str, default: f64, tip: &'static str) -> Field {
    Field::Spin { key, label, min: 0.0, max: 1.0, step: 0.05, decimals: 2, suffix: "", default, store: Store::Float, tip }
}
const fn damping(key: &'static str, label: &'static str, default: f64, tip: &'static str) -> Field {
    Field::Spin { key, label, min: 0.0, max: 100.0, step: 0.01, decimals: 3, suffix: "", default, store: Store::Float, tip }
}

/// `_create_physics_tab`.
pub const PHYSICS: &[Field] = &[
    Field::Mass,
    Field::Spin {
        key: "physics_density",
        label: "Density",
        min: 0.0,
        max: 10000.0,
        step: 0.1,
        decimals: 3,
        suffix: "",
        default: 1.0,
        store: Store::Float,
        tip: "How heavy for its size: 1 is the standard (a 64-unit cube weighs 20 kg). The mass above is this times the brush's volume.",
    },
    Field::Choice {
        key: "physics_collision",
        label: "Collision Shape",
        items: SHAPES,
        default: "mesh",
        tip: "Mesh: the brush's own shape, clipped faces and all (an unclipped brush is its box either way).\nAABB: the box around the brush.",
    },
    Field::Check {
        key: "physics_solid",
        label: "Solid",
        default: true,
        invert: false,
        tip: "Collide with it: the player and other bodies cannot pass through.",
    },
    Field::Check { key: "physics_gravity", label: "Gravity", default: true, invert: false, tip: "World gravity pulls it down." },
    unit_spin("physics_friction", "Friction", 0.55, "0 slides freely, 1 grips hard."),
    unit_spin(
        "physics_bounciness",
        "Bounciness",
        0.0,
        "Share of its speed it keeps when it hits something. Mass takes it away: from mass 10 it does not bounce.",
    ),
    damping("physics_linear_damping", "Linear Damping", 0.08, "How fast its speed dies away."),
    damping("physics_angular_damping", "Angular Damping", 0.12, "How fast its spin dies away."),
    Field::Check {
        key: "physics_rolls",
        label: "Rolls like a ball",
        default: false,
        invert: false,
        tip: "Collides and rolls as the ball inside its box.",
    },
    Field::Check {
        key: "physics_topples",
        label: "Falls over like a barrel",
        default: false,
        invert: false,
        tip: "Knocked hard enough it goes over and lies on its side.",
    },
];

const GRAVITY_WAYS: &[(&str, &str)] =
    &[("down", "Down"), ("up", "Up"), ("north", "North"), ("south", "South"), ("east", "East"), ("west", "West")];

/// `_create_gravity_tab`.
pub const GRAVITY: &[Field] = &[
    Field::Choice {
        key: "gravity_direction",
        label: "Direction",
        items: GRAVITY_WAYS,
        default: "down",
        tip: "The way things fall inside the volume. Down is the world's own; Up stands the player on the ceiling; North, South, East and West make that wall the floor.",
    },
    Field::Spin {
        key: "gravity_strength",
        label: "Strength",
        min: 0.0,
        max: 8.0,
        step: 0.1,
        decimals: 2,
        suffix: "",
        default: 1.0,
        store: Store::Float,
        tip: "How hard gravity pulls inside the volume, as a share of the world's: 1 is normal, 0.5 half, 0 is zero-g (everything floats, inside the volume only).",
    },
    Field::Check {
        key: "gravity_enabled",
        label: "Enabled",
        default: true,
        invert: false,
        tip: "Off, the volume does nothing until its Enable (or Toggle) input turns it on.",
    },
    Field::Spin {
        key: "gravity_blend_time",
        label: "Blend Time",
        min: 0.0,
        max: 30.0,
        step: 0.1,
        decimals: 2,
        suffix: " s",
        default: 0.5,
        store: Store::Float,
        tip: "Seconds a change of direction or strength takes to come in (and the player's turn to the new floor). 0 is at once.",
    },
    Field::Check {
        key: "gravity_reorient",
        label: "Turn the player to the new floor",
        default: true,
        invert: false,
        tip: "On, the player's view rolls so the way gravity pulls is their down. Off, they fall that way but keep the world's up.",
    },
    Field::Note("Affects:"),
    Field::Check {
        key: "gravity_affects_player",
        label: "Player",
        default: true,
        invert: false,
        tip: "The player falls (and turns) the volume's way. Off, it passes through as if the volume were not there.",
    },
    Field::Check {
        key: "gravity_affects_monsters",
        label: "Monsters",
        default: true,
        invert: false,
        tip: "Monsters fall the volume's way. Off, it passes through as if the volume were not there.",
    },
    Field::Check {
        key: "gravity_affects_physics",
        label: "Physics",
        default: true,
        invert: false,
        tip: "Physics props and physics brushes fall the volume's way. Off, it passes through as if the volume were not there.",
    },
];

const fn slider(key: &'static str, label: &'static str, default: f64, tip: &'static str) -> Field {
    Field::Slider { key, label, lo: 0, hi: 100, scale: 100.0, default, decimals: 2, tip }
}
const fn ior(key: &'static str, default: f64, tip: &'static str) -> Field {
    Field::Slider { key, label: "Refraction", lo: 100, hi: 250, scale: 100.0, default, decimals: 2, tip }
}

/// `_create_glass_properties`.
pub const GLASS: &[Field] = &[Field::Group {
    title: "Glass Properties",
    colour: [0x00, 0xBF, 0xFF],
    fields: &[
        Field::Colour { key: "glass_color", label: "Tint Color", default: [0.9, 0.95, 1.0] },
        slider("glass_opacity", "Opacity", 0.3, ""),
        Field::Group {
            title: "Distortion Effects",
            colour: [0x87, 0xCE, 0xEB],
            fields: &[
                slider("glass_distortion", "Warp Strength", 0.5, "How much the view through glass is warped"),
                ior("glass_refraction", 1.5, "Index of refraction (1.0=air, 1.5=glass, 2.4=diamond)"),
                slider("glass_roughness", "Roughness", 0.0, "Surface roughness (0=clear, 1=frosted)"),
            ],
        },
        Field::Group {
            title: "Fresnel Effect",
            colour: [0x98, 0xFB, 0x98],
            fields: &[slider("glass_fresnel", "Intensity", 0.5, "Edge reflection intensity")],
        },
    ],
}];

/// `_add_emissive_rows`.
const fn emissive(tip: &'static str) -> [Field; 2] {
    [
        Field::Check { key: "emissive", label: "Emissive", default: false, invert: false, tip },
        Field::When {
            cond: Cond::On("emissive", false),
            fields: &[
                Field::Spin {
                    key: "emissive_intensity",
                    label: "Light Intensity",
                    min: 0.0,
                    max: 100.0,
                    step: 0.1,
                    decimals: 2,
                    suffix: "",
                    default: 1.0,
                    store: Store::Float,
                    tip: "How bright the emitted light is, as a Light's intensity.",
                },
                Field::Spin {
                    key: "emissive_radius",
                    label: "Light Radius",
                    min: 0.0,
                    max: 100000.0,
                    step: 16.0,
                    decimals: 2,
                    suffix: "",
                    default: 256.0,
                    store: Store::Float,
                    tip: "How far the emitted light reaches, in world units.",
                },
            ],
        },
    ]
}

const GLOW_EMISSIVE: [Field; 2] = emissive(
    "The brush lights its surroundings in the colour it glows: its tint,\nif it has one, else its colour. This is how neon is made.\nOff, the brush is not a light and costs nothing extra.",
);
const WATER_EMISSIVE: [Field; 2] = emissive(
    "The water glows in its Water Tint and lights its surroundings\nin that colour, from its surface: lava, toxic waste, a lit pool.\nOff, the water is not a light and costs nothing extra.",
);

/// `_create_glow_properties`.
pub const GLOW: &[Field] = &[Field::Group {
    title: "Glow Properties",
    colour: [0xFF, 0xD7, 0x00],
    fields: &[
        Field::BrushColour {
            label: "Glow Color",
            reset: false,
            tip: "The brush's colour -- the same setting as Appearance >\nBrush Colour and the Asset Browser's Tint button: what it\nglows in, and lights its surroundings with when Emissive.",
        },
        // _make_slider(.., 300, 1000): above 100 the slider holds the value
        // itself.
        Field::Slider { key: "glow_intensity", label: "Intensity", lo: 300, hi: 1000, scale: 1.0, default: 3.0, decimals: 2, tip: "" },
        Field::Check {
            key: "glow_off",
            label: "Glowing",
            default: false,
            invert: true,
            tip: "Whether the brush glows when the map starts. Off, it is drawn as an\nordinary brush in its colour and gives no light, until a GlowOn or\nToggleGlow input switches it on (GlowOff switches it off again).",
        },
        GLOW_EMISSIVE[0],
        GLOW_EMISSIVE[1],
    ],
}];

/// `_create_water_properties`.
pub const WATER: &[Field] = &[Field::Group {
    title: "Water Properties",
    colour: [0x00, 0xCE, 0xD1],
    fields: &[
        Field::Check {
            key: "water_high_quality",
            label: "High quality",
            default: true,
            invert: false,
            tip: "This water brush only.\nOn: depth-based colour, shoreline foam, caustics and reflections\nof the scene. Off: cheap water - waves, refraction and sky\nreflection only (faster).",
        },
        Field::Check { key: "water_plane", label: "Draw top surface only", default: false, invert: false, tip: "" },
        Field::Colour { key: "water_tint", label: "Water Tint", default: [0.0, 0.4, 0.6] },
        slider("water_opacity", "Opacity", 0.5, "Surface opacity"),
        WATER_EMISSIVE[0],
        WATER_EMISSIVE[1],
        Field::Caustics,
        Field::Group {
            title: "Distortion Effects",
            colour: [0x87, 0xCE, 0xEB],
            fields: &[
                slider("water_distortion", "Warp Strength", 0.5, "How much the view through water is warped"),
                ior("water_refraction", 1.333, "Index of refraction (1.00=air, 1.333=water, 1.50=glass)"),
                slider("water_roughness", "Roughness", 0.0, "Surface roughness (0=clear, 1=rough)"),
            ],
        },
        Field::Group {
            title: "Surface",
            colour: [0x48, 0xD1, 0xCC],
            fields: &[
                Field::Check { key: "water_wave_enabled", label: "Enable Waves", default: true, invert: false, tip: "" },
                slider("water_wave_height", "Wave Height", 0.5, "Amplitude of the waves"),
                slider(
                    "water_wave_spread",
                    "Wave Spacing",
                    1.0,
                    "How far apart the waves are. Left: tight, choppy water (the earlier look). Right: a broad, calm swell.",
                ),
                Field::Flow,
            ],
        },
    ],
}];

/// `_create_fog_properties`.
pub const FOG: &[Field] = &[Field::Group {
    title: "Fog Properties",
    colour: [0xB0, 0xC4, 0xDE],
    fields: &[
        Field::Colour { key: "fog_color", label: "Fog Color", default: [0.5, 0.6, 0.7] },
        Field::Number { key: "fog_density", label: "Density", default: 2.0 },
    ],
}];

/// `_create_appearance_tab`.
pub const APPEARANCE: &[Field] = &[Field::BrushColour { label: "Brush Colour", reset: true, tip: "" }];

// ---------------------------------------------------------------------------
// Entities' groups (`_build_*_group`), under their Properties rows
// ---------------------------------------------------------------------------

const PATROL_MODES: &[(&str, &str)] = &[("loop", "loop"), ("ping_pong", "ping_pong"), ("once", "once")];

/// `_build_monster_groups`: AI and Behaviour Flags.
pub const MONSTER: &[Field] = &[
    Field::Group {
        title: "AI",
        colour: ORANGE,
        fields: &[
            Field::Spin {
                key: "sight",
                label: "Hearing range",
                min: 0.0,
                max: 9999.0,
                step: 1.0,
                decimals: 0,
                suffix: " u",
                default: 512.0,
                store: Store::Int,
                tip: "Hearing range: how far away this monster hears gunfire and other\nnoise (further while it is alerted). Sight is a fixed 1024 units.",
            },
            Field::Check { key: "can_hear", label: "Can hear gunfire", default: false, invert: false, tip: "" },
            Field::Pick {
                key: "team",
                label: "Team",
                items: &["(none)", "1", "2", "3", "player"],
                tip: "Monsters on DIFFERENT teams are enemies",
            },
            Field::When {
                cond: Cond::Is("monster_type", "flying", "human"),
                fields: &[Field::Line {
                    key: "projectile_sprite",
                    label: "Projectile Sprite",
                    placeholder: "Default: assets/sprites/projectile.png",
                    tip: "",
                }],
            },
            Field::Check {
                key: "patrol",
                label: "Patrol",
                default: false,
                invert: false,
                tip: "Monster walks toward selected PathNode when player is not in sight",
            },
            Field::When {
                cond: Cond::On("patrol", false),
                fields: &[
                    Field::PatrolNode,
                    Field::Choice { key: "patrol_mode", label: "Patrol Mode", items: PATROL_MODES, default: "loop", tip: "" },
                ],
            },
        ],
    },
    Field::Group {
        title: "Behaviour Flags",
        colour: ORANGE,
        fields: &[
            Field::Check {
                key: "triggered",
                label: "Trigger",
                default: false,
                invert: false,
                tip: "Monster starts dormant — must be woken via I/O",
            },
            Field::Check {
                key: "wake_on_sight",
                label: "Wake when sees player",
                default: true,
                invert: false,
                tip: "Auto-wakes when player enters sight range",
            },
            Field::Check { key: "dead", label: "Dead", default: false, invert: false, tip: "Placed in dead/inactive state at level start" },
            Field::Check {
                key: "non_hostile",
                label: "Non-hostile",
                default: false,
                invert: false,
                tip: "Never chases or attacks the player: it patrols and\ninvestigates noises, as monsters do under notarget",
            },
            Field::Check {
                key: "portal_aware",
                label: "Portal awareness",
                default: false,
                invert: false,
                tip: "Follows path nodes it sees through portals",
            },
        ],
    },
];

const AFFECTS: &[(&str, &str)] = &[("human", "human"), ("flying", "flying"), ("both", "both")];

/// `_build_pathnode_group`.
pub const PATH_NODE: &[Field] = &[Field::Group {
    title: "Path Node",
    colour: [0x26, 0xA6, 0x9A],
    fields: &[
        Field::Spin {
            key: "radius",
            label: "Radius",
            min: 1.0,
            max: 99999.0,
            step: 16.0,
            decimals: 1,
            suffix: " u",
            default: 256.0,
            store: Store::Float,
            tip: "",
        },
        Field::Check { key: "show_radius", label: "Show radius", default: false, invert: false, tip: "" },
        Field::Choice {
            key: "affects_type",
            label: "Affects Type",
            items: AFFECTS,
            default: "both",
            tip: "Which monster types may use this node",
        },
        Field::NextNode,
        Field::Spin {
            key: "wait_time",
            label: "Wait Time",
            min: 0.0,
            max: 9999.0,
            step: 0.5,
            decimals: 1,
            suffix: " sec",
            default: 0.0,
            store: Store::Float,
            tip: "How long a monster pauses at this node",
        },
        Field::Spin {
            key: "speed",
            label: "Speed",
            min: 0.01,
            max: 10.0,
            step: 0.25,
            decimals: 2,
            suffix: "×",
            default: 1.0,
            store: Store::Float,
            tip: "Speed multiplier for entities heading toward this node",
        },
    ],
}];

/// `_build_logic_camera_group`.
pub const LOGIC_CAMERA: &[Field] = &[Field::Group {
    title: "Cinematic Camera",
    colour: [0x42, 0xA5, 0xF5],
    fields: &[
        Field::Cutscene,
        Field::PathNode { key: "path_target", label: "Path Target" },
        Field::Spin {
            key: "speed",
            label: "Speed",
            min: 1.0,
            max: 9999.0,
            step: 10.0,
            decimals: 1,
            suffix: " u/s",
            default: 200.0,
            store: Store::Float,
            tip: "",
        },
        Field::Spin {
            key: "fov_override",
            label: "FOV Override",
            min: 0.0,
            max: 179.0,
            step: 5.0,
            decimals: 1,
            suffix: "°",
            default: 0.0,
            store: Store::Float,
            tip: "Override FOV during sequence. 0 = use default.",
        },
        Field::Check {
            key: "look_ahead",
            label: "Look at next node",
            default: true,
            invert: false,
            tip: "Camera smoothly faces the next PathNode",
        },
        Field::Spin {
            key: "lookat_return_time",
            label: "LookAt Return",
            min: 0.0,
            max: 3600.0,
            step: 0.5,
            decimals: 1,
            suffix: " sec",
            default: 5.0,
            store: Store::Float,
            tip: "LookAt focus duration. 0 = remain focused forever.",
        },
    ],
}];

/// `_build_shake_group`.
pub const SHAKE: &[Field] = &[Field::Group {
    title: "Shake",
    colour: ORANGE,
    fields: &[
        Field::Percent {
            key: "intensity",
            label: "Intensity",
            default: 0.5,
            tip: "How hard it shakes the screen. Purely visual: the view wobbles; the player, physics and the world do not move.",
        },
        Field::Spin {
            key: "duration",
            label: "Duration",
            min: 0.05,
            max: 10.0,
            step: 0.1,
            decimals: 2,
            suffix: " s",
            default: 1.0,
            store: Store::Float,
            tip: "How long it lasts, dying away to nothing.",
        },
    ],
}];

/// `sorted(ENTITY_TYPES)`: what a spawner may make.
const SPAWN_TYPES: &[(&str, &str)] = &[
    ("Decal", "Decal"),
    ("Effect", "Effect"),
    ("LevelChanger", "LevelChanger"),
    ("Light", "Light"),
    ("LightVolume", "LightVolume"),
    ("LogicCamera", "LogicCamera"),
    ("LogicCommand", "LogicCommand"),
    ("LogicGate", "LogicGate"),
    ("LogicRelay", "LogicRelay"),
    ("LogicSpawner", "LogicSpawner"),
    ("LogicState", "LogicState"),
    ("LogicTimer", "LogicTimer"),
    ("Monster", "Monster"),
    ("PathNode", "PathNode"),
    ("PlayerStart", "PlayerStart"),
    ("Portal", "Portal"),
    ("ReflectionProbe", "ReflectionProbe"),
    ("Shake", "Shake"),
    ("Speaker", "Speaker"),
];

/// `_build_spawner_group`: the Spawner group, then Monster Spawn Settings
/// while it spawns monsters.
pub const SPAWNER: &[Field] = &[Field::Group {
    title: "Spawner",
    colour: [0xAB, 0x47, 0xBC],
    fields: &[
        Field::Choice {
            key: "spawn_type",
            label: "Spawn Type",
            items: SPAWN_TYPES,
            default: "Monster",
            tip: "Entity class to instantiate when Spawn is fired",
        },
        Field::PathNode { key: "target_node", label: "Target Node" },
        Field::Spin {
            key: "max_spawn",
            label: "Max Spawn",
            min: 0.0,
            max: 9999.0,
            step: 1.0,
            decimals: 0,
            suffix: "",
            default: 0.0,
            store: Store::Int,
            tip: "Maximum entities this spawner will create. 0 = unlimited.",
        },
        Field::Spin {
            key: "spawn_count",
            label: "Per Spawn",
            min: 1.0,
            max: 64.0,
            step: 1.0,
            decimals: 0,
            suffix: "",
            default: 1.0,
            store: Store::Int,
            tip: "Entities made by each Spawn.",
        },
        Field::Spin {
            key: "spawn_radius",
            label: "Scatter",
            min: 0.0,
            max: 4096.0,
            step: 1.0,
            decimals: 0,
            suffix: " u",
            default: 0.0,
            store: Store::Float,
            tip: "Scatter each Spawn's entities this far around the spawn point. 0 = all on it.",
        },
        Field::SpawnFire,
    ],
},
    Field::When {
        cond: Cond::Is("spawn_type", "monster", "Monster"),
        fields: &[Field::Group { title: "Monster Spawn Settings", colour: [0xF0, 0x80, 0x00], fields: &[Field::SpawnMonster] }],
    },
];

/// The keys `fields` edit (a group's rows are not repeated under "Other
/// Properties").
pub fn keys_of(fields: &[Field], out: &mut Vec<&'static str>) {
    for f in fields {
        match *f {
            Field::Check { key, .. }
            | Field::Choice { key, .. }
            | Field::Nearest { key, .. }
            | Field::Line { key, .. }
            | Field::Number { key, .. }
            | Field::Spin { key, .. }
            | Field::Slider { key, .. }
            | Field::Vec3 { key, .. }
            | Field::Colour { key, .. }
            | Field::Actors { key, .. }
            | Field::PathNode { key, .. }
            | Field::Percent { key, .. }
            | Field::Pick { key, .. } => out.push(key),
            Field::MonsterType => out.extend(["monster_type", "variant"]),
            Field::PatrolNode => out.push("patrol_target"),
            Field::NextNode => out.push("next_node"),
            Field::Cutscene => out.push("cutscene_file"),
            Field::Mass => out.push("physics_density"),
            Field::Caustics => out.extend(["water_caustics", "caustic_reach", "caustic_strength"]),
            Field::Flow => out.extend(["water_flow", "water_flow_speed"]),
            Field::BrushColour { .. } => out.extend(["colour", "tint"]),
            Field::Rgb255 { key, .. } | Field::Asset { key, .. } => out.push(key),
            Field::AttachMover => out.extend(["parent_mover", "parent_offset"]),
            Field::FollowPath => out.extend(["path_target", "path_speed", "path_start_on"]),
            Field::Region => out.push(REGION),
            Field::PortalTarget => out.push("portal_target"),
            Field::Text { key, .. } | Field::PercentSlider { key, .. } | Field::Tint { key, .. } => out.push(key),
            Field::Font => out.push("font"),
            Field::KeyValue => out.extend(["store_name", "capacity", "initial_data"]),
            Field::SpawnFire | Field::SpawnMonster => out.push(SPAWNED),
            Field::StartPrimary => out.push("primary"),
            Field::SkyImage => out.push("sky_image"),
            Field::SkyCycle => out.push("sky_cycle"),
            Field::Shimmer => out.extend(["shimmer", "shimmer_pulse", "color"]),
            Field::Note(_) | Field::Hint(_) | Field::Warn(_) => {}
            Field::Representation => out.extend(["render_mode"]),
            Field::ModelPreset | Field::BarrelVariant => out.push("model_path"),
            Field::Vector { key, .. } | Field::File { key, .. } => out.push(key),
            Field::SpriteSize => out.push("sprite_size"),
            Field::PropCollision => out.extend(["no_collision", "collision_shape"]),
            Field::Section { fields, .. } => keys_of(fields, out),
            Field::Group { fields, .. } | Field::When { fields, .. } | Field::Enabled { fields, .. } | Field::Rows(fields) => {
                keys_of(fields, out)
            }
        }
    }
}

/// `build_texture_colour_rows`: the picture, the part measured and the
/// gain, greyed while no picture is chosen.
const TEXTURE_ROWS: &[Field] = &[
    Field::Asset {
        key: TEXTURE_COLOUR,
        label: "Colour from texture",
        dir: "assets/textures",
        fallback: "assets/textures",
        exts: &["gif", "png", "jpg", "jpeg", "bmp", "tga", "webp"],
        strip: "assets/textures/",
        placeholder: "Its own colour",
        tip: "In Play the light takes the colour this picture shows -- frame by\nframe for an animated GIF, in step with it on \
              the brushes -- times\nthe gain, tinted by the light's own colour (white: as it is).\nThe light's intensity stays \
              its own.",
    },
    Field::Enabled {
        cond: Cond::On(TEXTURE_COLOUR, false),
        fields: &[
            Field::Region,
            Field::Spin {
                key: GAIN,
                label: "Texture colour gain",
                min: 0.0,
                max: MAX_GAIN,
                step: 0.1,
                decimals: 2,
                suffix: "",
                default: 1.0,
                store: Store::Float,
                tip: "Multiplies the picture's mean colour (a dark picture lights little at 1). A colour past full keeps \
                      its hue.",
            },
        ],
    },
];

/// A Light's rows above its primary properties.
pub const LIGHT: &[Field] = &[
    Field::Rgb255 { key: "colour", label: "Colour", default: [255, 255, 255] },
    Field::AttachMover,
    Field::FollowPath,
    Field::Rows(TEXTURE_ROWS),
];

/// The Cookie Image row, in place of the `cookie_texture` row.
pub const COOKIE: &[Field] = &[Field::Asset {
    key: "cookie_texture",
    label: "Cookie Image",
    dir: "assets/textures/cookies",
    fallback: "assets/textures",
    exts: &["png", "jpg", "jpeg", "bmp", "tga"],
    strip: "",
    placeholder: "No image",
    tip: "A square image laid out as an octahedral map: its centre lands\nstraight below the light, its edges on the walls, its \
          corners\non the ceiling. Image right is +X, image top is -Z.",
}];

/// The fields a Decal draws in place of its rows (`_iterate_thing_properties`).
fn decal_row(key: &str) -> Option<&'static [Field]> {
    Some(match key {
        "text" => &[Field::Text {
            key: "text",
            label: "Text",
            placeholder: "Words to paint on  (\\n: new line)",
            tip: "Painted over the decal's image, centred; with no image, alone.\nType \\n for a new line. IO: SetText, \
                  ClearText, SetFont, SetTextColor.",
        }],
        "font" => &[Field::Font],
        "text_scale" => &[Field::PercentSlider {
            key: "text_scale",
            label: "Text Size",
            lo: 10,
            hi: 100,
            default: 1.0,
            signed: false,
            tip: "How big the words are: 100% fills as much of the decal as they can; smaller, to fit inside its image",
        }],
        "text_offset_x" => &[Field::PercentSlider {
            key: "text_offset_x",
            label: "Text Offset X",
            lo: -50,
            hi: 50,
            default: 0.0,
            signed: true,
            tip: "Move the words right (+) or left (-), by up to half the decal",
        }],
        "text_offset_y" => &[Field::PercentSlider {
            key: "text_offset_y",
            label: "Text Offset Y",
            lo: -50,
            hi: 50,
            default: 0.0,
            signed: true,
            tip: "Move the words up (+) or down (-), by up to half the decal",
        }],
        "tint" => &[Field::Tint { key: "tint", tip: "Multiplies the decal's colour. White leaves it as it is." }],
        "text_colour" => &[Field::Choice {
            key: "text_colour",
            label: "Text Colour",
            items: &[("Black", "Black"), ("White", "White")],
            default: "Black",
            tip: "Black lettering, or white (which brightens the surface)",
        }],
        "emissive" => EMISSIVE,
        // Added with the checkbox, above.
        "emissive_intensity" | "emissive_radius" => &[],
        _ => return None,
    })
}

/// `_add_emissive_rows`: Emissive, and while it is on its Light Intensity
/// and Light Radius.
pub const EMISSIVE: &[Field] = &[
    Field::Check {
        key: "emissive",
        label: "Emissive",
        default: false,
        invert: false,
        tip: "The decal glows like a screen: its whole face is equally bright,\nand its face emits light into the room in \
              the main colour of its\nimage (times its tint).\nLight Intensity and Light Radius set how bright and how far.\nOff, \
              the decal is not a light and costs nothing extra.",
    },
    Field::When {
        cond: Cond::On("emissive", false),
        fields: &[
            Field::Spin {
                key: "emissive_intensity",
                label: "Light Intensity",
                min: 0.0,
                max: 100.0,
                step: 0.1,
                decimals: 2,
                suffix: "",
                default: 1.0,
                store: Store::Float,
                tip: "How bright the emitted light is, as a Light's intensity.",
            },
            Field::Spin {
                key: "emissive_radius",
                label: "Light Radius",
                min: 0.0,
                max: 100000.0,
                step: 16.0,
                decimals: 2,
                suffix: "",
                default: 256.0,
                store: Store::Float,
                tip: "How far the emitted light reaches, in world units.",
            },
        ],
    },
];

/// `decal_text.FONTS`: the fonts listed first, by name, and their files
/// under `assets/fonts`.
pub const FONTS: [(&str, &str); 6] = [
    ("Fio UI", "editor/FioUI-Regular.ttf"),
    ("Fio UI Bold", "editor/FioUI-Bold.ttf"),
    ("Rushford Clean", "Rushfordclean-rgz89.otf"),
    ("O.K. Retro", "O.K.Retro.otf"),
    ("Hornet Display", "HornetDisplay-Regular.ttf"),
    ("LCD AT&T Phone Time/Date", "LCDAT&TPhoneTimeDate.ttf"),
];

/// `decal_text.font_names`: [`FONTS`], then every other font file under
/// `root/assets/fonts` (not `editor/`) named as it names itself (family,
/// and its style unless Regular), sorted without case.
pub fn font_names(root: &std::path::Path) -> Vec<String> {
    let mut others: Vec<String> = Vec::new();
    let dir = root.join("assets/fonts");
    let mut files = Vec::new();
    fn walk(dir: &std::path::Path, base: &std::path::Path, out: &mut Vec<String>) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, base, out);
            } else if let Ok(rel) = p.strip_prefix(base) {
                out.push(rel.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    walk(&dir, &dir, &mut files);
    files.sort();
    for f in files {
        let lower = f.to_lowercase();
        if !(lower.ends_with(".ttf") || lower.ends_with(".otf")) || f.starts_with("editor/") || FONTS.iter().any(|(_, p)| *p == f) {
            continue;
        }
        let Ok(data) = std::fs::read(dir.join(&f)) else { continue };
        let Ok(face) = ttf_parser::Face::parse(&data, 0) else { continue };
        let name_of = |id: u16| face.names().into_iter().find(|n| n.name_id == id && n.is_unicode()).and_then(|n| n.to_string());
        let Some(family) = name_of(ttf_parser::name_id::FAMILY) else { continue };
        let style = name_of(ttf_parser::name_id::SUBFAMILY).unwrap_or_default();
        let name = if style.is_empty() || style == "Regular" { family } else { format!("{family} {style}") };
        if !name.is_empty() && !FONTS.iter().any(|(n, _)| *n == name) && !others.contains(&name) {
            others.push(name);
        }
    }
    others.sort_by_key(|s| s.to_lowercase());
    FONTS.iter().map(|(n, _)| n.to_string()).chain(others).collect()
}

/// [`font_names`], read once per project (`_other_fonts`' cache).
pub fn font_names_cached(root: &std::path::Path) -> Vec<String> {
    use std::sync::Mutex;
    static FOUND: Mutex<Option<(std::path::PathBuf, Vec<String>)>> = Mutex::new(None);
    let mut found = FOUND.lock().unwrap_or_else(|e| e.into_inner());
    match &*found {
        Some((at, names)) if at == root => names.clone(),
        _ => {
            let names = font_names(root);
            *found = Some((root.to_path_buf(), names.clone()));
            names
        }
    }
}

/// `decal_text.font_name`: `name` as one of `names` (any case), else the
/// default (the first).
pub fn font_name(value: Option<&Value>, names: &[String]) -> String {
    let name = value.and_then(Value::as_str).map(str::trim).unwrap_or("");
    names
        .iter()
        .find(|n| *n == name)
        .or_else(|| names.iter().find(|n| n.to_lowercase() == name.to_lowercase()))
        .or(names.first())
        .cloned()
        .unwrap_or_default()
}

/// The LogicState editor, in a teal box with no title.
pub const LOGIC_STATE: &[Field] = &[Field::Group { title: "", colour: [0x26, 0xA6, 0x9A], fields: &[Field::KeyValue] }];

/// `LogicState.MAX_PAIRS`: a store's capacity unless it says.
pub const MAX_PAIRS: i64 = 25;

/// `LogicState.capacity`.
pub fn capacity(p: &Map) -> i64 {
    match p.get("capacity") {
        None => MAX_PAIRS,
        Some(v) => v.as_f64().map(|f| (f as i64).max(1)).unwrap_or(MAX_PAIRS),
    }
}

/// `_state_rows` with no live values (the editor's World is not playing):
/// (key, type, shown value) of each designer default, by key.
pub fn state_rows(p: &Map) -> Vec<(String, &'static str, String)> {
    use fio_logic::values::{format_value, load_json_value, type_of};
    let Some(data) = p.get("initial_data").and_then(Value::as_object) else { return Vec::new() };
    let mut rows: Vec<(String, &'static str, String)> = data
        .iter()
        .map(|(k, v)| {
            let sv = load_json_value(v);
            (k.to_string(), type_of(&sv), format_value(&sv))
        })
        .collect();
    rows.sort_by(|a, b| a.0.cmp(&b.0));
    rows
}

/// `_write_back_kv`: the table's (key, value text) rows as the designer
/// defaults; blank keys dropped, values parsed (`state_values.parse`), and
/// no more than `capacity` keys.
pub fn write_back_kv(p: &mut Map, rows: &[(String, String)]) {
    use fio_logic::values::parse_str;
    let mut data = Map::new();
    for (k, v) in rows {
        let k = k.trim();
        if !k.is_empty() {
            data.insert(k, parse_str(v).to_json());
        }
    }
    let cap = capacity(p).max(0) as usize;
    if data.len() > cap {
        let extra: Vec<String> = data.iter().skip(cap).map(|(k, _)| k.to_string()).collect();
        for k in extra {
            data.remove(&k);
        }
    }
    p.insert("initial_data", Value::Object(data));
}

/// `_unused_state_key`.
pub fn unused_state_key(existing: &[String]) -> String {
    if !existing.iter().any(|k| k == "new_key") {
        return "new_key".into();
    }
    (2..).map(|i| format!("new_key_{i}")).find(|k| !existing.contains(k)).unwrap()
}

/// A PlayerStart's rows under its Angle.
pub const PLAYER_START: &[Field] = &[
    Field::StartPrimary,
    Field::Choice {
        key: "starting_weapon",
        label: "Starting Weapon",
        items: &[("none", "None"), ("gun1", "Pistol"), ("gun2", "Shotgun"), ("gun3", "Rocket Launcher")],
        default: "none",
        tip: "The weapon the player is given, with its ammunition, on spawning at this PlayerStart.",
    },
    // Only on the primary start (settled: the one with `primary` set).
    Field::When { cond: Cond::On("primary", false), fields: &[Field::SkyImage, Field::SkyCycle] },
];

/// The Sky image presets: (shown, stored).
pub const SKY_PRESETS: [(&str, &str); 3] =
    [("None", ""), ("Clouds", "assets/backgrounds/cloudy-sky-panorama.webp"), ("Space", "assets/backgrounds/void-panorama-q80.webp")];

/// `sky_cycle_panel.summary`: one line on a start's sky cycle.
pub fn sky_cycle_summary(p: &Map) -> String {
    let Some(v) = fio_editor::sky_cycle_value(p) else { return "None".into() };
    let truth = |v: Option<&Value>, d: bool| match v {
        Some(Value::Bool(b)) => *b,
        Some(Value::Int(i)) => *i != 0,
        Some(Value::Float(f)) => *f != 0.0,
        Some(Value::Str(s)) => match s.trim().to_lowercase().as_str() {
            "true" | "1" | "yes" | "on" => true,
            "false" | "0" | "no" | "off" => false,
            _ => d,
        },
        _ => d,
    };
    let finite = |v: Option<&Value>| v.and_then(Value::as_f64).filter(|f| f.is_finite());
    let frames: Vec<&Map> = match v.get("keyframes").and_then(Value::as_array) {
        Some(list) if truth(v.get("enabled"), true) => list.iter().filter_map(|e| e.as_object()).collect(),
        _ => Vec::new(),
    };
    if frames.is_empty() {
        return if v.get("enabled") == Some(&Value::Bool(false)) { "Off".into() } else { "Not readable".into() };
    }
    let stage = finite(v.get("stage_seconds")).unwrap_or(210.0).max(0.5);
    let looping = truth(v.get("loop"), false);
    let names: Vec<String> = frames
        .iter()
        .enumerate()
        .map(|(i, k)| match k.get("name") {
            Some(n) if n.truthy() => py_str(n),
            _ => (i + 1).to_string(),
        })
        .collect();
    let transitions = match frames.len() {
        n if n < 2 => 0,
        n if looping => n,
        n => n - 1,
    };
    let seconds: f64 = (0..transitions).map(|i| finite(frames[i].get("seconds")).map(|s| s.max(0.5)).unwrap_or(stage)).sum();
    format!("{} ({:.1} min, {})", names.join(" > "), seconds / 60.0, if looping { "loops" } else { "then holds" })
}

/// What `sky_cycle.problems` finds in the text of a cycle: the JSON, its
/// shape, the keyframes, `hd` keys and `ease` (not yet the `classic` and
/// light entries).
pub fn sky_cycle_problems(text: &str) -> Vec<String> {
    let v = match fio_json::parse(text) {
        Ok(v) => v,
        Err(e) => return vec![format!("Not JSON: {e:?}")],
    };
    let Some(m) = v.as_object() else { return vec!["The cycle is an object with a \"keyframes\" list.".into()] };
    let mut out = Vec::new();
    let frames = match m.get("keyframes").and_then(Value::as_array) {
        Some(f) if !f.is_empty() => f,
        _ => return vec!["\"keyframes\" must be a list of at least one keyframe.".into()],
    };
    for (i, e) in frames.iter().enumerate() {
        let label = format!("Keyframe {}", i + 1);
        let Some(e) = e.as_object() else {
            out.push(format!("{label} is not an object."));
            continue;
        };
        if let Some(hd) = e.get("hd").and_then(Value::as_object) {
            for (k, _) in hd.iter() {
                if !fio_editor::HD_KEYS.contains(&k.as_str()) {
                    out.push(format!("{label}: \"{k}\" is not an hd_* property."));
                }
            }
        }
    }
    match m.get("ease") {
        None | Some(Value::Null) => {}
        Some(Value::Str(s)) if s == "smooth" || s == "linear" => {}
        _ => out.push("\"ease\" is \"smooth\" or \"linear\".".into()),
    }
    out
}

/// `sky_cycle_panel.TEMPLATE`, as the dialog offers it for a map with none.
pub const SKY_CYCLE_TEMPLATE: &str = r#"{
  "stage_seconds": 210.0,
  "loop": false,
  "ease": "smooth",
  "keyframes": [
    {"name": "Day", "hd": {"hd_exposure": 0.0},
     "lights": [{"match": "*", "intensity": 1.0}]},
    {"name": "Evening", "sky_image": "",
     "hd": {"hd_exposure": -0.5, "hd_tint": [214, 224, 255]},
     "lights": [{"match": "*", "intensity": 0.6}]}
  ]
}"#;

/// A Portal's rows above its primary properties: Attach to Mover, a gap,
/// Portal Target.
pub const PORTAL: &[Field] = &[Field::AttachMover, Field::Note(""), Field::PortalTarget];

/// `SHIMMER_CHOICES` and their names.
pub const SHIMMERS: [&str; 3] = ["off", "feather", "rim"];
pub const SHIMMERS_SHOWN: [&str; 3] = ["Off", "Feather", "Rim"];

/// `shimmer_of`: the index in [`SHIMMERS`] of a portal's shimmer (Feather
/// unless set; a map from when it was a checkbox reads true as Feather).
pub fn shimmer_of(p: &Map) -> usize {
    match p.get("shimmer") {
        None => 1,
        Some(Value::Str(s)) => SHIMMERS.iter().position(|c| *c == s.trim().to_lowercase()).unwrap_or(0),
        Some(Value::Bool(true)) => 1,
        Some(_) => 0,
    }
}

/// `portal_group` with `row`'s target taken as `target` (the edit about
/// to be made): the rows of every portal linked to it, in things order.
pub fn portal_group_with(world: &fio_world::World, row: usize, target: &str) -> Vec<usize> {
    let t = &world.things;
    let portals: Vec<usize> = (0..t.len()).filter(|&r| crate::props::token(&t.kind[r]) == "portal").collect();
    let Some(me) = portals.iter().position(|&r| r == row) else { return vec![row] };
    let name = |r: usize| t.props[r].get("name").map(py_str).unwrap_or_default();
    let target_of = |r: usize| if r == row { target.to_string() } else { text_of(&t.props[r], "portal_target", "") };
    let mut seen = vec![false; portals.len()];
    seen[me] = true;
    let mut stack = vec![me];
    while let Some(i) = stack.pop() {
        let (ti, ni) = (target_of(portals[i]), name(portals[i]));
        for (j, &o) in portals.iter().enumerate() {
            if j == i || seen[j] {
                continue;
            }
            let linked = (!ti.is_empty() && name(o) == ti) || (!ni.is_empty() && target_of(o) == ni);
            if linked {
                seen[j] = true;
                stack.push(j);
            }
        }
    }
    portals.iter().enumerate().filter(|(i, _)| seen[*i]).map(|(_, &r)| r).collect()
}

/// The rows an entity's page draws above its primary properties (Python
/// builds these before `_iterate_thing_properties`).
/// `PROP_COLLISION_CHOICES`: a plain Prop's Collision, and the shape each
/// saves (`None`: Off, `no_collision` alone).
pub const PROP_COLLISION_CHOICES: [(&str, Option<&str>); 4] =
    [("Off", None), ("AABB", Some("aabb")), ("Mesh", Some("mesh")), ("Simplified", Some("simple"))];

/// `_prop_collision_label(props)`.
pub fn prop_collision_label(p: &Map) -> &'static str {
    if flag(p, "no_collision", false) {
        return "Off";
    }
    match text_of(p, "collision_shape", "mesh").to_lowercase().as_str() {
        "mesh" => "Mesh",
        "simple" => "Simplified",
        _ => "AABB",
    }
}

/// `on_collision(label)`: the keys of that choice (one undo step).
pub fn set_prop_collision(p: &mut Map, label: &str) {
    let Some((_, shape)) = PROP_COLLISION_CHOICES.iter().find(|(l, _)| *l == label) else { return };
    set_thing(p, "no_collision", Value::Bool(shape.is_none()));
    if let Some(shape) = shape {
        set_thing(p, "collision_shape", Value::Str((*shape).into()));
    }
}

/// The Prop shows its sprite (`render_mode` "billboard").
pub fn is_billboard(p: &Map) -> bool {
    text_of(p, "render_mode", "model").to_lowercase() == "billboard"
}

/// `_shows_animation_tab`: a Prop showing a model.
pub fn shows_animation_tab(p: &Map) -> bool {
    text_of(p, "render_mode", "model").to_lowercase() == "model" && p.get("model_path").is_some_and(Value::truthy)
}

/// `set_representation(label)`: Model gives a Prop with no mesh the Oil
/// Barrel (its whole preset); Sprite restores its resolved sprite (a
/// collectible's own) at 32 x 32.
pub fn set_representation(p: &mut Map, model: bool) {
    use fio_entities::prop::{collect_sprite_path, model_settings, DEFAULT_MODEL_PATH, PICKUP_SPRITE};
    set_thing(p, "render_mode", Value::Str(if model { "model" } else { "billboard" }.into()));
    if model {
        if !p.get("model_path").is_some_and(Value::truthy) {
            for (k, v) in model_settings(DEFAULT_MODEL_PATH).unwrap_or_default() {
                set_thing(p, k, v);
            }
        }
    } else {
        let sprite = if p.get("collect_enabled").is_some_and(Value::truthy) {
            collect_sprite_path(p)
        } else {
            p.get("sprite_path").cloned().unwrap_or_else(|| Value::Str(PICKUP_SPRITE.into()))
        };
        set_thing(p, "sprite_path", sprite);
        set_thing(p, "sprite_size", floats2([32.0, 32.0]));
    }
}

fn floats2(v: [f64; 2]) -> Value {
    Value::Array(v.iter().map(|x| Value::Float(*x)).collect())
}

/// `_on_prop_sprite_size_changed`: one of the two, as a float.
pub fn set_sprite_size(p: &mut Map, index: usize, value: f64) {
    let mut size = match p.get("sprite_size") {
        Some(Value::Array(a)) if a.len() >= 2 => a.clone(),
        _ => vec![Value::Float(32.0), Value::Float(32.0)],
    };
    size[index] = Value::Float(value);
    set_thing(p, "sprite_size", Value::Array(size));
}

/// `sprite_size`'s two numbers as the spin boxes show them.
pub fn sprite_size(p: &Map) -> [f64; 2] {
    let num = |v: &Value| match v {
        Value::Int(i) => Some(*i as f64),
        Value::Float(x) => Some(*x),
        _ => None,
    };
    match p.get("sprite_size") {
        Some(Value::Array(a)) if a.len() >= 2 => [num(&a[0]).unwrap_or(32.0), num(&a[1]).unwrap_or(32.0)],
        _ => [32.0, 32.0],
    }
}

/// `choose(model_path)`: the model and the settings it brings.
pub fn choose_model(p: &mut Map, path: &str) {
    let mut settings = fio_entities::prop::model_settings(path).unwrap_or_else(|| vec![("model_path", Value::Null)]);
    for (k, v) in settings.iter_mut() {
        if *k == "model_path" {
            *v = Value::Str(path.into());
        }
    }
    for (k, v) in settings {
        set_thing(p, k, v);
    }
}

/// The Presets list as it shows `model_path`: the presets, then the
/// model's file name when it is none of them; and which is current.
pub fn model_presets(model_path: &str) -> (Vec<String>, usize) {
    use fio_entities::prop::{model_preset_name, MODEL_PRESETS};
    let mut names: Vec<String> = MODEL_PRESETS.iter().map(|(n, _)| n.to_string()).collect();
    let preset = if model_path.is_empty() { Some("Oil Barrel") } else { model_preset_name(model_path) };
    let at = match preset {
        Some(p) => names.iter().position(|n| n == p).unwrap_or(0),
        None => {
            let norm = model_path.replace('\\', "/");
            names.push(norm.rsplit('/').next().unwrap_or(&norm).to_string());
            names.len() - 1
        }
    };
    (names, at)
}

/// A Prop's Properties rows (`_create_thing_properties_tab`): its
/// Representation, then the model's rows or the sprite's.
pub const PROP: &[Field] = &[
    Field::Representation,
    Field::When {
        cond: Cond::Isnt("render_mode", "billboard", "model"),
        fields: &[
            Field::ModelPreset,
            Field::When { cond: Cond::OilBarrel, fields: &[Field::BarrelVariant] },
            Field::Vector { key: "scale", label: "Scale" },
            Field::Vector { key: "rotation", label: "Rotation" },
            Field::Tint { key: "tint", tip: "Multiplies the model's colour. White leaves it as it is." },
        ],
    },
    Field::When {
        cond: Cond::Is("render_mode", "billboard", "model"),
        fields: &[
            Field::File { key: "sprite_path", label: "Sprite Path", dir: "assets/sprites", exts: &["png", "jpg", "jpeg", "bmp"] },
            Field::SpriteSize,
        ],
    },
    Field::Hint("Use the I/O tab for advanced targeting"),
];

/// A plain Prop's Collision tab.
pub const PROP_COLLISION: &[Field] = &[Field::Section { title: "Collision", fields: &[Field::PropCollision] }];

/// `engine.model_rotate`'s limits.
pub const MAX_ROTATE_SPEED: f64 = 36000.0;
pub const MAX_ROTATE_ANGLE: f64 = 3600.0;
pub const MAX_ROTATE_EASE: f64 = 60.0;

const ROTATE_ANGLE_TIP: &str = "Swing: the whole arc it sweeps, centred on how it was placed. Turn to angle: how far it turns (negative: the other way).";

const fn rotate_angle(label: &'static str) -> Field {
    Field::Spin {
        key: "rotate_angle",
        label,
        min: -MAX_ROTATE_ANGLE,
        max: MAX_ROTATE_ANGLE,
        step: 15.0,
        decimals: 1,
        suffix: " °",
        default: 90.0,
        store: Store::Float,
        tip: ROTATE_ANGLE_TIP,
    }
}

/// A model Prop's Animation tab: its Rotate (`_build_rotate_ui`).
pub const ANIMATION: &[Field] = &[Field::Section {
    title: "Rotate",
    fields: &[
        Field::Check {
            key: "rotate_enabled",
            label: "Rotate",
            default: false,
            invert: false,
            tip: "The model rotates about one of its own axes in Play -- round and round, swinging back and forth, or turning to an angle -- from the start, or when an I/O input starts it.",
        },
        Field::When {
            cond: Cond::On("physics_enabled", false),
            fields: &[Field::Warn("Physics is on, so the physics simulation turns this model: Rotate does not run in Play.")],
        },
        Field::Enabled {
            cond: Cond::On("rotate_enabled", false),
            fields: &[
                Field::Choice {
                    key: "rotate_mode",
                    label: "Mode",
                    items: &[("continuous", "Continuous"), ("swing", "Swing"), ("turn", "Turn to angle")],
                    default: "continuous",
                    tip: "Continuous: round and round (a fan, a wheel, a reel).\nSwing: back and forth across Angle, centred on how it was placed (a CCTV camera, a sign, a pendulum).\nTurn to angle: turns by Angle and stops; again, it turns back (a valve, a lever, a hatch).",
                },
                Field::Choice {
                    key: "rotate_axis",
                    label: "Axis",
                    items: &[("auto", "Auto (thinnest side)"), ("x", "X"), ("y", "Y"), ("z", "Z")],
                    default: "auto",
                    tip: "The model's own axis it rotates about. Auto: its thinnest side -- a reel's, a fan's, a wheel's or a valve's hub.",
                },
                Field::Spin {
                    key: "rotate_speed",
                    label: "Speed",
                    min: -MAX_ROTATE_SPEED,
                    max: MAX_ROTATE_SPEED,
                    step: 15.0,
                    decimals: 1,
                    suffix: " °/s",
                    default: 90.0,
                    store: Store::Float,
                    tip: "Degrees a second. Continuous: its full speed, negative turns the other way. Swing and Turn: how fast it moves.",
                },
                Field::When { cond: Cond::Is("rotate_mode", "swing", "continuous"), fields: &[rotate_angle("Swing arc")] },
                Field::When { cond: Cond::Is("rotate_mode", "turn", "continuous"), fields: &[rotate_angle("Turn angle")] },
                Field::When {
                    cond: Cond::Isnt("rotate_mode", "turn", "continuous"),
                    fields: &[Field::Spin {
                        key: "rotate_ease",
                        label: "Ease in / out",
                        min: 0.0,
                        max: MAX_ROTATE_EASE,
                        step: 0.1,
                        decimals: 2,
                        suffix: " s",
                        default: 0.6,
                        store: Store::Float,
                        tip: "Seconds to get up to speed when started and to come to rest when stopped. 0: at once. (Turn to angle always eases in and out.)",
                    }],
                },
                Field::Check {
                    key: "rotate_autostart",
                    label: "Rotating at start",
                    default: false,
                    invert: false,
                    tip: "Rotating from the moment Play starts (Turn to angle: already turned). Off, it waits for a StartRotate or ToggleRotate input.",
                },
                Field::Hint(
                    "In Play, the I/O inputs StartRotate, StopRotate, ToggleRotate, ReverseRotate and SetRotateSpeed control it, and the outputs OnRotateStarted and OnRotateStopped fire as it starts and comes to rest.",
                ),
            ],
        },
    ],
}];

/// An entity's tabs after General, with their fields (a Prop's Collision
/// and, showing a model, Animation).
pub fn thing_tabs(kind: &str, p: &Map) -> Vec<(&'static str, &'static [Field])> {
    use crate::props::{class_of, Class};
    let mut tabs = Vec::new();
    match class_of(kind) {
        Class::Prop => tabs.push(("Collision", PROP_COLLISION)),
        Class::PropPhysics => {}
        _ => return tabs,
    }
    if shows_animation_tab(p) {
        tabs.push(("Animation", ANIMATION));
    }
    tabs
}

pub fn thing_before(kind: &str) -> &'static [Field] {
    use crate::props::{class_of, token, Class};
    match class_of(kind) {
        Class::Monster => &[Field::MonsterType],
        Class::Prop | Class::PropPhysics => PROP,
        Class::Light => LIGHT,
        Class::LightVolume => TEXTURE_ROWS,
        Class::Portal => PORTAL,
        Class::Other if token(kind) == "decal" => &[Field::AttachMover],
        _ => &[],
    }
}

/// The fields drawn in place of primary row `key` of `kind`.
pub fn row_fields(kind: &str, key: &str) -> Option<&'static [Field]> {
    use crate::props::{class_of, token, Class};
    match (class_of(kind), key) {
        (Class::Light, "cookie_texture") => Some(COOKIE),
        (Class::Portal, "shimmer") => Some(&[Field::Shimmer]),
        (Class::Other, key) if token(kind) == "decal" => decal_row(key),
        _ => None,
    }
}

/// The groups under an entity's Properties rows (`Class` of its type).
pub fn thing_groups(kind: &str) -> &'static [Field] {
    use crate::props::{class_of, Class};
    match class_of(kind) {
        Class::Monster => MONSTER,
        Class::PathNode => PATH_NODE,
        Class::LogicCamera => LOGIC_CAMERA,
        Class::Shake => SHAKE,
        Class::LogicSpawner => SPAWNER,
        Class::LogicState => LOGIC_STATE,
        Class::Other if crate::props::token(kind) == "playerstart" => PLAYER_START,
        _ => &[],
    }
}

/// The fields of a brush tab (`None`: General and I/O, drawn by hand).
pub fn tab_fields(tab: crate::props::BrushTab, brush: &Map) -> Option<&'static [Field]> {
    use crate::props::BrushTab as T;
    Some(match tab {
        T::Trigger => TRIGGER,
        T::Mover => MOVER,
        T::Door => DOOR,
        T::Physics => PHYSICS,
        T::Gravity => GRAVITY,
        T::Appearance => APPEARANCE,
        T::Shader => match crate::props::shader_of(brush).as_str() {
            "Glass" => GLASS,
            "Glow" => GLOW,
            "Water" => WATER,
            "Fog" => FOG,
            _ => &[Field::Note("No shader-specific properties.")],
        },
        T::General | T::Io => return None,
    })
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
    fn a_hurt_action_ticks_hurt_and_leaving_it_unticks() {
        let mut b = map(&[("is_trigger", Value::Bool(true))]);
        set(&mut b, "trigger_action", Value::Str("hurt".into())).unwrap();
        assert_eq!(b.get("hurt"), Some(&Value::Bool(true)));
        assert_eq!(b.get("hurt_amount"), Some(&Value::Int(10)));
        set(&mut b, "trigger_action", Value::Str("target".into())).unwrap();
        assert_eq!(b.get("hurt"), Some(&Value::Bool(false)));
        // The amount set stays.
        assert_eq!(b.get("hurt_amount"), Some(&Value::Int(10)));
    }

    #[test]
    fn props_detection_turns_damage_off_and_greys_it() {
        let mut b = map(&[("hurt", Value::Bool(true))]);
        let both = Value::Array(vec![Value::Str("player".into()), Value::Str("props".into())]);
        assert!(Cond::Lacks("trigger_filters", &["player"], "props").holds(&b));
        set(&mut b, "trigger_filters", both).unwrap();
        assert_eq!(b.get("hurt"), Some(&Value::Bool(false)));
        assert!(!Cond::Lacks("trigger_filters", &["player"], "props").holds(&b));
    }

    #[test]
    fn actors_parse_as_python_does() {
        let b = map(&[("f", Value::Str("Monsters, prop_physics junk".into()))]);
        assert_eq!(actors(&b, "f", &["player"]), vec!["props", "monsters"]);
        assert_eq!(actors(&Map::new(), "f", &["player"]), vec!["player"]);
        let b = map(&[("f", Value::Array(vec![]))]);
        assert!(actors(&b, "f", &["player"]).is_empty());
    }

    #[test]
    fn a_key_door_gets_the_default_key_and_a_rotating_mover_stops_travelling() {
        let mut b = Map::new();
        set(&mut b, "door_needs_key", Value::Bool(true)).unwrap();
        assert_eq!(b.get("door_key_name").and_then(Value::as_str), Some(DEFAULT_KEY_NAME));
        set(&mut b, "rotate", Value::Bool(true)).unwrap();
        assert_eq!(vec3(&b, "direction", [9.0; 3]), [0.0, 0.0, 0.0]);
        set(&mut b, "rotate", Value::Bool(false)).unwrap();
        assert_eq!(vec3(&b, "direction", [9.0; 3]), [0.0, 1.0, 0.0]);
    }

    #[test]
    fn caustics_and_flow_take_their_keys_off_when_off() {
        let mut b = Map::new();
        set_caustics(&mut b, "both", 384.0, 2.0);
        assert_eq!(caustics_of(&b), "both");
        assert!(!b.contains_key("caustic_reach"));
        assert_eq!(caustic_strength(&b), 2.0);
        set_caustics(&mut b, "off", 384.0, 2.0);
        assert!(b.is_empty());
        set_flow(&mut b, true, "E", 40.0);
        assert_eq!(flow_of(&b), Some("E"));
        set_flow(&mut b, false, "E", 40.0);
        assert!(b.is_empty());
    }

    #[test]
    fn a_monster_type_brings_its_sprite_size_and_no_patrol_no_target() {
        let mut p = map(&[("patrol", Value::Bool(true)), ("patrol_target", Value::Str("PathNode_2".into()))]);
        set_thing(&mut p, "monster_type", Value::Str("flying".into()));
        assert_eq!(p.get("sprite_width"), Some(&Value::Int(160)));
        assert_eq!(p.get("sprite_height"), Some(&Value::Int(160)));
        assert_eq!(p.get("variant").and_then(Value::as_str), Some("<None>"));
        set_thing(&mut p, "patrol", Value::Bool(false));
        assert_eq!(p.get("patrol_target").and_then(Value::as_str), Some(""));
    }

    #[test]
    fn every_group_key_is_one_the_skip_rules_take_off_the_rows() {
        // Python's _iterate_thing_properties skips what the groups edit, so
        // no key shows twice.
        for kind in ["monster", "path_node", "logic_camera", "shake", "logic_spawner"] {
            let mut keys = Vec::new();
            keys_of(thing_groups(kind), &mut keys);
            assert!(!keys.is_empty(), "{kind}");
            let class = crate::props::class_of(kind);
            for k in keys {
                if matches!(k, "cutscene_file" | "projectile_sprite") {
                    continue;
                }
                assert!(crate::props::skipped(class, k), "{kind}: {k}");
            }
        }
    }

    #[test]
    fn a_trigger_refuses_a_colour() {
        let mut b = Map::new();
        kinds::make_trigger(&mut b);
        assert!(set(&mut b, "colour", floats([1.0, 0.0, 0.0])).is_err());
    }
    #[test]
    fn a_region_is_stored_unless_it_is_the_whole_picture() {
        assert_eq!(region_value([0.0, 0.0, 1.0, 1.0]), Value::Str(String::new()));
        let v = region_value([0.5, 0.25, 0.1, 1.0]);
        assert_eq!(region_of(Some(&v)), Some([0.1, 0.25, 0.5, 1.0]));
        assert_eq!(region_of(Some(&Value::Str("x".into()))), None);
    }

    #[test]
    fn attaching_takes_the_offset_from_the_mover_and_detaching_clears_it() {
        let movers = vec![("Lift".to_string(), [10.0, 0.0, -5.0])];
        let mut p = Map::new();
        attach_to_mover(&mut p, "Lift", [12.0, 3.0, 0.0], &movers);
        assert_eq!(p.get("parent_mover").and_then(Value::as_str), Some("Lift"));
        assert_eq!(p.get("parent_offset"), Some(&floats([2.0, 3.0, 5.0])));
        // A missing mover keeps the offset there is.
        attach_to_mover(&mut p, "Gone", [0.0; 3], &movers);
        assert_eq!(p.get("parent_offset"), Some(&floats([2.0, 3.0, 5.0])));
        attach_to_mover(&mut p, "", [0.0; 3], &movers);
        assert_eq!(p.get("parent_mover").and_then(Value::as_str), Some(""));
        assert_eq!(p.get("parent_offset"), Some(&floats([0.0; 3])));
    }

    #[test]
    fn a_light_colour_reads_as_0_to_255() {
        let p = map(&[("colour", Value::Array(vec![Value::Int(10), Value::Float(300.0), Value::Int(7)]))]);
        assert_eq!(rgb255(&p, "colour", [255; 3]), [10, 255, 7]);
        assert_eq!(rgb255(&Map::new(), "colour", [255; 3]), [255; 3]);
    }

    #[test]
    fn a_light_draws_its_dedicated_rows_and_the_rows_leave_them_out() {
        let mut keys = Vec::new();
        keys_of(thing_before("light"), &mut keys);
        for k in ["colour", "parent_mover", "path_target", "path_speed", "path_start_on", TEXTURE_COLOUR, REGION, GAIN] {
            assert!(keys.contains(&k), "{k}");
        }
        let primary = crate::props::primary_properties("light");
        assert!(keys.iter().all(|k| !primary.contains(k)));
        assert!(row_fields("light", "cookie_texture").is_some());
        assert!(row_fields("light", "intensity").is_none());
        assert!(matches!(thing_before("decal"), [Field::AttachMover]));
        assert!(matches!(thing_before("monster"), [Field::MonsterType]));
    }

    #[test]
    fn asset_files_are_project_relative_and_filtered() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let files = asset_files(&root, "assets/textures/cookies", &["png", "jpg", "jpeg", "bmp", "tga"]);
        assert!(files.iter().any(|f| f == "assets/textures/cookies/Galaxy.jpg"), "{files:?}");
        assert!(files.iter().all(|f| f.starts_with("assets/textures/cookies/")));
    }
    #[test]
    fn a_portal_group_follows_links_either_way_and_the_edit_about_to_be_made() {
        let doc = fio_json::parse(
            r#"{"brushes": [], "things": [
                {"type": "portal", "pos": [0, 0, 0], "properties": {"name": "A", "portal_target": "B"}},
                {"type": "portal", "pos": [0, 0, 0], "properties": {"name": "B"}},
                {"type": "portal", "pos": [0, 0, 0], "properties": {"name": "C", "portal_target": "B"}},
                {"type": "portal", "pos": [0, 0, 0], "properties": {"name": "D"}},
                {"type": "light", "pos": [0, 0, 0], "properties": {"name": "D"}}]}"#,
        )
        .unwrap();
        let world = fio_world::World::from_level(&doc).unwrap();
        assert_eq!(portal_group_with(&world, 1, ""), [0, 1, 2]);
        assert_eq!(portal_group_with(&world, 3, ""), [3]);
        // D about to target A joins the group; A dropping B leaves it.
        assert_eq!(portal_group_with(&world, 3, "A"), [0, 1, 2, 3]);
        assert_eq!(portal_group_with(&world, 0, ""), [0]);
    }

    #[test]
    fn shimmer_reads_as_python_does() {
        assert_eq!(shimmer_of(&Map::new()), 1);
        assert_eq!(shimmer_of(&map(&[("shimmer", Value::Str(" Rim ".into()))])), 2);
        assert_eq!(shimmer_of(&map(&[("shimmer", Value::Bool(true))])), 1);
        assert_eq!(shimmer_of(&map(&[("shimmer", Value::Bool(false))])), 0);
        assert_eq!(shimmer_of(&map(&[("shimmer", Value::Str("wobble".into()))])), 0);
    }
    #[test]
    fn decal_fonts_are_pythons_then_the_others_by_their_own_names() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let names = font_names(&root);
        assert_eq!(&names[..6], FONTS.map(|(n, _)| n.to_string()).as_slice());
        // VT323-Regular.ttf names itself "VT323"; editor/ fonts are not listed.
        assert!(names.contains(&"VT323".to_string()), "{names:?}");
        assert!(!names.iter().any(|n| n.contains("Mono")), "{names:?}");
        assert_eq!(font_name(Some(&Value::Str(" hornet display ".into())), &names), "Hornet Display");
        assert_eq!(font_name(Some(&Value::Str("Comic".into())), &names), "Fio UI");
        assert_eq!(font_name(None, &names), "Fio UI");
    }

    #[test]
    fn a_decal_draws_its_text_and_glow_rows_in_place() {
        assert!(matches!(row_fields("decal", "font"), Some([Field::Font])));
        assert!(matches!(row_fields("decal", "emissive_radius"), Some([])));
        assert!(row_fields("decal", "width").is_none());
        let mut keys = Vec::new();
        keys_of(EMISSIVE, &mut keys);
        assert_eq!(keys, ["emissive", "emissive_intensity", "emissive_radius"]);
    }
    #[test]
    fn a_sky_cycle_reads_as_the_panel_summarises_it() {
        assert_eq!(sky_cycle_summary(&Map::new()), "None");
        let cycle = fio_json::parse(SKY_CYCLE_TEMPLATE).unwrap();
        let p = map(&[("sky_cycle", cycle.clone())]);
        assert_eq!(sky_cycle_summary(&p), "Day > Evening (3.5 min, then holds)");
        let text = map(&[("sky_cycle", Value::Str(r#"{"loop": true, "stage_seconds": 30, "keyframes": [{}, {"seconds": 90}]}"#.into()))]);
        assert_eq!(sky_cycle_summary(&text), "1 > 2 (2.0 min, loops)");
        let off = map(&[("sky_cycle", Value::Str(r#"{"enabled": false, "keyframes": [{}]}"#.into()))]);
        assert_eq!(sky_cycle_summary(&off), "Off");
        assert!(sky_cycle_problems(SKY_CYCLE_TEMPLATE).is_empty());
        assert_eq!(sky_cycle_problems(r#"{"keyframes": []}"#).len(), 1);
        let bad = sky_cycle_problems(r#"{"ease": "fast", "keyframes": [3, {"hd": {"exposure": 1}}]}"#);
        assert_eq!(bad.len(), 3, "{bad:?}");
        assert!(sky_cycle_problems("{").first().is_some_and(|p| p.starts_with("Not JSON")));
    }
    #[test]
    fn a_spawner_keeps_monster_settings_only_while_it_spawns_monsters() {
        let mut p = map(&[("spawn_type", Value::Str("Monster".into()))]);
        set_spawned(&mut p, |sp| {
            sp.insert("monster_type", Value::Str("flying".into()));
            sp.insert("random", Value::Bool(false));
            sp.insert("effect_type", Value::Str("FIRE".into()));
        });
        assert!(!spawns_fire(&p));
        set_thing(&mut p, "spawn_type", Value::Str("Effect".into()));
        let sp = spawned(&p);
        assert!(!sp.contains_key("monster_type") && !sp.contains_key("random"));
        assert_eq!(sp.get("effect_type").and_then(Value::as_str), Some("FIRE"));
        assert!(spawns_fire(&p));
    }
    #[test]
    fn a_logic_states_table_writes_back_as_python_does() {
        let mut p = map(&[("capacity", Value::Int(2))]);
        let rows = vec![("b".to_string(), "5".to_string()), (" ".to_string(), "x".to_string()), ("a".to_string(), "true".to_string()), ("c".to_string(), "x".to_string())];
        write_back_kv(&mut p, &rows);
        let data = p.get("initial_data").and_then(Value::as_object).unwrap();
        assert_eq!(data.len(), 2, "capacity");
        assert_eq!(data.get("b"), Some(&Value::Int(5)));
        assert_eq!(data.get("a"), Some(&Value::Bool(true)));
        let shown = state_rows(&p);
        assert_eq!(shown[0], ("a".to_string(), "bool", "true".to_string()));
        assert_eq!(shown[1].1, "int");
        assert_eq!(unused_state_key(&["new_key".into(), "new_key_2".into()]), "new_key_3");
        assert_eq!(capacity(&Map::new()), MAX_PAIRS);
    }

    #[test]
    fn a_props_representation_collision_and_model_follow_python() {
        let s = |t: &str| Value::Str(t.into());
        let mut p = map(&[("type", s("prop")), ("render_mode", s("billboard")), ("sprite_path", s("assets/sprites/pickup.png"))]);
        // Model with no mesh: the whole Oil Barrel preset, physics left out.
        set_representation(&mut p, true);
        assert_eq!(p.get("render_mode"), Some(&s("model")));
        assert_eq!(p.get("model_path"), Some(&s("assets/models/Oil_Drum.obj")));
        assert_eq!(p.get("collision_shape"), Some(&s("aabb")));
        assert!(p.get("topples").is_none() && p.get("carry_distance").is_none());
        assert!(shows_animation_tab(&p));
        // The Ball on a plain Prop: its look, not its physics.
        choose_model(&mut p, "assets/models/ball.obj");
        assert_eq!(p.get("model_path"), Some(&s("assets/models/ball.obj")));
        assert!(p.get("physics_enabled").is_none() && p.get("carry_enabled").is_none());
        assert_eq!(model_presets("assets/models/ball.obj"), (vec!["Oil Barrel".to_string(), "Ball".to_string()], 1));
        assert_eq!(model_presets("assets/models/crate.obj").0[2], "crate.obj");
        // Sprite: its sprite again at 32 x 32.
        set_representation(&mut p, false);
        assert_eq!(p.get("sprite_path"), Some(&s("assets/sprites/pickup.png")));
        assert_eq!(sprite_size(&p), [32.0, 32.0]);
        assert!(!shows_animation_tab(&p));
        // Collision.
        set_prop_collision(&mut p, "Off");
        assert_eq!(prop_collision_label(&p), "Off");
        set_prop_collision(&mut p, "Simplified");
        assert_eq!((p.get("no_collision"), prop_collision_label(&p)), (Some(&Value::Bool(false)), "Simplified"));
        assert_eq!(thing_tabs("prop", &p).iter().map(|t| t.0).collect::<Vec<_>>(), ["Collision"]);
        // A prop_physics always collides as Simplified, and scaling it scales its mass.
        let mut q = map(&[("type", s("prop_physics")), ("mass", Value::Float(20.0)), ("scale", Value::Array(vec![Value::Int(1); 3]))]);
        set_thing(&mut q, "collision_shape", s("aabb"));
        assert_eq!(q.get("collision_shape"), Some(&s("simple")));
        set_thing(&mut q, "scale", floats([2.0, 1.0, 1.0]));
        assert_eq!(q.get("mass"), Some(&Value::Float(40.0)));
        set_thing(&mut q, "physics_enabled", Value::Bool(false));
        assert!(q.get("physics_enabled").is_none());
    }
}
