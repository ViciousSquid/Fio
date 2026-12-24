//! The sky cycle in Play against Python's (`engine/sky_cycle.py`,
//! `SkyCycleRuntime`), from `tests/diff/fixtures/sky_cycle/runtime.json`
//! (`diff/python/emit_sky_cycle_fixtures.py`): the clock, the published
//! frame and every light the cycle drives, exactly, at sampled ticks.
//!
//! * `conference_room`: the shipped map's own cycle (eight keyframes,
//!   looping, 12 s stages, Classic tints), run by a real `PlaySession`
//!   for 3900 ticks (more than half a loop round).
//! * `synthetic`: a small map (hex colours, per-keyframe seconds, a second
//!   start's `hd_*`, a light no keyframe matches by name but one by
//!   pattern) on the runtime alone, with a preview (`speed`, `seek_stage`)
//!   part way through.

use fio_diff::{load_world, load_world_doc, workspace_root};
use fio_json::{Map, Value};
use fio_sim::session::{pick_start, Held};
use fio_sim::sky_cycle::{Frame, SkyCycleRuntime};
use fio_sim::writes::WriteLog;
use fio_sim::{PlaySession, TICK_DT};
use fio_world::World;

fn fixture() -> Value {
    let path = workspace_root().join("tests/diff/fixtures/sky_cycle/runtime.json");
    fio_json::parse_bytes(&std::fs::read(path).expect("run diff/python/emit_sky_cycle_fixtures.py")).unwrap()
}

fn s(v: &str) -> Value {
    Value::Str(v.to_string())
}

fn floats(c: &[f64]) -> Value {
    Value::Array(c.iter().map(|&x| Value::Float(x)).collect())
}

/// `frame_dict(frame)` of the emitter.
fn frame_value(f: &Frame) -> Value {
    let mut m = Map::new();
    m.insert("sky", s(&f.sky));
    m.insert("next_sky", s(&f.next_sky));
    m.insert("blend", Value::Float(f.blend));
    m.insert("preload", Value::Array(f.preload.iter().map(|p| s(p)).collect()));
    m.insert("exposure_sky", s(&f.exposure_sky));
    m.insert("hd_sky", f.hd_sky.as_ref().map_or(Value::Null, |h| h.to_value()));
    m.insert("stage", Value::Float(f.stage));
    m.insert("clock", Value::Float(f.clock));
    m.insert("label", s(&f.label));
    m.insert("classic_tint", f.classic_tint.map_or(Value::Null, |c| floats(&c)));
    Value::Object(m)
}

/// Numbers compared as numbers (a Python `1.0` and a Rust `1.0` alike,
/// whatever the JSON spelling), everything else structurally.
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Array(x), Value::Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(p, q)| same(p, q)),
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len() && x.iter().all(|(k, v)| y.get(k.as_str()).is_some_and(|w| same(v, w)))
        }
        (Value::Bool(_), _) | (_, Value::Bool(_)) => a == b,
        _ => match (a.as_f64(), b.as_f64()) {
            (Some(x), Some(y)) => x == y,
            _ => a == b,
        },
    }
}

fn light_values(world: &World, names: &[Value]) -> Value {
    Value::Array(
        names
            .iter()
            .map(|n| {
                let n = n.as_str().unwrap();
                let r = (0..world.things.len())
                    .find(|&r| world.things.props[r].get("name").and_then(Value::as_str) == Some(n))
                    .unwrap_or_else(|| panic!("light {n}"));
                let p = &world.things.props[r];
                // The cycle tints a light that follows a picture; its colour is
                // then the picture's (`tests/texture_light.rs` of fio-app).
                let follows = p.get("colour_from_texture").and_then(Value::as_str).is_some_and(|t| !t.is_empty());
                let colour = if follows { Some(&Value::Null) } else { p.get("colour") };
                Value::Array(vec![s(n), colour.cloned().unwrap_or(Value::Null), p.get("intensity").cloned().unwrap_or(Value::Null)])
            })
            .collect(),
    )
}

/// One sample: the clock, the frame and the driven lights, exactly.
fn check(case: &str, sample: &Value, cycle: &SkyCycleRuntime, world: &World, driven: &[Value]) {
    let tick = sample.get("tick").unwrap();
    let clock = sample.get("clock").unwrap().as_f64().unwrap();
    assert_eq!(cycle.clock.to_bits(), clock.to_bits(), "{case} tick {tick:?}: clock {} vs {clock}", cycle.clock);
    let want = sample.get("frame").unwrap();
    let got = frame_value(cycle.frame().expect("a frame"));
    assert!(same(&got, want), "{case} tick {tick:?}: frame\n rust   {got:?}\n python {want:?}");
    let got = light_values(world, driven);
    let mut want = sample.get("lights").unwrap().clone();
    for (w, g) in want.as_array_mut().unwrap().iter_mut().zip(got.as_array().unwrap()) {
        if g.as_array().unwrap()[1] == Value::Null {
            w.as_array_mut().unwrap()[1] = Value::Null;
        }
    }
    assert!(same(&got, &want), "{case} tick {tick:?}: lights\n rust   {got:?}\n python {want:?}");
}

#[test]
fn conference_rooms_cycle_steps_as_python_in_a_play_session() {
    let fx = fixture();
    let case = fx.get("conference_room").unwrap();
    let path = workspace_root().join("maps/conference_room.json");
    let mut world = load_world(&path).unwrap();
    let authored = world.to_level();
    let mut session = PlaySession::start(&mut world).expect("play");
    let driven = case.get("driven").unwrap().as_array().unwrap().clone();
    let samples = case.get("samples").unwrap().as_array().unwrap();
    let mut versions = Vec::new();
    let mut tick = 0;
    for sample in samples {
        let want = sample.get("tick").unwrap().as_f64().unwrap() as u64;
        while tick < want {
            session.tick(&mut world, Held::default());
            tick += 1;
            versions.push(session.sky_cycle.look_version());
        }
        check("conference_room", sample, &session.sky_cycle, &world, &driven);
    }
    assert_eq!(session.sky_cycle.status(), case.get("status").unwrap().as_str().unwrap());
    // The look is republished only when it changed: ten times a second at
    // most, never on the ticks between.
    let changes = versions.windows(2).filter(|w| w[0] != w[1]).count();
    assert!(changes > 100 && changes <= versions.len() / 6 + 1, "{changes} look changes in {} ticks", versions.len());
    // Stop puts every light back as authored.
    session.stop(&mut world);
    assert_eq!(world.to_level(), authored, "Stop gives the authored map back");
}

#[test]
fn a_synthetic_cycle_steps_and_previews_as_python() {
    let fx = fixture();
    let case = fx.get("synthetic").unwrap();
    let mut world = load_world_doc(case.get("map").unwrap()).unwrap();
    let mut log = WriteLog::default();
    let mut cycle = SkyCycleRuntime::default();
    let primary = pick_start(&world).map(|s| s.row);
    assert!(cycle.start(&mut world, &mut log, primary));
    let driven = case.get("driven").unwrap().as_array().unwrap().clone();
    let samples = case.get("samples").unwrap().as_array().unwrap();
    let mut tick = 0;
    for sample in samples {
        let want = sample.get("tick").unwrap().as_f64().unwrap() as u64;
        while tick < want {
            tick += 1;
            if tick == 400 {
                cycle.speed = 3.0;
                cycle.seek_stage(&mut world, &mut log, 1.25);
            }
            cycle.update(&mut world, &mut log, TICK_DT);
        }
        check("synthetic", sample, &cycle, &world, &driven);
    }
    assert_eq!(cycle.status(), case.get("status").unwrap().as_str().unwrap());
    assert!(same(&cycle.snapshot(&world), case.get("snapshot").unwrap()), "snapshot {:?}", cycle.snapshot(&world));
}

#[test]
fn a_map_without_a_cycle_writes_nothing() {
    let path = workspace_root().join("maps/Elevator_Test.json");
    let mut world = load_world(&path).unwrap();
    let mut session = PlaySession::start(&mut world).expect("play");
    assert!(!session.sky_cycle.active());
    for _ in 0..30 {
        session.tick(&mut world, Held::default());
    }
    assert!(session.sky_cycle.frame().is_none());
    assert_eq!(session.sky_cycle.look_version(), 0);
    assert_eq!(session.sky_cycle.status(), "This map has no sky cycle.");
}
