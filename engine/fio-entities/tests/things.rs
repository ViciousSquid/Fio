//! Ported assertions from the Python test suite (each test cites its source).

use fio_entities::prop::{
    legacy_record_in_kg, migrate_legacy_mass, LEGACY_MASS_TO_KG, MASS_UNIT_KEY, MASS_UNIT_KG,
};
use fio_entities::*;
use fio_json::{parse, Map, Value};

fn reg() -> Registry {
    Registry::core(EntityEnv::default())
}
fn cx() -> EntityContext {
    EntityContext::deterministic()
}
fn j(s: &str) -> Value {
    parse(s).unwrap()
}
fn load(r: &Registry, cx: &mut EntityContext, s: &str) -> Thing {
    r.from_dict(&j(s), cx).unwrap().expect("a thing")
}
fn props(v: &Value) -> &Map {
    v.get("properties").unwrap().as_object().unwrap()
}
fn keys(m: &Map) -> Vec<&str> {
    m.keys().map(|k| k.as_str()).collect()
}

// tests/persistence/test_unknown_entity_preservation.py
// test_unknown_entity_types_are_preserved_not_dropped
#[test]
fn unknown_entity_types_are_preserved_not_dropped() {
    let r = reg();
    let mut c = cx();
    let record = j(r#"{"type": "future_widget", "pos": [1.0, 2.0, 3.0],
        "properties": {"type": "future_widget", "name": "W", "id": "w-1", "flag": "True", "nested": {"a": [1, 2]}},
        "io_connections": [{"output": "OnX", "target": "t", "input": "Y", "parameter": "", "delay": 0.0,
                            "fire_once": false, "target_id": ""}]}"#);
    let mut thing = r.from_dict(&record, &mut c).unwrap().unwrap();
    assert_eq!(thing.class_name(), "UnresolvedThing");
    assert_eq!(thing.unresolved_type(), Some(&Value::from("future_widget")));
    thing.pos = Value::vec3([9.0, 8.0, 7.0]);
    let saved = thing.to_dict();
    let mut expected = record.as_object().unwrap().clone();
    expected.insert("pos", Value::vec3([9.0, 8.0, 7.0]));
    assert_eq!(saved, Value::Object(expected)); // verbatim, "True" kept a string

    let clone = thing.duplicate(["W"], c.ids.as_mut());
    assert_ne!(props(&clone.to_dict()).get("id"), Some(&Value::from("w-1")));
    assert_eq!(
        props(&clone.to_dict()).get("name"),
        Some(&Value::from("W (copy)"))
    );
    // The original's record is untouched.
    assert_eq!(props(&thing.to_dict()).get("id"), Some(&Value::from("w-1")));
}

// UnresolvedThing.to_dict: int positions come back as floats; brush_group follows edits.
#[test]
fn unresolved_pos_is_floats_and_brush_group_follows() {
    let r = reg();
    let mut c = cx();
    let mut t = load(
        &r,
        &mut c,
        r#"{"type": "x", "pos": [1, 2, 3], "properties": {"brush_group": "g"}}"#,
    );
    assert_eq!(t.to_dict().get("pos"), Some(&Value::vec3([1.0, 2.0, 3.0])));
    t.properties.remove("brush_group");
    assert!(props(&t.to_dict()).get("brush_group").is_none());
    let mut t = load(&r, &mut c, r#"{"type": "x"}"#);
    assert_eq!(t.to_dict(), j(r#"{"type": "x", "pos": [0.0, 0.0, 0.0]}"#));
    t.set_property("brush_group", "G".into());
    assert_eq!(
        t.to_dict(),
        j(r#"{"type": "x", "pos": [0.0, 0.0, 0.0], "properties": {"brush_group": "G"}}"#)
    );
    // Constructing it still drew a name and an id, as Thing.__init__ does.
    assert_eq!(c.namer.counter("UnresolvedThing"), Some(2));
}

// tests/persistence/test_map_round_trip.py
// test_a_thing_with_no_type_is_skipped_rather_than_crashing_the_load
// test_a_thing_of_an_unknown_type_does_not_stop_the_load, test_a_version_1_map_opens
#[test]
fn no_type_is_skipped_unknown_is_kept() {
    let r = reg();
    let mut c = cx();
    assert!(r
        .from_dict(&j(r#"{"pos": [0, 0, 0], "properties": {}}"#), &mut c)
        .unwrap()
        .is_none());
    assert!(r
        .from_dict(&j(r#"{"type": "", "pos": [0, 0, 0]}"#), &mut c)
        .unwrap()
        .is_none());
    let ok = load(
        &r,
        &mut c,
        r#"{"type": "light", "pos": [0, 0, 0], "properties": {"name": "ok"}}"#,
    );
    assert_eq!(ok.name(), Some(&Value::from("ok")));
    let fut = load(
        &r,
        &mut c,
        r#"{"type": "entity_from_the_future", "pos": [0, 0, 0], "properties": {"name": "future"}}"#,
    );
    assert_eq!(fut.class_name(), "UnresolvedThing");
    let old = load(
        &r,
        &mut c,
        r#"{"type": "light", "pos": [0, 100, 0], "properties": {"name": "old_lamp"}}"#,
    );
    assert_eq!(old.class_name(), "Light");
    assert_eq!(old.pos, j("[0, 100, 0]"));
    // A non-dict or a non-string type is a hard error, as in Python.
    assert_eq!(
        r.from_dict(&j("[1]"), &mut c).unwrap_err(),
        ThingError::NotAnObject
    );
    assert!(matches!(
        r.from_dict(&j(r#"{"type": 5}"#), &mut c),
        Err(ThingError::TypeNotString(_))
    ));
}

// test_map_round_trip.py: test_text_that_looks_like_a_literal_stays_text
#[test]
fn text_that_looks_like_a_literal_stays_text() {
    let r = reg();
    let mut c = cx();
    let mut p = Map::new();
    p.insert("name", "2".into());
    let mut relay = r
        .construct("LogicRelay", Some(&j("[0, 0, 0]")), Some(p), &mut c)
        .unwrap();
    relay.set_property("message", "True".into());
    let saved = relay.to_dict();
    assert_eq!(props(&saved).get("name"), Some(&Value::from("2")));
    assert_eq!(props(&saved).get("message"), Some(&Value::from("True")));
    let loaded = r.from_dict(&saved, &mut c).unwrap().unwrap();
    assert_eq!(loaded.properties.get("name"), Some(&Value::from("2")));
    assert_eq!(loaded.properties.get("message"), Some(&Value::from("True")));
}

// test_map_round_trip.py: test_legacy_string_numbers_are_healed_where_the_class_declares_a_number
// and test_loading_does_not_rewrite_the_callers_document
#[test]
fn legacy_string_numbers_are_healed() {
    let r = reg();
    let mut c = cx();
    let rec = j(
        r#"{"type": "playerstart", "pos": [0, 0, 0], "properties": {"type": "playerstart", "name": "spawn", "angle": "90"}}"#,
    );
    let before = rec.clone();
    let t = r.from_dict(&rec, &mut c).unwrap().unwrap();
    assert_eq!(t.properties.get("angle"), Some(&Value::Int(90)));
    assert_eq!(rec, before);
    // A declared bool heals too; an undeclared key never does.
    let l = load(
        &r,
        &mut c,
        r#"{"type": "light", "properties": {"show_radius": "True", "intensity": "2", "note": "3"}}"#,
    );
    assert_eq!(l.properties.get("show_radius"), Some(&Value::Bool(true)));
    assert_eq!(l.properties.get("intensity"), Some(&Value::Int(2)));
    assert_eq!(l.properties.get("note"), Some(&Value::from("3")));
    // Healing at save: a string assigned after load is written healed.
    let mut l = l;
    l.set_property("radius", "128.5".into());
    assert_eq!(
        props(&l.to_dict()).get("radius"),
        Some(&Value::Float(128.5))
    );
    // A tuple-valued string is written as its str() and reloads to the same.
    l.set_property("colour", "(1,2,3)".into());
    let saved = l.to_dict();
    assert_eq!(props(&saved).get("colour"), Some(&Value::from("(1, 2, 3)")));
    let again = r.from_dict(&saved, &mut c).unwrap().unwrap();
    assert_eq!(again.properties.get("colour"), Some(&j("[1, 2, 3]")));
    assert_eq!(
        props(&again.to_dict()).get("colour"),
        Some(&Value::from("(1, 2, 3)"))
    );
}

// Thing.__init__ key order and naming: type, io_enabled, name, id, then the class's own.
#[test]
fn fresh_light_defaults_in_python_order() {
    let r = reg();
    let mut c = cx();
    let t = r.construct("Light", None, None, &mut c).unwrap();
    let d = t.to_dict();
    assert_eq!(
        keys(props(&d)),
        vec![
            "type",
            "io_enabled",
            "name",
            "id",
            "colour",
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
            "parent_mover",
            "parent_offset",
            "path_target",
            "path_speed",
            "path_start_on"
        ]
    );
    assert_eq!(props(&d).get("name"), Some(&Value::from("Light_1")));
    assert_eq!(
        props(&d).get("id"),
        Some(&Value::from("00000000-0000-4000-8000-000000000001"))
    );
    assert_eq!(d.get("pos"), Some(&j("[0, 0, 0]")));
    assert_eq!(d.get("io_connections"), Some(&j("[]")));
    let t2 = r.construct("Light", None, None, &mut c).unwrap();
    assert_eq!(t2.name(), Some(&Value::from("Light_2")));
    // A record without type gets it appended after its own keys.
    let l = load(
        &r,
        &mut c,
        r#"{"type": "light", "properties": {"name": "a"}}"#,
    );
    assert_eq!(
        &keys(&l.properties)[..4],
        &["name", "type", "io_enabled", "id"]
    );
}

// _class_defaults: a probe neither names nor numbers anything.
#[test]
fn class_defaults_are_probe_properties() {
    let r = reg();
    let d = r.defaults("PlayerStart").unwrap();
    assert_eq!(
        keys(d),
        vec![
            "name",
            "id",
            "type",
            "io_enabled",
            "_io_connections",
            "angle",
            "primary"
        ]
    );
    assert_eq!(d.get("name"), Some(&Value::from("\0probe")));
    assert_eq!(
        r.defaults("ReflectionProbe").unwrap().get("type"),
        Some(&Value::from("reflectionprobe"))
    );
}

// tests/editor/test_view2d_component_interaction.py
// test_a_cloned_entity_gets_its_own_identity, test_repeated_clones_do_not_share_a_name
#[test]
fn duplicate_names_and_identity() {
    let r = reg();
    let mut c = cx();
    let mut light = r
        .construct("Light", Some(&j("[0, 0, 0]")), None, &mut c)
        .unwrap();
    light.set_property("name", "lamp".into());
    let clone = light.duplicate(Vec::<String>::new(), c.ids.as_mut());
    assert_ne!(clone.id(), light.id());
    assert_eq!(clone.name(), Some(&Value::from("lamp (copy)")));
    assert_eq!(clone.pos, Value::vec3([0.0, 0.0, 0.0]));
    let mut taken = vec!["lamp".to_string()];
    let mut names = vec![];
    for _ in 0..3 {
        let cl = light.duplicate(&taken, c.ids.as_mut());
        let n = cl.name().unwrap().as_str().unwrap().to_string();
        taken.push(n.clone());
        names.push(n);
    }
    assert_eq!(names, ["lamp (copy)", "lamp (copy 2)", "lamp (copy 3)"]);
}

// tests/test_prop.py: test_prop_has_serializable_collision_and_no_physics_defaults
#[test]
fn prop_scenery_and_prop_physics_defaults() {
    let r = reg();
    let mut c = cx();
    let prop = r
        .construct("Prop", Some(&j("[1, 2, 3]")), None, &mut c)
        .unwrap();
    let p = &prop.properties;
    assert_eq!(p.get("type"), Some(&Value::from("prop")));
    assert!(!p.contains_key("carry_enabled"));
    assert_eq!(p.get("render_mode"), Some(&Value::from("billboard")));
    assert!(!p.contains_key("physics_enabled"));
    assert_eq!(p.get("no_collision"), Some(&Value::Bool(false)));
    assert_eq!(p.get("collision_shape"), Some(&Value::from("mesh")));
    for k in ["carry_offset", "drop_angular_velocity", "mass"] {
        assert!(!p.contains_key(k), "{k}");
    }
    let restored = r.from_dict(&prop.to_dict(), &mut c).unwrap().unwrap();
    assert_eq!(restored.class_name(), "Prop");
    assert_eq!(restored.pos, j("[1, 2, 3]"));
    assert_eq!(
        restored.properties.get("collision_shape"),
        Some(&Value::from("mesh"))
    );
    assert!(!restored.properties.contains_key("mass"));

    let body = r
        .construct("prop_physics", Some(&j("[1, 2, 3]")), None, &mut c)
        .unwrap();
    let body = r.from_dict(&body.to_dict(), &mut c).unwrap().unwrap();
    assert_eq!(body.class_name(), "prop_physics");
    assert_eq!(
        body.properties.get("carry_offset"),
        Some(&j("[0.0, -6.0, 0.0]"))
    );
    assert_eq!(
        body.properties.get("drop_angular_velocity"),
        Some(&j("[0.0, 0.0, 0.0]"))
    );
    assert_eq!(body.properties.get("mass"), Some(&Value::Float(20.0)));
    assert_eq!(
        body.properties.get("collision_shape"),
        Some(&Value::from("simple"))
    );
    assert_eq!(body.name(), Some(&Value::from("prop_physics_1")));
    // A fresh prop_physics's own defaults come before Thing's keys.
    let fresh = r.construct("prop_physics", None, None, &mut c).unwrap();
    assert_eq!(
        &keys(&fresh.properties)[..9],
        &[
            "no_collision",
            "gravity",
            "collision_shape",
            "carry_enabled",
            "render_mode",
            "physics_enabled",
            "type",
            "io_enabled",
            "name"
        ]
    );
}

// tests/test_prop.py: render_mode resolution
#[test]
fn prop_render_mode_rules() {
    let r = reg();
    let mut c = cx();
    let mk = |c: &mut EntityContext, s: &str| {
        r.construct("Prop", None, j(s).as_object().cloned(), c)
            .unwrap()
    };
    // test_prop_can_be_a_billboard_without_a_model
    let p = mk(
        &mut c,
        r#"{"render_mode": "billboard", "sprite_path": "assets/sprites/health.png", "sprite_size": [48, 64]}"#,
    );
    assert_eq!(p.properties.get("model_path"), Some(&Value::from("")));
    // test_a_prop_with_a_model_defaults_to_model_mode
    let p = mk(&mut c, r#"{"model_path": "assets/models/book.obj"}"#);
    assert_eq!(p.properties.get("render_mode"), Some(&Value::from("model")));
    // test_an_authored_render_mode_is_never_second_guessed
    let p = mk(
        &mut c,
        r#"{"sprite_path": "a.png", "render_mode": "model"}"#,
    );
    assert_eq!(p.properties.get("render_mode"), Some(&Value::from("model")));
    assert_eq!(
        p.properties.get("model_path"),
        Some(&Value::from("assets/models/Oil_Drum.obj"))
    );
    let p = mk(
        &mut c,
        r#"{"model_path": "m.obj", "render_mode": "billboard"}"#,
    );
    assert_eq!(
        p.properties.get("render_mode"),
        Some(&Value::from("billboard"))
    );
    // test_both_assets_present_resolves_to_model
    let p = mk(&mut c, r#"{"model_path": "m.obj", "sprite_path": "s.png"}"#);
    assert_eq!(p.properties.get("render_mode"), Some(&Value::from("model")));
    // test_neither_asset_present_invents_nothing
    let p = mk(&mut c, r#"{"sprite_path": ""}"#);
    assert_eq!(
        p.properties.get("render_mode"),
        Some(&Value::from("billboard"))
    );
}

// engine/prop_entity.py Prop.__new__: a Prop record asking for physics is a prop_physics.
#[test]
fn prop_record_with_physics_is_adopted() {
    let r = reg();
    let mut c = cx();
    let t = load(
        &r,
        &mut c,
        r#"{"type": "prop", "properties": {"type": "prop", "carry_enabled": true, "name": "box"}}"#,
    );
    assert_eq!(t.class_name(), "prop_physics");
    assert_eq!(t.type_token(), Some("prop_physics"));
    assert_eq!(
        t.properties.get("physics_enabled"),
        Some(&Value::Bool(true))
    );
    // no_collision defaulted (True) and no physics_enabled: it keeps still.
    assert_eq!(t.properties.get("gravity"), Some(&Value::Bool(false)));
    assert_eq!(
        t.properties.get("collision_shape"),
        Some(&Value::from("simple"))
    );
    let t = load(
        &r,
        &mut c,
        r#"{"type": "prop", "properties": {"type": "prop", "collect_enabled": "yes", "collect_type": "ammo"}}"#,
    );
    assert_eq!(t.class_name(), "prop_physics");
    assert_eq!(t.properties.get("collect_value"), Some(&Value::Int(8)));
    assert_eq!(
        t.properties.get("sprite_path"),
        Some(&Value::from("assets/sprites/ammo.png"))
    );
    assert_eq!(t.name(), Some(&Value::from("prop_physics_1")));
}

// normalise_collect_type: legacy weapon pickups and custom sprites.
#[test]
fn collect_type_normalisation() {
    let r = reg();
    let mut c = cx();
    let t = load(
        &r,
        &mut c,
        r#"{"type": "prop_physics", "properties": {"collect_type": "weapon", "collect_weapon": "gun2"}}"#,
    );
    assert_eq!(t.properties.get("collect_type"), Some(&Value::from("item")));
    assert_eq!(t.properties.get("collect_item"), Some(&Value::from("gun2")));
    assert!(!t.properties.contains_key("collect_weapon"));
    let t = load(
        &r,
        &mut c,
        r#"{"type": "prop_physics", "properties": {"collect_type": "custom", "sprite_path": "assets/sprites/gun2.png"}}"#,
    );
    assert_eq!(t.properties.get("collect_type"), Some(&Value::from("item")));
    assert_eq!(t.properties.get("collect_item"), Some(&Value::from("gun2")));
    let t = load(
        &r,
        &mut c,
        r#"{"type": "prop_physics", "properties": {"collect_type": "custom", "sprite_path": "assets/sprites/redkey.png"}}"#,
    );
    assert_eq!(t.properties.get("collect_type"), Some(&Value::from("key")));
    assert_eq!(
        t.properties.get("collect_key_name"),
        Some(&Value::from("red_key"))
    );
}

// tests/editor/test_models_are_props.py
#[test]
fn legacy_models_are_props() {
    let r = reg();
    let mut c = cx();
    assert!(!r.entity_types().iter().any(|n| n == "Model"));
    assert!(r
        .categories()
        .iter()
        .all(|(_, names)| !names.iter().any(|n| n == "Model")));
    // test_a_legacy_model_record_loads_as_a_solid_scenery_prop
    let t = load(
        &r,
        &mut c,
        r#"{"type": "model", "pos": [1, 2, 3], "properties": {"type": "model", "name": "drum", "model_path": "assets/models/Oil_Drum.obj"}}"#,
    );
    assert_eq!(t.class_name(), "Prop");
    assert!(t.legacy_model);
    let p = &t.properties;
    assert_eq!(p.get("type"), Some(&Value::from("prop")));
    assert_eq!(p.get("render_mode"), Some(&Value::from("model")));
    assert_eq!(p.get("no_collision"), Some(&Value::Bool(false)));
    assert!(!p.contains_key("carry_enabled"));
    assert_eq!(t.pos, j("[1, 2, 3]"));
    assert_eq!(t.to_dict().get("type"), Some(&Value::from("prop")));
    // test_a_legacy_record_keeps_what_it_authored
    let t = load(
        &r,
        &mut c,
        r#"{"type": "model", "pos": [1, 2, 3], "properties": {"type": "model", "name": "drum", "model_path": "assets/models/Oil_Drum.obj", "no_collision": true, "scale": [2, 2, 2]}}"#,
    );
    assert_eq!(t.properties.get("no_collision"), Some(&Value::Bool(true)));
    assert_eq!(t.properties.get("scale"), Some(&j("[2, 2, 2]")));
}

// test_models_are_props.py: test_devtest_legacy_model_migrated_to_the_prop_it_now_ships_as
#[test]
fn devtest_legacy_tree_matches_the_shipped_prop() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../maps/DevTest.json");
    let Ok(bytes) = std::fs::read(&path) else {
        return;
    };
    let map = fio_json::parse_bytes(&bytes).unwrap();
    let tree_id = "58eae7f7-9a62-413b-b422-b30f802b282f";
    let shipped = map
        .get("things")
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t.get("properties").and_then(|p| p.get("id")) == Some(&Value::from(tree_id)))
        .unwrap();
    assert_eq!(shipped.get("type"), Some(&Value::from("prop")));
    let r = reg();
    let mut c = cx();
    let legacy = format!(
        r#"{{"type": "model", "pos": [-64.0, -16.0, -64.0],
        "properties": {{"type": "model", "name": "LowPoly_Tree_v1", "model_path": "assets/models/LowPoly_Tree_v1.obj",
        "rotation": [0.0, 0, 0], "scale": [1, 1, 1], "id": "{tree_id}", "io_enabled": true,
        "collision_shape": "auto", "no_collision": true}}, "io_connections": []}}"#
    );
    let t = load(&r, &mut c, &legacy);
    assert_eq!(t.class_name(), "Prop");
    assert_eq!(Some(&t.pos), shipped.get("pos"));
    for k in ["type", "render_mode", "model_path", "name", "no_collision"] {
        assert_eq!(
            t.properties.get(k),
            shipped.get("properties").unwrap().get(k),
            "{k}"
        );
    }
    assert!(!t.properties.contains_key("carry_enabled"));
}

// tests/persistence/test_mass_kilograms_migration.py: test_only_numbers_are_migrated,
// test_an_old_map_s_prop_mass_2_loads_as_40_kg (the record half)
#[test]
fn mass_migration() {
    assert_eq!(LEGACY_MASS_TO_KG, 20.0);
    assert_eq!((MASS_UNIT_KEY, MASS_UNIT_KG), ("mass_unit", "kg"));
    for v in [
        Value::from("heavy"),
        Value::Null,
        Value::Bool(true),
        Value::Float(f64::NAN),
    ] {
        let mut p = Map::new();
        p.insert("mass", v);
        assert!(!migrate_legacy_mass(&mut p));
    }
    assert!(!migrate_legacy_mass(&mut Map::new()));
    let mut p = Map::new();
    p.insert("mass", "1.5".into());
    assert!(migrate_legacy_mass(&mut p));
    assert_eq!(p.get("mass"), Some(&Value::Float(30.0)));

    let r = reg();
    let mut c = cx();
    let rec = j(
        r#"{"type": "prop_physics", "pos": [0.0, 0.0, 0.0], "properties": {"name": "crate", "id": "crate-1", "mass": 2.0}}"#,
    );
    let migrated = legacy_record_in_kg(&rec);
    assert_eq!(props(&rec).get("mass"), Some(&Value::Float(2.0))); // the document is not changed
    let t = r.from_dict(&migrated, &mut c).unwrap().unwrap();
    assert_eq!(t.properties.get("mass"), Some(&Value::Float(40.0)));
    // test_a_thing_without_a_stored_mass_takes_the_kilogram_default
    let t = load(
        &r,
        &mut c,
        r#"{"type": "prop_physics", "properties": {"name": "crate"}}"#,
    );
    assert_eq!(t.properties.get("mass"), Some(&Value::Float(20.0)));
}

// tests/engine/test_effect_primitive.py: test_effect_defaults_to_fire_with_intrinsic_light,
// test_orb_defaults_to_blue_square_animation, test_effect_seed_is_stable_and_copy_gets_a_new_seed
#[test]
fn effect_defaults_and_seed() {
    let r = reg();
    let mut c = cx();
    let e = r.construct("Effect", None, None, &mut c).unwrap();
    let p = &e.properties;
    assert_eq!(p.get("type"), Some(&Value::from("effect")));
    assert_eq!(p.get("effect_type"), Some(&Value::from("FIRE")));
    assert_eq!(p.get("preview"), Some(&Value::Bool(false)));
    assert_eq!(
        p.get("fire_texture"),
        Some(&Value::from("assets/textures/effects/fire01.gif"))
    );
    assert_eq!(p.get("width"), Some(&Value::Float(32.0)));
    assert_eq!(p.get("height"), Some(&Value::Float(46.0)));
    assert_eq!(p.get("light_intensity"), Some(&Value::Float(2.5)));
    assert!(!p.contains_key("size") && !p.contains_key("scale"));
    let seed = p.get("effect_seed").unwrap().clone();
    assert_ne!(seed, Value::Int(0));
    assert_eq!(
        seed,
        Value::Int(fio_entities::effect::seed_from_id(e.id().unwrap()) as i64)
    );

    let orb = r
        .construct(
            "Effect",
            None,
            j(r#"{"effect_type": " orb "}"#).as_object().cloned(),
            &mut c,
        )
        .unwrap();
    assert_eq!(orb.properties.get("effect_type"), Some(&Value::from("ORB")));
    assert_eq!(orb.properties.get("width"), Some(&Value::Float(32.0)));
    assert_eq!(orb.properties.get("height"), Some(&Value::Float(32.0)));
    assert_eq!(
        orb.properties.get("light_colour"),
        Some(&j("[74, 155, 255]"))
    );

    let loaded = r.from_dict(&e.to_dict(), &mut c).unwrap().unwrap();
    assert_eq!(loaded.properties.get("effect_seed"), Some(&seed));
    let clone = e.duplicate(Vec::<String>::new(), c.ids.as_mut());
    assert_ne!(clone.id(), e.id());
    assert_ne!(clone.properties.get("effect_seed"), Some(&seed));

    // Normalisation of authored values.
    let x = r
        .construct(
            "Effect",
            None,
            j(
                r#"{"effect_type": "PARTICLES", "emitter_rate": "7", "emitter_scale": -1,
        "emitter_tint": [300, 2.5, 3.5], "effect_seed": "-1", "custom_loop": "no", "size": 3}"#,
            )
            .as_object()
            .cloned(),
            &mut c,
        )
        .unwrap();
    let p = &x.properties;
    assert_eq!(p.get("emitter"), Some(&Value::from("SMOKE")));
    assert_eq!(p.get("height"), Some(&Value::Float(8.0)));
    assert_eq!(p.get("light_enabled"), Some(&Value::Bool(false)));
    assert_eq!(p.get("emitter_rate"), Some(&Value::Float(1.0)));
    assert_eq!(p.get("emitter_scale"), Some(&Value::Float(0.1)));
    assert_eq!(p.get("emitter_tint"), Some(&j("[255, 2, 4]")));
    assert_eq!(p.get("effect_seed"), Some(&Value::Int(4294967295)));
    assert_eq!(p.get("custom_loop"), Some(&Value::Bool(false)));
    assert!(!p.contains_key("size"));
}

// Monster normalisation (editor/things.py Monster.__init__).
#[test]
fn monster_type_and_variant() {
    let r = reg();
    let mut c = cx();
    let m = load(
        &r,
        &mut c,
        r#"{"type": "monster", "properties": {"monster_type": "dragon", "variant": "variant9"}}"#,
    );
    assert_eq!(
        m.properties.get("monster_type"),
        Some(&Value::from("human"))
    );
    assert_eq!(m.properties.get("variant"), Some(&Value::from("<None>")));
    assert_eq!(m.properties.get("sprite_height"), Some(&Value::Int(192)));
    let f = load(
        &r,
        &mut c,
        r#"{"type": "monster", "properties": {"monster_type": "flying", "variant": "variant1"}}"#,
    );
    assert_eq!(f.properties.get("sprite_width"), Some(&Value::Int(160)));
    // Any flyer in blue; the Angel is another, and as large as it is.
    assert_eq!(f.properties.get("variant"), Some(&Value::from("<None>")));
    assert!(f.properties.contains_key("tint"));
    let a = load(
        &r,
        &mut c,
        r#"{"type": "monster", "properties": {"monster_type": "flying", "variant": "angel"}}"#,
    );
    assert_eq!(a.properties.get("variant"), Some(&Value::from("angel")));
    assert_eq!(a.properties.get("sprite_width"), Some(&Value::Int(192)));
}

// Decal: decal_type dropped, default texture from the project's images.
#[test]
fn decal_defaults() {
    let env = EntityEnv {
        decal_images: vec!["blood_a.png".into(), "Puddle.png".into(), "sign.png".into()],
        ..Default::default()
    };
    let r = Registry::core(env);
    let mut c = cx();
    let d = load(
        &r,
        &mut c,
        r#"{"type": "decal", "properties": {"decal_type": "wet"}}"#,
    );
    assert!(!d.properties.contains_key("decal_type"));
    assert_eq!(d.properties.get("texture"), Some(&Value::from("sign.png")));
    assert_eq!(
        reg().defaults("Decal").unwrap().get("texture"),
        Some(&Value::from(""))
    );
}

// LogicState: store_name defaults to the name; runtime_data saved sorted from initial_data.
#[test]
fn logic_state_round_trip() {
    let r = reg();
    let mut c = cx();
    let t = load(
        &r,
        &mut c,
        r#"{"type": "logic_state", "properties": {"name": "world", "initial_data": {"b": 2, "a": [1], "c": NaN}},
        "runtime_data": {"ignored": true}}"#,
    );
    assert_eq!(t.class_name(), "LogicState");
    assert_eq!(t.properties.get("store_name"), Some(&Value::from("world")));
    let d = t.to_dict();
    assert_eq!(
        fio_json::dumps_compact(d.get("runtime_data").unwrap()),
        r#"{"a":"[1]","b":2,"c":"nan"}"#
    );
    // A registry entry wins over initial_data.
    let mut c2 = cx();
    let mut vals = fio_logic::values::StateMap::new();
    vals.insert("stage", fio_logic::StateValue::Int(7));
    c2.stores.set("world", vals);
    let t2 = r.from_dict(&t.to_dict(), &mut c2).unwrap().unwrap();
    assert_eq!(
        t2.to_dict().get("runtime_data"),
        Some(&j(r#"{"stage": 7}"#))
    );
    let mut reg2 = StoreRegistry::new();
    t.sync_to_registry(&mut reg2);
    assert!(reg2.get("world").is_some());
}

// I/O connections: normalised through OutputConnection.
#[test]
fn io_connections_are_normalised() {
    let r = reg();
    let mut c = cx();
    let t = load(
        &r,
        &mut c,
        r#"{"type": "logic_relay", "io_connections": [
        {"output": "OnTrigger", "target": "door", "input": "Open", "delay": 1, "fire_once": 1},
        {"output": "OnTrigger", "target": "d2", "input": "Close", "delay": "0.5", "target_id": "abc"}]}"#,
    );
    assert_eq!(
        t.to_dict().get("io_connections"),
        Some(&j(
            r#"[{"output": "OnTrigger", "target": "door", "input": "Open", "parameter": "", "delay": 1.0, "fire_once": true},
                   {"output": "OnTrigger", "target": "d2", "input": "Close", "parameter": "", "delay": 0.5, "fire_once": false, "target_id": "abc"}]"#
        ))
    );
    assert!(matches!(
        r.from_dict(
            &j(r#"{"type": "light", "io_connections": [{"delay": "soon"}]}"#),
            &mut c
        ),
        Err(ThingError::BadConnection(0, _))
    ));
}

// io_system.retarget_legacy_model_inputs
#[test]
fn legacy_model_inputs_are_retargeted() {
    let r = reg();
    let mut c = cx();
    let model = load(
        &r,
        &mut c,
        r#"{"type": "model", "properties": {"name": "m1", "id": "M"}}"#,
    );
    let relay = load(
        &r,
        &mut c,
        r#"{"type": "logic_relay", "io_connections": [
        {"output": "OnTrigger", "target": "m1", "input": "Enable"},
        {"output": "OnTrigger", "target": "x", "target_id": "M", "input": "disable"},
        {"output": "OnTrigger", "target": "m1", "input": "SetSkin"}]}"#,
    );
    let mut things = vec![model, relay];
    assert_eq!(retarget_legacy_model_inputs(&mut things), 2);
    let ins: Vec<_> = things[1]
        .io_connections
        .iter()
        .map(|c| c.input_value())
        .collect();
    assert_eq!(
        ins,
        vec![
            Value::from("Show"),
            Value::from("Hide"),
            Value::from("SetSkin")
        ]
    );
}

// Python compares `target_id in ids` with `==`: an int id matches a float
// model id (1 == 1.0), and non-string fields are saved back as authored.
#[test]
fn legacy_model_retarget_compares_held_values() {
    let r = reg();
    let mut c = cx();
    let model = load(
        &r,
        &mut c,
        r#"{"type": "model", "properties": {"name": "m1", "id": 1.0}}"#,
    );
    let relay = load(
        &r,
        &mut c,
        r#"{"type": "logic_relay", "io_connections": [
        {"output": "OnTrigger", "target": null, "target_id": 1, "input": "Enable", "parameter": 5}]}"#,
    );
    let mut things = vec![model, relay];
    assert_eq!(retarget_legacy_model_inputs(&mut things), 1);
    assert_eq!(
        things[1].to_dict().get("io_connections"),
        Some(&j(
            r#"[{"output": "OnTrigger", "target": null, "input": "Show", "parameter": 5, "delay": 0.0, "fire_once": false, "target_id": 1}]"#
        ))
    );
}

// update_all_counters_from_entities
#[test]
fn counters_follow_loaded_names() {
    let r = reg();
    let mut c = cx();
    let names = [
        Value::from("Light_5"),
        Value::from("Light_2"),
        Value::from("Monster_x"),
        Value::from("prop_physics_9"),
        Value::Int(3),
        Value::from("Prop_4\n"),
    ];
    r.update_counters(&mut c.namer, names.iter());
    assert_eq!(c.namer.next_name("Light"), "Light_6");
    assert_eq!(c.namer.next_name("Monster"), "Monster_1");
    assert_eq!(c.namer.next_name("prop_physics"), "prop_physics_1");
    assert_eq!(c.namer.next_name("Prop"), "Prop_5");
}

// A class a game declares while Fio runs, with an inherited map_type,
// resolves by it.
#[test]
fn a_declared_class_resolves() {
    let mut r = reg();
    let mut d = Map::new();
    d.insert("glow", 1.into());
    r.register(EntityClass::declarative("Glowing", "LogicState", None, d))
        .unwrap();
    assert_eq!(r.resolve_token("logicstate").unwrap().name(), "LogicState");
}

/// Goal and Receptacle are Fio's own, in the menu under "Gameplay", and
/// count what their inputs say until a map says otherwise.
#[test]
fn goals_and_receptacles_are_core_entities() {
    let (r, mut c) = (reg(), cx());
    let goal = r.construct("Goal", None, None, &mut c).unwrap();
    assert_eq!(goal.type_token(), Some("goal"));
    for (key, value) in [("counts", "inputs"), ("target", "10"), ("achievement", "")] {
        assert_eq!(goal.properties.get(key), Some(&Value::from(value)), "{key}");
    }
    let receptacle = r.construct("Receptacle", None, None, &mut c).unwrap();
    assert_eq!(receptacle.type_token(), Some("receptacle"));
    assert_eq!(
        receptacle.properties.get("reach"),
        Some(&Value::Float(140.0))
    );
    let placed = r.categories();
    let gameplay = placed.iter().find(|(name, _)| name == "Gameplay").unwrap();
    assert!(
        ["Goal", "Receptacle"]
            .iter()
            .all(|n| gameplay.1.iter().any(|g| g == n)),
        "{gameplay:?}"
    );
    let bw = r.construct("BigWorld", None, None, &mut c).unwrap();
    let sprite = bw
        .properties
        .get("sprite_path")
        .and_then(Value::as_str)
        .unwrap();
    for file in [sprite, goals::GOAL_SPRITE, goals::RECEPTACLE_SPRITE] {
        assert!(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../..")
                .join(file)
                .is_file(),
            "{file}"
        );
    }
}

/// A map of Python Fio's Tidy plugin: its goals count what is put away, its
/// Props have a category, and its files are where they lie now. Once it is
/// converted it stays as it is.
#[test]
fn a_tidy_map_is_converted() {
    let (r, mut c) = (reg(), cx());
    let mut load = |text: &str| r.from_dict(&j(text), &mut c).unwrap().unwrap().to_dict();
    let word = |v: &Value, key: &str| {
        v.get("properties")
            .unwrap()
            .get(key)
            .and_then(Value::as_str)
            .map(str::to_string)
    };
    let goal = load(
        r#"{"type": "tidygoal", "pos": [0, 0, 0], "properties": {"type": "tidygoal", "name": "g", "id": "a", "category": "book"}}"#,
    );
    assert_eq!(goal.get("type"), Some(&Value::from("goal")));
    for (key, value) in [
        ("type", "goal"),
        ("counts", "put_away"),
        ("target", "all"),
        ("category", "book"),
        ("label", "Tidied"),
    ] {
        assert_eq!(word(&goal, key).as_deref(), Some(value), "{key}");
    }
    assert_eq!(load(&fio_json::dumps_compact(&goal)), goal);
    let shelf = load(
        r#"{"type": "tidyreceptacle", "pos": [0, 0, 0], "properties": {"type": "tidyreceptacle", "name": "s", "id": "b", "capacity": 3}}"#,
    );
    assert_eq!(shelf.get("type"), Some(&Value::from("receptacle")));
    assert_eq!(
        shelf.get("properties").unwrap().get("capacity"),
        Some(&Value::Int(3))
    );
    let book = load(
        r#"{"type": "prop_physics", "pos": [0, 0, 0], "properties": {"type": "prop_physics", "name": "k", "id": "c",
            "tidy_category": "book", "model_path": "plugins/tidy/assets/book.obj",
            "texture": "C:\\Fio\\plugins\\tidy\\assets\\covers\\cover_12 - Copy.png"},
            "io_connections": [{"output": "OnTidied", "target": "x", "target_id": "", "input": "Toggle", "parameter": "", "delay": 0.0, "fire_once": false}]}"#,
    );
    let props = book.get("properties").unwrap();
    assert!(props.get("tidy_category").is_none());
    assert_eq!(word(&book, "category").as_deref(), Some("book"));
    assert_eq!(
        word(&book, "model_path").as_deref(),
        Some("assets/models/book.obj")
    );
    assert_eq!(
        word(&book, "texture").as_deref(),
        Some("assets/textures/books/cover_12.png")
    );
    let wire = &book.get("io_connections").unwrap().as_array().unwrap()[0];
    assert_eq!(wire.get("output"), Some(&Value::from("OnPutAway")));
}

/// Deathmatch is no part of Fio 4: what it left in a map is of a type nobody
/// knows, and is saved as it was.
#[test]
fn a_deathmatch_record_is_kept_as_it_was() {
    let (r, mut c) = (reg(), cx());
    for kind in ["deathmatchbot", "deathmatchflag", "deathmatchnode"] {
        let rec = j(&format!(
            r#"{{"type": "{kind}", "pos": [1.0, 2.0, 3.0], "properties": {{"name": "x", "id": "i", "links": "a, b",
                "sprite_path": "plugins/deathmatch/sprites/red_flag.png"}}, "io_connections": []}}"#
        ));
        let thing = r.from_dict(&rec, &mut c).unwrap().unwrap();
        assert_eq!(thing.class_name(), "UnresolvedThing");
        assert_eq!(thing.to_dict(), rec, "{kind}");
    }
}
