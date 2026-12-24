//! What objects that do nothing cost a tick (Rust only): a made map with many
//! of one kind, all idle, against the same map with none. The rule
//! (ARCHITECTURE.md, "No reaching back") is that it is nothing.
//!
//! `cargo test --release -p fio-diff --test idle_stages -- --ignored --nocapture`
//!
//! `IDLE_COUNT`: how many of each (4000).

use fio_diff::workspace_root;
use fio_sim::input::TickInput;
use fio_sim::PlaySession;
use fio_world::World;
use std::time::Instant;

fn thing(kind: &str, i: usize, more: &str) -> String {
    let (x, z) = (
        (i % 64) as f64 * 48.0 + 900.0,
        (i / 64) as f64 * 48.0 + 900.0,
    );
    format!(
        r#"{{"type":"{kind}","pos":[{x},40,{z}],"properties":{{"type":"{kind}","name":"{kind}{i}","id":"{kind}-{i}"{more}}}}}"#
    )
}

fn brush(name: &str, i: usize, more: &str) -> String {
    let (x, z) = (
        (i % 64) as f64 * 160.0 + 900.0,
        (i / 64) as f64 * 160.0 + 900.0,
    );
    format!(
        r#"{{"name":"{name}{i}","id":"{name}-{i}","pos":[{x},64,{z}],"size":[64,128,16]{more}}}"#
    )
}

/// `(brushes, things)` of `n` idle ones of a kind.
fn idle(what: &str, n: usize) -> (Vec<String>, Vec<String>) {
    let things = |f: &dyn Fn(usize) -> String| (Vec::new(), (0..n).map(f).collect::<Vec<_>>());
    match what {
        "none" => Default::default(),
        "shut doors" => (
            (0..n)
                .map(|i| brush("door", i, r#","is_door":true"#))
                .collect(),
            Vec::new(),
        ),
        "movers at rest, lights on them" => (
            (0..n)
                .map(|i| brush("lift", i, r#","is_mover":true,"start_on":false"#))
                .collect(),
            (0..n)
                .map(|i| thing("light", i, &format!(r#","parent_mover":"lift{i}""#)))
                .collect(),
        ),
        "movers at rest, brushes on them" => (
            (0..2 * n)
                .map(|i| {
                    let is = if i % 2 == 0 {
                        r#","is_mover":true"#
                    } else {
                        ""
                    };
                    brush("part", i, &format!(r#","brush_group":"g{}"{is}"#, i / 2))
                })
                .collect(),
            Vec::new(),
        ),
        "GUI screens" => (
            (0..n)
                .map(|i| {
                    brush(
                        "screen",
                        i,
                        r#","gui_faces":{"north":{"size":[64,64],"enabled":true,"elements":[]}}"#,
                    )
                })
                .collect(),
            Vec::new(),
        ),
        "timers off" => things(&|i| thing("logic_timer", i, r#","interval":1.0"#)),
        "delayed inputs waiting" => {
            let wires: Vec<String> = (0..n)
                .map(|i| format!(r#"{{"output":"OnTrigger","target":"late","target_id":"","input":"Trigger","parameter":"{i}","delay":9000.0,"fire_once":false}}"#))
                .collect();
            let relay = format!(
                r#"{{"type":"logic_relay","pos":[0,0,900],"properties":{{"type":"logic_relay","name":"relay","id":"relay-start"}},"io_connections":[{}]}}"#,
                wires.join(",")
            );
            (Vec::new(), vec![relay, thing("logic_relay", 1, "")])
        }
        "models that could turn" => things(&|i| {
            thing(
                "prop",
                i,
                r#","model_path":"assets/models/ball.obj","rotate_enabled":true,"rotate_autostart":false,"rotate_axis":"y""#,
            )
        }),
        "lights on ended paths" => {
            let mut t: Vec<_> = (0..n)
                .map(|i| thing("light", i, r#","path_target":"node","path_start_on":false"#))
                .collect();
            t.push(r#"{"type":"path_node","pos":[0,40,900],"properties":{"type":"path_node","name":"node","id":"node"}}"#.into());
            (Vec::new(), t)
        }
        "lights lit by a still picture" => things(&|i| {
            thing(
                "light",
                i,
                r#","colour_from_texture":"BlackLodgeFloor.png""#,
            )
        }),
        "effects, one thing made a tick" => things(&|i| thing("effect", i, "")),
        "explosive Props, one thing made a tick" => {
            things(&|i| thing("prop", i, r#","explosive":true"#))
        }
        _ => unreachable!(),
    }
}

const KINDS: [&str; 13] = [
    "none",
    "shut doors",
    "movers at rest, lights on them",
    "movers at rest, brushes on them",
    "GUI screens",
    "timers off",
    "delayed inputs waiting",
    "models that could turn",
    "lights on ended paths",
    "lights lit by a still picture",
    "effects, one thing made a tick",
    "explosive Props, one thing made a tick",
    "none",
];

#[test]
#[ignore]
fn idle_objects() {
    let n = std::env::var("IDLE_COUNT").map_or(4000, |v| v.parse().unwrap());
    println!("{n} of each; microseconds a tick, the median of 400");
    for what in KINDS {
        let (mut b, mut t) = idle(what, n);
        b.push(r#"{"name":"floor","id":"floor","pos":[0,-8,0],"size":[1024,16,1024]}"#.into());
        t.push(r#"{"type":"playerstart","pos":[0,40,0],"properties":{"type":"playerstart","name":"start","id":"start","primary":true,"angle":0}}"#.into());
        let text = format!(
            r#"{{"version":5,"brushes":[{}],"things":[{}]}}"#,
            b.join(","),
            t.join(",")
        );
        let mut w = World::from_level(&fio_json::parse(&text).unwrap()).unwrap();
        let root = workspace_root().join("..");
        let mut s = PlaySession::start_in(&mut w, &root).unwrap();
        if what == "delayed inputs waiting" {
            s.fire_input(&mut w, "relay", "Trigger", "");
            assert_eq!(s.gameplay.io.pending_events().len(), n);
        }
        let spawns = what.ends_with("a tick");
        let made = thing("path_node", 1 << 20, "");
        let made = fio_json::parse(&made).unwrap();
        let mut took = Vec::new();
        for i in 0..460 {
            if spawns {
                w.add_thing_record(made.as_object().unwrap());
            }
            let from = Instant::now();
            s.step(&mut w, &TickInput::default());
            if i >= 60 {
                took.push(from.elapsed().as_secs_f64() * 1e6);
            }
        }
        took.sort_by(f64::total_cmp);
        println!("{what:<42} {:>9.2}", took[took.len() / 2]);
    }
}
