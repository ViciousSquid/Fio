//! What the console changes of the map in Play (`PlaySession::
//! remove_objects`, `rewire`, `spawn_thing`): nothing of it is left in the
//! session's tables while it runs, and Stop gives the map back.

use std::path::PathBuf;

use fio_json::{parse, Map, Value};
use fio_sim::session::Held;
use fio_sim::writes::StopPolicy;
use fio_sim::PlaySession;
use fio_world::{ObjectRef, World};

fn held() -> Held {
    Held { forward: true, ..Default::default() }
}

fn maps() -> Vec<PathBuf> {
    let dir = fio_diff::workspace_root().join("../maps");
    let mut out: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .filter_map(|e| Some(e.ok()?.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .filter(|p| std::fs::metadata(p).is_ok_and(|m| m.len() < 3_000_000))
        .collect();
    out.sort();
    out
}

fn objects(w: &World) -> Vec<ObjectRef> {
    let brushes = (0..w.brushes.len()).map(|r| ObjectRef::Brush(w.brushes.handle(r)));
    let things = (0..w.things.len()).map(|r| ObjectRef::Thing(w.things.handle(r)));
    brushes.chain(things).collect()
}

/// A small generator: the same order every run.
fn next(seed: &mut u64) -> usize {
    *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    (*seed >> 33) as usize
}

#[test]
fn every_object_can_be_deleted_in_play_and_stop_puts_them_all_back() {
    let mut played = 0;
    for path in maps() {
        let Ok(mut w) = fio_diff::load_world(&path) else { continue };
        let before = w.to_level();
        let Some(mut s) = PlaySession::start(&mut w) else { continue };
        played += 1;
        let mut seed = 7;
        for _ in 0..5 {
            s.tick(&mut w, held());
        }
        // In 24 goes, in no order.
        let mut left = objects(&w);
        let go = left.len().div_ceil(24);
        while !left.is_empty() {
            let mut some = Vec::new();
            for _ in 0..go.min(left.len()) {
                some.push(left.swap_remove(next(&mut seed) % left.len()));
            }
            let there = some.iter().filter(|o| match **o {
                ObjectRef::Brush(h) => w.brushes.row(h).is_some(),
                ObjectRef::Thing(h) => w.things.row(h).is_some(),
            });
            let there = there.count();
            assert_eq!(s.remove_objects(&mut w, &some), there);
            // Gone already: nothing more goes.
            assert_eq!(s.remove_objects(&mut w, &some), 0);
            for _ in 0..4 {
                s.tick(&mut w, held());
                s.place_camera(&w);
            }
        }
        s.stop_with_policy(&mut w, StopPolicy::RestoreAuthored);
        assert!(w.to_level() == before, "{} is not as it was", path.display());
    }
    assert!(played > 10, "{played} maps");
}

const LEVEL: &str = r#"{"brushes": [
  {"id": "b-floor", "name": "floor", "pos": [0,-16,0], "size": [2048,32,2048], "textures": {}},
  {"id": "b-door", "name": "door", "pos": [300,64,0], "size": [64,128,16], "textures": {}, "is_door": true,
   "io_connections": [{"output": "OnOpen", "target": "counter", "target_id": "t-counter", "input": "Increment", "parameter": "", "delay": 0.0, "fire_once": false}]},
  {"id": "b-shelf", "name": "shelf", "pos": [-300,100,0], "size": [128,16,128], "textures": {}}],
 "things": [
  {"type": "PlayerStart", "pos": [0,40,0], "properties": {"id": "t-start", "name": "start"}},
  {"type": "LogicRelay", "pos": [0,40,0], "properties": {"id": "t-relay", "name": "relay"}, "io_connections": [
    {"output": "OnTrigger", "target": "door", "target_id": "b-door", "input": "Open", "parameter": "", "delay": 0.0, "fire_once": true}]},
  {"type": "LogicCounter", "pos": [0,40,0], "properties": {"id": "t-counter", "name": "counter"}, "io_connections": []}]}"#;

fn by_id(w: &World, id: &str) -> Option<ObjectRef> {
    if let Some(r) = w.brushes.ids.iter().position(|i| &**i == id) {
        return Some(ObjectRef::Brush(w.brushes.handle(r)));
    }
    let r = w.things.ids.iter().position(|i| &**i == id)?;
    Some(ObjectRef::Thing(w.things.handle(r)))
}

fn wire(output: &str, name: &str, id: &str, input: &str) -> Value {
    let mut c = Map::new();
    for (k, v) in [("output", output), ("target", name), ("target_id", id), ("input", input), ("parameter", "")] {
        c.insert(k, Value::Str(v.into()));
    }
    c.insert("delay", Value::Float(0.0));
    c.insert("fire_once", Value::Bool(true));
    Value::Object(c)
}

fn fire(s: &mut PlaySession, w: &mut World, id: &str, input: &str) {
    s.fire_input_to(w, "", id, input, "");
    for _ in 0..4 {
        s.tick(w, Held::default());
    }
}

fn door_opens(s: &PlaySession) -> bool {
    s.gameplay.state.movers.doors.iter().any(|d| d.code != fio_sim::movers::CLOSED)
}

#[test]
fn wires_made_and_cut_in_play_fire_or_do_not_and_go_back_at_stop() {
    let mut w = fio_diff::load_world_doc(&parse(LEVEL).unwrap()).unwrap();
    let before = w.to_level();
    let mut s = PlaySession::start(&mut w).unwrap();
    let relay = by_id(&w, "t-relay").unwrap();
    // Cut: the relay opens nothing. Tied again: it does.
    let io = w.things.io[w.things.len() - 2].clone();
    s.rewire(&mut w, relay, Vec::new());
    fire(&mut s, &mut w, "t-relay", "Trigger");
    assert!(!door_opens(&s));
    s.rewire(&mut w, relay, io.clone());
    fire(&mut s, &mut w, "t-relay", "Trigger");
    assert!(door_opens(&s), "{:?} {:?}", w.things.io, s.gameplay.state.movers.doors);
    // Another wire beside it: the one that has fired, once only, has.
    fire(&mut s, &mut w, "b-door", "Close");
    for _ in 0..600 {
        s.tick(&mut w, Held::default());
    }
    assert!(!door_opens(&s));
    let mut two = io;
    two.push(wire("OnTrigger", "counter", "t-counter", "Increment"));
    s.rewire(&mut w, relay, two);
    fire(&mut s, &mut w, "t-relay", "Trigger");
    assert!(!door_opens(&s), "a wire that fires once fired twice");
    // A brush's, too.
    let door = by_id(&w, "b-door").unwrap();
    s.rewire(&mut w, door, Vec::new());
    // A deleted entity's wires as the map has them, not as rewired.
    assert_eq!(s.remove_objects(&mut w, &[relay]), 1);
    assert!(by_id(&w, "t-relay").is_none());
    s.stop_with_policy(&mut w, StopPolicy::RestoreAuthored);
    assert!(w.to_level() == before, "{:?}", w.to_level());
}

#[test]
fn a_kept_play_says_what_was_deleted_and_made() {
    let mut w = fio_diff::load_world_doc(&parse(LEVEL).unwrap()).unwrap();
    let before = w.to_level();
    let mut s = PlaySession::start(&mut w).unwrap();
    let shelf = by_id(&w, "b-shelf").unwrap();
    let mut props = Map::new();
    props.insert("name", Value::Str("lamp".into()));
    let lamp = s.spawn_thing(&mut w, "Light", [1.0, 2.0, 3.0], props).unwrap();
    let id = w.things.ids[w.things.row(lamp).unwrap()].to_string();
    let other = s.spawn_thing(&mut w, "Light", [1.0, 2.0, 3.0], Map::new()).unwrap();
    s.remove_objects(&mut w, &[shelf, ObjectRef::Thing(other)]);
    let (_, kept) = s.stop_keeping(&mut w, StopPolicy::KeepPlayChanges);
    assert!(w.to_level() == before);
    assert_eq!(kept.removed, [by_id(&w, "b-shelf").unwrap()]);
    let [made] = &kept.made[..] else { panic!("{:?}", kept.made) };
    let props = made.get("properties").and_then(Value::as_object).unwrap();
    assert_eq!(props.get("id").and_then(Value::as_str), Some(id.as_str()));
    assert_eq!(props.get("name").and_then(Value::as_str), Some("lamp"));
}
