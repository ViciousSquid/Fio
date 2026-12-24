//! What the entities' inputs do and what moves by itself, tick by tick: the
//! scripted fixtures under `tests/diff/fixtures/play_inputs`
//! (`diff/python/emit_play_inputs_fixtures.py`), in which movers carry lights
//! and decals, lights travel along PathNodes, Props Rotate, are collected,
//! brought back, put down and fall in gravity volumes, Effects, Shakes and
//! decals take their inputs, dolly zoom triggers widen the view, bodies land
//! on Props that collide as triangles, Props stop shots and sight, and
//! barrels are hurt by hard knocks.
//!
//! Every value must be the oracle's exactly; the outputs fired in a tick are
//! compared as a set in their order per source (Collect and Respawn run when
//! the phase that delivered them ends, in Python inside their chain). The
//! places and angles that go through `sin` and `cos` are allowed the last
//! bits those differ by from the platform's (`fio_math::det`).

use fio_diff::{input_of, load_world, workspace_root};
use fio_json::{Map, Value};
use fio_sim::PlaySession;
use fio_world::{Handle, World};

/// `WATCH` of the emitter.
const WATCH: [&str; 22] = [
    "rotation",
    "yaw",
    "pitch",
    "roll",
    "hidden",
    "disabled",
    "collect_collected",
    "collect_value",
    "effect_type",
    "preview",
    "width",
    "height",
    "fire_texture",
    "orb_texture",
    "custom_gif",
    "custom_loop",
    "emitter",
    "text",
    "text_colour",
    "font",
    "tint",
    "state",
];

/// How far a number that has been through `sin`, `cos` or `exp` may be from
/// the oracle's, of its own size.
const SLACK: f64 = 1e-12;
/// The same for bodies that tumble: their turns add those bits up.
const TUMBLING: f64 = 1e-7;

fn f(v: f64) -> Value {
    Value::Float(v)
}

fn floats(v: impl IntoIterator<Item = f64>) -> Value {
    Value::Array(v.into_iter().map(f).collect())
}

fn text(s: &str) -> Value {
    Value::Str(s.to_string())
}

fn name_of(world: &World, h: Handle) -> String {
    let p = world.things.row(h).map(|r| &world.things.props[r]);
    p.and_then(|p| p.get("name"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

/// The session's state under the emitter's names.
fn state(s: &PlaySession, world: &World) -> Map {
    let mut out = Map::new();
    let t = &world.things;
    let game = &s.gameplay.state;
    for r in 0..t.len() {
        let h = t.handle(r);
        let name = name_of(world, h);
        out.insert(format!("{name}.pos").as_str(), floats(t.pos[r].to_array()));
        for key in WATCH {
            if let Some(v) = t.props[r].get(key) {
                out.insert(format!("{name}.{key}").as_str(), v.clone());
            }
        }
        if let Some(row) = s.explosions.effects.row(h) {
            out.insert(
                format!("fx.{name}").as_str(),
                Value::Array(vec![
                    Value::Int(row.family as i64),
                    f(row.spawn_time),
                    f(row.phase as f64),
                    f(row.lifetime as f64),
                    Value::Bool(row.active),
                ]),
            );
        }
    }
    for r in game.rotations.items() {
        let m = &r.motion;
        let mut row: Vec<Value> = [
            m.angle,
            m.velocity,
            m.amount,
            m.phase,
            m.turned,
            m.direction,
            m.speed,
        ]
        .map(f)
        .to_vec();
        row.push(Value::Bool(m.running));
        let name = name_of(world, r.handle);
        out.insert(format!("rot.{name}").as_str(), Value::Array(row));
    }
    out.insert("path", Value::Object(game.light_paths.snapshot(world)));
    let p = &s.players.body;
    out.insert(
        "player",
        floats([
            p.pos.x as f64,
            p.pos.y as f64,
            p.pos.z as f64,
            p.angle,
            p.pitch,
        ]),
    );
    out.insert("health", f(s.players.vitals.health));
    let held = s.players.hands.held_thing();
    out.insert(
        "held",
        held.map_or(Value::Null, |h| text(&name_of(world, h))),
    );
    let sorted = |mut names: Vec<String>| {
        names.sort();
        Value::Array(names.into_iter().map(Value::Str).collect())
    };
    let collected = s.pickups.collected().iter().map(|&h| name_of(world, h));
    out.insert("collected", sorted(collected.collect()));
    out.insert("keys", sorted(s.players.keys.iter().cloned().collect()));
    out.insert("dolly", f(s.players.dolly.extra()));
    let marks = s
        .gunfire
        .marks
        .iter()
        .map(|m| floats(m.pos.to_array().map(f64::from)));
    out.insert("marks", Value::Array(marks.collect()));
    let mut hurt = Map::new();
    for &(h, taken) in &s.explosions.damage_taken {
        hurt.insert(name_of(world, h).as_str(), f(taken));
    }
    out.insert("hurt", Value::Object(hurt));
    let shakes = &s.explosions.shake.shakes;
    let shakes = shakes.iter().map(|&(a, b, c)| floats([a, b, c]));
    out.insert("shakes", Value::Array(shakes.collect()));
    out
}

fn agree(a: &Value, b: &Value, slack: f64) -> bool {
    match (a, b) {
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y.iter()).all(|(p, q)| agree(p, q, slack))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(k, v)| y.get(k).is_some_and(|w| agree(v, w, slack)))
        }
        (Value::Int(_) | Value::Float(_), Value::Int(_) | Value::Float(_)) => {
            let (x, y) = (a.as_f64().unwrap(), b.as_f64().unwrap());
            x == y || (x - y).abs() <= slack * x.abs().max(y.abs()).max(1.0)
        }
        _ => a == b,
    }
}

/// Outputs grouped by source, each source's in order.
fn by_source(mut outputs: Vec<Vec<Value>>) -> Vec<Vec<Value>> {
    outputs.sort_by(|a, b| a[0].as_str().cmp(&b[0].as_str()));
    outputs
}

fn set_up(world: &mut World, fixture: &Value) {
    for a in fixture.get("setup").and_then(Value::as_array).unwrap() {
        let a = a.as_array().unwrap();
        let of = |r: usize| world.things.handle(r);
        let h = (0..world.things.len()).map(of);
        let h = h
            .into_iter()
            .find(|&h| name_of(world, h) == a[0].as_str().unwrap());
        let h = h.expect("setup thing");
        let props = world.thing_props_mut(h).unwrap();
        props.insert(a[1].as_str().unwrap(), a[2].clone());
        world.commit_thing(h, fio_world::journal::ALL);
    }
}

/// Rust's own (PARITY.md, "What rests on a brush that moves goes with it"):
/// a body of `stands_on_meshes.json`, and the tick from which it goes with
/// what it came down on, where Python's is left behind.
const RIDES: [(&str, u64); 2] = [
    // Python's falls asleep at a height of 145, and the table on the lift goes
    // on through it to 192 and back.
    ("on_riding", 32),
    // Python's stays where it fell while the table under it turns.
    ("on_wheel", 34),
];

/// Where such a body has to be instead, at the end of tick `t` (`None`: it is
/// there). `before`: its place a tick ago.
fn rides(name: &str, t: u64, got: &Map, want: &Map, before: Option<[f64; 3]>) -> Option<String> {
    let place = |m: &Map, key: String| m.get(&*key).and_then(Value::as_vec3).unwrap();
    let at = place(got, format!("{name}.pos"));
    let near = |a: f64, b: f64, by: f64| (a - b).abs() <= by;
    // (The bodies step every second tick.)
    if t % 2 == 1 {
        return (before != Some(at)).then(|| format!("{name} moved between two steps: {at:?}"));
    }
    let ok = match name {
        // As high over the table as it came down, all the way up and down.
        "on_riding" => {
            let table = place(want, "riding.pos".into());
            near(at[0], 4.0, 0.1) && near(at[1] - table[1], 20.7, 0.5) && near(at[2], 505.0, 0.1)
        }
        // Round the table's middle at its 30 degrees a second, turning too.
        _ => {
            let turned = 0.5 * (t - 32) as f64;
            let (x, z) = (at[0] - 300.0, at[2]);
            let round = 10f64.atan2(20.0).to_degrees() - z.atan2(x).to_degrees();
            let yaw = place(got, format!("{name}.rotation"))[1];
            near(x.hypot(z), 20f64.hypot(10.0), 0.2)
                && near(round, turned, 0.5)
                && near(at[1], 82.0, 0.5)
                // (Past a right angle the same turn is written otherwise.)
                && (turned > 85.0 || near(yaw, turned, 0.5))
        }
    };
    (!ok).then(|| format!("{name} does not ride: {at:?}"))
}

#[test]
fn play_input_fixtures_replay() {
    let dir = workspace_root().join("tests/diff/fixtures/play_inputs");
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .collect();
    files.sort();
    assert!(
        files.len() >= 10,
        "run diff/python/emit_play_inputs_fixtures.py"
    );
    let mut wrong = Vec::new();
    for path in files {
        let fixture = fio_json::parse_bytes(&std::fs::read(&path).unwrap()).unwrap();
        let slack = if path.ends_with("impacts.json") {
            TUMBLING
        } else {
            SLACK
        };
        let map = fixture.get("map").and_then(Value::as_str).unwrap();
        let mut world = load_world(&workspace_root().join(map)).unwrap();
        set_up(&mut world, &fixture);
        let authored = world.to_level();
        let mut s = PlaySession::start(&mut world).expect("play");
        s.gameplay.state.outputs = Some(Vec::new());
        let mut frame_out = fio_sim::publish::Frame::default();
        let mut want = Map::new();
        // Rust's own (PARITY.md, "Monsters and pickups"): these, taken as
        // they fell, come back (at this tick) where they were placed and fall
        // from there; Python's from where they were taken.
        let own: &[(&str, u64, [f64; 3])] = if path.ends_with("collects.json") {
            &[
                ("potion", 15, [300.0, 40.0, 0.0]),
                ("comes_back", 41, [300.0, 40.0, 100.0]),
            ]
        } else {
            &[]
        };
        let riders: &[(&str, u64)] = if path.ends_with("stands_on_meshes.json") {
            &RIDES
        } else {
            &[]
        };
        let mut before: Vec<Option<[f64; 3]>> = vec![None; riders.len()];
        // When `on_riding` came to rest, here and in Python (it falls
        // asleep later there, on its way through the table).
        let mut rested = [Vec::new(), Vec::new()];
        'frames: for frame in fixture.get("frames").and_then(Value::as_array).unwrap() {
            let t = frame.get("t").and_then(Value::as_f64).unwrap() as u64;
            if t > 0 {
                s.step(&mut world, &input_of(frame));
                // The view's shake drops the shakes that have run out.
                let now = s.clock;
                s.explosions.shake.amplitude(now);
                PlaySession::publish(&world, Some(&s), &mut frame_out);
                s.step_monster_ai(&mut world);
                for a in frame
                    .get("do")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    let a = a.as_array().unwrap();
                    let word = |k: usize| a[k].as_str().unwrap();
                    match word(0) {
                        "input" => s.fire_input(&mut world, word(1), word(2), word(3)),
                        "gravity" => s.props.soma.gravity = a[1].as_f64().unwrap(),
                        other => panic!("{other}"),
                    }
                }
            }
            for (k, v) in frame.get("set").and_then(Value::as_object).unwrap().iter() {
                if v.get("gone").is_some() {
                    want.remove(k);
                } else {
                    want.insert(k, v.clone());
                }
            }
            let got = state(&s, &world);
            for ((name, from), before) in riders.iter().zip(&mut before) {
                if t >= *from {
                    if let Some(off) = rides(name, t, &got, &want, *before) {
                        wrong.push(format!("stands_on_meshes.json tick {t}: {off}"));
                        break 'frames;
                    }
                }
                *before = got.get(&*format!("{name}.pos")).and_then(Value::as_vec3);
            }
            for (key, expected) in want.iter() {
                let got = got.get(key).unwrap_or(&Value::Null);
                if let Some((_, back, placed)) = own
                    .iter()
                    .find(|o| key == format!("{}.pos", o.0).as_str() && t >= o.1)
                {
                    if t == *back {
                        assert_eq!(
                            got,
                            &Value::Array(placed.map(Value::Float).to_vec()),
                            "{key}: back in its place"
                        );
                    }
                    continue;
                }
                let its = |r: &&(&str, u64)| {
                    let mut of = [".pos", ".rotation"].iter();
                    t >= r.1 && of.any(|k| key == format!("{}{k}", r.0).as_str())
                };
                if riders.iter().any(|r| its(&r)) {
                    continue; // (`rides` has seen to it.)
                }
                if !agree(got, expected, slack) {
                    wrong.push(format!(
                        "{} tick {t}: {key}:\n  rust   {got:?}\n  python {expected:?}",
                        path.file_name().unwrap().to_string_lossy()
                    ));
                    break 'frames;
                }
            }
            let fired = s.gameplay.state.outputs.as_mut().unwrap().drain(..);
            let fired = fired.map(|(source, output, value)| {
                vec![
                    text(&source),
                    text(&output),
                    value.map_or(Value::Null, Value::Str),
                ]
            });
            let expected = frame
                .get("out")
                .and_then(Value::as_array)
                .into_iter()
                .flatten();
            let expected = expected.map(|o| o.as_array().unwrap().to_vec());
            let fell = |o: &Vec<Value>| {
                own.iter()
                    .any(|w| o[0] == text(w.0) && o[1] == text("OnRest") && t > w.1)
            };
            let mut told = |o: &Vec<Value>, side: usize| {
                let its = !riders.is_empty() && o[0] == text("on_riding") && o[1] == text("OnRest");
                if its {
                    rested[side].push(t);
                }
                !its
            };
            let fired = fired.filter(|o| !fell(o) && told(o, 0)).collect();
            let expected = expected.filter(|o| !fell(o)).collect::<Vec<_>>();
            let expected = expected.into_iter().filter(|o| told(o, 1)).collect();
            let (fired, expected) = (by_source(fired), by_source(expected));
            if t > 0 && fired != expected {
                wrong.push(format!(
                    "{} tick {t}: outputs:\n  rust   {fired:?}\n  python {expected:?}",
                    path.file_name().unwrap().to_string_lossy()
                ));
                break;
            }
        }
        if !riders.is_empty() && (rested[0].len(), rested[1].len()) != (1, 1) {
            wrong.push(format!("on_riding rests once: {rested:?}"));
        }
        assert_eq!(s.gameplay.state.unported_inputs, 0);
        s.stop(&mut world);
        if world.to_level() != authored {
            wrong.push(format!("{}: Stop left the map changed", path.display()));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Every input a class registers is run by something: none ends in the
/// host's `unported_inputs`, none finds no handler.
#[test]
fn every_registered_input_is_ported() {
    let object = |kind: &str| -> (&'static str, String) {
        let brush = |flags: &str| {
            (
                "brushes",
                format!(
                    r#"{{"name":"it","pos":[300,64,0],"size":[64,64,64],"io_enabled":true{flags}}}"#
                ),
            )
        };
        match kind {
            "brush" => brush(""),
            "door" => brush(r#","is_door":true"#),
            "mover" => brush(r#","is_mover":true"#),
            "trigger" => brush(r#","is_trigger":true"#),
            "gravity" => brush(r#","is_gravity_volume":true,"gravity_direction":"up""#),
            kind => {
                let more = match kind {
                    "monster" => r#","health":50"#,
                    "portal" => r#","width":64,"height":96"#,
                    _ => "",
                };
                let text = format!(
                    r#"{{"type":"{kind}","pos":[300,40,0],"properties":{{"name":"it","io_enabled":true,"model_path":"Oil_Drum.obj"{more}}}}}"#
                );
                ("things", text)
            }
        }
    };
    let mut keys: Vec<(String, String)> = {
        let mut world = level(&object("brush"));
        let s = PlaySession::start(&mut world).expect("play");
        let audit = s.gameplay.io.audit_io_coverage();
        assert!(
            audit.unimplemented_inputs.is_empty(),
            "{:?}",
            audit.unimplemented_inputs
        );
        let keys = s.gameplay.io.handler_keys();
        keys.map(|(t, i)| (t.to_string(), i.to_string())).collect()
    };
    keys.sort();
    assert!(keys.len() > 150, "{}", keys.len());
    for (kind, input) in &keys {
        for parameter in ["", "1", "smoke"] {
            let mut world = level(&object(kind));
            let mut s = PlaySession::start(&mut world).expect("play");
            s.gameplay.state.log = Some(Vec::new());
            s.fire_input(&mut world, "it", input, parameter);
            let said = s.gameplay.state.log.clone().unwrap_or_default();
            let lost =
                |m: &&(String, String)| m.1.contains("not found!") || m.1.contains("No handler");
            assert_eq!(said.iter().find(lost), None, "{kind}.{input}");
            s.step(&mut world, &Default::default());
            assert_eq!(
                s.gameplay.state.unported_inputs, 0,
                "{kind}.{input}({parameter:?})"
            );
        }
    }
}

fn level(object: &(&str, String)) -> World {
    let of = |list: &str| {
        if object.0 == list {
            format!(",{}", object.1)
        } else {
            String::new()
        }
    };
    let text = format!(
        r#"{{"version":5,"brushes":[{{"name":"floor","pos":[0,-8,0],"size":[2048,16,2048]}}{}],
            "things":[{{"type":"playerstart","pos":[0,40,0],"properties":{{"name":"spawn","primary":true}}}}{}]}}"#,
        of("brushes"),
        of("things")
    );
    World::from_level(&fio_json::parse(&text).unwrap()).unwrap()
}
