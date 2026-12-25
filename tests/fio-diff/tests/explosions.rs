//! Explosions parity: the scripted fixtures under `tests/diff/fixtures/explosions`
//! (`diff/python/emit_explosion_fixtures.py`), in which barrels are shot,
//! damaged by their `Damage` input, set burning and blown up, chain-react
//! (one hidden behind a wall), an Effect explodes by its `Explode` input
//! beside the player and a monster, and rockets' blasts fall off with
//! distance.
//!
//! Each frame carries what the explosions did, and every number must be
//! the oracle's exactly: the player's health, armour, position and
//! velocity, the monsters' health and position, each barrel's damage, fuse
//! and state, the explosions waiting, the Effects' rows, the shakes, the
//! session's things, the noises, the sounds, outputs and scorch marks of
//! the tick, the shared `random` generator's next draw, and the saved
//! game's record where the script took one. No slack: any difference fails.

use fio_diff::{input_of, load_world, workspace_root};
use fio_json::{Map, Value};
use fio_sim::sounds::SoundRequest;
use fio_sim::PlaySession;

/// `SOUNDS`: the explosions' own files.
const SOUNDS: [&str; 2] = ["assets/sounds/explode.mp3", "assets/sounds/fireloop.mp3"];
use fio_world::{Handle, World};

fn fixtures() -> Vec<std::path::PathBuf> {
    let dir = workspace_root().join("tests/diff/fixtures/explosions");
    let mut out: Vec<_> = std::fs::read_dir(dir)
        .map(|d| {
            d.filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| p.extension().is_some_and(|e| e == "json"))
                .collect()
        })
        .unwrap_or_default();
    out.sort();
    out
}

fn f(v: f64) -> Value {
    Value::Float(v)
}

fn vec3(v: [f64; 3]) -> Value {
    Value::Array(v.iter().map(|&x| f(x)).collect())
}

fn opt(v: Option<f64>) -> Value {
    v.map_or(Value::Null, f)
}

fn name_of(world: &World, h: Handle) -> String {
    world
        .things
        .row(h)
        .and_then(|r| world.things.props[r].get("name"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

fn truthy(p: &Map, key: &str) -> bool {
    p.get(key).is_some_and(Value::truthy)
}

/// The frame's `state` as the emitter records it.
fn state(s: &mut PlaySession, world: &World) -> Map {
    let ex = &s.explosions;
    let mut out = Map::new();
    out.insert("rng", f(s.monsters.combat.rng.clone().random()));
    let p = &s.players.body;
    let mut player = Map::new();
    player.insert("health", f(s.players.vitals.health));
    player.insert("armor", f(s.players.vitals.armor));
    player.insert("pos", vec3([p.pos.x as f64, p.pos.y as f64, p.pos.z as f64]));
    player.insert(
        "vel",
        vec3([p.velocity.x as f64, p.velocity.y as f64, p.velocity.z as f64]),
    );
    out.insert("player", Value::Object(player));
    let t = &world.things;
    let mut monsters = Map::new();
    let mut barrels = Map::new();
    for r in 0..t.len() {
        let h = t.handle(r);
        let props = &t.props[r];
        if &*t.kind[r] == "monster" {
            let mut m = Map::new();
            m.insert("health", props.get("health").cloned().unwrap_or(Value::Null));
            m.insert("pos", vec3(t.pos[r].to_array()));
            m.insert("dead", Value::Bool(truthy(props, "dead")));
            m.insert("awake", Value::Bool(truthy(props, "awake")));
            monsters.insert(name_of(world, h).as_str(), Value::Object(m));
        }
        if truthy(props, "explosive") {
            let burning = ex.burning.iter().find(|b| b.prop == h);
            let mut b = Map::new();
            let taken = ex.damage_taken.iter().find(|e| e.0 == h).map_or(0.0, |e| e.1);
            b.insert("damage", f(taken));
            b.insert("burning", opt(burning.map(|b| b.when)));
            b.insert(
                "fire",
                burning
                    .and_then(|b| b.fire)
                    .map_or(Value::Null, |fire| Value::Str(name_of(world, fire))),
            );
            b.insert("exploded", Value::Bool(ex.is_exploded(h)));
            b.insert("hidden", Value::Bool(truthy(props, "hidden")));
            barrels.insert(name_of(world, h).as_str(), Value::Object(b));
        }
    }
    out.insert("monsters", Value::Object(monsters));
    out.insert("barrels", Value::Object(barrels));
    out.insert(
        "pending",
        Value::Array(
            ex.pending
                .iter()
                .map(|(when, h)| Value::Array(vec![f(*when), Value::Str(name_of(world, *h))]))
                .collect(),
        ),
    );
    let mut effects = Map::new();
    for r in 0..t.len() {
        let h = t.handle(r);
        let Some(row) = ex.effects.row(h) else { continue };
        let mut e = Map::new();
        e.insert("family", Value::Int(row.family as i64));
        e.insert("spawn_time", f(row.spawn_time));
        e.insert("phase", f(row.phase as f64));
        e.insert("lifetime", f(row.lifetime as f64));
        e.insert("active", Value::Bool(row.active));
        e.insert("pos", vec3(row.pos.map(|v| v as f64)));
        e.insert(
            "returns",
            ex.effects.return_of(h).map_or(Value::Null, |(kind, end)| {
                Value::Array(vec![Value::Str(kind.into()), f(end)])
            }),
        );
        let kind = match t.props[r].get("effect_type") {
            Some(Value::Str(s)) => s.clone(),
            None | Some(Value::Null) => "None".into(),
            Some(v) => format!("{v:?}"),
        };
        e.insert("type", Value::Str(kind));
        effects.insert(name_of(world, h).as_str(), Value::Object(e));
    }
    out.insert("effects", Value::Object(effects));
    out.insert(
        "shakes",
        Value::Array(
            ex.shake
                .shakes
                .iter()
                .map(|&(a, b, c)| Value::Array(vec![f(a), f(b), f(c)]))
                .collect(),
        ),
    );
    let mut things: Vec<String> = s
        .gameplay
        .state
        .session_things
        .iter()
        .map(|&h| name_of(world, h))
        .collect();
    things.sort();
    out.insert(
        "things",
        Value::Array(things.into_iter().map(Value::Str).collect()),
    );
    out.insert(
        "noise",
        Value::Array(
            s.monsters
                .combat
                .noise
                .events
                .iter()
                .map(|e| {
                    Value::Array(vec![
                        vec3(e.pos),
                        Value::Str(e.source.clone()),
                        f(e.loudness),
                        f(e.time),
                    ])
                })
                .collect(),
        ),
    );
    out.insert("serial", Value::Int(ex.serial as i64));
    out
}

/// The tick's sounds, outputs and scorch marks, taken from the session.
fn events(s: &mut PlaySession, scorches_seen: &mut usize) -> Vec<(&'static str, Value)> {
    // The emitter records the explosions' sounds (and every stop) of the
    // session's queue.
    let sounds: Vec<Value> = s
        .take_sounds()
        .into_iter()
        .filter(|r| match r {
            SoundRequest::Play(p) => SOUNDS.contains(&&*p.file),
            SoundRequest::Stop(_) => true,
            // Fio's own (a speaker carried along); Python never asked it.
            SoundRequest::Move(..) => false,
        })
        .map(|r| {
            let mut m = Map::new();
            match &r {
                SoundRequest::Play(p) => {
                    m.insert("action", Value::Str("play".into()));
                    m.insert("file", Value::Str(p.file.to_string()));
                    m.insert("volume", f(p.volume));
                    m.insert("position", p.position.map_or(Value::Null, vec3));
                    m.insert("looping", Value::Bool(p.looping));
                    m.insert("radius", opt(p.radius));
                }
                SoundRequest::Stop(_) => {
                    m.insert("action", Value::Str("stop".into()));
                    m.insert("file", Value::Null);
                    m.insert("volume", Value::Null);
                    m.insert("position", Value::Null);
                    m.insert("looping", Value::Bool(false));
                    m.insert("radius", Value::Null);
                }
                SoundRequest::Move(..) => unreachable!("left out above"),
            }
            m.insert("entity", Value::Bool(r.owner().is_some()));
            Value::Object(m)
        })
        .collect();
    let ex = &mut s.explosions;
    let outputs: Vec<Value> = ex
        .outputs
        .as_mut()
        .map(|o| {
            o.drain(..)
                .map(|(name, output, value)| {
                    Value::Array(vec![
                        Value::Str(name),
                        Value::Str(output.into()),
                        value.map_or(Value::Null, Value::Str),
                    ])
                })
                .collect()
        })
        .unwrap_or_default();
    let scorches: Vec<Value> = ex.scorches[*scorches_seen..]
        .iter()
        .map(|sc| {
            let mut m = Map::new();
            m.insert("centre", vec3(sc.centre));
            m.insert("width", f(sc.width));
            m.insert("depth", f(sc.depth));
            m.insert("born", f(sc.born));
            m.insert("roll", f(sc.roll));
            Value::Object(m)
        })
        .collect();
    *scorches_seen = ex.scorches.len();
    vec![
        ("sounds", Value::Array(sounds)),
        ("outputs", Value::Array(outputs)),
        ("scorches", Value::Array(scorches)),
    ]
}

/// Exactly equal: numbers by value (an integer and a float of the same
/// value agree), everything else structurally.
fn agree(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y.iter()).all(|(p, q)| agree(p, q))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| agree(v, w)))
        }
        (Value::Int(_) | Value::Float(_), Value::Int(_) | Value::Float(_)) => {
            a.as_f64() == b.as_f64()
        }
        _ => a == b,
    }
}

#[test]
fn explosion_fixtures_replay_exactly() {
    let files = fixtures();
    assert!(
        files.len() >= 5,
        "explosion fixtures missing (run diff/python/emit_explosion_fixtures.py)"
    );
    let mut exploded = 0;
    for path in files {
        let fixture = fio_json::parse_bytes(&std::fs::read(&path).unwrap()).unwrap();
        let map = fixture.get("map").and_then(Value::as_str).unwrap();
        let mut world = load_world(&workspace_root().join(map)).unwrap();
        let mut session = PlaySession::start(&mut world).expect("play");
        session.explosions.outputs = Some(Vec::new());
        let mut frame_out = fio_sim::publish::Frame::default();
        let mut scorches_seen = 0;
        for frame in fixture.get("frames").and_then(Value::as_array).unwrap() {
            let t = frame.get("t").and_then(Value::as_f64).unwrap() as u64;
            if t > 0 {
                session.step(&mut world, &input_of(frame));
                // The frame's projection: the view's shake drops the
                // shakes that have run out (`shake_runtime.apply`).
                let now = session.clock;
                session.explosions.shake.amplitude(now);
                PlaySession::publish(&world, Some(&session), &mut frame_out);
                session.step_monster_ai(&mut world);
                for io in frame.get("io").and_then(Value::as_array).into_iter().flatten() {
                    let a = io.as_array().unwrap();
                    let s = |k: usize| a[k].as_str().unwrap();
                    session.fire_input(&mut world, s(0), s(1), s(2));
                }
            }
            let want = frame.get("state").unwrap();
            let mut got = state(&mut session, &world);
            for (key, value) in events(&mut session, &mut scorches_seen) {
                got.insert(key, value);
            }
            if want.get("capture").is_some() {
                let now = session.clock;
                got.insert("capture", session.explosions.capture(&world, now));
            }
            let want = want.as_object().unwrap();
            for (key, expected) in want.iter() {
                let got = got.get(key).unwrap_or(&Value::Null);
                assert!(
                    agree(got, expected),
                    "{} tick {t}: {key}:\n  rust   {got:?}\n  python {expected:?}",
                    path.display()
                );
            }
            assert_eq!(got.len(), want.len(), "{} tick {t}: keys", path.display());
        }
        exploded += session.explosions.exploded.len();
        session.stop(&mut world);
    }
    assert!(exploded >= 8, "the fixtures blow up barrels");
}
