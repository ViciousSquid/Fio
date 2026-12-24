//! "No reaching back" (ARCHITECTURE.md) for the movers and doors, the timers
//! and delayed inputs, the lights, models, Effects and explosives: with
//! nothing changed, what a tick looks at does not grow with the map. Counted,
//! not timed.

use std::path::Path;

use fio_sim::input::TickInput;
use fio_sim::PlaySession;
use fio_world::World;

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../..");

/// A player on a floor beside one of everything that works, and `n` of
/// everything that does not, far off.
fn world(n: usize) -> World {
    let mut b = vec![
        r#"{"id":"floor","pos":[0,-8,0],"size":[1024,16,1024]}"#.to_string(),
        r#"{"id":"on","name":"on","pos":[0,200,300],"size":[64,16,64],"is_mover":true,"start_on":true,"speed":60,"distance":120}"#.into(),
    ];
    let mut t = vec![
        r#"{"type":"playerstart","pos":[0,40,0],"properties":{"id":"start","name":"start","primary":true,"angle":0}}"#.to_string(),
        r#"{"type":"light","pos":[0,220,300],"properties":{"id":"rides","parent_mover":"on"}}"#.into(),
        r#"{"type":"logic_timer","pos":[0,0,0],"properties":{"id":"ticks","timer_enabled":true,"interval":0.25}}"#.into(),
        r#"{"type":"path_node","pos":[0,40,900],"properties":{"id":"node","name":"node"}}"#.into(),
    ];
    let waits: Vec<String> = (0..n)
        .map(|_| r#"{"output":"OnTrigger","target":"nobody","input":"Trigger","parameter":"","delay":900.0,"fire_once":false}"#.into())
        .collect();
    t.push(format!(
        r#"{{"type":"logic_relay","pos":[0,0,0],"properties":{{"type":"logic_relay","id":"relay","name":"relay"}},"io_connections":[{}]}}"#,
        waits.join(",")
    ));
    for i in 0..n {
        let (x, z) = (
            (i % 40) as f64 * 160.0 + 2000.0,
            (i / 40) as f64 * 160.0 + 2000.0,
        );
        let mut brush = |name: &str, y: f64, more: &str| {
            b.push(format!(
                r#"{{"id":"{name}{i}","name":"{name}{i}","pos":[{x},{y},{z}],"size":[64,64,16],{more}}}"#
            ));
        };
        brush("door", 64.0, r#""is_door":true"#);
        brush("lift", 164.0, r#""is_mover":true"#);
        brush(
            "still",
            264.0,
            r#""is_mover":true,"start_on":true,"distance":0"#,
        );
        brush(
            "leads",
            364.0,
            &format!(r#""is_mover":true,"brush_group":"g{i}""#),
        );
        brush("part", 464.0, &format!(r#""brush_group":"g{i}""#));
        let mut thing = |kind: &str, more: &str| {
            t.push(format!(
                r#"{{"type":"{kind}","pos":[{x},40,{z}],"properties":{{"type":"{kind}","id":"{kind}{}"{more}}}}}"#,
                t.len()
            ));
        };
        thing("logic_timer", "");
        thing("light", &format!(r#","parent_mover":"lift{i}""#));
        thing("decal", &format!(r#","parent_mover":"lift{i}""#));
        thing("light", r#","path_target":"node","path_start_on":false"#);
        thing("light", r#","colour_from_texture":"BlackLodgeFloor.png""#);
        thing(
            "prop",
            r#","model_path":"assets/models/ball.obj","rotate_enabled":true,"rotate_autostart":false,"rotate_axis":"y""#,
        );
        thing("prop", r#","explosive":true"#);
        thing("effect", "");
    }
    let text = format!(
        r#"{{"version":5,"brushes":[{}],"things":[{}]}}"#,
        b.join(","),
        t.join(",")
    );
    World::from_level(&fio_json::parse(&text).unwrap()).unwrap()
}

/// What each stage has looked at so far.
fn looked(s: &PlaySession) -> [(&'static str, u64); 6] {
    let g = &s.gameplay;
    [
        ("movers and doors", g.state.movers.looked),
        ("things of the stages", g.state.watch.looked),
        ("timers", g.io.timing.looked),
        ("delayed inputs", g.io.looked),
        ("lights by a picture", s.texture_lights.looked),
        ("the sky's lights", s.sky_cycle.looked),
    ]
}

fn in_a_second(n: usize) -> Vec<(&'static str, u64)> {
    let mut w = world(n);
    let mut s = PlaySession::start_in(&mut w, Path::new(ROOT)).unwrap();
    s.fire_input(&mut w, "relay", "Trigger", "");
    assert_eq!(s.gameplay.io.pending_events().len(), n);
    let go = |s: &mut PlaySession, w: &mut World| {
        s.step(w, &TickInput::default());
        s.step_monster_ai(w);
    };
    // (Where everything is, is looked at once.)
    for _ in 0..5 {
        go(&mut s, &mut w);
    }
    let before = looked(&s);
    for _ in 0..60 {
        go(&mut s, &mut w);
    }
    let after = looked(&s);
    let light = w.lookup_id("rides").unwrap();
    let fio_world::ObjectRef::Thing(light) = light else {
        panic!()
    };
    let row = w.things.row(light).unwrap();
    assert_ne!(w.things.pos[row].y, 220.0, "the one that rides has moved");
    after
        .iter()
        .zip(before)
        .map(|(a, b)| (a.0, a.1 - b.1))
        .collect()
}

#[test]
fn what_a_tick_looks_at_does_not_grow_with_what_is_idle() {
    let few = in_a_second(1);
    assert_eq!(few, in_a_second(120));
    // The lift, its light (moved, and seen to have moved), the timer.
    assert_eq!(few[0].1, 60, "{few:?}");
    assert!(few[2].1 >= 60 && few[2].1 < 80, "{few:?}");
    assert_eq!((few[3].1, few[4].1, few[5].1), (0, 0, 0), "{few:?}");
}
