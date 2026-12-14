//! The entity classes of the plugins shipped with Fio
//! (`plugins/deathmatch`, `plugins/tidy`), registered the way their
//! `register(api)` does (`api.register_entity(cls)` under the plugin's
//! `category`). They are not in [`Registry::core`]: a map naming one of their
//! types loads as an UnresolvedThing unless the plugin is registered, exactly
//! as in the editor without the plugin.
//!
//! `plugins/bigworld` is not here: world streaming is a core system of this
//! engine and its switch entity, `BigWorld`, a core class
//! ([`crate::core_types::streaming_switch_class`]).

use crate::class::{Ctor, EntityClass, Registry, ThingError};
use crate::core_types::{b, f, fv, i, s};
use fio_json::{Map, Value};

fn m(pairs: Vec<(&str, Value)>) -> Map {
    pairs.into_iter().map(|(k, v)| (k.to_string(), v)).collect()
}

fn deathmatch_settings_init(c: &mut Ctor<'_>) {
    c.super_init();
    c.set("type", s("deathmatchsettings"));
    for (k, v) in [
        ("frag_limit", i(50)),
        ("time_limit", f(1800.0)),
        ("respawn_delay", f(3.0)),
        ("spawn_protection", f(1.5)),
        ("seed", i(42)),
        ("show_hud", b(true)),
        ("game_type", s("deathmatch")),
        ("player_team", s("red")),
        ("friendly_fire", b(false)),
        ("capture_limit", i(10)),
        ("flag_return_time", f(40.0)),
        ("team_skins", b(true)),
    ] {
        c.setdefault(k, v);
    }
    if c.get("game_type").and_then(Value::as_str) == Some("fctf") {
        c.set("game_type", s("ctf"));
    }
}

fn deathmatch_flag_init(c: &mut Ctor<'_>) {
    c.super_init();
    c.set("type", s("deathmatchflag"));
    c.setdefault("team", s("red"));
    let file = if c.get("team").and_then(Value::as_str) == Some("blue") {
        "blue_flag.png"
    } else {
        "red_flag.png"
    };
    // str(Path(__file__).parent / 'sprites' / filename): native separators.
    let sprite = std::path::Path::new(&c.env.plugin_dir)
        .join("deathmatch")
        .join("sprites")
        .join(file)
        .to_string_lossy()
        .into_owned();
    c.set("render_mode", s("billboard"));
    c.set("sprite_path", Value::Str(sprite));
    c.set("sprite_size", Value::Array(vec![i(128), i(128)]));
    c.set("collect_enabled", b(false));
    c.set("carry_enabled", b(false));
    c.set("no_collision", b(true));
}

/// `plugins/deathmatch`: Settings, Bot (a Monster), Spawn, Node, Flag (a
/// Prop), category "Deathmatch".
pub fn deathmatch_classes() -> Vec<EntityClass> {
    let cat = Some("Deathmatch");
    vec![
        EntityClass::new("DeathmatchSettings", "Thing", deathmatch_settings_init).placeable(cat),
        EntityClass::declarative(
            "DeathmatchBot",
            "Monster",
            Some("deathmatchbot"),
            m(vec![
                ("skill", s("normal")),
                ("max_health", i(100)),
                ("health", i(100)),
                ("vision_range", f(1800.0)),
                ("hearing_range", f(1000.0)),
                ("field_of_view", f(160.0)),
                ("preferred_range", f(480.0)),
                ("sprite_width", f(64.0)),
                ("sprite_height", f(128.0)),
                ("monster_type", s("human")),
                ("disabled", b(true)),
                ("team", s("auto")),
            ]),
        )
        .placeable(cat),
        EntityClass::declarative(
            "DeathmatchSpawn",
            "Thing",
            Some("deathmatchspawn"),
            m(vec![("angle", f(0.0)), ("team", s("any"))]),
        )
        .placeable(cat),
        EntityClass::declarative(
            "DeathmatchNode",
            "Thing",
            Some("deathmatchnode"),
            m(vec![
                ("links", s("")),
                ("radius", f(36.0)),
                ("show_radius", b(false)),
                ("auto_link", b(true)),
                ("link_range", f(512.0)),
            ]),
        )
        .placeable(cat),
        EntityClass::new("DeathmatchFlag", "Prop", deathmatch_flag_init).placeable(cat),
    ]
}

/// `plugins/tidy`: TidyReceptacle and TidyGoal, category "Tidy".
pub fn tidy_classes() -> Vec<EntityClass> {
    let cat = Some("Tidy");
    vec![
        EntityClass::declarative(
            "TidyReceptacle",
            "Thing",
            Some("tidyreceptacle"),
            m(vec![
                ("accepts", s("any")),
                ("capacity", i(24)),
                ("slot_cols", i(6)),
                ("slot_spacing", fv(&[28.0, 40.0, 0.0])),
                ("slot_offset", fv(&[0.0, 0.0, 0.0])),
                ("reach", f(140.0)),
                ("disabled", b(false)),
            ]),
        )
        .placeable(cat),
        EntityClass::declarative(
            "TidyGoal",
            "Thing",
            Some("tidygoal"),
            m(vec![
                ("target", s("all")),
                ("category", s("any")),
                ("show_hud", b(true)),
                ("disabled", b(false)),
            ]),
        )
        .placeable(cat),
    ]
}

/// Register every shipped plugin's classes (deathmatch, tidy).
pub fn register_shipped_plugins(r: &mut Registry) -> Result<(), ThingError> {
    for c in deathmatch_classes().into_iter().chain(tidy_classes()) {
        r.register(c)?;
    }
    Ok(())
}
