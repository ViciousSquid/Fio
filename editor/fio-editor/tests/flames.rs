//! "Leaves flames behind": the fires an explosion is given, a spawner below it
//! that its end sets off.

use fio_editor::{default_registry, Editor};
use fio_json::Map;
use fio_world::ObjectRef;

fn effect(name: &str, kind: &str, more: &str) -> Map {
    let text = format!(
        r#"{{"type":"effect","pos":[10.5,16.0,-3.0],"properties":{{"name":"{name}","effect_type":"{kind}"{more}}},"io_connections":[]}}"#
    );
    fio_json::parse(&text).unwrap().as_object().unwrap().clone()
}

#[test]
fn an_explosion_is_given_a_spawner_of_fires() {
    // The first is asked; the spawner's name keeps clear of the others'.
    let orb = |n: &str| effect(n, "ORB", "");
    for (recs, name, y, delay) in [
        (vec![effect("Blaze", "FIRE", r#","height":60.0,"lifetime":0.8"#)], "Blaze_fires", 2.0, 0.32),
        (vec![effect("Boom", "EXPLOSION", r#","lifetime":1.23"#)], "Boom_fires", 32.0, 0.49),
        (vec![effect("Boom", "EXPLOSION", ""), orb("Boom_fires"), orb("Boom_fires_2")], "Boom_fires_3", 32.0, 0.2),
    ] {
        let mut ed = Editor::new_map(default_registry(None), fio_entities::EntityContext::deterministic()).unwrap();
        let made = ed.add_records("test", &[], &recs);
        let ObjectRef::Thing(h) = made[0] else { panic!() };
        let n = ed.world.things.len();
        let said = format!("Added fire spawner '{name}': 4 fires within 96 u when this explodes");
        assert_eq!(ed.leave_flames(h).unwrap(), said);
        assert_eq!(ed.world.things.len(), n + 1);
        let got = ed.world.thing_record(n);
        assert_eq!(got.get("type").unwrap().as_str(), Some("logic_spawner"));
        assert_eq!(got.get("pos").unwrap().as_vec3(), Some([10.5, y, -3.0]));
        let props = got.get("properties").unwrap().as_object().unwrap();
        assert_eq!(props.get("name").unwrap().as_str(), Some(name));
        assert_eq!(props.get("spawn_count").unwrap().as_i64(), Some(4));
        let fires = props.get("spawn_properties").unwrap();
        assert_eq!(fires.get("effect_type").unwrap().as_str(), Some("FIRE"));

        // Two fifths into it, once it is seen.
        let wires = ed.connections_of(ObjectRef::Thing(h));
        assert_eq!(wires.len(), 1);
        let wire = |k: &str| wires[0].get(k).unwrap().clone();
        assert_eq!((wire("output").as_str(), wire("input").as_str()), (Some("OnExplode"), Some("Spawn")));
        assert_eq!(Some(&wire("target_id")), props.get("id"));
        assert_eq!(wire("delay").as_f64(), Some(delay));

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
