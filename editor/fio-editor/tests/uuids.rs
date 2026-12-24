//! Every object has a UUID of its own, from when it is made, for good.

use fio_editor::{default_registry, Command, Editor};
use fio_json::{Map, Value};
use fio_world::ObjectRef;
use std::collections::HashSet;

const MAP: &str = r#"{"brushes": [
    {"id": "a1b2c3d4-0000-4000-8000-000000000001", "name": "wall", "pos": [0, 0, 0], "size": [64, 64, 64],
     "io_connections": [{"output": "OnUse", "target_id": "a1b2c3d4-0000-4000-8000-000000000002", "target": "lamp", "input": "Toggle"}]}],
    "things": [{"type": "light", "pos": [0, 100, 0], "properties": {"name": "lamp", "id": "a1b2c3d4-0000-4000-8000-000000000002"}}]}"#;

fn id_of(ed: &Editor, o: ObjectRef) -> String {
    match o {
        ObjectRef::Brush(h) => ed.world.brushes.record(h).unwrap().get("id").unwrap().as_str().unwrap().into(),
        ObjectRef::Thing(h) => ed.world.things.props[ed.world.things.row(h).unwrap()].get("id").unwrap().as_str().unwrap().into(),
    }
}

fn all(ed: &Editor) -> Vec<String> {
    let w = &ed.world;
    let brushes = (0..w.brushes.len()).map(|r| ObjectRef::Brush(w.brushes.handle(r)));
    let ids: Vec<String> = brushes.chain((0..w.things.len()).map(|r| ObjectRef::Thing(w.things.handle(r)))).map(|o| id_of(ed, o)).collect();
    assert_eq!(ids.iter().collect::<HashSet<_>>().len(), ids.len(), "shared: {ids:?}");
    assert!(ids.iter().all(|i| fio_logic::values::is_uuid(i)), "{ids:?}");
    ids
}

#[test]
fn an_object_keeps_its_uuid_and_a_copy_has_its_own() {
    let doc = fio_json::parse_bytes(MAP.as_bytes()).unwrap();
    let cx = fio_entities::EntityContext::new(Box::new(fio_entities::RandomIds::new()));
    let mut ed = Editor::load_doc(&doc, default_registry(None), cx, || "now".into()).unwrap();
    let (wall, lamp) = (ObjectRef::Brush(ed.world.brushes.handle(0)), ObjectRef::Thing(ed.world.things.handle(0)));
    let was = [id_of(&ed, wall), id_of(&ed, lamp)];
    ed.set_selection([wall, lamp]);
    assert_eq!(ed.clone_selection(None).len(), 2);
    ed.copy_selection();
    ed.paste();
    ed.paste();
    assert_eq!(all(&ed).len(), 8);
    // Whole records added as they are, though the map has them.
    let rec = ed.world.brushes.records[0].clone();
    let thing = ed.world.thing_record(0);
    ed.add_records("Add", &[rec.clone(), rec], &[thing]);
    let ids = all(&ed);
    assert_eq!(ids.len(), 11);
    // No edit changes one: a field, a property, a whole record.
    let (ObjectRef::Brush(b), ObjectRef::Thing(t)) = (wall, lamp) else { unreachable!() };
    let other = || Value::Str("a1b2c3d4-0000-4000-8000-00000000000f".into());
    ed.set_brush_field(b, "id", other());
    ed.set_thing_property(t, "id", other());
    let mut bare: Map = ed.world.brushes.record(b).unwrap().clone();
    bare.remove("id");
    ed.set_brush_record(b, "Swap", bare);
    let mut props = ed.world.things.props[ed.world.things.row(t).unwrap()].clone();
    props.insert("id", other());
    ed.apply(&Command::SetThingProps { thing: t, label: "Swap".into(), props });
    assert_eq!([id_of(&ed, wall), id_of(&ed, lamp)], was);
    // Nor a move, a deletion undone, or everything undone and done again.
    ed.set_selection([wall, lamp]);
    ed.delete_selection();
    ed.undo();
    assert_eq!(all(&ed), ids);
    while ed.undo() {}
    assert_eq!(all(&ed), was);
    while ed.redo() {}
    assert!(ids.iter().filter(|i| !was.contains(i)).all(|i| all(&ed).contains(i)));
    // Saved and opened again.
    let ids = all(&ed);
    let mut doc = ed.level_data();
    assert!(fio_editor::ids::mend(doc.as_object_mut().unwrap()).changed.is_empty());
    let cx = fio_entities::EntityContext::new(Box::new(fio_entities::RandomIds::new()));
    assert_eq!(all(&Editor::load_doc(&doc, default_registry(None), cx, || "now".into()).unwrap()), ids);
}
