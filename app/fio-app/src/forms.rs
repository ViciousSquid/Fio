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

use crate::cables;
use fio_geometry::kinds::{self, Kind};
use fio_json::{Map, Value};
use fio_logic::pystr::py_str;
use fio_sim::views;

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
    /// `bool(props.get(key, False))`, as Python's bool reads it.
    Truthy(&'static str),
    /// The Prop is Collectible and collected as this kind
    /// (`_refresh_prop_collection_ui`: `normalise_collect_type`).
    CollectsAs(&'static str),
    /// The collection type does not own the sprite
    /// (`_refresh_prop_collection_appearance`'s `derived`, negated).
    OwnSprite,
    /// `wreck_of(props)` is this.
    Wreck(&'static str),
    /// `wreck_of(props)` is not this.
    NotWreck(&'static str),
    /// Burn time above 0 (the Fuse's `burn_spin.value() > 0.0`).
    Burns,
}

impl Cond {
    pub fn holds(&self, b: &Map) -> bool {
        match *self {
            Cond::Is(k, v, d) => text_of(b, k, d).to_lowercase() == v,
            Cond::Isnt(k, v, d) => text_of(b, k, d).to_lowercase() != v,
            Cond::On(k, d) => flag(b, k, d),
            Cond::Off(k, d) => !flag(b, k, d),
            Cond::Lacks(k, d, a) => !actors(b, k, d).contains(&a),
            Cond::OilBarrel => {
                fio_entities::prop::oil_barrel_variant(&text_of(b, "model_path", "")).is_some()
            }
            Cond::Truthy(k) => b.get(k).is_some_and(Value::truthy),
            Cond::CollectsAs(kind) => {
                b.get("collect_enabled").is_some_and(Value::truthy)
                    && fio_entities::prop::collect_kind(b) == kind
            }
            Cond::OwnSprite => !collection_owns_sprite(b),
            Cond::Wreck(w) => fio_entities::prop::wreck_of(b) == w,
            Cond::NotWreck(w) => fio_entities::prop::wreck_of(b) != w,
            Cond::Burns => number(b, "burn_time", 4.0).clamp(0.0, 60.0) > 0.0,
        }
    }
}

/// One control of a tab.
#[derive(Clone, Copy, Debug)]
pub enum Field {
    /// A checkbox. `invert`: ticked means the key is false (Glowing is
    /// `not glow_off`).
    Check {
        key: &'static str,
        label: &'static str,
        default: bool,
        invert: bool,
        tip: &'static str,
    },
    /// A combo of `(stored, shown)` choices.
    Choice {
        key: &'static str,
        label: &'static str,
        items: &'static [(&'static str, &'static str)],
        default: &'static str,
        tip: &'static str,
    },
    /// A combo of numbers: the choice nearest the value shows.
    Nearest {
        key: &'static str,
        label: &'static str,
        items: &'static [(&'static str, f64)],
        default: f64,
        tip: &'static str,
    },
    /// A line of text, stored trimmed.
    Line {
        key: &'static str,
        label: &'static str,
        placeholder: &'static str,
        tip: &'static str,
    },
    /// A `QLineEdit` holding a number: `float(text)`, or `default` empty.
    Number {
        key: &'static str,
        label: &'static str,
        default: f64,
    },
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
    Vec3 {
        key: &'static str,
        label: &'static str,
        default: [f64; 3],
    },
    /// [`Field::Vec3`] with a tooltip.
    Vec3Tip {
        key: &'static str,
        label: &'static str,
        default: [f64; 3],
        tip: &'static str,
    },
    /// One number of a list of three, in degrees, in a row of its own (a
    /// camera's Pitch).
    Degrees {
        key: &'static str,
        index: usize,
        label: &'static str,
        most: f64,
        tip: &'static str,
    },
    /// The eye button that shows the 3D view through a LogicCamera.
    LookThrough,
    /// A colour button, stored as three 0..1 floats.
    Colour {
        key: &'static str,
        label: &'static str,
        default: [f64; 3],
    },
    /// The brush's one colour (`colour`, or a console `tint`), with Reset
    /// when `reset`.
    BrushColour {
        label: &'static str,
        reset: bool,
        tip: &'static str,
    },
    /// The actor checkboxes (`engine.actor_filters`) of a list key.
    Actors {
        key: &'static str,
        default: &'static [&'static str],
    },
    /// The path node names, editable (`_pathnode_combo`); `(none)` is "".
    PathNode {
        key: &'static str,
        label: &'static str,
    },
    /// A physics brush's Mass (kg): sets its density.
    Mass,
    /// Water's Caustics combo, Reach and Strength.
    Caustics,
    /// Water's Direction checkbox, its N/S/E/W and Flow Speed.
    Flow,
    /// A slider of 0..100 per cent, stored as 0..1 (the Shake's Intensity).
    Percent {
        key: &'static str,
        label: &'static str,
        default: f64,
        tip: &'static str,
    },
    /// An editable combo of `items` (and the current value when it is none
    /// of them); `(none)` is "".
    Pick {
        key: &'static str,
        label: &'static str,
        items: &'static [&'static str],
        tip: &'static str,
    },
    /// A monster's type, then its sprite variant.
    MonsterType,
    /// A monster's patrol node: the path nodes it may use, the others
    /// greyed with what they want.
    PatrolNode,
    /// A monster's navigation mesh: the one its body fits, one of the map's,
    /// or none.
    Navigation,
    /// A path node's Next Node: the others, not itself.
    NextNode,
    /// A camera's cutscene file (`cutscenes/*.json`).
    Cutscene,
    /// A colour swatch stored as three 0..255 ints
    /// (`add_color_picker_widget`).
    Rgb255 {
        key: &'static str,
        label: &'static str,
        default: [u8; 3],
    },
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
    Text {
        key: &'static str,
        label: &'static str,
        placeholder: &'static str,
        tip: &'static str,
    },
    /// A slider of `lo..=hi` per cent stored as hundredths, its value shown
    /// as a percentage (`+` signed when `signed`).
    PercentSlider {
        key: &'static str,
        label: &'static str,
        lo: i64,
        hi: i64,
        default: f64,
        signed: bool,
        tip: &'static str,
    },
    /// A Tint swatch of 0..1 floats with Reset to white (`_add_tint_widget`).
    Tint {
        key: &'static str,
        tip: &'static str,
    },
    /// A decal's Font (`decal_text.font_names`).
    Font,
    /// A PlayerStart's "Start: Primary" box (`_build_player_start_primary`).
    StartPrimary,
    /// The primary PlayerStart's Play with: the game the map is made for, and
    /// what of it can be chosen (`play_with.rs`).
    PlayWith,
    /// The primary PlayerStart's Sky image: None, Clouds, Space or a
    /// custom panorama (`_build_player_start_sky_image`).
    SkyImage,
    /// The primary PlayerStart's Sky cycle: what it is, Edit... and Clear
    /// (`sky_cycle_panel.build_sky_cycle_row`).
    SkyCycle,
    /// Its HD Sky section (`hd_sky_form`).
    HdSky,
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
    /// A LogicSwap's targets and looks.
    Swap,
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
    Section {
        title: &'static str,
        fields: &'static [Field],
    },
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
    Vector {
        key: &'static str,
        label: &'static str,
    },
    /// A sprite's width and height, 1 to 4096 (`sprite_size`).
    SpriteSize,
    /// A read-only path and "..." listing `dir`'s pictures; stored from the
    /// Fio root.
    File {
        key: &'static str,
        label: &'static str,
        dir: &'static str,
        exts: &'static [&'static str],
        tip: &'static str,
    },
    /// A plain Prop's Collision: Off, AABB, Mesh or Simplified, each a set
    /// of keys (`PROP_COLLISION_CHOICES`).
    PropCollision,
    /// The collision Show box (`[Display] show_model_collision`), the
    /// status line and Edit / Save / Discard
    /// (`_add_collision_preview_rows`): three rows, as Python's.
    CollisionShow,
    CollisionStatus,
    CollisionButtons,
    /// `self._section(text)`: an orange heading across the form.
    Heading(&'static str),
    /// A button that plays the object in the 3D view (`_preview_button`,
    /// the Effect panel's "Play explosion").
    Preview(Preview),
    /// A [`Field::Spin`] with an eye beside it that shows its reach in the
    /// 2D views (`_sight_preview_thing`, `_explosion_preview_thing`).
    Eye {
        spin: &'static Field,
        colour: [u8; 3],
        tip: &'static str,
    },
    /// "Leaves flames behind", "Select fire spawner" and "Fires:"
    /// (`_leaves_flames_rows`).
    Flames(&'static str),
    /// A LevelChanger's Destination Spawn (`_build_destination_spawn`).
    Destination,
    /// A Speaker's sound (`add_sound_file_widget`).
    Sound {
        key: &'static str,
    },
    /// A key door's "Linked to: ..." line and "Select Key Prop"
    /// (`_update_door_key_link`).
    DoorKey,
    /// A monster's "Customise Sprites..." (`MonsterCustomiseDialog`).
    CustomiseSprites,
    /// What a monster carries (`inventory`): a row an item, with how many
    /// and Remove, then one to add another (Rust only).
    Inventory,
    /// One of a prop_physics's Interaction and Collection controls
    /// (`_build_collect_ui`).
    Collect(Collect),
    /// "Explodes" (`_build_explosive_ui`'s on_explosive): ticked, the
    /// explosion's settings are written out.
    Explodes,
    /// An explosion's Volume or Shake: 0..100 %, stored as 0..1
    /// (`_explosion_volume_row`, `_explosion_shake_row`).
    Loudness {
        key: &'static str,
        label: &'static str,
        tip: &'static str,
    },
    /// The Wreck combo (`_barrel_wreck_rows`' on_wreck).
    Wreck,
    /// The Fuse combo (`_barrel_wreck_rows`' on_fuse).
    Fuse,
    /// "Falls over like a barrel" (`on_topples_toggled`): ticking it ticks
    /// Solid.
    Topples,
    /// A prop_physics's Collision Shape: always Simplified, shown greyed
    /// (`_add_prop_collision_shape_rows`).
    PhysicsShape,
    /// Collision Size, X Y Z (`_on_collision_size_changed`): all zero
    /// takes the key off.
    CollisionSize,
    /// `QGroupBox(title)` in `colour`.
    Group {
        title: &'static str,
        colour: [u8; 3],
        fields: &'static [Field],
    },
    /// Rows of another list, in place.
    Rows(&'static [Field]),
    /// Fields side by side, two to a line across the page: a tick box alone,
    /// or a label and its value.
    Pairs(&'static [Field]),
    /// Rows shown only when `cond` holds.
    When {
        cond: Cond,
        fields: &'static [Field],
    },
    /// Rows greyed out unless `cond` holds.
    Enabled {
        cond: Cond,
        fields: &'static [Field],
    },
}

/// What a [`Field::Preview`] button plays.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Preview {
    Mover,
    Door,
    Rotate,
    Shake,
    Explosion,
}

/// What the flames rows ask for.
#[derive(Clone, Debug, PartialEq)]
pub enum Flames {
    Leave(bool),
    Select,
    Fire(&'static str),
}

/// A prop_physics's Interaction and Collection controls
/// (`_build_collect_ui`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Collect {
    /// Carryable and Collectible, side by side.
    Interaction,
    /// Collect as: Med health, Sml health, Ammo, Item or Key
    /// (`_on_prop_collect_kind_changed`).
    Kind,
    /// Item: the item slots by name (`_on_prop_item_changed`).
    Item,
    /// Key: Blue, Red or Yellow (`_on_prop_key_changed`).
    Key,
    /// Collect on: Walk over or Use (`_on_prop_collect_activation_changed`).
    Activation,
    /// Sprite: the custom sprite, Choose… and Clear
    /// (`on_collect_sprite_select`, `on_collect_sprite_clear`).
    Sprite,
    /// Respawn, after so many seconds (`on_respawn_toggled`).
    Respawn,
    /// Lit by world (`on_collect_lit_toggled`).
    Lit,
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
        Some(Value::Str(s)) => !matches!(
            s.trim().to_lowercase().as_str(),
            "false" | "0" | "no" | "off" | ""
        ),
        Some(v) => v.truthy(),
    }
}

/// `float(brush.get(key, default))`, the default when that fails.
pub fn number(b: &Map, key: &str, default: f64) -> f64 {
    match b.get(key) {
        Some(Value::Int(i)) => *i as f64,
        Some(Value::Float(f)) if f.is_finite() => *f,
        Some(Value::Bool(x)) => *x as i64 as f64,
        Some(Value::Str(s)) => s
            .trim()
            .parse()
            .ok()
            .filter(|f: &f64| f.is_finite())
            .unwrap_or(default),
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
        None | Some(Value::Null) => {
            return ACTORS
                .iter()
                .copied()
                .filter(|a| default.contains(a))
                .collect()
        }
        Some(Value::Str(s)) => s
            .replace(',', " ")
            .split_whitespace()
            .map(str::to_string)
            .collect(),
        Some(Value::Array(a)) => a.iter().map(py_str).collect(),
        Some(_) => {
            return ACTORS
                .iter()
                .copied()
                .filter(|a| default.contains(a))
                .collect()
        }
    };
    let found: Vec<&str> = names
        .iter()
        .filter_map(|n| match n.trim().to_lowercase().as_str() {
            "player" | "players" => Some("player"),
            "props" | "prop" | "prop_physics" | "physics" | "physics_props" | "physics props" => {
                Some("props")
            }
            "monsters" | "monster" => Some("monsters"),
            _ => None,
        })
        .collect();
    ACTORS
        .iter()
        .copied()
        .filter(|a| found.contains(a))
        .collect()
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

/// `MainWindow.brush_colour`: its tint if set, else its colour, 0..1. Rust
/// only: a textured brush not tinted is white, as it is drawn.
pub fn brush_colour(b: &Map) -> [f64; 3] {
    let glows = b.get("shader").and_then(Value::as_str) == Some("Glow");
    if !glows && fio_geometry::faces::is_textured(b) && crate::mapview::texture_tint(b) == [1.0; 3]
    {
        return [1.0; 3];
    }
    let v = b
        .get("tint")
        .filter(|v| v.truthy())
        .or_else(|| b.get("colour"));
    normalize_color(v, [0.8, 0.8, 0.8])
}

/// `constants.normalize_color(rgb, default)`: three 0..1 components (one
/// above 1 is read as 0..255), or `default` for a missing or malformed one.
pub fn normalize_color(rgb: Option<&Value>, default: [f64; 3]) -> [f64; 3] {
    let Some(Value::Array(a)) = rgb else {
        return default;
    };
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
    for r in world.things.of_kind(fio_world::Kind::PathNode) {
        let n = world.things.props[r].get("name");
        let n = n.map(py_str).unwrap_or_default();
        if !n.is_empty() {
            out.push(n);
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
            let props = value
                .as_array()
                .is_some_and(|a| a.iter().any(|v| v.as_str() == Some("props")));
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

/// The trigger's Detection Filters. Ticking Props clears "Hurts on contact"
/// ([`set`]) and keeps what it was in `before`; unticking it puts that back
/// (`_disable_trigger_damage_if_props`).
pub fn set_trigger_filters(b: &mut Map, actors: Value, before: &mut Option<bool>) {
    let props = |b: &Map| {
        b.get("trigger_filters")
            .and_then(Value::as_array)
            .is_some_and(|a| a.iter().any(|v| v.as_str() == Some("props")))
    };
    let (had, hurt) = (props(b), flag(b, "hurt", false));
    let _ = set(b, "trigger_filters", actors);
    match (had, props(b)) {
        (false, true) => *before = Some(hurt),
        (true, false) => {
            if let Some(was) = before.take().filter(|was| *was != flag(b, "hurt", false)) {
                set_hurt(b, was);
            }
        }
        _ => {}
    }
}

/// The keys of a brush's edit (`before` to `after`) that go to the rest of
/// the selection: those Python sends through `update_object_prop`. Written
/// on this brush alone: what the page says is (`own`), Hurts on contact
/// (but for the Action's), Needs a key and the values those two bring. The
/// colour has its own rule: see [`recoloured`].
pub fn brush_shared_keys(before: &Map, after: &Map, own: &[&str]) -> Vec<(String, Value)> {
    let changed = |k: &str| before.get(k) != after.get(k);
    let alone = |k: &str| match k {
        "colour" | "door_needs_key" => true,
        "hurt" => !changed("trigger_action"),
        "hurt_amount" => changed("hurt"),
        "door_key_name" => changed("door_needs_key"),
        _ => own.contains(&k),
    };
    after
        .iter()
        .filter(|(k, _)| changed(k) && !alone(k))
        .map(|(k, v)| (k.to_string(), v.clone()))
        .collect()
}

/// `_pick_brush_colour` on another selected brush: its record in `colour`,
/// or None for a kind that takes none.
pub fn recoloured(brush: &Map, colour: &Value) -> Option<Map> {
    let mut b = brush.clone();
    set(&mut b, "colour", colour.clone()).ok().map(|_| b)
}

/// Set `key` on an entity's properties, with what Python's handler does
/// besides.
pub fn set_thing(p: &mut Map, key: &str, value: Value) {
    use fio_entities::prop::{is_physics_setting, PROP_PHYSICS_TYPE};
    let ty = p.get("type").and_then(Value::as_str).unwrap_or("");
    let physics = ty == PROP_PHYSICS_TYPE;
    // update_object_prop: whether a Prop has physics is what it is, not a
    // setting, and a plain Prop is scenery (a preset bringing physics, the
    // Ball, leaves it be).
    if is_prop_type(ty) && (key == "physics_enabled" || (is_physics_setting(key) && !physics)) {
        return;
    }
    // A float property stays a float (`float(value)`).
    let value = keep_float(p.get(key), value);
    match key {
        // A prop_physics always collides as its Simplified shape.
        "collision_shape" if physics => {
            p.insert(
                key,
                Value::Str(fio_entities::prop::PROP_PHYSICS_COLLISION_SHAPE.into()),
            );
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
            // (A new flying one is charcoal: owner. A human has its suit's own.)
            let grey = fio_sim::character::CHARCOAL.map(|c| Value::Int(i64::from(c)));
            let grey = Value::Array(grey.to_vec());
            if value.as_str() == Some("flying") {
                p.insert("tint", grey);
            } else if p.get("tint") == Some(&grey) {
                p.remove("tint");
            }
            p.insert(key, value);
            p.insert("sprite_width", Value::Int(w));
            p.insert("sprite_height", Value::Int(h));
            p.insert("variant", Value::Str("<None>".into()));
        }
        // A flyer's size goes with who it is, and so does the colour it is
        // new in.
        "variant" if p.get("monster_type").and_then(Value::as_str) == Some("flying") => {
            use fio_entities::core_types::{monster_size, ANGEL};
            let angel = value.as_str() == Some(ANGEL);
            let grey = fio_sim::character::CHARCOAL.map(|c| Value::Int(i64::from(c)));
            let grey = Value::Array(grey.to_vec());
            match (angel, p.get("tint")) {
                (true, Some(tint)) if *tint == grey => drop(p.remove("tint")),
                (false, None) => drop(p.insert("tint", grey)),
                _ => {}
            }
            let (w, h) = monster_size("flying", value.as_str().unwrap_or_default());
            p.insert(key, value);
            p.insert("sprite_width", Value::Int(w));
            p.insert("sprite_height", Value::Int(h));
        }
        // update_visibility: a spawner of anything but monsters keeps no
        // monster settings.
        "spawn_type" => {
            let monster = value.as_str() == Some("Monster");
            p.insert(key, value);
            if !monster
                && p.get(SPAWNED).and_then(Value::as_object).is_some_and(|m| {
                    ["monster_type", "variant", "random"]
                        .iter()
                        .any(|k| m.contains_key(k))
                })
            {
                set_spawned(p, |sp| remove(sp, &["monster_type", "variant", "random"]));
            }
        }
        // effect_type_changed: the type's own size, light and emitter.
        "effect_type" if ty == "effect" => {
            let kind = value.as_str().unwrap_or_default().to_uppercase();
            p.insert(key, value);
            let bare = text_of(p, "emitter", "NONE") == "NONE";
            let emitter = match kind.as_str() {
                "ORB" => {
                    p.insert("width", Value::Float(32.0));
                    p.insert("height", Value::Float(32.0));
                    None
                }
                "PARTICLES" => {
                    p.insert("width", Value::Float(32.0));
                    p.insert("height", Value::Float(8.0));
                    p.insert("light_enabled", Value::Bool(false));
                    Some("SMOKE")
                }
                "EXPLOSION" => {
                    if number(p, "lifetime", 0.5) < 0.05 {
                        p.insert("lifetime", Value::Float(0.5));
                    }
                    Some("SPARKS")
                }
                _ => None,
            };
            if let Some(e) = emitter.filter(|_| bare) {
                p.insert("emitter", Value::Str(e.into()));
            }
        }
        // Kept in step for anything that still reads it.
        "explosion_volume" if ty == "effect" => {
            p.insert("silent", Value::Bool(value.as_f64() == Some(0.0)));
            p.insert(key, value);
        }
        // Clear: the default projectile, the key gone.
        "projectile_sprite" if !value.truthy() => {
            p.remove(key);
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
    p.get(SPAWNED)
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default()
}

/// Write `spawn_properties` back, changed by `f`.
pub fn set_spawned(p: &mut Map, f: impl FnOnce(&mut Map)) {
    let mut sp = spawned(p);
    f(&mut sp);
    p.insert(SPAWNED, Value::Object(sp));
}

/// Whether the Fire row shows: the spawner makes Effects, FIRE ones.
pub fn spawns_fire(p: &Map) -> bool {
    text_of(p, "spawn_type", "").to_lowercase() == "effect"
        && text_of(&spawned(p), "effect_type", "FIRE").to_uppercase() == "FIRE"
}

/// `MONSTER_TYPES` and `MONSTER_VARIANTS`.
pub const MONSTER_TYPES: [&str; 2] = ["human", "flying"];
pub fn monster_variants(kind: &str) -> &'static [&'static str] {
    match kind {
        "human" => &["<None>", "variant1", "hazmat"],
        "flying" => &["<None>", fio_entities::core_types::ANGEL],
        _ => &["<None>"],
    }
}

/// What a thing's page needs from the World: the path nodes' names with
/// what each accepts (`affects_type`), and the cutscene files.
#[derive(Clone, Debug, Default)]
pub struct Lists {
    pub nodes: Vec<(String, String)>,
    pub cutscenes: Vec<String>,
    /// The map's navigation meshes, by UUID and name (a monster's page).
    pub meshes: Vec<(String, String)>,
    /// What else a Spawner may spawn at: whoever set it off, the player,
    /// and every named entity ([`Lists::places`]).
    pub places: Vec<String>,
    /// The named movers and where each is (`is_mover` brushes).
    pub movers: Vec<(String, [f64; 3])>,
    /// A decal page's fonts (`font_names`).
    pub fonts: Vec<String>,
    /// The map's item definitions (a prop_physics's Item row).
    pub items: Items,
}

impl Lists {
    pub fn of(world: &fio_world::World, root: &std::path::Path, cutscenes: bool) -> Lists {
        let mut nodes = Vec::new();
        for r in world.things.of_kind(fio_world::Kind::PathNode) {
            let p = &world.things.props[r];
            let n = p.get("name").map(py_str).unwrap_or_default();
            if !n.is_empty() {
                let a = text_of(p, "affects_type", "both").trim().to_lowercase();
                let a = if matches!(a.as_str(), "human" | "flying" | "both") {
                    a
                } else {
                    "both".into()
                };
                nodes.push((n, a));
            }
        }
        let mut files = Vec::new();
        if cutscenes {
            let names = fio_format::user_files::list(root, "cutscenes");
            files.extend(
                names
                    .iter()
                    .filter(|n| n.ends_with(".json"))
                    .map(|n| format!("cutscenes/{n}")),
            );
            files.sort();
        }
        let mut movers = Vec::new();
        for (r, flags) in world.brushes.flags.iter().enumerate() {
            if flags & fio_world::store::brush_flags::MOVER != 0 {
                let n = world.brushes.records[r]
                    .get("name")
                    .map(py_str)
                    .unwrap_or_default();
                if !n.is_empty() {
                    let p = world.brushes.pos[r];
                    movers.push((n, [p.x, p.y, p.z]));
                }
            }
        }
        let items = Items::of(world.level_value("items"));
        Lists {
            nodes,
            cutscenes: files,
            movers,
            fonts: Vec::new(),
            items,
            places: Vec::new(),
            meshes: Vec::new(),
        }
    }

    pub fn places(world: &fio_world::World) -> Vec<String> {
        let t = &world.things;
        let named = (0..t.len())
            .filter(|&r| crate::props::token(&t.kind[r]) != "pathnode")
            .map(|r| t.names[r].to_string());
        let mut names: Vec<String> = named.filter(|n| !n.is_empty()).collect();
        names.sort();
        names.dedup();
        [fio_logic::ACTIVATOR_TOKEN, fio_logic::PLAYER_TOKEN]
            .into_iter()
            .map(String::from)
            .chain(names)
            .collect()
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
        p.insert(
            "parent_offset",
            floats([pos[0] - m[0], pos[1] - m[1], pos[2] - m[2]]),
        );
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
    let rounded = Value::Array(
        values
            .iter()
            .map(|v| Value::Float((v * 1000.0).round() / 1000.0))
            .collect(),
    );
    match region_of(Some(&rounded)) {
        Some(r) => Value::Array(r.iter().map(|v| Value::Float(*v)).collect()),
        None => Value::Str(String::new()),
    }
}

/// The pictures under `root/dir` with one of `exts`, as paths relative to
/// `root` with `/` (what `_normalise_project_asset_path` stores), sorted.
pub fn asset_files(root: &std::path::Path, dir: &str, exts: &[&str]) -> Vec<String> {
    fn walk(root: &std::path::Path, at: &std::path::Path, exts: &[&str], out: &mut Vec<String>) {
        let Ok(entries) = std::fs::read_dir(at) else {
            return;
        };
        for e in entries.flatten() {
            let path = e.path();
            // (A linked folder could lead anywhere, or round.)
            let linked = e.file_type().is_ok_and(|t| t.is_symlink());
            let there = !linked
                || path
                    .strip_prefix(root)
                    .is_ok_and(|rel| fio_format::user_files::in_project(root, rel).is_file());
            if !linked && path.is_dir() {
                walk(root, &path, exts, out);
            } else if there {
                let ext = path
                    .extension()
                    .map(|x| x.to_string_lossy().to_lowercase())
                    .unwrap_or_default();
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
    if dir == "maps" {
        out.extend(
            fio_format::pack_maps::in_folder(&root.join(dir))
                .into_iter()
                .map(|n| format!("maps/{n}")),
        );
    }
    // And the user's own, which a built Fio keeps elsewhere.
    if let Some(own) = fio_format::user_files::dir(root) {
        walk(&own, &own.join(dir), exts, &mut out);
    }
    out.sort_by_cached_key(|s| (s.to_lowercase(), s.clone()));
    out.dedup();
    out
}

/// [`asset_files`] with what the project's packs hold under `dir`
/// (`asset_dialog.get_open_asset_file`): read when a list is opened.
pub fn project_assets(root: &std::path::Path, dir: &str, exts: &[&str]) -> Vec<String> {
    let mut out = asset_files(root, dir, exts);
    let packed = crate::asset_index::AssetIndex::scan(root)
        .pack_assets(&format!("{}/", dir.trim_end_matches('/')));
    let known = |p: &str| {
        p.rsplit_once('.')
            .is_some_and(|(_, e)| exts.contains(&e.to_lowercase().as_str()))
    };
    out.extend(
        packed
            .into_iter()
            .flat_map(|(_, held)| held)
            .filter(|p| known(p)),
    );
    // A texture's material maps are not pictures to pick.
    out.retain(|p| !crate::hd_material::is_companion(p));
    out.sort_by_cached_key(|s| (s.to_lowercase(), s.clone()));
    out.dedup();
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
    let d = b
        .get("water_flow")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_uppercase())?;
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
const SIGHT_SIDES: &[(&str, &str)] = &[
    ("anywhere", "all"),
    ("below", "below"),
    ("above", "above"),
    ("front", "front"),
];
const TOUCH_USE: &[(&str, &str)] = &[("touch", "touch"), ("use", "use")];
const POLL: &[(&str, f64)] = &[("1.0 s", 1.0), ("0.5 s", 0.5), ("0.25 s", 0.25)];
const ACTIONS: &[(&str, &str)] = &[
    ("target", "target"),
    ("hurt", "hurt"),
    ("teleport", "teleport"),
];
const SAVES: &[(&str, &str)] = &[
    ("none", "none"),
    ("quicksave", "quicksave"),
    ("quickload", "quickload"),
];
const DOLLY_WAYS: &[(&str, &str)] = &[
    ("auto", "Auto"),
    ("east", "East"),
    ("west", "West"),
    ("north", "North"),
    ("south", "South"),
];

/// `_create_trigger_tab`.
pub const TRIGGER: &[Field] = &[
    Field::Check { key: "show_aabb_bounds", label: "Show AABB", default: false, invert: false, tip: "" },
    Field::Choice { key: "trigger_type", label: "Trigger Type", items: ONCE_MULTIPLE, default: "Once", tip: "" },
    Field::Choice {
        key: "trigger_activation",
        label: "Activation",
        items: TOUCH_USE,
        default: "touch",
        tip: "touch — fires when player walks inside\nuse — fires when player presses the right mouse button while inside",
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
        tip: "target — fire I/O outputs\nhurt — damage who comes in and stays in: the player, and Monsters too when ticked\nin Detection Filters (e.g. spikes on a ceiling that hurt flying monsters)\nteleport — move player to PathNode",
    },
    Field::Check {
        key: "trigger_deletes",
        label: "Deletes what falls in",
        default: false,
        invert: false,
        tip: "Physics objects that fall in are gone until you stop playing, and the dead leave no body there.\nBarrels and pickups that respawn still come back.\nExample: a bottomless pit. Set Action to hurt with 1000 damage too, and whoever falls in dies.",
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
                tip: "The player's view widens as they walk towards the wall ahead,\nin the trigger's Direction, while they look down it; they keep\ncontrol. Once: the first walk through only. Multiple: every time.",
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
    Field::Preview(Preview::Mover),
    Field::Enabled {
        cond: Cond::Off("rotate", false),
        fields: &[
            Field::Number {
                key: "speed",
                label: "Speed",
                default: 64.0,
            },
            Field::Number {
                key: "distance",
                label: "Distance",
                default: 128.0,
            },
            Field::Vec3 {
                key: "direction",
                label: "Direction",
                default: [0.0, 1.0, 0.0],
            },
        ],
    },
    Field::Group {
        title: "PathNode Waypoint",
        colour: [0x26, 0xA6, 0x9A],
        fields: &[Field::PathNode {
            key: "path_target",
            label: "Path Target",
        }],
    },
    Field::Group {
        title: "Options",
        colour: ORANGE,
        fields: &[
            Field::Check {
                key: "start_on",
                label: "Start moving immediately",
                default: false,
                invert: false,
                tip: "",
            },
            Field::Check {
                key: "rotate",
                label: "Rotate continuously (func_rotating)",
                default: false,
                invert: false,
                tip: "",
            },
            Field::When {
                cond: Cond::On("rotate", false),
                fields: &[Field::Vec3 {
                    key: "rot_axis",
                    label: "",
                    default: [0.0, 1.0, 0.0],
                }],
            },
        ],
    },
];

const DOOR_MODES: &[(&str, &str)] = &[("slide", "Slide"), ("swing", "Swing (hinged)")];
const DOOR_WAYS: &[(&str, &str)] = &[
    ("up", "up"),
    ("down", "down"),
    ("north", "north"),
    ("south", "south"),
    ("east", "east"),
    ("west", "west"),
];
const HINGES: &[(&str, &str)] = &[("min", "-X / -Z end"), ("max", "+X / +Z end")];
const SIDES: &[(&str, &str)] = &[
    ("away", "Away from the opener"),
    ("positive", "Towards +X / +Z"),
    ("negative", "Towards -X / -Z"),
];
pub const KEYS: &[(&str, &str)] = &[
    ("blue_key", "blue_key"),
    ("red_key", "red_key"),
    ("yellow_key", "yellow_key"),
    ("custom", "custom"),
];

/// `_create_door_tab`.
pub const DOOR: &[Field] = &[
    Field::Preview(Preview::Door),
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
                fields: &[
                    Field::Choice { key: "door_key_name", label: "Key Name", items: KEYS, default: "blue_key", tip: "" },
                    Field::DoorKey,
                ],
            },
        ],
    },
];

const SHAPES: &[(&str, &str)] = &[("mesh", "Mesh"), ("aabb", "AABB")];

const fn unit_spin(
    key: &'static str,
    label: &'static str,
    default: f64,
    tip: &'static str,
) -> Field {
    Field::Spin {
        key,
        label,
        min: 0.0,
        max: 1.0,
        step: 0.05,
        decimals: 2,
        suffix: "",
        default,
        store: Store::Float,
        tip,
    }
}
const fn damping(key: &'static str, label: &'static str, default: f64, tip: &'static str) -> Field {
    Field::Spin {
        key,
        label,
        min: 0.0,
        max: 100.0,
        step: 0.01,
        decimals: 3,
        suffix: "",
        default,
        store: Store::Float,
        tip,
    }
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
    Field::Rows(BRUSH_CARRY),
];

const fn carry_spin(
    key: &'static str,
    label: &'static str,
    min: f64,
    default: f64,
    tip: &'static str,
) -> Field {
    Field::Spin {
        key,
        label,
        min,
        max: 10000.0,
        step: 1.0,
        decimals: 1,
        suffix: "",
        default,
        store: Store::Float,
        tip,
    }
}

/// A physics brush's carrying (Rust-only, owner 2026-12-21: "a
/// prop_physics is a prop_physics"): a prop_physics's Carryable box
/// (`Collect::Interaction`, without Collectible: a brush gives nothing) and
/// the carry settings its Advanced tab lists (`advanced_properties`), the
/// same keys, defaults and meaning (`brush_body::carry_defaults`).
pub const BRUSH_CARRY: &[Field] = &[
    Field::Heading("Interaction"),
    Field::Check {
        key: "carry_enabled",
        label: "Carryable",
        default: false,
        invert: false,
        tip: "Allow the player to carry and drop this brush, as a prop_physics: picked up and put down with use, thrown with a \
              click, the heavier the shorter. From 200 kg it is too heavy to pick up.",
    },
    carry_spin("carry_reach", "Carry Reach", 0.0, 110.0, "How far from the eye the player can pick it up."),
    carry_spin(
        "carry_distance",
        "Carry Distance",
        0.0,
        55.0,
        "The gap from the eye to its near side while it is carried.",
    ),
    Field::Vec3 { key: "carry_offset", label: "Carry Offset", default: [0.0, -6.0, 0.0] },
    carry_spin("drop_velocity", "Drop Velocity", -10000.0, 0.0, "Upward speed it is given when put down."),
    Field::Vec3 { key: "drop_angular_velocity", label: "Drop Angular Velocity", default: [0.0, 0.0, 0.0] },
];

const GRAVITY_WAYS: &[(&str, &str)] = &[
    ("down", "Down"),
    ("up", "Up"),
    ("north", "North"),
    ("south", "South"),
    ("east", "East"),
    ("west", "West"),
];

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

/// A section's own page.
pub const SECTION: &[Field] = &[
    Field::Check {
        key: "section_on",
        label: "On at start",
        default: true,
        invert: false,
        tip: "Off, everything in it is hidden and switched off when Play starts, until its TurnOn (or Toggle) input turns it on.",
    },
    Field::Check {
        key: "section_auto",
        label: "Only while a player is inside",
        default: false,
        invert: false,
        tip: "A player inside turns it on; with nobody inside it is off.",
    },
    Field::Hint("Everything the box touches belongs to it. Where sections overlap, a thing stays on while any of them is on."),
];

const fn slider(key: &'static str, label: &'static str, default: f64, tip: &'static str) -> Field {
    Field::Slider {
        key,
        label,
        lo: 0,
        hi: 100,
        scale: 100.0,
        default,
        decimals: 2,
        tip,
    }
}
const fn ior(key: &'static str, default: f64, tip: &'static str) -> Field {
    Field::Slider {
        key,
        label: "Refraction",
        lo: 100,
        hi: 250,
        scale: 100.0,
        default,
        decimals: 2,
        tip,
    }
}

/// `_create_glass_properties`.
pub const GLASS: &[Field] = &[Field::Group {
    title: "Glass Properties",
    colour: [0x00, 0xBF, 0xFF],
    fields: &[
        Field::Colour {
            key: "glass_color",
            label: "Tint Colour",
            default: [0.9, 0.95, 1.0],
        },
        slider("glass_opacity", "Opacity", 0.3, ""),
        Field::Group {
            title: "Distortion Effects",
            colour: [0x87, 0xCE, 0xEB],
            fields: &[
                slider(
                    "glass_distortion",
                    "Warp Strength",
                    0.5,
                    "How much the view through glass is warped",
                ),
                ior(
                    "glass_refraction",
                    1.5,
                    "Index of refraction (1.0=air, 1.5=glass, 2.4=diamond)",
                ),
                slider(
                    "glass_roughness",
                    "Roughness",
                    0.0,
                    "Surface roughness (0=clear, 1=frosted)",
                ),
            ],
        },
        Field::Group {
            title: "Fresnel Effect",
            colour: [0x98, 0xFB, 0x98],
            fields: &[slider(
                "glass_fresnel",
                "Intensity",
                0.5,
                "Edge reflection intensity",
            )],
        },
    ],
}];

/// `_add_emissive_rows`.
const fn emissive(tip: &'static str) -> [Field; 2] {
    [
        Field::Check {
            key: "emissive",
            label: "Emissive",
            default: false,
            invert: false,
            tip,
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
            label: "Glow Colour",
            reset: false,
            tip: "The brush's colour -- the same setting as Appearance >\nBrush Colour and the Asset Browser's Tint button: what it\nglows in, and lights its surroundings with when Emissive.",
        },
        // _make_slider(.., 300, 1000): above 100 the slider holds the value
        // itself.
        Field::Slider { key: "glow_intensity", label: "Intensity", lo: 300, hi: 1000, scale: 1.0, default: 3.0, decimals: 2, tip: "How brightly the brush itself shines: its colour, this many times.\nWith full lighting a brighter one also has a wider glow about it.\nIt lights up nothing else: tick Emissive for that." },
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
        Field::Colour {
            key: "fog_color",
            label: "Fog Colour",
            default: [0.5, 0.6, 0.7],
        },
        Field::Number {
            key: "fog_density",
            label: "Density",
            default: 2.0,
        },
        // Rust Fio's own: Python keeps the key and draws its haze. Quake 3's fog distance, in world units; 0: from Density.
        Field::Number {
            key: crate::fog_volume::DISTANCE_KEY,
            label: "Opaque Distance",
            default: 0.0,
        },
    ],
}];

/// `_create_appearance_tab`.
pub const APPEARANCE: &[Field] = &[
    Field::BrushColour {
        label: "Brush Colour",
        reset: true,
        tip: "",
    },
    Field::Check {
        key: crate::smooth_brushes::KEY,
        label: "Smooth Shading",
        default: false,
        invert: false,
        tip: "Light its flat faces as one rounded surface, together with the\nsmooth brushes it touches. Its shape stays as it is.",
    },
];

// ---------------------------------------------------------------------------
// Entities' groups (`_build_*_group`), under their Properties rows
// ---------------------------------------------------------------------------

const PATROL_MODES: &[(&str, &str)] = &[
    ("loop", "loop"),
    ("ping_pong", "ping_pong"),
    ("once", "once"),
];

/// Under a monster's Properties rows: how it looks.
pub const MONSTER: &[Field] = &[
    Field::When {
        cond: Cond::Is("monster_type", "flying", "human"),
        fields: &[Field::Asset {
            key: "projectile_sprite",
            label: "Projectile Sprite",
            dir: "assets/sprites/monsters",
            fallback: "assets/sprites",
            exts: &["png", "jpg", "jpeg", "bmp", "tga"],
            strip: "",
            placeholder: "Default: assets/sprites/projectile.png",
            tip: "The picture this monster's projectiles are drawn with",
        }],
    },
    Field::Check {
        key: "lit_by_world",
        label: "Lit by world",
        default: true,
        invert: false,
        tip: "On: it is as bright as the place it stands in. For example, it\ngrows dark in a shadow and red beside a red lamp.\nOff: always bright, as if it glowed.",
    },
    Field::CustomiseSprites,
];

/// A monster's AI tab: `_build_monster_groups`' AI and Behaviour Flags
/// (Python has them under its Properties rows), and what it carries and
/// collects (Rust only).
pub const MONSTER_AI: &[Field] = &[
    Field::Heading("Senses"),
    Field::Pairs(&[
        Field::Eye { spin: &Field::Spin { key: "sight", label: "Hearing", min: 0.0, max: 9999.0, step: 1.0, decimals: 0, suffix: " u", default: 512.0, store: Store::Int, tip: "Hearing range: how far away this monster hears gunfire and other\nnoise (further while it is alerted). Sight is a fixed 1024 units." }, colour: [0xF0, 0x80, 0x00], tip: "" },
        Field::Check { key: "can_hear", label: "Hears gunfire", default: false, invert: false, tip: "" },
    ]),
    Field::Heading("Behaviours"),
    Field::Pairs(&[
        Field::Check { key: "fooled_by_dark", label: "Fooled by the dark", default: false, invert: false, tip: "It sees somebody in the dark only from near by, so players can hide\nin shadows. Lamps, fires and the sun count, and a shot gives away\nwho fires it. Example: a guard passes you in a dark corner." },
        Field::Check { key: "remembers", label: "Remembers", default: false, invert: false, tip: "It cannot see through walls. It keeps in mind where it last saw or\nheard its enemy and which way they went, and looks there. After ten\nseconds that fades. Off: within 1024 units it knows where they are." },
        Field::Check { key: "flees", label: "Flees when weak", default: false, invert: false, tip: "With a third of its health left it runs: to health it can reach, if\nCollects health is on, else out of sight. Then it comes back." },
        Field::Check { key: "hunts", label: "Hunts", default: false, invert: false, tip: "Its enemy is not where it last saw them: it goes on to where they\nmay have gone, one place after the other, for half a minute.\nExample: you slip through a door, and it looks into that room." },
    ]),
    Field::Slider { key: "ai_skill", label: "Skill", lo: 0, hi: 100, scale: 1.0, default: 100.0, decimals: 0, tip: "0, easy: it takes a second to react, turns slowly and misses two\nshots of three. 100, hard: it shoots at once and never misses, as\nmonsters always did. Example: 60 for a fair fight." },
    Field::Heading("Side"),
    Field::Pairs(&[
        Field::Pick { key: "team", label: "Team", items: &["(none)", "1", "2", "3", "player"], tip: "(none): attacks the player and takes no side among monsters.\n1, 2, 3: attacks monsters of every other team, else the player.\nplayer: on the player's side; attacks the monsters that hunt the player." },
        Field::Check { key: "non_hostile", label: "Non-hostile", default: false, invert: false, tip: "A neutral NPC: never attacks anyone, even when hurt.\nIt patrols and looks into noises. Leave Team at (none)\nand no monster attacks it either." },
    ]),
    Field::Heading("Patrol"),
    Field::Pairs(&[
        Field::Check { key: "patrol", label: "Patrol", default: false, invert: false, tip: "Monster walks toward selected PathNode when player is not in sight" },
        Field::When { cond: Cond::On("patrol", false), fields: &[Field::Choice { key: "patrol_mode", label: "", items: PATROL_MODES, default: "loop", tip: "Patrol Mode: what it does at the last node" }] },
    ]),
    Field::When { cond: Cond::On("patrol", false), fields: &[Field::PatrolNode] },
    Field::Navigation,
    Field::When { cond: Cond::Is("monster_type", "flying", "human"), fields: &[Field::Spin { key: "keeps_off", label: "Keeps off", min: 0.0, max: 1000.0, step: 25.0, decimals: 0, suffix: " units", default: 0.0, store: Store::Int, tip: "How far from its enemy it stays while it shoots.\n0: it comes as near as it can, and bites. 250: it hovers\nthere and spits, and backs away from whoever comes nearer.\nIt still bites whoever touches it." }, Field::Spin { key: "leads", label: "Aims ahead", min: 0.0, max: 100.0, step: 5.0, decimals: 0, suffix: " %", default: 0.0, store: Store::Int, tip: "Its ball takes a while to get there. 0: it aims at where its\nenemy is. 100: at where they will be by then, if they go on\nas they do. 50: half way between." }] },
    Field::Spin { key: "strays", label: "Strays from its route", min: 0.0, max: 100.0, step: 5.0, decimals: 0, suffix: " %", default: 0.0, store: Store::Int, tip: "In a map with navigation: how much it wanders off its route.\n0: it follows it exactly. 50: about half the time it goes a way\nof its own, and comes back to the route when it is lost or stuck." },
    Field::Spin { key: "jumps", label: "Jumps", min: 0.0, max: 100.0, step: 5.0, decimals: 0, suffix: " %", default: 0.0, store: Store::Int, tip: "How often one that walks jumps, forwards, as a player does.\nIt does so in a fight, now and then on its way, and when it is stuck.\n0: never. Example: 40." },
    Field::Spin { key: "detours", label: "Longer ways", min: 0.0, max: 100.0, step: 5.0, decimals: 0, suffix: " %", default: 0.0, store: Store::Int, tip: "In a map with navigation: how much longer than the shortest\na way may be that it takes on a long trip.\n0: it always goes the shortest. 40: where there are really\ndifferent ways at most 40 % longer, it takes one or another,\nthe shorter ones more often, and keeps to it until it is there." },
    Field::Pairs(&[
        Field::Check { key: "moves_props", label: "Clears its way", default: false, invert: false, tip: "In a map with navigation: something that stands in its way it\nsteps round, or picks up and throws aside. What nobody can lift it\ngoes another way round. It only knows of what it has walked into.\nExample: chairs somebody has piled up in a corridor." },
        Field::Check { key: "calls_lifts", label: "Calls lifts", default: false, invert: false, tip: "In a map with navigation: it presses the buttons of a lift as a\nplayer does. For example, it calls the lift to its floor, steps in,\npresses 3, and gets off there. Off: it only rides lifts that come\nby themselves." },
        Field::Check { key: "portal_aware", label: "Portal awareness", default: false, invert: false, tip: "Follows path nodes it sees through portals" },
    ]),
    Field::Heading("At Start"),
    Field::Pairs(&[
        Field::Check { key: "triggered", label: "Trigger", default: false, invert: false, tip: "Monster starts dormant — must be woken via I/O" },
        Field::Check { key: "wake_on_sight", label: "Wakes on sight", default: true, invert: false, tip: "Wakes when an enemy comes within sight range: the player,\nor a monster of an enemy team" },
        Field::Check { key: "dead", label: "Dead", default: false, invert: false, tip: "Placed in dead/inactive state at world start" },
    ]),
    Field::Heading("Supplies"),
    Field::Pairs(&[
        Field::Check { key: "limited_ammo", label: "Limited ammo", default: false, invert: false, tip: "Off: it never runs out.\nOn: each shot uses one (a rocket launcher uses its rockets,\nwhich are in its Inventory). With none left it backs away\n(a flying monster closes in to bite)." },
        Field::When { cond: Cond::On("limited_ammo", false), fields: &[Field::Spin { key: "ammo", label: "", min: 0.0, max: 99999.0, step: 1.0, decimals: 0, suffix: "", default: fio_ai::supplies::DEFAULT_AMMO as f64, store: Store::Int, tip: "The shots it begins with, and the most it can carry" }] },
    ]),
    Field::Pairs(&[
        Field::Check { key: "takes_health", label: "Collects health", default: false, invert: false, tip: "Takes health pickups it walks over when it is hurt,\nup to the health it began with. Sml health it takes also when it is whole" },
        Field::Check { key: "seeks_pickups", label: "Seeks pickups", default: false, invert: false, tip: "At half its health, or a quarter of its ammo, it breaks off\nand walks to the nearest pickup it can see and collect.\nWith Weapons on and none carried, it goes for a weapon." },
        Field::When { cond: Cond::On("limited_ammo", false), fields: &[Field::Check { key: "takes_ammo", label: "Collects ammo", default: false, invert: false, tip: "Takes ammo pickups it walks over when it has fired some,\nand rockets, up to 20, if it has an Inventory" }] },
    ]),
    Field::Heading("Inventory"),
    Field::Pairs(&[
        Field::Check { key: "inventory_enabled", label: "Inventory", default: false, invert: false, tip: "It can carry things: weapons, keys, or anything you name.\nThe inputs GiveItem, TakeItem and CheckItem work on them." },
        Field::When { cond: Cond::On("inventory_enabled", false), fields: &[Field::Check { key: "uses_weapons", label: "Weapons", default: false, invert: false, tip: "Picks up weapons it touches, and shoots with the best it\ncarries for the distance and the ammo it has. The pistol\ndoes its Damage, the shotgun 3 times that, a rocket more.\nA flying one with none uses its mouth, which costs no ammo." }, Field::When { cond: Cond::On("uses_weapons", false), fields: &[Field::Check { key: "careful_fire", label: "Careful with rockets", default: false, invert: false, tip: "It shoots with something else while a friend is where a rocket\nwould burst, or somebody is about to walk into its way." }, Field::Spin { key: "shoots_every", label: "Shoots every", min: 0.1, max: 60.0, step: 0.1, decimals: 2, suffix: " s", default: 1.5, store: Store::Float, tip: "The seconds from one shot to the next, with any weapon. A weapon that\ntakes longer is waited for. Below 1.5 it is up to a third more each time,\nas nobody clicks like a clock. Example: 0.5, about as fast as a person." },
            Field::Spin { key: "rocket_jumps", label: "Rocket jumps", min: 0.0, max: 100.0, step: 5.0, decimals: 0, suffix: " %", default: 0.0, store: Store::Int, tip: "In a map with navigation: how often it takes a rocket at its own\nfeet up to a ledge it can only drop from. It needs a rocket launcher,\na rocket and the health for it. 0: never. Example: 50, half the time." }] }, Field::Check { key: "takes_keys", label: "Collects keys", default: false, invert: false, tip: "Takes keys it walks over. A monster with a door's key opens\nthat door, and keeps the key." }, Field::Check { key: "drops_items", label: "Drops items", default: false, invert: false, tip: "When it dies, its weapons, keys and ammo are left as pickups.\nItems you named yourself stay with the body." }] },
    ]),
    Field::When { cond: Cond::On("inventory_enabled", false), fields: &[Field::Inventory] },
];

/// What Fio knows a monster can carry, by the names of its items and keys.
pub const CARRIED: [(&str, &str); 7] = [
    ("gun1", "Pistol"),
    ("gun2", "Shotgun"),
    ("gun3", "Rocket Launcher"),
    ("rockets", "Rockets"),
    ("blue_key", "Blue Key"),
    ("red_key", "Red Key"),
    ("yellow_key", "Yellow Key"),
];

const COLLECTED_BY: &[(&str, &str)] = &[
    ("everyone", "everyone"),
    ("players", "players only"),
    ("monsters", "monsters only"),
];

const CHARACTER_TIP: &str = "Who the player is in this map, whatever is chosen in Settings.\n\
    Marine, Brute, Hazmat, Red flyer, Blue flyer or Flyer. The flyers fly: look where you want to go.\n\
    After a comma: No helmet, Helmet or Hood, and the colour of the suit, or of the flyer.\n\
    Example: Marine, No helmet, #c62828";
const AFFECTS: &[(&str, &str)] = &[("human", "human"), ("flying", "flying"), ("both", "both")];

/// What a path node's cable is like, while it has one.
const CABLE: &[Field] = &[
    Field::Spin {
        key: cables::TENSION,
        label: "Tension",
        min: cables::LOOSEST,
        max: 1.0,
        step: 0.05,
        decimals: 2,
        suffix: "",
        default: cables::DEFAULT_TENSION,
        store: Store::Float,
        tip: "1.0: a straight line between the two nodes.\n0.1: fully loose, it hangs half as deep as it is long.",
    },
    Field::Spin {
        key: cables::SWAY,
        label: "Sway",
        min: 0.0,
        max: 1.0,
        step: 0.05,
        decimals: 2,
        suffix: "",
        default: 0.0,
        store: Store::Float,
        tip: "How much the air moves it in Play. 0: it hangs still.\nA loose cable swings slowly and far, a tight one fast and little.\nExample: 0.4 beside a large fan.",
    },
    Field::Choice {
        key: cables::LOOK,
        label: "Appearance",
        items: LOOKS,
        default: cables::CABLE,
        tip: "A cable, flags that hang from it, or a string of glowing bulbs.\nThey follow it however it sags.",
    },
    Field::When {
        cond: Cond::Is(cables::LOOK, cables::FESTOON, cables::CABLE),
        fields: &[
            Field::Choice {
                key: cables::BULBS,
                label: "Bulbs",
                items: BULBS,
                default: "warm",
                tip: "Warm white; red, amber, green and blue in turn; or all of one colour\nof your own. They always glow.",
            },
            Field::When {
                cond: Cond::Is(cables::BULBS, cables::ONE, "warm"),
                fields: &[Field::Colour {
                    key: cables::BULB_COLOUR,
                    label: "Bulb colour",
                    default: cables::DEFAULT_BULB,
                }],
            },
            Field::Check {
                key: cables::GIVES_LIGHT,
                label: "Gives light",
                default: false,
                invert: false,
                tip: "The bulbs light what is round them. One soft light stands for\nabout eleven bulbs, without shadows, so a long string costs little.",
            },
            Field::When {
                cond: Cond::On(cables::GIVES_LIGHT, false),
                fields: &[Field::Spin {
                    key: cables::STRENGTH,
                    label: "Strength",
                    min: 0.0,
                    max: 10.0,
                    step: 0.1,
                    decimals: 1,
                    suffix: "",
                    default: 1.0,
                    store: Store::Float,
                    tip: "How brightly it lights its surroundings",
                }],
            },
        ],
    },
    Field::When {
        cond: Cond::Is(cables::LOOK, cables::BUNTING, cables::CABLE),
        fields: &[Field::Choice {
            key: cables::FLAGS,
            label: "Style",
            items: FLAGS,
            default: "orange_green",
            tip: "Vintage: burnt orange, mint, cream and brown.",
        }],
    },
    Field::When {
        cond: Cond::Isnt(cables::LOOK, cables::BUNTING, cables::CABLE),
        fields: &[
            Field::Spin {
                key: cables::THICKNESS,
                label: "Thickness",
                min: 0.1,
                max: 256.0,
                step: 0.5,
                decimals: 1,
                suffix: " u",
                default: cables::DEFAULT_THICKNESS,
                store: Store::Float,
                tip: "",
            },
            Field::When {
                cond: Cond::Is(cables::TEXTURE, "", ""),
                fields: &[Field::Colour {
                    key: cables::COLOUR,
                    label: "Colour",
                    default: cables::DEFAULT_COLOUR,
                }],
            },
            Field::When {
                cond: Cond::Isnt(cables::TEXTURE, "", ""),
                fields: &[Field::Colour {
                    key: cables::COLOUR,
                    label: "Tint",
                    default: [1.0; 3],
                }],
            },
            Field::Asset {
                key: cables::TEXTURE,
                label: "Texture",
                dir: "assets/textures",
                fallback: "assets/textures",
                exts: &["gif", "png", "jpg", "jpeg", "bmp", "tga", "webp"],
                strip: "assets/textures/",
                placeholder: "Its colour alone",
                tip: "Wrapped once round the cable, and repeated along it.",
            },
        ],
    },
];

const LOOKS: &[(&str, &str)] = &[
    ("Cable", cables::CABLE),
    ("Bunting", cables::BUNTING),
    ("Festoon", cables::FESTOON),
];
const BULBS: &[(&str, &str)] = &[
    ("Warm white", "warm"),
    ("Coloured", cables::COLOURED),
    ("One colour", cables::ONE),
];
const FLAGS: &[(&str, &str)] = &[
    ("Orange/Green", "orange_green"),
    ("Vintage", cables::VINTAGE),
];

const LINKS: &[(&str, &str)] = &[("Path", "path"), ("Cable", cables::CABLE)];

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
        Field::Check {
            key: "show_radius",
            label: "Show radius",
            default: false,
            invert: false,
            tip: "",
        },
        Field::Choice {
            key: "affects_type",
            label: "Affects Type",
            items: AFFECTS,
            default: "both",
            tip: "Which monster types may use this node",
        },
        Field::NextNode,
        // Rust Fio's own (`cables`): Python leaves the keys alone.
        Field::When {
            cond: Cond::Isnt("next_node", "", ""),
            fields: &[
                Field::Choice {
                    key: cables::LINK,
                    label: "Link",
                    items: LINKS,
                    default: "path",
                    tip: "What joins this node to the next one: only the path, or a cable\n\
                          that hangs between them, in the editor and in Play.",
                },
                Field::When {
                    cond: Cond::Is(cables::LINK, cables::CABLE, "path"),
                    fields: CABLE,
                },
            ],
        },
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

/// When a camera that stands still is what is seen (`fio_sim::views`).
const VIEW_TIMES: &[Field] = &[
    Field::Check {
        key: views::AT_START,
        label: "Show when the map starts",
        default: false,
        invert: false,
        tip: "Before play begins the player sees what this camera sees, and nothing moves yet.\n\
              Any key begins at once. Of several cameras one is chosen.\n\
              Not for a camera with a cutscene or a path.\n\
              Example: the whole castle from afar, then the player stands at its gate.",
    },
    Field::Check {
        key: views::TO_SPECTATORS,
        label: "Show to spectators",
        default: false,
        invert: false,
        tip: "Whoever only watches the game begins here, looking as this camera does.\n\
              Not for a camera with a cutscene or a path.\n\
              Example: high over an arena, to see everybody who fights.",
    },
    Field::Check {
        key: views::AT_END,
        label: "Show when it ends",
        default: false,
        invert: false,
        tip: "What is seen behind the words when the level is complete or the match is over.\n\
              Not for a camera with a cutscene or a path.\n\
              Example: the arena from above, behind the scores.",
    },
    Field::Enabled {
        cond: Cond::On(views::AT_START, false),
        fields: &[Field::Spin {
            key: views::SECONDS,
            label: "Seconds at the start",
            min: 0.0,
            max: 600.0,
            step: 0.5,
            decimals: 1,
            suffix: " s",
            default: views::SECONDS_DEFAULT,
            store: Store::Float,
            tip: "How long the view at the start stays. 0: until a key is pressed.\n\
                  Example: 3 for a short look, 0 to wait for the player.",
        }],
    },
];

/// `_build_logic_camera_group`, below the camera's own views.
pub const LOGIC_CAMERA: &[Field] = &[Field::Group {
    title: "View",
    colour: [0x42, 0xA5, 0xF5],
    fields: &[
        Field::Enabled {
            cond: Cond::Is("cutscene_file", "", ""),
            fields: &[Field::Enabled {
                cond: Cond::Is("path_target", "", ""),
                fields: VIEW_TIMES,
            }],
        },
        Field::Degrees {
            key: views::ROTATION,
            index: 0,
            label: "Pitch",
            most: 90.0,
            tip: "How far up it looks: -90 is straight down.\n\
                  Hold Shift and drag from the camera in a 2D view or the 3D view to aim it by hand.\n\
                  Example: -30 to look down on a yard.",
        },
        Field::Degrees {
            key: views::ROTATION,
            index: 1,
            label: "Yaw",
            most: 180.0,
            tip: "Which way it looks, level: 0 is +X, 90 is +Z, as a Player Start's angle.\n\
                  Hold Shift and drag from the camera in a 2D view or the 3D view to aim it by hand.\n\
                  Example: 180 to look to -X.",
        },
        Field::Degrees {
            key: views::ROTATION,
            index: 2,
            label: "Roll",
            most: 180.0,
            tip: "How far it leans to its right.\n\
                  Example: 10 for a picture that hangs a little crooked.",
        },
        Field::LookThrough,
    ],
}, Field::Group {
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
            tip: "How wide it sees, in a cutscene and in a view. 0: as wide as the player.\n\
                  Example: 40 looks closer, as through a lens.",
        },
        Field::Check {
            key: "look_ahead",
            label: "Look at next node",
            default: true,
            invert: false,
            tip: "Camera smoothly faces the next PathNode",
        },
        Field::Check {
            key: fio_sim::cutscene::SHOW_PLAYER,
            label: "Show the player",
            default: true,
            invert: false,
            tip: "The player's character is seen where the player stands, when the camera looks there.",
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
        Field::Preview(Preview::Shake),
    ],
}];

/// `sorted(ENTITY_TYPES)`: what a spawner may make, by class name.
const SPAWN_TYPES: &[(&str, &str)] = &[
    ("BigWorld", "BigWorldSettings"),
    ("Decal", "Decal"),
    ("Effect", "Effect"),
    ("Goal", "Goal"),
    ("LevelChanger", "WorldChanger"),
    ("Light", "Light"),
    ("LightVolume", "LightVolume"),
    ("LogicCamera", "LogicCamera"),
    ("LogicCommand", "LogicCommand"),
    ("LogicDice", "LogicDice"),
    ("LogicGate", "LogicGate"),
    ("LogicRelay", "LogicRelay"),
    ("LogicSpawner", "LogicSpawner"),
    ("LogicState", "LogicState"),
    ("LogicSwap", "LogicSwap"),
    ("LogicTimer", "LogicTimer"),
    ("Monster", "Monster"),
    ("PathNode", "PathNode"),
    ("PlayerStart", "PlayerStart"),
    ("Portal", "Portal"),
    ("Prop", "Prop"),
    ("Receptacle", "Receptacle"),
    ("ReflectionProbe", "ReflectionProbe"),
    ("Shake", "Shake"),
    ("Speaker", "Speaker"),
    ("prop_physics", "prop_physics"),
];

/// `_build_spawner_group`: the Spawner group, then Monster Spawn Settings
/// while it spawns monsters.
pub const SPAWNER: &[Field] = &[
    Field::Group {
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
            Field::PathNode {
                key: "target_node",
                label: "Target Node",
            },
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
                tip:
                    "Scatter each Spawn's entities this far around the spawn point. 0 = all on it.",
            },
            Field::SpawnFire,
        ],
    },
    Field::When {
        cond: Cond::Is("spawn_type", "monster", "Monster"),
        fields: &[Field::Group {
            title: "Monster Spawn Settings",
            colour: [0xF0, 0x80, 0x00],
            fields: &[Field::SpawnMonster],
        }],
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
            | Field::Vec3Tip { key, .. }
            | Field::Degrees { key, .. }
            | Field::Colour { key, .. }
            | Field::Actors { key, .. }
            | Field::PathNode { key, .. }
            | Field::Percent { key, .. }
            | Field::Pick { key, .. } => out.push(key),
            Field::Inventory => out.push("inventory"),
            Field::MonsterType => out.extend(["monster_type", "variant", "helmet", "tint"]),
            Field::PatrolNode => out.push("patrol_target"),
            Field::Navigation => out.push(fio_nav::MONSTER_KEY),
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
            Field::Text { key, .. }
            | Field::PercentSlider { key, .. }
            | Field::Tint { key, .. } => out.push(key),
            Field::Font => out.push("font"),
            Field::Swap => out.extend([
                "targets",
                "looks",
                "pick",
                "on_play",
                "no_repeat",
                "unseen",
                "disabled",
            ]),
            Field::KeyValue => out.extend(["store_name", "persistent", "capacity", "initial_data"]),
            Field::SpawnFire | Field::SpawnMonster => out.push(SPAWNED),
            Field::StartPrimary => out.push("primary"),
            Field::PlayWith => out.push("play_with"),
            Field::SkyImage => out.push("sky_image"),
            Field::SkyCycle => out.push("sky_cycle"),
            Field::HdSky => out.extend(fio_sim::hd_sky::FIELDS.iter().map(|f| f.key)),
            Field::Shimmer => out.extend(["shimmer", "shimmer_pulse", "color"]),
            Field::Note(_) | Field::Hint(_) | Field::Warn(_) => {}
            Field::Representation => out.extend(["render_mode"]),
            Field::ModelPreset => out.push("model_path"),
            Field::BarrelVariant => out.extend(["model_path", "tint"]),
            Field::Vector { key, .. } | Field::File { key, .. } => out.push(key),
            Field::SpriteSize => out.push("sprite_size"),
            Field::PropCollision => out.extend(["no_collision", "collision_shape"]),
            Field::CollisionShow | Field::CollisionStatus | Field::CollisionButtons => {}
            Field::Heading(_) | Field::Preview(_) | Field::Flames(_) | Field::DoorKey => {}
            Field::LookThrough => {}
            Field::CustomiseSprites => {
                out.extend(["custom_idle", "custom_shoot", "custom_dead", "sprite_2d"])
            }
            Field::Eye { spin, .. } => keys_of(std::slice::from_ref(spin), out),
            Field::Destination => out.push("destination_spawn"),
            Field::Sound { key } => out.push(key),
            Field::Collect(c) => out.extend(match c {
                Collect::Interaction => &["carry_enabled", "collect_enabled"][..],
                Collect::Kind => &["collect_type"],
                Collect::Item => &["collect_item"],
                Collect::Key => &["collect_key_name"],
                Collect::Activation => &["collect_activation"],
                Collect::Sprite => &["collect_custom_sprite"],
                Collect::Respawn => &["collect_respawns", "collect_respawn_time", "respawn_timer"],
                Collect::Lit => &["collect_lit"],
            }),
            Field::Explodes => out.push("explosive"),
            Field::Loudness { key, .. } => out.push(key),
            Field::Wreck => out.extend(["wreck", "leaves_husk"]),
            Field::Fuse => out.push("fuse"),
            Field::Topples => out.push("topples"),
            Field::PhysicsShape => out.push("collision_shape"),
            Field::CollisionSize => out.push("collision_size"),
            Field::Section { fields, .. } => keys_of(fields, out),
            Field::Group { fields, .. }
            | Field::When { fields, .. }
            | Field::Enabled { fields, .. }
            | Field::Rows(fields)
            | Field::Pairs(fields) => keys_of(fields, out),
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
    Field::Rgb255 {
        key: "colour",
        label: "Colour",
        default: [255, 255, 255],
    },
    Field::Check {
        key: "spot_enabled",
        label: "Spotlight",
        default: false,
        invert: false,
        tip: "Shine one way only, in a cone. Its beam shows in volumetric\nfog and lights drifting DUST.",
    },
    spot(
        "spot_yaw",
        "Spot Yaw",
        (-360.0, 360.0),
        0.0,
        "Which way it shines, level: 0 is +X, 90 is -Z.",
    ),
    spot(
        "spot_pitch",
        "Spot Pitch",
        (-90.0, 90.0),
        -90.0,
        "How far up it shines: -90 is straight down.",
    ),
    spot(
        "spot_angle",
        "Spot Angle",
        (2.0, 170.0),
        45.0,
        "How wide the cone is, from edge to edge.",
    ),
    Field::Check {
        key: "follows_sun",
        label: "Follows the sun",
        default: false,
        invert: false,
        tip: "In a map whose sky cycle moves the sun, this light stands in\nfor it: it goes round the point below on the sun's side, as far\noff as it is placed, and faces it. Simple lighting needs one, unless\nthe Player Start's Sun in simple lighting is above 0. Where the Player\nStart's own Sun shines, this light is out: else there would be\ntwo suns.",
    },
    Field::When {
        cond: Cond::On("follows_sun", false),
        fields: &[Field::Vec3Tip {
            key: "sun_aim",
            label: "Shines at",
            default: [0.0, 0.0, 0.0],
            tip: "The point the light goes round and shines at, in the world.",
        }],
    },
    Field::AttachMover,
    Field::FollowPath,
    Field::Rows(TEXTURE_ROWS),
];

/// A row of a Light's Spotlight, in degrees.
const fn spot(
    key: &'static str,
    label: &'static str,
    (min, max): (f64, f64),
    default: f64,
    tip: &'static str,
) -> Field {
    Field::Spin {
        key,
        label,
        min,
        max,
        step: 5.0,
        decimals: 1,
        suffix: "°",
        default,
        store: Store::Float,
        tip,
    }
}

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

pub use fio_sim::decal_text::{font_name, font_names, font_names_cached, FONTS};

/// The LogicState editor, in a teal box with no title.
pub const LOGIC_STATE: &[Field] = &[Field::Group {
    title: "",
    colour: [0x26, 0xA6, 0x9A],
    fields: &[Field::KeyValue],
}];

/// A store's capacity unless it says.
pub const MAX_PAIRS: i64 = fio_logic::store::MAX_PAIRS as i64;

/// `LogicState.capacity`.
pub fn capacity(p: &Map) -> i64 {
    match p.get("capacity") {
        None => MAX_PAIRS,
        Some(v) => v.as_f64().map(|f| (f as i64).max(1)).unwrap_or(MAX_PAIRS),
    }
}

/// A LogicState row's State (`_STATE_COLOURS`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StateOf {
    Default,
    Set,
    Changed,
    Runtime,
}

impl StateOf {
    /// Its name, colour and tooltip.
    pub fn shown(self) -> (&'static str, [u8; 3], &'static str) {
        match self {
            StateOf::Default => (
                "default",
                [0x88, 0x88, 0x88],
                "A designer default. Nothing has written this during play.",
            ),
            StateOf::Set => (
                "set",
                [0x88, 0xFF, 0x88],
                "Written during play, and equal to the designer default.",
            ),
            StateOf::Changed => (
                "changed",
                [0xF0, 0x80, 0x00],
                "Written during play, and different from the designer default.",
            ),
            StateOf::Runtime => (
                "runtime",
                [0x88, 0xAA, 0xFF],
                "Created during play. This key has no designer default.",
            ),
        }
    }
}

/// One key of a LogicState's table: the live value if Play has one, and the
/// designer default's text if it has one.
#[derive(Clone, Debug, PartialEq)]
pub struct StateRow {
    pub key: String,
    pub kind: &'static str,
    pub value: String,
    pub state: StateOf,
    pub default: Option<String>,
}

/// `_state_rows`: the designer defaults and Play's `live` values, by key.
pub fn state_rows(p: &Map, live: Option<&fio_logic::values::StateMap>) -> Vec<StateRow> {
    use fio_logic::values::{format_value, load_json_value, type_of};
    let mut rows: Vec<StateRow> = Vec::new();
    for (k, v) in p
        .get("initial_data")
        .and_then(Value::as_object)
        .into_iter()
        .flat_map(|d| d.iter())
    {
        let sv = load_json_value(v);
        let text = format_value(&sv);
        rows.push(StateRow {
            key: k.to_string(),
            kind: type_of(&sv),
            value: text.clone(),
            state: StateOf::Default,
            default: Some(text),
        });
    }
    for (k, v) in live.into_iter().flat_map(|l| l.iter()) {
        let (kind, value) = (type_of(v), format_value(v));
        match rows.iter_mut().find(|r| r.key == *k) {
            Some(r) => {
                r.state = if r.value == value {
                    StateOf::Set
                } else {
                    StateOf::Changed
                };
                (r.kind, r.value) = (kind, value);
            }
            None => rows.push(StateRow {
                key: k.to_string(),
                kind,
                value,
                state: StateOf::Runtime,
                default: None,
            }),
        }
    }
    rows.sort_by(|a, b| a.key.cmp(&b.key));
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
    (2..)
        .map(|i| format!("new_key_{i}"))
        .find(|k| !existing.contains(k))
        .unwrap()
}

/// A PlayerStart's rows under its Angle.
pub const PLAYER_START: &[Field] = &[
    Field::StartPrimary,
    Field::Choice {
        key: fio_sim::entity_rows::START_TEAM,
        label: "Team",
        items: &[("any", "Anyone"), ("red", "Orange"), ("blue", "Avocado")],
        default: "any",
        tip: "Whose place this is in a game with teams: the Orange team comes back only at Orange ones, the Avocado team \
              only at Avocado ones. The person on the stand has the team's colour, and so has the spawn effect, always.\n\
              Without teams everybody uses all of them.\n\
              Example: four Orange ones round the orange flag, four Avocado ones round the avocado flag.",
    },
    Field::Choice {
        key: "starting_weapon",
        label: "Starting Weapon",
        items: &[("none", "None"), ("gun1", "Pistol"), ("gun2", "Shotgun"), ("gun3", "Rocket Launcher")],
        default: "none",
        tip: "The weapon the player is given, with its ammunition, on spawning at this PlayerStart.",
    },
    // (A team's own has the effect always, in the team's colour.)
    Field::When {
        cond: Cond::Is(fio_sim::entity_rows::START_TEAM, "any", "any"),
        fields: &[
            Field::Check {
                key: fio_sim::entity_rows::SPAWN_EFFECT,
                label: "Spawn effect",
                default: true,
                invert: false,
                tip: "Whoever begins here fades in, while rings of light and fire rise round them.",
            },
            Field::When {
                cond: Cond::On(fio_sim::entity_rows::SPAWN_EFFECT, true),
                fields: &[Field::Rgb255 {
                    key: fio_sim::entity_rows::SPAWN_COLOUR,
                    label: "Effect colour",
                    default: [255, 255, 255],
                }],
            },
        ],
    },
    // Only on the primary start (settled: the one with `primary` set).
    Field::When { cond: Cond::On("primary", false), fields: &[Field::PlayWith] },
    Field::When {
        cond: Cond::On("primary", false),
        fields: &[Field::Text {
            key: fio_sim::game_keys::GAME_KEYS,
            label: "Game keys",
            placeholder: "None  (e.g. Tab, R, I, Q)",
            tip: "The keys this world gives its game, between commas: letters, digits, Tab, Enter, Space, Shift, Up, Down, \
                  Left, Right, PageUp, PageDown, Home, End, Insert, Delete, Backspace, Mouse1 to Mouse5.\n\
                  Each press fires OnKeyDown and the key's own output (OnKey_Tab), and letting go fires OnKeyUp.\n\
                  The game is told of these keys and no others, and only while it is being played: never what is typed in \
                  the console, a menu or the editor.\n\
                  W, A, S, D, Space, C, Shift and the mouse's left and right buttons still do what they do in Fio. Any other \
                  key here is the game's alone: 1 to 5 no longer choose weapons if they are listed.\n\
                  Escape, F1 to F12, the console's key, and Ctrl, Alt and Cmd stay Fio's.",
        }],
    },
    Field::When {
        cond: Cond::On("primary", false),
        fields: &[Field::Text {
            key: fio_sim::hd_sky::RANDOM_SEED,
            label: "Random seed",
            placeholder: "(new at every Play)",
            tip: "A number or a word that this world's dice and random numbers come from: every Play then rolls the same.\n\
                  Empty: each Play is different.",
        }],
    },
    Field::When {
        cond: Cond::On("primary", false),
        fields: &[
            Field::Check {
                key: fio_sim::hud::DEATH_SCREEN,
                label: "Death screen",
                default: true,
                invert: false,
                tip: "The red screen shown when the player dies.\n\
                      Off: nothing is shown and Escape pauses, so that the game can show a GUI of its own (OnPlayerDeath to \
                      its GuiOn) and bring the player back (the console command respawn !player).",
            },
            Field::When {
                cond: Cond::On(fio_sim::hud::DEATH_SCREEN, true),
                fields: &[
                    Field::Text {
                        key: fio_sim::hud::DEATH_TITLE,
                        label: "Death title",
                        placeholder: "DIED",
                        tip: "What the death screen says.",
                    },
                    Field::Text {
                        key: fio_sim::hud::DEATH_LINE,
                        label: "Line under it",
                        placeholder: "Press Escape to ...",
                        tip: "The smaller line under the title. Empty: what Escape does there.",
                    },
                ],
            },
        ],
    },
    Field::When {
        cond: Cond::On("primary", false),
        fields: &[Field::Check {
            key: fio_sim::game_keys::FRIENDLY_FIRE,
            label: "Players hurt each other",
            default: false,
            invert: false,
            tip: "For split screen: one player's bullets, rockets and explosions hurt the other player.\n\
                  Off: they go through, and only monsters and hazards can hurt a player.\n\
                  Example: tick it for a duel, leave it off for two playing together.",
        }],
    },
    Field::When {
        cond: Cond::On("primary", false),
        fields: &[
            Field::Text {
                key: fio_sim::character::CHARACTER,
                label: "Player 1 is",
                placeholder: "As chosen in Settings",
                tip: CHARACTER_TIP,
            },
            Field::Text {
                key: "character_2",
                label: "Player 2 is",
                placeholder: "As chosen in Settings",
                tip: CHARACTER_TIP,
            },
        ],
    },
    Field::When {
        cond: Cond::On("primary", false),
        fields: &[
            Field::SkyImage,
            Field::SkyCycle,
            Field::HdSky,
            Field::Check {
                key: fio_sim::hd_sky::RADIOSITY,
                label: "Radiosity",
                default: false,
                invert: false,
                tip: "Bounce lighting from the sky",
            },
            Field::Text {
                key: fio_sim::hd_sky::RANDOM_SEED,
                label: "Random seed",
                placeholder: "(new each Play)",
                tip: "A number or a word that all random numbers of this map come from: the same seed gives the same map \
                      every time. Empty: each Play is different.",
            },
        ],
    },
];

/// The Sky image presets: (shown, stored).
pub const SKY_PRESETS: [(&str, &str); 3] = [
    ("None", ""),
    ("Cloudy sky", "assets/backgrounds/cloudy-sky-panorama.webp"),
    ("Space", "assets/backgrounds/void-panorama-q80.webp"),
];

/// `sky_cycle_panel.summary`: one line on a start's sky cycle.
pub fn sky_cycle_summary(p: &Map) -> String {
    let Some(v) = fio_editor::sky_cycle_value(p) else {
        return "None".into();
    };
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
        Some(list) if truth(v.get("enabled"), true) => {
            list.iter().filter_map(|e| e.as_object()).collect()
        }
        _ => Vec::new(),
    };
    if frames.is_empty() {
        return if v.get("enabled") == Some(&Value::Bool(false)) {
            "Off".into()
        } else {
            "Not readable".into()
        };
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
    let seconds: f64 = (0..transitions)
        .map(|i| {
            finite(frames[i].get("seconds"))
                .map(|s| s.max(0.5))
                .unwrap_or(stage)
        })
        .sum();
    format!(
        "{} ({:.1} min, {})",
        names.join(" > "),
        seconds / 60.0,
        if looping { "loops" } else { "then holds" }
    )
}

/// What `sky_cycle.problems` finds in the text of a cycle: the JSON, its
/// shape, the keyframes, their `hd` keys, `classic` and light entries, and
/// `ease` (`fio_sim::sky_cycle::problems_text`, the cycle Play runs).
pub fn sky_cycle_problems(text: &str) -> Vec<String> {
    fio_sim::sky_cycle::problems_text(text)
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

/// A Portal's Shimmer, and the light it gives (`portal_lights`).
pub const PORTAL_LOOK: &[Field] = &[
    Field::Shimmer,
    Field::Check {
        key: "glare",
        label: "Door of light",
        default: false,
        invert: false,
        tip: "From afar the portal is nothing but light in its Colour, and shines\ninto the room: what stands before it casts a shadow. Whoever comes\nnear gets used to it and sees through.\nExample: an orange door at the end of a dark tunnel.\nOnly in Play, and only while the portal is open.",
    },
    Field::When {
        cond: Cond::On("glare", false),
        fields: &[
            strength("glare_strength", "Door Strength"),
            reach_of(
                "glare_blind",
                "Only light from",
                crate::portal_views::GLARE_BLIND,
                "From this far on one sees nothing but light.",
            ),
            reach_of(
                "glare_clear",
                "Clear from",
                crate::portal_views::GLARE_CLEAR,
                "From this near on one sees through it.",
            ),
            Field::Spin {
                key: "glare_left",
                label: "Light left",
                min: 0.0,
                max: 1.0,
                step: 0.05,
                decimals: 2,
                suffix: "",
                default: 0.0,
                store: Store::Float,
                tip: "How much of the light stays before the eyes from near.\n0: none. 0.3: a coloured veil.",
            },
        ],
    },
    Field::Check {
        key: "rim_light",
        label: "Rim gives light",
        default: false,
        invert: false,
        tip: "The rim lights what is around it in the Rim Colour.\nOnly in Play, and only while the portal is open and in view.",
    },
    Field::When {
        cond: Cond::On("rim_light", false),
        fields: &[
            strength("rim_light_strength", "Rim Strength"),
            reach(
                "rim_light_reach",
                "Rim Reach",
                "How far the rim's light goes.\n0: by the portal's size.",
            ),
        ],
    },
    Field::Check {
        key: "light_through",
        label: "Light comes through",
        default: false,
        invert: false,
        tip: "The light of the other side falls into this room, in the shape of\nthe portal: what stands in it casts a shadow.\nOnly in Play, and only while the portal is open.",
    },
    Field::When {
        cond: Cond::On("light_through", false),
        fields: &[
            strength("light_through_strength", "Light Strength"),
            reach(
                "light_through_reach",
                "Light Reach",
                "How far into the room the light goes.\n0: by the portal's size.",
            ),
        ],
    },
];

const fn strength(key: &'static str, label: &'static str) -> Field {
    Field::Spin {
        key,
        label,
        min: 0.0,
        max: 8.0,
        step: 0.1,
        decimals: 2,
        suffix: "",
        default: 1.0,
        store: Store::Float,
        tip: "How bright it is. 1: as bright as it is by itself.",
    }
}

const fn reach(key: &'static str, label: &'static str, tip: &'static str) -> Field {
    reach_of(key, label, 0.0, tip)
}

const fn reach_of(
    key: &'static str,
    label: &'static str,
    default: f64,
    tip: &'static str,
) -> Field {
    Field::Spin {
        key,
        label,
        min: 0.0,
        max: 8192.0,
        step: 32.0,
        decimals: 0,
        suffix: "",
        default,
        store: Store::Float,
        tip,
    }
}

/// `shimmer_of`: the index in [`SHIMMERS`] of a portal's shimmer (Feather
/// unless set; a map from when it was a checkbox reads true as Feather).
pub fn shimmer_of(p: &Map) -> usize {
    match p.get("shimmer") {
        None => 1,
        Some(Value::Str(s)) => SHIMMERS
            .iter()
            .position(|c| *c == s.trim().to_lowercase())
            .unwrap_or(0),
        Some(Value::Bool(true)) => 1,
        Some(_) => 0,
    }
}

/// `portal_group` with `row`'s target taken as `target` (the edit about
/// to be made): the rows of every portal linked to it, in things order.
pub fn portal_group_with(world: &fio_world::World, row: usize, target: &str) -> Vec<usize> {
    let t = &world.things;
    let portals: Vec<usize> = t.of_kind(fio_world::Kind::Portal).collect();
    let Some(me) = portals.iter().position(|&r| r == row) else {
        return vec![row];
    };
    let name = |r: usize| t.props[r].get("name").map(py_str).unwrap_or_default();
    let target_of = |r: usize| {
        if r == row {
            target.to_string()
        } else {
            text_of(&t.props[r], "portal_target", "")
        }
    };
    let mut seen = vec![false; portals.len()];
    seen[me] = true;
    let mut stack = vec![me];
    while let Some(i) = stack.pop() {
        let (ti, ni) = (target_of(portals[i]), name(portals[i]));
        for (j, &o) in portals.iter().enumerate() {
            if j == i || seen[j] {
                continue;
            }
            let linked =
                (!ti.is_empty() && name(o) == ti) || (!ni.is_empty() && target_of(o) == ni);
            if linked {
                seen[j] = true;
                stack.push(j);
            }
        }
    }
    portals
        .iter()
        .enumerate()
        .filter(|(i, _)| seen[*i])
        .map(|(_, &r)| r)
        .collect()
}

/// The rows an entity's page draws above its primary properties (Python
/// builds these before `_iterate_thing_properties`).
/// `PROP_COLLISION_CHOICES`: a plain Prop's Collision, and the shape each
/// saves (`None`: Off, `no_collision` alone).
pub const PROP_COLLISION_CHOICES: [(&str, Option<&str>); 4] = [
    ("Off", None),
    ("AABB", Some("aabb")),
    ("Mesh", Some("mesh")),
    ("Simplified", Some("simple")),
];

/// `_prop_collision_label(props)`.
pub fn prop_collision_label(p: &Map) -> &'static str {
    if flag(p, "no_collision", false) {
        return "Off";
    }
    match text_of(p, "collision_shape", "mesh")
        .to_lowercase()
        .as_str()
    {
        "mesh" => "Mesh",
        "simple" => "Simplified",
        _ => "AABB",
    }
}

/// `on_collision(label)`: the keys of that choice (one undo step).
pub fn set_prop_collision(p: &mut Map, label: &str) {
    let Some((_, shape)) = PROP_COLLISION_CHOICES.iter().find(|(l, _)| *l == label) else {
        return;
    };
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
    text_of(p, "render_mode", "model").to_lowercase() == "model"
        && p.get("model_path").is_some_and(Value::truthy)
}

/// `set_representation(label)`: Model gives a Prop with no mesh the Oil
/// Barrel (its whole preset); Sprite restores its resolved sprite (a
/// collectible's own) at 32 x 32.
pub fn set_representation(p: &mut Map, model: bool) {
    use fio_entities::prop::{collect_sprite_path, DEFAULT_MODEL_PATH, PICKUP_SPRITE};
    set_thing(
        p,
        "render_mode",
        Value::Str(if model { "model" } else { "billboard" }.into()),
    );
    if model {
        if !p.get("model_path").is_some_and(Value::truthy) {
            choose_model(p, DEFAULT_MODEL_PATH);
        }
    } else {
        let sprite = if p.get("collect_enabled").is_some_and(Value::truthy) {
            collect_sprite_path(p)
        } else {
            p.get("sprite_path")
                .cloned()
                .unwrap_or_else(|| Value::Str(PICKUP_SPRITE.into()))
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
        Some(Value::Array(a)) if a.len() >= 2 => {
            [num(&a[0]).unwrap_or(32.0), num(&a[1]).unwrap_or(32.0)]
        }
        _ => [32.0, 32.0],
    }
}

/// `choose(model_path)`: the model and the settings it brings.
pub fn choose_model(p: &mut Map, path: &str) {
    let mut settings = fio_entities::prop::model_settings(path)
        .unwrap_or_else(|| vec![("model_path", Value::Null)]);
    for (k, v) in settings.iter_mut() {
        if *k == "model_path" {
            *v = Value::Str(path.into());
        }
    }
    // A barrel's mass comes with it and goes with it; one that was given
    // another mass keeps that.
    let was = fio_entities::prop::is_barrel(&text_of(p, "model_path", ""));
    let is = fio_entities::prop::is_barrel(path);
    let own = Value::Float(fio_entities::prop::BARREL_MASS);
    settings.retain(|(k, _)| *k != "mass" || (!was && p.contains_key("mass")));
    if was && !is && p.get("mass") == Some(&own) {
        let standard = fio_entities::prop::STANDARD_MASS;
        settings.push(("mass", Value::Float(standard)));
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
    let preset = if model_path.is_empty() {
        Some("Oil Barrel")
    } else {
        model_preset_name(model_path)
    };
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

/// `_refresh_prop_collection_appearance`'s `derived`: the Prop is
/// Collectible and its collection type chooses the sprite.
pub fn collection_owns_sprite(p: &Map) -> bool {
    let kind = text_of(p, "collect_type", "health").to_lowercase();
    p.get("collect_enabled").is_some_and(Value::truthy)
        && kind != "event"
        && fio_entities::prop::COLLECT_TYPES.contains(&kind.as_str())
}

/// The map's item definitions as the Collection rows read them
/// (`editor_state.item_definitions`): each slot's name and world sprite.
#[derive(Clone, Debug)]
pub struct Items {
    names: Vec<String>,
    sprites: Vec<Option<Value>>,
}

/// `DEFAULT_DEFINITIONS`' names, in `ITEM_IDS` order.
const ITEM_NAMES: [&str; 5] = [
    "Pistol",
    "Shotgun",
    "Rocket Launcher",
    "Cigarette",
    "Wine Glass",
];

impl Default for Items {
    fn default() -> Items {
        Items::of(None)
    }
}

impl Items {
    /// `ItemDefinitions.load(level['items'])`: the shipped slots, the custom
    /// ones as the map defines them.
    pub fn of(level_items: Option<&Value>) -> Items {
        use fio_entities::prop::ITEM_IDS;
        let custom = level_items.and_then(Value::as_object);
        let mut names = Vec::new();
        let mut sprites = Vec::new();
        for (i, id) in ITEM_IDS.iter().enumerate() {
            let shipped = Value::Str(format!("assets/sprites/{id}.png"));
            let own = custom
                .filter(|_| id.starts_with("custom"))
                .and_then(|m| m.get(id))
                .and_then(Value::as_object);
            match own {
                // `ItemDefinitions.name`: `str(definition.get('name') or item_id)`.
                Some(d) => {
                    names.push(
                        d.get("name")
                            .filter(|v| v.truthy())
                            .map(py_str)
                            .unwrap_or_else(|| id.to_string()),
                    );
                    sprites.push(d.get("world_sprite").cloned());
                }
                None => {
                    names.push(ITEM_NAMES[i].to_string());
                    sprites.push(Some(shipped));
                }
            }
        }
        Items { names, sprites }
    }

    /// `item_choices(definitions)`: `(label, item id)` for every slot; two
    /// items of one name are told apart by their id.
    pub fn choices(&self) -> Vec<(String, &'static str)> {
        use fio_entities::prop::ITEM_IDS;
        ITEM_IDS
            .iter()
            .zip(&self.names)
            .map(|(id, n)| {
                let twice = self.names.iter().filter(|o| *o == n).count() > 1;
                (
                    if twice {
                        format!("{n} ({id})")
                    } else {
                        n.clone()
                    },
                    *id,
                )
            })
            .collect()
    }

    /// `definition(item_id).get('world_sprite')`.
    pub fn world_sprite(&self, id: &str) -> Option<&Value> {
        let i = fio_entities::prop::ITEM_IDS.iter().position(|x| *x == id)?;
        self.sprites[i].as_ref()
    }
}

/// `_set_prop_item_sprite(item_id)`: the Prop shows the item it gives.
fn show_item(p: &mut Map, id: &Value, items: &Items) {
    let Some(id) = id.as_str() else { return };
    if let Some(sprite) = items.world_sprite(id).filter(|v| v.truthy()) {
        set_thing(p, "sprite_path", sprite.clone());
    }
}

/// `_set_prop_key_sprite(collect_key_name)`.
fn show_key(p: &mut Map, key: &Value) {
    let path = key
        .as_str()
        .map(fio_entities::prop::key_sprite_path)
        .unwrap_or(fio_entities::prop::PICKUP_SPRITE);
    set_thing(p, "sprite_path", Value::Str(path.into()));
}

fn get_or(p: &Map, key: &str, default: &str) -> Value {
    p.get(key)
        .cloned()
        .unwrap_or_else(|| Value::Str(default.into()))
}

/// `on_prop_collectible_toggled(checked)`: a collectible shows its
/// pickup's sprite; no longer one, it is a model again (through
/// Representation, so its sprite and default model follow).
pub fn set_collectible(p: &mut Map, on: bool, items: &Items) {
    use fio_entities::prop::{
        AMMO_SPRITE, DEFAULT_KEY_NAME, HEALTH_SPRITE, ROCKETS_SPRITE, SML_HEALTH,
    };
    set_thing(p, "collect_enabled", Value::Bool(on));
    if on {
        let raw = p
            .get("collect_type")
            .filter(|v| v.truthy())
            .map(py_str)
            .unwrap_or_else(|| "health".into());
        match raw.to_lowercase().as_str() {
            "item" => show_item(p, &get_or(p, "collect_item", "gun1"), items),
            "key" => show_key(p, &get_or(p, "collect_key_name", DEFAULT_KEY_NAME)),
            "health" => {
                set_thing(p, "collect_custom_sprite", Value::Str(String::new()));
                set_thing(p, "sprite_path", Value::Str(HEALTH_SPRITE.into()));
            }
            SML_HEALTH => {
                set_thing(p, "collect_custom_sprite", Value::Str(String::new()));
                show_sml_health(p);
            }
            "ammo" => {
                set_thing(p, "collect_custom_sprite", Value::Str(String::new()));
                set_thing(p, "collect_activation", Value::Str("walk_over".into()));
                set_thing(p, "collect_value", Value::Int(8));
                set_thing(p, "sprite_path", Value::Str(AMMO_SPRITE.into()));
            }
            "rockets" => {
                set_thing(p, "collect_custom_sprite", Value::Str(String::new()));
                set_thing(p, "collect_activation", Value::Str("walk_over".into()));
                set_thing(p, "collect_value", Value::Int(3));
                set_thing(p, "sprite_path", Value::Str(ROCKETS_SPRITE.into()));
            }
            _ => {}
        }
    }
    // `_set_prop_representation('Sprite' if checked else 'Model')`.
    if is_billboard(p) != on {
        set_representation(p, !on);
    }
}

fn show_sml_health(p: &mut Map) {
    use fio_entities::prop::{SML_HEALTH_GIVES, SML_HEALTH_SPRITE};
    set_thing(p, "collect_activation", Value::Str("walk_over".into()));
    set_thing(p, "collect_value", Value::Int(SML_HEALTH_GIVES));
    set_thing(p, "sprite_path", Value::Str(SML_HEALTH_SPRITE.into()));
}

/// `on_collect_type_changed(collect_type)`.
pub fn set_collect_type(p: &mut Map, kind: &str, items: &Items) {
    use fio_entities::prop::{
        AMMO_SPRITE, COLLECT_TYPES, DEFAULT_KEY_NAME, HEALTH_SPRITE, ROCKETS_SPRITE, SML_HEALTH,
    };
    let was_small = fio_entities::prop::collect_kind(p) == SML_HEALTH;
    let kind = kind.to_lowercase();
    let kind = if COLLECT_TYPES.contains(&kind.as_str()) {
        kind
    } else {
        "health".into()
    };
    set_thing(p, "collect_enabled", Value::Bool(true));
    set_thing(p, "collect_type", Value::Str(kind.clone()));
    set_thing(p, "collect_custom_sprite", Value::Str(String::new()));
    match kind.as_str() {
        "health" => {
            set_thing(p, "collect_activation", Value::Str("walk_over".into()));
            set_thing(p, "sprite_path", Value::Str(HEALTH_SPRITE.into()));
            // (The five of the small one is not what this one gives.)
            if was_small {
                set_thing(p, "collect_value", Value::Int(25));
            }
        }
        SML_HEALTH => show_sml_health(p),
        "item" => {
            set_thing(p, "collect_activation", Value::Str("walk_over".into()));
            show_item(p, &get_or(p, "collect_item", "gun1"), items);
        }
        "key" => show_key(p, &get_or(p, "collect_key_name", DEFAULT_KEY_NAME)),
        // (It keeps the picture it has: its outputs say what it does.)
        "event" => set_thing(p, "collect_activation", Value::Str("walk_over".into())),
        "rockets" => {
            set_thing(p, "collect_activation", Value::Str("walk_over".into()));
            set_thing(p, "collect_value", Value::Int(3));
            set_thing(p, "sprite_path", Value::Str(ROCKETS_SPRITE.into()));
        }
        _ => {
            set_thing(p, "collect_activation", Value::Str("walk_over".into()));
            set_thing(p, "collect_value", Value::Int(8));
            set_thing(p, "sprite_path", Value::Str(AMMO_SPRITE.into()));
        }
    }
}

/// `on_collect_item_changed(item_id)`.
pub fn set_collect_item(p: &mut Map, id: &str, items: &Items) {
    set_thing(p, "collect_item", Value::Str(id.into()));
    set_thing(p, "collect_custom_sprite", Value::Str(String::new()));
    show_item(p, &Value::Str(id.into()), items);
}

/// `KEY_NAMES` and the Key combo's labels.
pub const KEY_LABELS: [(&str, &str); 3] = [
    ("blue_key", "Blue Key"),
    ("red_key", "Red Key"),
    ("yellow_key", "Yellow Key"),
];

/// `on_collect_key_name_changed(collect_key_name)`.
pub fn set_collect_key(p: &mut Map, key: &str) {
    set_thing(p, "collect_enabled", Value::Bool(true));
    set_thing(p, "collect_key_name", Value::Str(key.into()));
    set_thing(p, "collect_custom_sprite", Value::Str(String::new()));
    show_key(p, &Value::Str(key.into()));
}

/// `on_collect_sprite_select`: a sprite of the author's own (`rel`, from
/// the project root).
pub fn choose_collect_sprite(p: &mut Map, rel: &str) {
    set_thing(p, "collect_enabled", Value::Bool(true));
    set_thing(p, "collect_custom_sprite", Value::Str(rel.into()));
    set_thing(p, "sprite_path", Value::Str(rel.into()));
}

/// `on_collect_sprite_clear`: the kind's own sprite again.
pub fn clear_collect_sprite(p: &mut Map, items: &Items) {
    use fio_entities::prop::{
        AMMO_SPRITE, DEFAULT_KEY_NAME, HEALTH_SPRITE, ROCKETS_SPRITE, SML_HEALTH, SML_HEALTH_SPRITE,
    };
    set_thing(p, "collect_custom_sprite", Value::Str(String::new()));
    match fio_entities::prop::collect_kind(p) {
        "item" => show_item(p, &get_or(p, "collect_item", "gun1"), items),
        "key" => show_key(p, &get_or(p, "collect_key_name", DEFAULT_KEY_NAME)),
        "ammo" => set_thing(p, "sprite_path", Value::Str(AMMO_SPRITE.into())),
        "rockets" => set_thing(p, "sprite_path", Value::Str(ROCKETS_SPRITE.into())),
        SML_HEALTH => set_thing(p, "sprite_path", Value::Str(SML_HEALTH_SPRITE.into())),
        _ => set_thing(p, "sprite_path", Value::Str(HEALTH_SPRITE.into())),
    }
}

/// The text the Sprite row shows: the custom sprite, else the sprite.
pub fn collect_sprite_shown(p: &Map) -> String {
    match p.get("collect_custom_sprite").filter(|v| v.truthy()) {
        Some(v) => py_str(v),
        None => text_of(p, "sprite_path", ""),
    }
}

/// `on_explosive(checked)`: ticked, the settings are written out (on this
/// Prop alone, as Python's `setdefault`s: the keys are returned) and an old
/// map's `leaves_husk` gives way to `wreck`.
pub fn set_explosive(p: &mut Map, on: bool) -> Vec<&'static str> {
    use fio_entities::prop::{explosive_default, wreck_of};
    set_thing(p, "explosive", Value::Bool(on));
    let mut own = Vec::new();
    if on {
        for key in EXPLOSIVE_KEYS {
            if !p.contains_key(key) {
                p.insert(key, explosive_default(key).unwrap_or(Value::Null));
                own.push(key);
            }
        }
        if !p.contains_key("wreck") {
            let w = wreck_of(p);
            p.insert("wreck", Value::Str(w.into()));
            own.push("wreck");
        }
        p.remove("leaves_husk");
    }
    own
}

/// The Wreck combo's choices (`wreck_names`).
pub const WRECK_NAMES: [(&str, &str); 3] = [
    ("pieces", "Pieces"),
    ("husk", "Husk stays"),
    ("launched", "Husk launched"),
];
/// The Fuse combo's choices (`fuse_names`).
pub const FUSE_NAMES: [(&str, &str); 2] = [("fixed", "Fixed"), ("damage", "Damage speeds it up")];

/// `on_wreck(text)`.
pub fn set_wreck(p: &mut Map, wreck: &str) {
    set_thing(p, "wreck", Value::Str(wreck.into()));
    p.remove("leaves_husk");
}

/// `on_topples_toggled(checked)`: only a solid body can fall over, so
/// ticking it ticks Solid (unticking leaves Solid as it is).
pub fn set_topples(p: &mut Map, on: bool) {
    set_thing(p, "topples", Value::Bool(on));
    let solid = !p.get("no_collision").map(Value::truthy).unwrap_or(true);
    if on && !solid {
        set_thing(p, "no_collision", Value::Bool(false));
    }
}

/// `_on_collision_size_changed(value)`: all zero takes the key off (the
/// model's bounds); written on this Prop alone.
pub fn set_collision_size(p: &mut Map, v: [f64; 3]) {
    if v.iter().all(|x| *x == 0.0) {
        p.remove("collision_size");
    } else {
        p.insert("collision_size", floats(v));
    }
}

/// The Collision Size boxes' texts (`str(v)` of `collision_size or
/// [0, 0, 0]`).
pub fn collision_size_texts(p: &Map) -> Vec<String> {
    match p.get("collision_size").filter(|v| v.truthy()) {
        Some(Value::Array(a)) => a.iter().map(py_str).collect(),
        Some(v) => vec![py_str(v)],
        None => vec!["0".into(); 3],
    }
}

/// `_set_prop`'s rule: a float property stays a float (`float(value)`,
/// 0.0 when that raises).
pub fn keep_float(old: Option<&Value>, value: Value) -> Value {
    if !matches!(old, Some(Value::Float(_))) {
        return value;
    }
    match value {
        Value::Float(_) => value,
        Value::Int(i) => Value::Float(i as f64),
        Value::Bool(x) => Value::Float(x as i64 as f64),
        Value::Str(ref t) => {
            let t = t.trim().to_lowercase();
            let x = match t.as_str() {
                "nan" | "+nan" | "-nan" => Some(f64::NAN),
                "inf" | "+inf" | "infinity" | "+infinity" => Some(f64::INFINITY),
                "-inf" | "-infinity" => Some(f64::NEG_INFINITY),
                _ => t.parse::<f64>().ok(),
            };
            Value::Float(x.unwrap_or(0.0))
        }
        _ => Value::Float(0.0),
    }
}

/// A Prop's type (`isinstance(obj, Prop)`).
fn is_prop_type(ty: &str) -> bool {
    use fio_entities::prop::{PROP_PHYSICS_TYPE, PROP_TYPE};
    ty == PROP_TYPE || ty == PROP_PHYSICS_TYPE
}

/// `update_object_prop`'s edit of `key` = `value` reaching another
/// selected object (properties `p`): whether it takes it, and what that
/// does to it. A plain Prop selected with a prop_physics stays scenery: it
/// takes no physics setting, and nothing a Collection control writes
/// (`collection`); a prop_physics collides as Simplified whatever it is
/// given, and its mass goes with its scale. `component`: only that element
/// of the list was typed; `p` keeps the rest of its own.
pub fn share(
    p: &mut Map,
    key: &str,
    value: &Value,
    component: Option<usize>,
    collection: bool,
) -> bool {
    use fio_entities::prop::{is_physics_setting, PROP_PHYSICS_TYPE};
    if crate::props::PER_OBJECT_KEYS.contains(&key) || key.starts_with('_') || !p.contains_key(key)
    {
        return false;
    }
    let ty = text_of(p, "type", "");
    let physics = ty == PROP_PHYSICS_TYPE;
    if is_prop_type(&ty) && !physics && (is_physics_setting(key) || collection) {
        return false;
    }
    let old_scale = (key == "scale" && physics).then(|| p.get("scale").cloned());
    if let Some(i) = component {
        match (p.get(key), value) {
            (Some(Value::Array(own)), Value::Array(v)) if i < own.len().min(v.len()) => {
                let mut own = own.clone();
                own[i] = v[i].clone();
                let v = keep_float(p.get(key), Value::Array(own));
                p.insert(key, v);
            }
            _ => return false,
        }
    } else {
        let v = keep_float(p.get(key), value.clone());
        p.insert(key, v);
        if key == "collision_shape" && physics {
            fio_entities::prop::physics_collision_shape(p);
        }
    }
    if let Some(old) = old_scale {
        fio_entities::prop::rescale_mass(p, old.as_ref());
    }
    true
}

/// The keys of a thing's edit (its properties `before` and `after`) that
/// go to the rest of a selection, in order: what changed, but not what
/// was written on this object alone (`own`), nor a prop_physics' mass
/// rescaled with its scale (each rescales its own).
pub fn shared_keys(before: &Map, after: &Map, own: &[&str]) -> Vec<(String, Value)> {
    let physics = text_of(after, "type", "") == fio_entities::prop::PROP_PHYSICS_TYPE;
    let scaled = before.get("scale") != after.get("scale");
    after
        .iter()
        .filter(|(k, v)| before.get(k.as_str()) != Some(*v))
        .filter(|(k, _)| !own.contains(&k.as_str()))
        .filter(|(k, _)| !(physics && scaled && k.as_str() == "mass"))
        .map(|(k, v)| (k.to_string(), v.clone()))
        .collect()
}

/// A Prop's Properties rows (`_create_thing_properties_tab`): its
/// Representation, then the model's rows or the sprite's.
pub const PROP: &[Field] = &[
    Field::Representation,
    Field::When {
        cond: Cond::Isnt("render_mode", "billboard", "model"),
        fields: &[
            Field::ModelPreset,
            Field::When {
                cond: Cond::OilBarrel,
                fields: &[Field::BarrelVariant],
            },
            Field::When {
                cond: Cond::Is("model_path", fio_entities::prop::STAND_MODEL_PATH, ""),
                fields: &[Field::File {
                    key: "texture",
                    label: "Picture",
                    dir: "assets/sprites",
                    exts: &["png", "jpg", "jpeg", "webp", "bmp"],
                    tip: "What the menu stand shows; its see-through parts stay clear plastic.\n\
                          Best twice as high as wide, such as 512 x 1024.\n\
                          Example: poster.webp for a notice in the lobby.",
                }],
            },
            Field::Vector {
                key: "scale",
                label: "Scale",
            },
            Field::Vector {
                key: "rotation",
                label: "Rotation",
            },
            Field::Tint {
                key: "tint",
                tip: "Multiplies the model's colour. White leaves it as it is.",
            },
            Field::Check {
                key: "hide_back_faces",
                label: "Hide back faces",
                default: false,
                invert: false,
                tip: "Draws only the sides of the model that face you: about half the work for a big one.\n\
                      For closed shapes (a machine, a rock, a car). Leave it off for thin sheets seen from\n\
                      both sides, such as leaves, flags or fences: from behind they would vanish.",
            },
        ],
    },
    // `_refresh_prop_collection_appearance` has the last word on Sprite
    // Path: not while a collection type owns the sprite, and it reads
    // `render_mode` as billboard by default.
    Field::When {
        cond: Cond::Isnt("render_mode", "model", "billboard"),
        fields: &[Field::When {
            cond: Cond::OwnSprite,
            fields: &[Field::File {
                key: "sprite_path",
                label: "Sprite Path",
                dir: "assets/sprites",
                exts: &["png", "jpg", "jpeg", "bmp"],
                tip: "",
            }],
        }],
    },
    Field::When {
        cond: Cond::Is("render_mode", "billboard", "model"),
        fields: &[Field::SpriteSize],
    },
    Field::Check {
        key: "sight_fade",
        label: "Fade by where the player stands",
        default: false,
        invert: false,
        tip: "Comes and goes by where each player stands: everybody sees their own.\n\
              Example: a NO ENTRY sign in a hole, there only for who looks up from below.",
    },
    Field::When {
        cond: Cond::Truthy("sight_fade"),
        fields: &[
            Field::Choice {
                key: "sight_side",
                label: "Seen from",
                items: SIGHT_SIDES,
                default: "all",
                tip: "front — the way its Yaw points",
            },
            Field::When {
                cond: Cond::Isnt("sight_side", "all", "all"),
                fields: &[Field::Spin {
                key: "sight_angle",
                label: "Angle",
                min: 1.0,
                max: 180.0,
                step: 5.0,
                decimals: 0,
                suffix: "°",
                default: 45.0,
                store: Store::Float,
                tip: "How far off that way it can still be seen from",
            }],
            },
            Field::Spin {
                key: "sight_near",
                label: "Full within",
                min: 0.0,
                max: 20000.0,
                step: 16.0,
                decimals: 0,
                suffix: "",
                default: 256.0,
                store: Store::Float,
                tip: "Units from the player's eye",
            },
            Field::Spin {
                key: "sight_far",
                label: "Gone beyond",
                min: 0.0,
                max: 20000.0,
                step: 16.0,
                decimals: 0,
                suffix: "",
                default: 0.0,
                store: Store::Float,
                tip: "0: seen from any distance.\n\
                      Less than Full within: it comes as you walk away.",
            },
            Field::Spin {
                key: "sight_time",
                label: "Fade time",
                min: 0.0,
                max: 30.0,
                step: 0.1,
                decimals: 1,
                suffix: " s",
                default: 0.3,
                store: Store::Float,
                tip: "Seconds to come or go",
            },
            Field::Spin {
                key: "sight_opacity",
                label: "Opacity",
                min: 0.0,
                max: 1.0,
                step: 0.05,
                decimals: 2,
                suffix: "",
                default: 1.0,
                store: Store::Float,
                tip: "How solid it is at most",
            },
        ],
    },
    Field::Hint("Use the I/O tab for advanced targeting"),
];

/// A plain Prop's Collision tab.
pub const PROP_COLLISION: &[Field] = &[Field::Section {
    title: "Collision",
    fields: &[
        Field::PropCollision,
        Field::CollisionShow,
        Field::CollisionStatus,
        Field::CollisionButtons,
    ],
}];

/// `_build_collect_ui`: a prop_physics's Interaction, then its Collection
/// while it is Collectible, the rows narrowed to its kind
/// (`_refresh_prop_collection_ui`).
pub const COLLECT: &[Field] = &[
    Field::Heading("Interaction"),
    Field::Collect(Collect::Interaction),
    Field::When {
        cond: Cond::Truthy("collect_enabled"),
        fields: &[
            Field::Heading("Collection"),
            Field::Collect(Collect::Kind),
            Field::When {
                cond: Cond::CollectsAs("item"),
                fields: &[Field::Collect(Collect::Item)],
            },
            Field::When {
                cond: Cond::CollectsAs("key"),
                fields: &[
                    Field::Collect(Collect::Key),
                    Field::Collect(Collect::Activation),
                ],
            },
            Field::When {
                cond: Cond::CollectsAs("health"),
                fields: &[
                    Field::Spin {
                        key: "collect_value",
                        label: "Amount",
                        min: -99999.0,
                        max: 99999.0,
                        step: 1.0,
                        decimals: 0,
                        suffix: "",
                        default: 25.0,
                        store: Store::Int,
                        tip: "",
                    },
                    Field::Collect(Collect::Sprite),
                ],
            },
            Field::When {
                cond: Cond::CollectsAs("sml_health"),
                fields: &[Field::Spin {
                    key: "collect_value",
                    label: "Amount",
                    min: 1.0,
                    max: 99999.0,
                    step: 1.0,
                    decimals: 0,
                    suffix: "",
                    default: 5.0,
                    store: Store::Int,
                    tip: "How much health it gives. It may go over the maximum, up to 120 of 100,\nand then counts down 1 a second to 100.",
                }],
            },
            Field::When {
                cond: Cond::CollectsAs("ammo"),
                fields: &[Field::Spin {
                    key: "collect_value",
                    label: "Amount",
                    min: 1.0,
                    max: 99999.0,
                    step: 1.0,
                    decimals: 0,
                    suffix: "",
                    default: 25.0,
                    store: Store::Int,
                    tip: "How many shots it gives. For example: 8 fills a shotgun.",
                }],
            },
            Field::When {
                cond: Cond::CollectsAs("rockets"),
                fields: &[Field::Spin {
                    key: "collect_value",
                    label: "Amount",
                    min: 1.0,
                    max: 99999.0,
                    step: 1.0,
                    decimals: 0,
                    suffix: "",
                    default: 25.0,
                    store: Store::Int,
                    tip: "How many rockets it gives. For example: 3, as many as its\npicture shows.",
                }],
            },
            Field::When {
                cond: Cond::Isnt("collect_type", "key", "health"),
                fields: &[Field::Choice {
                    key: "collect_by",
                    label: "Who can collect?",
                    items: COLLECTED_BY,
                    default: "everyone",
                    tip: "Who may take it. Monsters only take what they\nare set to collect.",
                }],
            },
            Field::Collect(Collect::Respawn),
            Field::Collect(Collect::Lit),
        ],
    },
];

/// The keys "Explodes" writes out when ticked (`on_explosive`), so the map
/// says what it does; `wreck` too, as `wreck_of` reads it.
pub const EXPLOSIVE_KEYS: [&str; 13] = [
    "explosive_health",
    "explosion_damage",
    "explosion_radius",
    "explosion_force",
    "explosion_volume",
    "explosion_shake",
    "burn_time",
    "fuse",
    "husk_launch",
    "husk_time",
    "debris",
    "scorch",
    "impact_damage",
];

/// The blast radius eye, on, and its tooltip.
const BLAST: [u8; 3] = [0xB3, 0x47, 0x00];
const EYE_TIP: &str = "Show the blast radius in the 2D views";
const PUSH_TIP: &str = "How hard the blast pushes at its centre, falling to nothing at the radius. Monsters, the player and props with Physics on are shoved away; a prop with Physics off is never moved, nor is any when physics is off in Settings. 0: no push.";
const DAMAGE_TIP: &str = "Damage dealt to everything within the radius that the blast can see (walls stop it): the player, monsters, explosive props. 0: none.";

const EFFECT_TYPES: &[(&str, &str)] = &[
    ("FIRE", "FIRE"),
    ("ORB", "ORB"),
    ("EXPLOSION", "EXPLOSION"),
    ("CUSTOM", "CUSTOM"),
    ("PARTICLES", "PARTICLES"),
];
const EFFECT_FIRES: &[(&str, &str)] = &[
    (FIRE_VARIANTS[0].1, FIRE_VARIANTS[0].0),
    (FIRE_VARIANTS[1].1, FIRE_VARIANTS[1].0),
    (FIRE_VARIANTS[2].1, FIRE_VARIANTS[2].0),
    (FIRE_VARIANTS[3].1, FIRE_VARIANTS[3].0),
    (FIRE_VARIANTS[4].1, FIRE_VARIANTS[4].0),
];
const EFFECT_ORBS: &[(&str, &str)] = &[
    ("assets/textures/effects/orb01.gif", "Orb 01"),
    ("assets/textures/effects/orb02.gif", "Orb 02"),
    ("assets/textures/effects/orb03.gif", "Orb 03"),
    ("assets/textures/effects/orb04.gif", "Orb 04"),
    ("assets/textures/effects/orb05.gif", "Orb 05"),
];
const EMITTERS: &[(&str, &str)] = &[
    ("NONE", "NONE"),
    ("SMOKE", "SMOKE"),
    ("STEAM", "STEAM"),
    ("SPARKS", "SPARKS"),
    ("SPLASH", "SPLASH"),
    ("MIST", "MIST"),
    ("DUST", "DUST"),
];

/// A slider over hundredths (`add_scaled_slider`).
const fn hundredths(
    key: &'static str,
    label: &'static str,
    lo: i64,
    hi: i64,
    default: f64,
    decimals: usize,
    tip: &'static str,
) -> Field {
    Field::Slider {
        key,
        label,
        lo,
        hi,
        scale: 100.0,
        default,
        decimals,
        tip,
    }
}

const fn returns(label: &'static str) -> Field {
    Field::Check {
        key: "return_after_explosion",
        label,
        default: true,
        invert: false,
        tip: "When sent Explode, play the explosion and then go back to this type (a FIRE burns again). Off: it becomes an EXPLOSION for good.",
    }
}

const fn kind(name: &'static str) -> Cond {
    Cond::Is("effect_type", name, "FIRE")
}

/// An Effect's rows (`_build_effect_ui`).
pub const EFFECT: &[Field] = &[
    Field::Choice { key: "effect_type", label: "Type", items: EFFECT_TYPES, default: "FIRE", tip: "" },
    Field::Check {
        key: "preview",
        label: "Preview",
        default: false,
        invert: false,
        tip: "Editor-only preview and billboard AABB. Runtime behavior is unchanged.",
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
    whole("explosion_damage", "Damage", 9999.0, "", 0.0, Store::Int, DAMAGE_TIP),
    Field::Eye {
        spin: &whole("explosion_radius", "Radius", 4096.0, " u", 192.0, Store::Float, "How far the blast reaches, from the middle of its fireball."),
        colour: BLAST,
        tip: EYE_TIP,
    },
    whole("explosion_force", "Push", 5000.0, "", 0.0, Store::Float, PUSH_TIP),
    Field::Heading("Look"),
    Field::When {
        cond: kind("fire"),
        fields: &[
            Field::Choice { key: "fire_texture", label: "Fire", items: EFFECT_FIRES, default: FIRE_VARIANTS[0].1, tip: "" },
            Field::Check {
                key: "heat_haze",
                label: "Heat haze",
                default: true,
                invert: false,
                tip: "Hot air shimmers over the flame, bending what is seen through it.",
            },
        ],
    },
    Field::When {
        cond: kind("explosion"),
        fields: &[Field::Check {
            key: "heat_haze",
            label: "Heat haze",
            default: true,
            invert: false,
            tip: "The air over and around the fireball shimmers, bending what is seen through it, and settles as the fireball burns out.",
        }],
    },
    Field::When {
        cond: kind("particles"),
        fields: &[Field::Check {
            key: "heat_haze",
            label: "Heat haze",
            default: false,
            invert: false,
            tip: "Hot air rises from here and shimmers, bending what is seen through it: Width across, a little over one and a half times Height tall. With the Emitter at NONE there is only the hot air.",
        }],
    },
    Field::When {
        cond: kind("orb"),
        fields: &[Field::Choice { key: "orb_texture", label: "Orb", items: EFFECT_ORBS, default: EFFECT_ORBS[0].0, tip: "" }],
    },
    Field::When {
        cond: kind("custom"),
        fields: &[
            Field::File { key: "custom_gif", label: "GIF", dir: "assets/textures", exts: &["gif"], tip: "" },
            Field::Check {
                key: "custom_loop",
                label: "Loop",
                default: true,
                invert: false,
                tip: "Loop the CUSTOM GIF. Enabled by default, like FIRE and ORB.",
            },
        ],
    },
    hundredths("width", "Width", 400, 25600, 32.0, 1, ""),
    hundredths("height", "Height", 400, 25600, 46.0, 1, ""),
    hundredths("intensity", "Intensity", 0, 300, 1.0, 2, ""),
    Field::Rgb255 { key: "colour", label: "Colour", default: [255, 110, 25] },
    Field::Heading("Light"),
    Field::Check { key: "light_enabled", label: "Enable intrinsic light", default: true, invert: false, tip: "" },
    hundredths("light_radius", "Light Radius", 1600, 51200, 128.0, 1, ""),
    hundredths("light_intensity", "Brightness", 0, 800, 2.5, 2, ""),
    Field::Rgb255 { key: "light_colour", label: "Light Colour", default: [255, 165, 70] },
    Field::Heading("Explosion"),
    hundredths(
        "lifetime",
        "Lifetime",
        5,
        300,
        0.5,
        2,
        "How long its explosion plays, in seconds: an EXPLOSION's, or any Effect's when it is sent Explode.",
    ),
    Field::Preview(Preview::Explosion),
    Field::When { cond: kind("fire"), fields: &[returns("Burns again after exploding")] },
    Field::When { cond: kind("orb"), fields: &[returns("Back to ORB after exploding")] },
    Field::When { cond: kind("custom"), fields: &[returns("Back to CUSTOM after exploding")] },
    Field::When { cond: kind("particles"), fields: &[returns("Back to PARTICLES after exploding")] },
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
        cond: Cond::Isnt("emitter", "none", "NONE"),
        fields: &[
            hundredths("emitter_rate", "Rate", 0, 100, 1.0, 2, "Fraction of the emitter's particles alive at once."),
            hundredths("emitter_scale", "Particle Scale", 10, 800, 1.0, 2, "Scales particle size, speed and spread."),
            Field::Rgb255 { key: "emitter_tint", label: "Particle Tint", default: [255, 255, 255] },
        ],
    },
];

/// The names of `target_map`'s PlayerStarts, primary first, then as they
/// were made (`start_names`), read from its file under `root`; the last
/// map's are kept while its file is unchanged.
pub fn start_names(root: &std::path::Path, target_map: &str) -> Vec<String> {
    use std::sync::Mutex;
    type Kept = Option<(std::path::PathBuf, std::time::SystemTime, Vec<String>)>;
    static KEPT: Mutex<Kept> = Mutex::new(None);
    let Some(path) =
        fio_sim::io_host::map_path(target_map).map(|p| fio_format::user_files::join(root, p))
    else {
        return Vec::new();
    };
    let Some((_, Some(when))) = fio_format::pack_maps::size_and_time(&path) else {
        return Vec::new();
    };
    let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, _, names)) = kept.as_ref().filter(|(p, w, _)| *p == path && *w == when) {
        return names.clone();
    }
    let names = fio_format::pack_maps::read(&path)
        .ok()
        .and_then(|b| fio_json::parse_bytes(&b).ok())
        .map(|doc| starts_in(&doc))
        .unwrap_or_default();
    *kept = Some((path, when, names.clone()));
    names
}

fn starts_in(doc: &Value) -> Vec<String> {
    let things = doc
        .get("things")
        .and_then(Value::as_array)
        .map(|a| a.as_slice())
        .unwrap_or(&[]);
    let mut starts: Vec<((u8, i64, usize), &Map)> = things
        .iter()
        .filter(|t| {
            t.get("type")
                .and_then(Value::as_str)
                .is_some_and(|k| k.eq_ignore_ascii_case("playerstart"))
        })
        .filter_map(|t| t.get("properties").and_then(Value::as_object))
        .enumerate()
        .map(|(i, p)| match p.get("creation_index") {
            Some(Value::Int(n)) => ((0, *n, i), p),
            _ => ((1, 0, i), p),
        })
        .collect();
    starts.sort_by_key(|(k, _)| *k);
    // The primary, else the first made, leads.
    if let Some(i) = starts
        .iter()
        .position(|(_, p)| p.get("primary") == Some(&Value::Bool(true)))
    {
        let primary = starts.remove(i);
        starts.insert(0, primary);
    }
    let mut names: Vec<String> = Vec::new();
    for (_, p) in starts {
        if let Some(n) = p
            .get("name")
            .and_then(Value::as_str)
            .filter(|n| !n.is_empty())
        {
            if !names.iter().any(|m| m == n) {
                names.push(n.to_string());
            }
        }
    }
    names
}

const fn whole(
    key: &'static str,
    label: &'static str,
    max: f64,
    suffix: &'static str,
    default: f64,
    store: Store,
    tip: &'static str,
) -> Field {
    Field::Spin {
        key,
        label,
        min: 0.0,
        max,
        step: 1.0,
        decimals: 0,
        suffix,
        default,
        store,
        tip,
    }
}

/// `_build_explosive_ui`: Explodes, and while it is ticked the Explosive
/// section: Health, the blast (`_blast_rows`), Volume, Shake, Heat haze and
/// what it does around its explosion (`_barrel_wreck_rows`).
pub const EXPLOSIVE: &[Field] = &[
    Field::Explodes,
    Field::When {
        cond: Cond::Truthy("explosive"),
        fields: &[
            Field::Heading("Explosive"),
            Field::Spin {
                key: "explosive_health",
                label: "Health",
                min: 1.0,
                max: 9999.0,
                step: 1.0,
                decimals: 0,
                suffix: "",
                default: 20.0,
                store: Store::Int,
                tip: "Damage it takes, in total, before it explodes.",
            },
            whole(
                "explosion_damage",
                "Damage",
                9999.0,
                "",
                60.0,
                Store::Int,
                "Damage dealt to everything within the radius that the blast can see (walls stop it): the player, monsters, explosive props. 0: none.",
            ),
            Field::Eye {
                spin: &whole("explosion_radius", "Radius", 4096.0, " u", 192.0, Store::Float, "How far the blast reaches, from the prop's centre."),
                colour: BLAST,
                tip: EYE_TIP,
            },
            whole(
                "explosion_force",
                "Push",
                5000.0,
                "",
                400.0,
                Store::Float,
                "How hard the blast pushes at its centre, falling to nothing at the radius. Monsters, the player and props with Physics on are shoved away; a prop with Physics off is never moved, nor is any when physics is off in Settings. 0: no push.",
            ),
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
            Field::Check {
                key: "heat_haze",
                label: "Heat haze",
                default: true,
                invert: false,
                tip: "The air over and around the fireball shimmers, bending what is seen through it, and settles as the fireball burns out.",
            },
            Field::Wreck,
            Field::Enabled {
                cond: Cond::Wreck("launched"),
                fields: &[Field::Spin {
                    key: "husk_launch",
                    label: "Launch strength",
                    min: 0.0,
                    max: 2000.0,
                    step: 20.0,
                    decimals: 0,
                    suffix: " u/s",
                    default: 420.0,
                    store: Store::Float,
                    tip: "How hard a launched husk is thrown. It flies up only when it stood upright with room above; lying down it shoots along its length, and next to a wall it is thrown away from the wall.",
                }],
            },
            Field::Enabled {
                cond: Cond::NotWreck("pieces"),
                fields: &[Field::Spin {
                    key: "husk_time",
                    label: "Husk time",
                    min: 0.0,
                    max: 600.0,
                    step: 1.0,
                    decimals: 1,
                    suffix: " s",
                    default: 10.0,
                    store: Store::Float,
                    tip: "How long the husk lies before it goes.",
                }],
            },
            Field::Enabled {
                cond: Cond::Wreck("pieces"),
                fields: &[whole(
                    "debris",
                    "Debris",
                    8.0,
                    "",
                    6.0,
                    Store::Int,
                    "Shards thrown out by the explosion. They tumble, settle and go after a few seconds. Only a barrel that breaks into Pieces throws them: a husk stays whole. Needs physics on.",
                )],
            },
            Field::Spin {
                key: "burn_time",
                label: "Burn time",
                min: 0.0,
                max: 60.0,
                step: 0.5,
                decimals: 1,
                suffix: " s",
                default: 4.0,
                store: Store::Float,
                tip: "How long it burns -- a fire on its top -- before it explodes. OnBurn fires as it catches. Once on fire it always explodes. 0: no burn, it explodes as soon as its health is gone.",
            },
            Field::Enabled { cond: Cond::Burns, fields: &[Field::Fuse] },
            Field::Check {
                key: "scorch",
                label: "Scorches the floor",
                default: true,
                invert: false,
                tip: "Leaves a burn mark on the floor where it stood, fading in time.",
            },
            Field::Check {
                key: "impact_damage",
                label: "Hard knocks damage it",
                default: true,
                invert: false,
                tip: "A hard hit -- a long drop, or being hurled into a wall -- damages it by how hard it hit, and can set it off.",
            },
            Field::Spin {
                key: "explosive_respawn",
                label: "Comes back after",
                min: 0.0,
                max: 9999.0,
                step: 1.0,
                decimals: 0,
                suffix: " s",
                default: 0.0,
                store: Store::Float,
                tip: "Seconds after it blew up until it stands where it was again, whole. 0: never. It waits while somebody stands in its place.\n\
                      Example: 20 for a barrel in a multiplayer map.",
            },
            Field::Flames("this prop"),
        ],
    },
];

/// A prop_physics's General rows (`_create_thing_properties_tab`):
/// Interaction and Collection first, above Representation; Explodes after
/// the I/O note.
pub const PROP_PHYSICS: &[Field] = &[
    Field::Rows(COLLECT),
    Field::Rows(PROP),
    Field::Rows(EXPLOSIVE),
];

const fn unit(
    key: &'static str,
    label: &'static str,
    max: f64,
    decimals: usize,
    step: f64,
    default: f64,
    tip: &'static str,
) -> Field {
    Field::Spin {
        key,
        label,
        min: 0.0,
        max,
        step,
        decimals,
        suffix: "",
        default,
        store: Store::Float,
        tip,
    }
}

/// A prop_physics's Physics tab (`_create_prop_physics_tab`,
/// `_build_prop_physics_group`): its dynamics and its collision, one
/// section. It always has physics: nothing switches it on.
pub const PROP_PHYSICS_TAB: &[Field] = &[Field::Section {
    title: "Physics",
    fields: &[
        Field::Check {
            key: "no_collision",
            label: "Solid",
            default: true,
            invert: true,
            tip: "Collide with this prop: the player and other props cannot pass through it.",
        },
        Field::Spin {
            key: "mass",
            label: "Mass",
            min: fio_entities::prop::MIN_MASS,
            max: 1.0e7,
            step: 1.0,
            decimals: 1,
            suffix: " kg",
            default: fio_entities::prop::STANDARD_MASS,
            store: Store::Float,
            tip: "What the prop weighs, in kilograms, for pushing and other Prop physics. Heavier props are harder to move and bounce lower. From 200 kg the player cannot push it: it pushes the player, and crushes a player it pins to a wall.",
        },
        Field::Check {
            key: "gravity",
            label: "Gravity",
            default: true,
            invert: false,
            tip: "Apply world gravity to this prop while physics is enabled.",
        },
        unit("linear_damping", "Linear Damping", 100.0, 3, 0.01, 0.08, "Air/overall linear damping applied to the prop's velocity."),
        unit("angular_damping", "Angular Damping", 100.0, 3, 0.01, 0.12, "Angular damping value used by prop rotation physics."),
        unit("friction", "Friction", 1.0, 2, 0.05, 0.55, "Ground friction coefficient. 0.0 = slides freely, 1.0 = very strong friction."),
        Field::Check {
            key: "rolls",
            label: "Rolls like a ball",
            default: false,
            invert: false,
            tip: "Turn as a ball rolling along the ground, losing far less speed to friction than a sliding prop. Collision stays the AABB.",
        },
        Field::Topples,
        unit(
            "bounciness",
            "Bounciness",
            1.0,
            2,
            0.05,
            0.0,
            "Share of its speed the prop keeps when it hits the floor or a wall. Mass takes it away: from 200 kg it does not bounce at all.",
        ),
        Field::PhysicsShape,
        Field::CollisionShow,
        Field::CollisionStatus,
        Field::CollisionButtons,
        Field::CollisionSize,
    ],
}];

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
                Field::Spin {
                    key: "rotate_beats",
                    label: "Beats per turn",
                    min: 0.0,
                    max: 60.0,
                    step: 1.0,
                    decimals: 0,
                    suffix: "",
                    default: 0.0,
                    store: Store::Int,
                    tip: "How many times a full turn the output OnRotateBeat fires, evenly spaced from the angle the model was placed at. Connect it to a Speaker's PlaySound for a sound in step with the model at any speed: 6 for a fan with six blades. 0: none.",
                },
                Field::Hint(
                    "In Play, the I/O inputs StartRotate, StopRotate, ToggleRotate, ReverseRotate and SetRotateSpeed control it, and the outputs OnRotateStarted and OnRotateStopped fire as it starts and comes to rest; OnRotateBeat fires at each of its beats.",
                ),
                Field::Preview(Preview::Rotate),
            ],
        },
    ],
}];

/// An entity's tabs after General, with their fields (a monster's AI, a Prop's Collision,
/// a prop_physics's Physics and, showing a model, Animation).
pub fn thing_tabs(kind: &str, p: &Map) -> Vec<(&'static str, &'static [Field])> {
    use crate::props::{class_of, Class};
    let mut tabs = Vec::new();
    match class_of(kind) {
        Class::Prop => tabs.push(("Collision", PROP_COLLISION)),
        // Only a prop_physics has physics, so only it has a Physics tab.
        Class::PropPhysics => tabs.push(("Physics", PROP_PHYSICS_TAB)),
        Class::Monster => return vec![("AI", MONSTER_AI)],
        _ => return tabs,
    }
    if shows_animation_tab(p) {
        tabs.push(("Animation", ANIMATION));
    }
    tabs
}

pub fn thing_before(kind: &str) -> &'static [Field] {
    let own = crate::setting_rows::rows(kind);
    if !own.is_empty() {
        return own;
    }
    use crate::props::{class_of, token, Class};
    match class_of(kind) {
        // Awake first of all (Python has it under Damage).
        Class::Monster => &[
            Field::Check {
                key: "awake",
                label: "Awake",
                default: false,
                invert: false,
                tip: "It is awake when Play starts",
            },
            Field::MonsterType,
        ],
        Class::Prop => PROP,
        Class::PropPhysics => PROP_PHYSICS,
        Class::Light => LIGHT,
        Class::LightVolume => TEXTURE_ROWS,
        Class::Portal => PORTAL,
        Class::Other if token(kind) == "decal" => &[Field::AttachMover],
        Class::Other if token(kind) == "speaker" => &[
            Field::AttachMover,
            Field::Check {
                key: "stops_music",
                label: "Stops other music",
                default: false,
                invert: false,
                tip: "The music of the game fades out where you hear this Speaker. It fades in again 1.5 seconds after you have left.\nAttached to a lift, the music ends at once for whoever stands in the lift; with the box below ticked too, already as the doors open. A sound file whose name begins with \"elevator\" does both by itself. Needs Looping.\nExample: elevator music in a map with a song of its own.",
            },
            Field::Check {
                key: "walls_block",
                label: "Walls and doors block it",
                default: false,
                invert: false,
                tip: "You hear it only where no wall and no closed door is between you and the Speaker. It fades as a door opens or closes.\nAttached to a lift, whoever stands in the lift hears it. Needs Looping.\nExample: elevator music that comes out of the lift when its doors are open.",
            },
        ],
        Class::Other if token(kind) == "effect" => EFFECT,
        _ => &[],
    }
}

/// The fields drawn in place of primary row `key` of `kind`.
pub fn row_fields(kind: &str, key: &str) -> Option<&'static [Field]> {
    use crate::props::{class_of, token, Class};
    match (class_of(kind), key) {
        (Class::Light, "cookie_texture") => Some(COOKIE),
        (Class::Portal, "shimmer") => Some(PORTAL_LOOK),
        (Class::Other, key) if token(kind) == "decal" => decal_row(key),
        (Class::Light | Class::LightVolume, key) => {
            crate::light_form::light_row(class_of(kind), key)
        }
        (Class::Other, "logic_type") if token(kind) == "logicgate" => {
            Some(crate::light_form::LOGIC_TYPE)
        }
        (Class::Other, "sound_file") if token(kind) == "speaker" => {
            Some(&[Field::Sound { key: "sound_file" }])
        }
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
        Class::Other if crate::props::token(kind) == "levelchanger" => &[Field::Destination],
        Class::Other if crate::props::token(kind) == "logicswap" => &[Field::Swap],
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
        T::Section => SECTION,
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

    /// No class Python has a panel for shows its bare keys: it has its own
    /// fields here, or the rows its class lists.
    /// The pictures offered as a sky: none is called as the Clouds setting
    /// is, a map keeps the path it has, and each comes with Fio.
    #[test]
    fn the_sky_images_offered_are_fios_own() {
        let names = SKY_PRESETS.map(|(name, _)| name);
        assert_eq!(names, ["None", "Cloudy sky", "Space"]);
        assert_eq!(
            SKY_PRESETS[1].1,
            "assets/backgrounds/cloudy-sky-panorama.webp"
        );
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        for (name, path) in &SKY_PRESETS[1..] {
            assert!(root.join(path).is_file(), "{name}: {path}");
        }
    }

    #[test]
    fn no_class_with_a_panel_shows_bare_keys() {
        use crate::props::{primary_properties, token};
        let bare: Vec<String> = (fio_editor::default_registry(None).classes().skip(1))
            .map(|c| token(&c.token))
            // What a map's unknown type is held as: its keys are all there is.
            .filter(|t| !t.contains("unresolved"))
            .filter(|t| {
                thing_groups(t).is_empty()
                    && thing_before(t).is_empty()
                    && primary_properties(t).is_empty()
            })
            .collect();
        assert_eq!(bare, [""; 0]);
    }

    fn map(pairs: &[(&str, Value)]) -> Map {
        let mut m = Map::new();
        for (k, v) in pairs {
            m.insert(*k, v.clone());
        }
        m
    }

    #[test]
    fn an_effects_type_brings_its_size_light_and_emitter() {
        let s = |t: &str| Value::Str(t.into());
        let mut p = map(&[
            ("type", s("effect")),
            ("effect_type", s("FIRE")),
            ("lifetime", Value::Float(0.01)),
        ]);
        set_thing(&mut p, "effect_type", s("PARTICLES"));
        assert_eq!(
            (p.get("height"), p.get("light_enabled"), p.get("emitter")),
            (
                Some(&Value::Float(8.0)),
                Some(&Value::Bool(false)),
                Some(&s("SMOKE"))
            )
        );
        // An emitter of its own stays.
        set_thing(&mut p, "effect_type", s("EXPLOSION"));
        assert_eq!(
            (p.get("lifetime"), p.get("emitter")),
            (Some(&Value::Float(0.5)), Some(&s("SMOKE")))
        );
        set_thing(&mut p, "explosion_volume", Value::Float(0.0));
        assert_eq!(p.get("silent"), Some(&Value::Bool(true)));
        // Every authored key has a row: none is lost with the flat list.
        let mut keys = Vec::new();
        keys_of(EFFECT, &mut keys);
        for k in [
            "custom_gif",
            "custom_loop",
            "orb_texture",
            "emitter_tint",
            "light_colour",
            "return_after_explosion",
            "heat_haze",
        ] {
            assert!(keys.contains(&k), "{k}");
        }
    }

    #[test]
    fn a_level_changer_lists_the_target_maps_starts() {
        let doc = fio_json::parse(
            r#"{"things":[{"type":"playerstart","properties":{"name":"b","creation_index":2}},
            {"type":"light","properties":{"name":"x"}},
            {"type":"PlayerStart","properties":{"name":"new"}},
            {"type":"playerstart","properties":{"name":"a","creation_index":1}},
            {"type":"playerstart","properties":{"name":"b","creation_index":3,"primary":true}}]}"#,
        )
        .unwrap();
        assert_eq!(starts_in(&doc), ["b", "a", "new"]);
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
        let both = Value::Array(vec![
            Value::Str("player".into()),
            Value::Str("props".into()),
        ]);
        assert!(Cond::Lacks("trigger_filters", &["player"], "props").holds(&b));
        set(&mut b, "trigger_filters", both).unwrap();
        assert_eq!(b.get("hurt"), Some(&Value::Bool(false)));
        assert!(!Cond::Lacks("trigger_filters", &["player"], "props").holds(&b));
    }

    #[test]
    fn unticking_props_restores_hurts_on_contact() {
        let list = |a: &[&str]| Value::Array(a.iter().map(|s| Value::Str((*s).into())).collect());
        for hurt in [true, false] {
            let mut b = map(&[
                ("hurt", Value::Bool(hurt)),
                ("hurt_amount", Value::Int(5)),
                ("trigger_filters", list(&["player"])),
            ]);
            let (was, mut before) = (b.clone(), None);
            set_trigger_filters(&mut b, list(&["player", "props"]), &mut before);
            assert_eq!(b.get("hurt"), Some(&Value::Bool(false)));
            // Another filter in between changes nothing.
            set_trigger_filters(&mut b, list(&["player", "props", "monsters"]), &mut before);
            set_trigger_filters(&mut b, list(&["player"]), &mut before);
            assert_eq!((b, before), (was, None));
        }
    }

    #[test]
    fn a_spawner_offers_what_the_registry_can_make() {
        let reg = fio_editor::default_registry(None);
        for (stored, _) in SPAWN_TYPES {
            assert!(reg.entity_types().iter().any(|t| t == stored), "{stored}");
        }
        let missing: Vec<_> = reg
            .entity_types()
            .iter()
            .filter(|t| !SPAWN_TYPES.iter().any(|(s, _)| s == t))
            .collect();
        assert!(missing.is_empty(), "{missing:?}");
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
        assert_eq!(
            b.get("door_key_name").and_then(Value::as_str),
            Some(DEFAULT_KEY_NAME)
        );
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
        let mut p = map(&[
            ("patrol", Value::Bool(true)),
            ("patrol_target", Value::Str("PathNode_2".into())),
        ]);
        set_thing(&mut p, "monster_type", Value::Str("flying".into()));
        assert_eq!(p.get("sprite_width"), Some(&Value::Int(160)));
        assert_eq!(p.get("sprite_height"), Some(&Value::Int(160)));
        assert_eq!(p.get("variant").and_then(Value::as_str), Some("<None>"));
        assert_eq!(rgb255(&p, "tint", [0; 3]), fio_sim::character::CHARCOAL);
        set_thing(&mut p, "monster_type", Value::Str("human".into()));
        assert!(!p.contains_key("tint"));
        set_thing(&mut p, "patrol", Value::Bool(false));
        assert_eq!(p.get("patrol_target").and_then(Value::as_str), Some(""));
    }

    #[test]
    fn every_group_key_is_one_the_skip_rules_take_off_the_rows() {
        // Python's _iterate_thing_properties skips what the groups edit, so
        // no key shows twice.
        for kind in [
            "monster",
            "path_node",
            "logic_camera",
            "shake",
            "logic_spawner",
        ] {
            let mut keys = Vec::new();
            keys_of(thing_groups(kind), &mut keys);
            assert!(!keys.is_empty(), "{kind}");
            let class = crate::props::class_of(kind);
            for k in keys {
                // A monster's rows are the ones its class lists, and its own
                // pictures (Customise Sprites) are not among them.
                let own = ["custom_idle", "custom_shoot", "custom_dead", "sprite_2d"].contains(&k);
                if own && !crate::props::primary_properties(kind).contains(&k)
                    || matches!(k, "cutscene_file" | "projectile_sprite")
                {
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
        assert_eq!(
            region_value([0.0, 0.0, 1.0, 1.0]),
            Value::Str(String::new())
        );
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
        let p = map(&[(
            "colour",
            Value::Array(vec![Value::Int(10), Value::Float(300.0), Value::Int(7)]),
        )]);
        assert_eq!(rgb255(&p, "colour", [255; 3]), [10, 255, 7]);
        assert_eq!(rgb255(&Map::new(), "colour", [255; 3]), [255; 3]);
    }

    #[test]
    fn a_light_draws_its_dedicated_rows_and_the_rows_leave_them_out() {
        let mut keys = Vec::new();
        keys_of(thing_before("light"), &mut keys);
        for k in [
            "colour",
            "parent_mover",
            "path_target",
            "path_speed",
            "path_start_on",
            TEXTURE_COLOUR,
            REGION,
            GAIN,
        ] {
            assert!(keys.contains(&k), "{k}");
        }
        let primary = crate::props::primary_properties("light");
        assert!(keys.iter().all(|k| !primary.contains(k)));
        assert!(row_fields("light", "cookie_texture").is_some());
        assert!(row_fields("light", "intensity").is_none());
        assert!(matches!(thing_before("decal"), [Field::AttachMover]));
        assert!(matches!(
            thing_before("speaker"),
            [Field::AttachMover, Field::Check { .. }, Field::Check { .. }]
        ));
        assert!(matches!(
            thing_before("monster"),
            [Field::Check { key: "awake", .. }, Field::MonsterType]
        ));
    }

    #[test]
    fn asset_files_are_project_relative_and_filtered() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let files = asset_files(
            &root,
            "assets/textures/cookies",
            &["png", "jpg", "jpeg", "bmp", "tga"],
        );
        assert!(
            files
                .iter()
                .any(|f| f == "assets/textures/cookies/Galaxy.jpg"),
            "{files:?}"
        );
        assert!(files
            .iter()
            .all(|f| f.starts_with("assets/textures/cookies/")));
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
    fn a_portals_lights_are_off_and_show_their_rows_when_on() {
        let mut p = Map::new();
        let rows = |p: &Map| shown(row_fields("portal", "shimmer").unwrap(), p);
        let own = ["glare", "rim_light", "light_through"];
        assert!(own.iter().all(|k| rows(&p).contains(k)));
        assert!(!rows(&p).iter().any(|k| k.ends_with("_reach")));
        p.insert("rim_light", Value::Bool(true));
        assert!(rows(&p).contains(&"rim_light_strength") && rows(&p).contains(&"rim_light_reach"));
        assert!(!rows(&p).contains(&"light_through_strength"));
        p.insert("glare", Value::Bool(true));
        assert!(rows(&p).contains(&"glare_blind") && rows(&p).contains(&"glare_left"));
        p.insert("light_through", Value::Bool(true));
        assert!(rows(&p).contains(&"light_through_reach"));
        // Each has its place in the form, and no second row of its own.
        for k in rows(&p) {
            let class = crate::props::class_of("portal");
            assert!(k == "shimmer" || crate::props::skipped(class, k), "{k}");
        }
    }

    #[test]
    fn shimmer_reads_as_python_does() {
        assert_eq!(shimmer_of(&Map::new()), 1);
        assert_eq!(
            shimmer_of(&map(&[("shimmer", Value::Str(" Rim ".into()))])),
            2
        );
        assert_eq!(shimmer_of(&map(&[("shimmer", Value::Bool(true))])), 1);
        assert_eq!(shimmer_of(&map(&[("shimmer", Value::Bool(false))])), 0);
        assert_eq!(
            shimmer_of(&map(&[("shimmer", Value::Str("wobble".into()))])),
            0
        );
    }
    #[test]
    fn decal_fonts_are_pythons_then_the_others_by_their_own_names() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let names = font_names(&root);
        assert_eq!(&names[..6], FONTS.map(|(n, _)| n.to_string()).as_slice());
        // VT323-Regular.ttf names itself "VT323"; editor/ fonts are not listed.
        assert!(names.contains(&"VT323".to_string()), "{names:?}");
        assert!(!names.iter().any(|n| n.contains("Mono")), "{names:?}");
        assert_eq!(
            font_name(Some(&Value::Str(" hornet display ".into())), &names),
            "Hornet Display"
        );
        assert_eq!(
            font_name(Some(&Value::Str("Comic".into())), &names),
            "Fio UI"
        );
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
        let text = map(&[(
            "sky_cycle",
            Value::Str(
                r#"{"loop": true, "stage_seconds": 30, "keyframes": [{}, {"seconds": 90}]}"#.into(),
            ),
        )]);
        assert_eq!(sky_cycle_summary(&text), "1 > 2 (2.0 min, loops)");
        let off = map(&[(
            "sky_cycle",
            Value::Str(r#"{"enabled": false, "keyframes": [{}]}"#.into()),
        )]);
        assert_eq!(sky_cycle_summary(&off), "Off");
        assert!(sky_cycle_problems(SKY_CYCLE_TEMPLATE).is_empty());
        assert_eq!(sky_cycle_problems(r#"{"keyframes": []}"#).len(), 1);
        let bad =
            sky_cycle_problems(r#"{"ease": "fast", "keyframes": [3, {"hd": {"exposure": 1}}]}"#);
        assert_eq!(bad.len(), 3, "{bad:?}");
        assert!(sky_cycle_problems("{")
            .first()
            .is_some_and(|p| p.starts_with("Not JSON")));
        // `classic` and the light entries (`tests/engine/test_sky_cycle.py`).
        let bad = sky_cycle_problems(
            r#"{"keyframes": [{"classic": {"tint": "red"}, "lights": [{"match": "X"}, {"intensity": 1}, {"match": "Y", "colour": [1, 2, 3]}]}]}"#,
        );
        assert_eq!(
            bad,
            [
                "Keyframe 1: \"classic\" is {\"tint\": [r, g, b], \"strength\": 0..1}.",
                "Keyframe 1: a light entry needs a \"match\" and a colour or an intensity.",
                "Keyframe 1: a light entry needs a \"match\" and a colour or an intensity.",
            ]
        );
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
        let rows = vec![
            ("b".to_string(), "5".to_string()),
            (" ".to_string(), "x".to_string()),
            ("a".to_string(), "true".to_string()),
            ("c".to_string(), "x".to_string()),
        ];
        write_back_kv(&mut p, &rows);
        let data = p.get("initial_data").and_then(Value::as_object).unwrap();
        assert_eq!(data.len(), 2, "capacity");
        assert_eq!(data.get("b"), Some(&Value::Int(5)));
        assert_eq!(data.get("a"), Some(&Value::Bool(true)));
        let shown = state_rows(&p, None);
        assert_eq!(
            (
                shown[0].key.as_str(),
                shown[0].kind,
                shown[0].value.as_str(),
                shown[0].state
            ),
            ("a", "bool", "true", StateOf::Default)
        );
        assert_eq!(shown[1].kind, "int");
        // In Play: b as it was, a written, n made.
        let mut live = fio_logic::values::StateMap::new();
        for (k, v) in [("b", "5"), ("a", "false"), ("n", "1")] {
            live.insert(k, fio_logic::values::parse_str(v));
        }
        let shown: Vec<_> = state_rows(&p, Some(&live))
            .into_iter()
            .map(|r| (r.key, r.value, r.state, r.default))
            .collect();
        let row = |k: &str, v: &str, s, d: Option<&str>| {
            (k.to_string(), v.to_string(), s, d.map(String::from))
        };
        assert_eq!(
            shown,
            [
                row("a", "false", StateOf::Changed, Some("true")),
                row("b", "5", StateOf::Set, Some("5")),
                row("n", "1", StateOf::Runtime, None)
            ]
        );
        assert_eq!(
            unused_state_key(&["new_key".into(), "new_key_2".into()]),
            "new_key_3"
        );
        assert_eq!(capacity(&Map::new()), MAX_PAIRS);
    }

    #[test]
    fn a_props_representation_collision_and_model_follow_python() {
        let s = |t: &str| Value::Str(t.into());
        let mut p = map(&[
            ("type", s("prop")),
            ("render_mode", s("billboard")),
            ("sprite_path", s("assets/sprites/pickup.png")),
        ]);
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
        assert_eq!(
            model_presets("assets/models/ball.obj"),
            (
                ["Oil Barrel", "Ball", "Menu Stand"]
                    .map(String::from)
                    .to_vec(),
                1
            )
        );
        assert_eq!(model_presets("assets/models/crate.obj").0[3], "crate.obj");
        // Only the menu stand holds a picture.
        assert!(!shown(PROP, &p).contains(&"texture"));
        let mut stand = p.clone();
        choose_model(&mut stand, fio_entities::prop::STAND_MODEL_PATH);
        assert!(shown(PROP, &stand).contains(&"texture"));
        // Sprite: its sprite again at 32 x 32.
        set_representation(&mut p, false);
        assert_eq!(p.get("sprite_path"), Some(&s("assets/sprites/pickup.png")));
        assert_eq!(sprite_size(&p), [32.0, 32.0]);
        assert!(!shows_animation_tab(&p));
        // Collision.
        set_prop_collision(&mut p, "Off");
        assert_eq!(prop_collision_label(&p), "Off");
        set_prop_collision(&mut p, "Simplified");
        assert_eq!(
            (p.get("no_collision"), prop_collision_label(&p)),
            (Some(&Value::Bool(false)), "Simplified")
        );
        assert_eq!(
            thing_tabs("prop", &p)
                .iter()
                .map(|t| t.0)
                .collect::<Vec<_>>(),
            ["Collision"]
        );
        // A prop_physics always collides as Simplified, and scaling it scales its mass.
        let mut q = map(&[
            ("type", s("prop_physics")),
            ("mass", Value::Float(20.0)),
            ("scale", Value::Array(vec![Value::Int(1); 3])),
        ]);
        set_thing(&mut q, "collision_shape", s("aabb"));
        assert_eq!(q.get("collision_shape"), Some(&s("simple")));
        set_thing(&mut q, "scale", floats([2.0, 1.0, 1.0]));
        assert_eq!(q.get("mass"), Some(&Value::Float(40.0)));
        set_thing(&mut q, "physics_enabled", Value::Bool(false));
        assert!(q.get("physics_enabled").is_none());
    }
    /// A prop_physics as `prop_physics.__init__` leaves a placed barrel.
    fn barrel() -> Map {
        let mut p = map(&[("type", Value::Str("prop_physics".into()))]);
        for (k, v) in fio_entities::prop::physics_setting_defaults() {
            p.insert(k, v);
        }
        for (k, v) in fio_entities::prop::prop_defaults() {
            p.insert(k, v);
        }
        p.insert("render_mode", Value::Str("model".into()));
        p.insert(
            "model_path",
            Value::Str("assets/models/Oil_Drum_Grey.obj".into()),
        );
        p.insert("collect_type", Value::Str("item".into()));
        p
    }

    #[test]
    fn a_physics_props_collection_follows_python() {
        let s = |t: &str| Value::Str(t.into());
        let items = Items::default();
        let mut p = barrel();
        assert!(!Cond::Truthy("collect_enabled").holds(&p));
        assert!(Cond::OwnSprite.holds(&p));
        // Collectible: the item's sprite, shown as a sprite at 32 x 32.
        set_collectible(&mut p, true, &items);
        assert_eq!(p.get("collect_enabled"), Some(&Value::Bool(true)));
        assert_eq!(p.get("render_mode"), Some(&s("billboard")));
        assert_eq!(p.get("sprite_path"), Some(&s("assets/sprites/gun1.png")));
        assert_eq!(sprite_size(&p), [32.0, 32.0]);
        assert!(Cond::CollectsAs("item").holds(&p) && !Cond::CollectsAs("key").holds(&p));
        // The collection type owns the sprite: no Sprite Path row.
        assert!(!Cond::OwnSprite.holds(&p));
        set_collect_item(&mut p, "gun3", &items);
        assert_eq!(p.get("sprite_path"), Some(&s("assets/sprites/gun3.png")));
        set_collect_type(&mut p, "ammo", &items);
        assert_eq!(
            (
                p.get("collect_value"),
                p.get("sprite_path"),
                p.get("collect_activation")
            ),
            (
                Some(&Value::Int(8)),
                Some(&s("assets/sprites/ammo.png")),
                Some(&s("walk_over"))
            )
        );
        set_collect_type(&mut p, "rockets", &items);
        assert_eq!(p.get("collect_value"), Some(&Value::Int(3)));
        assert_eq!(p.get("sprite_path"), Some(&s("assets/sprites/rockets.png")));
        set_collect_type(&mut p, "key", &items);
        assert_eq!(p.get("sprite_path"), Some(&s("assets/sprites/bluekey.png")));
        set_collect_key(&mut p, "red_key");
        assert_eq!(p.get("sprite_path"), Some(&s("assets/sprites/redkey.png")));
        // Health may wear a sprite of the author's own; Clear puts its own back.
        set_collect_type(&mut p, "health", &items);
        choose_collect_sprite(&mut p, "assets/sprites/heart.png");
        assert_eq!(collect_sprite_shown(&p), "assets/sprites/heart.png");
        clear_collect_sprite(&mut p, &items);
        assert_eq!(
            (p.get("collect_custom_sprite"), p.get("sprite_path")),
            (Some(&s("")), Some(&s("assets/sprites/health.png")))
        );
        // Sml health gives five and wears its own; from it Med health is as ever.
        set_collect_type(&mut p, "sml_health", &items);
        assert_eq!(p.get("collect_value"), Some(&Value::Int(5)));
        assert_eq!(
            p.get("sprite_path"),
            Some(&s("assets/sprites/sml_health.png"))
        );
        assert!(!Cond::OwnSprite.holds(&p) && Cond::CollectsAs("sml_health").holds(&p));
        assert_eq!(p.get("collect_respawn_time"), Some(&Value::Float(20.0)));
        set_collect_type(&mut p, "health", &items);
        assert_eq!(p.get("collect_type"), Some(&s("health")));
        assert_eq!(p.get("collect_value"), Some(&Value::Int(25)));
        assert_eq!(p.get("sprite_path"), Some(&s("assets/sprites/health.png")));
        // No longer collectible: a model again, the one it had.
        set_collectible(&mut p, false, &items);
        assert_eq!(p.get("render_mode"), Some(&s("model")));
        assert_eq!(
            p.get("model_path"),
            Some(&s("assets/models/Oil_Drum_Grey.obj"))
        );
        // A float setting stays a float.
        set_thing(&mut p, "collect_respawn_time", Value::Int(5));
        assert_eq!(p.get("collect_respawn_time"), Some(&Value::Float(5.0)));
    }

    #[test]
    fn item_names_are_the_maps_and_told_apart_by_id() {
        let items = Items::default();
        assert_eq!(items.choices()[0], ("Pistol".to_string(), "gun1"));
        let doc = fio_json::parse(
            r#"{"custom1": {"name": "Pistol", "world_sprite": ""}, "custom2": {"kind": "pickup"}}"#,
        )
        .unwrap();
        let items = Items::of(Some(&doc));
        let labels: Vec<String> = items.choices().into_iter().map(|(l, _)| l).collect();
        assert_eq!(
            labels,
            [
                "Pistol (gun1)",
                "Shotgun",
                "Rocket Launcher",
                "Pistol (custom1)",
                "custom2"
            ]
        );
        // A custom item with no world sprite leaves the Prop's sprite be.
        let mut p = barrel();
        p.insert(
            "sprite_path",
            Value::Str("assets/sprites/pickup.png".into()),
        );
        set_collect_item(&mut p, "custom1", &items);
        assert_eq!(
            p.get("sprite_path").and_then(Value::as_str),
            Some("assets/sprites/pickup.png")
        );
    }

    #[test]
    fn explodes_writes_its_settings_and_the_wreck_rows_follow() {
        let mut p = barrel();
        p.insert("leaves_husk", Value::Bool(true));
        p.insert("burn_time", Value::Float(0.0));
        assert!(Cond::Wreck("launched").holds(&p));
        let own = set_explosive(&mut p, true);
        assert_eq!(p.get("explosive"), Some(&Value::Bool(true)));
        // What it had stays; the rest is written out, an old leaves_husk as wreck.
        assert_eq!(p.get("burn_time"), Some(&Value::Float(0.0)));
        assert!(
            !own.contains(&"burn_time")
                && own.contains(&"explosive_health")
                && own.contains(&"wreck")
        );
        assert_eq!(p.get("explosive_health"), Some(&Value::Int(20)));
        assert_eq!(p.get("wreck").and_then(Value::as_str), Some("launched"));
        assert!(!p.contains_key("leaves_husk"));
        assert!(!Cond::Burns.holds(&p));
        set_wreck(&mut p, "pieces");
        assert!(Cond::Wreck("pieces").holds(&p) && !Cond::NotWreck("pieces").holds(&p));
        // Unticking leaves the settings.
        assert!(set_explosive(&mut p, false).is_empty());
        assert_eq!(p.get("explosion_damage"), Some(&Value::Int(60)));
    }

    #[test]
    fn a_physics_props_own_rows_tick_solid_and_take_off_a_zero_size() {
        let mut p = barrel();
        p.insert("no_collision", Value::Bool(true));
        set_topples(&mut p, true);
        assert_eq!(
            (p.get("topples"), p.get("no_collision")),
            (Some(&Value::Bool(true)), Some(&Value::Bool(false)))
        );
        p.insert("no_collision", Value::Bool(true));
        set_topples(&mut p, false);
        assert_eq!(p.get("no_collision"), Some(&Value::Bool(true)));
        assert_eq!(collision_size_texts(&p), ["0.0", "0.0", "0.0"]);
        set_collision_size(&mut p, [16.0, 0.0, 8.0]);
        assert_eq!(p.get("collision_size"), Some(&floats([16.0, 0.0, 8.0])));
        set_collision_size(&mut p, [0.0; 3]);
        assert!(!p.contains_key("collision_size"));
        assert_eq!(collision_size_texts(&p), ["0", "0", "0"]);
    }

    #[test]
    fn a_monsters_ai_has_its_own_tab() {
        let tabs = thing_tabs("monster", &Map::new());
        assert_eq!(tabs.iter().map(|t| t.0).collect::<Vec<_>>(), ["AI"]);
        let (mut general, mut ai) = (Vec::new(), Vec::new());
        keys_of(thing_groups("monster"), &mut general);
        keys_of(tabs[0].1, &mut ai);
        for k in [
            "sight",
            "can_hear",
            "team",
            "non_hostile",
            "patrol",
            "patrol_mode",
            "portal_aware",
            "triggered",
            "wake_on_sight",
            "dead",
            "fooled_by_dark",
            "remembers",
            "flees",
            "hunts",
            "ai_skill",
        ] {
            assert!(ai.contains(&k), "{k}");
        }
        assert!(
            matches!(
                thing_before("monster")[0],
                Field::Check { key: "awake", .. }
            ),
            "Awake is at the top"
        );
        for k in [
            "limited_ammo",
            "ammo",
            "takes_health",
            "takes_ammo",
            "seeks_pickups",
            "inventory_enabled",
            "uses_weapons",
            "takes_keys",
            "drops_items",
        ] {
            assert!(ai.contains(&k), "{k}");
        }
        assert!(
            general.contains(&"projectile_sprite") && general.iter().all(|k| !ai.contains(k)),
            "{general:?}"
        );
    }

    #[test]
    fn a_physics_props_page_has_pythons_tabs_and_no_flat_rows() {
        let p = barrel();
        let tabs: Vec<&str> = thing_tabs("prop_physics", &p).iter().map(|t| t.0).collect();
        assert_eq!(tabs, ["Physics", "Animation"]);
        // The Collection rows come first. Compared by keys: a `const`
        // slice has no one address, so `ptr::eq` is up to the compiler.
        let Field::Rows(first) = thing_before("prop_physics")[0] else {
            panic!("Collection rows first")
        };
        let (mut got, mut want) = (Vec::new(), Vec::new());
        keys_of(first, &mut got);
        keys_of(COLLECT, &mut want);
        assert_eq!(got, want);
        assert!(matches!(thing_before("prop")[0], Field::Representation));
        assert!(!crate::props::has_unported_groups(
            crate::props::Class::PropPhysics
        ));
        let mut keys = Vec::new();
        keys_of(PROP_PHYSICS, &mut keys);
        keys_of(PROP_PHYSICS_TAB, &mut keys);
        for k in [
            "collect_enabled",
            "collect_type",
            "collect_value",
            "explosive",
            "wreck",
            "mass",
            "topples",
            "collision_size",
        ] {
            assert!(keys.contains(&k), "{k}");
        }
        // The tooltips' 200 kg is engine.physics.rules.HEAVY_MASS.
        assert_eq!(fio_physics::rules::HEAVY_MASS, 200.0);
    }

    #[test]
    fn a_selections_plain_props_take_no_physics_or_collection_edit() {
        let s = |t: &str| Value::Str(t.into());
        let mut plain = map(&[
            ("type", s("prop")),
            ("sprite_path", s("assets/sprites/pickup.png")),
            ("mass", Value::Float(20.0)),
            ("scale", Value::Array(vec![Value::Int(1); 3])),
        ]);
        // A physics setting (a stray `mass` on a plain Prop included) never reaches it.
        assert!(!share(&mut plain, "mass", &Value::Float(50.0), None, false));
        assert_eq!(plain.get("mass"), Some(&Value::Float(20.0)));
        // The sprite a collection choice shows does not either; another sprite does.
        assert!(!share(
            &mut plain,
            "sprite_path",
            &s("assets/sprites/ammo.png"),
            None,
            true
        ));
        assert!(share(
            &mut plain,
            "sprite_path",
            &s("assets/sprites/x.png"),
            None,
            false
        ));
        // Nor a key it does not have, nor a per-object key.
        assert!(!share(
            &mut plain,
            "gravity",
            &Value::Bool(false),
            None,
            false
        ));
        assert!(!share(&mut plain, "name", &s("x"), None, false));
        let mut other = barrel();
        other.insert("mass", Value::Float(10.0));
        assert!(share(&mut other, "mass", &Value::Int(50), None, false));
        assert_eq!(other.get("mass"), Some(&Value::Float(50.0)));
        // Its scale's element only, and its own mass rescaled with it.
        other.insert(
            "scale",
            Value::Array(vec![Value::Int(1), Value::Int(2), Value::Int(1)]),
        );
        assert!(share(
            &mut other,
            "scale",
            &floats([3.0, 1.0, 1.0]),
            Some(0),
            false
        ));
        assert_eq!(
            other.get("scale"),
            Some(&Value::Array(vec![
                Value::Float(3.0),
                Value::Int(2),
                Value::Int(1)
            ]))
        );
        assert_eq!(other.get("mass"), Some(&Value::Float(150.0)));
        other.insert("collision_shape", s("simple"));
        assert!(share(
            &mut other,
            "collision_shape",
            &s("mesh"),
            None,
            false
        ));
        assert_eq!(other.get("collision_shape"), Some(&s("simple")));
        // What goes on: what changed, not the primary's rescaled mass nor its own keys.
        let before = barrel();
        let mut after = before.clone();
        set_thing(&mut after, "scale", floats([2.0, 1.0, 1.0]));
        let own = set_explosive(&mut after, true);
        let keys: Vec<String> = shared_keys(&before, &after, &own)
            .into_iter()
            .map(|(k, _)| k)
            .collect();
        assert_eq!(keys, ["scale", "explosive"]);
    }

    /// Owner, 2026-12-21: physics brushes have a prop_physics's Carryable
    /// box and carry settings (Rust-only). A brush made prop_physics shows
    /// them on its Physics tab, the keys a prop_physics's Carryable and
    /// Advanced rows edit, and is carryable with a placed prop_physics's
    /// settings; made a plain brush again, they go.
    #[test]
    fn a_physics_brush_shows_the_carry_controls_of_a_prop_physics() {
        use crate::props::{advanced_properties, brush_tabs, BrushTab};
        let mut b = map(&[
            ("pos", Value::vec3([0.0, 32.0, 0.0])),
            ("size", Value::vec3([64.0; 3])),
        ]);
        assert!(!brush_tabs(&b).contains(&BrushTab::Physics));
        fio_physics::brush_body::make(&mut b);
        assert!(brush_tabs(&b).contains(&BrushTab::Physics));
        let fields = tab_fields(BrushTab::Physics, &b).unwrap();
        let rows = shown(fields, &b);
        let carry: Vec<&str> = rows
            .iter()
            .copied()
            .filter(|k| k.starts_with("carry_") || k.starts_with("drop_"))
            .collect();
        assert_eq!(carry, fio_geometry::kinds::CARRY_KEYS);
        // The prop_physics's own: Carryable (Interaction) and Advanced.
        let mut prop = Vec::new();
        keys_of(&[Field::Collect(Collect::Interaction)], &mut prop);
        prop.retain(|k| *k == "carry_enabled");
        prop.extend(advanced_properties("prop_physics"));
        assert_eq!(carry, prop);
        // Labelled as a prop_physics's: "Carryable", then its Advanced rows'
        // titles.
        let mut labels = Vec::new();
        fn label_of(fields: &[Field], out: &mut Vec<&'static str>) {
            for f in fields {
                match *f {
                    Field::Check { key, label, .. }
                    | Field::Spin { key, label, .. }
                    | Field::Vec3 { key, label, .. }
                        if fio_geometry::kinds::CARRY_KEYS.contains(&key) =>
                    {
                        out.push(label)
                    }
                    Field::Rows(fields) | Field::Pairs(fields) => label_of(fields, out),
                    _ => {}
                }
            }
        }
        label_of(fields, &mut labels);
        let titles: Vec<String> = advanced_properties("prop_physics")
            .iter()
            .map(|k| crate::props::title(k))
            .collect();
        assert_eq!(labels[0], "Carryable");
        assert_eq!(
            labels[1..],
            titles.iter().map(String::as_str).collect::<Vec<_>>()[..]
        );
        // Made carryable as a placed prop_physics is, its settings a
        // prop_physics's defaults.
        let placed = fio_entities::prop::prop_physics_defaults();
        assert!(placed.contains(&("carry_enabled", Value::Bool(true))));
        assert_eq!(b.get("carry_enabled"), Some(&Value::Bool(true)));
        for (k, v) in fio_entities::prop::physics_setting_defaults() {
            if fio_geometry::kinds::CARRY_KEYS.contains(&k) && k != "carry_enabled" {
                assert_eq!(b.get(k), Some(&v), "{k}");
            }
        }
        // The fields' defaults are the same.
        for f in BRUSH_CARRY {
            match *f {
                Field::Spin { key, default, .. } => {
                    assert_eq!(b.get(key), Some(&Value::Float(default)), "{key}")
                }
                Field::Vec3 { key, default, .. } => {
                    assert_eq!(b.get(key), Some(&floats(default)), "{key}")
                }
                _ => {}
            }
        }
        // Unticking Carryable is kept; a plain brush again has none of it.
        set(&mut b, "carry_enabled", Value::Bool(false)).unwrap();
        assert_eq!(b.get("carry_enabled"), Some(&Value::Bool(false)));
        fio_physics::brush_body::unmake(&mut b);
        for k in fio_geometry::kinds::CARRY_KEYS {
            assert!(!b.contains_key(k), "{k}");
        }
    }

    /// The keys of the rows `fields` shows for `b` (as `forms_ui` flattens
    /// them).
    fn shown(fields: &[Field], b: &Map) -> Vec<&'static str> {
        let mut out = Vec::new();
        for f in fields {
            match f {
                Field::When { cond, fields } => {
                    if cond.holds(b) {
                        out.extend(shown(fields, b));
                    }
                }
                Field::Enabled { fields, .. }
                | Field::Rows(fields)
                | Field::Pairs(fields)
                | Field::Group { fields, .. }
                | Field::Section { fields, .. } => out.extend(shown(fields, b)),
                f => keys_of(std::slice::from_ref(f), &mut out),
            }
        }
        out
    }

    /// The link is offered to a node that leads somewhere, and what the
    /// cable is like only while there is one.
    #[test]
    fn a_path_nodes_cable_rows_show_only_for_a_cable() {
        let s = |t: &str| Value::Str(t.into());
        let of = |b: &Map| {
            let mut rows = shown(PATH_NODE, b);
            rows.retain(|k| *k == cables::LINK || k.starts_with("cable"));
            rows
        };
        let mut b = Map::new();
        assert!(of(&b).is_empty());
        b.insert("next_node", s("roof"));
        assert_eq!(of(&b), [cables::LINK]);
        set(&mut b, cables::LINK, s(cables::CABLE)).unwrap();
        let all = [
            cables::LINK,
            cables::TENSION,
            cables::SWAY,
            cables::LOOK,
            cables::THICKNESS,
            cables::COLOUR,
            cables::TEXTURE,
        ];
        assert_eq!(of(&b), all);
        b.insert(cables::TEXTURE, s("rope.png"));
        assert_eq!(of(&b), all);
        // Bunting has flags to choose, and nothing of a cable but its tension and sway.
        set(&mut b, cables::LOOK, s(cables::BUNTING)).unwrap();
        let flags = [
            cables::LINK,
            cables::TENSION,
            cables::SWAY,
            cables::LOOK,
            cables::FLAGS,
        ];
        assert_eq!(of(&b), flags);
        // A festoon is a cable with bulbs, which may give light.
        set(&mut b, cables::LOOK, s(cables::FESTOON)).unwrap();
        let mut bulbs = all.to_vec();
        bulbs.splice(4..4, [cables::BULBS, cables::GIVES_LIGHT]);
        assert_eq!(of(&b), bulbs);
        set(&mut b, cables::GIVES_LIGHT, Value::Bool(true)).unwrap();
        bulbs.insert(6, cables::STRENGTH);
        assert_eq!(of(&b), bulbs);
        // One colour: which.
        set(&mut b, cables::BULBS, s(cables::ONE)).unwrap();
        bulbs.insert(5, cables::BULB_COLOUR);
        assert_eq!(of(&b), bulbs);
        set(&mut b, cables::LINK, s("path")).unwrap();
        assert_eq!(of(&b), [cables::LINK]);
    }

    #[test]
    fn a_physics_props_rows_narrow_to_its_kind() {
        let s = |t: &str| Value::Str(t.into());
        let mut p = barrel();
        let rows = shown(PROP_PHYSICS, &p);
        assert_eq!(&rows[..2], ["carry_enabled", "collect_enabled"]);
        assert!(
            !rows.contains(&"collect_type")
                && rows.contains(&"model_path")
                && !rows.contains(&"sprite_path")
        );
        assert_eq!(rows.last(), Some(&"explosive"));
        // A key pickup (Key_Test's Prop_1): its key and how it is collected;
        // the key owns the sprite, so no Sprite Path, but Sprite Size.
        for (k, v) in [
            ("collect_enabled", Value::Bool(true)),
            ("collect_type", s("key")),
            ("render_mode", s("billboard")),
        ] {
            p.insert(k, v);
        }
        let rows = shown(PROP_PHYSICS, &p);
        for k in [
            "collect_type",
            "collect_key_name",
            "collect_activation",
            "collect_respawns",
            "collect_lit",
            "sprite_size",
        ] {
            assert!(rows.contains(&k), "{k}");
        }
        for k in [
            "collect_item",
            "collect_value",
            "collect_custom_sprite",
            "sprite_path",
            "model_path",
        ] {
            assert!(!rows.contains(&k), "{k}");
        }
        p.insert("collect_type", s("health"));
        let rows = shown(PROP_PHYSICS, &p);
        assert!(
            rows.contains(&"collect_value")
                && rows.contains(&"collect_custom_sprite")
                && !rows.contains(&"collect_activation")
        );
        // Explodes shows its section.
        set_explosive(&mut p, true);
        let rows = shown(PROP_PHYSICS, &p);
        assert!(rows.ends_with(&[
            "explosive",
            "explosive_health",
            "explosion_damage",
            "explosion_radius",
            "explosion_force",
            "explosion_volume",
            "explosion_shake",
            "heat_haze",
            "wreck",
            "leaves_husk",
            "husk_launch",
            "husk_time",
            "debris",
            "burn_time",
            "fuse",
            "scorch",
            "impact_damage",
            "explosive_respawn"
        ]));
        // A plain billboard Prop shows its Sprite Path.
        let plain = map(&[("type", s("prop")), ("render_mode", s("billboard"))]);
        assert!(shown(PROP, &plain).contains(&"sprite_path"));
    }
}
