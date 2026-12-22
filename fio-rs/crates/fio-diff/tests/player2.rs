//! A second player in Play, against the Python oracle's Player 2 (split
//! screen).
//!
//! `diff/fixtures/player2` holds Play traces written by
//! `diff/python/emit_player2_fixtures.py` on small maps embedded in each
//! fixture, with a scripted input for each player. Every tick compares both
//! players (position, velocity, view, ground, ducking, water, gravity frame
//! and view roll), the physics bodies and the doors, exactly.
//!
//! Then what Python's Player 2 cannot do and this one can: go through
//! portals, ride a lift, set triggers off, die, and be put back by a save.

use fio_diff::{input_of, load_world_doc, workspace_root};
use fio_json::Value;
use fio_physics::Player;
use fio_sim::input::{Action, Actions, PlayerInput};
use fio_sim::PlaySession;
use fio_world::{Handle, World};

/// `TURN_SPEED` of Python's Player 2, as the fixtures have it.
const TURN_SPEED: f64 = 10.0;

fn floats(v: &[f64]) -> Value {
    Value::Array(v.iter().map(|&f| Value::Float(f)).collect())
}

fn vec(v: fio_math::Vec3) -> Value {
    floats(&[v.x as f64, v.y as f64, v.z as f64])
}

fn body(p: &Player) -> Value {
    let mut m = fio_json::Map::new();
    m.insert("pos", vec(p.pos));
    m.insert("vel", vec(p.velocity));
    m.insert("angle", Value::Float(p.angle));
    m.insert("pitch", Value::Float(p.pitch));
    let flags = [
        p.on_ground,
        p.ducked,
        p.in_water,
        p.swimming,
        p.eye_underwater,
    ];
    m.insert(
        "flags",
        Value::Array(flags.into_iter().map(Value::Bool).collect()),
    );
    m.insert("camera", Value::Float(p.camera_height));
    m.insert(
        "frame",
        p.gravity_frame.map_or(Value::Null, |f| floats(&f.down)),
    );
    m.insert("view_up", p.view_up.map_or(Value::Null, |u| floats(&u)));
    Value::Object(m)
}

fn thing_row(world: &World, h: Handle) -> f64 {
    world.things.row(h).map_or(-1.0, |r| r as f64)
}

fn state(world: &World, s: &PlaySession, two: Value) -> [(&'static str, Value); 4] {
    let soma = &s.props.soma;
    let bodies = (0..soma.len()).map(|i| {
        Value::Array(vec![
            Value::Float(thing_row(world, s.props.things[i])),
            floats(&soma.rows.position[i]),
        ])
    });
    let doors = s.gameplay.state.movers.doors.iter().map(|d| {
        let mut row = d.pos.to_vec();
        row.push(f64::from(d.code));
        floats(&row)
    });
    [
        ("one", body(&s.players.body)),
        ("two", two),
        ("bodies", Value::Array(bodies.collect())),
        ("doors", Value::Array(doors.collect())),
    ]
}

/// Numbers compare by value, everything else exactly.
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

/// The second player's input in `frame`, as Python's keys and stick give it.
fn second_input(frame: &Value) -> PlayerInput {
    let two = frame.get("p2").and_then(Value::as_array).unwrap();
    let axis = |i: usize| two[i].as_f64().unwrap();
    let jump = two[4].as_bool().unwrap();
    PlayerInput {
        move_x: axis(0),
        move_z: axis(1),
        // (Python turns it by the stick: so many radians a second.)
        look: (0.0, axis(3)),
        turn: (axis(2) * TURN_SPEED, 0.0),
        actions: if jump { Actions::NONE.with(Action::Jump) } else { Actions::NONE },
        ..Default::default()
    }
}

/// When the second player moves in the tick. Python moves its Player 2 at the
/// end of the tick, after the physics bodies' step; here every player moves
/// together, before it, so what the second pushes moves a tick sooner
/// (PARITY.md, "Split screen and Player 2").
#[derive(Clone, Copy, PartialEq)]
enum Moves {
    /// Nothing else moves near it: the ticks compare as they are.
    WithTheOthers,
    /// Compared as Python orders it: the second player comes in after the
    /// first tick and does in each what Python's did at the end of the one
    /// before, so the bodies' steps and its moves come in Python's order.
    AfterTheBodies,
}

fn check(name: &str, moves: Moves) {
    let late = moves == Moves::AfterTheBodies;
    let path = workspace_root().join(format!("diff/fixtures/player2/{name}.json"));
    let fixture = fio_json::parse_bytes(&std::fs::read(&path).unwrap()).unwrap();
    let mut world = load_world_doc(fixture.get("level").expect("level")).unwrap();
    let mut s = PlaySession::start(&mut world).expect("play");
    s.add_player(&world).unwrap();
    let spawned = body(&s.players[1].body);
    if late {
        s.remove_player(&mut world, 1);
    }
    let mut frame_out = fio_sim::publish::Frame::default();
    let frames = fixture.get("frames").and_then(Value::as_array).unwrap();
    assert!(frames.len() > 100, "{name}: frames");
    for (t, frame) in frames.iter().enumerate() {
        if t > 0 {
            for io in frame
                .get("io")
                .and_then(Value::as_array)
                .into_iter()
                .flat_map(|a| a.iter())
            {
                let a = io.as_array().unwrap();
                let text = |i: usize| a[i].as_str().unwrap().to_string();
                s.fire_input(&mut world, &text(0), &text(1), &text(2));
            }
            if !late {
                s.set_input(1, second_input(frame));
            } else if t > 1 {
                if t == 2 {
                    s.add_player(&world).unwrap();
                }
                s.set_input(1, second_input(&frames[t - 1]));
            }
            s.step(&mut world, &input_of(frame));
            PlaySession::publish(&world, Some(&s), &mut frame_out);
            s.step_monster_ai(&mut world);
        }
        let two = s.players.get(1).map_or_else(|| spawned.clone(), |p| body(&p.body));
        for (key, got) in state(&world, &s, two) {
            let of = if late && key == "two" { &frames[t.saturating_sub(1)] } else { frame };
            let want = of.get(key).unwrap();
            assert!(
                agree(&got, want),
                "{name} tick {t}: {key}:\n  rust   {got:?}\n  python {want:?}"
            );
        }
    }
}

macro_rules! cases {
    ($($test:ident: $name:literal, $moves:ident,)*) => {$(
        #[test]
        #[cfg_attr(
            not(feature = "platform-libm"),
            ignore = "bit-exact to glibc's rounding: run with --features fio-diff/platform-libm on Linux"
        )]
        fn $test() {
            check($name, Moves::$moves);
        }
    )*};
}

cases! {
    it_walks_jumps_turns_and_is_put_back_from_the_void: "walk", WithTheOthers,
    it_swims: "swim", WithTheOthers,
    its_gravity_is_its_own: "ceiling", WithTheOthers,
    it_runs_into_physics_bodies: "bodies", AfterTheBodies,
    it_runs_into_drums_that_touch: "touching", AfterTheBodies,
    a_door_waits_for_it: "door", WithTheOthers,
}

/// A floor, the PlayerStart at the origin facing +z, and `brushes`, `things`.
fn level(brushes: &str, things: &str) -> World {
    let text = format!(
        r#"{{"version": 5, "brushes": [
            {{"id": "floor", "name": "Floor", "pos": [0, -8, 0], "size": [4096, 16, 4096]}}{brushes}],
          "things": [{{"type": "playerstart", "pos": [0, 40, 0],
            "properties": {{"type": "playerstart", "name": "Start", "id": "start", "angle": -90, "primary": true}},
            "io_connections": []}}{things}]}}"#
    );
    load_world_doc(&fio_json::parse_bytes(text.as_bytes()).unwrap()).unwrap()
}

fn portal(name: &str, pos: [i32; 3], target: &str, rotation: [i32; 3]) -> String {
    format!(
        r#", {{"type": "portal", "pos": {pos:?}, "properties": {{"type": "portal", "name": "{name}", "id": "{name}",
            "portal_target": "{target}", "width": 200, "height": 256, "rotation": {rotation:?}, "active": true,
            "portal_direction": "both"}}, "io_connections": []}}"#
    )
}

fn walk(world: &mut World, s: &mut PlaySession, ticks: usize, move_z: f64) {
    s.set_input(1, PlayerInput { move_z, ..Default::default() });
    for _ in 0..ticks {
        s.step(world, &Default::default());
        s.step_monster_ai(world);
    }
}

fn two(s: &PlaySession) -> &Player {
    &s.players[1].body
}

#[test]
fn it_goes_through_portals_alone() {
    let things = portal("In", [0, 128, 200], "Out", [180, 0, 0]) + &portal("Out", [-900, 128, -300], "In", [90, 0, 0]);
    let mut world = level("", &things);
    let mut s = PlaySession::start(&mut world).unwrap();
    s.add_player(&world).unwrap();
    walk(&mut world, &mut s, 110, 1.0);
    assert!(two(&s).pos.x < -400.0, "out of the other portal: {:?}", two(&s).pos);
    assert_eq!((s.players.body.pos.x, s.players.body.pos.z), (0.0, 0.0));
}

#[test]
fn a_lift_carries_it() {
    let lift = r#", {"id": "lift", "name": "Lift", "pos": [32, 8, 0], "size": [60, 16, 60],
        "is_mover": true, "start_on": true, "move_vec": [0, 200, 0], "speed": 100}"#;
    let mut world = level(lift, "");
    let mut s = PlaySession::start(&mut world).unwrap();
    s.add_player(&world).unwrap();
    walk(&mut world, &mut s, 90, 0.0);
    let feet = two(&s).pos.y - two(&s).half.y;
    let top = s.gameplay.state.movers.movers[0].pos[1] as f32 + 8.0;
    assert!(top > 60.0, "the lift rises: {top}");
    assert!((feet - top).abs() < 3.0, "feet {feet}, lift {top}");
}

#[test]
fn triggers_act_on_it_and_a_save_keeps_it() {
    let trigger = r#", {"id": "trap", "name": "Trap", "pos": [32, 64, 300], "size": [200, 128, 200],
        "is_trigger": true, "trigger_type": "Multiple", "trigger_action": "hurt", "hurt_amount": 40,
        "trigger_poll_interval": 0.25}"#;
    let mut world = level(trigger, "");
    let mut s = PlaySession::start(&mut world).unwrap();
    s.add_player(&world).unwrap();
    let health = s.player_health();
    walk(&mut world, &mut s, 90, 1.0);
    let hurt = s.players[1].vitals.health;
    assert!(hurt < 100.0 && hurt > 0.0, "{hurt}");
    let at = two(&s).pos;
    let saved = s.capture_save(&world, "m", "now");
    walk(&mut world, &mut s, 200, 0.0);
    assert!(s.players[1].vitals.dead);
    assert_eq!(s.player_health(), health, "Player 1 is unhurt");
    let plan = fio_format::savegame::plan(saved, None, "m", false).unwrap();
    s.restore_save(&mut world, plan);
    let p = &s.players[1];
    assert_eq!((p.body.pos, p.vitals.health, p.vitals.dead), (at, hurt, false));
}
