//! What goes through portals in Play, against the Python oracle.
//!
//! `tests/diff/fixtures/portals/cases` holds Play traces written by
//! `diff/python/emit_portal_cases.py` on small maps embedded in each
//! fixture: the player through a rolled pair, out of a floor portal, out
//! into an `up` gravity volume (`gravity_frame.carry_view_through`,
//! `take_player`); an `auto_open` pair whose outputs close it again, a
//! monster in the way at the exit pushed out of it, the transit heard;
//! projectiles through a wall pair and a tilted floor pair; a held drum
//! carried through with the player and taken back by the hands
//! (`_carry_held_through`, `_hands_through_portal`, `take_held_through`).
//!
//! Each tick delivers the scripted I/O inputs and projectiles, then the
//! scripted keys, and compares the player (position, velocity, view,
//! ground, gravity frame, view roll), the portals' active states and
//! outputs fired, the plugin events `portal_transit`, `portal_exit_push`
//! and `portal_body_transit`, the noise monsters hear, the projectile
//! store, the monsters' positions, the bodies and the held Prop. Everything
//! is compared exactly (float32 values as the oracle's float32, the rest as
//! its doubles); the only allowance is `-0.0 == 0.0`.

use fio_diff::{input_of, load_world_doc, workspace_root};
use fio_json::Value;
use fio_math::Vec3;
use fio_sim::plugin_events::{PluginEvent, PORTAL_BODY_TRANSIT, PORTAL_EXIT_PUSH, PORTAL_TRANSIT};
use fio_sim::PlaySession;
use fio_world::{Handle, ObjectRef, World};

fn vec(v: Vec3) -> Value {
    Value::Array(vec![
        Value::Float(v.x as f64),
        Value::Float(v.y as f64),
        Value::Float(v.z as f64),
    ])
}

fn floats(v: &[f64]) -> Value {
    Value::Array(v.iter().map(|&f| Value::Float(f)).collect())
}

fn floats32(v: &[f32]) -> Value {
    Value::Array(v.iter().map(|&f| Value::Float(f as f64)).collect())
}

fn row(world: &World, h: Handle) -> Value {
    Value::Int(world.things.row(h).map_or(-1, |r| r as i64))
}

fn thing(world: &World, h: Handle) -> Value {
    let mut m = fio_json::Map::new();
    m.insert("thing", row(world, h));
    Value::Object(m)
}

fn event(world: &World, e: &PluginEvent) -> Value {
    let mut m = fio_json::Map::new();
    match e {
        PluginEvent::PortalTransit {
            portal_from,
            portal_to,
        } => {
            m.insert("portal_from", thing(world, *portal_from));
            m.insert("portal_to", thing(world, *portal_to));
        }
        PluginEvent::PortalExitPush {
            monster,
            push,
            portal,
        } => {
            m.insert("monster", thing(world, *monster));
            m.insert("portal", thing(world, *portal));
            m.insert("push", floats(push));
        }
        PluginEvent::PortalBodyTransit {
            entity,
            portal_from,
            portal_to,
        } => {
            let ObjectRef::Thing(entity) = *entity else {
                panic!("no brush bodies in these cases")
            };
            m.insert("entity", thing(world, entity));
            m.insert("portal_from", thing(world, *portal_from));
            m.insert("portal_to", thing(world, *portal_to));
        }
        _ => {}
    }
    Value::Array(vec![Value::Str(e.name().into()), Value::Object(m)])
}

/// The fixture's record of one tick, from the session.
fn state(world: &World, s: &mut PlaySession, fired: Vec<String>) -> Vec<(&'static str, Value)> {
    let p = &s.players.body;
    let mut out = vec![
        ("pos", vec(p.pos)),
        ("vel", vec(p.velocity)),
        ("angle", Value::Float(p.angle)),
        ("pitch", Value::Float(p.pitch)),
        ("ground", Value::Bool(p.on_ground)),
        (
            "frame",
            p.gravity_frame.map_or(Value::Null, |f| floats(&f.down)),
        ),
        ("view_up", p.view_up.map_or(Value::Null, |u| floats(&u))),
    ];
    let active = s
        .portals
        .rows
        .iter()
        .map(|r| {
            Value::Bool(fio_sim::portals::is_active(
                &world.things.props[world.things.row(r.handle).unwrap()],
            ))
        })
        .collect();
    out.push(("active", Value::Array(active)));
    out.push((
        "fired",
        Value::Array(fired.into_iter().map(|f| Value::Str(f.into())).collect()),
    ));
    let events: Vec<Value> = s
        .plugin_events
        .drain()
        .collect::<Vec<_>>()
        .iter()
        .map(|e| event(world, e))
        .collect();
    out.push(("events", Value::Array(events)));
    let noise = s
        .monsters
        .combat
        .noise
        .events
        .iter()
        .map(|e| {
            Value::Array(vec![
                floats(&e.pos),
                Value::Str(e.source.as_str().into()),
                Value::Float(e.loudness),
            ])
        })
        .collect();
    out.push(("noise", Value::Array(noise)));
    let store = &s.monsters.combat.projectiles;
    let projectiles = (0..store.len())
        .map(|i| Value::Array(vec![floats32(&store.pos[i]), floats32(&store.vel[i])]))
        .collect();
    out.push(("projectiles", Value::Array(projectiles)));
    let monsters = s
        .monsters
        .handles()
        .iter()
        .map(|&m| {
            let r = world.things.row(m).unwrap();
            Value::Array(vec![
                Value::Int(r as i64),
                floats(&world.things.pos[r].to_array()),
            ])
        })
        .collect();
    out.push(("monsters", Value::Array(monsters)));
    let soma = &s.props.soma;
    let bodies = (0..soma.len())
        .map(|i| {
            Value::Array(vec![
                row(world, s.props.things[i]),
                floats(&soma.rows.position[i]),
                floats(&soma.rows.velocity[i]),
            ])
        })
        .collect();
    out.push(("bodies", Value::Array(bodies)));
    out.push((
        "held",
        s.players
            .hands
            .held_thing()
            .map_or(Value::Null, |h| row(world, h)),
    ));
    out
}

/// Numbers compare by value (the oracle writes an integral float as a
/// float, and `-0.0 == 0.0`); everything else exactly.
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

/// The portal outputs this tick's I/O log shows: one `(no connections)`
/// line, or one line per connection, for each output fired.
fn fired_outputs(s: &mut PlaySession, portals: &[String]) -> Vec<String> {
    let log = s.gameplay.state.log.as_mut().expect("log on");
    let mut out: Vec<String> = Vec::new();
    let mut last: Option<String> = None;
    for (_, line) in log.drain(..) {
        let (head, connected) = match line.strip_suffix(" (no connections)") {
            Some(h) => (h.to_string(), false),
            None => match line.split_once(" -> ") {
                Some((h, _)) => (h.to_string(), true),
                None => continue,
            },
        };
        let Some((source, _)) = head.split_once('.') else {
            continue;
        };
        if !portals.iter().any(|v| v == source) {
            last = None;
            continue;
        }
        // A fire with several connections logs one line for each.
        if connected && last.as_deref() == Some(head.as_str()) {
            continue;
        }
        last = connected.then(|| head.clone());
        out.push(head);
    }
    out
}

fn num(v: &Value) -> f64 {
    v.as_f64().unwrap()
}

fn arr3(v: &Value) -> [f64; 3] {
    let a = v.as_array().unwrap();
    [num(&a[0]), num(&a[1]), num(&a[2])]
}

fn replay(name: &str) -> (usize, Vec<String>) {
    let path = workspace_root()
        .join("tests/diff/fixtures/portals/cases")
        .join(name);
    let fixture = fio_json::parse_bytes(&std::fs::read(&path).unwrap()).unwrap();
    let mut world = load_world_doc(fixture.get("level").expect("level")).unwrap();
    let mut s = PlaySession::start(&mut world).expect("play");
    s.gameplay.state.log = Some(Vec::new());
    // Play turns the I/O log off (nothing reads it); this test does.
    s.gameplay.io.debug_enabled = true;
    for e in [PORTAL_TRANSIT, PORTAL_EXIT_PUSH, PORTAL_BODY_TRANSIT] {
        s.plugin_events.listen(e);
    }
    let portals: Vec<String> = s
        .portals
        .rows
        .iter()
        .map(|r| world.things.names[world.things.row(r.handle).unwrap()].to_string())
        .collect();
    let mut frame_out = fio_sim::publish::Frame::default();
    let mut bad: Vec<String> = Vec::new();
    let mut seen: Vec<&'static str> = Vec::new();
    let frames = fixture.get("frames").and_then(Value::as_array).unwrap();
    for frame in frames {
        let t = num(frame.get("t").unwrap()) as u64;
        if t > 0 {
            for io in frame
                .get("io")
                .and_then(Value::as_array)
                .map(|a| a.as_slice())
                .unwrap_or(&[])
            {
                let a = io.as_array().unwrap();
                let text = |i: usize| a[i].as_str().unwrap_or("").to_string();
                s.fire_input(&mut world, &text(0), &text(1), &text(2));
            }
            for op in frame
                .get("projectiles_added")
                .and_then(Value::as_array)
                .map(|a| a.as_slice())
                .unwrap_or(&[])
            {
                let a = op.as_array().unwrap();
                s.monsters.combat.projectiles.add(
                    arr3(&a[0]),
                    arr3(&a[1]),
                    num(&a[2]) as i64,
                    num(&a[3]),
                    num(&a[4]),
                );
            }
            s.step(&mut world, &input_of(frame));
            PlaySession::publish(&world, Some(&s), &mut frame_out);
            s.step_monster_ai(&mut world);
        }
        let fired = fired_outputs(&mut s, &portals);
        for (key, got) in state(&world, &mut s, fired) {
            if seen.contains(&key) {
                continue;
            }
            let want = frame.get(key).unwrap_or(&Value::Null);
            if !agree(&got, want) {
                seen.push(key);
                bad.push(format!(
                    "{name} tick {t}: {key}: rust {got:?} python {want:?}"
                ));
            }
        }
    }
    (frames.len(), bad)
}

fn check(name: &str, ticks: usize) {
    let (n, bad) = replay(name);
    assert_eq!(n, ticks + 1, "{name}: frames");
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn the_view_goes_through_a_rolled_pair_whole() {
    check("rolled_pair.json", 240);
}

#[test]
fn out_of_a_floor_portal_looking_up() {
    check("floor_exit.json", 300);
}

#[test]
#[cfg_attr(
    not(feature = "platform-libm"),
    ignore = "bit-exact to glibc's rounding: run with --features fio-diff/platform-libm on Linux"
)]
fn out_into_a_gravity_volume_the_frame_is_taken() {
    check("gravity_exit.json", 300);
}

#[test]
fn outputs_exit_push_and_noise_match_python() {
    check("outputs_push_noise.json", 300);
}

#[test]
fn projectiles_go_through_open_pairs() {
    check("projectiles.json", 200);
}

#[test]
fn a_held_body_goes_through_with_the_player() {
    check("held_carry.json", 240);
}
