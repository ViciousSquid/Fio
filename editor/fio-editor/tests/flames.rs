//! "Leaves flames behind" against the Python editor
//! (`diff/python/emit_flames_fixtures.py` -> `tests/diff/fixtures/flames`).

use fio_editor::{default_registry, Editor};
use fio_json::{Map, Value};
use fio_world::ObjectRef;

/// In any key order.
fn same(a: &Map, b: &Map) -> bool {
    let sorted = |m: &Map| {
        let mut v: Vec<String> = m.iter().map(|(k, v)| format!("{k}={}", fio_json::dumps_compact(v))).collect();
        v.sort();
        v
    };
    sorted(a) == sorted(b)
}

#[test]
fn an_explosion_is_given_the_spawner_python_gives_it() {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/diff/fixtures/flames/cases.json");
    let fx = fio_json::parse_bytes(&std::fs::read(p).unwrap()).unwrap();
    for (name, case) in fx.as_object().unwrap().iter() {
        let mut ed = Editor::new_map(default_registry(None), fio_entities::EntityContext::deterministic()).unwrap();
        let recs: Vec<Map> = case.get("things").unwrap().as_array().unwrap().iter().map(|t| t.as_object().unwrap().clone()).collect();
        let made = ed.add_records("test", &[], &recs);
        let ObjectRef::Thing(h) = made[0] else { panic!() };
        let n = ed.world.things.len();
        assert_eq!(ed.leave_flames(h).unwrap(), case.get("said").unwrap().as_str().unwrap(), "{name}");
        assert_eq!(ed.world.things.len(), n + 1);

        let mut got = ed.world.thing_record(n);
        let mut props = got.remove("properties").unwrap().as_object().unwrap().clone();
        let id = props.remove("id").unwrap();
        let mut want = case.get("spawner").unwrap().as_object().unwrap().clone();
        let wp = want.remove("properties").unwrap();
        assert!(same(&props, wp.as_object().unwrap()), "{name}:\n{props:?}\n{wp:?}");
        assert!(same(&got, &want), "{name}:\n{got:?}\n{want:?}");

        let wires = ed.connections_of(ObjectRef::Thing(h));
        let want = case.get("connections").unwrap().as_array().unwrap();
        assert_eq!(wires.len(), want.len());
        for (g, w) in wires.iter().zip(want) {
            let mut g = g.as_object().unwrap().clone();
            let to = g.get("target_id") == Some(&id);
            g.insert("target_id", Value::Bool(to));
            assert!(same(&g, w.as_object().unwrap()), "{name}:\n{g:?}\n{w:?}");
        }

        // Asked again: the one there is; another fire; then all of it gone.
        assert_eq!(ed.leave_flames(h).unwrap(), "");
        assert!(ed.set_flames(h, "assets/textures/effects/fire03.gif"));
        assert!(ed.clear_flames(h));
        assert_eq!((ed.world.things.len(), ed.connections_of(ObjectRef::Thing(h)).len()), (n, 0));
        assert!(ed.undo() && ed.fire_spawner(h).is_some());
        assert!(ed.undo() && ed.undo());
        assert_eq!((ed.world.things.len(), ed.connections_of(ObjectRef::Thing(h)).len()), (n, 0));
    }
}
