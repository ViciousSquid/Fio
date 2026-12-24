//! Combat parity: the scripted fixtures under `tests/diff/fixtures/combat`
//! (`diff/python/emit_combat_fixtures.py`), in which the player collects
//! pickups, switches weapons, shoots and kills a monster.
//!
//! Each fixture is a trace fixture (every component of the trace harness
//! must be `same`, the digest included) that also carries, per frame, the
//! player's combat state: the weapon in hand and its switch, ammunition,
//! armour, bullet marks, noises, projectiles, what has been collected, the
//! HUD line and every monster's health, wounds and death. Unlike the trace
//! ratchet this test has no slack: any difference fails.

use fio_diff::{input_of, load_world, replay_file, workspace_root, Verdict, COMPONENTS};
use fio_json::Value;
use fio_sim::combat::Phase;
use fio_sim::session::CLOCK_START;
use fio_sim::{PlaySession, TICK_HZ};

/// `emit_combat_fixtures.NOISE_TICKS`.
const NOISE_TICKS: u64 = 170;

fn fixtures() -> Vec<std::path::PathBuf> {
    let dir = workspace_root().join("tests/diff/fixtures/combat");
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

fn floats(v: &[f64]) -> Value {
    Value::Array(v.iter().map(|&f| Value::Float(f)).collect())
}

fn text(v: Option<&str>) -> Value {
    v.map_or(Value::Null, |s| Value::Str(s.into()))
}

/// The session's combat state under the fixture's keys, as `(key, value)`.
fn state(s: &PlaySession, world: &fio_world::World) -> Vec<(&'static str, Value)> {
    const IDS: [&str; 5] = fio_sim::items::ITEM_IDS;
    let arms = &s.players.arms;
    let weapons: Vec<Value> = (0..IDS.len())
        .filter(|&i| arms.weapons[i])
        .map(|i| Value::Str(IDS[i].into()))
        .collect();
    let mut collected: Vec<i64> = s
        .pickups
        .collected()
        .iter()
        .filter_map(|&h| world.things.row(h))
        .map(|r| r as i64)
        .collect();
    collected.sort();
    let noise: Vec<Value> = s
        .monsters
        .combat
        .noise
        .events
        .iter()
        .filter(|e| {
            s.ticks - ((e.time - CLOCK_START) * TICK_HZ as f64).round() as u64 <= NOISE_TICKS - 1
        })
        .map(|e| floats(&e.pos))
        .collect();
    let mut monsters = fio_json::Map::new();
    for r in 0..world.things.len() {
        if &*world.things.kind[r] != "monster" {
            continue;
        }
        let p = &world.things.props[r];
        monsters.insert(
            r.to_string().as_str(),
            Value::Array(vec![
                p.get("health").cloned().unwrap_or(Value::Null),
                p.get("_wounds").cloned().unwrap_or(Value::Int(0)),
                Value::Bool(p.get("dead").is_some_and(Value::truthy)),
            ]),
        );
    }
    vec![
        ("weapon", text(arms.active_id())),
        ("weapons", Value::Array(weapons)),
        ("ammo", Value::Int(arms.ammo)),
        (
            "switch",
            text(arms.switch.map(|p| match p {
                Phase::Lower => "lower",
                Phase::Raise => "raise",
            })),
        ),
        ("hud_weapon", text(arms.hud_weapon.map(|i| IDS[i]))),
        ("offset", Value::Float(arms.weapon_offset)),
        ("marks", Value::Int(s.gunfire.marks.len() as i64)),
        ("marks_version", Value::Int(s.gunfire.marks_version as i64)),
        (
            "last_mark",
            s.gunfire.marks.last().map_or(Value::Null, |m| {
                floats(&[m.pos.x as f64, m.pos.y as f64, m.pos.z as f64])
            }),
        ),
        ("noise", Value::Array(noise)),
        (
            "projectiles",
            Value::Int(s.monsters.combat.projectiles.len() as i64),
        ),
        ("armor", Value::Float(s.players.vitals.armor)),
        (
            "collected",
            Value::Array(collected.into_iter().map(Value::Int).collect()),
        ),
        (
            "hud",
            Value::Str(s.players.hud.hud_message.as_str().into()),
        ),
        ("monsters", Value::Object(monsters)),
    ]
}

/// Numbers compare by value (the oracle writes an integral float as a
/// float); everything else exactly.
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
fn combat_fixtures_replay_exactly() {
    let files = fixtures();
    assert!(
        !files.is_empty(),
        "no combat fixtures (run diff/python/emit_combat_fixtures.py)"
    );
    for path in files {
        // The trace harness's components: all of them, the digest included.
        let report = replay_file(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        for name in COMPONENTS {
            assert_eq!(
                report.get(name),
                &Verdict::Same,
                "{}: {name}",
                path.display()
            );
        }
        // The combat state, frame by frame.
        let fixture = fio_json::parse_bytes(&std::fs::read(&path).unwrap()).unwrap();
        let map = fixture.get("map").and_then(Value::as_str).unwrap();
        let mut world = load_world(&workspace_root().join(map)).unwrap();
        let mut session = PlaySession::start(&mut world).expect("play");
        let mut want: Option<&Value> = None;
        let mut frame_out = fio_sim::publish::Frame::default();
        let mut killed = false;
        let mut shots_seen = 0;
        for frame in fixture.get("frames").and_then(Value::as_array).unwrap() {
            let t = frame.get("t").and_then(Value::as_f64).unwrap() as u64;
            if t == 0 {
                continue;
            }
            session.step(&mut world, &input_of(frame));
            PlaySession::publish(&world, Some(&session), &mut frame_out);
            session.step_monster_ai(&mut world);
            if let Some(c) = frame.get("combat") {
                want = Some(c);
            }
            let want = want.expect("the first Play frame has a combat record");
            for (key, got) in state(&session, &world) {
                let expected = want.get(key).unwrap_or(&Value::Null);
                assert!(
                    agree(&got, expected),
                    "{} tick {t}: {key}: rust {got:?} python {expected:?}",
                    path.display()
                );
            }
            killed |= (0..world.things.len()).any(|r| {
                &*world.things.kind[r] == "monster"
                    && world.things.props[r].get("dead").is_some_and(Value::truthy)
            });
            shots_seen = session.players.arms.shots;
        }
        assert!(killed, "{}: no monster was killed", path.display());
        assert!(shots_seen > 0);
    }
}
