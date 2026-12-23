//! Faults found by the 4.0 review (REVIEW.md), each shown by a test that
//! failed before it was mended.

use fio_json::Map;
use fio_sim::input::TickInput;
use fio_sim::session::PlaySession;
use fio_world::{Handle, ObjectRef, World};

fn world(things: &str) -> World {
    let doc = format!(
        r#"{{"version":5,"brushes":[{{"id":"floor","name":"floor","pos":[0,-32,0],"size":[4096,64,4096]}}],"things":[{things}]}}"#
    );
    World::from_level(&fio_json::parse(&doc).unwrap()).unwrap()
}

fn named(w: &World, name: &str) -> Handle {
    let row = (0..w.things.len())
        .find(|&r| w.things.props[r].get("name").and_then(|v| v.as_str()) == Some(name))
        .unwrap_or_else(|| panic!("no '{name}'"));
    w.things.handle(row)
}

fn ticks(s: &mut PlaySession, w: &mut World, n: usize) {
    for _ in 0..n {
        s.step(w, &TickInput::default());
        s.step_monster_ai(w);
    }
}

const START: &str = r#"{"type":"playerstart","pos":[0,40,0],"properties":{"name":"Start","id":"s","primary":true}}"#;
const LAMP: &str = r#"{"type":"light","pos":[0,200,0],"properties":{"name":"lamp","id":"l"}}"#;

/// A monster made while Play runs is one of the monsters from then on, also
/// when another thing left the world since the monsters were last counted
/// (so that there are as many things as before).
#[test]
fn a_monster_spawned_as_another_thing_leaves_is_a_monster() {
    for with_removal in [false, true] {
        let mut w = world(&format!("{START},{LAMP}"));
        let mut s = PlaySession::start(&mut w).unwrap();
        s.players.vitals.god_mode = true;
        ticks(&mut s, &mut w, 4);
        if with_removal {
            let lamp = named(&w, "lamp");
            assert_eq!(s.remove_objects(&mut w, &[ObjectRef::Thing(lamp)]), 1);
        }
        let m = s.spawn_thing(&mut w, "Monster", [300.0, 64.0, 0.0], Map::new()).unwrap();
        ticks(&mut s, &mut w, 4);
        assert!(
            s.monsters.handles().contains(&m),
            "the spawned monster is not among the monsters (a thing removed first: {with_removal})"
        );
    }
}

