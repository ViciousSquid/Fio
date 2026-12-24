//! Gravity volumes and the player's gravity frames, against the Python
//! oracle.
//!
//! `tests/diff/fixtures/gravity` holds Play traces written by
//! `diff/python/emit_gravity_fixtures.py`: `maps/gui_control_test.json`'s
//! `Gravity_Zone` (walked into, turned up, flipped, strengthened, disabled
//! and toggled back on), a synthetic room with an east-wall volume the
//! player walks up and is turned about in, and a zero-g volume to float
//! in. Each tick delivers the scripted I/O inputs (as the console does)
//! and the scripted keys, then compares the player's position, velocity,
//! view, ground, gravity frame, view roll and view basis, every volume's
//! state, and the outputs the volumes fired that tick. Everything is
//! compared exactly: positions and velocities are the oracle's float32
//! components, the rest its doubles.

use fio_diff::{input_of, load_world, load_world_doc, workspace_root};
use fio_json::Value;
use fio_physics::gravity_frame::{has_view_basis, view_basis};
use fio_math::Vec3;
use fio_sim::PlaySession;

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

/// The fixture's record of one tick, from the session.
fn state(s: &PlaySession, fired: Vec<String>) -> Vec<(&'static str, Value)> {
    let p = &s.players.body;
    let mut out = vec![
        ("pos", vec(p.pos)),
        ("vel", vec(p.velocity)),
        ("angle", Value::Float(p.angle)),
        ("pitch", Value::Float(p.pitch)),
        ("ground", Value::Bool(p.on_ground)),
        ("frame", p.gravity_frame.map_or(Value::Null, |f| floats(&f.down))),
        ("view_up", p.view_up.map_or(Value::Null, |u| floats(&u))),
    ];
    if has_view_basis(p) {
        let (eye, fwd, up) = view_basis(p);
        out.push(("eye", Value::Array(vec![vec(eye), vec(fwd), vec(up)])));
    } else {
        out.push(("eye", Value::Null));
    }
    let volumes = s
        .gameplay
        .state
        .gravity
        .volumes
        .iter()
        .map(|v| {
            Value::Array(vec![
                Value::Str(v.name.as_str().into()),
                Value::Bool(v.enabled),
                floats(&v.down),
                floats(&v.target_down()),
                Value::Float(v.strength),
                Value::Float(v.scale),
                Value::Bool(v.blending()),
            ])
        })
        .collect();
    out.push(("volumes", Value::Array(volumes)));
    out.push((
        "fired",
        Value::Array(fired.into_iter().map(|f| Value::Str(f.into())).collect()),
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
        (Value::Int(_) | Value::Float(_), Value::Int(_) | Value::Float(_)) => {
            a.as_f64() == b.as_f64()
        }
        _ => a == b,
    }
}

/// The volume outputs this tick's I/O log shows: one `(no connections)`
/// line, or one line per connection, for each output fired.
fn fired_outputs(s: &mut PlaySession, volumes: &[String]) -> Vec<String> {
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
        if !volumes.iter().any(|v| v == source) {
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

fn replay(name: &str) -> (usize, Vec<String>) {
    let path = workspace_root().join("tests/diff/fixtures/gravity").join(name);
    let fixture = fio_json::parse_bytes(&std::fs::read(&path).unwrap()).unwrap();
    let mut world = match fixture.get("map").and_then(Value::as_str) {
        Some(map) => load_world(&workspace_root().join(map)).unwrap(),
        None => load_world_doc(fixture.get("level").expect("map or level")).unwrap(),
    };
    let mut s = PlaySession::start(&mut world).expect("play");
    s.gameplay.state.log = Some(Vec::new());
    // Play turns the I/O log off (nothing reads it); this test does.
    s.gameplay.io.debug_enabled = true;
    let volumes: Vec<String> = s
        .gameplay
        .state
        .gravity
        .volumes
        .iter()
        .map(|v| v.name.clone())
        .collect();
    assert!(!volumes.is_empty(), "{name}: no gravity volumes");
    let mut frame_out = fio_sim::publish::Frame::default();
    let mut bad: Vec<String> = Vec::new();
    let mut seen: Vec<&'static str> = Vec::new();
    let frames = fixture.get("frames").and_then(Value::as_array).unwrap();
    for frame in frames {
        let t = frame.get("t").and_then(Value::as_f64).unwrap() as u64;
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
            s.step(&mut world, &input_of(frame));
            PlaySession::publish(&world, Some(&s), &mut frame_out);
            s.step_monster_ai(&mut world);
        }
        let fired = fired_outputs(&mut s, &volumes);
        for (key, got) in state(&s, fired) {
            if seen.contains(&key) {
                continue;
            }
            let want = frame.get(key).unwrap_or(&Value::Null);
            if !agree(&got, want) {
                seen.push(key);
                bad.push(format!("{name} tick {t}: {key}: rust {got:?} python {want:?}"));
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
fn gui_control_gravity_zone_matches_python() {
    check("gui_control_gravity.json", 900);
}

#[test]
fn wall_gravity_matches_python() {
    check("wall_gravity.json", 900);
}

#[test]
fn zero_g_matches_python() {
    check("zero_g.json", 600);
}
