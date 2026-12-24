//! What comes into a streamed world during Play and what leaves it, against
//! Python's `BigWorldSession.sync_world`
//! (`diff/python/emit_streaming_spawn_fixtures.py`): each thing's
//! switches and tier and each brush's `hidden` after every step.

use fio_diff::workspace_root;
use fio_json::{Map, Value};
use fio_sim::streaming::Streaming;
use fio_sim::writes::WriteLog;
use fio_world::spatial::NO_TIER;
use fio_world::World;

#[test]
fn things_that_come_and_go_are_filed_as_python_files_them() {
    let path = workspace_root().join("tests/diff/fixtures/streaming/spawned.json");
    let doc = fio_json::parse_bytes(&std::fs::read(path).unwrap()).unwrap();
    let list = |v: &Value, k: &str| -> Vec<Value> {
        v.get(k)
            .and_then(Value::as_array)
            .map(|l| l.to_vec())
            .unwrap_or_default()
    };
    let mut world = World::from_level(&doc).unwrap();
    let mut log = WriteLog::default();
    let solver = fio_geometry::brush::GeoCache::default();
    let mut at = [0.0; 3];
    let mut s = Streaming::start(&mut world, &solver, &[at]).unwrap();
    let row = |w: &World, id: &str| (0..w.things.len()).find(|&r| &*w.things.ids[r] == id);
    let steps = list(&doc, "steps");
    for (n, step) in steps.iter().enumerate() {
        log.flush(&mut world);
        if n > 0 {
            for (id, to) in step
                .get("move")
                .and_then(Value::as_object)
                .into_iter()
                .flat_map(Map::iter)
            {
                let to = to.as_array().unwrap();
                let h = world.things.handle(row(&world, id).unwrap());
                let mut put = world.things.pos[0];
                (put.x, put.y, put.z) = (to[0].as_f64().unwrap(), 0.0, to[1].as_f64().unwrap());
                world.set_thing_pos(h, put);
            }
            for id in list(step, "remove") {
                let h = world
                    .things
                    .handle(row(&world, id.as_str().unwrap()).unwrap());
                world.remove_thing(h);
            }
            for rec in list(step, "add") {
                world.add_thing_record(rec.as_object().unwrap());
            }
            if let Some(p) = step.get("player").and_then(Value::as_array) {
                at = [p[0].as_f64().unwrap(), 0.0, p[1].as_f64().unwrap()];
            }
            let (added, removed) = (list(step, "add").len(), list(step, "remove").len());
            let switched = s.tick(&mut world, &mut log, &[at]);
            assert!(switched || added + removed == 0, "step {n}");
            log.flush(&mut world);
        }
        let want = step.get("keys").and_then(Value::as_object).unwrap();
        assert_eq!(world.things.len(), want.len() + 1, "step {n}");
        for (id, keys) in want.iter() {
            let (t, r) = (&world.things, row(&world, id).unwrap());
            let on = |key: &str| keys.get(key).is_some_and(Value::truthy);
            assert_eq!(
                (t.hidden(r), t.disabled(r)),
                (on("hidden"), on("disabled")),
                "step {n}: {id}"
            );
            assert_eq!(!t.is_parked(r), on("bw_active"), "step {n}: {id}");
            let tier = (t.tier[r] != NO_TIER).then(|| Value::Int(t.tier[r].into()));
            assert_eq!(tier.as_ref(), keys.get("_sim_tier"), "step {n}: {id}");
            // What Python keeps for when it is brought back is its record.
            for (key, kept) in [
                ("hidden", "_bw_parked_hidden"),
                ("disabled", "_bw_parked_disabled"),
            ] {
                if let Some(was) = keys.get(kept) {
                    let own = t.props[r].get(key).is_some_and(Value::truthy);
                    assert_eq!(own, was.truthy(), "step {n}: {id} {key}");
                }
            }
        }
        let hidden: Vec<Value> = (0..world.brushes.len())
            .map(|r| Value::Bool(world.brushes.hidden(r)))
            .collect();
        assert_eq!(hidden, list(step, "brushes"), "step {n}");
    }
}
