//! A play is the same at any frame rate: what a map's logic asks of the
//! console after a tick is run before the next one, however many ticks a
//! frame holds.

use crate::{headless_app, App};
use fio_editor::Editor;
use std::path::PathBuf;
use std::time::{Duration, Instant};

const TICK: f64 = 1.0 / 60.0;

/// Play in frames of so many ticks each, over and over, until `ticks` are
/// done and all they asked for with them.
pub(crate) fn play_to(a: &mut App, frames: &[u32], ticks: u64) {
    for n in frames.iter().cycle() {
        a.sim_home();
        a.finish_ticks();
        let left = ticks - a.session.as_ref().expect("in Play").ticks;
        if left == 0 {
            return;
        }
        // (A little more than they last, for they add up to less.)
        a.play_frame(f64::from(*n).min(left as f64) * TICK + if *n > 0 { 1e-10 } else { 0.0 });
    }
}

/// Timers that push a monster and the player about and change what they push
/// with, some by commands that ask for more: the order is all that says where
/// anybody is.
fn map() -> String {
    let command = |name: &str, line: &str| {
        format!(r#"{{"type": "logic_command", "pos": [0, 300, 0], "properties": {{"type": "logic_command", "name": "{name}", "id": "{name}", "command": "{line}"}}}}"#)
    };
    let timer = |name: &str, every: f64, to: &str| {
        format!(
            r#"{{"type": "logic_timer", "pos": [0, 300, 0], "properties": {{"type": "logic_timer", "name": "{name}", "id": "{name}", "interval": {every}, "start_on": true}},
            "io_connections": [{{"output": "OnTimer", "target": "{to}", "input": "RunCommand", "parameter": "", "delay": 0, "fire_once": false}}]}}"#
        )
    };
    let things = [
        r#"{"type": "playerstart", "pos": [600, 40, 0], "properties": {"type": "playerstart", "name": "start", "id": "t-start", "primary": true}}"#.into(),
        r#"{"type": "monster", "pos": [0, 96, 0], "properties": {"type": "monster", "name": "m", "id": "m", "monster_type": "human", "health": 1000, "damage": 0, "non_hostile": true, "wake_on_sight": false, "walk_to": "900 0 900"}}"#.into(),
        timer("t1", 0.05, "forth"),
        timer("t2", 0.11, "chain"),
        timer("t3", 0.4, "up"),
        command("forth", "push m forward 90"),
        command("chain", "fire left RunCommand"),
        command("left", "push m left 130"),
        command("up", "push !player up 200"),
        command("hurt", "hurt m 1"),
        timer("t4", 0.15, "hurt"),
    ];
    format!(r#"{{"version": 5, "brushes": [{{"id": "b", "name": "floor", "pos": [0, -32, 0], "size": [4096, 64, 4096]}}], "things": [{}]}}"#, things.join(","))
}

fn app(tag: &str, map: &str) -> (App, PathBuf) {
    let dir = std::env::temp_dir().join(format!("fio-frames-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("maps")).unwrap();
    let file = dir.join("maps/map.json");
    std::fs::write(&file, map).unwrap();
    let mut a = headless_app(Editor::open(&file, fio_editor::default_registry(None), crate::new_context()).unwrap(), dir.clone());
    a.toggle_play();
    assert!(a.playing(), "{}", a.ui.status);
    (a, dir)
}

/// Every thing's place and properties, and the player, to the last bit.
fn everything(a: &App) -> String {
    let t = &a.ed.world.things;
    let things = (0..t.len()).map(|r| format!("{} {:x?} {}", t.ids[r], t.pos[r].to_array().map(f64::to_bits), fio_json::dumps_compact(&t.props[r].clone().into())));
    let b = &a.session.as_ref().unwrap().players.body;
    let player = format!("{:x?}", [b.pos.x, b.pos.y, b.pos.z].map(f32::to_bits));
    things.chain([player]).collect::<Vec<_>>().join("\n")
}

#[test]
fn a_maps_commands_come_before_the_next_tick_at_any_frame_rate() {
    let went = |workers: usize, frames: &[u32], taken: bool| {
        fio_par::with_threads(workers, || {
            let (mut a, dir) = app("map", &map());
            a.grabbed = taken;
            let mut seen = Vec::new();
            for ticks in [90, 301, 900] {
                play_to(&mut a, frames, ticks);
                seen.push(everything(&a));
            }
            let said = |text: &str| a.ui.console.entries().iter().filter(|e| e.plain().contains(text)).count();
            assert!(said("Hurt 'm'") > 20 && said("Pushed m left") > 20, "{} {}", said("Hurt 'm'"), a.ui.console.entries().iter().rev().take(9).map(|e| e.plain()).collect::<Vec<_>>().join("\n"));
            std::fs::remove_dir_all(dir).unwrap();
            seen
        })
    };
    let one = went(1, &[1], false);
    for taken in [false, true] {
        for (workers, frames) in [(8, &[1][..]), (1, &[2]), (8, &[4]), (1, &[8]), (8, &[0, 0, 3, 0, 1, 8]), (1, &[0, 1])] {
            assert!(went(workers, frames, taken) == one, "{workers} workers, {frames:?} ticks a frame, the mouse taken: {taken}: another play");
        }
    }
}

/// A frame that breaks off for commands has all its ticks all the same.
#[test]
fn a_frame_with_commands_in_it_loses_no_ticks() {
    for taken in [false, true] {
        let (mut a, dir) = app("whole", &map());
        a.grabbed = taken;
        for frame in 1..=50 {
            a.play_frame(4.0 * TICK + 1e-10);
            a.sim_home();
            // (Those of a frame with the mouse taken may end with the next.)
            let ticks = a.session.as_ref().unwrap().ticks;
            assert!(ticks == 4 * frame || (taken && ticks > 4 * (frame - 1)), "{frame}: {ticks}");
        }
        a.finish_ticks();
        assert_eq!(a.session.as_ref().unwrap().ticks, 200);
        std::fs::remove_dir_all(dir).unwrap();
    }
}

/// What commands after every tick cost at four ticks a frame, against the
/// same ticks with none.
#[test]
#[ignore = "a measurement"]
fn what_commands_every_tick_cost() {
    let quiet = map().replace("\"interval\": 0.05", "\"interval\": 1e9").replace("\"interval\": 0.11", "\"interval\": 1e9").replace("\"interval\": 0.4", "\"interval\": 1e9");
    let every = map().replace("\"interval\": 0.05", "\"interval\": 0.01");
    for (what, map) in [("none", &quiet), ("every tick", &every)] {
        for n in [1, 4] {
            for taken in [false, true] {
                let (mut a, dir) = app("cost", map);
                a.grabbed = taken;
                let mut took: Vec<Duration> = Vec::new();
                for _ in 0..3600 / n {
                    let since = Instant::now();
                    a.play_frame(f64::from(n) * TICK + 1e-10);
                    a.sim_home();
                    took.push(since.elapsed());
                }
                took.sort_unstable();
                let mean = took.iter().sum::<Duration>() / took.len() as u32;
                println!("commands {what}, {n} ticks a frame, the mouse taken {taken}: a frame {mean:?}, 99 in 100 {:?}; {} lines", took[took.len() * 99 / 100], a.ui.console.entries().len());
                std::fs::remove_dir_all(dir).unwrap();
            }
        }
    }
}
