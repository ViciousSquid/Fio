//! What finding objects by UUID costs in Play, on a big map.
//!
//!     cargo run --release -p fio-diff --example io_bench -- [BRUSHES] [THINGS]
//!
//! Wires that go by UUID to one light each, a wire to a group, a wire to
//! nothing, and a LogicSpawner's Spawn.

use fio_json::{Map, Value};
use fio_sim::session::PlaySession;
use std::time::Instant;

fn uuid(n: usize) -> String {
    format!("{:08x}-0000-4000-8000-{:012x}", (n as u32).wrapping_mul(0x9e37_79b9), n)
}

fn main() {
    let mut args = std::env::args().skip(1).map(|a| a.parse::<usize>().expect("a number"));
    let (nb, nt) = (args.next().unwrap_or(20_000), args.next().unwrap_or(5_000));
    let mut brushes = Vec::new();
    for i in 0..nb {
        let (x, z) = ((i % 200) * 64, (i / 200) * 64);
        brushes.push(format!(
            r#"{{"id": "{}", "name": "b{i}", "pos": [{x}, 0, {z}], "size": [32, 32, 32]}}"#,
            uuid(i)
        ));
    }
    let light = |i: usize| uuid(nb + i);
    let mut things = vec![r#"{"type": "playerstart", "pos": [0, 99, 0], "properties": {"name": "start"}}"#.to_string()];
    for i in 0..nt {
        things.push(format!(
            r#"{{"type": "light", "pos": [{}, 64, 9], "properties": {{"id": "{}", "name": "l{i}"}}, "io_connections": []}}"#,
            i % 500,
            light(i)
        ));
    }
    let wire = |id: &str, input: &str| {
        format!(r#"{{"output": "OnTrigger", "target": "", "target_id": "{id}", "input": "{input}", "parameter": "", "delay": 0.0}}"#)
    };
    let relay = |name: &str, wires: Vec<String>| {
        format!(
            r#"{{"type": "logicrelay", "pos": [0, 9, 0], "properties": {{"name": "{name}"}}, "io_connections": [{}]}}"#,
            wires.join(",")
        )
    };
    let step = (nt / 100).max(1);
    things.push(relay("one", (0..100).map(|i| wire(&light(i * step % nt), "TurnOn")).collect()));
    things.push(relay("group", vec![wire("9a000000-0000-4000-8000-000000000001", "TurnOn")]));
    things.push(relay("nothing", vec![wire("9a000000-0000-4000-8000-00000000dead", "TurnOn")]));
    things.push(r#"{"type": "logicspawner", "pos": [0, 9, 0], "properties": {"name": "spawner", "spawn_type": "Light", "max_spawns": 0}, "io_connections": []}"#.into());
    let members: Vec<String> = (0..50).map(|i| format!("\"{}\"", light(i * step % nt))).collect();
    let text = format!(
        r#"{{"version": 5, "brushes": [{}], "things": [{}], "visgroups": [{{"id": "9a000000-0000-4000-8000-000000000001", "name": "Lamps", "visible": true, "ids": [{}]}}]}}"#,
        brushes.join(","),
        things.join(","),
        members.join(",")
    );
    let doc: Value = fio_json::parse(&text).expect("the map");
    let mut world = fio_diff::load_world_doc(&doc).expect("the map loads");
    let root = fio_diff::workspace_root().join("..");
    let mut s = PlaySession::start_in(&mut world, &root).expect("Play starts");
    let _: &Map = doc.as_object().expect("a map");
    println!("{nb} brushes, {nt} lights");
    for (what, name, input, wires, times) in [
        ("a wire by UUID", "one", "Trigger", 100, 300),
        ("a wire to a group of 50", "group", "Trigger", 1, 300),
        ("a wire to nothing", "nothing", "Trigger", 1, 300),
        ("a spawn", "spawner", "Spawn", 1, 60),
    ] {
        let before = world.things.len();
        let mut best = f64::INFINITY;
        for _ in 0..5 {
            let t = Instant::now();
            for _ in 0..times / 5 {
                s.fire_input(&mut world, name, input, "");
            }
            best = best.min(t.elapsed().as_secs_f64() / (times / 5 * wires) as f64);
        }
        println!("{what:26} {:10.2} us   (things {before} -> {})", best * 1e6, world.things.len());
    }
    s.stop(&mut world);
}
