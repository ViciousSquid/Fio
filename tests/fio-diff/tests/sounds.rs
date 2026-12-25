//! Sound parity: every `game_state.queue_sound` request of the scripted
//! sessions under `tests/diff/fixtures/sounds` (`diff/python/emit_sound_fixtures.py`)
//! -- Speakers (play on start, PlaySound, StopSound, Toggle, SetVolume,
//! refused paths), doors, wading, the weapons and monsters of
//! `MonsterTest_armed`, burning and exploding barrels, a portal pair's
//! transit sound -- must be the oracle's at the same tick, in the same
//! order, with the same parameters. No slack: sounds are simulation output.

use fio_diff::{input_of, load_world, workspace_root};
use fio_json::{Map, Value};
use fio_sim::sounds::{Owner, SoundRequest};
use fio_sim::PlaySession;
use fio_world::{Handle, World};

fn fixtures() -> Vec<std::path::PathBuf> {
    let dir = workspace_root().join("tests/diff/fixtures/sounds");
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

fn name_of(world: &World, h: Handle) -> String {
    world
        .things
        .row(h)
        .and_then(|r| world.things.props[r].get("name"))
        .and_then(Value::as_str)
        .unwrap_or("?")
        .to_string()
}

fn floats(v: &[f64]) -> Value {
    Value::Array(v.iter().map(|&x| Value::Float(x)).collect())
}

/// A request as the emitter normalises one.
fn normal(world: &World, r: &SoundRequest) -> Value {
    let mut m = Map::new();
    let entity = r.owner().map_or(Value::Null, |o| {
        let (kind, h) = match o {
            Owner::Thing(h) => ("thing", h),
            Owner::Fire(h) => ("fire", h),
        };
        Value::Array(vec![Value::Str(kind.into()), Value::Str(name_of(world, h))])
    });
    match r {
        SoundRequest::Play(p) => {
            m.insert("action", Value::Str("play".into()));
            m.insert("file", Value::Str(p.file.to_string()));
            m.insert("volume", Value::Float(p.volume));
            m.insert("looping", Value::Bool(p.looping));
            m.insert("entity", entity);
            m.insert("position", p.position.map_or(Value::Null, |v| floats(&v)));
            m.insert("radius", p.radius.map_or(Value::Null, Value::Float));
            m.insert("global", Value::Bool(p.global));
        }
        SoundRequest::Stop(_) => {
            m.insert("action", Value::Str("stop".into()));
            m.insert("file", Value::Null);
            m.insert("volume", Value::Null);
            m.insert("looping", Value::Bool(false));
            m.insert("entity", entity);
            m.insert("position", Value::Null);
            m.insert("radius", Value::Null);
            m.insert("global", Value::Bool(false));
        }
        // Fio's own (a speaker carried along): Python never asked it, and no
        // map compared here carries one.
        SoundRequest::Move(..) => {
            m.insert("action", Value::Str("move".into()));
            m.insert("entity", entity);
        }
    }
    Value::Object(m)
}

/// Exactly equal: numbers by value, everything else structurally.
fn agree(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Array(x), Value::Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(p, q)| agree(p, q)),
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| agree(v, w)))
        }
        (Value::Int(_) | Value::Float(_), Value::Int(_) | Value::Float(_)) => a.as_f64() == b.as_f64(),
        _ => a == b,
    }
}

#[test]
fn sound_fixtures_replay_exactly() {
    let files = fixtures();
    assert!(files.len() >= 7, "sound fixtures missing (run diff/python/emit_sound_fixtures.py)");
    let mut heard = 0usize;
    for path in files {
        let fixture = fio_json::parse_bytes(&std::fs::read(&path).unwrap()).unwrap();
        let map = fixture.get("map").and_then(Value::as_str).unwrap();
        let mut world = load_world(&workspace_root().join(map)).unwrap();
        let mut session = PlaySession::start(&mut world).expect("play");
        let mut frame_out = fio_sim::publish::Frame::default();
        for frame in fixture.get("frames").and_then(Value::as_array).unwrap() {
            let t = frame.get("t").and_then(Value::as_f64).unwrap() as u64;
            if t > 0 {
                session.step(&mut world, &input_of(frame));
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
            let got: Vec<Value> = session.take_sounds().iter().map(|r| normal(&world, r)).collect();
            let want = frame.get("sounds").and_then(Value::as_array).unwrap();
            heard += want.len();
            assert!(
                got.len() == want.len() && got.iter().zip(want).all(|(g, w)| agree(g, w)),
                "{} tick {t}:\n  rust   {got:?}\n  python {want:?}",
                path.display()
            );
        }
        session.stop(&mut world);
    }
    assert!(heard >= 80, "the fixtures make sounds ({heard})");
}
