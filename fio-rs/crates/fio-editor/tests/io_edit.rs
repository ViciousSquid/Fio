//! The property editor's I/O tab as editor commands
//! (`editor/io_editor_widget.py`): `perform -> undo -> verify -> redo ->
//! verify`, and the identity rules (`IOConnectionDialog._resolve_target`,
//! `_ensure_entity_named`, `_ensure_entity_id`).

use fio_editor::{default_registry, Command, Editor, Outcome};
use fio_entities::EntityContext;
use fio_json::Value;
use fio_world::ObjectRef;

fn editor(doc: &str) -> Editor {
    let doc = fio_json::parse(doc).unwrap();
    Editor::load_doc(&doc, default_registry(None), EntityContext::deterministic(), || "2026-01-01T00:00:00".into())
        .unwrap()
}

/// A trigger brush with one connection, a plain brush, an unnamed door, a
/// light and a relay.
fn base() -> Editor {
    editor(
        r#"{"brushes": [{"id": "pad", "name": "pad", "pos": [0.0, 0.0, 0.0], "size": [64.0, 64.0, 64.0], "is_trigger": true,
                         "io_connections": [{"output": "OnTrigger", "target": "lamp", "input": "Toggle", "parameter": "", "delay": 0.0, "fire_once": false, "target_id": "lamp-id"}]},
                        {"id": "wall", "name": "wall", "pos": [100.0, 0.0, 0.0], "size": [64.0, 64.0, 64.0]},
                        {"id": "gate-id", "pos": [200.0, 0.0, 0.0], "size": [64.0, 64.0, 64.0], "is_door": true}],
            "things": [{"type": "light", "pos": [0, 100, 0], "properties": {"name": "lamp", "id": "lamp-id", "intensity": 1.0}},
                       {"type": "logic_relay", "pos": [0, 0, 50], "properties": {"name": "", "id": "relay-id"}}]}"#,
    )
}

fn level(ed: &Editor) -> String {
    fio_json::dumps_compact(&ed.level_data())
}

/// `OutputConnection(...).to_dict()`.
fn conn(output: &str, target: &str, input: &str, target_id: &str) -> Value {
    let mut m = fio_json::Map::new();
    m.insert("output", Value::Str(output.into()));
    m.insert("target", Value::Str(target.into()));
    m.insert("input", Value::Str(input.into()));
    m.insert("parameter", Value::Str(String::new()));
    m.insert("delay", Value::Float(0.0));
    m.insert("fire_once", Value::Bool(false));
    if !target_id.is_empty() {
        m.insert("target_id", Value::Str(target_id.into()));
    }
    Value::Object(m)
}

fn thing(ed: &Editor, row: usize) -> ObjectRef {
    ObjectRef::Thing(ed.world.things.handle(row))
}
fn brush(ed: &Editor, row: usize) -> ObjectRef {
    ObjectRef::Brush(ed.world.brushes.handle(row))
}

#[test]
fn adding_to_an_entity_is_one_undoable_step() {
    let mut ed = base();
    let lamp = thing(&ed, 0);
    let before = level(&ed);
    let mut list = ed.connections_of(lamp);
    assert!(list.is_empty());
    list.push(conn("OnTurnOn", "pad", "Disable", "pad"));
    let out = ed.apply(&Command::EditConnections { object: lamp, label: "Add Output".into(), connections: list.clone(), name_target: None });
    assert_eq!(out, Outcome::Changed(Some("Add Output".into())));
    assert_eq!(ed.connections_of(lamp), list);
    let after = level(&ed);
    assert!(after.contains(r#""io_connections":[{"output":"OnTurnOn","target":"pad","input":"Disable","parameter":"","delay":0.0,"fire_once":false,"target_id":"pad"}]"#), "{after}");
    assert_eq!(ed.history.undo_label(), Some("Add Output"));
    assert!(ed.undo());
    assert_eq!(level(&ed), before);
    assert!(ed.redo());
    assert_eq!(level(&ed), after);
}

#[test]
fn a_brush_list_is_its_last_key_and_goes_when_empty() {
    let mut ed = base();
    let pad = brush(&ed, 0);
    let before = level(&ed);
    // Edit: the row replaced in place.
    let edited = vec![conn("OnTrigger", "lamp", "TurnOff", "lamp-id")];
    assert!(ed.edit_connections(pad, "Edit Output", edited.clone(), None));
    assert_eq!(ed.connections_of(pad), edited);
    let rec = ed.world.brushes.record(ed.world.brushes.handle(0)).unwrap();
    assert_eq!(rec.keys().last().map(|k| k.as_str()), Some("io_connections"));
    // Remove the last one: no `io_connections` at all (Python writes it
    // only when non-empty).
    assert!(ed.edit_connections(pad, "Remove Output", Vec::new(), None));
    let rec = ed.world.brushes.record(ed.world.brushes.handle(0)).unwrap();
    assert!(!rec.contains_key("io_connections"));
    assert!(ed.connections_of(pad).is_empty());
    // A plain brush gets its first one as its last key.
    let wall = brush(&ed, 1);
    assert!(ed.edit_connections(wall, "Add Output", vec![conn("OnTrigger", "lamp", "Toggle", "lamp-id")], None));
    let rec = ed.world.brushes.record(ed.world.brushes.handle(1)).unwrap();
    assert_eq!(rec.keys().last().map(|k| k.as_str()), Some("io_connections"));
    // Three steps back is where it started.
    assert!(ed.undo() && ed.undo() && ed.undo());
    assert_eq!(level(&ed), before);
}

#[test]
fn copy_appends_an_equal_connection() {
    let mut ed = base();
    let pad = brush(&ed, 0);
    let mut list = ed.connections_of(pad);
    list.push(list[0].clone());
    assert!(ed.edit_connections(pad, "Copy Output", list, None));
    let got = ed.connections_of(pad);
    assert_eq!(got.len(), 2);
    assert_eq!(got[0], got[1]);
}

#[test]
fn the_same_list_takes_no_step() {
    let mut ed = base();
    let pad = brush(&ed, 0);
    let list = ed.connections_of(pad);
    let out = ed.apply(&Command::EditConnections { object: pad, label: "Edit Output".into(), connections: list, name_target: None });
    assert_eq!(out, Outcome::Changed(None));
    assert!(!ed.history.can_undo());
}

#[test]
fn a_picked_unnamed_target_is_named_in_the_same_step() {
    let mut ed = base();
    let pad = brush(&ed, 0);
    let gate = brush(&ed, 2);
    let ObjectRef::Brush(gh) = gate else { unreachable!() };
    assert_eq!(ed.world.brushes.record(gh).unwrap().get("name"), None, "the door is unnamed");
    let before = level(&ed);
    let mut list = ed.connections_of(pad);
    list.push(conn("OnTrigger", "red_door_42", "Open", "gate-id"));
    assert!(ed.edit_connections(pad, "Add Output", list, Some((gate, "red_door_42".into()))));
    assert_eq!(ed.world.brushes.record(gh).unwrap().get("name"), Some(&Value::Str("red_door_42".into())));
    assert_eq!(ed.connections_of(pad)[1].get("target_id"), Some(&Value::Str("gate-id".into())));
    // One step undoes both the name and the connection.
    assert!(ed.undo());
    assert_eq!(level(&ed), before);
}

#[test]
fn a_named_target_keeps_its_name() {
    let mut ed = base();
    let pad = brush(&ed, 0);
    let lamp = thing(&ed, 0);
    let mut list = ed.connections_of(pad);
    list.push(conn("OnTrigger", "lamp", "TurnOn", "lamp-id"));
    assert!(ed.edit_connections(pad, "Add Output", list, Some((lamp, "other".into()))));
    let r = ed.world.things.row(ed.world.things.handle(0)).unwrap();
    assert_eq!(ed.world.things.props[r].get("name"), Some(&Value::Str("lamp".into())));
}

#[test]
fn a_target_without_a_uuid_gets_one_and_the_connection_stores_it() {
    let mut ed = base();
    let pad = brush(&ed, 0);
    let wall = brush(&ed, 1);
    // An old brush without an id (`_ensure_entity_id`'s guarded case).
    // (Nothing takes one away: it goes in without.)
    let ObjectRef::Brush(wh) = wall else { unreachable!() };
    let mut rec = ed.world.remove_brush(wh).unwrap();
    rec.remove("id");
    let wh = ed.world.insert_brush_at(1, rec);
    let wall = ObjectRef::Brush(wh);
    let mut list = ed.connections_of(pad);
    list.push(conn("OnTrigger", "wall", "Hide", ""));
    assert!(ed.edit_connections(pad, "Add Output", list, Some((wall, "wall".into()))));
    let id = ed.world.brushes.record(wh).unwrap().get("id").cloned().expect("an id was assigned");
    assert!(id.truthy());
    let got = ed.connections_of(pad);
    assert_eq!(got[1].get("target_id"), Some(&id), "the connection is identity-addressed");
    assert_eq!(ed.world.lookup_id(id.as_str().unwrap()), Some(wall));
}

#[test]
fn renaming_the_target_keeps_the_connection() {
    // The UUID is what the connection is addressed by: a rename changes
    // only what is shown.
    let mut ed = base();
    let pad = brush(&ed, 0);
    let lamp = ed.world.things.handle(0);
    assert!(ed.set_thing_property(lamp, "name", Value::Str("bulb".into())));
    let got = ed.connections_of(pad);
    assert_eq!(got[0].get("target_id"), Some(&Value::Str("lamp-id".into())));
    assert_eq!(ed.world.lookup_id("lamp-id"), Some(ObjectRef::Thing(lamp)));
}
