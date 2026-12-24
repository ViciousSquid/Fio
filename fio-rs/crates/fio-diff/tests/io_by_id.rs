//! I/O connections are addressed by the target's UUID (`target_id`); the
//! authored `target` name is only a fallback. Renaming a target must not
//! break its connections, and a different object that now carries the old
//! name must not receive them (`io_system.py` dispatch: entity id, group id,
//! entity name, group name).

use fio_diff::{load_world_doc, workspace_root};
use fio_json::{Map, Value};
use fio_sim::{Held, PlaySession};
use fio_world::{ObjectRef, World};

fn s(v: &str) -> Value {
    Value::Str(v.into())
}

fn obj(pairs: &[(&str, Value)]) -> Value {
    let mut m = Map::new();
    for (k, v) in pairs {
        m.insert(*k, v.clone());
    }
    Value::Object(m)
}

fn conn(output: &str, target: &str, target_id: &str, input: &str) -> Value {
    let mut pairs = vec![
        ("output", s(output)),
        ("target", s(target)),
        ("input", s(input)),
        ("parameter", s("")),
        ("delay", Value::Float(0.0)),
        ("fire_once", Value::Bool(false)),
    ];
    if !target_id.is_empty() {
        pairs.push(("target_id", s(target_id)));
    }
    obj(&pairs)
}

fn thing(kind: &str, name: &str, id: &str, conns: Vec<Value>) -> Value {
    // A thing record carries its outputs beside `properties`.
    obj(&[
        ("type", s(kind)),
        (
            "pos",
            Value::Array(vec![Value::Int(300), Value::Int(160), Value::Int(-400)]),
        ),
        (
            "properties",
            obj(&[("type", s(kind)), ("name", s(name)), ("id", s(id))]),
        ),
        ("io_connections", Value::Array(conns)),
    ])
}

fn monster_test() -> Value {
    let path = workspace_root().join("../maps/MonsterTest.json");
    fio_json::parse_bytes(&std::fs::read(path).unwrap()).unwrap()
}

fn with_things(extra: Vec<Value>) -> Value {
    let mut doc = monster_test();
    if let Value::Object(m) = &mut doc {
        if let Some(Value::Array(things)) = m.get_mut("things") {
            things.extend(extra);
        }
    }
    doc
}

fn props<'a>(w: &'a World, id: &str) -> &'a Map {
    match w.lookup_id(id) {
        Some(ObjectRef::Thing(h)) => &w.things.props[w.things.row(h).unwrap()],
        other => panic!("{id}: {other:?}"),
    }
}

fn disabled(w: &World, id: &str) -> bool {
    props(w, id).get("disabled").is_some_and(Value::truthy)
}

/// Load `doc`, start Play, trigger the relay named `source`, run a few ticks.
fn fire(doc: &Value, source: &str) -> World {
    let mut w = load_world_doc(doc).unwrap();
    let mut play = PlaySession::start(&mut w).expect("MonsterTest has a PlayerStart");
    play.fire_input(&mut w, source, "Trigger", "");
    for _ in 0..3 {
        play.tick(&mut w, Held::default());
    }
    w
}

#[test]
fn a_renamed_target_still_receives_its_connection() {
    // The connection was authored when the target was called "door_relay";
    // it has since been renamed. A decoy now carries the old name.
    let doc = with_things(vec![
        thing(
            "logic_relay",
            "button",
            "11111111-0000-4000-8000-000000000001",
            vec![conn(
                "OnTrigger",
                "door_relay",
                "11111111-0000-4000-8000-000000000002",
                "Disable",
            )],
        ),
        thing(
            "logic_relay",
            "vault_relay",
            "11111111-0000-4000-8000-000000000002",
            vec![],
        ),
        thing(
            "logic_relay",
            "door_relay",
            "11111111-0000-4000-8000-000000000003",
            vec![],
        ),
    ]);
    let w = fire(&doc, "button");
    assert!(
        disabled(&w, "11111111-0000-4000-8000-000000000002"),
        "the renamed target, found by its UUID"
    );
    assert!(
        !disabled(&w, "11111111-0000-4000-8000-000000000003"),
        "the decoy holding the old name is left alone"
    );
}

#[test]
fn a_connection_without_an_id_falls_back_to_the_name() {
    let doc = with_things(vec![
        thing(
            "logic_relay",
            "button",
            "22222222-0000-4000-8000-000000000001",
            vec![conn("OnTrigger", "door_relay", "", "Disable")],
        ),
        thing(
            "logic_relay",
            "door_relay",
            "22222222-0000-4000-8000-000000000002",
            vec![],
        ),
    ]);
    let w = fire(&doc, "button");
    assert!(disabled(&w, "22222222-0000-4000-8000-000000000002"));
}

#[test]
fn a_dangling_id_falls_back_to_the_name() {
    // The target's id no longer exists (e.g. the object was deleted and
    // re-made); Python then resolves by name.
    let doc = with_things(vec![
        thing(
            "logic_relay",
            "button",
            "33333333-0000-4000-8000-000000000001",
            vec![conn(
                "OnTrigger",
                "door_relay",
                "33333333-0000-4000-8000-00000000dead",
                "Disable",
            )],
        ),
        thing(
            "logic_relay",
            "door_relay",
            "33333333-0000-4000-8000-000000000002",
            vec![],
        ),
    ]);
    let w = fire(&doc, "button");
    assert!(disabled(&w, "33333333-0000-4000-8000-000000000002"));
}

#[test]
fn connections_into_a_legacy_model_are_re_aimed_by_its_id_at_load() {
    // `retarget_legacy_model_inputs`: an old Model's Enable/Disable become a
    // Prop's Show/Hide, matched by the model's UUID even though the
    // connection's name is stale.
    let model = "44444444-0000-4000-8000-000000000002";
    let mut doc = with_things(vec![
        thing(
            "logic_relay",
            "button",
            "44444444-0000-4000-8000-000000000001",
            vec![
                conn("OnTrigger", "old_name", model, "Enable"),
                conn("OnTrigger", "old_name", "", "Disable"),
            ],
        ),
        obj(&[
            ("type", s("model")),
            (
                "pos",
                Value::Array(vec![Value::Int(0), Value::Int(0), Value::Int(0)]),
            ),
            (
                "properties",
                obj(&[("name", s("statue")), ("id", s(model))]),
            ),
        ]),
    ]);
    // A brush's outputs are re-aimed too.
    if let Value::Object(m) = &mut doc {
        if let Some(Value::Array(brushes)) = m.get_mut("brushes") {
            if let Value::Object(b) = &mut brushes[0] {
                b.insert(
                    "io_connections",
                    Value::Array(vec![conn("OnPressed", "statue", model, "disable")]),
                );
            }
        }
    }
    let w = load_world_doc(&doc).unwrap();
    let level = w.to_level();
    let things = level.get("things").and_then(Value::as_array).unwrap();
    let button = things
        .iter()
        .find(|t| t.get("properties").and_then(|p| p.get("name")) == Some(&s("button")))
        .unwrap();
    let conns = button
        .get("io_connections")
        .and_then(Value::as_array)
        .unwrap();
    let inputs: Vec<_> = conns
        .iter()
        .map(|c| c.get("input").cloned().unwrap())
        .collect();
    // By id: re-aimed. By the stale name "old_name": no model has it, so kept.
    assert_eq!(inputs, vec![s("Show"), s("Disable")]);
    let brush = &level.get("brushes").and_then(Value::as_array).unwrap()[0];
    let bc = brush
        .get("io_connections")
        .and_then(Value::as_array)
        .unwrap();
    assert_eq!(bc[0].get("input"), Some(&s("Hide")));
}

#[test]
fn respawn_without_a_parameter_restores_the_health_recorded_by_uuid() {
    // `monster_spawn_health[id]`, captured at Play start.
    let mut doc = monster_test();
    let mut name = String::new();
    if let Value::Object(m) = &mut doc {
        if let Some(Value::Array(things)) = m.get_mut("things") {
            for t in things.iter_mut() {
                let Value::Object(t) = t else { continue };
                if t.get("type") == Some(&s("monster")) {
                    if let Some(Value::Object(p)) = t.get_mut("properties") {
                        p.insert("health", Value::Int(73));
                        name = p.get("name").and_then(Value::as_str).unwrap().to_string();
                    }
                }
            }
        }
    }
    let mut w = load_world_doc(&doc).unwrap();
    let mut play = PlaySession::start(&mut w).unwrap();
    let health = |w: &World| {
        let r = (0..w.things.len())
            .find(|&r| &*w.things.kind[r] == "monster")
            .unwrap();
        w.things.props[r].get("health").cloned()
    };
    play.fire_input(&mut w, &name, "SetHealth", "5");
    assert_eq!(health(&w), Some(Value::Int(5)));
    play.fire_input(&mut w, &name, "Respawn", "");
    assert_eq!(health(&w), Some(Value::Int(73)));
    play.fire_input(&mut w, &name, "Respawn", "40");
    assert_eq!(health(&w), Some(Value::Int(40)));
}

#[test]
fn ent_fire_reaches_only_the_object_whose_uuid_it_carries() {
    // Two lights named alike; the console finds one and fires by its id.
    let light = |id: &str| {
        obj(&[
            ("type", s("light")),
            (
                "pos",
                Value::Array(vec![Value::Int(0), Value::Int(64), Value::Int(0)]),
            ),
            ("properties", obj(&[("name", s("twin")), ("id", s(id))])),
        ])
    };
    let doc = with_things(vec![light("aaaa-1"), light("bbbb-2")]);
    let mut w = load_world_doc(&doc).unwrap();
    let mut play = PlaySession::start(&mut w).unwrap();
    let hidden = |w: &World, id: &str| {
        let r = (0..w.things.len())
            .find(|&r| &*w.things.ids[r] == id)
            .unwrap();
        w.things.hidden(r)
    };
    play.fire_input_to(&mut w, "twin", "bbbb-2", "Hide", "");
    assert!(hidden(&w, "bbbb-2"));
    assert!(!hidden(&w, "aaaa-1"), "the other 'twin' was hidden too");
}
