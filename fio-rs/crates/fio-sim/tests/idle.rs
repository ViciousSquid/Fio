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

/// The stages of the tick this is about, as `PlaySession` names them.
const STAGES: [&str; 8] = [
    "explosions: finished",
    "movers, doors, groups",
    "carried lights, paths, rotations",
    "io, gravity volumes, timers, fades",
    "sky cycle",
    "texture lights",
    "cutscene",
    "effects",
];

/// What each has looked at in a second.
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
    fio_prof::tally::begin();
    for _ in 0..60 {
        go(&mut s, &mut w);
    }
    let seen = fio_prof::tally::take();
    let light = w.lookup_id("rides").unwrap();
    let fio_world::ObjectRef::Thing(light) = light else {
        panic!()
    };
    let row = w.things.row(light).unwrap();
    assert_ne!(w.things.pos[row].y, 220.0, "the one that rides has moved");
    let of = |stage: &&'static str| {
        let found = seen.iter().find(|s| s.0 == *stage);
        (*stage, found.map_or(0, |s| s.1.total()))
    };
    STAGES.iter().map(of).collect()
}

#[test]
fn what_a_tick_looks_at_does_not_grow_with_what_is_idle() {
    if !cfg!(debug_assertions) {
        return; // Nothing is counted.
    }
    let few = fio_par::with_threads(1, || in_a_second(1));
    let many = fio_par::with_threads(1, || in_a_second(120));
    println!("{few:?}");
    assert_eq!(few, many);
    assert_eq!((few[4].1, few[5].1), (0, 0), "the sky, the still picture");
    // A lift, the light on it and a timer: a few rows each, 60 times.
    assert!(few.iter().all(|s| s.1 <= 60 * 40), "{few:?}");
}

/// The loops that are left (DATA_LAYOUT.md, "The stages between the player and
/// the physics"): each on 4,000 of what it goes over.
/// `cargo test --release -p fio-sim --test idle -- --ignored --nocapture`
#[test]
#[ignore = "prints times"]
fn what_is_left_costs() {
    use fio_game::{Event, Game, Hit, Host};
    use std::sync::{Arc, Mutex};
    use std::time::Instant;
    const N: usize = 4000;

    fn median(mut f: impl FnMut()) -> f64 {
        let mut took: Vec<f64> = (0..101)
            .map(|_| {
                let from = Instant::now();
                f();
                from.elapsed().as_secs_f64() * 1e6
            })
            .collect();
        took.sort_by(f64::total_cmp);
        took[50]
    }

    /// A game that asks once and times the answers.
    struct Asks(Arc<Mutex<Vec<(&'static str, f64)>>>);
    impl Game for Asks {
        fn start(&mut self, _: &mut dyn Host) {}
        fn tick(&mut self, host: &mut dyn Host, _: f64) {
            let mut out = self.0.lock().unwrap();
            if !out.is_empty() {
                return;
            }
            let (from, to) = ([0.0, 60.0, 0.0], [0.0, 60.0, 900.0]);
            let mut time = |what, f: &mut dyn FnMut(&mut dyn Host)| {
                out.push((what, median(|| f(host))));
            };
            time("a game: count(\"light\")", &mut |h| {
                assert_eq!(h.count("light"), 0);
            });
            time("a game: find(\"light\")", &mut |h| {
                assert!(h.find("light").is_empty());
            });
            time("a live value: nearest:monster", &mut |h| {
                assert!(h.value("start", "nearest:monster").is_some());
            });
            time("a game: a ray past the monsters", &mut |h| {
                h.ray(from, to, "");
            });
        }
        fn event(&mut self, _: &mut dyn Host, _: &Event) {}
        fn before_hit(&mut self, hit: &Hit) -> f64 {
            hit.damage
        }
        fn minds_hits(&self) -> bool {
            false
        }
        fn save(&mut self) -> Vec<u8> {
            Vec::new()
        }
        fn load(&mut self, _: &mut dyn Host, _: &[u8]) {}
        fn take_fault(&mut self) -> Option<String> {
            None
        }
        fn running(&self) -> bool {
            true
        }
    }

    let play = |things: Vec<String>, brushes: Vec<String>| {
        let start = r#"{"type":"playerstart","pos":[0,40,0],"properties":{"id":"start","name":"start","primary":true,"angle":0}}"#;
        let floor = r#"{"id":"floor","pos":[0,-8,0],"size":[1024,16,1024]}"#;
        let text = format!(
            r#"{{"version":5,"brushes":[{floor}{}],"things":[{start}{}]}}"#,
            brushes.concat(),
            things.concat()
        );
        let mut w = World::from_level(&fio_json::parse(&text).unwrap()).unwrap();
        let s = PlaySession::start_in(&mut w, Path::new(ROOT)).unwrap();
        (w, s)
    };
    let many = |kind: &str, more: &str| -> Vec<String> {
        let at = |i: usize| {
            (
                (i % 64) as f64 * 96.0 + 3000.0,
                (i / 64) as f64 * 96.0 + 3000.0,
            )
        };
        (0..N)
            .map(|i| {
                let (x, z) = at(i);
                format!(
                    r#",{{"type":"{kind}","pos":[{x},40,{z}],"properties":{{"type":"{kind}","id":"{kind}{i}"{more}}}}}"#
                )
            })
            .collect()
    };
    let step = |s: &mut PlaySession, w: &mut World| {
        s.step(w, &TickInput::default());
    };

    println!("microseconds, the median of 101; over {N} of what each goes over");
    let told = Arc::new(Mutex::new(Vec::new()));
    let (mut w, mut s) = play(many("monster", r#","triggered":true"#), Vec::new());
    s.game = Some(Box::new(Asks(told.clone())));
    step(&mut s, &mut w);
    for (what, us) in told.lock().unwrap().iter() {
        println!("{what:<44} {us:>8.1}");
    }
    s.game = None;
    let effect = r#",{"type":"effect","pos":[0,40,500],"properties":{"type":"effect","id":"boom","name":"boom","effect_type":"EXPLOSION","explosion_radius":200,"explosion_damage":10}}"#;
    let blast =
        |s: &mut PlaySession, w: &mut World| median(|| s.fire_input(w, "boom", "Explode", ""));
    for (what, kind, more) in [
        (
            "a blast, monsters out of reach",
            "monster",
            r#","triggered":true"#,
        ),
        (
            "a blast, explosive Props out of reach",
            "prop",
            r#","explosive":true"#,
        ),
    ] {
        let mut things = many(kind, more);
        things.push(effect.into());
        let (mut w, mut s) = play(things, Vec::new());
        step(&mut s, &mut w);
        println!("{what:<44} {:>8.1}", blast(&mut s, &mut w));
    }
    let gui = r##","gui_faces":{"front":{"on_screen":true,"enabled":true,"takes_pointer":false,"elements":[]}}"##;
    for (what, n) in [
        ("a tick with no GUI on the screen", 0),
        ("a tick with 64 GUIs on the screen", 64),
    ] {
        let mut things = many("prop", gui);
        things.truncate(n);
        let (mut w, mut s) = play(things, Vec::new());
        println!("{what:<44} {:>8.1}", median(|| step(&mut s, &mut w)));
    }
    let walls = |more: &str| -> Vec<String> {
        (0..N)
            .map(|i| {
                let (x, z) = (
                    (i % 64) as f64 * 96.0 + 3000.0,
                    (i / 64) as f64 * 96.0 + 3000.0,
                );
                format!(r#",{{"id":"b{i}","pos":[{x},40,{z}],"size":[64,64,64]{more}}}"#)
            })
            .collect()
    };
    let (mut w, mut s) = play(Vec::new(), walls(""));
    step(&mut s, &mut w);
    let (solver, key) = (Default::default(), fio_logic::TriggerKey::Int(1));
    let mut dolly = fio_sim::dolly_zoom::DollyZoom::default();
    let floor = w.brushes.handle(0);
    let us = median(|| dolly.begin(&w, &solver, &key, floor, [0.0, 60.0, 0.0], (0.0, 0.0)));
    println!("{:<44} {us:>8.1}", "stepping into a dolly trigger, brushes");
    let mut volumes = walls(r#","is_gravity_volume":true"#);
    volumes.truncate(256);
    let (mut w, mut s) = play(Vec::new(), volumes);
    println!(
        "{:<44} {:>8.1}",
        "a tick with 256 gravity volumes",
        median(|| step(&mut s, &mut w))
    );
    let wires = vec![
        r#"{"output":"OnTrigger","target":"nobody","input":"Trigger","parameter":"","delay":900.0,"fire_once":false}"#;
        N
    ];
    let relays = |name: &str, wires: &str| {
        format!(
            r#",{{"type":"logic_relay","pos":[0,0,0],"properties":{{"type":"logic_relay","id":"{name}","name":"{name}"}},"io_connections":[{wires}]}}"#
        )
    };
    let (mut w, mut s) = play(
        vec![relays("many", &wires.join(",")), relays("other", "")],
        Vec::new(),
    );
    s.fire_input(&mut w, "many", "Trigger", "");
    assert_eq!(s.gameplay.io.pending_events().len(), N);
    let us = median(|| s.fire_input(&mut w, "other", "CancelPending", ""));
    println!("{:<44} {us:>8.1}", "CancelPending, inputs waiting");
}
